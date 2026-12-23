//! `frag check` and `frag test` say every mistake in one run, and nothing that
//! only follows from another one.
mod support;

use serde_json::Value;
use std::{fs, path::Path, process::Command};
use support::{frag, text};

const TEAS: &str = r#"app Teas

enum Kind { Green, Black "Black tea" }

table teas:
    id: Int
    name: Text
    grams: Int
    kind: Kind
    bought: Date?

fn worth(grams: Int) -> Int:
    if grams > 100:
        return grams * 2
    return grams

pub(web) spark add(name: Text, grams: Int):
    needs teas.write
    require name != "" else "Give it a name."
    let size = worth(grams)
    if size > 3:
        say "That is a lot."
    else:
        say "Saved."
    teas.insert(name: name, grams: size, kind: Kind.Green)

pub(web) spark drink(id: Int):
    needs teas.write
    let tea = teas.get(id)
    require tea.bought != none else "Buy it first."
    let day = tea.bought
    say "Bought in {year(day)}."
    teas.update(
        id,
        grams: tea.grams - 3
    )

page "Teas":
    needs teas.read
    panel tone good:
        heading "All of it"
        fact "Weight" "{teas.sum(grams)} g"
    for tea in teas by name:
        text tea.name
        if tea.bought != none:
            caption format(tea.bought, "D MMM")
        else:
            button "Drink" -> drink(tea.id)
    form "New tea" -> add:
        field name "Name"
        field grams "Weight" default 100

drill "One":
    human add("Assam", 50)
    expect "Assam"
    expect "Weight" == "50 g"
    human drink(1) expect blocked "Buy it first."
"#;

/// The line of each mistake, and what is wrong there, after some lines of the
/// program are replaced.
fn mistakes(edits: &[(&str, &str)]) -> Vec<(u64, String)> {
    let dir = tempfile::tempdir().unwrap();
    let source = edits.iter().fold(TEAS.to_owned(), |source, (old, new)| {
        assert_eq!(source.matches(old).count(), 1, "{old}");
        source.replace(old, new)
    });
    let app = dir.path().join("teas.shr");
    fs::write(&app, source).unwrap();
    let (ok, report) = frag(&["check", text(&app), "--json"]);
    if ok {
        return vec![];
    }
    let all = match &report["errors"] {
        Value::Array(all) => all.clone(),
        _ => vec![report],
    };
    let one = |error: &Value| {
        let said = error["error"].as_str().unwrap();
        let place = format!("{}:", text(&app));
        let said = said.strip_prefix(&place).unwrap_or(said).to_owned();
        (error["location"]["line"].as_u64().unwrap(), said)
    };
    all.iter().map(one).collect()
}

fn lines(edits: &[(&str, &str)]) -> Vec<u64> {
    mistakes(edits).iter().map(|(line, _)| *line).collect()
}

#[test]
fn each_mistake_is_there_with_its_own_line() {
    assert_eq!(mistakes(&[]), []);
    let found = mistakes(&[
        ("grams: Int\n    kind", "grams: Integer\n    kind"),
        ("say \"That is a lot.\"", "say sise"),
        ("tone good", "tone god"),
        ("text tea.name", "text tea.nam"),
        ("default 100", "defalt 100"),
        ("human add(\"Assam\", 50)", "human ad(\"Assam\", 50)"),
    ]);
    let wanted = [
        (8, "Unknown type Integer. Write `Int`."),
        (22, "Unknown value sise"),
        (40, "Unknown tone god."),
        (44, "tea has no column nam. Did you mean `name`?"),
        (51, "Unknown word defalt. Did you mean `default`?"),
        (54, "Unknown action ad. Did you mean `add`?"),
    ];
    assert_eq!(found.len(), wanted.len(), "{found:#?}");
    for ((line, said), (at, what)) in found.iter().zip(wanted) {
        assert!(*line == at && said.contains(what), "{line} {said}");
    }
}

