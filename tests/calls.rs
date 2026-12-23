//! Actions and functions that somebody calls by their name, from a terminal, a
//! device or a script. They follow the same rules as what a page offers.
mod support;

use serde_json::{Value, json};
use shrapnel::{
    language::compile,
    room::{Reply, Role, storage::Database},
};
use std::{
    fs,
    path::{Path, PathBuf},
};
use support::{Desk, approve, frag, frag_at, image, says, text};

const DOOR: &str = r#"// Codes for the keypad at the door.
app Door

table codes { id: Int, name: Text, code: Text }
table tries { id: Int, at: DateTime, opened: Bool }
struct Seen { at: DateTime, opened: Bool }

fn share(all: Int, by: Int) -> Int:
    return all * 100 / by

// Whether this code opens the door
pub(http) spark check(code: Text) -> Bool:
    needs codes.read, tries.write
    require len(code) < 9 else "A code has up to 8 digits."
    let known = codes.count(code: code) > 0
    tries.insert(at: now(), opened: known)
    say "Try {tries.count()}."
    return known

// The last tries, the newest first
pub(http, cli) fn seen(least: Int?) -> Vec<Seen>:
    needs tries.read
    var all: Vec<Seen> = []
    for one in tries where one.id >= (least ?? 0) by id desc:
        all += [Seen { at: one.at, opened: one.opened }]
    return all

pub(cli) fn percent() -> Int:
    needs tries.read
    return share(tries.count(opened: true), tries.count())

pub(web, cli) spark add(name: Text, code: Text):
    needs codes.write
    codes.insert(name: name, code: code)

pub(cli) spark forget(least: Int) -> Int:
    needs tries.write
    let share = share(1, least)
    for one in tries where one.id < least:
        tries.delete(one.id)
    return share

page "Door":
    needs codes.read, tries.read
    metric "Tries" tries.count()
    form "Add" -> add:
        field name "Who"
        field code "Code"

drill "Only a known code opens it":
    now 2026-03-02T10:00
    call check("4711") expect gives false
    call add("Maya", "4711")
    now 2026-03-02T10:01
    call check(code: "4711") expect gives true
    expect says "Try 2."
    expect "Tries" == 2
    call check("471147114711") expect blocked "A code has up to 8 digits."
    expect "Tries" == 2
    expect seen(2) == [Seen { at: 2026-03-02T10:01, opened: true }]
    call percent()
    expect gives 50
    call forget(2) expect gives 50
    expect "Tries" == 1
    human undo
    expect "Tries" == 2
    expect share(1, 2) == 50
"#;

const HOURS: &str = r#"app Hours

table entries { id: Int, project: Text, start: Time }
table notes { id: Int }

// Nothing else reads these.
fn notes_left() -> Int:
    needs notes.read
    return notes.count()

pub(cli) spark start(project: Text, at: Time?):
    needs entries.write
    require entries.count(project: project) == 0 else "{project} is already running."
    entries.insert(project: project, start: at ?? time(now()))
    say "Started {project}."

pub(cli) fn running() -> Vec<Text>:
    needs entries.read
    var all: Vec<Text> = []
    for one in entries:
        all += [one.project]
    return all

drill "It starts":
    call start("acme", none)
    expect says "Started acme."
    call start("acme", 10:00) expect blocked "acme is already running."
    expect running() == ["acme"]
    human undo
    expect running() == []
    expect notes_left() == 0
"#;

fn write(dir: &Path, name: &str, source: &str) -> PathBuf {
    let app = dir.join(name);
    fs::write(&app, source).unwrap();
    app
}

fn door(dir: &Path) -> (PathBuf, PathBuf, Desk) {
    let (app, file) = (write(dir, "door.shr", DOOR), dir.join("door.sqlite"));
    let desk = Desk::new(&file, &app, "2026-03-01T09:00:00");
    (app, file, desk)
}

fn call(desk: &mut Desk, who: &str, role: Role, action: &str, args: Value) -> Reply {
    desk.ask(who, role, &json!({"op":"call","action":action,"args":args}))
}

