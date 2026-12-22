//! Taking back the latest decisions. The past stays as it was, and every host,
//! copy and later program has to come to the same rows.
mod support;

use serde_json::{Value, json};
use shrapnel::room::{Reply, Role, storage::Database};
use std::{
    fs,
    path::{Path, PathBuf},
};
use support::{Desk, approve, frag, frag_at, image, says, text};

const SHELF: &str = r#"app Shelf

table books { id: Int, title: Text, lent: Bool, since: Date, luck: Int }

pub(web) spark add(title: Text):
    needs books.write
    require title != "" else "Give it a title."
    books.insert(title: title, lent: false, since: today(), luck: random(1, 1000000))

pub(web, agent) spark lend(id: Int):
    needs books.write
    books.update(id, lent: true, since: today())

pub(web) spark give(id: Int):
    needs books.write
    books.delete(id)

pub(web) spark look(id: Int):
    needs books.read
    let book = books.get(id)
    say book.title

page "Shelf":
    needs books.read
    metric "Books" books.count()
    for book in books:
        text "{book.id} {book.title} {book.lent} {book.since} {book.luck}"
        button "Lend" detail book.title -> lend(book.id)
        button "Give away" detail book.title -> give(book.id)
        button "Look" detail book.title -> look(book.id)
    form "Add" -> add:
        field title "Title"
"#;

fn shelf(dir: &Path) -> (PathBuf, PathBuf, Desk) {
    let (app, file) = (dir.join("shelf.shr"), dir.join("shelf.sqlite"));
    fs::write(&app, SHELF).unwrap();
    let mut desk = Desk::new(&file, &app, "2026-03-01T09:00:00");
    desk.does("Add", json!({"title":"Dune"}));
    desk.does("Add", json!({"title":"Emma"}));
    (app, file, desk)
}

/// Go to the rows of step `to`.
fn go(desk: &mut Desk, who: &str, role: Role, to: usize) -> Reply {
    let at = desk.view()["at"].clone();
    let id = format!("undo-{who}-{at}");
    let body =
        json!({"op":"change","room":"main","at":at,"id":id,"action":{"kind":"undo","to":to}});
    desk.ask(who, role, &body)
}

fn press(desk: &mut Desk, button: &str) -> Value {
    let view = desk.view();
    let to = view[button]["to"].as_u64();
    let to = to.unwrap_or_else(|| panic!("No {button} in {view}"));
    let reply = go(desk, "Ana", Role::Reviewer, to as usize);
    assert_eq!(reply.status, 200, "{}", reply.body);
    reply.body
}

fn back(desk: &mut Desk) -> Value {
    press(desk, "undo")
}

fn forth(desk: &mut Desk) -> Value {
    press(desk, "redo")
}

/// What the bar would undo and redo, such as `Lend Emma`.
fn bar(desk: &mut Desk) -> [String; 2] {
    let view = desk.view();
    ["undo", "redo"].map(|name| {
        let words = ["label", "detail"].map(|key| view[name][key].as_str().unwrap_or_default());
        words.join(" ").trim().to_owned()
    })
}

/// Nothing happens, whichever step they ask for.
fn cannot(desk: &mut Desk, who: &str, role: Role) -> Value {
    let before = desk.view();
    let at = before["at"].as_u64().unwrap() as usize;
    for to in 0..at.saturating_sub(1) {
        assert_ne!(go(desk, who, role, to).status, 200, "{to}");
    }
    let reply = go(desk, who, role, at - 1);
    assert_ne!(reply.status, 200, "{}", reply.body);
    let after = desk.view();
    assert_eq!((&after["at"], says(&after)), (&before["at"], says(&before)));
    reply.body
}

/// The file says the same to whoever checks it, in this process or a new one.
fn holds(file: &Path, mut desk: Desk) -> Desk {
    let (proof, page) = (desk.verify(), says(&desk.view()));
    let now = desk.now.clone();
    drop(desk);
    assert_eq!(Database::verify(file).unwrap(), proof);
    let mut desk = Desk::again(file, &now);
    assert_eq!(says(&desk.view()), page);
    desk
}