#[test]
fn what_follows_from_another_mistake_is_not_one() {
    // Each of these is one mistake, although more of the program needs it.
    for (old, new, line) in [
        // The size, the check of it and what is saved.
        ("let size = worth(grams)", "let size = wort(grams)", 20),
        // Two pages of code call it.
        (
            "fn worth(grams: Int) -> Int:",
            "fn worth(grams: Itn) -> Int:",
            12,
        ),
        // The function gives nothing back without it.
        ("    return grams\n\n", "    return gram\n\n", 15),
        ("enum Kind { Green, ", "enum Kind { Green \"\", ", 3),
        // Nobody checks it for none anymore.
        (
            "require tea.bought != none else",
            "require tea.bough != none else",
            30,
        ),
        ("let tea = teas.get(id)", "let tea = tees.get(id)", 29),
        (
            "pub(web) spark add(name: Text,",
            "pub(web) spark add(name: Txt,",
            17,
        ),
        // The columns that a row needs, and its name on the page.
        (
            "    grams: Int\n    kind",
            "    grams: Int = \"\n    kind",
            8,
        ),
        // An `else` without its `if`.
        ("    if size > 3:\n", "    if size > 3\n", 22),
        ("if tea.bought != none:", "if tea.bought =! none:", 45),
        (
            "id,\n        grams: tea.grams - 3\n",
            "id,\n        grams: tea.grams - (3\n",
            33,
        ),
        ("field name \"Name\"", "field nam \"Name\"", 50),
        ("human add(\"Assam\", 50)", "human add(\"Assam)", 54),
    ] {
        let found = mistakes(&[(old, new)]);
        assert_eq!(found.len(), 1, "{new}: {found:#?}");
        assert_eq!(found[0].0, line, "{new}: {found:#?}");
    }
}

#[test]
fn a_line_that_does_not_end_hides_no_other() {
    let found = lines(&[
        ("say \"Saved.\"", "say \"Saved."),
        ("teas.get(id)", "teas.get(id"),
        ("heading \"All of it\"", "heading All"),
        (
            "    for tea in teas by name:\n",
            "    for tea in teas by name\n",
        ),
        ("expect \"Assam\"", "expects \"Assam\""),
    ]);
    // The line below a `for` without its `:` is the one that stands wrong.
    assert_eq!(found, [24, 29, 41, 44, 55]);
}

#[test]
fn what_is_too_much_on_a_line_hides_none_below_it() {
    let found = lines(&[
        (
            "button \"Drink\" -> drink(tea.id)",
            "button \"Drink\" -> drink(tea.id) confirm \"Sure?\"\n            text shown",
        ),
        ("name \"Name\"", "name \"Name\" placeholder \"Assam\""),
        ("default 100", "type number"),
    ]);
    assert_eq!(found, [48, 49, 51, 52]);
}

#[test]
fn a_loop_with_a_mistake_in_its_first_line_is_read_too() {
    // What a tea has isn't known there. The rest can be right or wrong.
    let found = lines(&[
        ("for tea in teas by name", "for tea in teas order by name"),
        ("text tea.name", "text tea.nam"),
        ("caption format(tea.bought, \"D MMM\")", "caption shown"),
        ("button \"Drink\" -> drink(tea.id)", "break"),
    ]);
    assert_eq!(found, [43, 46]);
}

#[test]
fn a_name_that_went_missing_elsewhere_explains_nothing() {
    let found = lines(&[
        ("let tea = teas.get(id)", "let tea = tees.get(id)"),
        ("text tea.name", "text tea.nam"),
    ]);
    assert_eq!(found, [29, 44]);
}

#[test]
fn the_same_mistake_is_said_once() {
    let found = mistakes(&[
        ("let day = tea.bought", "let day = tee"),
        ("say \"Bought in {year(day)}.\"", "say \"{tee}\""),
        ("text tea.name", "text shown"),
        ("caption format(tea.bought, \"D MMM\")", "caption shown"),
    ]);
    let [(31, _), (32, _), (44, twice)] = found.as_slice() else {
        panic!("{found:#?}");
    };
    assert!(
        twice.ends_with("Unknown value shown. The same goes for line 46."),
        "{twice}"
    );
}

