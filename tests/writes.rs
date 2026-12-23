//! What actions share can be a function that changes rows. It does what it
//! would do written out in the action, and everything that goes through a
//! program knows that it does.
mod support;

use serde_json::{Value, json};
use shrapnel::{
    language::{Bundle, compile},
    room::{Role, storage::Database},
};
use std::{
    fs,
    path::{Path, PathBuf},
};
use support::{Desk, frag, pair, says, text};

const CHORES: &str = include_str!("fixtures/chores/chores.shr");
const NOW: &str = "2026-03-02T09:00:00";

fn write(dir: &Path, name: &str, source: &str) -> PathBuf {
    let file = dir.join(format!("{name}.shr"));
    fs::write(&file, source).unwrap();
    file
}

fn desk(dir: &Path) -> Desk {
    let app = write(dir, "chores", CHORES);
    Desk::new(&dir.join("chores.sqlite"), &app, NOW)
}

fn plan(desk: &mut Desk, title: &str, kind: &str) {
    let fields = json!({"title":title,"kind":kind,"due":"2026-03-02"});
    desk.does("Plan", fields);
}

/// What the page says, without the two numbers.
fn lines(desk: &mut Desk) -> String {
    says(&desk.view())[2..].join(", ")
}

#[test]
fn what_two_actions_share_is_written_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut desk = desk(dir.path());
    plan(&mut desk, " Plants ", "Weekly");
    plan(&mut desk, "Attic", "Once");
    desk.does("Do/Plants", json!({}));
    assert_eq!(
        lines(&mut desk),
        "1 Plants 2026-03-02 1, 2 Attic 2026-03-02 2, 1 Added Plants, 2 Added Attic"
    );
    // The first is done and comes back. That row isn't there yet for the loop.
    desk.does("Do all", json!({}));
    assert_eq!(
        lines(&mut desk),
        "1 Plants 2026-03-02 0, 2 Attic 2026-03-02 1, 3 Plants 2026-03-09 2, \
         1 Added Plants, 2 Added Attic, 3 Added Plants, 4 Finished Plants"
    );
    desk.does("Do all", json!({}));
    assert_eq!(
        lines(&mut desk),
        "2 Attic 2026-03-02 0, 3 Plants 2026-03-09 1, 2 Added Attic, 3 Added Plants, \
         5 Finished Attic"
    );
    let (proof, page) = (desk.verify(), lines(&mut desk));
    let (file, copy) = (
        dir.path().join("chores.sqlite"),
        dir.path().join("copy.sqlite"),
    );
    let recording = dir.path().join("recording.json");
    fs::write(&recording, desk.recording().to_string()).unwrap();
    drop(desk);
    let image = support::image(&dir.path().join("chores.shr"));
    let digest = proof["digest"].as_str();
    Database::restore_recording(&recording, &copy, image, digest).unwrap();
    for file in [&file, &copy] {
        assert_eq!(Database::verify(file).unwrap(), proof);
        assert_eq!(lines(&mut Desk::again(file, NOW)), page);
    }
}

#[test]
fn nothing_stays_of_a_call_that_is_stopped() {
    let dir = tempfile::tempdir().unwrap();
    // Here the next one has to fit before this one is done.
    let done = "    chores.update(id, done: true, left: 0)\n";
    let last = "    note(id, \"Finished {chore.title}\")\n";
    let source = CHORES
        .replace(done, "")
        .replace(last, &format!("{done}{last}"));
    let app = write(dir.path(), "chores", &source);
    let mut desk = Desk::new(&dir.path().join("chores.sqlite"), &app, NOW);
    for title in ["A", "B", "C", "D"] {
        plan(&mut desk, title, "Weekly");
    }
    let fields = json!({"title":"E","kind":"Once","due":"2026-03-02"});
    desk.refuses("Plan", fields, "Problem.Full");
    desk.does("Do/B", json!({}));
    let before = lines(&mut desk);
    assert!(before.starts_with("1 A 2026-03-02 2, 2 B 2026-03-02 1"));
    // B stops it, after a change to A.
    desk.refuses("Do all", json!({}), "Problem.Full");
    // And here it is the action that says no, to what the function did.
    desk.refuses("Hurry 2", json!({"days":9}), "9 times is too much.");
    assert_eq!(lines(&mut desk), before);
    desk.verify();
}

