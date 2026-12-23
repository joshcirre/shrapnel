//! Steps don't count how long a text or a list is. These limits do, and only
//! for what somebody does now: a session from before them opens as ever.
mod support;
use serde_json::json;
use shrapnel::{
    language::compile,
    room::{
        App, Image,
        report::Report,
        storage::{Database, Moved},
        upgrade::Plan,
    },
};
use std::{path::Path, time::Instant};
use support::{
    Host, fails, frag,
    lending::{LoanDesk, own, write},
    text,
};

const TOO_MUCH: &str =
    "Too much text, or too many items in lists. Keep them shorter, or do less at once.";

/// `big()` is a text of 1 MiB. It only takes some twenty steps.
const NOTES: &str = r#"app Notes

table notes { id: Int, text: Text, seen: Int = 0 }

signal Mail.send(text: Text)
wire Mail.send = preview

fn big() -> Text:
    var text = "0123456789abcdef"
    for i in [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]:
        text = text + text
    return text

fn half() -> Text:
    return replace(big(), "0123456789abcdef", "01234567")

fn many(count: Int) -> Vec<Int>:
    var list: Vec<Int> = []
    for i in [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19]:
        for j in [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]:
            if i * 10 + j < count:
                list = list + [i * 10 + j]
    return list

pub(web) spark double(count: Int):
    needs notes.write
    var list = [big()]
    for i in many(count):
        list = list + list
    notes.insert(text: "{len(list)} texts")

pub(web) spark save(count: Int):
    needs notes.write
    let text = big()
    for i in many(count):
        notes.insert(text: text)

pub(web) spark change(count: Int):
    needs notes.write
    let text = big()
    for i in many(count):
        notes.update(1, text: text)

pub(web) spark see(count: Int):
    needs notes.write
    for i in 1 to count:
        notes.update(1, seen: i)

pub(web) spark add(count: Int):
    needs notes.write
    for i in 1 to count:
        notes.insert(text: "")
    notes.delete(1)

pub(web) spark mail(count: Int):
    needs Mail.send
    let text = big()
    for i in many(count):
        emit Mail.send(text)

pub(web) spark read(count: Int):
    needs notes.write
    let text = big()
    let other = big()
    for i in many(count):
        for j in [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]:
            if text != other:
                notes.delete(1)
    notes.insert(text: "Read")

pub(web) spark small(count: Int):
    needs notes.write
    let text = big()
    for i in many(count):
        if lower(text) != text:
            notes.delete(1)
    notes.insert(text: "Small")

pub(web) spark take(count: Int):
    needs notes.write
    let text = big()
    let other = big()
    // Most of it goes to what takes no time, or this test takes a minute.
    for i in 1 to 490:
        if text != other:
            notes.delete(1)
    for i in many(count):
        if len(read_csv(text)) != 1 or read_decimal(text, 2) != none:
            notes.delete(1)
    notes.insert(text: "Taken")

pub(web) spark sort(count: Int):
    needs notes.write
    for i in many(count):
        for note in notes by text:
            if note.id == 0:
                notes.delete(1)
    notes.insert(text: "Sorted")

drill "Many":
    human save(1)
    human double(4)
    human change(20)
    expect "Notes" == 2

page "Notes":
    needs notes.read
    metric "Notes" notes.count()
    form "Double" -> double:
        field count "Count"
    form "Save" -> save:
        field count "Count"
    form "Change" -> change:
        field count "Count"
    form "See" -> see:
        field count "Count"
    form "Add" -> add:
        field count "Count"
    form "Mail" -> mail:
        field count "Count"
    form "Read" -> read:
        field count "Count"
    form "Small" -> small:
        field count "Count"
    form "Take" -> take:
        field count "Count"
    form "Sort" -> sort:
        field count "Count"
"#;

/// A session as a version of Frag without limits could leave it.
fn before(file: &Path) {
    let image = own(NOTES);
    let journal = image.compile().unwrap().record("Many").unwrap();
    Database::snapshot(file, image, &journal).unwrap();
}

