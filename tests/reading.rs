//! Looking into a saved session, or into the folder a packaged app keeps it in.
mod support;
use serde_json::{Value, json};
use shrapnel::room::Role;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use support::{Desk, fails, frag, frag_at, text};

const LOANS: &str = r#"
app Borrowed

enum Kind { Book, Tool }

table loans { id: Int, item: Text, kind: Kind, cents: Int, due: Date?, back: Date? }

pub(web) spark lend(item: Text, kind: Kind, cents: Int, due: Date?):
    needs loans.write
    require due == none or due >= today() else "That day has passed."
    loans.insert(item: item, kind: kind, cents: cents, due: due)

pub(web) spark give_back(loan: Int):
    needs loans.write
    loans.update(loan, back: today())

page "Borrowed":
    needs loans.read
    metric "Late" loans.count(back: none, due < today()) tone danger
    metric "Worth" loans.sum(cents, back: none) decimals 2
    for loan in loans where loan.back == none by due, item:
        button "It's back" detail loan.item -> give_back(loan.id)
    form "Lend something" -> lend:
        field item "What"
        field kind "Kind"
        field cents "Worth" decimals 2
        field due "Due back"
"#;

/// Three steps and an attempt that a rule stopped, in an app's data folder.
fn used(dir: &Path) -> (PathBuf, PathBuf) {
    let app = dir.join("borrowed.shr");
    fs::write(&app, LOANS).unwrap();
    fs::write(
        dir.join("borrowed.seed.json"),
        r#"{"loans":[{"id":1,"item":"Ladder","kind":"Tool","cents":4500,"due":null,"back":null}]}"#,
    )
    .unwrap();
    let data = dir.join("data");
    fs::create_dir(&data).unwrap();
    let mut desk = Desk::new(&data.join("app.sqlite"), &app, "2026-03-02T09:30:00");
    let dune = json!({"item":"Dune","kind":"Book","cents":1250,"due":"2026-03-05"});
    desk.does("Lend something", dune);
    desk.refuses(
        "Lend something",
        json!({"item":"Emma","kind":"Book","cents":900,"due":"2026-03-01"}),
        "That day has passed.",
    );
    desk.now = "2026-03-04T18:00:00".into();
    desk.does("It's back/Ladder", json!({}));
    (app, data)
}

fn read(now: &str, args: &[&str]) -> Value {
    let (ok, report) = frag_at(now, args);
    assert!(ok, "{args:?}: {report}");
    report
}

#[test]
fn a_session_shows_its_rows_like_a_seed_file() {
    let dir = tempfile::tempdir().unwrap();
    let (app, data) = used(dir.path());
    let file = data.join("app.sqlite");
    let now = "2026-03-07T08:00:00";
    let report = read(now, &["--app", text(&file), "state"]);
    let ladder =
        json!({"id":1,"item":"Ladder","kind":"Tool","cents":4500,"due":null,"back":"2026-03-04"});
    let dune =
        json!({"id":2,"item":"Dune","kind":"Book","cents":1250,"due":"2026-03-05","back":null});
    assert_eq!(report["tables"], json!({"loans":[ladder, dune]}));
    assert_eq!(report["columns"]["loans"][4], "due: Date?");
    assert_eq!([&report["step"], &report["steps"]], [2, 2]);
    // The page is as it would be today, when the book is late.
    assert_eq!(report["metrics"], json!({"Late":1,"Worth":1250}));

    // The folder, the file after the command and the file in --app are the same.
    for args in [
        ["--app", text(&data), "state", "main"],
        ["state", text(&data), "--json", "--no-emoji"],
        ["state", text(&file), "--json", "--no-emoji"],
    ] {
        assert_eq!(read(now, &args), report, "{args:?}");
    }

    // An earlier step is seen at its own moment.
    let before = read(now, &["--app", text(&data), "state", "--at", "1"]);
    assert_eq!(before["tables"]["loans"][0]["back"], Value::Null);
    assert_eq!(before["metrics"], json!({"Late":0,"Worth":5750}));
    assert_eq!(before["now"], "2026-03-02T09:30:00");

    // These tables are a seed file as they are.
    let seed = dir.path().join("borrowed.seed.json");
    fs::write(seed, report["tables"].to_string()).unwrap();
    let (ok, checked) = frag(&["--app", text(&app), "check", "--json"]);
    assert!(ok, "{checked}");
}