#[test]
fn a_draft_shows_and_then_does_what_its_functions_do() {
    let dir = tempfile::tempdir().unwrap();
    let mut desk = desk(dir.path());
    plan(&mut desk, "Attic", "Once");
    desk.does("Do/Attic", json!({}));
    desk.does("Do/Attic", json!({}));
    let before = lines(&mut desk);
    let agent = |desk: &mut Desk, mut body: Value| {
        body["room"] = json!("main");
        desk.ask("Bot", Role::Agent, &body)
    };
    let at = desk.view()["at"].clone();
    let shown = agent(&mut desk, json!({"op":"preview","at":at,"choice":"tidy"}));
    assert_eq!(shown.status, 200, "{}", shown.body);
    let change = json!([{"metric":"Lines","from":2,"to":0}]);
    assert_eq!(shown.body["changes"], change, "{}", shown.body);
    let body = json!({"op":"change","at":at,"id":"t1","action":{"kind":"choose","choice":"tidy"}});
    let asked = agent(&mut desk, body);
    assert_eq!(asked.status, 200, "{}", asked.body);
    assert_eq!(lines(&mut desk), before);
    let proposal = desk.view()["reviews"][0]["id"].as_u64().unwrap();
    let reply = desk.review("Ana", "approve", usize::try_from(proposal).unwrap());
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(lines(&mut desk), "");
    desk.verify();
}

#[test]
fn a_mistake_in_a_function_that_writes_has_a_place_and_no_words() {
    let dir = tempfile::tempdir().unwrap();
    let mut desk = desk(dir.path());
    plan(&mut desk, "Secret", "Once");
    desk.does("Do/Secret", json!({}));
    desk.does("Do/Secret", json!({}));
    let reply = desk.press("Hurry 1", json!({"days":3}));
    assert_eq!(reply.body["error"], "Division by zero");
    let report = Database::report(&dir.path().join("chores.sqlite"), 1, false).unwrap();
    let report = json!(report);
    assert!(!report.to_string().contains("Secret"), "{report}");
    assert_eq!(report["place"][0]["in"], "fn pace");
    assert_eq!(
        report["place"][0]["code"],
        "chores.update(id, left: days / chore.left)"
    );
    assert_eq!(report["place"][1]["in"], "spark hurry");
    assert_eq!(report["place"][1]["code"], "let each = pace(id, days)");
    let file = dir.path().join("report.json");
    fs::write(&file, report.to_string()).unwrap();
    let (ok, again) = frag(&["reproduce", text(&file)]);
    let place = &again["reports"][0]["place"];
    assert!(ok && *place == report["place"], "{again}");

    // The same mistake one call further in, where nothing keeps the result.
    let deep = CHORES
        .replace("    let each = pace(id, days)\n", "    both(id, days)\n")
        .replace("    require each < 9 else \"{each} times is too much.\"\n", "")
        .replace(
            "pub(web) spark hurry",
            "fn both(id: Int, days: Int):\n    needs chores.write\n    for times in [1, 2]:\n        pace(id, days)\n\npub(web) spark hurry",
        );
    let fixed = deep.replace("left: days / chore.left", "left: days");
    let fixed = fixed.replace("return days / chore.left", "return days");
    let (deep, fixed) = pair(dir.path(), &deep, &fixed, "{}");
    let (ok, with) = frag(&["--app", text(&fixed), "reproduce", text(&file)]);
    assert!(
        ok && with["reports"][0]["now"]["result"] == "works",
        "{with}"
    );
    let (_, with) = frag(&["--app", text(&deep), "reproduce", text(&file)]);
    let places: Vec<_> = (with["reports"][0]["now"]["place"]
        .as_array()
        .unwrap()
        .iter())
    .map(|place| place["in"].as_str().unwrap())
    .collect();
    assert_eq!(places, ["fn pace", "fn both", "spark hurry"], "{with}");
}

