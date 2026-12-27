//! An app in a terminal: what somebody types, what it prints, and how it ends.
#![cfg(unix)]
mod support;

use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use support::text;

const LIST: &str = r#"// Things to do, and when.
app List

enum Weight { Light, VeryHeavy "Very heavy" }
struct Thing { number: Int, what: Text, due: Date?, weight: Weight }
table things { id: Int, what: Text, due: Date?, weight: Weight, done: Bool = false }

// Add something to do
pub(cli) spark add(due: Date?, weight: Weight?, what: Text):
    needs things.write
    require trim(what) != "" else "Say what it is."
    let id = things.insert(what: what, due: due, weight: weight ?? Weight.Light)
    say "{id} is new."

// Tick something off
pub(cli) spark tick(number: Int, still_open: Bool) -> Bool:
    needs things.write
    require things.count(id: number) > 0 else "There is no {number}."
    things.update(number, done: not still_open)
    return not still_open

// What there is to do
pub(cli) fn todo(due_by: Date?) -> Vec<Thing>:
    needs things.read
    var all: Vec<Thing> = []
    for one in things where not one.done:
        let due = one.due
        if due_by == none or due != none and due <= due_by:
            all += [Thing { number: one.id, what: one.what, due: one.due, weight: one.weight }]
    return all

pub(cli) fn sum(of: Vec<Int>) -> Int:
    var all = 0
    for one in of:
        all += one
    return all

pub(cli) fn at(when: DateTime?, note: Text?) -> Text:
    return "{format(when ?? now(), "D MMM HH:mm")} {note ?? "-"}"

pub(web) spark hidden():
    say "Hi"

page "List":
    needs things.read
    metric "Things" things.count()
    button "Hidden" -> hidden()
"#;

const COUNT: &str = r#"app Count

struct Sizes { lines: Int, letters: Int }

// Counts the text that is piped in
pub(cli) fn count(text: Text) -> Sizes:
    return Sizes { lines: len(split(text, "\n")), letters: len(text) }

drill "It counts":
    expect count("a\nbc") == Sizes { lines: 2, letters: 4 }
"#;

struct Said {
    code: i32,
    out: String,
    err: String,
}

struct Shell {
    dir: tempfile::TempDir,
    app: PathBuf,
}

impl Shell {
    fn new(source: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("app.shr");
        fs::write(&app, source).unwrap();
        Self { dir, app }
    }

    fn folder(&self) -> &Path {
        self.dir.path()
    }

    /// `frag run app.shr` with these words, in a folder of its own.
    fn piped(&self, input: Option<&[u8]>, words: &[&str]) -> Said {
        let mut command = Command::new(env!("CARGO_BIN_EXE_frag"));
        command
            .current_dir(self.folder())
            .env("SHRAPNEL_NOW", "2026-03-02T09:00")
            .args(["run", text(&self.app)])
            .args(words)
            .stdin(input.map_or(Stdio::null(), |_| Stdio::piped()))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        if let Some(input) = input {
            // It can end before it has read all of it.
            let _ = child.stdin.take().unwrap().write_all(input);
        }
        let output = child.wait_with_output().unwrap();
        Said {
            code: output.status.code().unwrap(),
            out: String::from_utf8(output.stdout).unwrap(),
            err: String::from_utf8(output.stderr).unwrap(),
        }
    }

    fn run(&self, words: &[&str]) -> Said {
        self.piped(None, words)
    }

    /// The same words so many times at once.
    fn at_once(&self, times: usize, words: &[&str]) -> Vec<Said> {
        std::thread::scope(|all| {
            let each: Vec<_> = (0..times).map(|_| all.spawn(|| self.run(words))).collect();
            each.into_iter().map(|one| one.join().unwrap()).collect()
        })
    }

    fn prints(&self, words: &[&str], text: &str) {
        let said = self.run(words);
        assert_eq!((said.code, &*said.err), (0, ""), "{words:?}");
        assert_eq!(said.out, text, "{words:?}");
    }