fn device(desk: &mut Desk, action: &str, args: Value) -> Reply {
    call(desk, "Keypad", Role::Device, action, args)
}

/// Whether the program has no mistake, or else the first one.
fn checks(source: &str) -> Result<(), String> {
    compile(source)
        .map(drop)
        .map_err(|error| format!("{error:#}"))
}

#[test]
fn a_wrong_way_to_say_who_may_call_something_gets_the_right_one() {
    let app = "app Notes\n\ntable notes { id: Int, text: Text }\n\n";
    for (source, message) in [
        (
            "pub(web) fn all() -> Int:\n    return 1\n",
            "A `fn` can have `pub(cli)`, `pub(http)` or both. The page uses it without that.",
        ),
        (
            "pub(cli) fn all():\n    say \"Hi\"\n",
            "Write `pub(…) spark all` instead.",
        ),
        (
            "pub(cli) fn add() -> Int:\n    needs notes.write\n    return notes.insert(text: \"a\")\n",
            "a `fn` that somebody calls only reads. Write `pub(…) spark add` instead.",
        ),
        (
            "pub(cli) fn show(note: notes) -> Text:\n    return note.text\n",
            "Take its ID, as in `note: Int`, and `get` the row.",
        ),
        (
            "pub fn all() -> Int:\n    return 1\n",
            "Write `pub(cli) fn` if people should ask it in a terminal, or `pub(http) fn` for a device.",
        ),
        (
            "pub(phone) spark add():\n    say \"Hi\"\n",
            "`cli` for a terminal, or `http` for a device or a script.",
        ),
        (
            "pub(cli) spark add(count: Int) -> Int:\n    if count > 1:\n        return 1\n",
            "add must give something back on every path. End with `return`, as in `return true`.",
        ),
        (
            "pub(cli) spark add() -> Int:\n    return \"one\"\n",
            "Expected Int, got Text.",
        ),
        (
            "pub(cli) spark add():\n    return 1\n",
            "Say above what this gives back, as in `spark name(…) -> Text:`.",
        ),
        (
            "pub(cli) fuse add() -> Int:\n    return 1\n",
            "A fuse gives nothing back, because it can wait for days.",
        ),
        (
            "pub(agent) draft add() -> Int:\n    return 1\n",
            "A draft gives nothing back, because nothing happens until somebody approves it.",
        ),
        (
            "command add():\n    say \"Hi\"\n",
            "Write `pub(cli) spark start(project: Text):` for what somebody does in a terminal",
        ),
        (
            "route check():\n    say \"Hi\"\n",
            "Write `pub(http) spark check(code: Text) -> Bool:` for what a device or a script does",
        ),
        (
            "pub(cli) spark add():\n    say argv[1]\n",
            "What somebody types after a command or pipes into it is a parameter",
        ),
        (
            "pub(cli) spark add():\n    say \"Hi\"\n\ndrill \"It\":\n    expect \"Hi\"\n",
            "This looks at a page, and the app has none. A drill can also `call` a `spark`",
        ),
        (
            "pub(cli) spark add():\n    say \"Hi\"\n\ndrill \"It\":\n    human add()\n",
            "Call it by its name, as in `call add(…)`.",
        ),
        (
            "pub(cli) spark add():\n    say \"Hi\"\n\ndrill \"It\":\n    call add() expect gives 1\n",
            "`expect gives` stands behind the call of a `spark` or `fn` that gives something back",
        ),
        (
            "fn one() -> Int:\n    return 1\n\npub(cli) spark add():\n    say \"Hi\"\n\ndrill \"It\":\n    call one()\n",
            "Write `pub(cli) fn one`, or `expect one(…) == …` to see what it gives.",
        ),
        (
            "fn one() -> Int:\n    return 1\n\npub(cli) spark add():\n    say \"Hi\"\n\ndrill \"It\":\n    expect one()\n",
            "Say what one gives, as in `expect one(…) == 1`",
        ),
    ] {
        let error = checks(&format!("{app}{source}")).unwrap_err();
        assert!(error.contains(message), "{source}\n{error}");
    }
}

