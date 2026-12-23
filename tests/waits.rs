//! A fuse that a page starts. Each thing it waits for is a row there, somebody
//! answers with a button or a form, and nothing counts before it is done.
mod support;

use serde_json::{Value, json};
use shrapnel::{
    language::compile,
    room::{Actor, Request, Role, Through},
    runtime::{Clock, Row},
};
use std::{
    fs,
    path::{Path, PathBuf},
};
use support::{Desk, frag, says, text};

const DESK: &str = r#"app Desk

table tasks:
    id: Int
    title: Text
    person: Text = ""
    by: Text = ""

struct Pick:
    name: Text

signal Ask.suggest(title: Text) -> Pick
signal Ask.approve(title: Text, name: Text) -> Bool
signal Mail.send(to: Text)

wire Ask.suggest = model "Pick a person for this task."
wire Ask.approve = approval
wire Mail.send = outbox

enum Reason:
    Taken

pub(web) fuse assign(task_id: Int) needs tasks.write, Ask.suggest, Ask.approve, Mail.send fails { Reason }:
    let task = tasks.get(task_id)
    pick <- Ask.suggest(task.title)
    require pick.name != "" else "Somebody has to do it."
    say "{pick.name} it is, if that is fine."
    ok <- Ask.approve(task.title, pick.name)
    if task.person != "":
        fail Reason.Taken
    tasks.update(task_id, person: pick.name, by: me())
    emit Mail.send(pick.name)
    say "{pick.name} has it."

pub(web) spark add(title: Text) needs tasks.write:
    tasks.insert(title: title)

pub(web) spark rename(id: Int, title: Text) needs tasks.write:
    tasks.update(id, title: title)

pub(web) spark take(id: Int) needs tasks.write:
    tasks.update(id, person: "Eve")

pub(web) spark withdraw(id: Int) needs assign.approve.write:
    assign.approve.delete(id)

page "Desk":
    text "{assign.suggest.count()} and {assign.approve.count()}"
    for one in assign.suggest:
        form "Suggest" -> assign.suggest:
            bind id = one.id
            field name "Name"
    for one in assign.approve:
        text "Give {one.title} to {one.name}?"
        button "Yes" -> assign.approve(one.id, true)
        button "No" -> assign.approve(one.id, false)
        button "Withdraw" -> withdraw(one.id)
    for task in tasks:
        text "{task.title}: {task.person} by {task.by}"
        button "Assign" -> assign(task.id)
        button "Take" -> take(task.id)
        form "Rename" -> rename:
            bind id = task.id
            field title "Title" default task.title
    form "Add" -> add:
        field title "Title"
"#;

fn save(dir: &Path, name: &str, source: &str) -> PathBuf {
    let file = dir.join(name);
    fs::write(&file, source).unwrap();
    file
}

/// A task that Ana wants somebody for, up to the question whether it's Maya.
fn asked(dir: &Path) -> Desk {
    let app = save(dir, "desk.shr", DESK);
    let mut desk = Desk::new(&dir.join("desk.sqlite"), &app, "2026-03-01T09:00:00");
    desk.does("Add", json!({"title":"Fix login"}));
    desk.does("Assign", json!({}));
    assert_eq!(says(&desk.view())[0], "1 and 0");
    let said = desk.does("Suggest", json!({"name":"Maya"}))["said"].clone();
    assert_eq!(said, json!(["Maya it is, if that is fine."]));
    assert_eq!(
        says(&desk.view())[..2],
        ["0 and 1", "Give Fix login to Maya?"]
    );
    desk
}

fn task(desk: &mut Desk) -> String {
    says(&desk.view()).pop().unwrap()
}

/// Give the reply that a host got for the first question that is open.
fn host(desk: &mut Desk, reply: Value) -> (u16, Value) {
    let asked = desk.db.asked().remove(0);
    let mut args: Row = serde_json::from_value(reply).unwrap();
    args.insert("id".into(), asked.id.into());
    let call = Request::Call {
        room: asked.room,
        action: asked.name,
        args,
        id: None,
        through: Through::Answer,
    };
    let clock = Clock {
        now: "2026-03-01T09:00:00".into(),
        seed: 1,
    };
    let reply = desk.db.at(clock).dispatch(&Actor::model(), call).unwrap();
    (reply.status, reply.body)
}