    /// Nothing but the reason comes of it, and not on standard output.
    fn refuses(&self, words: &[&str], code: i32, reason: &str) {
        let said = self.run(words);
        assert_eq!((said.code, &*said.out), (code, ""), "{words:?}");
        assert!(said.err.contains(reason), "{words:?}\n{}", said.err);
    }
}

#[test]
fn words_go_to_what_a_command_takes() {
    let list = Shell::new(LIST);
    // What is no day and no weight goes to the text, which takes all the rest.
    list.prints(&["add", "buy", "some", "milk"], "1 is new.\n");
    list.prints(&["add", "tomorrow", "very-heavy", "move"], "2 is new.\n");
    list.prints(
        &["add", "--what", "call Jo", "--due=2026-03-01"],
        "3 is new.\n",
    );
    list.prints(&["add", "3 eggs", "--weight", "LIGHT"], "4 is new.\n");
    list.prints(&["add", "--", "--strange"], "5 is new.\n");
    list.prints(
        &["todo"],
        "1  buy some milk              Light\n\
         2  move           2026-03-03  Very heavy\n\
         3  call Jo        2026-03-01  Light\n\
         4  3 eggs                     Light\n\
         5  --strange                  Light\n",
    );
    // A day that is needed further on goes there.
    list.prints(&["add", "tomorrow"], "6 is new.\n");
    list.prints(&["add", "2026-03-05", "3", "eggs"], "7 is new.\n");
    let all = list.run(&["todo"]).out;
    assert!(
        all.contains("6  tomorrow                   Light\n7  3 eggs         2026-03-05"),
        "{all}"
    );
    list.prints(&["todo", "today"], "3  call Jo  2026-03-01  Light\n");
    list.prints(
        &["todo", "--due-by", "yesterday"],
        "3  call Jo  2026-03-01  Light\n",
    );
    list.prints(&["tick", "1"], "true\n");
    list.prints(&["tick", "1", "--still-open"], "false\n");
    list.prints(&["tick", "--still_open=no", "1"], "true\n");
    list.prints(&["sum", "1", "2", "-30"], "-27\n");
    list.prints(&["sum", "[4, 5]"], "9\n");
    list.prints(&["sum", "--of", "4", "--of=5", "--of", "[6, 7]"], "22\n");
    list.prints(&["at", "9:05"], "2 Mar 09:05 -\n");
    list.prints(
        &["at", "2026-02-28 14:30", "a", "note"],
        "28 Feb 14:30 a note\n",
    );
    list.prints(&["at", "a", "note"], "2 Mar 09:00 a note\n");
}

#[test]
fn a_wrong_call_says_what_would_have_been_right() {
    let list = Shell::new(LIST);
    for (words, reason) in [
        (&[][..], "Say what it should do."),
        (&["--data", "other", "--version"], "There is no --version. "),
        (
            &["wat"],
            "There is no wat. It has add, tick, todo, sum, at, undo, redo and history.",
        ),
        (
            &["hidden"],
            "hidden has no `pub(cli)`, so a terminal can't call it.",
        ),
        (&["tick"], "number is missing.\nWrite it as frag run"),
        (&["tick", "one"], "number is a whole number, not \"one\"."),
        (
            &["tick", "12.50"],
            "number is a whole number, such as 1250 for 12.50, not \"12.50\".",
        ),
        (
            &["sum", "[1, \"2\"]"],
            "of[1] is a whole number, not \"2\".",
        ),
        (
            &["tick", "1", "2"],
            "\"2\" is one too many. Write --still-open for yes.",
        ),
        (
            &["tick", "1", "--open"],
            "There is no --open, only --number, --still-open, --json, --data, --me.",
        ),
        (&["tick", "1", "--number"], "Say it right after --number"),
        (
            &["todo", "2026-02-30"],
            "due-by is a day, such as 2026-07-31, or today, tomorrow or yesterday, not \"2026-02-30\".",
        ),
        (&["at", "25:00"], "or only 14:05 for today, not \"25:00\"."),
        (
            &["add", "-x", "milk"],
            "There is no -x. For a word that begins with a dash, write -- before it.",
        ),
        (&["undo", "2"], "undo takes nothing after it."),
    ] {
        list.refuses(words, 2, reason);
    }
    // None of that made any rows, and a rule ends with 1.
    list.refuses(&["tick", "9"], 1, "There is no 9.\n");
    list.refuses(&["undo"], 1, "There is nothing to take back.");
}