fn count(desk: &mut LoanDesk) -> i64 {
    desk.view()["metrics"]["Notes"].as_i64().unwrap()
}

/// The page with other parts in it.
fn page(parts: &str) -> String {
    let (start, _) = NOTES.split_once("drill ").unwrap();
    let lines: String = parts.lines().map(|line| format!("    {line}\n")).collect();
    format!("{start}page \"Notes\":\n    needs notes.read\n{lines}")
}

#[test]
fn an_action_can_only_take_so_much() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("app.sqlite");
    let mut desk = LoanDesk::new(&file, own(NOTES));
    desk.done("save", json!({"count":1}));
    for (action, fits, too_much) in [
        ("double", 2, 3),
        ("change", 16, 17),
        ("see", 1000, 1100),
        ("mail", 15, 16),
        ("read", 50, 52),
        ("small", 90, 100),
        ("take", 1, 2),
        ("sort", 100, 130),
        ("save", 15, 16),
    ] {
        let then = count(&mut desk);
        let error = desk.fails(action, json!({"count":too_much}));
        assert_eq!(error["error"], TOO_MUCH, "{action}");
        assert_eq!(error["code"], "app_fault");
        assert_eq!(count(&mut desk), then, "{action}");
        desk.done(action, json!({"count":fits}));
    }
    // A row with nothing in it takes room as well.
    assert_eq!(
        desk.fails("add", json!({"count":170_000}))["error"],
        TOO_MUCH
    );
    // What it turned away is still there, and still checks out.
    let refused = |desk: &mut LoanDesk| desk.view()["refused"].as_array().unwrap().len();
    let turned = refused(&mut desk);
    assert!(turned > 0);
    desk.reopen();
    assert_eq!(refused(&mut desk), turned);
    Database::verify(&file).unwrap();
}

#[test]
fn a_session_from_before_the_limits_still_does_everything() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("app.sqlite");
    before(&file);
    let proof = Database::verify(&file).unwrap();
    let mut desk = LoanDesk::saved(&file);
    assert_eq!(count(&mut desk), 2);
    assert_eq!(desk.fails("double", json!({"count":4}))["error"], TOO_MUCH);
    assert_eq!(desk.send(&json!({"op":"verify"})).0, 200);
    let fork = json!({"op":"change","room":"main","at":3,"id":"fork","action":{"kind":"fork","name":"other"}});
    assert_eq!(desk.send(&fork).0, 200);
    drop(desk);

    let app = write(dir.path(), "notes", NOTES);
    let (_, compared) = frag(&["--app", text(&app), "compare", "--from", text(&file)]);
    assert_eq!(compared["matches"], true, "{compared}");
    let next = NOTES.replace("metric \"Notes\"", "heading \"Mine\"\n    metric \"Notes\"");
    let moved = Database::bring_up(&file, &own(&next), &Plan::default(), 2, None).unwrap();
    assert!(matches!(moved, Moved::Updated));
    let mut desk = LoanDesk::saved(&file);
    assert_eq!(count(&mut desk), 2);
    drop(desk);
    let after = Database::verify(&file).unwrap();
    assert_eq!(
        (&proof["events"], &after["upgrades"]),
        (&json!(3), &json!(1))
    );
}

#[test]
fn a_test_of_the_program_says_so_too() {
    let dir = tempfile::tempdir().unwrap();
    let app = write(dir.path(), "notes", NOTES);
    fails(&["--app", text(&app), "check", "--json"], TOO_MUCH);
    let (passed, report) = frag(&["test", text(&app), "--json"]);
    assert!(!passed && report.to_string().contains(TOO_MUCH), "{report}");
    let page = page("for i in many(17):\n    text big()");
    let app = write(dir.path(), "page", &page);
    fails(&["--app", text(&app), "check", "--json"], TOO_MUCH);
}

