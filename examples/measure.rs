//! Repeatable measurements for the public interpreter API. Keep the workload
//! compatible with 12f24dc so the baseline can be built from a Git archive.
use serde_json::{Value, json};
use shrapnel::{
    language::{Program, compile, compile_file},
    play::{Player, Request},
    runtime::Call,
};
use std::{fs, hint::black_box, path::Path, time::Instant};

const SMALL: &str = r#"workspace Bench {
    table rows { id: Int, name: Text, clicks: Int }
    expose web, agent
    action click(id: Int) needs rows.write {
        let row = rows.get(id)
        rows.update(id, clicks: row.clicks + 1)
    }
    screen "Counter" needs rows.read {
        let row = rows.get(1)
        title row.name
        metric "Count" row.clicks
        button "Increment" -> click(row.id)
    }
}"#;

fn measure<T>(name: &str, mut f: impl FnMut() -> T) -> Value {
    let mut batch = 1_u64;
    loop {
        let started = Instant::now();
        for _ in 0..batch {
            black_box(f());
        }
        if started.elapsed().as_millis() >= 8 || batch >= 262_144 {
            break;
        }
        batch *= 2;
    }
    let mut samples: Vec<_> = (0..31)
        .map(|_| {
            let started = Instant::now();
            for _ in 0..batch {
                black_box(f());
            }
            (started.elapsed().as_nanos() as f64 / batch as f64).round() as u64
        })
        .collect();
    samples.sort_unstable();
    json!({"case":name,"batch":batch,"median_ns":samples[15],"p95_ns":samples[29],"samples_ns":samples})
}

fn player(program: Program, seed: &str) -> Player {
    let state = program.seed(seed).unwrap();
    let grants = program.grants();
    Player::new(program, state, grants).unwrap()
}

fn main() {
    if cfg!(debug_assertions) {
        eprintln!("Use cargo run --release --example measure");
        std::process::exit(2);
    }
    let checkout = compile_file(Path::new("tests/fixtures/fire-drill/checkout.shr")).unwrap();
    let source = checkout.source.clone();
    let seed = fs::read_to_string("tests/fixtures/fire-drill/checkout.seed.json").unwrap();
    let checkout = player(checkout, &seed);
    let rollout = player(
        compile_file(Path::new("tests/fixtures/rollout.shr")).unwrap(),
        &fs::read_to_string("tests/fixtures/rollout.seed.json").unwrap(),
    );
    let small = compile(SMALL).unwrap();
    let data = (1..=1000)
        .map(|id| json!({"id":id,"name":format!("Account {id}"),"clicks":0}))
        .collect::<Vec<_>>();
    let state = small.seed(&json!({"rows":data}).to_string()).unwrap();
    let grants = small.grants();
    let list = compile(&SMALL.replace(
        "button \"Increment\" -> click(row.id)",
        "for item in rows { button item.name -> click(item.id) }",
    ))
    .unwrap();
    let scan_app = compile(&SMALL.replace(
        "let row = rows.get(id)",
        "require rows.count() == 1000 else \"Missing account\" let row = rows.get(id)",
    ))
    .unwrap();
    let scan = player(scan_app, &json!({"rows":data}).to_string());
    // Small handwritten programs and machine-generated ones stress different
    // lookup paths. This shape reads 3,000 names far from their declarations.
    let mut wide = String::from("workspace Wide { screen \"Try\" { ");
    for i in 0..3000 {
        wide.push_str(&format!("let n{i} = {i}\n"));
    }
    for i in 0..3000 {
        wide.push_str(&format!("let r{i} = n{i} + 1\n"));
    }
    wide.push_str("metric \"Result\" r2999 } }");
    let wide = compile(&wide).unwrap();
    let empty = wide.seed("{}").unwrap();
    let wide_grants = wide.grants();
    let read_wide = || {
        wide.project(black_box(&empty), &wide_grants, "agent")
            .unwrap()
    };
    let list_buttons = || list.project(black_box(&state), &grants, "agent").unwrap();
    let scan_then_edit = || {
        scan.play(
            Request {
                picks: vec![1],
                ..Default::default()
            },
            "agent",
        )
        .unwrap()
    };
    let call = Call {
        action: "click".into(),
        channel: "agent".into(),
        args: serde_json::from_value(json!({"id":1})).unwrap(),
    };
    let recover = || {
        checkout
            .play(
                Request {
                    picks: vec![2, 2, 2],
                    ..Default::default()
                },
                "agent",
            )
            .unwrap()
            .brief()
    };
    let history = || {
        rollout
            .play(
                Request {
                    picks: vec![1; 100],
                    ..Default::default()
                },
                "agent",
            )
            .unwrap()
    };
    assert_eq!(recover()["metrics"]["Duplicate charges"], 0);
    assert_eq!(list_buttons().choices.len(), 1000);
    assert_eq!(read_wide().metrics["Result"], 3000);
    assert_eq!(scan_then_edit().projection.metrics["Count"], 1);
    assert_eq!(history().history.len(), 100);
    assert_eq!(
        small.plan(&state, 2, call.clone(), &grants).unwrap().0["rows"][&1].fields["clicks"],
        1
    );
    let results = [
        measure("compile_checkout", || compile(black_box(&source)).unwrap()),
        measure("screen_one_of_1000", || {
            small.project(black_box(&state), &grants, "agent").unwrap()
        }),
        measure("write_one_of_1000", || {
            small
                .plan(black_box(&state), 2, call.clone(), &grants)
                .unwrap()
        }),
        measure("checkout_three_choices_brief", recover),
        measure("rollout_100_choices", history),
        measure("list_1000_buttons", list_buttons),
        measure("player_count_then_edit_1000", scan_then_edit),
        measure("wide_scope_3000", read_wide),
    ];
    println!(
        "{}",
        serde_json::to_string_pretty(
            &json!({"sample":"batch mean, nanoseconds per operation","results":results})
        )
        .unwrap()
    );
}