#[test]
fn a_name_of_two_words_hides_nothing_below_it() {
    let found = mistakes(&[
        ("app Teas", "app My Teas"),
        ("text tea.name", "text tea.nam"),
    ]);
    assert_eq!(found.len(), 2, "{found:#?}");
    assert_eq!((found[0].0, found[1].0), (1, 44));
}

#[test]
fn an_answer_that_never_came_hides_what_waits_for_it() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("mail.shr");
    let source = "app Mail\n\ntable notes { id: Int, text: Text }\nstruct Answer { words: Text }\nsignal Model.read(text: Text) -> Answer\nwire Model.read = model \"Read it.\"\n\npub(cli) fuse look(id: Int):\n    needs notes.write, Model.read\n    let note = notes.get(id)\n    answer <- Model.read(note.text\n    notes.update(id, text: answer.words)\n    notes.update(id, text: anser.words)\n";
    fs::write(&app, source).unwrap();
    let (_, report) = frag(&["check", text(&app), "--json"]);
    let lines = report["errors"].as_array().unwrap().iter();
    let lines: Vec<_> = lines.map(|error| &error["location"]["line"]).collect();
    assert_eq!(lines, [11, 13], "{report}");
}

#[test]
fn a_program_with_braces_says_its_first() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("old.shr");
    let source =
        "workspace Old {\n  table a { id: Int, b: Txt }\n  table c { id: Int, d: Txt }\n}\n";
    fs::write(&app, source).unwrap();
    let (ok, report) = frag(&["check", text(&app), "--json"]);
    assert!(!ok && report.get("errors").is_none(), "{report}");
    assert_eq!(report["location"]["line"], 2);
}

fn said(dir: &Path, args: &[&str]) -> (bool, String, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_frag"));
    let out = command.current_dir(dir).args(args).output().unwrap();
    let [text, error] = [out.stdout, out.stderr].map(|text| String::from_utf8(text).unwrap());
    (out.status.success(), text, error)
}

#[test]
fn every_failing_drill_is_there_too() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let drills = "\ndrill \"A last one\":\n    expect \"Weight\" == \"9 g\"\n";
    let source = TEAS.replace("== \"50 g\"", "== \"60 g\"") + drills;
    fs::write(dir.join("teas.shr"), source).unwrap();
    let (ok, text, error) = said(dir, &["check", "teas.shr"]);
    assert!(!ok && text.is_empty());
    let lines: Vec<_> = error.lines().collect();
    assert_eq!(lines.len(), 3, "{error}");
    assert!(
        lines[0].starts_with("teas.shr:56:5: Drill One, step 3: "),
        "{error}"
    );
    assert!(
        lines[1].starts_with("teas.shr:60:5: Drill A last one, step 1: "),
        "{error}"
    );
    assert_eq!(lines[2], "2 mistakes.");

    // The same with the mistakes of a program that doesn't compile, also from
    // `frag test`.
    let source = TEAS
        .replace("tone good", "tone god")
        .replace("text tea.name", "text tee");
    fs::write(dir.join("teas.shr"), source).unwrap();
    let (_, _, error) = said(dir, &["check"]);
    let lines: Vec<_> = error.lines().collect();
    assert!(lines.len() == 3 && lines[2] == "2 mistakes.", "{error}");
    let (ok, text, _) = said(dir, &["test"]);
    assert!(
        !ok && lines[..2].iter().all(|line| text.contains(line)),
        "{text}"
    );
}

#[test]
fn a_program_that_is_fine_takes_three_lines() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fs::write(dir.join("teas.shr"), TEAS).unwrap();
    let (ok, text, _) = said(dir, &["check"]);
    let lines: Vec<_> = text.lines().collect();
    assert!(ok && lines.len() == 3, "{text}");
    assert_eq!(lines[0], "Teas is fine. 1 drill passed.");
    let heaviest = "The heaviest action is add with ";
    assert!(lines[2].starts_with(heaviest), "{text}");
    let page = "The page takes ";
    assert!(
        lines[1].starts_with(page) && lines[1].ends_with(" with the seed."),
        "{text}"
    );
    let (page, _) = TEAS.split_once("\ndrill").unwrap();
    fs::write(dir.join("teas.shr"), page).unwrap();
    let (_, text, _) = said(dir, &["check"]);
    assert!(
        text.starts_with("Teas is fine. It has no drills yet.\n"),
        "{text}"
    );
    fs::write(
        dir.join("teas.shr"),
        "app Teas\n\nfn one() -> Int:\n    return 1\n",
    )
    .unwrap();
    assert_eq!(said(dir, &["check"]).1, "Teas is fine.\n");
}