#[test]
fn a_yes_does_it_and_somebody_else_can_give_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut desk = asked(dir.path());
    // Nothing of it is there yet, and another day it goes on as it was.
    assert_eq!(task(&mut desk), "Fix login:  by ");
    let mut desk = Desk::again(&dir.path().join("desk.sqlite"), "2026-04-01T09:00:00");
    let body = desk.offer("Yes", json!({}));
    let done = desk.ask("Eve", Role::Reviewer, &body);
    assert_eq!(done.body["said"], json!(["Maya has it."]), "{}", done.body);
    assert_eq!(says(&desk.view())[0], "0 and 0");
    // Whoever started it did it, not whoever agreed.
    assert_eq!(task(&mut desk), "Fix login: Maya by Ana");
    // The same yes again is about nothing.
    let mut twice = body.clone();
    twice["id"] = json!("another");
    assert_ne!(desk.ask("Bo", Role::Reviewer, &twice).status, 200);
    assert_eq!(desk.verify()["verified"], true);
    let rows = frag(&["state", text(&dir.path().join("desk.sqlite"))]);
    assert!(rows.0, "{}", rows.1);
}

#[test]
fn a_no_a_failure_and_a_withdrawal_change_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut desk = asked(dir.path());
    assert_eq!(desk.does("No", json!({})).get("said"), None);
    assert_eq!(says(&desk.view()), ["0 and 0", "Fix login:  by "]);

    let dir = tempfile::tempdir().unwrap();
    let mut desk = asked(dir.path());
    desk.does("Take", json!({}));
    let said = desk.does("Yes", json!({}))["said"].clone();
    assert_eq!(said, json!(["This ended without a change: Reason.Taken."]));
    assert_eq!(says(&desk.view()), ["0 and 0", "Fix login: Eve by "]);

    let dir = tempfile::tempdir().unwrap();
    let mut desk = asked(dir.path());
    desk.does("Withdraw", json!({}));
    assert_eq!(says(&desk.view()), ["0 and 0", "Fix login:  by "]);
    assert_eq!(desk.verify()["verified"], true);
}

#[test]
fn a_yes_only_counts_for_what_was_asked() {
    let dir = tempfile::tempdir().unwrap();
    let mut desk = asked(dir.path());
    desk.does("Rename", json!({"title":"Drop the database"}));
    // The page has what they were asked, not what it is by now.
    assert_eq!(says(&desk.view())[1], "Give Fix login to Maya?");
    let said = desk.does("Yes", json!({}))["said"].to_string();
    assert!(
        said.contains("Something changed since this was asked"),
        "{said}"
    );
    assert_eq!(says(&desk.view()), ["1 and 0", "Drop the database:  by "]);
    // It has its old name again, so that yes was about this.
    desk.does("Rename", json!({"title":"Fix login"}));
    let said = desk.does("Suggest", json!({"name":"Bo"}))["said"].clone();
    assert!(said.to_string().contains("Maya has it."), "{said}");
    assert_eq!(task(&mut desk), "Fix login: Maya by Ana");
}

