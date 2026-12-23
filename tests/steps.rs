//! What an action takes: which of the drills' actions takes most, and which
//! line it was if one takes too much.
mod support;

use serde_json::{Value, json};
use shrapnel::{
    language::compile,
    play::{Player, Request},
};
use std::{
    fs,
    path::{Path, PathBuf},
};
use support::{Desk, frag, text};

const PAIRS: &str = r#"app Pairs

table pairs { id: Int, first: Int, second: Int }

fn meet(first: Int, second: Int) -> Bool:
    return first < second and (first + second) % 97 == 0

pub(web, cli) spark draw(players: Int):
    needs pairs.write
    require players > 1 else "Two at least."
    for first in 0 to players:
        for second in 0 to players:
            if meet(first, second):
                pairs.insert(first: first, second: second)

pub(web, cli) spark clear():
    needs pairs.write
    for one in pairs:
        pairs.delete(one.id)

fn among() -> Int:
    var count = 0
    for one in pairs:
        for other in pairs:
            if one.first < other.first:
                count += 1
    return count

page "Pairs":
    form "Draw" -> draw:
        field players "Players"
    button "Clear" -> clear()
    metric "Pairs" pairs.count()
"#;

const LINE: &str = "line 12, `for second in 0 to players`";
const TOO_MUCH: &str =
    "Most steps go to line 12, `for second in 0 to players`: Instruction budget exhausted";

fn app(dir: &Path, drill: &str) -> PathBuf {
    let file = dir.join("pairs.shr");
    fs::write(&file, format!("{PAIRS}\n{drill}")).unwrap();
    file
}

/// What `frag check` and `frag test --json` say about these drills.
fn say(dir: &Path, drill: &str) -> (Value, Value) {
    let file = app(dir, drill);
    let (_, check) = frag(&["--app", text(&file), "check", "--json"]);
    let (_, test) = frag(&["test", text(&file), "--json"]);
    (check, test["suites"][0].clone())
}

#[test]
fn a_check_names_the_action_of_the_drills_that_takes_most() {
    let dir = tempfile::tempdir().unwrap();
    let drills = "drill \"Few\":\n    human draw(4)\n    human clear()\n    expect \"Pairs\" == 0\n\ndrill \"More\":\n    human draw(40)\n    expect \"Draw\"\n\ndrill \"None\":\n    expect \"Pairs\" == 0\n";
    let (check, test) = say(dir.path(), drills);
    let most = &check["page"]["action"];
    assert_eq!(most["action"], "draw");
    assert_eq!(most["drill"], "More");
    assert_eq!(most["limit"], 1_000_000);
    let steps = most["steps"].as_i64().unwrap();
    assert!((10_000..100_000).contains(&steps), "{most}");
    assert!(check.get("warnings").is_none(), "{check}");
    assert_eq!(&test["action"], most);

    // Without a drill nobody knows.
    let (check, test) = say(dir.path(), "");
    assert!(check["page"].get("action").is_none(), "{check}");
    assert!(test.get("action").is_none(), "{test}");
}

#[test]
fn an_action_above_a_tenth_of_what_it_can_take_gets_a_warning() {
    let dir = tempfile::tempdir().unwrap();
    let (check, test) = say(
        dir.path(),
        "drill \"Many\":\n    human draw(200)\n    expect \"Draw\"\n",
    );
    let said = check["warnings"][0].as_str().unwrap();
    assert!(
        said.starts_with("draw takes ") && said.contains(" steps in the drill \"Many\", and 1,000,000 is the limit. With 2 times as much to do it stops, and nothing is changed."),
        "{said}"
    );
    assert!(
        said.ends_with(&format!("Most steps go to {LINE}.")),
        "{said}"
    );
    assert_eq!(test["notes"], check["warnings"]);
}

#[test]
fn a_drill_with_an_action_that_takes_too_much_says_how_far_off_it_is() {
    let dir = tempfile::tempdir().unwrap();
    for (players, least) in [(500, "3,"), (5000, "10,000,000")] {
        let (check, test) = say(
            dir.path(),
            &format!("drill \"Many\":\n    human draw({players})\n    expect \"Draw\"\n"),
        );
        let said = check["error"].as_str().unwrap();
        assert!(
            said.contains(&format!("{TOO_MUCH}. It takes at least {least}"))
                && said.contains(" steps, and 1,000,000 is the limit. `frag docs steps`"),
            "{said}"
        );
        assert_eq!(
            test["tests"][0]["diagnostic"]["error"], check["error"],
            "{test}"
        );
    }
}

#[test]
fn a_call_says_which_line_takes_so_much_and_a_session_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let file = app(
        dir.path(),
        "drill \"Few\":\n    human draw(4)\n    expect \"Draw\"\n",
    );
    let session = dir.path().join("s.sqlite");
    let mut desk = Desk::new(&session, &file, "2026-12-20T09:00:00");
    let reply = desk.press("Draw", json!({"players":2000}));
    let said = reply.body["error"].as_str().unwrap();
    assert!(said.ends_with("Instruction budget exhausted"), "{said}");
    desk.does("Draw", json!({"players":20}));
    // Whoever plays along gets to see nothing of the program, also not later.
    let (_, history) = frag(&["history", "--json", text(&session)]);
    for shown in [reply.body.to_string(), history.to_string()] {
        assert!(!shown.contains("line 12"), "{shown}");
        assert!(!shown.contains("for second"), "{shown}");
    }

    let db = dir.path().join("w.sqlite");
    let args = ["--app", text(&file), "call", "--db", text(&db), "draw"];
    let (ok, said) = frag(&[&args[..], &[r#"{"players":2000}"#]].concat());
    assert!(!ok);
    let more = ". `frag docs steps` says how to need fewer.";
    assert_eq!(said["error"], format!("{TOO_MUCH}{more}"));
}

#[test]
fn a_page_that_takes_too_much_after_an_action_names_its_own_line() {
    let source = PAIRS
        .replace("% 97", "% 5")
        .replace("metric \"Pairs\" pairs.count()", "metric \"Pairs\" among()");
    let program = compile(&source).unwrap();
    let (rows, grants) = (program.seed("{}").unwrap(), program.grants());
    let player = Player::new(program, rows, grants).unwrap();
    let many = json!({"players":120});
    let request = Request {
        picks: vec![1],
        fields: many
            .as_object()
            .cloned()
            .map(|row| row.into_iter().collect()),
        ..Default::default()
    };
    let error = format!("{:#}", player.play(request, "web").unwrap_err());
    let why = "Most steps go to line 24, `for other in pairs`: Instruction budget exhausted";
    assert!(error.ends_with(why), "{error}");

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("pairs.shr");
    let drill = "drill \"Many\":\n    human draw(120)\n    expect \"Draw\"\n";
    fs::write(&file, format!("{source}\n{drill}")).unwrap();
    let (_, check) = frag(&["--app", text(&file), "check", "--json"]);
    let said = check["error"].as_str().unwrap();
    assert!(said.contains(why), "{said}");
}