#[test]
fn a_session_tells_what_happened() {
    let dir = tempfile::tempdir().unwrap();
    let (_, data) = used(dir.path());
    let report = read("2026-03-07T08:00:00", &["--app", text(&data), "history"]);
    let history = report["history"].as_array().unwrap();
    let kinds: Vec<_> = history
        .iter()
        .map(|item| (&item["kind"], &item["step"]))
        .collect();
    assert_eq!(
        kinds,
        [
            (&json!("applied"), &json!(1)),
            (&json!("refused"), &Value::Null),
            (&json!("applied"), &json!(2)),
        ]
    );
    assert_eq!(history[0]["args"]["item"], "Dune");
    assert_eq!(history[0]["rows"][0]["now"]["id"], 2);
    assert!(history[0]["rows"][0].get("was").is_none());
    assert_eq!(history[1]["error"], "That day has passed.");
    assert_eq!(history[1]["args"]["item"], "Emma");
    assert_eq!(history[1]["report"], 1);
    assert_eq!(
        history[2]["rows"],
        json!([{"table":"loans","id":1,"was":{"back":null},"now":{"back":"2026-03-04"}}])
    );

    let shown = read(
        "2026-03-07T08:00:00",
        &["--app", text(&data), "history", "--text"],
    );
    let shown = shown.as_str().unwrap();
    for line in [
        "step 1    2026-03-02 09:30  Ana · Lend something\n",
        "          What: Dune · Kind: Book · Worth: 12.50 · Due back: 2026-03-05\n",
        "          lend(cents: 1250, due: 2026-03-05, item: \"Dune\", kind: \"Book\")\n",
        "          loans #2 is new: item \"Dune\", kind \"Book\", cents 1250, due 2026-03-05\n",
        "after 1   2026-03-02 09:30  Ana · Lend something · refused\n",
        "          That day has passed.\n",
        "step 2    2026-03-04 18:00  Ana · It's back · Ladder\n",
        "          loans #1 back none → 2026-03-04\n",
    ] {
        assert!(shown.contains(line), "{line}\n{shown}");
    }
    let rows = read(
        "2026-03-07T08:00:00",
        &["--app", text(&data), "state", "--text"],
    );
    let rows = rows.as_str().unwrap();
    for line in [
        "Step 2 of 2, seen at 2026-03-07 08:00\n",
        "On the page: Late 1, Worth 12.50\n",
        "loans · 2 rows\n",
        "  id  item    kind  cents  due         back\n",
        "   1  Ladder  Tool   4500  none        2026-03-04\n",
    ] {
        assert!(rows.contains(line), "{line}\n{rows}");
    }
}

const VISITS: &str = r#"
app Visits

enum Size { Small, DvdBox "DVD box", ExtraLarge }

table people { id: Int, name: Text, notes: Text?, born: Date? }
table visits { id: Int, person: Int, size: Size, at: DateTime, fee: Int, paid: Bool, words: Text }

pub(web) spark meet(name: Text, notes: Text?, born: Date?):
    needs people.write
    people.insert(name: name, notes: notes, born: born)

pub(web) spark change(id: Int, name: Text, notes: Text?, born: Date?):
    needs people.write
    people.update(id, name: name, notes: notes, born: born)

pub(web, agent) spark visit(person: Int, size: Size, at: DateTime, fee: Int, paid: Bool, words: Text):
    needs visits.write
    visits.insert(person: person, size: size, at: at, fee: fee, paid: paid, words: words)

page "Visits":
    needs people.read, visits.read
    metric "Visits" visits.count()
    form "Visit" -> visit:
        field person "Who" from people show name
        field size "Size"
        field at "When"
        field fee "Fee" decimals 2
        field paid "Paid?"
        field words "Words"
    form "Meet" -> meet:
        field name "Name"
        field notes "Anything to know?" lines 3
        field born "Born"
    for person in people:
        form "Save" detail person.name -> change:
            bind id = person.id
            field name "Name" default person.name
            field notes "Anything to know?" default person.notes lines 3
            field born "Born" default person.born
