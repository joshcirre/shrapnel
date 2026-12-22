//! A deleted row is gone for good: nothing that pointed at it finds another
//! row in its place, in no copy of the session and after no change to it.
mod support;

use serde_json::json;
use shrapnel::room::{Role, storage::Database};
use std::{
    fs,
    path::{Path, PathBuf},
};
use support::{Desk, approve, frag, image, says, text};

const SHELF: &str = r#"app Shelf

table books { id: Int, title: Text, after: Int }
table pages { id: Int, book: Int, n: Int }

pub(web) spark add(title: Text):
    needs books.write, pages.write
    let id = books.insert(title: title, after: 0)
    for n in [1, 2]:
        pages.insert(book: id, n: n)

pub(web) spark drop(id: Int):
    needs books.write, pages.write
    for page in pages where page.book == id:
        pages.delete(page.id)
    books.delete(id)

pub(web) spark swap(id: Int):
    needs books.write
    let book = books.get(id)
    books.delete(id)
    let fresh = books.insert(title: "{book.title}+", after: id)
    books.update(fresh, after: book.id)

pub(web) spark renew():
    needs books.write
    for book in books by id desc:
        books.delete(book.id)
        if book.id % 2 == 0:
            books.insert(title: "{book.title}*", after: book.id)

pub(web) spark brief():
    needs books.write
    let id = books.insert(title: "Gone", after: 0)
    books.delete(id)

pub(web) spark twice(id: Int):
    needs books.write
    books.delete(id)
    books.delete(id)

pub(web) spark late(id: Int):
    needs books.write
    books.delete(id)
    books.update(id, after: 1)

pub(web) spark exact(id: Int):
    needs books.write
    books.insert(id: id, title: "Number {id}", after: 0)

pub(web, agent) draft ask(title: Text):
    needs books.write
    books.insert(title: title, after: 0)

pub(web, agent) draft remove(id: Int):
    needs books.write
    books.delete(id)

page "Shelf":
    needs books.read, pages.read
    metric "Pages" pages.count()
    for book in books:
        text "{book.id} {book.title} {book.after}"
        button "Drop" detail book.title -> drop(book.id)
        button "Swap" detail book.title -> swap(book.id)
        button "Twice" detail book.title -> twice(book.id)
        button "Late" detail book.title -> late(book.id)
        button "Ask to remove" detail book.title -> remove(book.id)
    button "Renew" -> renew()
    button "Brief" -> brief()
    form "Add" -> add:
        field title "Title"
    form "Exact" -> exact:
        field id "Number"
    form "Ask for" -> ask:
        field title "Title"
"#;

const NOW: &str = "2026-03-01T09:00:00";

fn write(dir: &Path, name: &str, source: &str) -> PathBuf {
    let file = dir.join(format!("{name}.shr"));
    fs::write(&file, source).unwrap();
    file
}

fn books(desk: &mut Desk) -> String {
    let lines = says(&desk.view());
    let books = lines.iter().filter(|line| !line.starts_with("Pages"));
    books.cloned().collect::<Vec<_>>().join(", ")
}

/// Three books on the shelf, of which the last is gone again.
fn shelf(dir: &Path) -> (PathBuf, Desk) {
    let file = dir.join("shelf.sqlite");
    let mut desk = Desk::new(&file, &write(dir, "shelf", SHELF), NOW);
    for title in ["Dune", "Emma", "Odes"] {
        desk.does("Add", json!({"title":title}));
    }
    desk.does("Drop/Odes", json!({}));
    assert_eq!(books(&mut desk), "1 Dune 0, 2 Emma 0");
    assert_eq!(desk.view()["metrics"]["Pages"], 4);
    (file, desk)
}

/// The session verifies here and in a file that is opened again.
fn holds(file: &Path, mut desk: Desk) -> Desk {
    let (proof, page) = (desk.verify(), books(&mut desk));
    drop(desk);
    assert_eq!(Database::verify(file).unwrap(), proof);
    let mut desk = Desk::again(file, NOW);
    assert_eq!(books(&mut desk), page);
    desk
}

