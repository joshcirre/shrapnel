//! An action can say something to the person who used it. The answer to that
//! decision has it, and the history a short line of it. No journal or report
//! knows of it.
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
use support::{Desk, frag, text};

const REPAIRS: &str = include_str!("fixtures/repairs/repairs.shr");
const NOW: &str = "2026-03-02T09:00:00";

fn write(dir: &Path, name: &str, source: &str) -> PathBuf {
    let file = dir.join(format!("{name}.shr"));
    fs::write(&file, source).unwrap();
    file
}

fn desk(dir: &Path) -> Desk {
    let app = write(dir, "repairs", REPAIRS);
    Desk::new(&dir.join("repairs.sqlite"), &app, NOW)
}

fn bike() -> Value {
    json!({"item":" bike ","owner":"Quokka","due":null,"urgent":true})
}

fn agent(desk: &mut Desk, mut body: Value) -> Reply {
    body["room"] = json!("main");
    body["at"] = desk.view()["at"].clone();
    body["choice"] = json!("clear");
    desk.ask("Bot", Role::Agent, &body)
}

#[test]
fn the_person_who_decides_hears_what_the_action_says() {
    let dir = tempfile::tempdir().unwrap();
    let mut desk = desk(dir.path());
    let reply = desk.does("Take in", bike());
    let said = json!(["That is € 10.00 more, for today.", "Write 1 on the bike."]);
    assert_eq!(reply["said"], said);
    // The answer of a function that writes goes into the sentence.
    let reply = desk.does("Add work 1", json!({"text":"Chain","cents":2450}));
    assert_eq!(reply["said"], json!(["That makes € 34.50."]));
    desk.refuses("Add work 1", json!({"text":"Gift","cents":-1}), "no price");
    let reply = desk.press("Add work 1", json!({"text":"Gift","cents":-1}));
    assert_eq!(reply.body.get("said"), None, "{}", reply.body);

    // The history has it with the step, and that is worked out again.
    let view = desk.view();
    let steps = |view: &Value| -> Vec<Value> {
        let steps = view["history"].as_array().unwrap().iter();
        steps.map(|step| step["said"].clone()).collect()
    };
    let both = "That is € 10.00 more, for today. Write 1 on the bike.";
    assert_eq!(steps(&view), [both, "That makes € 34.50."]);
    assert!(view["undo"].get("said").is_none());
    // Nothing that stays has any of it.
    let everything = desk.recording().to_string();
    assert!(everything.contains("Quokka") && !everything.contains("more, for today"));
    drop(desk);
    let file = dir.path().join("repairs.sqlite");
    let stored = fs::read(&file).unwrap();
    let count = |words: &str| {
        let words = words.as_bytes();
        stored.windows(words.len()).filter(|w| *w == words).count()
    };
    assert_eq!(count("That makes € 34.50"), 0);
    assert!(count("That makes {euros(total)}") > 0);
    let mut desk = Desk::again(&file, NOW);
    desk.verify();
    assert_eq!(steps(&desk.view()), steps(&view));
    let (ok, report) = frag(&["history", text(&file), "--json"]);
    assert!(ok && steps(&report)[..2] == steps(&view), "{report}");
    let lines = frag(&["history", text(&file), "--text"]).1;
    let lines = lines.as_str().unwrap();
    assert!(lines.contains("“That makes € 34.50.”"), "{lines}");
}

#[test]
fn a_lost_answer_can_be_asked_for_again_until_the_next_decision() {
    let dir = tempfile::tempdir().unwrap();
    let mut desk = desk(dir.path());
    let body = desk.offer("Take in", bike());
    let first = desk.ask("Ana", Role::Reviewer, &body).body;
    let again = desk.ask("Ana", Role::Reviewer, &body).body;
    assert_eq!(again["reused"], true);
    assert_eq!(again["said"], first["said"]);
    // Nobody else can ask for it.
    let other = desk.ask("Bo", Role::Reviewer, &body).body;
    assert_eq!(other.get("said"), None, "{other}");
    drop(desk);
    // The host stopped in between.
    let mut desk = Desk::again(&dir.path().join("repairs.sqlite"), NOW);
    let again = desk.ask("Ana", Role::Reviewer, &body).body;
    assert_eq!(again["said"], first["said"], "{again}");
    desk.does("Finish/bike", json!({}));
    let later = desk.ask("Ana", Role::Reviewer, &body).body;
    assert_eq!(later["reused"], true);
    assert_eq!(later.get("said"), None, "{later}");
}