#[test]
fn an_action_can_give_something_back_from_any_place() {
    for source in [
        "app A\n\npub(cli) spark size(count: Int) -> Text:\n    if count > 9:\n        return \"big\"\n    return \"small\"\n",
        // A loop can find it, and what comes after the loop didn't.
        "app A\n\npub(http) spark first(of: Vec<Int>) -> Int?:\n    for one in of:\n        if one > 3:\n            return one\n    return none\n",
        // Nobody comes past a rule that is never true.
        "app A\n\nfn small(count: Int) -> Int:\n    if count < 9:\n        return count\n    require false else \"Too big.\"\n\npub(cli) spark size(count: Int) -> Int:\n    if count > 0:\n        return small(count)\n    else:\n        require false else \"Too small.\"\n",
        // Without a page there is nothing else to do with it.
        "app A\n\npub(web, cli) spark add() -> Int:\n    return 1\n\npage \"A\":\n    button \"Add\" -> add()\n",
    ] {
        checks(source).unwrap();
    }
    let source = "app A\n\npub(cli) spark size(count: Int) -> Int:\n    require count > 9 else \"Too small.\"\n";
    let why = checks(source).unwrap_err();
    assert!(why.contains("on every path"), "{why}");
}

#[test]
fn a_program_that_nobody_calls_keeps_its_stored_form() {
    let source = "app A\n\npub(web) spark add():\n    say \"Hi\"\n\npage \"A\":\n    button \"Add\" -> add()\n";
    let stored = serde_json::to_value(compile(source).unwrap()).unwrap();
    assert!(stored.get("questions").is_none(), "{stored}");
    assert!(stored["actions"]["add"].get("output").is_none(), "{stored}");
}

#[test]
fn a_drill_calls_things_and_says_what_was_different() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [("door.shr", DOOR), ("hours.shr", HOURS)] {
        let app = write(dir.path(), name, source);
        let (ok, report) = frag(&["test", text(&app), "--json"]);
        assert!(ok, "{report}");
    }
    for (old, new, message) in [
        (
            "call check(\"4711\") expect gives false",
            "call check(\"4711\") expect gives true",
            "the call gives false, and not true.",
        ),
        (
            "expect gives 50",
            "expect gives 51",
            "the call gives 50, and not 51.",
        ),
        (
            "expect seen(2) == [Seen { at: 2026-03-02T10:01, opened: true }]",
            "expect seen(2) == []",
            "seen(least: 2) gives [{ at: 2026-03-02T10:01, opened: true }], and not [].",
        ),
        (
            "expect blocked \"A code has up to 8 digits.\"",
            "expect blocked \"Too long.\"",
            "A code has up to 8 digits.",
        ),
        (
            "call check(\"471147114711\") expect blocked \"A code has up to 8 digits.\"",
            "call check(\"471147114711\")",
            "A code has up to 8 digits.",
        ),
    ] {
        assert!(DOOR.contains(old), "{old}");
        let app = write(dir.path(), "wrong.shr", &DOOR.replace(old, new));
        let (ok, report) = frag(&["test", text(&app), "--json"]);
        let said = report["suites"][0]["tests"].to_string();
        assert!(!ok && said.contains(message), "{new}\n{said}");
    }
}