#[test]
fn an_id_is_never_used_again() {
    let dir = tempfile::tempdir().unwrap();
    let (file, desk) = shelf(dir.path());
    let mut desk = holds(&file, desk);
    desk.does("Add", json!({"title":"Iliad"}));
    assert_eq!(books(&mut desk), "1 Dune 0, 2 Emma 0, 4 Iliad 0");

    // One out of the middle, then the last, then all of them.
    desk.does("Drop/Emma", json!({}));
    desk.does("Drop/Iliad", json!({}));
    let mut desk = holds(&file, desk);
    desk.does("Drop/Dune", json!({}));
    let mut desk = holds(&file, desk);
    assert_eq!(books(&mut desk), "");
    desk.does("Brief", json!({}));
    let mut desk = holds(&file, desk);
    desk.does("Add", json!({"title":"Faust"}));
    assert_eq!(books(&mut desk), "6 Faust 0", "5 was there for a moment");
    holds(&file, desk);
}

#[test]
fn rows_come_and_go_within_one_decision() {
    let dir = tempfile::tempdir().unwrap();
    let (file, mut desk) = shelf(dir.path());
    desk.does("Swap/Emma", json!({}));
    assert_eq!(books(&mut desk), "1 Dune 0, 4 Emma+ 2");
    desk.does("Swap/Dune", json!({}));
    assert_eq!(books(&mut desk), "4 Emma+ 2, 5 Dune+ 1");
    // The loop goes over the rows of when it began, not over the new ones.
    desk.does("Renew", json!({}));
    assert_eq!(books(&mut desk), "6 Emma+* 4");
    let mut desk = holds(&file, desk);

    // All or nothing.
    desk.refuses("Twice/Emma+*", json!({}), "Missing books #6");
    desk.refuses("Late/Emma+*", json!({}), "Missing books #6");
    assert_eq!(books(&mut desk), "6 Emma+* 4");
    desk.does("Add", json!({"title":"Faust"}));
    assert_eq!(books(&mut desk), "6 Emma+* 4, 7 Faust 0");
    holds(&file, desk);
}

#[test]
fn a_chosen_id_moves_the_count_along() {
    let dir = tempfile::tempdir().unwrap();
    let (file, mut desk) = shelf(dir.path());
    desk.does("Exact", json!({"id":3}));
    desk.refuses("Exact", json!({"id":3}), "already exists");
    desk.does("Exact", json!({"id":40}));
    desk.does("Exact", json!({"id":-5}));
    desk.does("Add", json!({"title":"Iliad"}));
    assert_eq!(
        books(&mut desk),
        "-5 Number -5 0, 1 Dune 0, 2 Emma 0, 3 Number 3 0, 40 Number 40 0, 41 Iliad 0"
    );
    desk.does("Drop/Iliad", json!({}));
    desk.does("Drop/Number 40", json!({}));
    desk.does("Exact", json!({"id":9007199254740991_i64}));
    desk.refuses(
        "Add",
        json!({"title":"Faust"}),
        "books has no ID left for another row",
    );
    desk.does("Drop/Number 9007199254740991", json!({}));
    let mut desk = holds(&file, desk);
    desk.refuses(
        "Add",
        json!({"title":"Faust"}),
        "books has no ID left for another row",
    );
    desk.refuses("Exact", json!({"id":9007199254740992_i64}), "whole number");
    holds(&file, desk);
}

