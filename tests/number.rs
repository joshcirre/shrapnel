//! From a failure to its test: the number in the answer, the report that has
//! it, and the drill that comes out of it.
mod support;
use serde_json::{Value, json};
use shrapnel::room::Role;
use std::{
    fs,
    path::{Path, PathBuf},
};
use support::*;

const DOOR: &str = r#"app Door

enum Kind { Guest, Staff }

table visits { id: Int, badge: Text, kind: Kind = Kind.Guest, by: Text, on: Date, until: Date? }
table badges { id: Int, name: Text }

pub(web, http) spark enter(badge: Text, share: Int) -> Int:
    needs visits.write
    require badge != "stolen" else "That badge is blocked."
    visits.insert(badge: badge, by: me(), on: today())
    return 100 / share

pub(web) spark rate(id: Int):
    needs visits.write
    let visit = visits.get(id)
    let staff = visits.count(by: visit.by, kind: Kind.Staff)
    visits.update(id, badge: "{100 / staff}")

page "Door":
    metric "Visits" visits.count()
    for visit in visits where visit.by == me():
        button "Rate {visit.id}" -> rate(visit.id)
    for badge in badges:
        text badge.name

drill "Somebody comes in":
    call enter("blue", 2) expect gives 50
    expect "Visits" == 2
"#;

const SEED: &str = r#"{"visits":[{"id":1,"badge":"red","kind":"Staff","by":"Eva","on":"2026-01-01"}],
    "badges":[{"id":1,"name":"red"}]}"#;

fn save(dir: &Path, name: &str, source: &str) -> PathBuf {
    let app = dir.join(format!("{name}.shr"));
    fs::write(&app, source).unwrap();
    fs::write(app.with_extension("seed.json"), SEED).unwrap();
    app
}

fn change(source: &str, from: &str, to: &str) -> String {
    assert_eq!(source.matches(from).count(), 1, "{from}");
    source.replace(from, to)
}

fn enter(session: &mut Desk, badge: &str, share: i64) -> Value {
    let args = json!({"badge":badge,"share":share});
    let body = json!({"op":"call","action":"enter","args":args});
    session.ask("Ana", Role::Reviewer, &body).body
}

/// The drill of this report, with this program to try.
fn drill(app: Option<&Path>, report: &Path) -> String {
    let mut args = vec!["reproduce", text(report), "--json"];
    if let Some(app) = app {
        args.splice(0..0, ["--app", text(app)]);
    }
    let found = &frag(&args).1["reports"][0];
    let drill = found["drill"].as_str();
    drill.unwrap_or_else(|| panic!("{found}")).to_owned()
}

/// Whether an app passes its drills with this one in it.
fn passes(dir: &Path, source: &str, drill: &str) -> bool {
    let app = save(dir, "pasted", &format!("{source}\n{drill}"));
    frag(&["test", text(&app)]).0
}

/// Three things that didn't work, and a report of each.
fn reports(dir: &Path) -> [PathBuf; 3] {
    let app = save(dir, "door", DOOR);
    let file = dir.join("door.sqlite");
    let mut session = Desk::new(&file, &app, "2026-03-01T10:00:00");
    let first = enter(&mut session, "mine", 0);
    assert_eq!(
        (&first["code"], &first["attempt"]),
        (&json!("app_fault"), &json!(1))
    );
    // A rule counts as well. The same thing twice is one attempt.
    for _ in 0..2 {
        let rule = enter(&mut session, "stolen", 1);
        assert_eq!(rule["attempt"], 2, "{rule}");
    }
    assert!(enter(&mut session, "mine", 4).get("attempt").is_none());
    // What nobody could have done is no attempt.
    let odd = json!({"op":"call","action":"enter","args":{}});
    let odd = session.ask("Ana", Role::Reviewer, &odd).body;
    assert!(odd.get("attempt").is_none(), "{odd}");
    let rate = session.press("Rate 2", json!({})).body;
    assert_eq!(rate["attempt"], 3, "{rate}");
    let listed = frag(&["report", text(&file)]).1;
    let numbers = listed.as_array().unwrap().iter();
    let numbers: Vec<_> = numbers.map(|it| it["number"].as_u64().unwrap()).collect();
    assert_eq!(numbers, [1, 2, 3], "{listed}");
    ["1", "2", "3"].map(|number| {
        let out = dir.join(format!("{number}.json"));
        let args = ["report", text(&file), number, "--out", text(&out)];
        let (ok, made) = frag(&args);
        assert!(ok, "{made}");
        out
    })
}

#[test]
fn a_failure_becomes_a_drill_that_a_fix_passes() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let [share, rule, rate] = reports(dir);

    // Nobody said what should come of it yet, so it has to go through.
    let plain = drill(None, &share);
    println!("{plain}");
    assert!(plain.contains("call enter(\"text 1\", 0)"), "{plain}");
    // The rows that the app begins with do as well as those of the session.
    assert!(!plain.contains("given"), "{plain}");
    assert!(!passes(dir, DOOR, &plain));

    // A fix can say no. Then the drill asks for that.
    let no = change(
        DOOR,
        "    require badge != ",
        "    require share > 0 else \"Say with how many.\"\n    require badge != ",
    );
    let fixed = save(dir, "no", &no);
    let refused = drill(Some(&fixed), &share);
    println!("{refused}");
    assert!(refused.contains("is refused\":"), "{refused}");
    assert!(refused.contains("expect blocked \"Say with how many.\""));
    assert!(passes(dir, &no, &refused) && !passes(dir, DOOR, &refused));

    // Or it gives something back.
    let zero = change(
        DOOR,
        "    return 100 / share",
        "    if share == 0:\n        return 0\n    return 100 / share",
    );
    let fixed = save(dir, "zero", &zero);
    let gives = drill(Some(&fixed), &share);
    println!("{gives}");
    assert!(gives.contains("expect gives 0"), "{gives}");
    assert!(passes(dir, &zero, &gives) && passes(dir, &zero, &plain));

    // The rule was wrong.
    let blocked = drill(None, &rule);
    println!("{blocked}");
    let open = change(DOOR, "badge != \"stolen\"", "badge != \"gone\"");
    assert!(passes(dir, &open, &blocked) && !passes(dir, DOOR, &blocked));

    // This one takes a row that only the session had, and who it was.
    let rows = drill(None, &rate);
    println!("{rows}");
    assert_eq!(rows.matches("given").count(), 1, "{rows}");
    assert!(!rows.contains("Ana"), "{rows}");
    let fixed = change(DOOR, "100 / staff", "100 / max(staff, 1)");
    assert!(passes(dir, &fixed, &rows) && !passes(dir, DOOR, &rows));
    let gone = change(
        DOOR,
        " where visit.by == me()",
        " where visit.kind == Kind.Staff",
    );
    let app = save(dir, "gone", &gone);
    let withdrawn = drill(Some(&app), &rate);
    println!("{withdrawn}");
    assert!(withdrawn.contains("expect not rate("), "{withdrawn}");
    assert!(passes(dir, &gone, &withdrawn));
}