#[test]
fn a_hunt_sees_what_a_function_does_to_the_rows() {
    let dir = tempfile::tempdir().unwrap();
    let changed = CHORES.replace("chore.due + 7", "chore.due + 8");
    let (old, new) = pair(dir.path(), CHORES, &changed, "{}");
    let (_, report) = frag(&["--app", text(&new), "hunt", text(&old)]);
    let row =
        json!([{"table":"chores","id":2,"column":"due","old":"2026-01-08","new":"2026-01-09"}]);
    assert_eq!(report["case"]["rows"], row, "{report}");
    // It comes by the division too, through two functions.
    assert_eq!(report["mistakes"][0]["place"][0]["in"], "fn pace");
    for (tables, all) in [
        (
            ["query", "--writes", "log"],
            vec!["add", "finish", "forget", "note"],
        ),
        (
            ["query", "--writes", "chores"],
            vec!["add", "finish", "forget", "pace"],
        ),
    ] {
        let args = [&["--app", text(&old)][..], &tables].concat();
        let (_, found) = frag(&args);
        for name in all {
            assert!(found.to_string().contains(name), "{name} in {found}");
        }
    }
}

#[test]
fn an_update_says_what_its_history_could_not_show() {
    let dir = tempfile::tempdir().unwrap();
    let mut desk = desk(dir.path());
    plan(&mut desk, "Attic", "Once");
    desk.does("Do/Attic", json!({}));
    drop(desk);
    let file = dir.path().join("chores.sqlite");
    let seen = |name: &str, old: &str, new: &str| {
        assert_eq!(CHORES.matches(old).count(), 1, "{old}");
        let app = write(dir.path(), name, &CHORES.replace(old, new));
        let (ok, report) = frag(&["--app", text(&app), "upgrade", text(&file)]);
        assert!(ok, "{report}");
        report
    };
    // It leaves the same rows behind, every time that anybody used it.
    let report = seen(
        "same",
        "title: trim(title), kind",
        "title: trim(trim(title)), kind",
    );
    let gap = &report["untested"][0];
    assert_eq!(gap["seen"], "did the same as before every time", "{report}");
    // Nobody finished a weekly one yet.
    let report = seen("later", "chore.due + 7", "chore.due + 8");
    assert_eq!(report["untested"][0]["line"], 37, "{report}");
    // This one is different, and the replay says which row.
    let report = seen("fewer", "left: chore.left - 1", "left: chore.left - 2");
    assert_eq!(report["untested"], json!([]), "{report}");
    assert!(
        report["differences"].to_string().contains("left"),
        "{report}"
    );
}

const HOUSE: &str = r#"app House

table tasks { id: Int, title: Text, done: Bool }

fn note(text: Text):
    needs tasks.write
    tasks.insert(title: text, done: false)

fn add(title: Text) -> Int:
    needs tasks.write
    return tasks.insert(title: title, done: false)

fn next(n: Int) -> Int:
    return n + 1

fn check(n: Int):
    require n > 0 else "No."

fn own():
    needs tasks.write
    note("own")
pub(web) spark go(id: Int):
    needs tasks.write
    note("go")

component Row(id: Int):
    needs tasks.read
    text "row"

drill "One":
    human go(1)
    expect "Tasks" == 1

page "House":
    needs tasks.read
    metric "Tasks" tasks.count()
    button "Go" -> go(1)
"#;

const OWN: &str = "fn own():\n    needs tasks.write\n    note(\"own\")\n";
const GO: &str = "    note(\"go\")\n";
const ROW: &str = "    text \"row\"\n";

/// Why the app doesn't compile with these lines in the place of some others.
fn wrong(old: &str, new: &str) -> Option<String> {
    assert_eq!(HOUSE.matches(old).count(), 1, "{old}");
    let source = HOUSE.replace(old, new);
    compile(&source).err().map(|error| format!("{error:#}"))
}

