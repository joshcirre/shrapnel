//! Several people use one app at once. What somebody pressed on a page from a
//! moment ago still counts, if the page of now has exactly the same.
mod support;

use serde_json::{Value, json};
use sha2::Digest;
use shrapnel::room::{Reply, Role, storage::Database};
use std::{fs, path::PathBuf};
use support::Desk;

const DESKS: &str = r#"app Desks

table desks { id: Int, name: Text, who: Text, note: Text }
table orders { id: Int, dish: Text }

pub(web, agent) spark take(id: Int, who: Text):
    needs desks.write
    let desk = desks.get(id)
    require desk.who == "" else "Somebody was quicker."
    require desks.count(who: who) == 0 else "You have a desk already."
    desks.update(id, who: who)

pub(web) spark order(dish: Text):
    needs orders.write
    require orders.count() < 5 else "The kitchen is full."
    orders.insert(dish: dish)

pub(web) spark note(id: Int, note: Text):
    needs desks.write
    desks.update(id, note: note)

pub(web) spark add(name: Text):
    needs desks.write
    desks.insert(name: name, who: "", note: "")

pub(web) draft close(id: Int):
    needs desks.write
    desks.update(id, who: "closed")

page "Desks":
    needs desks.read, orders.read
    metric "Orders" orders.count()
    for desk in desks where desk.who == "" by name:
        form "Take" detail "{desk.name}" -> take:
            bind id = desk.id
            field who "Your name"
        form "Write" detail "{desk.name}" -> note:
            bind id = desk.id
            field note "Note" default desk.note
        button "Close" detail "{desk.name}" -> close(desk.id)
    button "Order" detail "Steak" -> order("steak")
    button "Order" detail "{orders.count(dish: "soup")} soups" -> order("soup")
    form "Add" -> add:
        field name "Name"
"#;

struct Room {
    dir: tempfile::TempDir,
    desk: Desk,
    sent: usize,
}

fn room(desks: usize) -> Room {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("desks.shr");
    fs::write(&app, DESKS).unwrap();
    let rows =
        (1..=desks).map(|id| json!({"id":id,"name":format!("Desk {id:02}"),"who":"","note":""}));
    let seed = json!({"desks":rows.collect::<Vec<_>>(),"orders":[]});
    fs::write(dir.path().join("desks.seed.json"), seed.to_string()).unwrap();
    let desk = Desk::new(&dir.path().join("desks.sqlite"), &app, "2026-07-31T09:00");
    Room { dir, desk, sent: 0 }
}

impl Room {
    fn file(&self) -> PathBuf {
        self.dir.path().join("desks.sqlite")
    }

    /// What somebody would send who has this page in front of them.
    fn pressed(&mut self, view: &Value, label: &str, detail: &str, fields: Value) -> Value {
        let choices = view["choices"].as_array().unwrap();
        let choice = choices
            .iter()
            .find(|it| it["label"] == label && it["detail"].as_str().unwrap_or_default() == detail)
            .unwrap_or_else(|| panic!("No {label} {detail} in {view}"));
        self.sent += 1;
        json!({"op":"change","room":"main","at":view["at"],"id":format!("p{}", self.sent),
            "offer":choice["offer"],
            "action":{"kind":"choose","choice":choice["number"],"fields":fields}})
    }

    fn send(&mut self, who: &str, body: &Value) -> Reply {
        self.desk.ask(who, Role::Reviewer, body)
    }

    fn does(&mut self, who: &str, view: &Value, label: &str, detail: &str, fields: Value) -> Value {
        let body = self.pressed(view, label, detail, fields);
        let reply = self.send(who, &body);
        assert_eq!(reply.status, 200, "{label} {detail}: {}", reply.body);
        reply.body
    }

    fn refuses(&mut self, body: &Value, status: u16, reason: &str) {
        let reply = self.send("Ana", body);
        let error = reply.body["error"].as_str().unwrap_or_default();
        assert!(
            reply.status == status && error.contains(reason),
            "{}: {}",
            reply.status,
            reply.body
        );
    }
}

#[test]
fn everybody_who_looked_at_the_same_page_gets_what_they_pressed() {
    let mut room = room(20);
    let page = room.desk.view();
    for number in 1..=20 {
        // The one above it is gone by now, so it has another number.
        let (who, desk) = (format!("P{number}"), format!("Desk {number:02}"));
        let made = room.does(&who, &page, "Take", &desk, json!({"who":who}));
        assert_eq!(made["revision"], number);
    }
    // Two steaks are two decisions, whoever ordered one in between.
    for who in ["Ana", "Ben", "Ana"] {
        room.does(who, &page, "Order", "Steak", json!({}));
    }
    assert_eq!(room.desk.view()["metrics"]["Orders"], 3);

    let proof = room.desk.verify();
    let file = room.file();
    drop(room.desk);
    assert_eq!(Database::verify(&file).unwrap(), proof);
}