"#;

fn filled(view: &Value) -> Vec<&str> {
    let lines = view["history"].as_array().unwrap().iter();
    lines
        .map(|line| line["filled"].as_str().unwrap_or_default())
        .collect()
}

#[test]
fn a_history_says_what_somebody_filled_in() {
    let dir = tempfile::tempdir().unwrap();
    let (app, file) = (dir.path().join("visits.shr"), dir.path().join("a.sqlite"));
    fs::write(&app, VISITS).unwrap();
    let mut desk = Desk::new(&file, &app, "2026-03-02T09:30:00");
    let long = "So that nobody forgets it, this goes on and on,\nover more than one line.";
    desk.does("Meet", json!({"name":"Noor","notes":long,"born":null}));
    let visit = |size: &str, paid: bool| {
        json!({"person":1,"size":size,"at":"2026-03-02T14:15:00","fee":1250,"paid":paid,
            "words":"Until next week"})
    };
    desk.does("Visit", visit("DvdBox", true));
    // The name somebody had then is the one in the history.
    desk.does("Save/Noor", json!({"name":"Nora","notes":long,"born":null}));
    desk.does("Visit", visit("ExtraLarge", false));
    // A form that somebody sends as it was says what it has.
    desk.does("Save/Nora", json!({"name":"Nora","notes":long,"born":null}));
    let some = json!({"name":"Nora","notes":null,"born":"1990-02-28"});
    desk.does("Save/Nora", some);
    let draft = desk.offer("Visit", visit("Small", false));
    assert_eq!(desk.ask("Bot", Role::Agent, &draft).status, 200);
    let view = desk.view();
    let expected = [
        "Name: Noor · Anything to know? So that nobody forgets it, this goes on and on, over more th…",
        "Who: Noor · Size: DVD box · When: 2026-03-02 14:15 · Fee: 12.50 · …",
        "Name: Nora",
        "Who: Nora · Size: Extra Large · When: 2026-03-02 14:15 · Fee: 12.50 · …",
        "Name: Nora · Anything to know? So that nobody forgets it, this goes on and on, over more th…",
        "Anything to know? left empty · Born: 1990-02-28",
        "Who: Nora · Size: Small · When: 2026-03-02 14:15 · Fee: 12.50 · …",
    ];
    assert_eq!(filled(&view), expected);

    // An agent reads its own words, and nobody else's.
    let look = json!({"op":"view"});
    let seen = desk.ask("Bot", Role::Agent, &look).body;
    assert_eq!(filled(&seen)[..6], [""; 6]);
    assert_eq!(filled(&seen)[6], expected[6]);
    for (who, role, body) in [
        ("Guest", Role::Observer, &look),
        ("Other", Role::Agent, &look),
        ("Ana", Role::Reviewer, &json!({"op":"view","brief":true})),
    ] {
        let seen = desk.ask(who, role, body).body;
        assert!(filled(&seen).iter().all(|it| it.is_empty()), "{who}");
    }

    assert_eq!(desk.review("Ana", "approve", 7).status, 200);
    assert_eq!(filled(&desk.view())[7], expected[6]);

    // It is worked out again from the decisions.
    drop(desk);
    let mut desk = Desk::again(&file, "2026-03-07T08:00:00");
    let view = desk.view();
    assert_eq!(filled(&view)[..7], expected);
    let report = read("2026-03-07T08:00:00", &["history", text(&file)]);
    assert_eq!(filled(&report), filled(&view));
    assert_eq!(report["history"][2]["detail"], "Noor");
}