#[test]
fn a_rule_that_says_no_leaves_the_question_open() {
    let dir = tempfile::tempdir().unwrap();
    let app = save(dir.path(), "desk.shr", DESK);
    let mut desk = Desk::new(&dir.path().join("d.sqlite"), &app, "2026-03-01T09:00:00");
    desk.does("Add", json!({"title":"Fix login"}));
    desk.does("Assign", json!({}));
    let open = desk.db.asked();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].request["args"], json!({"title":"Fix login"}));
    assert_eq!(
        open[0].request["instruction"],
        "Pick a person for this task."
    );
    let (status, body) = host(&mut desk, json!({"name":""}));
    assert_ne!(status, 200);
    assert_eq!(body["error"], "Somebody has to do it.");
    let (status, body) = host(&mut desk, json!({"nam":"Maya"}));
    assert_eq!(status, 400);
    assert!(body.to_string().contains("has no nam"), "{body}");
    assert_eq!(says(&desk.view())[0], "1 and 0");
    let (status, body) = host(&mut desk, json!({"name":"Maya"}));
    assert_eq!(status, 200, "{body}");
    // A person agrees. The host can't do that for them.
    assert_eq!(says(&desk.view())[0], "0 and 1");
    assert!(desk.db.asked().is_empty());
    let clock = Clock {
        now: "2026-03-01T09:00:00".into(),
        seed: 1,
    };
    let yes = Request::Call {
        room: "main".into(),
        action: "assign.approve".into(),
        args: serde_json::from_value(json!({"id":1,"reply":true})).unwrap(),
        id: None,
        through: Through::Answer,
    };
    let reply = desk.db.at(clock).dispatch(&Actor::model(), yes).unwrap();
    assert_eq!(reply.status, 404, "{}", reply.body);
    assert_eq!(desk.verify()["verified"], true);
}

#[test]
fn no_request_can_say_that_it_comes_from_the_host() {
    let dir = tempfile::tempdir().unwrap();
    let app = save(dir.path(), "desk.shr", DESK);
    let mut desk = Desk::new(&dir.path().join("d.sqlite"), &app, "2026-03-01T09:00:00");
    desk.does("Add", json!({"title":"Fix login"}));
    desk.does("Assign", json!({}));
    let call = json!({"op":"call","action":"assign.suggest","args":{"id":1,"name":"Eve"}});
    for role in [Role::Reviewer, Role::Device, Role::Agent] {
        assert_eq!(desk.ask("Model", role, &call).status, 404);
    }
    let mut said = call.clone();
    said["through"] = json!("answer");
    assert_eq!(desk.ask("Model", Role::Device, &said).status, 400);
}

#[test]
fn an_undo_takes_a_question_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut desk = asked(dir.path());
    let view = desk.view();
    let body = json!({"op":"change","room":"main","at":view["at"],"id":"undo",
        "action":{"kind":"undo","to":view["undo"]["to"]}});
    let reply = desk.ask("Ana", Role::Reviewer, &body);
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(says(&desk.view())[0], "1 and 0");
    desk.does("Suggest", json!({"name":"Maya"}));
    desk.does("Yes", json!({}));
    // The mail is out, so nobody can take that back.
    assert_eq!(desk.view().get("undo"), None);
    assert_eq!(task(&mut desk), "Fix login: Maya by Ana");
}

fn upgrade(dir: &Path, source: &str) -> Value {
    let (app, file) = (save(dir, "next.shr", source), dir.join("desk.sqlite"));
    let args = ["--app", text(&app), "upgrade", text(&file)];
    let (_, preview) = frag(&args);
    let code = preview["approve"]
        .as_str()
        .unwrap_or_else(|| panic!("{preview}"));
    let (ok, done) = frag(&[&args[..], &["--approve", &code[..12]]].concat());
    assert!(ok, "{done}");
    done
}

#[test]
fn an_upgrade_keeps_what_waits() {
    let dir = tempfile::tempdir().unwrap();
    let mut desk = asked(dir.path());
    drop(desk.view());
    // Another text around it, and the same question.
    upgrade(dir.path(), &DESK.replace("\"Give {one", "\"May {one"));
    let mut desk = Desk::again(&dir.path().join("desk.sqlite"), "2026-04-01T09:00:00");
    desk.does("Yes", json!({}));
    assert_eq!(task(&mut desk), "Fix login: Maya by Ana");
    assert_eq!(desk.verify()["verified"], true);

    // It asks for more now, so the old yes is not enough.
    let dir = tempfile::tempdir().unwrap();
    drop(asked(dir.path()));
    let more = DESK
        .replace(
            "Ask.approve(title: Text, name: Text)",
            "Ask.approve(title: Text, name: Text, days: Int)",
        )
        .replace(
            "Ask.approve(task.title, pick.name)",
            "Ask.approve(task.title, pick.name, 3)",
        )
        .replace("to {one.name}?", "to {one.name} for {one.days}?");
    upgrade(dir.path(), &more);
    let mut desk = Desk::again(&dir.path().join("desk.sqlite"), "2026-04-01T09:00:00");
    let said = desk.does("Yes", json!({}))["said"].to_string();
    assert!(said.contains("so there is a new question"), "{said}");
    assert_eq!(says(&desk.view())[1], "Give Fix login to Maya for 3?");
    desk.does("Yes", json!({}));
    assert_eq!(task(&mut desk), "Fix login: Maya by Ana");

    // Without that fuse nobody can answer, and the report says so first.
    let dir = tempfile::tempdir().unwrap();
    drop(asked(dir.path()));
    let other = DESK.replace("assign", "give");
    let done = upgrade(dir.path(), &other);
    assert_eq!(
        done["questions_gone"],
        json!({"assign.approve":1}),
        "{done}"
    );
    let mut desk = Desk::again(&dir.path().join("desk.sqlite"), "2026-04-01T09:00:00");
    assert_eq!(says(&desk.view())[0], "0 and 0");
}