#[test]
fn a_command_can_answer_in_json() {
    let list = Shell::new(LIST);
    let json = |words: &[&str]| {
        let said = list.run(words);
        let value: Value = serde_json::from_str(&said.out).unwrap();
        (said.code, value)
    };
    assert_eq!(
        json(&["add", "milk", "--json"]),
        (0, json!({"ok":true,"said":["1 is new."]}))
    );
    assert_eq!(
        json(&["--json", "todo"]).1["gives"],
        json!([{"number":1,"what":"milk","due":null,"weight":"Light"}])
    );
    assert_eq!(
        json(&["tick", "9", "--json"]),
        (1, json!({"ok":false,"error":"There is no 9."}))
    );
    assert_eq!(json(&["wat", "--json"]).0, 2);
    assert_eq!(
        json(&["undo", "--json"]).1["said"],
        json!(["Took back: add · what: milk"])
    );
}

#[test]
fn help_has_what_stands_above_each_command() {
    let list = Shell::new(LIST);
    let help = list.run(&["--help"]);
    assert_eq!(help.code, 0);
    let name = format!("frag run {}", list.app.display());
    assert!(help.out.starts_with("Things to do, and when.\n\n"));
    for line in [
        "  add [DUE] [WEIGHT] WHAT…    Add something to do\n",
        "  tick NUMBER [--still-open]  Tick something off\n",
        "  todo [DUE-BY]               What there is to do\n",
        "  sum OF…\n",
        "  undo     Take back what was done last in a terminal\n",
        "  --data DIR  Keep the rows somewhere else than",
        &format!("{name} COMMAND --help says more about one"),
    ] {
        assert!(help.out.contains(line), "{line}\n{}", help.out);
    }
    assert_eq!(list.run(&["help"]).out, help.out);
    let one = list.run(&["add", "--help"]).out;
    assert_eq!(list.run(&["help", "add"]).out, one);
    assert!(
        one.starts_with("Add something to do\n\n  frag run "),
        "{one}"
    );
    assert!(
        one.contains("--weight  one of Light, VeryHeavy. Can be left out"),
        "{one}"
    );
    assert!(
        one.contains(
            "--what    a text. Takes the rest of the words. - reads it from what is piped in"
        ),
        "{one}"
    );
    // To ask for help starts nothing.
    assert_eq!(fs::read_dir(list.folder()).unwrap().count(), 1);
}