#[test]
fn an_undo_puts_the_rows_back_and_stays_in_the_history() {
    let dir = tempfile::tempdir().unwrap();
    let (_, file, mut desk) = shelf(dir.path());
    let full = says(&desk.view());
    desk.does("Give away/Dune", json!({}));
    let view = desk.view();
    assert_eq!(view["metrics"]["Books"], 1);
    let offer = json!({"to":2,"label":"Give away","detail":"Dune"});
    assert_eq!(view["undo"], offer);
    assert_eq!(view.get("redo"), None);

    let receipt = back(&mut desk);
    assert_eq!(receipt["event"]["kind"], "undone");
    assert_eq!(receipt["event"]["label"], "Give away");
    assert_eq!(receipt["revision"], 4);
    let view = desk.view();
    assert_eq!(says(&view), full);
    let kinds: Vec<_> = view["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| &step["kind"])
        .collect();
    assert_eq!(kinds, ["applied", "applied", "applied", "undone"]);
    assert_eq!(view["history"][3]["detail"], "Dune");
    // What they saw in between is still there to look at.
    let then = desk
        .ask("Ana", Role::Reviewer, &json!({"op":"view","at":3}))
        .body;
    assert_eq!(then["metrics"]["Books"], 1);
    assert_eq!(then.get("undo"), None);
    let mut desk = holds(&file, desk);

    // It can be done again, and taken back again.
    let offer = json!({"to":3,"label":"Give away","detail":"Dune"});
    assert_eq!(desk.view()["redo"], offer);
    assert_eq!(forth(&mut desk)["event"]["kind"], "redone");
    assert_eq!(desk.view()["metrics"]["Books"], 1);
    assert_eq!(desk.view().get("redo"), None);
    back(&mut desk);
    assert_eq!(says(&desk.view()), full);
    let mut desk = holds(&file, desk);

    // Something else takes the place of what was taken back.
    desk.does("Lend/Emma", json!({}));
    back(&mut desk);
    assert_eq!(says(&desk.view()), full);
    drop(desk);
    let (ok, told) = frag(&["history", text(&file)]);
    assert!(ok);
    let list = told["history"].as_array().unwrap();
    assert_eq!(list.last().unwrap()["kind"], "undone");
    assert_eq!(list.last().unwrap()["rows"][0]["now"]["lent"], false);
    let (_, told) = frag(&["history", text(&file), "--text"]);
    assert!(told.as_str().unwrap().contains("Undid: Lend"), "{told}");
}

#[test]
fn an_id_that_was_given_out_is_not_used_again() {
    let dir = tempfile::tempdir().unwrap();
    let (_, file, mut desk) = shelf(dir.path());
    desk.does("Add", json!({"title":"Iliad"}));
    let luck = |desk: &mut Desk| says(&desk.view()).last().unwrap().clone();
    let first = luck(&mut desk);
    back(&mut desk);
    assert_eq!(desk.view()["metrics"]["Books"], 2);
    let mut desk = holds(&file, desk);
    // Doing it again is another decision, with another number and another draw.
    desk.now = "2026-03-02T09:00:00".into();
    desk.does("Add", json!({"title":"Iliad"}));
    let second = luck(&mut desk);
    assert!(first.starts_with("3 Iliad false 2026-03-01 "), "{first}");
    assert!(second.starts_with("4 Iliad false 2026-03-02 "), "{second}");
    assert_ne!(first.rsplit(' ').next(), second.rsplit(' ').next());
    // Doing it again gives that very row, not a new one.
    desk.now = "2026-03-05T18:00:00".into();
    back(&mut desk);
    forth(&mut desk);
    assert_eq!(luck(&mut desk), second);
    assert_eq!(
        desk.view()["history"].as_array().unwrap().last().unwrap()["when"],
        "2026-03-05T18:00:00"
    );
    holds(&file, desk);
}

#[test]
fn every_step_goes_back_and_forward_again() {
    let dir = tempfile::tempdir().unwrap();
    let (_, file, mut desk) = shelf(dir.path());
    desk.does("Lend/Dune", json!({}));
    desk.does("Give away/Emma", json!({}));
    desk.now = "2026-03-02T09:00:00".into();
    desk.does("Add", json!({"title":"Iliad"}));
    let page = |desk: &mut Desk, at: usize| {
        let view = json!({"op":"view","at":at});
        says(&desk.ask("Ana", Role::Reviewer, &view).body)
    };
    let then: Vec<_> = (0..=5).map(|at| page(&mut desk, at)).collect();
    let names = ["", "Add", "Add", "Lend Dune", "Give away Emma", "Add", ""];

    // All the way back, as far as it goes, and forward again. It is the same for
    // whoever opens the file in between.
    for step in (0..5).rev() {
        let receipt = back(&mut desk);
        assert_eq!(receipt["event"]["kind"], "undone");
        assert_eq!(says(&desk.view()), then[step]);
        assert_eq!(bar(&mut desk), [names[step], names[step + 1]]);
        desk = holds(&file, desk);
    }
    only_there(
        &mut desk,
        "Go forward to step 1. There is nothing more to undo.",
    );
    for step in 1..=5 {
        let receipt = forth(&mut desk);
        assert_eq!(receipt["event"]["kind"], "redone");
        assert_eq!(says(&desk.view()), then[step]);
        assert_eq!(bar(&mut desk), [names[step], names[step + 1]]);
        desk = holds(&file, desk);
    }
    only_there(&mut desk, "Go back to step 4. There is nothing to redo.");

    // From the middle, something new. What was taken back is gone for good, and
    // the way back goes past that to the first step.
    for _ in 0..2 {
        back(&mut desk);
    }
    only_there(&mut desk, "Go back to step 2, or forward to step 4.");
    desk.does("Add", json!({"title":"Faust"}));
    assert_eq!(bar(&mut desk), ["Add", ""]);
    assert!(says(&desk.view()).last().unwrap().starts_with("4 Faust"));
    let mut desk = holds(&file, desk);
    for step in (0..=3).rev() {
        back(&mut desk);
        assert_eq!(says(&desk.view()), then[step]);
    }
    assert_eq!(bar(&mut desk), ["", "Add"]);
    let mut desk = holds(&file, desk);
    for _ in 0..4 {
        forth(&mut desk);
    }
    assert!(says(&desk.view()).last().unwrap().starts_with("4 Faust"));
    holds(&file, desk);
}

/// No step but the two on the buttons.
fn only_there(desk: &mut Desk, why: &str) {
    let view = desk.view();
    let at = view["at"].as_u64().unwrap() as usize;
    let offered = ["undo", "redo"].map(|name| view[name]["to"].as_u64());
    for to in (0..=at + 1).filter(|to| !offered.contains(&Some(*to as u64))) {
        let reply = go(desk, "Ana", Role::Reviewer, to);
        assert_eq!((reply.status, &reply.body["error"]), (409, &json!(why)));
    }
    assert_eq!(desk.view()["at"], at);
}

#[test]
fn it_goes_back_a_hundred_decisions() {
    let dir = tempfile::tempdir().unwrap();
    let (_, file, mut desk) = shelf(dir.path());
    for number in 0..110 {
        desk.does("Add", json!({"title":format!("Volume {number}")}));
    }
    let mut desk = holds(&file, desk);
    for _ in 0..100 {
        back(&mut desk);
    }
    assert_eq!(desk.view()["metrics"]["Books"], 12);
    assert_eq!(bar(&mut desk), ["", "Add"]);
    let mut desk = holds(&file, desk);
    for _ in 0..100 {
        forth(&mut desk);
    }
    assert_eq!(desk.view()["metrics"]["Books"], 112);
    holds(&file, desk);
}

#[test]
fn what_changed_nothing_is_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let (_, file, mut desk) = shelf(dir.path());
    desk.does("Lend/Dune", json!({}));
    desk.does("Look/Emma", json!({}));
    assert_eq!(bar(&mut desk), ["Lend Dune", ""]);
    // Nor does it end what can be done again. The same for a change to what was
    // there already.
    desk.does("Give away/Emma", json!({}));
    back(&mut desk);
    desk.does("Look/Emma", json!({}));
    desk.does("Lend/Dune", json!({}));
    assert_eq!(bar(&mut desk), ["Lend Dune", "Give away Emma"]);
    let mut desk = holds(&file, desk);
    forth(&mut desk);
    assert_eq!(desk.view()["metrics"]["Books"], 1);
    back(&mut desk);
    back(&mut desk);
    assert_eq!(bar(&mut desk), ["Add", "Lend Dune"]);
    assert!(says(&desk.view())[1].starts_with("1 Dune false"));
    holds(&file, desk);
}