fn lines_of(body: &str) -> String {
    body.lines().map(|line| format!("    {line}\n")).collect()
}

#[test]
fn a_function_that_writes_is_called_where_everybody_sees_it() {
    for body in [
        "add(\"dropped\")\nnote(\"a\")\ncheck(1)",
        "let a = add(\"a\")\nlet b: Int? = add(\"{a}\")\nvar c = add(\"b\")\nc = add(\"{c}\")\nc += add(\"c\")\nc -= add(\"d\")\nif c < 9:\n    add(\"e\")",
        "for task in tasks:\n    note(task.title)\n    tasks.delete(task.id)",
        "var last = 0\nlast = tasks.insert(title: \"a\", done: false)\nvar maybe: Int? = none\nmaybe = tasks.insert(title: \"{last}\", done: true)",
    ] {
        assert_eq!(
            wrong(GO, &(GO.to_owned() + &lines_of(body))),
            None,
            "{body}"
        );
    }
    let named = "add changes rows, so give its result a name first, as in `let result = add(…)`";
    for (body, reason) in [
        ("let n = next(add(\"a\"))", named),
        ("if add(\"a\") > 1:\n    note(\"b\")", named),
        ("require add(\"a\") > 1 else \"No\"", named),
        ("for x in [add(\"a\")]:\n    note(\"b\")", named),
        (
            "for x in tasks where x.id > add(x.title):\n    note(\"b\")",
            named,
        ),
        ("note(\"{add(\"a\")}\")", named),
        ("let n = tasks.count(id: add(\"a\"))", named),
        ("let task = tasks.get(add(\"a\"))", named),
        ("tasks.update(add(\"a\"), done: true)", named),
        ("tasks.insert(title: \"{add(\"a\")}\", done: false)", named),
        ("let n = [add(\"a\")]", named),
        (
            "let n = add(\"a\") + 1",
            "a name first, as in `let result = …`",
        ),
        (
            "var n = 1\nn += add(\"a\") * 2",
            "a name first, as in `let result = …`",
        ),
        (
            "let n = note(\"a\")",
            "note gives nothing back, so it needs a line of its own",
        ),
        (
            "next(1)",
            "Keep what it gives back, as in `let result = next(…)`.",
        ),
        (
            "later(1)",
            "Declare a function above the first place that uses it.",
        ),
        (
            "let n = tasks.insert(title: \"a\", done: false) + 1",
            "as in `let id = tasks.insert(…)`",
        ),
        (
            "note(\"{tasks.insert(title: \"a\", done: true)}\")",
            "Name the new ID first, as in `let id = tasks.insert(…)`.",
        ),
        (
            "let n = tasks.find(title: \"a\") ?? tasks.insert(title: \"a\", done: false)",
            "then `if found != none:` with `return found` in it",
        ),
        (
            "var n = 1\nn += tasks.insert(title: \"a\", done: false)",
            "Write `n = …` to keep it.",
        ),
        (
            "var t = \"\"\nt = tasks.insert(title: \"a\", done: false)",
            "gives back the ID, which is an Int",
        ),
        (
            "let x = tasks.delete(1)",
            "`tasks.delete(…)` gives nothing back",
        ),
        ("go(1)", "Unknown statement or table `go`"),
        (
            "return",
            "Only a function, or a spark that gives something back, can return",
        ),
    ] {
        let error = wrong(GO, &lines_of(body)).expect(body);
        assert!(error.contains(reason), "{body}\n{error}");
    }
    let place =
        "add changes rows, so only a spark, a draft, a fuse or another function can call it";
    for (old, new, reason) in [
        (ROW, "    let n = add(\"a\")\n", place),
        (ROW, "    text \"{add(\"a\")}\"\n", place),
        (ROW, "    button \"Go\" -> go(add(\"a\"))\n", place),
        (ROW, "    note(\"a\")\n", "A page can only read data"),
        (
            ROW,
            "    let new = tasks.insert(title: \"a\", done: true)\n",
            "Only a spark, a draft or a fuse can write tables",
        ),
        (
            "metric \"Tasks\" tasks.count()",
            "metric \"Tasks\" add(\"a\")",
            place,
        ),
        ("human go(1)", "human go(add(\"a\"))", place),
        (
            "expect \"Tasks\" == 1",
            "expect \"Tasks\" == add(\"a\")",
            "Say which number or which text it is",
        ),
    ] {
        let error = wrong(old, new).expect(new);
        assert!(error.contains(reason), "{new}\n{error}");
    }
}