#[test]
fn a_device_only_calls_what_is_there_for_it() {
    let dir = tempfile::tempdir().unwrap();
    let (_, file, mut desk) = door(dir.path());
    let reply = device(&mut desk, "check", json!({"code":"4711"}));
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(reply.body["gives"], false);
    assert_eq!(reply.body["said"], json!(["Try 1."]));

    // It gets no page, and none of what a person can do.
    let undo = json!({"op":"change","room":"main","at":1,"id":"u","action":{"kind":"undo","to":0}});
    for body in [
        json!({"op":"view"}),
        json!({"op":"observe"}),
        json!({"op":"verify"}),
        undo,
    ] {
        let reply = desk.ask("Keypad", Role::Device, &body);
        assert_eq!(reply.status, 403, "{body} {}", reply.body);
    }
    for (action, status, message) in [
        (
            "add",
            404,
            "add has no `pub(http)`, so nobody can call it here. It has check and seen.",
        ),
        ("percent", 404, "percent has no `pub(http)`"),
        ("nothing", 404, "There is no nothing to call."),
    ] {
        let reply = device(&mut desk, action, json!({}));
        let error = reply.body["error"].as_str().unwrap();
        assert_eq!(reply.status, status, "{error}");
        assert!(error.contains(message), "{error}");
    }
    for (args, message) in [
        (json!({}), "code is missing. check takes code: Text."),
        (json!({"code":true}), "code is a text, not true."),
        (json!({"code":"1","name":"a"}), "check has no name."),
    ] {
        let reply = device(&mut desk, "check", args);
        let error = reply.body["error"].as_str().unwrap();
        assert!(reply.status == 400 && error.contains(message), "{error}");
    }
    let reply = device(&mut desk, "check", json!({"code":"471147114711"}));
    assert_eq!(reply.status, 422);
    assert_eq!(reply.body["error"], "A code has up to 8 digits.");
    // Where a call comes from is not for the caller to say.
    let body = json!({"op":"call","action":"percent","args":{},"through":"cli"});
    assert_eq!(desk.ask("Keypad", Role::Device, &body).status, 400);

    // Other people with a key can call it too, but who only looks can only ask.
    for (role, status) in [
        (Role::Reviewer, 200),
        (Role::Agent, 200),
        (Role::Observer, 403),
    ] {
        let reply = call(&mut desk, "Jo", role, "check", json!({"code":"1"}));
        assert_eq!(reply.status, status, "{}", reply.body);
        let reply = call(&mut desk, "Jo", role, "seen", json!({}));
        assert_eq!(reply.status, 200, "{}", reply.body);
    }
    // What was asked is nowhere. What was done has its name and its entries.
    let (_, history) = frag(&["history", text(&file), "--json"]);
    let steps = history["history"].as_array().unwrap();
    let applied = steps.iter().filter(|step| step["kind"] == "applied");
    assert_eq!(applied.count(), 3, "{history}");
    assert_eq!(steps[0]["actor"], "Keypad");
    assert_eq!(steps[0]["label"], "check");
    assert_eq!(steps[0]["filled"], "code: 4711");
    assert!(!history.to_string().contains("seen"), "{history}");
    assert_eq!(desk.verify()["verified"], true);
}

#[test]
fn a_number_for_a_text_becomes_its_digits() {
    let source = r#"app Farm

struct Reading { sensor: Text, value: Text? }

pub(http) fn tenths(value: Text) -> Int?:
    return read_decimal(value, 1)

pub(http) fn all(readings: Vec<Reading>) -> Vec<Reading>:
    return readings
"#;
    let dir = tempfile::tempdir().unwrap();
    let app = write(dir.path(), "farm.shr", source);
    let mut desk = Desk::new(&dir.path().join("farm.sqlite"), &app, "2026-03-01T09:00:00");
    for (value, gives) in [
        (json!(21.5), json!(215)),
        (json!(-3), json!(-30)),
        (json!("21.5"), json!(215)),
    ] {
        let reply = device(&mut desk, "tenths", json!({"value":value}));
        assert_eq!(reply.body["gives"], gives, "{value}: {}", reply.body);
    }
    let readings = json!([{"sensor":7,"value":1.25},{"sensor":"b"}]);
    let reply = device(&mut desk, "all", json!({"readings":readings}));
    let wanted = json!([{"sensor":"7","value":"1.25"},{"sensor":"b","value":null}]);
    assert_eq!(reply.body["gives"], wanted, "{}", reply.body);
    for value in [json!(true), json!([1])] {
        let reply = device(&mut desk, "tenths", json!({"value":value}));
        assert_eq!(reply.status, 400, "{value}: {}", reply.body);
    }
}