#[test]
fn what_was_sent_stays() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("post.shr");
    let source = SHELF
        .replace(
            "pub(web) spark add",
            "signal Post.send(title: Text)\nsignal Post.try(title: Text)\nwire Post.try = preview\n\npub(web) spark add",
        )
        .replace(
            "    needs books.write\n    books.delete(id)",
            "    needs books.write, Post.send\n    let book = books.get(id)\n    emit Post.send(book.title)\n    books.delete(id)",
        )
        .replace(
            "    needs books.write\n    books.update(id, lent: true",
            "    needs books.write, Post.try\n    let book = books.get(id)\n    emit Post.try(book.title)\n    books.update(id, lent: true",
        );
    fs::write(&app, source).unwrap();
    let file = dir.path().join("post.sqlite");
    let mut desk = Desk::new(&file, &app, "2026-03-01T09:00:00");
    desk.does("Add", json!({"title":"Dune"}));
    desk.does("Add", json!({"title":"Emma"}));
    desk.does("Lend/Emma", json!({}));
    assert_eq!(bar(&mut desk), ["Lend Emma", ""]);
    desk.does("Give away/Dune", json!({}));
    assert_eq!(bar(&mut desk), ["", ""]);
    cannot(&mut desk, "Ana", Role::Reviewer);
    let mut desk = holds(&file, desk);
    desk.does("Add", json!({"title":"Iliad"}));
    back(&mut desk);
    assert_eq!(bar(&mut desk), ["", "Add"]);
    holds(&file, desk);
}