/// Whoever writes a program that takes too much hears that from any command,
/// and doesn't lose the memory of the computer to it.
#[test]
fn a_new_program_stops_wherever_somebody_starts_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    // The drill is of a size that a computer takes without any trouble.
    let drill = write(dir.path(), "drill", NOTES);
    let page = write(
        dir.path(),
        "page",
        &page("for i in many(17):\n    text big()"),
    );
    let light = write(
        dir.path(),
        "light",
        &NOTES.replace("double(4)", "double(1)"),
    );
    let file = path("new.sqlite");
    for app in [&drill, &page].map(|app| text(app)) {
        let stopped = Host::start(Path::new(app), &file, None).err();
        assert!(stopped.unwrap().contains(TOO_MUCH));
        fails(&["--app", app, "hunt"], TOO_MUCH);
        fails(&["--app", app, "trial"], TOO_MUCH);
        fails(&["--app", app, "hunt", text(&light)], TOO_MUCH);
    }
    assert!(!file.exists());
    let out = path("record.sqlite");
    let record = ["--app", text(&drill), "record", "Many", "--out", text(&out)];
    fails(&record, TOO_MUCH);
    fails(&["--app", text(&page), "play"], TOO_MUCH);

    // A session that has this program already still opens with it.
    before(&file);
    Host::start(&drill, &file, None).unwrap();
}