#[test]
fn a_draft_says_it_to_the_person_who_approves() {
    let dir = tempfile::tempdir().unwrap();
    let mut desk = desk(dir.path());
    desk.does("Take in", bike());
    desk.does("Finish/bike", json!({}));
    let reply = desk.does("Collect/bike", json!({}));
    assert_eq!(reply["said"], json!(["Quokka pays € 10.00."]));

    let said = json!(["The bike of Quokka is gone from the list."]);
    let shown = agent(&mut desk, json!({"op":"preview"})).body;
    assert_eq!(shown["said"], said, "{shown}");
    let number = |reply: &Value| usize::try_from(reply["revision"].as_u64().unwrap()).unwrap();
    let asked = agent(&mut desk, json!({"op":"propose"})).body;
    assert_eq!(asked["event"]["kind"], "proposed");
    assert_eq!(asked.get("said"), None, "{asked}");
    let review = desk.view()["reviews"].to_string();
    assert!(!review.contains("gone from"), "{review}");
    let no = desk.review("Ana", "reject", number(&asked)).body;
    assert_eq!(no["event"]["kind"], "rejected");
    assert_eq!(no.get("said"), None, "{no}");

    let asked = agent(&mut desk, json!({"op":"propose"})).body;
    let yes = desk.review("Ana", "approve", number(&asked)).body;
    assert_eq!(yes["said"], said, "{yes}");
    let history = desk.view()["history"].clone();
    let told = |step: usize| history[step]["said"].clone();
    assert_eq!(
        [told(3), told(4), told(5)],
        [json!(null), json!(null), json!(null)]
    );
    assert_eq!(told(6), said[0]);
    // Whoever may not read what somebody filled in can't read this either.
    let look = json!({"op":"view"});
    for (who, role) in [("Bot", Role::Agent), ("Guest", Role::Observer)] {
        let seen = desk.ask(who, role, &look).body;
        assert!(!seen["history"].to_string().contains("said"), "{seen}");
    }
    desk.verify();
}

#[test]
fn the_history_has_one_short_line_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let app = write(dir.path(), "talk", TALK);
    let line = |file: &str, name: &str| {
        let mut desk = Desk::new(&dir.path().join(file), &app, NOW);
        desk.does("Add", json!({"name":name}));
        desk.view()["history"][0]["said"].clone()
    };
    let long = "the quick brown fox jumps over the lazy dog";
    let two = line("a.sqlite", &format!("Ana and\n{long}"));
    assert_eq!(two, format!("Hello Ana and {long}. A…"));
    // A number is all there, or not at all.
    let cut = line("b.sqlite", &format!("Ana, {long} 2026-122"));
    assert_eq!(cut, format!("Hello Ana, {long}…"));
    assert_eq!(line("c.sqlite", &"1".repeat(80)), "Hello…");
    let cut = line("d.sqlite", &"é".repeat(501));
    assert_eq!(cut, format!("Hello {}…", "é".repeat(54)));
    // What only belongs to that number goes too. The words around it stay.
    let cut = line("e.sqlite", &format!("Ana, {long}: € 1,234.56"));
    assert_eq!(cut, format!("Hello Ana, {long}…"));
    let meeting = "あしたの会議は午後3時に始まりますので、".repeat(4);
    let cut = line("f.sqlite", &format!("{meeting} 2026"));
    let start: String = meeting.chars().take(54).collect();
    assert_eq!(cut, format!("Hello {start}…"));
    let path = "https://example.com/what/we/said/about/the/garden/in/may/2026";
    assert_eq!(line("g.sqlite", path), format!("Hello {}…", &path[..54]));
}

const TALK: &str = include_str!("fixtures/repairs/talk.shr");