#[test]
fn only_whoever_made_the_latest_changes_can_undo_them() {
    let dir = tempfile::tempdir().unwrap();
    let (_, file, mut desk) = shelf(dir.path());
    let why = |body: Value| body["error"].as_str().unwrap().to_owned();
    let reason = why(cannot(&mut desk, "Ben", Role::Reviewer));
    assert_eq!(
        reason,
        "Ana made the latest change, so only Ana can undo it."
    );
    let ben = desk.ask("Ben", Role::Reviewer, &json!({"op":"view"})).body;
    assert_eq!(ben.get("undo"), None);
    for role in [Role::Agent, Role::Observer] {
        cannot(&mut desk, "Ana", role);
        assert_eq!(
            desk.ask("Ana", role, &json!({"op":"view"}))
                .body
                .get("undo"),
            None
        );
    }

    // Once somebody else did something, even a draft, it's too late.
    let body = json!({"op":"propose","at":2,"choice":1});
    assert_eq!(desk.ask("Bot", Role::Agent, &body).status, 200);
    assert_eq!(desk.view().get("undo"), None);
    assert!(
        why(cannot(&mut desk, "Ana", Role::Reviewer)).starts_with("There is nothing to undo here.")
    );
    // Nor does an approval go back this way. Its author read other rows.
    assert_eq!(desk.review("Ana", "approve", 3).status, 200);
    assert_eq!(desk.view().get("undo"), None);
    cannot(&mut desk, "Ana", Role::Reviewer);

    // A copy starts with its own step, and an empty session has none.
    let fork = json!({"op":"change","room":"main","at":2,"id":"fork","action":{"kind":"fork","name":"plan"}});
    assert_eq!(desk.ask("Ana", Role::Reviewer, &fork).status, 200);
    let early =
        json!({"op":"change","room":"plan","at":3,"id":"early","action":{"kind":"undo","to":1}});
    assert_eq!(desk.ask("Ana", Role::Reviewer, &early).status, 409);
    let far =
        json!({"op":"change","room":"main","at":2,"id":"far","action":{"kind":"undo","to":1}});
    assert_eq!(
        desk.ask("Ana", Role::Reviewer, &far).body["code"],
        "stale_checkpoint"
    );
    let start =
        json!({"op":"change","room":"main","at":0,"id":"start","action":{"kind":"undo","to":0}});
    let mut empty = Desk::new(
        &dir.path().join("empty.sqlite"),
        &dir.path().join("shelf.shr"),
        &desk.now,
    );
    assert_eq!(
        empty.ask("Ana", Role::Reviewer, &start).body["code"],
        "no_undo"
    );
    assert_eq!(empty.view().get("undo"), None);

    // Something that changed no row has nothing to go back to, and what
    // somebody else did in between is the end of the way back.
    let mut desk = holds(&file, desk);
    desk.does("Look/Emma", json!({}));
    assert_eq!(bar(&mut desk), ["", ""]);
    desk.does("Lend/Emma", json!({}));
    let view = desk.view();
    let body = json!({"op":"change","room":"main","at":view["at"],"id":"ben","offer":view["choices"][0]["offer"],
        "action":{"kind":"choose","choice":1}});
    assert_eq!(desk.ask("Ben", Role::Reviewer, &body).status, 200);
    assert_eq!(bar(&mut desk), ["", ""]);
    cannot(&mut desk, "Ana", Role::Reviewer);
    desk.does("Give away/Emma", json!({}));
    back(&mut desk);
    assert_eq!(bar(&mut desk), ["", "Give away Emma"]);
    holds(&file, desk);
}