#[test]
fn the_only_program_of_a_folder_needs_no_name() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fs::write(dir.join("teas.shr"), TEAS).unwrap();
    // This one is for the others, so nobody means it.
    fs::write(dir.join("ui.shr"), "component Hello():\n    text \"Hi\"\n").unwrap();
    assert!(said(dir, &["check"]).0);
    assert!(said(dir, &["test"]).1.contains("teas.shr"));
    assert!(said(dir, &["play", "--brief"]).0);
    // With two, a command about one of them asks which.
    fs::write(dir.join("more.shr"), TEAS.replace("app Teas", "app More")).unwrap();
    let (ok, _, error) = said(dir, &["check"]);
    let wanted = "There are several programs here: more.shr and teas.shr. Say which one, as in `frag check more.shr`, or with `--app more.shr`.\n";
    assert!(!ok && error == wanted, "{error}");
    let (ok, text, _) = said(dir, &["test"]);
    assert!(
        ok && text.contains("more.shr") && text.contains("teas.shr"),
        "{text}"
    );
    fs::rename(dir.join("teas.shr"), dir.join("app.shr")).unwrap();
    assert!(said(dir, &["check"]).1.starts_with("Teas is fine."));
}

#[test]
fn a_try_of_an_app_makes_way_for_the_next() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let at = |name: &str| dir.join(name).exists();
    fs::write(dir.join("teas.shr"), TEAS).unwrap();
    fs::write(
        dir.join("other.shr"),
        "app Other\npage \"Other\":\n    text \"Hi\"\n",
    )
    .unwrap();
    let make = |args: &[&str]| said(dir, &[&["desktop"], args].concat());
    let made = |args: &[&str]| -> Value {
        let (ok, text, error) = make(args);
        assert!(ok, "{error}");
        serde_json::from_str(&text).unwrap()
    };
    let stays = |args: &[&str], why: &str| {
        let (ok, _, error) = make(args);
        assert!(!ok && error.contains(why), "{error}");
        assert!(at("Teas.app"));
    };
    let first = made(&["teas.shr", "--out", "Teas.app", "--id", "org.teas"]);
    assert!(first.get("replaced").is_none(), "{first}");
    let again = ["teas.shr", "--out", "Teas.app"];
    stays(&again, "Add `--replace` to write over it");
    let second = made(&[&again[..], &["--replace"]].concat());
    assert_eq!(second["replaced"], true);
    assert_ne!(first["build"], second["build"]);
    // Whoever uses it finds their own rows again.
    let folder = second["data_folder"].as_str().unwrap();
    assert!(folder.ends_with("org.teas"), "{second}");
    let moved = made(&[&again[..], &["--replace", "--id", "org.tea"]].concat());
    let folder = moved["data_folder"].as_str().unwrap();
    assert!(folder.ends_with("org.tea"), "{moved}");
    // Nothing else is left in the folder.
    let left: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|file| file.unwrap().file_name())
        .collect();
    assert_eq!(left.len(), 3, "{left:?}");

    stays(
        &["other.shr", "--out", "Teas.app", "--replace"],
        "Teas.app is Teas, another app",
    );
    // People have the second version, so the third has to know of it.
    made(&[
        "teas.shr",
        "--after",
        "Teas.app",
        "--out",
        "Teas.app",
        "--replace",
    ]);
    stays(
        &[&again[..], &["--replace"]].concat(),
        "Teas.app is version 2 of this app. Add `--after Teas.app`",
    );
    fs::write(dir.join("notes.txt"), "mine").unwrap();
    let (ok, _, error) = make(&["teas.shr", "--out", "notes.txt", "--replace"]);
    assert!(!ok && error.contains("frag didn't make it"), "{error}");
    assert_eq!(fs::read_to_string(dir.join("notes.txt")).unwrap(), "mine");
}