#[test]
fn it_says_a_few_sentences_and_not_a_book() {
    let dir = tempfile::tempdir().unwrap();
    let app = write(dir.path(), "talk", TALK);
    let mut desk = Desk::new(&dir.path().join("talk.sqlite"), &app, NOW);
    let mut said = vec![];
    for n in 1..=12 {
        let reply = desk.does("Add", json!({"name":format!(" {n}")}));
        said = reply["said"].as_array().unwrap().clone();
        assert_eq!(said.len(), 10.min(n + 1), "{n}");
    }
    assert_eq!(said[9], "Hello  10.");
    let long = "é".repeat(501);
    let mut desk = Desk::new(&dir.path().join("long.sqlite"), &app, NOW);
    let reply = desk.does("Add", json!({"name":long}));
    let said = reply["said"][1].as_str().unwrap();
    assert_eq!(said.chars().count(), 500);
    assert!(said.ends_with("é…"), "{said}");
    let reply = desk.does("Add", json!({"name":"é".repeat(500)}));
    assert_eq!(reply["said"][2], "é".repeat(500));
}

#[test]
fn a_report_about_a_mistake_has_none_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let broken = REPAIRS.replace(
        "    say \"Write {id} on the {trim(item)}.\"\n",
        "    say \"Write {id} on the {trim(item)}.\"\n    say \"{id / len(owner)} of {owner}\"\n",
    );
    let app = write(dir.path(), "repairs", &broken);
    let file = dir.path().join("repairs.sqlite");
    let mut desk = Desk::new(&file, &app, NOW);
    let reply = desk.press(
        "Take in",
        json!({"item":"Wombat","owner":" ","due":null,"urgent":true}),
    );
    assert_eq!(reply.status, 422, "{}", reply.body);
    // Somebody has to be named, so this needs another way in.
    let body = broken.replace("len(owner)", "(len(owner) - 6)");
    let app = write(dir.path(), "again", &body);
    let file = dir.path().join("again.sqlite");
    let mut desk = Desk::new(&file, &app, NOW);
    // The history has what this one said, and a report the steps before it.
    let okapi = json!({"item":"Wombat","owner":"Okapi","due":null,"urgent":false});
    desk.does("Take in", okapi);
    assert!(
        desk.view()["history"][0]["said"]
            .to_string()
            .contains("on the Wombat")
    );
    let reply = desk.press("Take in", bike());
    assert_eq!(reply.body["error"], "Division by zero", "{}", reply.body);
    assert_eq!(reply.body.get("said"), None, "{}", reply.body);
    let report = json!(Database::report(&file, 1, false).unwrap());
    assert_eq!(
        report["place"][0]["code"],
        "say \"{id / (len(owner) - 6)} of {owner}\""
    );
    let words = report.to_string().replace(&json!(body).to_string(), "");
    assert_eq!(report["before"].as_array().unwrap().len(), 1);
    let now = ["Quokka", "more, for today", "on the bike"];
    for word in now.into_iter().chain(["Wombat", "Okapi", "Write 1"]) {
        assert!(!words.contains(word), "{word} in {words}");
    }
}