#[test]
fn a_lost_reply_never_undoes_twice() {
    let dir = tempfile::tempdir().unwrap();
    let (_, file, mut desk) = shelf(dir.path());
    let body =
        json!({"op":"change","room":"main","at":2,"id":"once","action":{"kind":"undo","to":1}});
    for reused in [false, true] {
        let reply = desk.ask("Ana", Role::Reviewer, &body);
        assert_eq!(reply.status, 200, "{}", reply.body);
        assert_eq!(reply.body["reused"], reused);
        assert_eq!(desk.view()["metrics"]["Books"], 1);
        desk = holds(&file, desk);
    }
}

#[test]
fn a_draft_reads_the_rows_it_was_written_for_again() {
    let dir = tempfile::tempdir().unwrap();
    let (_, file, mut desk) = shelf(dir.path());
    // Lending Emma, as an agent would. Then Ana lends it herself.
    let body = json!({"op":"propose","at":2,"choice":2});
    assert_eq!(desk.ask("Bot", Role::Agent, &body).status, 200);
    let status = |desk: &mut Desk| desk.view()["reviews"][0]["status"].clone();
    assert_eq!(status(&mut desk), "ready");
    desk.does("Lend/Emma", json!({}));
    assert_eq!(status(&mut desk), "stale");
    back(&mut desk);
    assert_eq!(status(&mut desk), "ready");
    assert_eq!(desk.review("Ana", "approve", 3).status, 200);
    let mut desk = holds(&file, desk);
    assert!(
        says(&desk.view())
            .iter()
            .any(|line| line.starts_with("2 Emma true"))
    );
}

#[test]
fn a_recording_and_a_fork_take_an_undo_along() {
    let dir = tempfile::tempdir().unwrap();
    let (app, file, mut desk) = shelf(dir.path());
    desk.does("Give away/Emma", json!({}));
    back(&mut desk);
    let fork = json!({"op":"change","room":"main","at":4,"id":"fork","action":{"kind":"fork","name":"plan"}});
    assert_eq!(desk.ask("Ana", Role::Reviewer, &fork).status, 200);
    let plan = desk
        .ask("Ana", Role::Reviewer, &json!({"op":"view","room":"plan"}))
        .body;
    assert_eq!(says(&plan), says(&desk.view()));
    let saved = dir.path().join("recording.json");
    fs::write(&saved, desk.recording().to_string()).unwrap();
    let out = dir.path().join("out.sqlite");
    let proof = Database::restore_recording(&saved, &out, image(&app), None).unwrap();
    assert_eq!(proof, desk.verify());
    let mut copy = Desk::again(&out, &desk.now);
    assert_eq!(says(&copy.view()), says(&desk.view()));
    // Both go on the same way.
    for desk in [&mut copy, &mut desk] {
        desk.does("Add", json!({"title":"Iliad"}));
        back(desk);
        desk.does("Add", json!({"title":"Faust"}));
        assert!(says(&desk.view()).last().unwrap().starts_with("4 Faust"));
    }
    holds(&file, desk);
    holds(&out, copy);
}