#[test]
fn a_text_can_be_piped_in() {
    let count = Shell::new(COUNT);
    // It does one thing, so nobody has to say which.
    for words in [&[][..], &["count"], &["-"], &["count", "--text", "-"]] {
        let said = count.piped(Some("é\nbc\n".as_bytes()), words);
        assert_eq!((said.code, &*said.err), (0, ""), "{words:?}");
        assert_eq!(said.out, "lines    3\nletters  5\n", "{words:?}");
    }
    let said = count.piped(Some(b"from a pipe"), &["from", "words"]);
    assert_eq!(said.out, "lines     1\nletters  10\n");
    let said = count.piped(Some(b""), &[]);
    assert_eq!(said.out, "lines    1\nletters  0\n");
    count.refuses(&[], 2, "text is missing.");
    let said = count.piped(Some(b"\xff\xfe"), &[]);
    assert_eq!(said.code, 2);
    assert!(said.err.contains("isn't text in UTF-8"), "{}", said.err);
    // It keeps nothing, so it leaves nothing behind either.
    assert_eq!(fs::read_dir(count.folder()).unwrap().count(), 1);
    let help = count.run(&["--help"]).out;
    assert!(
        help.starts_with("Counts the text that is piped in\n"),
        "{help}"
    );
    assert!(!help.contains("undo"), "{help}");

    // One that may be missing is only read where somebody asks for it, because
    // a program that starts another leaves its pipe open.
    let list = Shell::new(LIST);
    assert_eq!(list.piped(Some(b"note"), &["at"]).out, "2 Mar 09:00 -\n");
    assert_eq!(
        list.piped(Some(b"note"), &["at", "-"]).out,
        "2 Mar 09:00 note\n"
    );
}

#[test]
fn a_long_text_goes_in_at_once() {
    let source = COUNT.replace(
        "return Sizes { lines: len(split(text, \"\\n\")), letters: len(text) }",
        "var words = 0\n    for word in split(replace(text, \"\\n\", \" \"), \" \"):\n        if word != \"\":\n            words += 1\n    return Sizes { lines: words, letters: len(text) }",
    );
    assert_ne!(source, COUNT);
    let count = Shell::new(&source);
    let long = "word after word\n".repeat(100_000);
    let said = count.piped(Some(long.as_bytes()), &[]);
    assert_eq!((said.code, &*said.err), (0, ""));
    assert_eq!(said.out, "lines     300000\nletters  1600000\n");

    // What came of it is stored, and comes out the same again.
    let kept = Shell::new(
        &(source
            + r#"
table counts { id: Int, lines: Int }

pub(cli) spark keep(text: Text):
    needs counts.write
    let id = counts.insert(lines: count(text).lines)
    say "{id}: {count(text).lines} words"
"#),
    );
    let said = kept.piped(Some(long.as_bytes()), &["keep"]);
    assert_eq!((said.code, &*said.err), (0, ""));
    assert_eq!(said.out, "1: 300000 words\n");
    let session = kept.folder().join(".shrapnel/Count.session.sqlite");
    let mut proof = Command::new(env!("CARGO_BIN_EXE_frag"));
    proof.args(["--app", text(&session), "verify-session"]);
    assert!(proof.output().unwrap().status.success());
}

#[test]
fn a_person_can_take_back_what_they_did() {
    let list = Shell::new(LIST);
    list.prints(&["add", "milk"], "1 is new.\n");
    list.prints(&["add", "eggs"], "2 is new.\n");
    list.prints(&["undo"], "Took back: add · what: eggs\n");
    list.prints(&["undo"], "Took back: add · what: milk\n");
    list.refuses(&["undo"], 1, "There is nothing to take back.");
    list.prints(&["redo"], "Did again: add · what: milk\n");
    list.prints(&["todo"], "1  milk    Light\n");
    let history = list.run(&["history"]).out;
    assert!(
        history.contains("You in a terminal · add\n          what: milk\n          “1 is new.”\n"),
        "{history}"
    );
    assert!(history.contains("Undid: add"), "{history}");
    assert!(history.contains("Redid: add"), "{history}");

    // One of its own goes first.
    let own = Shell::new(
        &LIST
            .replace("spark hidden", "spark undo")
            .replace("pub(web)", "pub(web, cli)")
            .replace("hidden()", "undo()"),
    );
    own.prints(&["undo"], "Hi\n");
}

#[test]
fn several_at_once_each_count() {
    let list = Shell::new(LIST);
    // Nobody has any rows yet, so each of them begins.
    for folder in ["a", "b", "c", "d"] {
        for said in list.at_once(16, &["add", "milk", "--data", folder]) {
            assert_eq!((said.code, &*said.err), (0, ""));
        }
        let all = list.run(&["todo", "--data", folder]).out;
        assert_eq!(all.lines().count(), 16, "{all}");
    }
    // Each takes back another one.
    for said in list.at_once(16, &["undo", "--data", "a"]) {
        assert_eq!((said.code, &*said.err), (0, ""));
    }
    list.refuses(
        &["undo", "--data", "a"],
        1,
        "There is nothing to take back.",
    );
    list.prints(&["todo", "--data", "a"], "");
}

#[test]
fn rows_stay_with_a_program_that_changes() {
    let list = Shell::new(LIST);
    list.prints(&["add", "milk"], "1 is new.\n");
    list.prints(&["add", "eggs", "--data", "other"], "1 is new.\n");
    assert!(list.folder().join("other/app.sqlite").is_file());
    let changed = LIST.replace("is new.", "is on the list.").replace(
        "done: Bool = false }",
        "done: Bool = false, room: Text = \"\" }",
    );
    fs::write(&list.app, &changed).unwrap();
    list.prints(&["add", "bread"], "2 is on the list.\n");
    list.prints(&["todo"], "1  milk     Light\n2  bread    Light\n");
    list.refuses(
        &["todo", "--data", "app.shr"],
        1,
        "Cannot keep rows in app.shr",
    );
    // A drill that fails is for whoever makes the program, before any rows.
    let drill =
        "\ndrill \"It adds\":\n    call add(none, none, \"milk\")\n    expect says \"2 is\"\n";
    fs::write(&list.app, changed + drill).unwrap();
    list.refuses(&["todo"], 1, "Drill It adds");
}

#[test]
fn a_program_without_a_command_says_how_to_make_one() {
    let source = "app A\n\npub(web) spark add():\n    say \"Hi\"\n\npage \"A\":\n    button \"Add\" -> add()\n";
    let app = Shell::new(source);
    app.refuses(
        &["add"],
        2,
        "add has no `pub(cli)`, so a terminal can't call it.",
    );
}

/// The blocks of a guide in one language, as they are written there.
fn blocks<'a>(guide: &'a str, language: &str) -> Vec<&'a str> {
    let fence = format!("```{language}\n");
    let blocks = guide.split(&fence).skip(1);
    blocks
        .map(|block| block.split_once("```").unwrap().0)
        .collect()
}