#[test]
fn the_rules_decide_on_the_rows_of_now() {
    let mut room = room(3);
    let page = room.desk.view();
    let first = room.pressed(&page, "Take", "Desk 01", json!({"who":"Ana"}));
    let again = room.pressed(&page, "Take", "Desk 02", json!({"who":"Ana"}));
    let gone = room.pressed(&page, "Take", "Desk 01", json!({"who":"Ben"}));
    assert_eq!(room.send("Ana", &first).status, 200);
    room.refuses(&again, 422, "You have a desk already.");
    room.refuses(&gone, 409, "The page changed in the meantime.");
    for _ in 0..5 {
        room.does("Ben", &page, "Order", "Steak", json!({}));
    }
    let sixth = room.pressed(&page, "Order", "Steak", json!({}));
    room.refuses(&sixth, 422, "The kitchen is full.");
    // An attempt that a rule stopped stands with the step that it was about.
    let view = room.desk.view();
    let refused: Vec<_> = view["refused"].as_array().unwrap().iter().collect();
    assert_eq!(
        (&refused[1]["at"], &refused[1]["reason"]),
        (&json!(6), &json!("The kitchen is full."))
    );
    let proof = room.desk.verify();
    let file = room.file();
    drop(room.desk);
    assert_eq!(Database::verify(&file).unwrap(), proof);
}

#[test]
fn what_says_or_begins_with_something_else_is_looked_at_again() {
    let mut room = room(3);
    let page = room.desk.view();
    let write =
        |room: &mut Room, desk, note| room.pressed(&page, "Write", desk, json!({"note":note}));
    room.does(
        "Ben",
        &page,
        "Write",
        "Desk 01",
        json!({"note":"By the window"}),
    );
    room.does("Ben", &page, "Order", "0 soups", json!({}));
    // Ana would undo what Ben wrote, and she didn't see it.
    let over = write(&mut room, "Desk 01", "Dark");
    room.refuses(&over, 409, "begins with something else now");
    // Another desk has nothing to do with that.
    let other = write(&mut room, "Desk 02", "Dark");
    assert_eq!(room.send("Ana", &other).status, 200);
    let soup = room.pressed(&page, "Order", "0 soups", json!({}));
    room.refuses(&soup, 409, "it says or begins with something else");
    let revision = room.send("Ana", &soup).body["revision"].clone();
    assert_eq!(revision, 3);

    // Whoever doesn't say what they pressed has to look at the page of now, and
    // so does whoever approves something.
    let mut bare = room.pressed(&page, "Order", "Steak", json!({}));
    bare.as_object_mut().unwrap().remove("offer");
    room.refuses(
        &bare,
        409,
        "You looked at step 0, and this is at step 3. Look again. Or send the `offer`",
    );
    let mut early = room.pressed(&page, "Order", "Steak", json!({}));
    early["at"] = json!(9);
    room.refuses(&early, 409, "You looked at step 9");
    let now = room.desk.view();
    let draft = room.does("Ben", &now, "Close", "Desk 03", json!({}));
    let proposal = draft["revision"].clone();
    room.does("Ben", &page, "Order", "Steak", json!({}));
    let approve = json!({"op":"change","room":"main","at":proposal,"id":"ok",
        "action":{"kind":"approve","proposal":proposal}});
    room.refuses(&approve, 409, "Look again.");
}

#[test]
fn a_resend_counts_once_whatever_happened_since() {
    let mut room = room(3);
    let page = room.desk.view();
    room.does("Ben", &page, "Order", "Steak", json!({}));
    let take = room.pressed(&page, "Take", "Desk 02", json!({"who":"Ana"}));
    let first = room.send("Ana", &take);
    assert_eq!((first.status, &first.body["revision"]), (200, &json!(2)));
    room.does("Ben", &page, "Order", "Steak", json!({}));
    let file = room.file();
    room.desk = Desk::again(&file, "2026-07-31T10:00");
    let second = room.send("Ana", &take);
    assert_eq!(second.status, 200, "{}", second.body);
    assert_eq!(
        (&second.body["reused"], &second.body["revision"]),
        (&json!(true), &json!(2))
    );
    // The same ID for something else is a mistake of whoever sends it.
    let mut other = take.clone();
    other["action"]["fields"]["who"] = json!("Maya");
    room.refuses(&other, 409, "already used for a different decision");
    let mut other = room.pressed(&page, "Take", "Desk 03", json!({"who":"Ana"}));
    other["id"] = take["id"].clone();
    room.refuses(&other, 409, "already used for a different decision");
    assert_eq!(room.desk.verify()["events"], 3);
}