/// The same for an app without a page, also where it waited for somebody.
#[test]
fn a_call_and_a_run_stop_as_well() {
    let source = r#"app Wait

table log { id: Int, n: Int }
signal Review.ok(n: Int) -> Bool
wire Review.ok = approval

fn size(times: Int) -> Int:
    var text = "0123456789abcdef"
    for i in 1 to 16:
        text = text + text
    var list = [text]
    for i in 1 to times:
        list = list + list
    return len(list)

pub(cli) fuse ask(first: Int, last: Int):
    needs log.write, Review.ok
    let n = size(first)
    ok <- Review.ok(n)
    let more = size(last)
    log.insert(n: n + more)

pub(web, cli) spark add(times: Int):
    needs log.write
    log.insert(n: size(times))

page "Wait":
    needs log.read
    metric "Log" log.count()
    button "Add" -> add(1)
    button "Too much" -> add(4)
"#;
    let dir = tempfile::tempdir().unwrap();
    let app = write(dir.path(), "wait", source);
    let file = dir.path().join("wait.sqlite");
    let run = |rest: &[&str]| frag(&[&["--app", text(&app), "--db", text(&file)], rest].concat());
    let heavy = |(ok, said): (bool, serde_json::Value)| {
        assert!(!ok && said.to_string().contains(TOO_MUCH), "{said}");
    };
    heavy(run(&["call", "add", r#"{"times":4}"#]));
    heavy(run(&["call", "ask", r#"{"first":4,"last":1}"#]));
    assert!(run(&["call", "ask", r#"{"first":1,"last":4}"#]).0);
    assert!(run(&["call", "ask", r#"{"first":1,"last":2}"#]).0);
    heavy(run(&["resume", "1", "--step", "1", "true"]));
    // One that waits since before there were limits can finish.
    let db = rusqlite::Connection::open(&file).unwrap();
    let query = "SELECT data FROM runs WHERE id=2";
    let saved: String = db.query_row(query, [], |row| row.get(0)).unwrap();
    let saved = saved.replace(r#""first":1"#, r#""first":4"#);
    let saved = saved.replace(r#""args":{"n":2}"#, r#""args":{"n":16}"#);
    assert!(saved.contains(r#""n":16"#), "{saved}");
    db.execute("UPDATE runs SET data=?1 WHERE id=2", [saved])
        .unwrap();
    let (done, said) = run(&["resume", "2", "--step", "1", "true"]);
    assert!(done, "{said}");

    let play = |rest: &[&str]| frag(&[&["--app", text(&app), "play"], rest].concat());
    heavy(play(&["2"]));
    heavy(play(&[r#"add={"times":4}"#]));
    assert!(play(&["1", "1"]).0);
}

/// Whoever wants to know why gets the rows, and not a page without an end.
#[test]
fn the_rows_are_there_when_the_page_shows_too_much() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("app.sqlite");
    drop(LoanDesk::new(
        &file,
        own(&page("for i in many(17):\n    text big()")),
    ));
    let report = Database::rows(&file, "main", None).unwrap();
    let error = report["page_error"].as_str().unwrap_or_default();
    assert!(error.contains(TOO_MUCH), "{error}");
    assert_eq!(report["tables"]["notes"], json!([]));
}

/// Two versions are compared by doing it again with each. What one of them
/// can't do for somebody, nobody has to wait for here either.
#[test]
fn a_new_version_is_tried_within_the_limits() {
    let dir = tempfile::tempdir().unwrap();
    let form =
        "metric \"Notes\" notes.count()\nform \"Double\" -> double:\n    field count \"Count\"";
    let heavy = page(form);
    let light = heavy.replace("var list = [big()]", "var list = [1]");
    let try_out = |file: &Path, source: &str| {
        let report = Database::upgrade(file, own(source), Plan::default(), "Maya", None).unwrap();
        let compared = Database::compare(file, compile(source).unwrap(), true).unwrap();
        (report["differences"][0].clone(), compared)
    };
    let file = dir.path().join("light.sqlite");
    LoanDesk::new(&file, own(&light)).done("double", json!({"count":4}));
    let (changed, compared) = try_out(&file, &heavy);
    assert_eq!(changed["blocked"], TOO_MUCH, "{changed}");
    assert_eq!(
        compared["first_difference"]["error"], TOO_MUCH,
        "{compared}"
    );

    // And the other way around, where nobody could do it until now.
    let file = dir.path().join("heavy.sqlite");
    LoanDesk::new(&file, own(&heavy)).fails("double", json!({"count":4}));
    let (changed, compared) = try_out(&file, &light);
    assert_eq!(changed["reason"], TOO_MUCH, "{changed}");
    assert_eq!(changed["allowed"], true, "{changed}");
    assert_eq!(compared["matches"], true, "{compared}");
}

/// An upgrade keeps what a changed function got, to ask both versions. A loop
/// can pass a long row on thousands of times, and write it in between.
#[test]
fn an_upgrade_keeps_only_so_much_of_what_a_function_got() {
    let dir = tempfile::tempdir().unwrap();
    let source = r#"app Sizes

table notes { id: Int, text: Text, n: Int = 0 }

fn size(note: notes) -> Int:
    return len(note.text)

pub(web) spark add():
    needs notes.write
    var text = "0123456789abcdef"
    for i in 1 to 12:
        text += text
    notes.insert(text: text)

pub(web) spark tap(id: Int):
    needs notes.write
    let note = notes.get(id)
    for i in 1 to 3000:
        notes.update(id, n: i)
        notes.update(id, n: size(note))

fn twice(n: Int) -> Int:
    return n * 2

pub(web) spark churn():
    needs notes.write
    var text = "0123456789abcdef"
    for i in 1 to 12:
        text += text
    for i in 1 to 200:
        let id = notes.insert(text: text)
        require twice(i) > 0 else "Not this one."
        notes.delete(id)

page "Sizes":
    needs notes.read
    button "Add" -> add()
    button "Churn" -> churn()
    for note in notes:
        button "Tap" -> tap(note.id)
"#;
    let file = dir.path().join("sizes.sqlite");
    let mut desk = LoanDesk::new(&file, own(source));
    desk.done("add", json!({}));
    desk.done("tap", json!({}));
    let next = source.replace("return len(note.text)", "return 0 + len(note.text)");
    let report = Database::upgrade(&file, own(&next), Plan::default(), "Maya", None).unwrap();
    let untested = &report["untested"][0];
    assert_eq!(untested["seen"], "same answer as before every time");
    let calls = untested["calls"].as_u64().unwrap();
    assert!((10..1000).contains(&calls), "{calls} calls of 64 KiB");

    // Each call keeps the row that was there then, also once it is gone.
    let file = dir.path().join("churn.sqlite");
    let mut desk = LoanDesk::new(&file, own(source));
    for _ in 0..4 {
        desk.done("churn", json!({}));
    }
    let next = source.replace("return n * 2", "return 2 * n");
    let report = Database::upgrade(&file, own(&next), Plan::default(), "Maya", None).unwrap();
    let calls = report["untested"][0]["calls"].as_u64().unwrap();
    assert!((10..600).contains(&calls), "{calls} calls of 64 KiB");
}

/// It would be stopped for somebody, so it is a mistake for a hunt too.
#[test]
fn a_hunt_stops_where_somebody_would_be_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let press = |count| page(&format!("button \"Double\" -> double({count})"));
    let old = write(dir.path(), "old", &press(1));
    let new = write(dir.path(), "new", &press(12));
    let (ok, report) = frag(&["--app", text(&new), "hunt"]);
    assert!(!ok, "{report}");
    assert_eq!(report["mistakes"][0]["error"], TOO_MUCH, "{report}");
    let (_, report) = frag(&["--app", text(&new), "hunt", text(&old)]);
    let error = &report["mistakes"][0]["error"];
    assert_eq!(error, TOO_MUCH, "{report}");
}

/// It remembers each way that it went, with the rows that were written there.
#[test]
fn a_hunt_remembers_only_so_much() {
    let dir = tempfile::tempdir().unwrap();
    let source = r#"app Sizes

table notes { id: Int, n: Int }

pub(web) spark add(n: Int):
    needs notes.write
    for i in 1 to 20000:
        notes.insert(n: n)

page "Sizes":
    needs notes.read
    metric "Notes" notes.count()
    form "Add" -> add:
        field n "How many"
"#;
    let app = write(dir.path(), "sizes", source);
    let (ok, report) = frag(&["--app", text(&app), "hunt", "--tries", "14"]);
    assert!(ok, "{report}");
    assert_eq!(report["out_of_room"], true, "{report}");
    let small = source.replace("20000", "2");
    let app = write(dir.path(), "small", &small);
    let (_, report) = frag(&["--app", text(&app), "hunt", "--tries", "14"]);
    assert_eq!(report["out_of_room"], false, "{report}");
}

#[test]
fn a_page_can_only_show_so_much() {
    let dir = tempfile::tempdir().unwrap();
    let opens = |name: &str, parts: &str, seed: &str| {
        let image = shrapnel::room::Image {
            seed: seed.into(),
            ..own(&page(parts))
        };
        let file = dir.path().join(format!("{name}.sqlite"));
        let _ = std::fs::remove_file(&file);
        let (status, view) = LoanDesk::new(&file, image).send(&json!({"op":"view"}));
        let heavy = format!("Rendering Notes: {TOO_MUCH}");
        assert!(status == 200 || view["error"] == heavy, "{name}: {view}");
        status == 200
    };
    for (name, part) in [
        ("text", "text line"),
        ("fact", "fact \"Line\" line"),
        ("metric", "metric \"{i} {line}\" i"),
        ("bar", "bar line from 0 to 1 of 2"),
        ("details", "details line:\n        text \"Inside\""),
        ("link", "link line to \"/example/\""),
        (
            "address",
            "link \"Mail\" to \"mailto:a@b.example?body={line}\"",
        ),
        ("label", "button \"{i} {line}\" -> save(i)"),
        ("detail", "button \"Save\" detail \"{i} {line}\" -> save(i)"),
        (
            "confirm",
            "button \"Save\" confirm line detail \"{i}\" -> save(i)",
        ),
    ] {
        let parts = |count| format!("let line = half()\nfor i in many({count}):\n    {part}");
        assert!(opens(name, &parts(31), "{}"), "{name}");
        assert!(!opens(name, &parts(33), "{}"), "{name}");
    }
    // So does a part without any text.
    let button = "for i in 1 to 70000:\n    button \"{i}\" -> save(i)";
    assert!(!opens("buttons", button, "{}"));
    // What people read for the values of an enum goes with each form, too.
    let size = format!(
        "enum Size {{ Small \"{}\", Large \"Large\" }}\n\npub(web) spark fit(at: Int, size: Size):\n    needs notes.write\n    notes.delete(at)\n\npage ",
        "x".repeat(8000)
    );
    for (count, status) in [(1900, 200), (2100, 422)] {
        let forms = format!(
            "for i in 1 to {count}:\n    form \"{{i}}\" -> fit:\n        bind at = i\n        field size \"Size\""
        );
        let file = dir.path().join(format!("sizes-{count}.sqlite"));
        let source = page(&forms).replace("page ", &size);
        let mut desk = LoanDesk::new(&file, own(&source));
        assert_eq!(desk.send(&json!({"op":"view"})).0, status, "{count}");
    }
    // A long list of rows is only sent once. A short one goes with each form.
    let rows = |count: usize| {
        let name = "x".repeat(1_000_000 / count);
        let rows: Vec<_> = (1..=count).map(|id| json!({"id":id,"text":name})).collect();
        json!({"notes":rows}).to_string()
    };
    let forms = "for i in many(17):\n    form \"{i}\" -> save:\n        field count \"Which\" from notes show text";
    let forms = forms.replace(
        "-> save:",
        "detail \"{i}\" -> pick:\n        bind other = i",
    );
    let pick = "pub(web) spark pick(count: Int, other: Int):\n    needs notes.write\n    notes.delete(count)\n\npage ";
    let source = page(&forms).replace("page ", pick);
    for (count, status) in [(20, 200), (4, 422)] {
        let file = dir.path().join(format!("{count}.sqlite"));
        let image = shrapnel::room::Image {
            seed: rows(count),
            ..own(&source)
        };
        let (found, view) = LoanDesk::new(&file, image).send(&json!({"op":"view"}));
        assert_eq!(found, status, "{}", view["error"]);
    }
}

#[test]
fn a_list_that_every_form_offers_is_only_written_down_once() {
    let dir = tempfile::tempdir().unwrap();
    let forms = "for i in 1 to 1500:\n    form \"{i}\" -> pick:\n        bind other = i\n        field count \"Which\" from notes show text";
    let pick = "pub(web) spark pick(count: Int, other: Int):\n    needs notes.write\n    notes.delete(count)\n\npage ";
    let source = page(forms).replace("page ", pick);
    let time = |count: i64| {
        let rows: Vec<_> = (1..=count)
            .map(|id| json!({"id":id,"text":"Note"}))
            .collect();
        let image = shrapnel::room::Image {
            seed: json!({ "notes": rows }).to_string(),
            ..own(&source)
        };
        // A busy computer is slow for a moment, and hardly ever three times.
        let view = |part| {
            let file = dir.path().join(format!("{count}-{part}.sqlite"));
            let mut desk = LoanDesk::new(&file, image.clone());
            let start = Instant::now();
            assert_eq!(desk.view()["choices"].as_array().unwrap().len(), 1500);
            start.elapsed()
        };
        (0..3).map(view).min().unwrap()
    };
    let (short, long) = (time(20), time(2000));
    assert!(long < short * 10, "{short:?} and {long:?}");
}

#[test]
fn nobody_can_lock_themselves_out_of_a_page() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("app.sqlite");
    let shows = NOTES.replace(
        "    metric \"Notes\" notes.count()\n",
        "    metric \"Notes\" notes.count()\n    for note in notes:\n        text note.text\n",
    );
    let (start, rest) = shows.split_once("drill ").unwrap();
    let (_, rest) = rest.split_once("page ").unwrap();
    let mut desk = LoanDesk::new(&file, own(&format!("{start}page {rest}")));
    desk.done("save", json!({"count":12}));
    let error = desk.fails("save", json!({"count":12}));
    assert_eq!(error["error"], format!("Rendering Notes: {TOO_MUCH}"));
    assert_eq!(count(&mut desk), 12);
    drop(desk);

    // A release that shows more than a page can have waits for a better one.
    let twice = format!("{start}page {rest}").replace(
        "        text note.text\n",
        "        text note.text\n        caption note.text\n",
    );
    let moved = Database::bring_up(&file, &own(&twice), &Plan::default(), 2, None).unwrap();
    let Moved::Kept { why, report } = moved else {
        panic!("it fits");
    };
    // What they wrote is too long to send, and without it the page opens.
    assert_eq!(why, "The new page cannot open these rows.");
    assert!(report.is_none());
    let mut desk = LoanDesk::new(&file, own(&format!("{start}page {rest}")));
    assert_eq!(count(&mut desk), 12);
}

#[test]
fn a_report_about_it_fails_again_until_it_is_fixed() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("app.sqlite");
    let mut desk = LoanDesk::new(&file, own(NOTES));
    // Four times is too much now, and nothing for a computer.
    desk.fails("double", json!({"count":4}));
    drop(desk);
    let report = Database::report(&file, 1, false).unwrap();
    assert_eq!(report.error, TOO_MUCH);
    let size = serde_json::to_vec(&report).unwrap().len();
    assert!(size < 100_000, "{size}");
    assert_eq!(report.repeat().unwrap()["result"], "fails");
    // One that somebody made up gets no further.
    let mut other = json!(report);
    other["id"] = json!("0");
    other["error"] = json!("Division by zero");
    let made_up: Report = serde_json::from_value(other.clone()).unwrap();
    let why = made_up.repeat().unwrap_err().to_string();
    assert_eq!(why, format!("This report cannot be run again. {TOO_MUCH}"));
    // Nothing else in it runs at all, so nobody waits for its drills.
    other = json!(report);
    let drill = NOTES.replace("expect \"Notes\" == 2", "expect \"Notes\" == 3");
    other["image"]["source"] = json!(drill);
    let drill: Report = serde_json::from_value(other).unwrap();
    assert_eq!(drill.repeat().unwrap()["result"], "fails");
    let other = NOTES.replace("{len(list)} texts", "{len(list)} of them");
    let again = report.with(&own(&other), &Plan::default()).unwrap();
    assert_eq!(again["result"], "fails", "{again}");
    let fixed = NOTES.replace("var list = [big()]", "var list = [1]");
    let works = report.with(&own(&fixed), &Plan::default()).unwrap();
    assert_eq!(works["result"], "works", "{works}");

    // The app asks them to try again once it can work.
    for (release, (source, tries)) in [(2, (other, 0)), (3, (fixed, 1))] {
        let moved = Database::bring_up(&file, &own(&source), &Plan::default(), release, None);
        assert!(matches!(moved.unwrap(), Moved::Updated));
        let view = LoanDesk::saved(&file).view();
        let offered = view["unfinished"].as_array().map_or(0, Vec::len);
        assert_eq!(offered, tries, "{view}");
    }
}

const BANK: &str = r#"app Bank

table files { id: Int, content: Text }
table payments { id: Int, day: Date, name: Text, cents: Int }

pub(web) spark add(file: Int):
    needs files.read, payments.write
    let found = files.get(file)
    let before = payments.max(id) ?? 0
    for cells in read_csv(found.content):
        let day = read_date(cells[0], "D-M-YYYY")
        require day != none else "“{cells[0]}” is no day."
        let cents = read_decimal(cells[2], 2)
        require cents != none else "“{cells[2]}” is no amount."
        if payments.count(id <= before, day: day, name: cells[1], cents: cents) == 0:
            payments.insert(day: day, name: cells[1], cents: cents)

page "Bank":
    needs payments.read
    metric "Payments" payments.count()
    metric "Together" payments.sum(cents)
    form "Add" -> add:
        field file "File"
"#;

#[test]
fn an_action_can_read_the_file_of_a_bank_at_once() {
    let rest = "\"Card payment, 14:05\";\"NL00TEST0123456789\";;EUR;;Booked;;\"\";1.234,56";
    let line = |n: usize| {
        let (day, month) = (n % 28 + 1, n / 28 % 12 + 1);
        format!(
            "{day}-{month}-2026;\"Shop; {n}\";\"-1.012,5{}\";{rest}\r\n",
            n % 10
        )
    };
    let year: String = (0..5_000).map(line).collect();
    let files = json!({"files":[{"id":1,"content":year},{"id":2,"content":"a;".repeat(300_000)}]});
    let image = Image {
        seed: files.to_string(),
        ..own(BANK)
    };
    let dir = tempfile::tempdir().unwrap();
    let mut desk = LoanDesk::new(&dir.path().join("app.sqlite"), image);
    // The second time, all of them are there.
    for _ in 0..2 {
        desk.done("add", json!({"file":1}));
        let metrics = desk.view()["metrics"].clone();
        assert_eq!(metrics, json!({"Payments":5_000,"Together":-506_272_500}));
    }
    assert_eq!(desk.fails("add", json!({"file":2}))["error"], TOO_MUCH);
}

/// A program that passes its check also has to run, on the small stack of a
/// thread. These used to end the whole process.
#[test]
fn a_value_or_a_block_can_only_go_so_deep() {
    let value = |of: &str, code: String| {
        format!(
            "app Deep\n\nfn deep() -> {of}:\n    return {code}\n\npage \"Deep\":\n    text \"{{deep()}}\"\n"
        )
    };
    let brackets = |n: usize| value("Int", format!("{}1{}", "(".repeat(n), ")".repeat(n)));
    let nots = |n: usize| value("Bool", format!("{}true", "not ".repeat(n)));
    let sum = |n: usize| value("Int", format!("{}1", "1 + ".repeat(n)));
    // Each step is short, and they stand on each other's left side.
    let stairs = |n: usize| {
        let step = format!("{})", " + 1".repeat(100));
        value("Int", format!("{}1{}", "(".repeat(n), step.repeat(n)))
    };
    let blocks = |n: usize| {
        let mut code = "app Deep\n\npage \"Deep\":\n".to_owned();
        for level in 1..=n {
            code += &format!("{}panel:\n", "    ".repeat(level));
        }
        code + &format!("{}text \"x\"\n", "    ".repeat(n + 1))
    };
    let fine = [brackets(190), nots(190), sum(499), stairs(4), blocks(190)];
    // The threads of a server have 2 MiB. Without optimizing, each level takes
    // many times what it takes there.
    let stack = if cfg!(debug_assertions) { 64 } else { 2 } << 20;
    let run = move || {
        for source in fine {
            // Making the app also draws its page.
            let program = compile(&source).unwrap();
            App::new(program, Default::default(), Default::default()).unwrap();
        }
    };
    let thread = std::thread::Builder::new().stack_size(stack);
    thread.spawn(run).unwrap().join().unwrap();
    let deep =
        [brackets(5_000), nots(5_000), blocks(1_000)].map(|code| (code, "nesting exceeds 200"));
    let long = [sum(501), sum(50_000), stairs(6)].map(|code| (code, "more than 500 parts"));
    let refused = move || {
        for (source, reason) in deep.into_iter().chain(long) {
            let error = format!("{:#}", compile(&source).unwrap_err());
            assert!(error.contains(reason), "{error}");
        }
    };
    let thread = std::thread::Builder::new().stack_size(stack);
    thread.spawn(refused).unwrap().join().unwrap();
}