#[test]
fn what_is_in_a_list_is_looked_at_as_well() {
    let source = r#"app Farm

struct Place { house: Text, shelf: Int? }
struct Reading { sensor: Text, tenths: Int, at: Place? }

pub(http) fn store(readings: Vec<Reading>, note: Text?) -> Vec<Reading>:
    return readings
"#;
    let dir = tempfile::tempdir().unwrap();
    let app = write(dir.path(), "farm.shr", source);
    let mut desk = Desk::new(&dir.path().join("farm.sqlite"), &app, "2026-03-01T09:00:00");
    // What can be none can be left out, wherever it stands.
    let reply = device(
        &mut desk,
        "store",
        json!({"readings":[{"sensor":"a","tenths":5},{"sensor":"b","tenths":-1,"at":{"house":"1"}}]}),
    );
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(
        reply.body["gives"],
        json!([
            {"sensor":"a","tenths":5,"at":null},
            {"sensor":"b","tenths":-1,"at":{"house":"1","shelf":null}}
        ])
    );
    let long = "x".repeat(5000);
    for (readings, message) in [
        (
            json!([{"sensor":"a","tenths":215},{"sensor":"b","tenths":21.5}]),
            "readings[1].tenths is a whole number. A Text can take it, for `read_decimal(…, 1)`, not 21.5.",
        ),
        (
            json!([{"sensor":"a"}]),
            "readings[0].tenths is missing. readings[0] takes sensor: Text, tenths: Int, at: Place?.",
        ),
        (
            json!([{"sensor":"a","tenths":1,"at":{"house":"1","floor":2}}]),
            "readings[0].at has no floor. readings[0].at takes house: Text, shelf: Int?.",
        ),
        (
            json!([{"sensor":"a","tenths":9_007_199_254_740_992_i64}]),
            "readings[0].tenths is a whole number up to 9007199254740991, not 9007199254740992.",
        ),
        (json!([5]), "readings[0] is an object with sensor: Text,"),
        (
            json!({"sensor":"a"}),
            "readings is a list, where each is an object with",
        ),
        (json!(long), ", not \"xxxxxxxxxx"),
    ] {
        let reply = device(&mut desk, "store", json!({"readings":readings}));
        let error = reply.body["error"].as_str().unwrap();
        assert!(reply.status == 400 && error.contains(message), "{error}");
        assert!(error.len() < 300, "{error}");
    }
    let reply = device(&mut desk, "", json!({}));
    assert_eq!(
        reply.body["error"],
        "Write the name of what to call. It has store."
    );
}

#[test]
fn a_call_that_comes_twice_counts_once() {
    let dir = tempfile::tempdir().unwrap();
    let (_, file, mut desk) = door(dir.path());
    let body = |code: &str| json!({"op":"call","action":"check","args":{"code":code},"id":"try-1"});
    let ask = |desk: &mut Desk, code: &str| desk.ask("Keypad", Role::Device, &body(code));
    let first = ask(&mut desk, "4711");
    assert_eq!(first.body["gives"], false);
    // Others go on, and this code would open the door by now.
    desk.does("Add", json!({"name":"Maya","code":"4711"}));
    assert_eq!(
        device(&mut desk, "check", json!({"code":"4711"})).body["gives"],
        true
    );
    drop(desk);
    let mut desk = Desk::again(&file, "2026-03-02T09:00:00");
    let again = ask(&mut desk, "4711");
    assert_eq!(again.status, 200, "{}", again.body);
    assert_eq!(
        (
            &again.body["gives"],
            &again.body["said"],
            &again.body["reused"]
        ),
        (&json!(false), &json!(["Try 1."]), &json!(true))
    );
    assert_eq!(desk.view()["at"], 3);
    // The same ID for something else, or one that is none, is a mistake of who
    // sent it.
    let odd = json!({"op":"call","action":"check","args":{"code":"1"},"id":"a b"});
    let odd = desk.ask("Keypad", Role::Device, &odd);
    assert_eq!(odd.status, 400, "{}", odd.body);
    let other = ask(&mut desk, "1");
    assert_ne!(other.status, 200, "{}", other.body);
    // Without one, each is a new one.
    for _ in 0..2 {
        device(&mut desk, "check", json!({"code":"4711"}));
    }
    assert_eq!(desk.view()["at"], 5);
}