#[test]
fn an_agent_can_send_what_it_saw_before_somebody_else_decided() {
    let mut room = room(3);
    let seen = room
        .desk
        .ask("Helper", Role::Agent, &json!({"op":"observe"}))
        .body;
    let choice = &seen["choices"][1];
    assert_eq!(
        (&choice["detail"], &choice["form_id"]),
        (&json!("Desk 02"), &Value::Null)
    );
    assert!(choice["offer"].as_str().unwrap().len() < 60);
    let page = room.desk.view();
    room.does("Ben", &page, "Take", "Desk 01", json!({"who":"Ben"}));
    let ask = |op: &str| json!({"op":op,"at":0,"choice":choice["number"],"offer":choice["offer"],"fields":{"who":"Zoë"}});
    let looked = room.desk.ask("Helper", Role::Agent, &ask("preview"));
    assert_eq!(
        (looked.status, &looked.body["at"]),
        (200, &json!(1)),
        "{}",
        looked.body
    );
    for reused in [false, true] {
        let sent = room.desk.ask("Helper", Role::Agent, &ask("propose"));
        assert_eq!(sent.status, 200, "{}", sent.body);
        assert_eq!(sent.body["reused"], reused);
    }
    let review = &room.desk.view()["reviews"][0];
    assert_eq!(review["detail"], "Desk 02");
}

/// Earlier versions wrote the whole digests down, and sessions still have them.
#[test]
fn an_offer_from_an_earlier_version_still_says_what_it_said() {
    let mut room = room(1);
    let digest = |value: Value| -> String {
        let sum = sha2::Sha256::digest(value.to_string().as_bytes());
        sum.iter().map(|b| format!("{b:02x}")).collect()
    };
    let name = digest(json!({"action":"order","args":{"dish":"steak"}}));
    let words = |detail: &str| digest(json!(["Order", detail, null]));
    let page = room.desk.view();
    for (offer, status) in [
        (format!("any.{name}.{}", words("Steak")), 200),
        (format!("any.{name}.{}", words("Fish")), 409),
        (name.clone(), 200),
        (format!("any.{}", &name[..12]), 409),
        (String::from("any."), 409),
        (String::new(), 409),
    ] {
        let now = room.desk.view();
        let mut body = room.pressed(&now, "Order", "Steak", json!({}));
        body["offer"] = json!(offer);
        assert_eq!(room.send("Ana", &body).status, status, "{offer}");
        // They never said enough for a page that moved on.
        body["at"] = page["at"].clone();
        body["id"] = json!(format!("{}-old", body["id"].as_str().unwrap()));
        assert_eq!(room.send("Ana", &body).status, 409, "{offer}");
    }
}

/// A form that suggests the time never begins with the same thing twice.
#[test]
fn a_form_that_suggests_the_time_still_counts_a_minute_later() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("hours.shr");
    let source = r#"app Hours

table hours { id: Int, at: DateTime, day: Date }

pub(web) spark log(at: DateTime, day: Date):
    needs hours.write
    hours.insert(at: at, day: day)

page "Hours":
    needs hours.read
    metric "Logged" hours.count()
    form "Log" -> log:
        field at "At" default now()
        field day "Day" default today()
"#;
    fs::write(&app, source).unwrap();
    let file = dir.path().join("hours.sqlite");
    let mut desk = Desk::new(&file, &app, "2026-07-31T23:58:00");
    let fields = json!({"at":"2026-07-31T23:50:00","day":"2026-07-31"});
    let sent: Vec<_> = (0..2).map(|_| desk.offer("Log", fields.clone())).collect();
    desk.now = "2026-08-01T00:01:00".into();
    for (body, at) in sent.iter().zip([0, 0]) {
        assert_eq!(body["at"], at);
        let reply = desk.ask("Ana", Role::Reviewer, body);
        assert_eq!(reply.status, 200, "{}", reply.body);
    }
    assert_eq!(desk.view()["metrics"]["Logged"], 2);
}
