//! Two buttons can do the same on some days. Whichever somebody presses, the
//! same happens, and the history has the words of that one.
mod support;

use serde_json::{Value, json};
use shrapnel::room::{Role, storage::Database};
use std::{fs, path::PathBuf};
use support::{Desk, frag, frag_at, says, text};

const MONTHS: &str = r#"app Months

table looks { id: Int, month: Date }

pub(web, agent, cli) spark go_to(month: Date):
    needs looks.write
    looks.update(1, month: month)

pub(web) spark stop():
    needs looks.write
    require false else "Not now."

drill "The month before is this month":
    today 2026-01-10
    expect go_to(2026-01-01)
    human go_to(2026-01-01)
    expect "January 2026"

page "Months":
    needs looks.read
    let look = looks.get(1)
    let first = date(year(today()), month(today()), 1)
    title format(look.month, "MMMM YYYY")
    button "Month before" detail "Go back" -> go_to(add_months(look.month, -1))
    button "This month" -> go_to(first)
    button "Next month" -> go_to(add_months(look.month, 1))
    button "Stop" -> stop()
"#;
const FEBRUARY: &str = r#"{"looks":[{"id":1,"month":"2026-02-01"}]}"#;

fn months(dir: &std::path::Path) -> (PathBuf, PathBuf) {
    let app = dir.join("months.shr");
    fs::write(&app, MONTHS).unwrap();
    fs::write(dir.join("months.seed.json"), FEBRUARY).unwrap();
    (app, dir.join("months.sqlite"))
}

fn told(view: &Value) -> Vec<&str> {
    let steps = view["history"].as_array().unwrap().iter();
    steps.map(|step| step["label"].as_str().unwrap()).collect()
}

#[test]
fn either_of_two_buttons_that_do_the_same_works_and_keeps_its_own_words() {
    let dir = tempfile::tempdir().unwrap();
    let (app, file) = months(dir.path());
    let mut desk = Desk::new(&file, &app, "2026-01-10T09:00:00");
    let labels = ["Month before", "This month"];
    for label in labels {
        desk.does(label, json!({}));
        assert_eq!(says(&desk.view())[0], "January 2026");
        assert_eq!(desk.view()["undo"]["label"], label);
        desk.does("Next month", json!({}));
    }
    let view = desk.view();
    let wanted = ["Month before", "Next month", "This month", "Next month"];
    assert_eq!(told(&view), wanted);
    assert_eq!(view["history"][0]["detail"], "Go back");
    assert!(view["history"][2].get("detail").is_none(), "{view}");
    let proof = desk.verify();
    drop(desk);
    assert_eq!(Database::verify(&file).unwrap(), proof);
    let (ok, report) = frag(&["history", text(&file)]);
    assert!(
        ok && report["history"][2]["label"] == "This month",
        "{report}"
    );

    // Nothing is left for anybody to find here.
    let hunt = [
        "--app",
        text(&app),
        "hunt",
        "--tries",
        "200",
        "--seconds",
        "10",
    ];
    let (ok, report) = frag_at("2026-01-10", &hunt);
    assert!(ok && report["mistakes"] == json!([]), "{report}");
}

#[test]
fn a_draft_from_either_of_them_can_be_approved() {
    // An agent may name the action if all that have it do the same.
    let next = "    button \"Next month\" -> go_to(add_months(look.month, 1))\n";
    let named = MONTHS.replace(next, "");
    for (program, choice, label) in [
        (MONTHS, json!(1), "Month before"),
        (MONTHS, json!(2), "This month"),
        (&named, json!("go_to"), "Month before"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (app, file) = months(dir.path());
        fs::write(&app, program).unwrap();
        let mut desk = Desk::new(&file, &app, "2026-01-10T09:00:00");
        let propose = json!({"op":"propose","at":0,"choice":choice});
        let reply = desk.ask("Bot", Role::Agent, &propose);
        assert_eq!(reply.status, 200, "{}", reply.body);
        let review = desk.view()["reviews"][0].clone();
        assert_eq!(review["label"], label, "{review}");
        assert_eq!(review["status"], "ready", "{review}");
        let reply = desk.review("Ana", "approve", 1);
        assert_eq!(reply.status, 200, "{}", reply.body);
        assert_eq!(told(&desk.view()), [label, label]);
        assert_eq!(says(&desk.view())[0], "January 2026");
        desk.verify();
    }
    let dir = tempfile::tempdir().unwrap();
    let (app, file) = months(dir.path());
    let mut desk = Desk::new(&file, &app, "2026-01-10T09:00:00");
    let propose = json!({"op":"propose","at":0,"choice":"go_to"});
    let reply = desk.ask("Bot", Role::Agent, &propose);
    let error = reply.body["error"].as_str().unwrap();
    assert!(
        error.starts_with("More than one choice calls go_to"),
        "{error}"
    );
}

#[test]
fn a_saved_run_knows_which_of_them_somebody_pressed() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = months(dir.path());
    let program = MONTHS.replace("pub(web) spark stop", "pub(web, cli) spark stop");
    fs::write(&app, program).unwrap();
    let play = |args: &[&str]| {
        let args = [&["--app", text(&app), "play", "--brief"], args].concat();
        let (ok, frame) = frag_at("2026-01-10", &args);
        assert!(ok, "{frame}");
        frame
    };
    let run = dir.path().join("run.json");
    let frame = play(&["2", "3", "1", "--save", text(&run)]);
    assert_eq!(
        frame["history"],
        json!(["This month", "Next month", "Month before"])
    );
    assert_eq!(frame["run"]["others"], json!({"0":1}));
    // It still says so when they go on, and forgets what they take back.
    let more = play(&["3", "--from", text(&run)]);
    assert_eq!(more["history"][0], "This month");
    let again = play(&["1", "--from", text(&run), "--at", "0"]);
    assert_eq!(again["history"], json!(["Month before"]));
    assert!(again["run"].get("others").is_none(), "{again}");
}