#[test]
fn the_guide_shows_what_happens() {
    let guide = include_str!("../docs/calls.md");
    let programs = blocks(guide, "shrapnel");
    let [hours, count, check] = programs[..] else {
        panic!("{}", programs.len());
    };
    assert!(include_str!("fixtures/door.shr").contains(check));
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("hours.shr"), hours).unwrap();
    fs::write(dir.path().join("count.shr"), count).unwrap();
    let mut seen = 0;
    for talk in blocks(guide, "text") {
        for part in talk.trim_start_matches("$ ").split("\n$ ") {
            let (typed, printed) = part.split_once('\n').unwrap();
            let mut line = format!("{typed} 2>&1");
            for name in ["hours", "count"] {
                line = line.replace(&format!("./{name}"), &format!("\"$FRAG\" run {name}.shr"));
            }
            let output = Command::new("sh")
                .args(["-c", &line])
                .current_dir(dir.path())
                .env("FRAG", env!("CARGO_BIN_EXE_frag"))
                .env("SHRAPNEL_NOW", "2026-07-31T17:00")
                .stdin(Stdio::null())
                .output()
                .unwrap();
            let said = String::from_utf8(output.stdout).unwrap();
            // The options that come after it have a folder in them.
            match typed.ends_with("--help") {
                true => assert!(said.starts_with(printed), "{typed}\n{said}"),
                false => assert_eq!(said.trim_end(), printed.trim_end(), "{typed}"),
            }
            seen += 1;
        }
    }
    assert!(seen > 7, "{seen}");
}