#[test]
fn another_program_goes_back_to_its_own_rows() {
    let dir = tempfile::tempdir().unwrap();
    let (_, file, mut desk) = shelf(dir.path());
    desk.does("Lend/Dune", json!({}));
    desk.does("Give away/Emma", json!({}));
    back(&mut desk);
    let lent = says(&desk.view());
    drop(desk);

    // Nothing that a person sees is different.
    let write = |name: &str, source: String| {
        let file = dir.path().join(name);
        fs::write(&file, source).unwrap();
        file
    };
    let same = write(
        "same.shr",
        SHELF.replace("book in books:", "book in books by id:"),
    );
    let (_, report) = frag(&["--app", text(&same), "compare", "--from", text(&file)]);
    assert_eq!(report["matches"], true, "{report}");
    assert_eq!(report["matched_events"], 5);
    // On the fix the same history ends in other rows, also behind the undo.
    let other = write("other.shr", SHELF.replace("lent: false", "lent: true"));
    let (_, report) = frag(&["--app", text(&other), "compare", "--from", text(&file)]);
    assert_eq!(report["matches"], false);
    let keeps = SHELF.replace("books.delete(id)", "books.update(id, luck: 0)");
    let keeps = write("keeps.shr", keeps);
    let (_, preview) = frag(&["--app", text(&keeps), "upgrade", text(&file), "--json"]);
    assert_eq!(preview["decisions_checked"], 4, "{preview}");
    // Giving Emma away comes out differently now. But that was undone.
    let differences = preview["differences"].as_array().unwrap();
    assert_eq!(differences.len(), 1, "{preview}");
    assert_eq!(differences[0]["seq"], 4);
    assert_eq!(preview["if_it_had_always_run"], json!([]), "{preview}");

    // An update is a step of its own, and there is no way back over it.
    let wider = SHELF
        .replace("luck: Int }", "luck: Int, shelf: Text }")
        .replace(
            "luck: random(1, 1000000))",
            "luck: random(1, 1000000), shelf: \"A\")",
        );
    let wider = write("wider.shr", wider);
    let report = approve(&[
        "--app",
        text(&wider),
        "upgrade",
        text(&file),
        "--fill",
        "books.shelf=\"A\"",
    ]);
    assert_eq!(report["applied"], true, "{report}");
    let mut desk = Desk::again(&file, "2026-03-03T09:00:00");
    assert_eq!(says(&desk.view()), lent);
    assert_eq!(desk.view().get("undo"), None);
    cannot(&mut desk, "Ana", Role::Reviewer);
    desk.does("Give away/Dune", json!({}));
    back(&mut desk);
    assert_eq!(says(&desk.view()), lent);
    holds(&file, desk);
    let (ok, found) = frag_at(
        "2026-03-03",
        &["--app", text(&file), "hunt", "--tries", "2000"],
    );
    assert!(ok, "{found}");
}

#[test]
fn a_report_says_that_something_was_undone() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("shelf.shr");
    let broken = SHELF.replace(
        "books.delete(id)",
        "books.update(id, luck: 1 / (books.count() - 2))",
    );
    fs::write(&app, broken).unwrap();
    let file = dir.path().join("shelf.sqlite");
    let mut desk = Desk::new(&file, &app, "2026-03-01T09:00:00");
    for title in ["Dune", "Emma", "Iliad"] {
        desk.does("Add", json!({"title":title}));
    }
    back(&mut desk);
    desk.refuses("Give away/Emma", json!({}), "Division by zero");
    drop(desk);
    let out = dir.path().join("report.json");
    let (ok, made) = frag(&["report", text(&file), "1", "--out", text(&out)]);
    assert!(ok, "{made}");
    let report: Value = serde_json::from_str(&fs::read_to_string(&out).unwrap()).unwrap();
    let before = report["before"].as_array().unwrap();
    assert_eq!(before.last().unwrap(), &json!({"action":"undo"}));
    let (ok, again) = frag(&["reproduce", text(&out), "--text"]);
    assert!(ok, "{again}");
    assert!(
        again
            .as_str()
            .unwrap()
            .contains("It fails the same way here"),
        "{again}"
    );
}

/// These rows were fine on the day that they were there.
#[test]
fn rows_that_the_page_cannot_show_stay_away() {
    let dir = tempfile::tempdir().unwrap();
    let (app, file) = (
        dir.path().join("shelf.shr"),
        dir.path().join("shelf.sqlite"),
    );
    let fussy = SHELF.replace(
        "{book.luck}\"",
        "{book.luck} {1 / (1 - (today() - book.since))}\"",
    );
    fs::write(&app, fussy).unwrap();
    let mut desk = Desk::new(&file, &app, "2026-03-01T09:00:00");
    desk.does("Add", json!({"title":"Dune"}));
    desk.does("Give away/Dune", json!({}));
    desk.now = "2026-03-02T09:00:00".into();
    let reply = go(&mut desk, "Ana", Role::Reviewer, 1);
    assert_eq!(reply.status, 422, "{}", reply.body);
    assert_eq!(desk.view()["at"], 2);
    // The day after, it works again.
    desk.now = "2026-03-03T09:00:00".into();
    back(&mut desk);
    let mut desk = holds(&file, desk);
    assert_eq!(bar(&mut desk), ["Add", "Give away Dune"]);
}