#[test]
fn a_restored_recording_and_a_fork_count_on() {
    let dir = tempfile::tempdir().unwrap();
    let (file, mut desk) = shelf(dir.path());
    let recording = dir.path().join("recording.json");
    fs::write(&recording, desk.recording().to_string()).unwrap();
    let out = dir.path().join("out.sqlite");
    let app = image(&dir.path().join("shelf.shr"));
    let proof = Database::restore_recording(&recording, &out, app, None).unwrap();
    assert_eq!(proof, desk.verify());
    let mut copy = Desk::again(&out, NOW);
    copy.does("Add", json!({"title":"Iliad"}));
    assert_eq!(books(&mut copy), "1 Dune 0, 2 Emma 0, 4 Iliad 0");

    let at = desk.view()["at"].clone();
    let fork = json!({"op":"change","room":"main","at":at,"id":"fork","action":{"kind":"fork","name":"plan"}});
    assert_eq!(desk.ask("Ana", Role::Reviewer, &fork).status, 200);
    let view = desk
        .ask("Ana", Role::Reviewer, &json!({"op":"view","room":"plan"}))
        .body;
    let add = view["choices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|choice| choice["label"] == "Add")
        .unwrap();
    let add = json!({"op":"change","room":"plan","at":view["at"],"id":"add",
        "action":{"kind":"choose","choice":add["number"],"fields":{"title":"Faust"}}});
    let reply = desk.ask("Ana", Role::Reviewer, &add);
    assert_eq!(reply.status, 200, "{}", reply.body);
    let plan = desk
        .ask("Ana", Role::Reviewer, &json!({"op":"view","room":"plan"}))
        .body;
    assert!(
        says(&plan).contains(&"4 Faust 0".into()),
        "{:?}",
        says(&plan)
    );
    holds(&file, desk);
}

#[test]
fn an_upgrade_and_a_revert_count_on() {
    let dir = tempfile::tempdir().unwrap();
    let (file, desk) = shelf(dir.path());
    drop(desk);
    let newer = SHELF
        .replace("after: Int }", "after: Int, shelf: Text }")
        .replace("after: 0)", "after: 0, shelf: \"A\")")
        .replace("after: id)", "after: id, shelf: \"A\")")
        .replace("after: book.id)", "after: book.id, shelf: \"A\")");
    let newer = write(dir.path(), "newer", &newer);
    let report = approve(&[
        "--app",
        text(&newer),
        "upgrade",
        text(&file),
        "--fill",
        "books.shelf=\"B\"",
    ]);
    assert_eq!(report["applied"], true, "{report}");
    let mut desk = Desk::again(&file, NOW);
    desk.does("Add", json!({"title":"Iliad"}));
    assert_eq!(books(&mut desk), "1 Dune 0, 2 Emma 0, 4 Iliad 0");
    desk.does("Drop/Iliad", json!({}));
    drop(holds(&file, desk));
    let report = approve(&["revert", text(&file), "--drop", "books.shelf"]);
    assert_eq!(report["applied"], true, "{report}");
    let mut desk = Desk::again(&file, NOW);
    desk.does("Add", json!({"title":"Faust"}));
    assert_eq!(books(&mut desk), "1 Dune 0, 2 Emma 0, 5 Faust 0");
    holds(&file, desk);
}

#[test]
fn a_draft_never_lands_on_another_row() {
    let dir = tempfile::tempdir().unwrap();
    let (file, mut desk) = shelf(dir.path());
    desk.does("Ask to remove/Emma", json!({}));
    desk.does("Drop/Emma", json!({}));
    desk.does("Exact", json!({"id":2}));
    let review = desk.view()["reviews"][0].clone();
    assert_eq!(review["status"], "stale", "{review}");
    assert_eq!(desk.review("Ben", "approve", 5).status, 409);
    assert_eq!(books(&mut desk), "1 Dune 0, 2 Number 2 0");
    assert_eq!(desk.review("Ben", "reject", 5).status, 200);
    desk.does("Ask for", json!({"title":"Iliad"}));
    let at = desk.view()["at"].as_u64().unwrap() as usize;
    assert_eq!(desk.review("Ben", "approve", at).status, 200);
    assert_eq!(books(&mut desk), "1 Dune 0, 2 Number 2 0, 4 Iliad 0");
    holds(&file, desk);
}

/// Somebody looks at a book while another person takes it off the shelf.
#[test]
fn a_button_for_a_deleted_row_is_out_of_date() {
    let dir = tempfile::tempdir().unwrap();
    let (file, mut desk) = shelf(dir.path());
    let swap = desk.offer("Swap/Emma", json!({}));
    desk.does("Drop/Emma", json!({}));
    let reply = desk.ask("Ben", Role::Reviewer, &swap);
    assert_eq!(
        (reply.status, &reply.body["code"]),
        (409, &json!("stale_checkpoint")),
        "{}",
        reply.body
    );
    let old = desk
        .ask("Ben", Role::Reviewer, &json!({"op":"view","at":3}))
        .body;
    assert!(says(&old).contains(&"2 Emma 0".into()));
    holds(&file, desk);
}

#[test]
fn a_branch_of_a_workspace_keeps_count_for_itself() {
    let dir = tempfile::tempdir().unwrap();
    let source = r#"app Notes

table notes { id: Int, text: Text }

pub(cli) spark add(text: Text):
    needs notes.write
    notes.insert(text: text)

pub(cli) spark drop(id: Int):
    needs notes.write
    notes.delete(id)
"#;
    let app = write(dir.path(), "notes", source);
    let file = dir.path().join("notes.sqlite");
    let run = |args: &[&str]| frag(&[&["--app", text(&app), "--db", text(&file)], args].concat());
    let does = |args: &[&str]| {
        let (ok, report) = run(args);
        assert!(ok, "{args:?}: {report}");
        report
    };
    let notes = |branch: &str| {
        let state = does(&["state", branch])["state"]["notes"].clone();
        let rows = state
            .as_object()
            .unwrap()
            .iter()
            .filter(|(key, _)| *key != "last");
        let rows =
            rows.map(|(id, row)| format!("{id} {}", row["fields"]["text"].as_str().unwrap()));
        rows.collect::<Vec<_>>().join(", ")
    };
    for text in ["a", "b", "c"] {
        does(&["call", "add", &json!({"text":text}).to_string()]);
    }
    does(&["call", "drop", r#"{"id":3}"#]);
    does(&["fork", "plan"]);
    does(&["call", "add", r#"{"text":"d"}"#, "--branch", "plan"]);
    does(&["call", "drop", r#"{"id":1}"#, "--branch", "plan"]);
    assert_eq!(
        (notes("plan"), notes("main")),
        ("2 b, 4 d".into(), "1 a, 2 b".into())
    );
    let proposals: Vec<_> = does(&["history", "plan"])
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| !event["entry"].is_null())
        .map(|event| event["id"].to_string())
        .collect();
    assert_eq!(proposals.len(), 2, "{proposals:?}");
    does(&["apply", "plan", &proposals[1]]);
    assert_eq!(notes("main"), "2 b");
    // Meanwhile 4 came and went on main, so it can't become d there.
    does(&["call", "add", r#"{"text":"e"}"#]);
    does(&["call", "drop", r#"{"id":4}"#]);
    let (ok, report) = run(&["apply", "plan", &proposals[0]]);
    assert!(!ok, "{report}");
    does(&["call", "add", r#"{"text":"f"}"#]);
    assert_eq!(notes("main"), "2 b, 5 f");
}

/// Both were shown the ID that only one of them can get.
#[test]
fn two_drafts_for_a_new_row_cannot_both_be_approved() {
    let dir = tempfile::tempdir().unwrap();
    let (file, mut desk) = shelf(dir.path());
    for (who, title) in [("Cleo", "Iliad"), ("Dora", "Faust")] {
        let ask = desk.offer("Ask for", json!({"title":title}));
        assert_eq!(desk.ask(who, Role::Reviewer, &ask).status, 200);
    }
    assert_eq!(desk.review("Ben", "approve", 5).status, 200);
    let reply = desk.review("Ben", "approve", 6);
    let reason =
        "books #4 changed since the proposal, because somebody added it. Propose this again.";
    assert_eq!((reply.status, &reply.body["error"]), (409, &json!(reason)));
    let ask = desk.offer("Ask for", json!({"title":"Faust"}));
    assert_eq!(desk.ask("Dora", Role::Reviewer, &ask).status, 200);
    assert_eq!(desk.review("Ben", "approve", 8).status, 200);
    assert_eq!(books(&mut desk), "1 Dune 0, 2 Emma 0, 4 Iliad 0, 5 Faust 0");
    holds(&file, desk);
}