#[test]
fn a_history_names_a_single_field_unless_that_is_said_already() {
    let dir = tempfile::tempdir().unwrap();
    let (app, file) = (dir.path().join("bills.shr"), dir.path().join("b.sqlite"));
    let source = r#"
app Bills

table bills { id: Int, text: Text = "" }

pub(web) spark keep(kind: Int, text: Text):
    needs bills.write
    bills.insert(text: text)

page "Bills":
    needs bills.read
    form "Send" detail "Draft 140" -> keep:
        bind kind = 1
        field text "Days to pay"
    form "Add a tag" -> keep:
        bind kind = 2
        field text "Tag"
    form "Save" detail "The discount in %" -> keep:
        bind kind = 3
        field text "Discount in %"
    form "Move" -> keep:
        bind kind = 4
        field text "Room"
    form "Answer" -> keep:
        bind kind = 5
        field text "What is sete?"
    form "Ask" -> keep:
        bind kind = 6
        field text "What do you need? Such as milk"
"#;
    fs::write(&app, source).unwrap();
    let mut desk = Desk::new(&file, &app, "2026-03-02T09:30:00");
    for (label, text, expected) in [
        ("Send/Draft 140", "14", "Days to pay: 14"),
        ("Add a tag", "Red", "Red"),
        ("Save/The discount in %", "5.00", "5.00"),
        ("Move", "The Room of Ana", "The Room of Ana"),
        ("Move", "Attic", "Room: Attic"),
        ("Answer", "seven", "What is sete? seven"),
        ("Ask", "Tea", "Tea"),
    ] {
        desk.does(label, json!({"text":text}));
        let view = desk.view();
        assert_eq!(*filled(&view).last().unwrap(), expected, "{label}");
        assert_eq!(view["undo"]["filled"], expected, "{label}");
    }
}

#[test]
fn a_history_leaves_the_questions_out() {
    let dir = tempfile::tempdir().unwrap();
    let (app, file) = (dir.path().join("inn.shr"), dir.path().join("inn.sqlite"));
    let source = r#"
app Inn

table guests { id: Int, name: Text, note: Text, dog: Bool }

pub(web) spark book(name: Text, note: Text, dog: Bool):
    needs guests.write
    guests.insert(name: name, note: note, dog: dog)

pub(web) spark change(id: Int, name: Text, note: Text, dog: Bool):
    needs guests.write
    guests.update(id, name: name, note: note, dog: dog)

page "Inn":
    needs guests.read
    form "Book" -> book:
        field name "Guest"
        field note "What should we know? Such as a late arrival, or a bike" optional
        field dog "Does anybody bring a dog or a cat?"
    for guest in guests:
        form "Save" detail guest.name -> change:
            bind id = guest.id
            field name "Guest" default guest.name
            field note "What should we know? Such as a late arrival, or a bike" optional default guest.note
            field dog "Does anybody bring a dog or a cat?" default guest.dog
"#;
    fs::write(&app, source).unwrap();
    let mut desk = Desk::new(&file, &app, "2026-03-02T09:30:00");
    let guest = |note: &str, dog: bool| json!({"name":"Noor","note":note,"dog":dog});
    for (label, note, dog) in [
        ("Book", "After nine", true),
        ("Save/Noor", "Two bikes", true),
        ("Save/Noor", "Two bikes", false),
        ("Save/Noor", "", false),
    ] {
        desk.does(label, guest(note, dog));
    }
    assert_eq!(
        filled(&desk.view()),
        [
            "Guest: Noor · After nine · Does anybody bring a dog… Yes",
            "Two bikes",
            // These say nothing by themselves.
            "Does anybody bring a dog… No",
            "What should we know? Suc… left empty",
        ]
    );
}