#[test]
fn a_step_from_a_newer_version_is_named_as_one() {
    let dir = tempfile::tempdir().unwrap();
    let (_, file, mut desk) = shelf(dir.path());
    back(&mut desk);
    drop(desk);
    let db = rusqlite::Connection::open(&file).unwrap();
    // What this version writes tells an earlier one what it is.
    let kind: String = db
        .query_row(
            "SELECT json_extract(event,'$.request.action.kind') FROM turns WHERE seq=3",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(kind, "undo_from_a_newer_version");
    db.execute(
        "UPDATE turns SET event=json_set(event,'$.request.action.kind','merge') WHERE seq=3",
        [],
    )
    .unwrap();
    drop(db);
    let error = format!("{:#}", Database::reopen(&file).err().unwrap());
    assert!(
        error.starts_with("This was last used with a newer version"),
        "{error}"
    );
    assert!(
        error.contains("Invalid session event 3: unknown variant `merge`"),
        "{error}"
    );
}

#[test]
fn a_drill_presses_undo_and_redo() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("shelf.shr");
    let drill = |steps: &str| {
        let steps = steps.replace("; ", "\n    ");
        let source = format!("{SHELF}\ndrill \"Back\":\n    {steps}\n");
        fs::write(&app, source).unwrap();
        frag(&["--app", text(&app), "test"])
    };
    let passes = drill(
        "human add(\"Dune\"); human add(\"Emma\"); human give(1); human undo; expect \"Dune\"; human look(2); human undo; expect not \"Emma\"; human redo; human redo; expect not \"Dune\"; human undo; human add(\"Iliad\"); expect \"Books\" == 3; expect \"3 Iliad\"",
    );
    assert!(passes.0, "{}", passes.1);
    // It is a session like any other, also for the next program.
    let file = dir.path().join("back.sqlite");
    let recorded = frag(&["--app", text(&app), "record", "Back", "--out", text(&file)]);
    assert!(recorded.0, "{}", recorded.1);
    assert!(Database::verify(&file).is_ok());
    let same = frag(&["--app", text(&app), "compare", "--from", text(&file)]);
    assert!(same.0, "{}", same.1);

    // An action of that name always had its brackets, and it still wins.
    let own = "pub(web) spark undo(id: Int):\n    needs books.write\n    books.delete(id)\n\npage";
    let named = SHELF.replacen("page", own, 1).replace(
        "        button \"Look\"",
        "        button \"Undo\" -> undo(book.id)\n        button \"Look\"",
    );
    let steps = "human add(\"Dune\")\n    human undo(1)\n    human undo\n    expect \"Dune\"";
    fs::write(&app, format!("{named}\ndrill \"Own\":\n    {steps}\n")).unwrap();
    let passes = frag(&["--app", text(&app), "test"]);
    assert!(passes.0, "{}", passes.1);

    for (steps, why) in [
        (
            "human look(1); human undo; expect \"Dune\"",
            "The page doesn't offer look(id: 1)",
        ),
        (
            "human undo; expect \"Books\" == 0",
            "Drill Back, step 1: There is nothing to undo at this point. A person can undo their own latest decisions, if they changed a row.",
        ),
        (
            "human add(\"Dune\"); human redo; expect \"Dune\"",
            "Drill Back, step 2: There is nothing to redo at this point.",
        ),
        (
            "human add(\"Dune\"); agent lend(1); approve; human undo; expect \"Dune\"",
            "Drill Back, step 4: There is nothing to undo at this point.",
        ),
        (
            "agent undo; expect \"Books\" == 0",
            "An agent has nothing to undo, because its decisions are drafts. Only a person does, as in `human undo`",
        ),
        (
            "undo; expect \"Books\" == 0",
            "Say who does it, as in `human undo`.",
        ),
    ] {
        let (passed, said) = drill(steps);
        assert!(!passed && said.to_string().contains(why), "{steps}\n{said}");
    }
}