#[test]
fn a_call_counts_once_across_an_update() {
    let dir = tempfile::tempdir().unwrap();
    let (app, file, mut desk) = door(dir.path());
    let ask = |desk: &mut Desk, id: &str| {
        let body = json!({"op":"call","action":"check","args":{"code":"1"},"id":id});
        let reply = desk.ask("Keypad", Role::Device, &body);
        assert_eq!(reply.status, 200, "{}", reply.body);
        reply.body["reused"].clone()
    };
    ask(&mut desk, "try-1");
    drop(desk);
    // The next version takes one value more, and a device doesn't know of it.
    let more = DOOR.replace("check(code: Text)", "check(code: Text, gate: Int?)");
    let more = write(
        dir.path(),
        "more.shr",
        &more[..more.find("drill ").unwrap()],
    );
    approve(&["--app", text(&more), "upgrade", text(&file)]);
    let mut desk = Desk::again(&file, "2026-03-02T09:00:00");
    assert_eq!(ask(&mut desk, "try-1"), true);
    assert_eq!(ask(&mut desk, "try-2"), Value::Null);
    drop(desk);
    approve(&["--app", text(&app), "upgrade", text(&file)]);
    let mut desk = Desk::again(&file, "2026-03-02T09:00:00");
    assert_eq!(ask(&mut desk, "try-2"), true);
}

#[test]
fn a_function_has_the_rows_of_now_and_stores_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (_, _, mut desk) = door(dir.path());
    device(&mut desk, "check", json!({"code":"1"}));
    let at = desk.view()["at"].clone();
    let digest = desk.verify()["digest"].clone();
    let reply = device(&mut desk, "seen", json!({}));
    assert_eq!(
        reply.body["gives"],
        json!([{"at":"2026-03-01T09:00:00","opened":false}])
    );
    assert_eq!(
        device(&mut desk, "seen", json!({"least":2})).body["gives"],
        json!([])
    );
    assert_eq!(desk.view()["at"], at);
    assert_eq!(desk.verify()["digest"], digest);
}

#[test]
fn undo_is_about_what_a_person_did_and_not_about_a_device() {
    let dir = tempfile::tempdir().unwrap();
    let (_, _, mut desk) = door(dir.path());
    desk.does("Add", json!({"name":"Maya","code":"4711"}));
    assert_eq!(desk.view()["undo"]["label"], "Add");
    device(&mut desk, "check", json!({"code":"4711"}));
    assert!(desk.view()["undo"].is_null());
    assert_eq!(says(&desk.view())[0], "Tries: 1");
}

#[test]
fn a_mistake_in_a_call_makes_a_report_that_runs() {
    let dir = tempfile::tempdir().unwrap();
    let app = write(dir.path(), "door.shr", DOOR);
    let (data, now) = (dir.path().join("data"), "2026-03-02T09:00");
    let data = ["--data", text(&data)];
    let run = |words: &[&str]| frag_at(now, &[&["run", text(&app)], words, &data].concat());
    // Whoever makes the program hears where it went wrong.
    let (ok, said) = run(&["forget", "0"]);
    let said = said.as_str().unwrap().to_owned();
    assert!(!ok);
    assert!(said.starts_with("Division by zero\n  in fn share, line 9\n"));
    assert!(said.contains("from spark forget, line"), "{said}");
    let (ok, said) = run(&["percent"]);
    let said = said.as_str().unwrap().to_owned();
    assert!(!ok && said.contains("from fn percent, line"), "{said}");

    let file = dir.path().join("data/app.sqlite");
    let report = dir.path().join("report.json");
    let (_, all) = frag(&["report", text(&file)]);
    assert_eq!(all.as_array().unwrap().len(), 1, "{all}");
    let made = ["report", text(&file), "1", "--out", text(&report)];
    assert!(frag(&made).0);
    let (ok, ran) = frag(&["reproduce", text(&report)]);
    assert!(ok, "{ran}");
    assert_eq!(ran["reports"][0]["error"], "Division by zero");
    let fixed = DOOR.replace("share(1, least)", "share(1, max(least, 1))");
    let fixed = write(dir.path(), "fixed.shr", &fixed);
    let (ok, ran) = frag(&["--app", text(&fixed), "reproduce", text(&report)]);
    assert!(ok, "{ran}");
    assert_eq!(ran["reports"][0]["now"]["result"], "works", "{ran}");
    assert_eq!(ran["reports"][0]["now"]["gives"], 100);
}