#[test]
fn every_command_for_a_session_takes_it_in_app() {
    let dir = tempfile::tempdir().unwrap();
    let (app, data) = used(dir.path());
    let file = data.join("app.sqlite");
    let (file, folder) = (text(&file), text(&data));
    for command in ["versions", "report", "verify-session"] {
        let (ok, named) = frag(&["--app", file, command]);
        assert!(ok, "{command}: {named}");
        assert_eq!(frag(&[command, file]), (true, named.clone()));
        assert_eq!(frag(&["--app", folder, command]), (true, named));
        // People also stand in a folder without a program.
        let mut there = Command::new(env!("CARGO_BIN_EXE_frag"));
        let there = there.current_dir(folder).args([command, "app.sqlite"]);
        let output = there.output().unwrap();
        assert!(output.status.success(), "{command}: {output:?}");
    }
    let (_, named) = frag(&["report", file, "1"]);
    assert_eq!(named["error"], "That day has passed.", "{named}");
    assert_eq!(frag(&["--app", folder, "report", "1"]), (true, named));

    let newer = dir.path().join("newer.shr");
    fs::write(&newer, LOANS.replace("\"Late\"", "\"Too late\"")).unwrap();
    fs::copy(
        dir.path().join("borrowed.seed.json"),
        dir.path().join("newer.seed.json"),
    )
    .unwrap();
    let (_, preview) = frag(&["--app", text(&newer), "upgrade", file]);
    assert!(preview["approve"].is_string(), "{preview}");
    let (_, other) = frag(&["--app", folder, "upgrade", text(&newer)]);
    assert_eq!(other["approve"], preview["approve"], "{other}");
    let code = preview["approve"].as_str().unwrap();
    let (ok, done) = frag(&["--app", file, "upgrade", text(&newer), "--approve", code]);
    assert!(ok, "{done}");
    let (_, back) = frag(&["--app", file, "revert"]);
    assert!(back["approve"].is_string(), "{back}");
    let (_, told) = frag(&["--app", file, "history"]);
    let last = told["history"].as_array().unwrap().last().unwrap();
    assert_eq!(
        [&last["kind"], &last["version"], &last["label"]],
        [
            &json!("upgraded"),
            &json!(2),
            &json!("Updated the app to version 2")
        ]
    );

    // What people get wrong says what to write.
    fails(
        &["--app", text(&app), "versions"],
        "is a program. Name a session",
    );
    fails(
        &["--app", file, "versions", text(&newer)],
        "Name one session",
    );
    fails(
        &["--app", file, "upgrade", file],
        "Both of these are sessions",
    );
    fails(
        &["--app", file, "report", "--with-text"],
        "Say which attempt",
    );
    fails(
        &["--app", file, "state", "nowhere"],
        "no room nowhere. It has main.",
    );
    fails(&["--app", file, "checkpoint"], "state` shows its rows");
    fails(&["versions", text(dir.path())], "has no app.sqlite");
}

#[test]
fn a_message_names_the_file_once() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("attic.shr");
    fs::write(&app, "app Attic\npage \"Attic\":\n    tittle \"Attic\"\n").unwrap();
    let (ok, report) = frag(&["--app", text(&app), "check", "--json"]);
    assert!(!ok);
    let said = report["error"].as_str().unwrap();
    assert!(said.starts_with(&format!("{}:3:", text(&app))), "{said}");
    assert_eq!(said.matches(text(&app)).count(), 1, "{said}");

    // With two files, it matters which one isn't there.
    fs::write(&app, "app Attic\npage \"Attic\":\n    title \"Attic\"\n").unwrap();
    let gone = dir.path().join("gone.shr");
    let (app, gone) = (text(&app), text(&gone));
    for args in [["--app", app, "hunt", gone], ["--app", gone, "hunt", app]] {
        fails(&args, &format!("Cannot find {gone}."));
    }
}

#[test]
fn whatever_names_a_file_that_is_not_there_says_which_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    fs::write(
        path("attic.shr"),
        "app Attic\npage \"Attic\":\n    title \"Attic\"\n",
    )
    .unwrap();
    let files = [
        "attic.shr",
        "gone",
        "gone.shr",
        "new.sqlite",
        "New.app",
        "new",
    ]
    .map(path);
    let [app, gone, gone_app, saved, package, page] = files.each_ref().map(|file| text(file));
    for args in [
        &["--app", gone_app, "page", "--out", page][..],
        &["--app", gone_app, "customize", "Ana"],
        &["--app", gone_app, "site", "--out", page],
        &["--app", gone_app, "check", "--json"],
    ] {
        fails(args, &format!("Cannot find {gone_app}."));
    }
    for args in [
        &["--app", app, "restore", "--from", gone, "--out", saved][..],
        &["--app", app, "play", "--from", gone],
        &["--app", app, "desktop", "--icon", gone, "--out", package],
        &["recover", gone],
    ] {
        fails(args, &format!("{gone}: "));
    }
    for made in [saved, package, page] {
        assert!(!Path::new(made).exists(), "{made}");
    }
}

