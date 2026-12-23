//! What a new row has in a column that nobody named.
mod support;

use serde_json::{Value, json};
use shrapnel::{
    language::compile,
    room::{
        Image,
        storage::{Database, Moved},
        upgrade::{Fill, Plan, Release},
    },
};
use std::{
    fs,
    path::{Path, PathBuf},
};
use support::{Desk, approve, fails, frag, lending::own, says, text};

const NOW: &str = "2026-03-02T09:00:00";

/// An app whose table has these columns. The page shows them one by one.
fn tasks(columns: &[&str]) -> String {
    let table: String = columns.iter().map(|it| format!(", {it}")).collect();
    let shown: String = columns
        .iter()
        .map(|it| {
            let (name, kind) = it.split_once(": ").unwrap();
            let kind = kind.split(" =").next().unwrap();
            let shown = match kind.starts_with("Vec") {
                true => format!("join(task.{name}, \"+\")"),
                false => format!("task.{name}"),
            };
            match kind.ends_with('?') {
                true => format!(
                    "        if task.{name} != none:\n            text \"{name} {{{shown}}}\"\n"
                ),
                false => format!("        text \"{name} {{{shown}}}\"\n"),
            }
        })
        .collect();
    format!(
        r#"app Tasks

enum Kind {{ Home, Work }}
struct Spot {{ shelf: Int, note: Text }}

table tasks {{ id: Int, title: Text{table} }}

pub(web) spark add(title: Text):
    needs tasks.write
    tasks.insert(title: title)

page "Tasks":
    needs tasks.read
    metric "All" tasks.count()
    for task in tasks:
        text task.title
{shown}    form "Add" -> add:
        field title "What"
"#
    )
}

fn write(dir: &Path, name: &str, source: &str) -> PathBuf {
    let file = dir.join(format!("{name}.shr"));
    fs::write(&file, source).unwrap();
    file
}

const ALL: &[&str] = &[
    "done: Bool = false",
    "left: Int = -3",
    "kind: Kind = Kind.Work",
    "note: Text = \"new\"",
    "odd: Text = raw \"{a}\"",
    "day: Date = 2026-01-31",
    "at: Time = 09:30",
    "seen: DateTime = 2026-01-31T09:30",
    "due: Date? = 2026-03-01",
    "gone: Date? = none",
    "tags: Vec<Text> = [\"a\", \"b\"]",
];
const SHOWN: &str = "done false, left -3, kind Work, note new, odd {a}, day 2026-01-31, at 09:30, \
                     seen 2026-01-31 09:30, due 2026-03-01, tags a+b";

#[test]
fn a_row_starts_with_the_defaults_of_its_table() {
    let dir = tempfile::tempdir().unwrap();
    let app = write(dir.path(), "tasks", &tasks(ALL));
    // Only what differs, also in the rows that everybody starts with.
    let seed = json!({"tasks":[{"id":1,"title":"Seed"},
        {"id":2,"title":"Full","done":true,"left":0,"kind":"Home","note":"","due":null,"gone":"2026-01-01"}]});
    fs::write(dir.path().join("tasks.seed.json"), seed.to_string()).unwrap();
    let mut desk = Desk::new(&dir.path().join("tasks.sqlite"), &app, NOW);
    desk.does("Add", json!({"title":"New"}));
    let full = "done true, left 0, kind Home, note , odd {a}, day 2026-01-31, at 09:30, \
                seen 2026-01-31 09:30, gone 2026-01-01, tags a+b";
    assert_eq!(
        says(&desk.view()).join(", "),
        format!("All: 3, Seed, {SHOWN}, Full, {full}, New, {SHOWN}")
    );
    desk.verify();
}

