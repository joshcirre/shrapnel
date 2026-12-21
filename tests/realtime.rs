use serde_json::json;
use shrapnel::{
    language::compile,
    play::{
        Player, Request,
        realtime::{Fork, Input, Settings, Timeline},
    },
};

const APP: &str = r#"
app Duet
table track { id: Int, code: Int }

pub(agent, web) spark play(player: Int, ms: Int, key: Int):
    needs track.write
    let row = track.get(1)
    require key >= 0 and key <= 9 else "Bad key"
    track.update(1, code: row.code * 10 + key)

page "Duet":
    needs track.read
    let row = track.get(1)
    metric "Code" row.code
    form "Play" -> play:
        field player "Seat"
        field ms "Time"
        field key "Key"
"#;

fn player() -> Player {
    let p = compile(APP).unwrap();
    let s = p.seed(r#"{"track":[{"id":1,"code":0}]}"#).unwrap();
    let grants = p.grants();
    Player::new(p, s, grants).unwrap()
}

fn setup() -> Timeline {
    Timeline::new(
        player(),
        Settings {
            action: "play".into(),
            players: 2,
            duration_ms: 10000,
            min_gap_ms: 100,
            clock: None,
        },
    )
    .unwrap()
}

fn press(player: u8, ms: u32, key: i64) -> Input {
    Input {
        player,
        ms,
        fields: serde_json::from_value(json!({"key":key})).unwrap(),
    }
}

fn edit(player: u8, from: u32, until: u32, replacements: &[(u32, i64)]) -> Fork {
    Fork {
        player,
        from,
        until,
        replacements: replacements
            .iter()
            .map(|&(ms, key)| {
                serde_json::from_value(json!({"ms":ms,"fields":{"key":key}})).unwrap()
            })
            .collect(),
    }
}

#[test]
fn same_millisecond_preserves_receipt_order_and_ordinary_player_compatibility() {
    let mut t = setup();
    t.append(press(1, 150, 1)).unwrap();
    t.append(press(2, 150, 2)).unwrap();
    t.append(press(1, 250, 3)).unwrap();
    assert_eq!(t.seek(149).count, 0);
    assert_eq!(t.seek(150).metrics["Code"], 12);
    assert_eq!(t.current().metrics["Code"], 123);
    let web = player()
        .play(
            Request {
                run: Some(t.run().clone()),
                ..Default::default()
            },
            "web",
        )
        .unwrap();
    assert_eq!(&web.projection.metrics, t.current().metrics);
    let mut reopened = setup();
    reopened.restore(t.run().clone()).unwrap();
    assert_eq!(t.current(), reopened.current());
}

#[test]
fn bad_inputs_and_rejected_imports_leave_the_accepted_prefix_unchanged() {
    let mut t = setup();
    t.append(press(1, 150, 1)).unwrap();
    let before = t.run().clone();
    for d in [
        press(0, 200, 1),
        press(3, 200, 1),
        press(2, 149, 2),
        press(1, 249, 2),
        press(2, 10000, 3),
        press(2, 220, 10),
    ] {
        assert!(t.append(d).is_err());
    }
    for key in ["ms", "player", "unbound", "key"] {
        let mut forged = press(2, 200, 2);
        forged.fields.insert(key.into(), json!("oops"));
        assert!(t.append(forged).is_err());
    }
    for key in ["fingerprint", "action", "player", "ms", "key"] {
        let mut invalid = before.clone();
        let mut d = invalid.steps[0].clone();
        match key {
            "fingerprint" => invalid.fingerprint.clear(),
            "action" => d.action.clear(),
            k => {
                d.args.remove(k);
            }
        }
        invalid.steps.push(d);
        assert!(t.restore(invalid).is_err());
    }
    assert_eq!(t.run(), &before);
    assert_eq!(t.current().metrics["Code"], 1);
    t.append(press(2, 150, 2)).unwrap();
}

#[test]
fn private_fork_keeps_partner_and_future_and_rechecks_both_boundaries() {
    let mut t = setup();
    for d in [
        press(1, 0, 1),
        press(1, 200, 2),
        press(2, 200, 3),
        press(2, 300, 4),
        press(1, 400, 5),
    ] {
        t.append(d).unwrap();
    }
    assert_eq!(
        t.fork(edit(1, 200, 400, &[(200, 2)])).unwrap().run(),
        t.run()
    );
    let branch = t.fork(edit(1, 100, 400, &[(250, 9)])).unwrap();
    assert_eq!(branch.seek(200).metrics["Code"], 13);
    assert_eq!(branch.current().metrics["Code"], 13945);
    assert_eq!(
        t.fork(edit(1, 100, 400, &[])).unwrap().current().metrics["Code"],
        1345
    );
    for bad in [
        edit(1, 1, 400, &[(30, 8)]),
        edit(1, 100, 400, &[(310, 8)]),
        edit(1, 100, 400, &[(400, 1)]),
        edit(0, 100, 400, &[]),
        edit(1, 200, 200, &[]),
        edit(1, 100, 400, &[(200, 1), (100, 2)]),
    ] {
        assert!(t.fork(bad).is_err());
    }
    assert_eq!(t.current().metrics["Code"], 12345);
}

#[test]
fn one_player_cannot_spend_the_others_input_budget() {
    let mut t = setup();
    for i in 0..64 {
        t.append(press(1, i * 100, 0)).unwrap();
    }
    assert!(t.append(press(1, 6400, 0)).is_err());
    t.append(press(2, 6400, 1)).unwrap();
    assert_eq!(t.current().count, 65);
}

#[test]
fn unsupported_programs_fail_before_opening_a_seat() {
    let config = || Settings {
        action: "play".into(),
        players: 2,
        duration_ms: 18000,
        min_gap_ms: 120,
        clock: None,
    };
    let demo = |source: &str| {
        let p = compile(source).unwrap();
        let s = p.seed(r#"{"track":[{"id":1,"code":0}]}"#).unwrap();
        let grants = p.grants();
        Player::new(p, s, grants).unwrap()
    };
    for s in [
        Settings {
            players: 1,
            ..config()
        },
        Settings {
            players: 9,
            ..config()
        },
        Settings {
            min_gap_ms: 0,
            ..config()
        },
        Settings {
            duration_ms: 0,
            ..config()
        },
        Settings {
            action: "absent".into(),
            ..config()
        },
    ] {
        assert!(Timeline::new(player(), s).is_err());
    }
    for source in [
        APP.replace("player: Int", "player: Text"),
        APP.replace("ms: Int", "tick: Int")
            .replace("field ms", "field tick"),
        APP.replace("pub(agent, web)", "pub(web)"),
        APP.replace(
            "app Duet",
            "app Duet\nsignal Out.send(key: Int)\nwire Out.send = preview",
        ),
    ] {
        assert!(Timeline::new(demo(&source), config()).is_err());
    }
}

#[test]
fn a_round_is_at_the_moment_that_its_settings_name() {
    let source = APP.replace(
        "key >= 0 and key <= 9",
        "key == weekday(today()) + random(0, 1)",
    );
    let round = |now: Option<&str>| {
        let program = compile(&source).unwrap();
        let seed = program.seed(r#"{"track":[{"id":1,"code":0}]}"#).unwrap();
        let grants = program.grants();
        let clock = now.map(|now| json!({"now":now,"seed":3}));
        let settings = json!({"action":"play","players":2,"duration_ms":10000,
            "min_gap_ms":100,"clock":clock});
        let player = Player::new(program, seed, grants).unwrap();
        Timeline::new(player, serde_json::from_value(settings).unwrap())
    };
    // 31 July 2026 is a Friday, the fifth day of the week.
    let mut friday = round(Some("2026-07-31T14:05:00")).unwrap();
    assert!(friday.append(press(1, 100, 4)).is_err());
    assert!(friday.append(press(1, 100, 5)).is_ok() || friday.append(press(1, 100, 6)).is_ok());
    let run = friday.run().clone();
    let mut again = round(Some("2026-07-31T14:05:00")).unwrap();
    again.restore(run.clone()).unwrap();
    assert_eq!(again.run(), &run);
    let mut later = round(Some("2026-08-01T14:05:00")).unwrap();
    let error = later.restore(run).unwrap_err();
    assert!(error.to_string().contains("another moment"), "{error}");
    let error = round(None).err().unwrap();
    assert!(error.to_string().contains("Add a clock"), "{error}");
}