#[test]
fn a_page_that_comes_near_its_limit_is_announced() {
    const BOXES: &str = r#"
app Attic
table boxes { id: Int, size: Int }
pub(web) spark add(size: Int):
    needs boxes.write
    boxes.insert(size: size)
page "Attic":
    needs boxes.read
    for box in boxes:
        for other in boxes where other.size > box.size + box.id:
            if other.size > 98:
                text "{other.size} doesn't fit in {box.size}"
    form "Add a box" -> add:
        field size "Size"
"#;
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("attic.shr");
    fs::write(&app, BOXES).unwrap();
    let check = |count: usize| {
        let boxes: Vec<_> = (1..=count)
            .map(|id| json!({"id":id,"size":id * 7 % 100}))
            .collect();
        let seed = json!({"boxes":boxes}).to_string();
        fs::write(dir.path().join("attic.seed.json"), seed).unwrap();
        let (ok, report) = frag(&["--app", text(&app), "check", "--json"]);
        assert!(ok, "{report}");
        report
    };
    let few = check(10);
    assert_eq!(few["page"]["limit"], 1_000_000);
    assert!(few["page"]["steps"].as_u64().unwrap() < 1000, "{few}");
    assert!(few.get("warnings").is_none(), "{few}");
    let many = check(200);
    let warning = many["warnings"][0].as_str().unwrap();
    assert!(
        warning.contains("of the 1,000,000 steps it can take") && warning.contains("`limit`"),
        "{warning}"
    );

    // A session says the same about the rows that somebody really has.
    let file = dir.path().join("attic.sqlite");
    drop(Desk::new(&file, &app, "2026-03-02T09:30:00"));
    let report = read("2026-03-02", &["state", text(&file), "--json"]);
    assert_eq!(report["page"], many["page"]);
    let shown = read("2026-03-02", &["state", text(&file), "--text"]);
    assert!(shown.as_str().unwrap().contains(warning), "{shown}");

    // Both name the loop, and the one in it that looks at every row again.
    let part = &many["page"]["parts"][0];
    assert_eq!(part["code"], "for box in boxes:");
    assert_eq!(part["line"], 9, "{part}");
    assert!(
        part["most"]["code"]
            .as_str()
            .unwrap()
            .starts_with("for other"),
        "{part}"
    );
    assert!(
        shown
            .as_str()
            .unwrap()
            .contains("line 9, `for box in boxes`, most of it in line 10")
    );

    // A page that can't open says what is too much, too.
    let boxes: Vec<_> = (1..=600)
        .map(|id| json!({"id":id,"size":id * 7 % 100}))
        .collect();
    fs::write(
        dir.path().join("attic.seed.json"),
        json!({"boxes":boxes}).to_string(),
    )
    .unwrap();
    let (ok, report) = frag(&["--app", text(&app), "check", "--json"]);
    let error = report["error"].as_str().unwrap();
    assert!(
        !ok && error.contains("steps, and 1,000,000 is the limit:"),
        "{error}"
    );
    assert!(
        error.contains("line 9, `for box in boxes`, most of it in line 10"),
        "{error}"
    );
}

/// What a condition looks at isn't in any of the parts under it.
#[test]
fn the_parts_of_a_page_add_up_to_all_of_it() {
    const BINS: &str = r#"
app Bins
table bins { id: Int, size: Int }
fn larger(size: Int) -> Int:
    needs bins.read
    return bins.count(size > size)
page "Bins":
    needs bins.read
    title "Bins"
    for bin in bins limit 5:
        text "{bin.size} of {larger(bin.size)}"
    panel:
        if larger(9) > 5000:
            heading "Many"
        else if larger(8) > 0:
            text "Some, {larger(7)}"
"#;
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("bins.shr");
    fs::write(&app, BINS).unwrap();
    let bins: Vec<_> = (1..=3000).map(|id| json!({"id":id,"size":id})).collect();
    let seed = json!({"bins":bins}).to_string();
    fs::write(dir.path().join("bins.seed.json"), seed).unwrap();
    let (ok, report) = frag(&["check", text(&app), "--json"]);
    assert!(ok, "{report}");
    let page = &report["page"];
    let steps = |item: &Value| item["steps"].as_u64().unwrap();
    let parts = page["parts"].as_array().unwrap();
    let all: u64 = parts.iter().map(steps).sum();
    assert!(steps(page) - all < 20, "{page}");
    let mut code: Vec<_> = parts
        .iter()
        .map(|it| it["code"].as_str().unwrap())
        .collect();
    code.sort_unstable();
    assert_eq!(
        code,
        [
            "else if larger(8) > 0:",
            "for bin in bins limit 5:",
            "if larger(9) > 5000:",
            "text \"Some, {larger(7)}\"",
        ]
    );
}