#[test]
fn a_drill_and_its_rows_can_leave_columns_out() {
    let dir = tempfile::tempdir().unwrap();
    let drill = "drill \"Two\":\n    expect \"All\" == 1\n    human add(\"b\")\n    expect \"All\" == 2\n\npage ";
    let source = tasks(&["done: Bool = false"]).replace("page ", drill);
    let app = write(dir.path(), "tasks", &source);
    let seed = dir.path().join("tasks.seed.json");
    fs::write(&seed, r#"{"tasks":[{"id":1,"title":"a"}]}"#).unwrap();
    let (ok, report) = frag(&["--app", text(&app), "test"]);
    assert!(ok, "{report}");
    let (_, report) = frag(&["--app", text(&app), "check", "--json"]);
    assert_eq!(report["defaults"], json!({"tasks":{"done":false}}));
    // Without a default it still has to be there, and so does a right value.
    for (row, reason) in [
        (r#"{"id":1}"#, "Missing title"),
        (
            r#"{"id":1,"title":"a","done":null}"#,
            "Expected done to be Bool",
        ),
        (r#"{"id":1,"title":"a","don":true}"#, "Unexpected field don"),
    ] {
        fs::write(&seed, format!(r#"{{"tasks":[{row}]}}"#)).unwrap();
        fails(&["--app", text(&app), "check", "--json"], reason);
    }
}

/// Whoever writes the first rows leaves out the same columns as an `insert` can.
#[test]
fn the_first_rows_can_leave_out_what_can_be_none() {
    let dir = tempfile::tempdir().unwrap();
    let app = write(
        dir.path(),
        "hives",
        "app Hives\n\ntable hives { id: Int, name: Text, next: Date?, was: Date? = 2026-01-31 }\n\npage \"Hives\":\n    needs hives.read\n    metric \"No day\" hives.count(next: none)\n    metric \"Was\" hives.count(was: 2026-01-31)\n    metric \"Never\" hives.count(was: none)\n",
    );
    let seed =
        r#"{"hives":[{"id":1,"name":"a"},{"id":2,"name":"b","next":"2026-02-01","was":null}]}"#;
    fs::write(dir.path().join("hives.seed.json"), seed).unwrap();
    let mut desk = Desk::new(&dir.path().join("hives.sqlite"), &app, NOW);
    let metrics = json!({"No day":1,"Was":1,"Never":1});
    assert_eq!(desk.view()["metrics"], metrics);
    desk.verify();
}

#[test]
fn an_insert_can_say_otherwise() {
    let columns = &["left: Int = 2", "due: Date? = 2026-03-01"];
    for (given, shown) in [
        ("title: title", "left 2, due 2026-03-01"),
        ("title: title, due: none", "left 2"),
        (
            "title: title, left: left + 1, due: today()",
            "left 4, due 2026-03-02",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let source = tasks(columns).replace("insert(title: title)", &format!("insert({given})"));
        let source = source.replace("    tasks.insert", "    let left = 3\n    tasks.insert");
        let app = write(dir.path(), "tasks", &source);
        let mut desk = Desk::new(&dir.path().join("tasks.sqlite"), &app, NOW);
        desk.does("Add", json!({"title":"New"}));
        assert_eq!(
            says(&desk.view()).join(", "),
            format!("All: 1, New, {shown}")
        );
    }
}

#[test]
fn a_default_is_one_fixed_value() {
    let plain = tasks(&[]);
    let wrong = |column: &str| {
        let source = plain.replace("title: Text }", &format!("title: Text, {column} }}"));
        let error = compile(&source).expect_err(column);
        format!("{error:#}")
    };
    let fixed = "A default is one fixed value, such as `0`";
    for (column, reason) in [
        ("left: Int = 1 + 1", fixed),
        ("left: Int = len(\"a\")", fixed),
        ("since: Date = today()", fixed),
        ("left: Int = -(1)", fixed),
        ("left: Int = none", "Expected Int, got none"),
        ("left: Int = \"5\"", "Expected Int, got Text"),
        ("note: Text = \"{id}\"", "Unknown value id"),
        ("kind: Kind = Home", "Write `Kind.Home`."),
        ("kind: Kind = Kind.Other", "Kind"),
        (
            "left: Int default 0",
            "Write `=` before the default of a column",
        ),
        ("at: Time = 9:30", "two digits for the hour"),
        ("version: Revision = 1", "Expected Revision"),
    ] {
        let error = wrong(column);
        assert!(error.contains(reason), "{column}\n{error}");
    }
    for (old, new, reason) in [
        (
            "{ id: Int,",
            "{ id: Int = 1,",
            "The table picks the ID of a new row itself",
        ),
        (
            "add(title: Text)",
            "add(title: Text = \"\")",
            "Only a column of a table and a field of a form have a default",
        ),
        (
            "shelf: Int,",
            "shelf: Int = 1,",
            "Only a column of a table and a field of a form have a default",
        ),
        (
            "insert(title: title)",
            "insert()",
            "`tasks.insert` leaves out title: Text. Name each column, as in `title: …`.",
        ),
    ] {
        assert_eq!(plain.matches(old).count(), 1, "{old}");
        let error = format!("{:#}", compile(&plain.replace(old, new)).unwrap_err());
        assert!(error.contains(reason), "{new}\n{error}");
    }
    // A column can still have this name.
    compile(
        &tasks(&["default: Int = 1", "left: Int"])
            .replace("(title: title)", "(title: title, left: 1)"),
    )
    .unwrap();
}

/// A session of an app without those columns, with one task.
struct Live {
    dir: tempfile::TempDir,
    file: PathBuf,
}

impl Live {
    fn new(columns: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("live.sqlite");
        let app = write(dir.path(), "old", &tasks(columns));
        Desk::new(&file, &app, NOW).does("Add", json!({"title":"Old"}));
        Self { dir, file }
    }

    fn args(&self, columns: &[&str], more: &[&str]) -> Vec<String> {
        let app = write(self.dir.path(), "new", &tasks(columns));
        let args = ["--app", text(&app), "upgrade", text(&self.file)];
        args.iter()
            .chain(more)
            .map(|arg| (*arg).to_owned())
            .collect()
    }

    /// The report, and the page after the move and one more task.
    fn on(&self, columns: &[&str], more: &[&str]) -> (Value, String) {
        let args = self.args(columns, more);
        let args: Vec<_> = args.iter().map(String::as_str).collect();
        let report = approve(&args);
        assert_eq!(report["applied"], true, "{report}");
        let mut desk = Desk::again(&self.file, NOW);
        desk.does("Add", json!({"title":"New"}));
        desk.verify();
        (report, says(&desk.view())[1..].join(", "))
    }

    fn says(&self, columns: &[&str], more: &[&str], reason: &str) {
        let args = self.args(columns, more);
        let args: Vec<_> = args.iter().map(String::as_str).collect();
        fails(&args, reason);
    }
}

#[test]
fn an_update_gives_old_rows_the_default_of_a_new_column() {
    let live = Live::new(&[]);
    let (report, shown) = live.on(ALL, &[]);
    assert_eq!(shown, format!("Old, {SHOWN}, New, {SHOWN}"));
    assert_eq!(report["filled"]["tasks.left"], json!({"value":-3}));
    assert_eq!(report["differences"], json!([]), "{report}");
    let live = Live::new(&[]);
    let more = ["--fill", "tasks.left=9"];
    let (_, shown) = live.on(&["left: Int = 2", "done: Bool = false"], &more);
    assert_eq!(shown, "Old, left 9, done false, New, left 2, done false");
}

#[test]
fn a_default_never_changes_a_row_that_is_there() {
    let live = Live::new(&["left: Int = 2"]);
    let (report, shown) = live.on(&["left: Int = 5"], &[]);
    assert_eq!(report["filled"], json!({}));
    assert_eq!(shown, "Old, left 2, New, left 5");
    // It is another program, since people get something else from it.
    assert_ne!(report["from"], report["to"]);
    // So is one that has no default any more, with the same rows.
    let source = tasks(&["left: Int"]).replace("(title: title)", "(title: title, left: 7)");
    let app = write(live.dir.path(), "later", &source);
    let report = approve(&["--app", text(&app), "upgrade", text(&live.file)]);
    assert_eq!(report["applied"], true, "{report}");
    let mut desk = Desk::again(&live.file, NOW);
    assert_eq!(
        says(&desk.view())[1..].join(", "),
        "Old, left 2, New, left 5"
    );
}

#[test]
fn a_column_that_may_have_another_name_is_not_lost_to_a_default() {
    let live = Live::new(&["left: Int = 2"]);
    let new = &["rest: Int = 4"];
    live.says(new, &[], "--drop tasks.left --fill tasks.rest=@left");
    live.says(
        new,
        &["--drop", "tasks.left"],
        "or --fill 'tasks.rest=4' to start without it",
    );
    let keep = ["--drop", "tasks.left", "--fill", "tasks.rest=@left"];
    assert_eq!(live.on(new, &keep).1, "Old, rest 2, New, rest 4");
    // Somebody can have nothing there, which could mean something. So it asks,
    // and suggests what new rows get.
    let live = Live::new(&["due: Date?"]);
    let new = &["due: Date = 2026-04-01"];
    live.says(new, &[], "--fill 'tasks.due=2026-04-01'");
    let fill = ["--fill", "tasks.due=2026-04-01"];
    assert_eq!(
        live.on(new, &fill).1,
        "Old, due 2026-04-01, New, due 2026-04-01"
    );
}

/// A packaged app brings what its earlier releases decided.
#[test]
fn people_who_skip_releases_get_the_defaults_of_each() {
    let images: Vec<Image> = [
        &[][..],
        &["left: Int = 2"],
        &["left: Int = 3", "note: Text = \"a\""],
        &["left: Int = 3", "note: Text = \"b\"", "done: Bool = false"],
    ]
    .iter()
    .map(|columns| own(&tasks(columns)))
    .collect();
    let mut earlier = vec![];
    for (at, image) in images.iter().enumerate() {
        let plan = Plan {
            earlier: earlier.clone(),
            ..Plan::default()
        };
        let app = image.compile().unwrap();
        plan.covers(&app).unwrap();
        for (from, old) in images[..at].iter().enumerate() {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("live.sqlite");
            let app = write(dir.path(), "old", &old.source);
            Desk::new(&file, &app, NOW).does("Add", json!({"title":"Old"}));
            let moved = Database::bring_up(&file, image, &plan, 9, None).unwrap();
            assert!(matches!(moved, Moved::Updated));
            Database::verify(&file).unwrap();
            // What it would have got on the way.
            let shown = says(&Desk::again(&file, NOW).view())[1..].join(", ");
            let left = if from == 2 { 3 } else { 2 };
            let note = ", note a";
            let all = format!("Old, left {left}{note}, done false");
            let end = [
                0,
                all.find(note).unwrap(),
                all.find(", done").unwrap(),
                all.len(),
            ][at];
            assert_eq!(shown, all[..end], "from {from} to {at}");
        }
        earlier.push(Release::new(&app, &plan).unwrap());
    }
    // What it keeps about a release can be read again.
    let kept = serde_json::to_value(&earlier).unwrap();
    assert_eq!(kept[1]["defaults"], json!({"tasks":{"left":2}}));
    assert!(kept[0].get("defaults").is_none());
    let read: Vec<Release> = serde_json::from_value(kept).unwrap();
    assert_eq!(read, earlier);
    let fill = Plan {
        fills: [("tasks.note".into(), Fill::Value(json!("c")))].into(),
        ..Plan::default()
    };
    fill.covers(&images[3].compile().unwrap()).unwrap();
}