#[test]
fn the_command_line_prints_it() {
    let dir = tempfile::tempdir().unwrap();
    let source = REPAIRS.replace("pub(web) spark", "pub(web, cli) spark");
    let app = write(dir.path(), "repairs", &source);
    let file = dir.path().join("calls.sqlite");
    let run = |args: &[&str]| {
        let (ok, report) = frag(&[&["--app", text(&app), "--db", text(&file)][..], args].concat());
        assert!(ok, "{report}");
        report
    };
    let bike = bike().to_string();
    let said = json!(["That is € 10.00 more, for today.", "Write 1 on the bike."]);
    run(&["fork", "try"]);
    // On a fork nothing happened yet.
    let tried = run(&["call", "--branch", "try", "take_in", &bike]);
    assert_eq!(tried.get("said"), None, "{tried}");
    let number = tried["checkpoint"].to_string();
    assert_eq!(run(&["apply", "try", &number])["said"], said);
    let reply = run(&["call", "finish", r#"{"id":1}"#]);
    let said = json!(["Tell Quokka that the bike is ready."]);
    assert_eq!(reply["said"], said);
    assert!(!run(&["history"]).to_string().contains("Tell Quokka"));

    let talk = write(dir.path(), "talk", TALK);
    let args = ["--app", text(&talk), "play", "--brief"];
    let (_, frame) = frag(&[&args[..], &[r#"1={"name":"Ana"}"#]].concat());
    assert_eq!(frame["said"], json!(["Hello Ana.", "Ana"]), "{frame}");
    let (_, frame) = frag(&args);
    assert_eq!(frame.get("said"), None, "{frame}");
}

const ORDER: &str = r#"app Order

enum Reply { Yes, No }
table jobs { id: Int, title: Text }

signal Ask.person(title: Text) -> Reply

pub(cli) fuse order(title: Text):
    needs jobs.write, Ask.person
    say "Asking about {title}."
    answer <- Ask.person(title)
    if answer == Reply.Yes:
        jobs.insert(title: title)
        say "Ordered {title}."
    second <- Ask.person("again")
    say "Done."
"#;

#[test]
fn a_run_that_waits_says_only_what_is_new() {
    let dir = tempfile::tempdir().unwrap();
    let app = write(dir.path(), "order", ORDER);
    let file = dir.path().join("order.sqlite");
    let run = |args: &[&str]| {
        let (ok, report) = frag(&[&["--app", text(&app), "--db", text(&file)][..], args].concat());
        assert!(ok, "{report}");
        report
    };
    let reply = run(&["call", "order", r#"{"title":"tea"}"#]);
    assert_eq!(reply["said"], json!(["Asking about tea."]), "{reply}");
    let reply = run(&["resume", "1", "\"Yes\"", "--step", "1"]);
    assert_eq!(reply["said"], json!(["Ordered tea."]), "{reply}");
    let reply = run(&["resume", "1", "\"No\"", "--step", "2"]);
    assert_eq!(reply["said"], json!(["Done."]), "{reply}");
    assert!(!run(&["runs"]).to_string().contains("Ordered tea"));
    assert_eq!(run(&["replay", "1"])["verified"], true);
}

/// Why the app doesn't compile with these lines in the place of some others.
fn wrong(old: &str, new: &str) -> Option<String> {
    assert_eq!(TALK.matches(old).count(), 1, "{old}");
    let source = TALK.replace(old, new);
    compile(&source).err().map(|error| format!("{error:#}"))
}

#[test]
fn only_what_somebody_does_can_say_something() {
    let say = "    say name\n";
    let metric = "    metric \"Names\" names.count()\n";
    for (old, new) in [
        (say, "    say(name)\n"),
        (say, "    say (\"a\" + name)\n"),
        (say, "    if len(name) > 2:\n        say \"Long\"\n"),
    ] {
        assert_eq!(wrong(old, new), None, "{new}");
    }
    let place = "`say` tells somebody what they just did, so it belongs in a spark";
    for (old, new, reason) in [
        (metric, "    say \"Hi\"\n", place),
        (metric, "    say(\"Hi\")\n", place),
        (metric, "    hello(\"a\")\n", "A page can only read data"),
        (
            say,
            "    say 5\n",
            "Expected Text, got Int. Put it between braces",
        ),
        (say, "    say none\n", "Expected Text"),
        (
            say,
            "    say: name\n",
            "Expected a sentence, as in `say \"Saved.\"`",
        ),
        (say, "    text name\n", "`text` goes on a page. Write `say"),
        (
            say,
            "    alert(name)\n",
            "Write `say \"Saved.\"` in a spark.",
        ),
        (say, "    say \"a\" \"b\"\n", "Unknown statement"),
        (
            "fn hello(name: Text):\n    say \"Hello {name}.\"\n",
            "fn hello(name: Text):\n    say \"Hello {name}.\"\nfn many() -> Int:\n    say \"Many.\"\n    return 3\nfn more() -> Int:\n    return many() + 1\n",
            "a function that changes rows or says something a name first",
        ),
        (
            metric,
            "    metric \"Names\" many()\n",
            "Unknown value many",
        ),
    ] {
        let error = wrong(old, new).expect(new);
        assert!(error.contains(reason), "{new}\n{error}");
    }
    let many = "fn many() -> Int:\n    say \"Many.\"\n    return 3\n\npage \"Talk\":";
    let source = TALK
        .replace("page \"Talk\":", many)
        .replace("names.count()", "many()");
    let error = format!("{:#}", compile(&source).unwrap_err());
    assert!(
        error.contains("many says something, so only a spark, a draft, a fuse or another function"),
        "{error}"
    );
}

/// Programs could use this name before.
#[test]
fn a_name_of_the_program_stays_what_it_is() {
    let own = r#"app Own

table say { id: Int, n: Int }

component Note(text: Text):
    text text

fn twice(say: Int) -> Int:
    var n = say
    n += say
    return n

pub(web) spark add():
    needs say.write
    var count = 1
    for say_ in say:
        count += 1
    say.insert(n: twice(count))
    say.update(1, n: 5)
    say "It is in."

pub(web) spark sum():
    var say = 1
    say = 2
    say += 1
    say "{say}"

page "Own":
    needs say.read
    for row in say:
        Note("{row.n}")
"#;
    compile(own).unwrap();
    let function = "app Own\n\ntable notes { id: Int, text: Text }\n\nfn say(text: Text):\n    needs notes.write\n    notes.insert(text: text)\n\npub(web) spark add():\n    needs notes.write\n    say(\"a\")\n\npage \"Own\":\n    needs notes.read\n    metric \"Notes\" notes.count()\n    button \"Add\" -> add()\n";
    let dir = tempfile::tempdir().unwrap();
    let app = write(dir.path(), "own", function);
    let mut desk = Desk::new(&dir.path().join("own.sqlite"), &app, NOW);
    let reply = desk.does("Add", json!({}));
    assert_eq!(reply.get("said"), None, "{reply}");
    assert_eq!(desk.view()["metrics"]["Notes"], 1);
}

#[test]
fn an_update_knows_which_sentence_nobody_heard_yet() {
    let dir = tempfile::tempdir().unwrap();
    let mut desk = desk(dir.path());
    desk.does("Take in", bike());
    desk.does("Finish/bike", json!({}));
    desk.does("Collect/bike", json!({}));
    drop(desk);
    let file = dir.path().join("repairs.sqlite");
    let next = REPAIRS.replace(
        "    say \"The {repair.item} of",
        "    say \"Gone. The {repair.item} of",
    );
    let next = next.replace(
        "    say \"Tell {repair.owner} that the {repair.item} is ready.\"\n",
        "    if repair.cents == 0:\n        say \"It is free.\"\n    say \"Tell {repair.owner} that the {repair.item} is ready.\"\n",
    );
    let new = write(dir.path(), "next", &next);
    let (ok, report) = frag(&["--app", text(&new), "upgrade", text(&file)]);
    assert!(ok, "{report}");
    assert_eq!(report["differences"], json!([]), "{report}");
    let seen: Vec<_> = (report["untested"].as_array().unwrap().iter())
        .map(|gap| (gap["line"].as_u64().unwrap(), gap["seen"].as_str().unwrap()))
        .collect();
    assert_eq!(seen, [(54, "always false"), (33, "never ran")], "{report}");

    // Only its words are new, and it ran. That is no reason to say that nothing
    // was tried.
    let next = REPAIRS.replace(
        "    return total\n",
        "    say \"Billed.\"\n    return total\n",
    );
    let new = write(dir.path(), "billed", &next);
    let (_, report) = frag(&["--app", text(&new), "upgrade", text(&file)]);
    assert_eq!(report["untested"], json!([]), "{report}");
}

#[test]
fn a_customer_chooses_the_words_where_the_app_has_some() {
    let dir = tempfile::tempdir().unwrap();
    let open = TALK.replace("fn hello", "open fn hello");
    write(dir.path(), "talk", &open);
    let theirs = |body: &str| {
        let source = format!("tenant Nord of talk\n\nfn hello(name: Text):\n{body}");
        let app = write(dir.path(), "nord", &source);
        (
            app.clone(),
            frag(&["--app", text(&app), "check", "--json"]).1,
        )
    };
    let (app, _) = theirs("    say \"Moin {name}!\"\n");
    let mut desk = Desk::new(&dir.path().join("nord.sqlite"), &app, NOW);
    let reply = desk.does("Add", json!({"name":"Ana"}));
    assert_eq!(reply["said"], json!(["Moin Ana!", "Ana"]));
    let (app, _) = theirs("    return\n");
    let mut desk = Desk::new(&dir.path().join("quiet.sqlite"), &app, NOW);
    let reply = desk.does("Add", json!({"name":"Ana"}));
    assert_eq!(reply["said"], json!(["Ana"]));
    let (_, error) = theirs("    needs names.write\n    names.insert(name: name)\n");
    let reason =
        "hello can use only what the base app allows there. Leave out what needs names.write";
    assert!(error["error"].as_str().unwrap().contains(reason), "{error}");
    // A function that only gives an answer stays one.
    let open = TALK
        .replace(
            "fn hello",
            "open fn big(name: Text) -> Bool:\n    return len(name) > 9\n\nfn hello",
        )
        .replace(
            "    say name\n",
            "    let long = big(name)\n    if long:\n        say name\n",
        );
    write(dir.path(), "talk", &open);
    let source =
        "tenant Nord of talk\n\nfn big(name: Text) -> Bool:\n    say \"Long\"\n    return true\n";
    let app = write(dir.path(), "nord", source);
    let (_, error) = frag(&["--app", text(&app), "check", "--json"]);
    let reason = "big says something, and in the base app it only gives an answer.";
    assert!(error["error"].as_str().unwrap().contains(reason), "{error}");
}

/// Run a drill with these steps in an app that counts its jars.
fn jars(steps: &str, more: &str) -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let source = format!(
        r#"app Jars

table jars {{ id: Int, name: Text }}

pub(web) spark fill(name: Text):
    needs jars.write
    require name != "Air" else "Give it a name."
    jars.insert(name: name)
    say "{{jars.count()}} jars."
    if name == "Honey":
        say "Keep it out of the sun."

pub(web) spark wipe():
    needs jars.write
    for jar in jars:
        jars.delete(jar.id)

pub(agent) draft label(name: Text):
    needs jars.write
    jars.insert(name: name)
    say "{{name}} has a label."
{more}
drill "D":
    {}

page "Jars":
    needs jars.read
    metric "Jars" jars.count()
    form "Fill" -> fill:
        field name "Name"
    form "Label" -> label:
        field name "Name"
    button "Wipe" -> wipe()
"#,
        steps.replace('\n', "\n    ")
    );
    let app = write(dir.path(), "jars", &source);
    let (ok, told) = frag(&["check", text(&app), "--json"]);
    match ok {
        true => Ok(()),
        false => Err(told["error"].as_str().unwrap().to_owned()),
    }
}

#[test]
fn a_drill_hears_what_the_last_decision_said() {
    for right in [
        "human fill(\"Honey\")\nexpect says \"1 jars.\"\nexpect says \"out of the sun\"",
        "human fill(\"Honey\")\nhuman fill(\"Jam\")\nexpect says \"2 jars.\"\nexpect not says \"sun\"",
        // What is refused says nothing, so the one before it was the last.
        "human fill(\"Jam\")\nhuman fill(\"Air\") expect blocked \"Give it a name.\"\nexpect says \"1\"",
        "human fill(\"Jam\")\nhuman wipe()\nexpect not says \"jars\"",
        "agent label(\"Jam\")\nexpect not says \"Jam\"\napprove\nexpect says \"Jam has a label.\"",
    ] {
        jars(right, "").unwrap();
    }
    for (wrong, reason) in [
        (
            "human fill(\"Jam\")\nexpect says \"2 jars.\"",
            "The last decision doesn't say \"2 jars.\". It said \"1 jars.\".",
        ),
        (
            "human fill(\"Honey\")\nexpect not says \"sun\"",
            "The last decision shouldn't say \"sun\". It said \"1 jars.\" and \"Keep it out of the sun.\".",
        ),
        (
            "human wipe()\nexpect says \"jars\"",
            "The last decision doesn't say \"jars\". It said nothing.",
        ),
        (
            "human fill(\"Jam\")\nexpect \"1 jars.\"",
            "The page doesn't say \"1 jars.\". The last decision did. Write `expect says \"1 jars.\"`.",
        ),
        (
            "expect says jars",
            "Say which words, as in `expect says \"Saved.\"`",
        ),
        ("expect says \" \"", "Give some text to look for"),
        (
            "expect said \"1 jars.\"",
            "`says \"Saved.\"` for what the last decision said",
        ),
    ] {
        let told = jars(wrong, "").unwrap_err();
        assert!(told.contains(reason), "{wrong}\n{told}");
    }

    // An action with this name stays what it is.
    let says = "\npub(web) spark says(id: Int):\n    needs jars.write\n    jars.delete(id)\n";
    jars(
        "human fill(\"Jam\")\nexpect not says(1)\nexpect says \"1\"",
        says,
    )
    .unwrap();
    let told = jars("expect says\nhuman fill(\"Jam\")", says).unwrap_err();
    assert!(told.contains("as in `expect says(1)`"), "{told}");
}

/// What the page says about new rows: the first text of each part that is about
/// one, unless it is in a larger part about the same one.
fn new_parts(parts: &Value) -> Vec<String> {
    fn words(part: &Value) -> Option<String> {
        let inside = part["children"].as_array().into_iter().flatten();
        let own = part["text"].as_str().map(str::to_owned);
        own.or_else(|| inside.into_iter().find_map(words))
    }
    let found = parts.as_array().into_iter().flatten().flat_map(|part| {
        if part.get("added").is_some() {
            words(part).into_iter().collect()
        } else {
            new_parts(&part["children"])
        }
    });
    found.collect()
}

#[test]
fn the_page_tells_whoever_added_a_row_which_parts_are_about_it() {
    let dir = tempfile::tempdir().unwrap();
    let more = "pub(web) spark swap(id: Int):
    needs repairs.write
    let old = repairs.get(id)
    repairs.delete(id)
    repairs.insert(item: \"new {old.item}\", owner: old.owner, due: none)

pub(web) spark scrap(id: Int):
    needs repairs.write
    repairs.delete(id)

table shed { id: Int, item: Text }

pub(web) spark store(id: Int):
    needs repairs.write, shed.write
    let old = repairs.get(id)
    repairs.delete(id)
    shed.insert(item: old.item)

page \"Repairs\":";
    let reads = "    needs repairs.read, lines.read, shed.read
    for thing in shed:
        panel:
            heading \"Stored: {thing.item}\"
    metric";
    let buttons = "                button \"Swap\" detail repair.item -> swap(repair.id)
                button \"Store\" detail repair.item -> store(repair.id)
                button \"Scrap\" detail repair.item -> scrap(repair.id)
                button \"Finish\"";
    let source = REPAIRS
        .replace("page \"Repairs\":", more)
        .replace("    needs repairs.read, lines.read\n    metric", reads)
        .replace("                button \"Finish\"", buttons);
    let app = write(dir.path(), "repairs", &source);
    let mut desk = Desk::new(&dir.path().join("repairs.sqlite"), &app, NOW);
    let nothing: [&str; 0] = [];
    let new = |desk: &mut Desk| new_parts(&desk.view()["elements"]);
    desk.does("Take in", bike());
    assert_eq!(new(&mut desk), ["bike · Quokka"]);
    let other = desk.ask("Bo", Role::Reviewer, &json!({"op":"view","room":"main"}));
    assert_eq!(new_parts(&other.body["elements"]), nothing);
    desk.does(
        "Take in",
        json!({"item":"kettle","owner":"Bo","due":null,"urgent":false}),
    );
    assert_eq!(new(&mut desk), ["kettle · Bo"]);
    desk.does("Add work 1", json!({"text":"Chain","cents":2450}));
    assert_eq!(new(&mut desk), ["Chain"]);
    // Nothing was added, and one row for another isn't new to anybody.
    desk.does("Swap/kettle", json!({}));
    assert_eq!(new(&mut desk), nothing);
    // What comes back was gone.
    desk.does("Scrap/bike", json!({}));
    assert_eq!(new(&mut desk), nothing);
    let (at, to) = (desk.view()["at"].clone(), desk.view()["undo"]["to"].clone());
    let undo =
        json!({"op":"change","room":"main","at":at,"id":"back","action":{"kind":"undo","to":to}});
    assert_eq!(desk.ask("Ana", Role::Reviewer, &undo).status, 200);
    assert_eq!(new(&mut desk), ["bike · Quokka"]);
    // It only moved to another table, also when they go back and forth.
    desk.does("Store/bike", json!({}));
    assert_eq!(new(&mut desk), nothing);
    for way in ["undo", "redo"] {
        let view = desk.view();
        let body = json!({"op":"change","room":"main","at":view["at"],"id":way,
            "action":{"kind":"undo","to":view[way]["to"]}});
        assert_eq!(desk.ask("Ana", Role::Reviewer, &body).status, 200);
        assert_eq!(new(&mut desk), nothing, "{way}");
    }

    // Only that page has it, and not what is kept.
    let older = desk.ask(
        "Ana",
        Role::Reviewer,
        &json!({"op":"view","room":"main","at":1}),
    );
    assert_eq!(new_parts(&older.body["elements"]), nothing);
    assert!(!desk.recording().to_string().contains("\"added\":"));
    desk.verify();
}

#[test]
fn the_page_tells_which_row_a_button_is_for() {
    let dir = tempfile::tempdir().unwrap();
    let source = "app Shelf

struct Pile { id: Int, books: Int }

table books { id: Int, name: Text, read: Int = 0 }

pub(web) spark add(name: Text):
    needs books.write
    books.insert(name: name)

pub(web) spark tidy(what: Text):
    needs books.write
    books.insert(name: what)

pub(web) spark open(id: Int):
    needs books.write
    let book = books.get(id)
    books.update(id, read: book.read + 1)

pub(web) spark drop(id: Int):
    needs books.write
    books.delete(id)

page \"Shelf\":
    needs books.read
    title \"Shelf\"
    form \"Add\" -> add:
        field name \"Name\"
    for book in books by read desc:
        button \"Open\" detail \"{book.name} {book.read}\" -> open(book.id)
        button \"Drop\" detail book.name -> drop(book.id)
        for side in [\"front\", \"back\"]:
            button \"Tear\" detail \"{book.name} {side}\" -> tidy(\"{book.name} {side}\")
    for pile in [Pile { id: 1, books: books.count() }, Pile { id: 2, books: 5 }]:
        button \"Sort\" detail \"{pile.id}\" -> tidy(\"Pile {pile.id}: {pile.books}\")
    for shelf in 8 to 9:
        button \"Dust\" detail \"{shelf}\" -> tidy(\"Shelf {shelf}\")
";
    let app = write(dir.path(), "shelf", source);
    let mut desk = Desk::new(&dir.path().join("shelf.sqlite"), &app, NOW);
    let rows = |desk: &mut Desk| -> std::collections::BTreeMap<String, String> {
        let view = desk.view();
        let choices = view["choices"].as_array().unwrap().iter();
        choices
            .map(|choice| {
                let name = [&choice["label"], &choice["detail"]].map(|text| text.as_str());
                let row = choice.get("row").map(|row| row.as_str().unwrap());
                (
                    name.map(Option::unwrap_or_default).join(" "),
                    row.unwrap_or_default().to_owned(),
                )
            })
            .collect()
    };
    desk.does("Add", json!({"name":"Emma"}));
    desk.does("Add", json!({"name":"Dune"}));
    let before = rows(&mut desk);
    assert_eq!(before["Add "], "");
    assert_eq!(before["Open Emma 0"], before["Drop Emma"]);
    let different: std::collections::BTreeSet<_> = before.values().collect();
    // The form, two books with two sides each, two piles and two shelves.
    assert_eq!(different.len(), 1 + 2 * 3 + 2 + 2, "{before:?}");

    // It is the same row in another place, with another number, or with fewer.
    desk.does("Open/Dune 0", json!({}));
    let after = rows(&mut desk);
    assert_eq!(after["Open Dune 1"], before["Open Dune 0"]);
    desk.does("Drop/Emma", json!({}));
    let last = rows(&mut desk);
    for name in ["Drop Dune", "Tear Dune back", "Sort 1", "Dust 9"] {
        assert_eq!([&after[name], &last[name]], [&before[name]; 2], "{name}");
    }

    // Only a page in a browser needs that.
    let brief = json!({"op":"view","brief":true});
    for answer in [
        desk.ask("Ana", Role::Reviewer, &brief).body,
        desk.recording(),
        frag(&["play", text(&app), "--json"]).1,
    ] {
        assert!(!answer.to_string().contains("\"row\""), "{answer}");
        assert!(!answer.to_string().contains("\"rows\""), "{answer}");
    }
    desk.verify();
}