const ITEMS: &str = "table items { id: Int, name: Text, count: Int, sold: Bool?, best: Int? }\n";
const ADD: &str =
    "    needs items.write\n    items.insert(name: name, count: 1, sold: none, best: none)\n";
const HOME: &str = r#"
page "Home":
    needs items.read
    for item in items:
        text item.name
"#;

/// What `frag check` says first about this program.
fn advice(source: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("home.shr");
    fs::write(&app, source).unwrap();
    let (ok, report) = frag(&["check", text(&app), "--json"]);
    match ok {
        true => "fine".into(),
        false => report["error"].as_str().unwrap().to_owned(),
    }
}

#[test]
fn an_app_with_a_space_in_its_name_gets_one_without() {
    for (line, wanted) in [
        (
            "app Home Inventory",
            "as in `app HomeInventory`. What people read goes in `page \"Home Inventory\":`.",
        ),
        ("app \"Home inventory\"", "as in `app HomeInventory`"),
        ("app Home-Inventory", "as in `app HomeInventory`"),
        ("app 1st Prize", "as in `app StPrize`"),
        (
            "app \"Mum & Dad's\" // list",
            "as in `app MumDadS`. What people read goes in `page \"Mum & Dad's\":`.",
        ),
        (
            "app Café Zuid",
            "one word of plain letters, as in `app Tasks`. What people read goes in `page \"Café Zuid\":`.",
        ),
        ("app", "Give the app a name of one word"),
        ("app Home { }", "Start with `app Name` on its own line"),
    ] {
        let said = advice(&format!("// Ours\n{line}\n\n{ITEMS}{HOME}"));
        assert!(
            said.contains(":2:1: ") && said.contains(wanted),
            "{line}: {said}"
        );
    }
}

#[test]
fn a_missing_comma_is_told_where_it_goes() {
    let two = "fn two(a: Int, b: Int) -> Int:\n    return a + b\n";
    let spark = "\npub(web) spark add(name: Text):\n    needs items.write\n";
    let insert = |lines: &str| format!("app Home\n\n{ITEMS}\n{two}{spark}{lines}{HOME}");
    let rest = "sold: none, best: none)\n";
    for (lines, place, wanted) in [
        (
            format!("    items.insert(name: name,\n        count: 1\n        {rest}"),
            ":11:16: ",
            "Put a comma after this, at the end of the line, before `sold`.",
        ),
        (
            format!("    items.insert(name: name count: 1, {rest}"),
            ":10:24: ",
            "Put a comma after this, before `count`.",
        ),
        (
            format!("    let n = two(1 2)\n    items.insert(name: name, count: n, {rest}"),
            ":10:17: ",
            "before `2`.",
        ),
        (
            format!(
                "    let n = two(\n        1\n        2)\n    items.insert(name: name, count: n, {rest}"
            ),
            ":11:9: ",
            "at the end of the line, before `2`.",
        ),
        (
            format!("    let all = [1 2]\n    items.insert(name: name, count: len(all), {rest}"),
            ":10:16: ",
            "before `2`.",
        ),
        (
            format!(
                "    let n = items.count(count: 1 name: name)\n    items.insert(name: name, count: n, {rest}"
            ),
            ":10:32: ",
            "before `name`.",
        ),
    ] {
        let said = advice(&insert(&lines));
        assert!(
            said.contains(place) && said.contains(wanted),
            "{lines}\n{said}"
        );
    }
    // Without a value too much, there are too few of them.
    let said = advice(&insert(&format!(
        "    let n = two(1)\n    items.insert(name: name, count: n, {rest}"
    )));
    assert!(said.contains("takes 2 values and this gives 1"), "{said}");
}

