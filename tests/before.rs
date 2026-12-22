//! Programs and sessions from before there were dates. They still mean the
//! same, though much of what they call their own has a meaning now.
mod support;

use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
use support::{Desk, approve, frag, says, text};

/// What the last frag without dates made of it.
const PROGRAM: &str = "6d4f96f58d663f7d1097b10ef1d1c88d0f6f1da25243f224443601360a799fe3";
const DECISIONS: &str = "69c9d3225fe9fce9b13ac2befb118f07b15ba5080c71c8600c96cc0316e93da4";
const FORM: &str = "3b99a733f6e9751fcb1475675f46f0401f087f6c5d59629106dd3962c557dc33";
const PAGE: [&str; 14] = [
    "Sum: 36",
    "Rows: 3",
    "Year: 1988",
    "[1988]",
    "a - b 1988. \"a - b\" // not a comment",
    "3 1",
    "3",
    "2",
    "z",
    "z 0",
    "B",
    "B 14",
    "a \"b\" \\ é",
    "Turned 22",
];
const NOW: &str = "2026-12-24T09:00:00";

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn same(journal: &Value, page: &Value) {
    assert_eq!(journal["fingerprint"], PROGRAM);
    assert_eq!(journal["digest"], DECISIONS);
    assert_eq!(says(page), PAGE);
    let forms = page["choices"].as_array().unwrap();
    let form = forms.iter().find(|choice| choice["label"] == "Add");
    assert_eq!(form.unwrap()["form_id"], FORM);
    assert!(page.get("now").is_none() && page.get("lasts").is_none());
}

#[test]
fn a_program_from_before_keeps_its_fingerprint_and_its_decisions() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("made.sqlite");
    let app = fixture("before.shr");
    let drill = "Two people add and one turns it";
    let (ok, report) = frag(&["--app", text(&app), "record", drill, "--out", text(&file)]);
    assert!(ok, "{report}");
    let page = Desk::again(&file, NOW).view();
    same(&report["journal"], &page);
}

/// A module takes the name of its file, and nobody knew that name would mean
/// something one day.
#[test]
fn a_module_called_date_keeps_its_types() {
    let source = r#"workspace Diary {
  module Date {
    enum Kind { Early, Late }
    struct Pick { n: Int }
  }
  fn late(kind: Date.Kind) -> Bool { return kind == Date.Kind.Late }
  fn count(pick: Date.Pick) -> Int { return pick.n }
  screen "Diary" {
    metric "Picks" count(Date.Pick { n: 2 })
    if late(Date.Kind.Late) { text "Late" }
  }
}
"#;
    for name in ["Date", "Time", "DateTime"] {
        shrapnel::language::compile(&source.replace("Date", name)).unwrap();
    }
}

#[test]
fn a_session_from_before_goes_on_and_learns_the_time() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("old.sqlite");
    let recording = fixture("before.recording.json");
    let (ok, report) = frag(&[
        "--app",
        text(&fixture("before.shr")),
        "restore",
        "--from",
        text(&recording),
        "--out",
        text(&file),
    ]);
    assert!(ok, "{report}");
    let mut desk = Desk::again(&file, NOW);
    let (proof, page) = (desk.verify(), desk.view());
    same(&proof, &page);
    desk.does("Add", json!({"id":5,"by":"c","desc":"Late"}));
    desk.does("Turn 5", json!({}));
    assert_eq!(desk.review("Bo", "approve", 6).status, 200);
    assert_eq!(desk.view()["metrics"]["Sum"], 48);
    drop(desk);

    let source = fs::read_to_string(fixture("before.shr")).unwrap();
    let dated = source
        .replace("by: Text, var", "by: Text, at: DateTime?, var")
        .replace("    heading search.by", "    heading search.by\n            if search.at != none:\n                text \"At {search.at}\"")
        .replace("random.insert(id: id,", "random.insert(id: id, at: datetime(date(2026, 7, 31), time(9, 0)),");
    assert_ne!(source, dated);
    let newer = dir.path().join("newer.shr");
    fs::write(&newer, dated).unwrap();
    let report = approve(&[
        "--app",
        text(&newer),
        "upgrade",
        text(&file),
        "--fill",
        "random.at=null",
    ]);
    assert_eq!(report["applied"], true, "{report}");
    let mut desk = Desk::again(&file, NOW);
    desk.does("Add", json!({"id":6,"by":"d","desc":"Early"}));
    let page = says(&desk.view());
    assert!(page.contains(&"At 2026-07-31 09:00".into()), "{page:?}");
    desk.verify();
    drop(desk);

    let report = approve(&["revert", text(&file), "--drop", "random.at"]);
    assert_eq!(report["applied"], true, "{report}");
    let mut desk = Desk::again(&file, NOW);
    desk.does("Add", json!({"id":7,"by":"e","desc":"Early"}));
    assert_eq!(desk.verify()["fingerprint"], PROGRAM);
    assert!(desk.view().get("now").is_none());
}