#[test]
fn a_report_of_a_mistake_after_a_yes_has_nobodys_words() {
    let dir = tempfile::tempdir().unwrap();
    let wrong = DESK.replace(
        "    emit Mail.send(pick.name)\n",
        "    emit Mail.send(pick.name)\n    let share = 10 / (tasks.count() - 1)\n    say \"{share}\"\n",
    );
    let (app, file) = (
        save(dir.path(), "desk.shr", &wrong),
        dir.path().join("desk.sqlite"),
    );
    let mut desk = Desk::new(&file, &app, "2026-03-01T09:00:00");
    desk.does("Add", json!({"title":"Call the Hendersons"}));
    desk.does("Assign", json!({}));
    desk.does("Suggest", json!({"name":"Maya Okafor"}));
    desk.refuses("Yes", json!({}), "Division by zero");
    let out = dir.path().join("mistake.json");
    let (ok, made) = frag(&["report", text(&file), "1", "--out", text(&out)]);
    assert!(ok, "{made}");
    let report = fs::read_to_string(&out).unwrap();
    for word in ["Henderson", "Okafor", "Ana"] {
        assert!(!report.contains(word), "{word} in {report}");
    }
    let (_, found) = frag(&["--app", text(&app), "reproduce", text(&out)]);
    assert_eq!(found["reports"][0]["now"]["result"], "fails", "{found}");
    let fixed = save(dir.path(), "fixed.shr", DESK);
    let (ok, found) = frag(&["--app", text(&fixed), "reproduce", text(&out)]);
    assert!(ok, "{found}");
}

/// What the compiler says about a change to this app.
fn wrong(from: &str, to: &str) -> String {
    assert!(DESK.contains(from), "{from}");
    format!("{:#}", compile(&DESK.replace(from, to)).unwrap_err())
}

#[test]
fn a_mistake_says_what_to_write() {
    for (from, to, says) in [
        ("task_id", "id", "Call the `id` of assign something else"),
        (
            "Ask.approve(title: Text, name: Text)",
            "Ask.approve(id: Int, name: Text)",
            "Call the `id` of Ask.approve something else",
        ),
        (
            "assign.approve.delete(id)",
            "assign.approve.update(id, name: \"Eve\")",
            "Only its fuse fills assign.approve",
        ),
        (
            "say \"{pick.name} has it.\"",
            "say \"{random(1, 6)}\"",
            "begins again after each reply",
        ),
        (
            "page \"Desk\":",
            "drill \"It asks\":\n    start assign(1)\n\npage \"Desk\":",
            "`human assign(…)`",
        ),
        (
            "assign.approve(one.id, false)",
            "assign.approve(one.id)",
            "reply",
        ),
    ] {
        let error = wrong(from, to);
        assert!(error.contains(says), "{to}: {error}");
    }
}