#[test]
fn what_agents_wrote_gets_an_answer_that_ends_it() {
    let app = |parts: &str, page: &str| format!("app Home\n\n{ITEMS}\n{parts}{HOME}{page}");
    let spark = |line: &str| {
        app(
            &format!("pub(web) spark add(name: Text):\n{ADD}    {line}\n"),
            "",
        )
    };
    let agents = format!("pub(agent) spark add(name: Text):\n{ADD}");
    let press = "    audience agent:\n        button \"Add\" -> add(\"Cup\")\n";
    let list = "component List():\n    needs items.read\n    table \"Name\", \"Count\":\n        for item in items:\n            row item.name, item.count\n";
    let rows = list.replace(
        "    table \"Name\", \"Count\":\n        for item",
        "    for item",
    );
    let rows = rows.replace("            row", "        row");
    let sold = |line: &str| {
        let get = "    needs items.read, items.write\n    let item = items.get(id)\n";
        app(
            &format!(
                "pub(web) spark sell(id: Int, below: Int):\n{get}    if {line}:\n        items.delete(id)\n"
            ),
            "",
        )
    };
    for (source, wanted) in [
        (
            sold("item.sold ?? below > 0"),
            "`??` comes before `>`. Put brackets around all that comes after it, as in `?? (below > 0)`.",
        ),
        (sold("item.sold ?? (below > 0)"), "fine"),
        (sold("item.best ?? 0 > below"), "fine"),
        (
            sold("item.sold ?? below"),
            "Both sides of `??` have one type. Expected Bool, got Int",
        ),
        (
            app(
                &format!("pub(web) spark add(name: Text):\n{ADD}\n"),
                "    form \"Add\" -> add:\n        input name \"Name\"\n",
            ),
            "Write `field name \"Name\"`. Its type in the spark decides what people get.",
        ),
        // A function of the app's own that isn't there, whatever it is called.
        (
            app("", "        text suffix(item.name)\n"),
            "Unknown value suffix. Declare a function above the first place that uses it.",
        ),
        (
            app("", "        text plural(item.name)\n"),
            "Unknown value plural. Declare a function above the first place that uses it.",
        ),
        (
            app("", "        text substring(item.name, 0, 3)\n"),
            "Write `slice(text, 0, 3)`",
        ),
        (
            spark("emit added(name)"),
            "`emit` hands a signal to a program outside of this one",
        ),
        (
            spark("emit \"added\""),
            "`say \"Saved.\"` tells people what they did.",
        ),
        (
            spark("emit Mail.send(name)"),
            "Unknown signal Mail.send. Declare what goes to the program outside above it, as in `signal Mail.send(name: Text)`.",
        ),
        (
            spark("emit Mail.send(name)")
                .replace("pub(web)", "signal Mail.sent(name: Text)\n\npub(web)"),
            "Did you mean `Mail.sent`?",
        ),
        (
            spark("emit Mail.send(name)")
                .replace("pub(web)", "signal Mail.send(name: Text)\n\npub(web)"),
            "Must declare Mail.send. The first line under its name says what it can change: `needs",
        ),
        (
            spark("emit Mail.send(name)").replace(
                "pub(web)",
                "signal Mail.send(name: Text) -> Bool\n\npub(web)",
            ),
            "Only a fuse can wait for that",
        ),
        (
            app("signal added(name: Text)\n", ""),
            "A signal has a name of two words",
        ),
        (
            app(
                &format!("fn note(name: Text):\n{ADD}    emit Mail.send(name)\n"),
                "",
            ),
            "A function can't `emit`. Do that in the spark that uses it.",
        ),
        (
            app("", "    emit Mail.send(\"x\")\n"),
            "Put a button for that spark here.",
        ),
        (
            app(&agents, press),
            "On the page that has to be a `draft`, as in `pub(agent) draft add`",
        ),
        (app(&agents.replace("spark", "draft"), press), "fine"),
        (
            app(&agents.replace("agent", "cli"), press),
            "Write `web` for that, as in `pub(web, cli) spark add`.",
        ),
        (
            app(list, "    save \"All\" as \"all.csv\":\n        List()\n"),
            "A `save` has the `table` itself.",
        ),
        (
            app(
                &rows,
                "    save \"All\" as \"all.csv\":\n        table \"Name\", \"Count\":\n            List()\n",
            ),
            "fine",
        ),
    ] {
        let said = advice(&source);
        assert!(said.contains(wanted), "{source}\n{said}");
    }
}