#[test]
fn a_function_says_what_it_needs_and_what_it_gives() {
    for body in [
        "fn own(id: Int):\n    needs tasks.write\n    if id > 1:\n        return\n    tasks.delete(id)\n",
        "fn own(id: Int):\n    if next(id) > 1:\n        check(id)\n",
        "fn own(id: Int) -> Bool:\n    needs tasks.write\n    for task in tasks:\n        tasks.update(task.id, done: true)\n        return true\n    return false\n",
        // It names a table to write and only reads it, as programs could before.
        "fn own() -> Int:\n    needs tasks.write\n    return tasks.count()\nfn more() -> Int:\n    needs tasks.write\n    return own() + 1\n",
        "fn own() needs { tasks.write } { note(\"a\") }\n",
    ] {
        assert_eq!(wrong(OWN, body), None, "{body}");
    }
    for (body, reason) in [
        (
            "fn own(id: Int):\n    let x = id\n",
            "own does nothing. Say what it gives back",
        ),
        (
            "fn own(id: Int):\n    return id\n",
            "This function gives nothing back. Say what it gives",
        ),
        (
            "fn own():\n    note(\"a\")\n",
            "Must declare tasks.write for note",
        ),
        (
            "fn own():\n    needs tasks.read\n    tasks.delete(1)\n",
            "Must declare tasks.write",
        ),
        (
            "fn own() -> Void:\n    needs tasks.write\n    note(\"a\")\n",
            "Leave out the `->`",
        ),
        (
            "fn own():\n    needs tasks.write\n    own()\n",
            "It can't use itself.",
        ),
        (
            "fn own() -> Int:\n    needs tasks.write\n    note(\"a\")\n",
            "must return on every path",
        ),
        (
            "fn own() -> Int:\n    needs tasks.write\n    return tasks.delete(1)\n",
            "gives nothing back, so it needs a line of its own",
        ),
        (
            "fn own() -> Bool:\n    needs tasks.write\n    return add(\"a\") > 1\n",
            "a name first",
        ),
        (
            "fn own() -> Text:\n    needs tasks.write\n    return tasks.insert(title: \"a\", done: true)\n",
            "which is an Int",
        ),
    ] {
        let error = wrong(OWN, body).expect(body);
        assert!(error.contains(reason), "{body}\n{error}");
    }
}

#[test]
fn a_function_that_writes_can_come_from_another_file() {
    let dir = tempfile::tempdir().unwrap();
    let helpers = "fn put(title: Text) -> Int:\n    needs tasks.write\n    return tasks.insert(title: title, done: false)\n\nfn clear():\n    needs tasks.write\n    for task in tasks:\n        tasks.delete(task.id)\n    put(\"Start\")\n";
    fs::write(dir.path().join("helpers.shr"), helpers).unwrap();
    let source = "app House\n\ntable tasks { id: Int, title: Text, done: Bool }\n\nimport helpers\n\npub(web) spark go():\n    needs tasks.write\n    let id = helpers.put(\"a\")\n    helpers.clear()\n    tasks.update(id + 1, done: true)\n\ndrill \"Only the new one\":\n    human go()\n    expect \"Done\" == 1\n\npage \"House\":\n    needs tasks.read\n    metric \"Done\" tasks.count(done: true)\n    button \"Go\" -> go()\n";
    let app = write(dir.path(), "house", source);
    Bundle::read(&app).unwrap().compile().unwrap();
    let (ok, report) = frag(&["--app", text(&app), "test"]);
    assert!(ok, "{report}");
}