#[test]
fn what_an_earlier_version_stopped_at_still_checks_out() {
    let dir = tempfile::tempdir().unwrap();
    let (app, file) = months(dir.path());
    let mut desk = Desk::new(&file, &app, "2026-01-10T09:00:00");
    desk.refuses("Stop", json!({}), "Not now.");
    let proof = desk.verify();
    drop(desk);
    let was = "Rendering Months: Two choices offer the same decision for go_to: “Month before · Go back” and “This month”. Pass something that differs, such as the ID of a row, or make them the same button.";
    let db = rusqlite::Connection::open(&file).unwrap();
    for (old, new) in [
        ("\"choice\":4", "\"choice\":2"),
        ("Not now.", was),
        ("invalid_choice", "app_fault"),
        ("\"Stop\"", "\"This month\""),
    ] {
        let query = "UPDATE refusals SET refusal=replace(refusal,?1,?2) WHERE instr(refusal,?1)";
        assert_eq!(db.execute(query, [old, new]).unwrap(), 1, "{old}");
    }
    drop(db);
    assert_eq!(Database::verify(&file).unwrap(), proof);
    let mut desk = Desk::again(&file, "2026-01-10T09:00:00");
    let refused = desk.view()["refused"][0].clone();
    assert_eq!(refused["label"], "This month");
    assert_eq!(refused["reason"], was);
    desk.does("This month", json!({}));
    desk.verify();
    let report = Database::report(&file, 1, false);
    assert_eq!(
        format!("{:#}", report.err().unwrap()),
        "This stopped an earlier version of Frag, and works in this one."
    );
}

#[test]
fn a_form_that_can_send_what_a_button_does_is_still_a_mistake() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = months(dir.path());
    for (one, other) in [
        (
            "    button \"This month\" -> go_to(first)\n",
            "    form \"Go\" -> go_to:\n        field month \"Month\"\n",
        ),
        (
            "    button \"Month before\" detail \"Go back\" -> go_to(add_months(look.month, -1))\n    button \"This month\" -> go_to(first)\n    button \"Next month\" -> go_to(add_months(look.month, 1))\n",
            "    form \"Go\" -> go_to:\n        field month \"Month\"\n    form \"Go there\" -> go_to:\n        field month \"Which month\"\n",
        ),
    ] {
        assert!(MONTHS.contains(one));
        fs::write(&app, MONTHS.replace(one, other)).unwrap();
        let (ok, report) = frag(&["check", text(&app), "--json"]);
        let error = report["error"].as_str().unwrap_or_default();
        assert!(
            !ok && error.contains("Two choices offer the same decision for go_to"),
            "{report}"
        );
        assert!(
            error.contains("give each a fixed value that differs"),
            "{error}"
        );
    }
}

/// A form stands in two tabs, and one of them adds the year to its detail.
#[test]
fn one_form_can_have_two_details() {
    let dir = tempfile::tempdir().unwrap();
    let (app, file) = months(dir.path());
    let button = "    button \"This month\" -> go_to(first)\n";
    let form = |label: &str, detail: &str| {
        format!(
            "    form \"{label}\" detail \"{detail}\" -> choose:\n        bind id = 1\n        field month \"Month\"\n"
        )
    };
    let choose = "pub(web, agent) spark choose(id: Int, month: Date):\n    needs looks.write\n    looks.update(id, month: month)\n\npub(web) spark stop";
    let with = |forms: String| {
        let program = MONTHS.replace("pub(web) spark stop", choose);
        fs::write(&app, program.replace(button, &forms)).unwrap();
    };
    with(form("Go", "Fri 1 January") + &form("Go", "Fri 1 January 2027"));
    let mut desk = Desk::new(&file, &app, "2026-01-10T09:00:00");
    desk.does("Go", json!({"month":"2027-01-01"}));
    assert_eq!(says(&desk.view())[0], "January 2027");
    desk.verify();
    drop(desk);

    // With two names, one of them most likely has the wrong row.
    with(form("Go", "Fri 1 January") + &form("Go there", "Fri 1 January"));
    let (ok, report) = frag(&["check", text(&app), "--json"]);
    let error = report["error"].as_str().unwrap_or_default();
    assert!(
        !ok && error.contains("Two choices offer the same decision for choose"),
        "{report}"
    );
}