/// One of its tabs goes through all payments again for each client. That only
/// shows once there are many.
const DESK: &str = r#"
app Desk
table clients { id: Int, name: Text }
table payments { id: Int, client: Int, day: Date, cents: Int }
pub(web) spark add(name: Text):
    needs clients.write
    clients.insert(name: name)
fn paid(client: Int, first: Date) -> Int:
    needs payments.read
    var cents = 0
    for p in payments where p.day >= first:
        if p.client == client:
            cents = cents + p.cents
    return cents
component Owing():
    needs clients.read, payments.read
    for c in clients:
        text "{c.name} {paid(c.id, 2026-01-01)}"
page "Desk":
    needs clients.read, payments.read
    text "Clients: {clients.count()}"
    tabs:
        tab "Clients":
            for c in clients:
                text c.name
            form "Add" -> add:
                field name "Name"
        tab "Paid":
            Owing()
drill "somebody new is on the list":
    human add("Ada")
    expect "Clients: 1"
"#;

#[test]
fn check_measures_a_page_with_the_rows_of_somebody_else() {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name);
    fs::write(at("desk.shr"), DESK).unwrap();
    let many = |clients: usize, payments: usize| {
        let clients: Vec<_> = (1..=clients)
            .map(|id| json!({"id":id,"name":"Ada"}))
            .collect();
        let payments = (1..=payments)
            .map(|id| json!({"id":id,"client":id % 20 + 1,"day":"2026-02-03","cents":id}));
        json!({"clients":clients,"payments":payments.collect::<Vec<_>>()}).to_string()
    };
    let rows = many(20, 900);
    fs::write(at("year.json"), &rows).unwrap();

    // The app starts empty, and its drill counts on that.
    let (ok, own) = frag(&["check", text(&at("desk.shr")), "--json"]);
    assert!(ok, "{own}");
    assert!(own["page"]["steps"].as_u64().unwrap() < 100, "{own}");
    assert_eq!(own["page"].get("parts"), None);
    let measure = |rows: &Path| {
        let (ok, report) = frag(&[
            "check",
            text(&at("desk.shr")),
            "--seed",
            text(rows),
            "--json",
        ]);
        assert!(ok, "{report}");
        assert_eq!(report["verified_scenarios"], own["verified_scenarios"]);
        report["page"].clone()
    };
    let page = measure(&at("year.json"));
    let part = &page["parts"][0];
    assert_eq!(
        (&part["in"], &part["code"]),
        (&json!("page Desk"), &json!("tab \"Paid\":"))
    );
    assert!(part["steps"].as_u64() > Some(page["steps"].as_u64().unwrap() * 9 / 10));
    assert_eq!(part["most"]["in"], "fn paid");
    assert!(
        part["most"]["code"]
            .as_str()
            .unwrap()
            .starts_with("for p in payments")
    );
    assert_eq!(page["parts"].as_array().unwrap().len(), 1, "{page}");

    // The same from a session, and from the folder that an app keeps it in.
    // The drill would fail on these rows.
    let (app, _) = DESK.split_once("drill").unwrap();
    fs::create_dir(at("Desk")).unwrap();
    fs::write(at("Desk/full.shr"), app).unwrap();
    fs::write(at("Desk/full.seed.json"), &rows).unwrap();
    let (session, app) = (at("Desk/app.sqlite"), at("Desk/full.shr"));
    drop(Desk::new(&session, &app, "2026-03-02T09:30:00"));
    for rows in ["Desk", "Desk/app.sqlite"] {
        let same = measure(&at(rows));
        assert_eq!(
            (&same["steps"], &same["parts"]),
            (&page["steps"], &page["parts"])
        );
    }

    // So many that the page doesn't open anymore.
    fs::write(at("years.json"), many(200, 2000)).unwrap();
    for (rows, said) in [
        (
            "years.json",
            "The page fails with these rows: Rendering Desk",
        ),
        (
            "years.json",
            "`tab \"Paid\"`, most of it in line 11, `for p in payments",
        ),
        ("none.json", "Cannot find"),
    ] {
        let (ok, report) = frag(&[
            "check",
            text(&at("desk.shr")),
            "--seed",
            text(&at(rows)),
            "--json",
        ]);
        let error = report["error"].as_str().unwrap();
        assert!(!ok && error.contains(said), "{error}");
    }
}