#[test]
fn a_fuse_without_a_page_stays_what_it_was() {
    let program = compile(
        r#"app Refunds

table orders:
    id: Int
    cents: Int

signal Ask.approve(cents: Int) -> Bool
wire Ask.approve = approval

pub(cli) fuse refund(id: Int) needs orders.write, Ask.approve:
    let order = orders.get(id)
    ok <- Ask.approve(order.cents)
    orders.delete(id)
"#,
    )
    .unwrap();
    assert!(program.fuses.is_empty() && program.actions["refund"].workflow);
    assert_eq!(program.tables.len(), 1);
    assert!(!serde_json::to_string(&program).unwrap().contains("fuses"));
}

#[test]
fn a_loop_asks_one_question_after_the_other() {
    let dir = tempfile::tempdir().unwrap();
    let source = r#"app Round

table people:
    id: Int
    name: Text
    comes: Bool = false

signal Ask.comes(name: Text) -> Bool

pub(web) fuse invite() needs people.write, Ask.comes:
    for one in people:
        comes <- Ask.comes(one.name)
        people.update(one.id, comes: comes)
    say "{people.count(comes: true)} come."

pub(web) spark add(name: Text) needs people.write:
    people.insert(name: name)

pub(web) spark leave(id: Int) needs people.write:
    people.delete(id)

page "Round":
    text "{people.count(comes: true)} of {people.count()}"
    button "Invite" -> invite()
    for one in invite.comes:
        button "Yes" detail one.name -> invite.comes(one.id, true)
        button "No" detail one.name -> invite.comes(one.id, false)
    for one in people:
        button "Leave" detail one.name -> leave(one.id)
    form "Add" -> add:
        field name "Name"
"#;
    let app = save(dir.path(), "round.shr", source);
    let mut desk = Desk::new(&dir.path().join("r.sqlite"), &app, "2026-03-01T09:00:00");
    for name in ["Ana", "Bo", "Cas"] {
        desk.does("Add", json!({"name":name}));
    }
    desk.does("Invite", json!({}));
    desk.does("Yes/Ana", json!({}));
    desk.does("No/Bo", json!({}));
    // Each answer stays with the person it is about.
    desk.does("Leave/Ana", json!({}));
    let said = desk.does("Yes/Cas", json!({}))["said"].clone();
    assert_eq!(said, json!(["1 come."]));
    assert_eq!(says(&desk.view())[0], "1 of 2");
}

#[test]
fn a_second_person_has_to_agree() {
    let dir = tempfile::tempdir().unwrap();
    let source = DESK
        .replace("Ask.approve(title: Text, name: Text)", "Ask.approve(title: Text, name: Text, by: Text)")
        .replace("Ask.approve(task.title, pick.name)", "Ask.approve(task.title, pick.name, me())")
        .replace(
            "        button \"Yes\" -> assign.approve(one.id, true)\n",
            "        if one.by != me():\n            button \"Yes\" -> assign.approve(one.id, true)\n",
        );
    let app = save(dir.path(), "desk.shr", &source);
    let file = dir.path().join("desk.sqlite");
    let mut desk = Desk::new(&file, &app, "2026-03-01T09:00:00");
    desk.does("Add", json!({"title":"Fix login"}));
    desk.does("Assign", json!({}));
    desk.does("Suggest", json!({"name":"Maya"}));
    let offers = |view: &Value| {
        let choices = view["choices"].as_array().unwrap().clone();
        choices.into_iter().find(|choice| choice["label"] == "Yes")
    };
    assert!(offers(&desk.view()).is_none());
    let view = desk.ask("Eve", Role::Reviewer, &json!({"op":"view"})).body;
    let yes = offers(&view).unwrap();
    let body = json!({"op":"change","room":"main","at":view["at"],"id":"yes","offer":yes["offer"],
        "action":{"kind":"choose","choice":yes["number"],"fields":{}}});
    let done = desk.ask("Eve", Role::Reviewer, &body);
    assert_eq!(done.body["said"], json!(["Maya has it."]), "{}", done.body);
    // People read what was asked, and not how a fuse keeps it.
    for told in ["history", "state"] {
        let told = std::process::Command::new(env!("CARGO_BIN_EXE_frag"))
            .args([told, text(&file)])
            .output()
            .unwrap();
        let told = String::from_utf8(told.stdout).unwrap();
        assert!(
            told.contains("assign.approve") && !told.contains("$run"),
            "{told}"
        );
    }
}