#[test]
fn a_release_is_tried_on_what_was_called() {
    let dir = tempfile::tempdir().unwrap();
    let (app, file, mut desk) = door(dir.path());
    desk.does("Add", json!({"name":"Maya","code":"4711"}));
    device(&mut desk, "check", json!({"code":"4711"}));
    drop(desk);
    let upgrade = |source: &str| {
        let app = write(dir.path(), "next.shr", source);
        frag(&["--app", text(&app), "upgrade", text(&file)]).1
    };
    let same = upgrade(
        &DOOR
            .replace("\"Tries\" tries", "\"All tries\" tries")
            .replace("\"Tries\" ==", "\"All tries\" =="),
    );
    assert_eq!(same["differences"], json!([]), "{same}");
    assert_eq!(same["decisions_checked"], 2, "{same}");
    let other = DOOR.replace("return known\n", "return not known\n");
    let other = upgrade(&other[..other.find("drill ").unwrap()]);
    let differs = other["differences"].to_string();
    assert!(differs.contains("\"action\":\"check\""), "{other}");
    // A program where nobody can call it any more can't do it again.
    let without = DOOR.replace("pub(http) spark check", "pub(web) spark check");
    let without = upgrade(&without[..without.find("drill ").unwrap()]);
    assert!(
        without["differences"].to_string().contains("check"),
        "{without}"
    );
    // A replay doesn't show who may ask something from now on.
    let open = upgrade(&DOOR.replace("pub(http, cli) fn seen", "pub(cli) fn seen"));
    assert_eq!(
        open["authority"],
        json!([{"name":"seen","change":"open_to","was":["cli","http"],"now":["cli"]}])
    );

    // The older program goes on with what it was made with.
    let mut desk = Desk::again(&file, "2026-03-02T09:00:00");
    assert_eq!(desk.verify()["verified"], true);
    assert_eq!(image(&app).program().unwrap().workspace, "Door");
}

#[test]
fn hunt_calls_what_no_page_offers() {
    let dir = tempfile::tempdir().unwrap();
    let old = write(dir.path(), "old.shr", DOOR);
    let changed = DOOR.replace("codes.count(code: code) > 0", "codes.count(code: code) > 1");
    let changed = format!("{}\n", &changed[..changed.find("drill ").unwrap()]);
    let new = write(dir.path(), "new.shr", &changed);
    let (ok, report) = frag(&["--app", text(&new), "hunt", text(&old)]);
    let drill = report["case"]["drill"].as_str().unwrap();
    assert!(!ok);
    assert!(drill.contains("call check("), "{report}");
    assert!(drill.contains("expect gives false"), "{report}");
}

#[test]
fn an_app_without_a_page_says_so_and_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let app = write(dir.path(), "hours.shr", HOURS);
    let file = dir.path().join("hours.sqlite");
    let mut desk = Desk::new(&file, &app, "2026-03-01T09:00:00");
    let view = desk.view();
    assert_eq!(
        says(&view),
        ["This app has no page. Programs and devices call it."]
    );
    drop(desk);
    assert_eq!(Database::verify(&file).unwrap()["verified"], true);
    let (ok, why) = frag(&["--app", text(&app), "play"]);
    let why = why["error"].as_str().unwrap();
    assert!(!ok && why.contains("`frag run`"), "{why}");
}