#[test]
fn check_reads_the_rows_from_before_a_new_column_as_an_update_does() {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name);
    let (app, _) = DESK.split_once("drill").unwrap();
    let rows = r#"{"clients":[{"id":1,"name":"Ada"}],
        "payments":[{"id":1,"client":1,"day":"2026-02-03","cents":5}]}"#;
    fs::write(at("desk.shr"), app).unwrap();
    fs::write(at("desk.seed.json"), rows).unwrap();
    // As on a Mac, where the folder with an app's data has a space in its path.
    fs::create_dir(at("My Desk")).unwrap();
    let session = at("My Desk/app.sqlite");
    drop(Desk::new(&session, &at("desk.shr"), "2026-03-02T09:30:00"));
    let measure = |program: String, seed: &str| {
        fs::write(at("next.shr"), program).unwrap();
        fs::write(at("next.seed.json"), seed).unwrap();
        let next = at("next.shr");
        frag(&[
            "check",
            text(&next),
            "--seed",
            text(&at("My Desk")),
            "--json",
        ])
    };
    let check = |from: &str, to: &str, seed: &str| {
        assert_eq!(DESK.matches(from).count(), 1);
        measure(DESK.replace(from, to), seed)
    };
    let look = "cents: Int }\ntable look { id: Int, wide: Bool }";
    for (new, seed) in [
        ("cents: Int, note: Text?, sent: Date? }", "{}"),
        ("cents: Int, note: Text?, paid: Bool = false }", "{}"),
        // An update has nothing to put in this one either.
        (look, "{}"),
    ] {
        let (ok, report) = check("cents: Int }", new, seed);
        assert!(ok, "{new}: {report}");
        assert!(report["page"]["steps"].as_u64() > Some(20), "{report}");
    }
    // The page only opens with what an update puts there: the default, and the
    // rows that a new table begins with.
    let page = r#"
    let last = payments.get(1)
    let one = look.get(1)
    text "{100 / (last.floor ?? 0)} {one.wide}"
"#;
    let new = DESK
        .replace("cents: Int }", "cents: Int, floor: Int? = 4 }")
        .replace(
            "table payments",
            "table look { id: Int, wide: Bool }\ntable payments",
        )
        .replace(
            "needs clients.read, payments.read\n    text",
            "needs clients.read, payments.read, look.read\n    text",
        )
        .replace("\n    text \"Clients", &format!("{page}    text \"Clients"));
    let seed = r#"{"look":[{"id":1,"wide":true}],"payments":[{"id":1,"client":1,"day":"2026-02-03","cents":5}]}"#;
    let (ok, report) = measure(new, seed);
    assert!(ok, "{report}");
    let (ok, report) = check("cents: Int }", "cents: Int, floor: Int }", "{}");
    let error = report["error"].as_str().unwrap();
    assert!(!ok && error.contains("Missing floor"), "{error}");
    let command = format!(
        "`frag --app {} desktop --after OLD.app --try '{}' --out NEW.app`",
        at("next.shr").display(),
        at("My Desk").display()
    );
    assert!(error.contains(&command), "{error}");
}
