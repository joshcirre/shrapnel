//! What a page says about a button that matters most, texts to pick from, bars
//! and large numbers, for people, drills, agents and a static page.
mod support;

use serde_json::{Value, json};
use shrapnel::{language::compile, play::bar_text, room::Role};
use std::fs;
use support::{Session, frag, text};

const LEND: &str = r#"app Lend

table loans { id: Int, tool: Text, who: Text?, back: Bool = false }

pub(web) spark lend(tool: Text, who: Text?):
    needs loans.write
    loans.insert(tool: tool, who: who)

pub(web) spark returned(id: Int):
    needs loans.write
    loans.update(id, back: true)

page "Tools":
    needs loans.read
    metric "Pages" 24992
    bar "Read" from 0 to 88 of 304
    for loan in loans where not loan.back:
        panel:
            heading loan.tool
            button "Got it back" primary tone good -> returned(loan.id)
    form "Lend it" -> lend:
        field tool "Tool" suggest loans.tool
        field who "Who" suggest loans(back: false).who
"#;

/// A session with these tools, and who has them.
fn lent(source: &str, tools: &[(&str, Option<&str>)]) -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("lend.shr");
    let rows = tools.iter().enumerate();
    let rows: Vec<_> = rows
        .map(|(at, (tool, who))| json!({"id":at + 1,"tool":tool,"who":who,"back":at == 0}))
        .collect();
    fs::write(&app, source).unwrap();
    fs::write(
        dir.path().join("lend.seed.json"),
        json!({"loans":rows}).to_string(),
    )
    .unwrap();
    let session = Session::new(&dir.path().join("lend.sqlite"), &app);
    (dir, session)
}

fn fields(view: &Value) -> Vec<Value> {
    let choices = view["choices"].as_array().unwrap().iter();
    let fields = choices.filter_map(|choice| choice["fields"].as_array());
    fields.flatten().cloned().collect()
}

#[test]
fn a_field_suggests_what_was_there_before_and_takes_anything() {
    let tools = [
        ("Saw", Some("Ana")),
        ("Drill", Some("Ben")),
        ("  drill ", Some(" ")),
        ("Ladder", None),
        ("Émile's axe", Some("  Cy")),
    ];
    let (_dir, mut session) = lent(LEND, &tools);
    let view = session.view("Ana", Role::Reviewer);
    let found = fields(&view);
    // Each once, however it was written, in the order of the alphabet.
    assert_eq!(
        found[0]["suggest"],
        json!(["drill", "Émile's axe", "Ladder", "Saw"])
    );
    assert_eq!(found[1]["suggest"], json!(["Ben", "Cy"]));
    // It stays a text that somebody types.
    let form = view["choices"].as_array().unwrap().len();
    let lend = |tool: &str| json!({"kind":"choose","choice":form,"fields":{"tool":tool,"who":""}});
    session.act("Ana", &lend("Hammer")).unwrap();
    let view = session.view("Ana", Role::Reviewer);
    let tools = &fields(&view)[0]["suggest"];
    assert_eq!(
        *tools,
        json!(["drill", "Émile's axe", "Hammer", "Ladder", "Saw"])
    );
}

#[test]
fn a_long_list_of_texts_is_on_the_page_once_and_has_an_end() {
    let source = LEND.replace(
        "    form \"Lend it\" -> lend:",
        "    for loan in loans where loan.id < 4:\n        form \"Again {loan.id}\" -> again:\n            bind id = loan.id\n            field tool \"Tool\" suggest loans.tool\n    form \"Lend it\" -> lend:",
    );
    let source = source.replace(
        "pub(web) spark returned",
        "pub(web) spark again(id: Int, tool: Text):\n    needs loans.write\n    loans.update(id, tool: tool)\n\npub(web) spark returned",
    );
    let names: Vec<_> = (0..700).map(|at| format!("Tool {at}")).collect();
    let tools: Vec<_> = names.iter().map(|name| (name.as_str(), None)).collect();
    let (_dir, mut session) = lent(&source, &tools);
    let view = session.view("Ana", Role::Reviewer);
    let found = fields(&view);
    assert_eq!(found.len(), 5);
    for field in &found[..3] {
        assert_eq!(field["suggest"], 0, "{}", field["name"]);
    }
    let list = view["lists"][0].as_array().unwrap();
    assert_eq!((list.len(), &list[0]), (500, &json!("Tool 200")));
}

#[test]
fn nobody_gets_a_text_to_pick_that_does_not_fit_on_a_line() {
    // A column of long ones would also be too much for the page.
    let (long, fits) = ("é".repeat(101), "é".repeat(100));
    let tools = [
        ("Saw", None),
        ("Two\nlines", None),
        (&*long, None),
        (&*fits, None),
    ];
    let (_dir, mut session) = lent(LEND, &tools);
    let view = session.view("Ana", Role::Reviewer);
    assert_eq!(fields(&view)[0]["suggest"], json!([fits, "Saw"]));
}

#[test]
fn what_a_suggestion_needs_is_told() {
    for (old, new, wanted) in [
        (
            "suggest loans.tool",
            "suggest loans",
            "Name one column after it, as in `suggest tools.name`",
        ),
        (
            "suggest loans.tool",
            "suggest loans show tool",
            "Name one column after it",
        ),
        (
            "suggest loans.tool",
            "suggest loans.id",
            "Only a Text column has words to suggest.",
        ),
        (
            "suggest loans.tool",
            "lines 3 suggest loans.tool",
            "so leave out `lines`",
        ),
        (
            "suggest loans.tool",
            "suggest loans.tool file csv",
            "so leave out `file`",
        ),
        (
            "suggest loans.tool",
            "suggest loans.tool suggest loans.who",
            "Repeated suggest",
        ),
        (
            "suggest loans.tool",
            "sugest loans.tool",
            "Unknown word sugest. Did you mean `suggest`?",
        ),
        (
            "spark lend(tool: Text, who: Text?):\n    needs loans.write\n    loans.insert(tool: tool",
            "spark lend(tool: Int, who: Text?):\n    needs loans.write\n    loans.insert(tool: \"{tool}\"",
            "Only a Text can `suggest` what to type. Write `from` to pick a row",
        ),
        (
            "primary tone good",
            "primary if loan.back",
            "A button is always `primary` or never.",
        ),
        ("primary tone good", "primary primary", "Repeated primary"),
        // What `from` and a fixed list look like elsewhere.
        (
            "suggest loans.tool",
            "from loans show tool",
            "To pick from texts, write a column, as in `suggest tools.name`.",
        ),
        (
            "suggest loans.tool",
            "suggest from loans show tool",
            "Name a column of a table, as in `suggest tools.name`. A list that is always the same is an `enum`.",
        ),
        (
            "suggest loans.tool",
            "suggest [\"Saw\", \"Drill\"]",
            "A list that is always the same is an `enum`.",
        ),
        (
            "back\" primary tone good",
            "back\" tone primary",
            "Unknown tone primary. Put it after the label of a button, as in `button \"I took it\" primary -> take(id)`.",
        ),
        (
            "button \"Got it back\" primary",
            "button primary \"Got it back\"",
            "Unknown value primary. Put it after the label of a button",
        ),
        (
            "tone good",
            "tone loan.back ? good : normal",
            "Unknown tone loan. Write a condition after it, as in `tone danger if late > 0`.",
        ),
    ] {
        assert!(LEND.contains(old), "{old}");
        let error = compile(&LEND.replace(old, new)).unwrap_err();
        assert!(format!("{error:#}").contains(wanted), "{new}: {error:#}");
    }
}

#[test]
fn primary_on_a_form_changes_nothing() {
    let more = LEND.replace("form \"Lend it\" ->", "form \"Lend it\" primary ->");
    assert_ne!(more, LEND);
    let [one, two] = [LEND, &more].map(|source| compile(source).unwrap());
    let stored = |program| serde_json::to_string(program).unwrap();
    assert_eq!(stored(&one), stored(&two));
}

#[test]
fn the_button_that_matters_most_is_marked() {
    let tools = [("Saw", None), ("Drill", None)];
    let (_dir, mut session) = lent(LEND, &tools);
    let view = session.view("Ana", Role::Reviewer);
    assert_eq!(view["choices"][0]["primary"], true);
    assert_eq!(view["choices"][1].get("primary"), None);
    // Its place among the other words doesn't matter.
    let other = LEND.replace("primary tone good", "tone good primary");
    let [one, two] = [LEND, &other].map(|source| compile(source).unwrap());
    let stored = |program| serde_json::to_string(program).unwrap();
    assert!(stored(&one).contains(r#""primary":true"#));
    let body = |program| {
        stored(program)
            .split_once(r#""body""#)
            .unwrap()
            .1
            .to_owned()
    };
    assert_eq!(body(&one), body(&two));
}

// The stored form of a program is in its fingerprint.
#[test]
fn a_program_without_them_is_stored_as_before() {
    let source = LEND
        .replace(" primary", "")
        .replace(" suggest loans.tool", "")
        .replace(" suggest loans(back: false).who", "");
    let stored = serde_json::to_string(&compile(&source).unwrap()).unwrap();
    assert!(!stored.contains("primary") && !stored.contains("suggest"));
}

#[test]
fn a_bar_from_zero_says_of_how_much() {
    let bar = |from: i64, to: i64, of: i64, unit: &str| json!({"kind":"bar","text":"x","from":from,"to":to,"of":of,"unit":unit});
    let alone = |bar: Value| bar_text(&bar, std::slice::from_ref(&bar));
    assert_eq!(alone(bar(0, 88, 304, "")), "88 / 304");
    assert_eq!(alone(bar(0, 1200, 30400, "pages")), "1,200 / 30,400 pages");
    // Its own number already says it, or there is no whole to speak of.
    assert_eq!(alone(bar(0, 40, 100, "%")), "40 %");
    assert_eq!(alone(bar(0, 12, 20, "of 20")), "12 of 20");
    assert_eq!(alone(bar(0, 5, 0, "")), "5");
    let mut named = bar(0, 1200, 30400, "");
    for (name, wanted) in [
        ("1200 of 30400 pages", "1,200"),
        ("Pages, at most 30,400.", "1,200"),
        ("Pages of 304", "1,200 / 30,400"),
    ] {
        named["text"] = json!(name);
        assert_eq!(alone(named.clone()), wanted, "{name}");
    }
    // A part in the middle is as long as it is.
    assert_eq!(alone(bar(8, 1200, 3000, "ms")), "1,192 ms");
    let mut money = bar(0, 1250, 200000, "€");
    money["decimals"] = json!(2);
    assert_eq!(alone(money), "€ 12.50 / € 2,000.00");
    // With one whole they are a chart.
    let days = [bar(0, 3, 9, "l"), bar(0, 9, 9, "l")];
    assert_eq!(bar_text(&days[0], &days), "3 l");
    let goals = [
        bar(0, 3, 9, "l"),
        bar(0, 9, 12, "l"),
        json!({"kind":"text"}),
    ];
    assert_eq!(bar_text(&goals[0], &goals), "3 / 9 l");
}

// A session runs the drills of its program each time that it opens.
#[test]
fn a_drill_from_before_still_holds() {
    let drills = "\ndrill \"Before\":\n    expect not \"304\"\n    expect not \"24,992\"\n    expect \"88\"\n    expect \"24992\"\n";
    let (_dir, mut session) = lent(&format!("{LEND}{drills}"), &[]);
    assert_eq!(session.view("Ana", Role::Reviewer)["at"], 0);
}

#[test]
fn a_drill_finds_the_numbers_as_people_read_them() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("lend.shr");
    let drill = |line: &str| {
        let source = format!("{LEND}\ndrill \"Numbers\":\n    {line}\n");
        fs::write(&app, source).unwrap();
        frag(&["test", text(&app), "--json"]).0
    };
    for line in [
        "expect \"24,992\"",
        "expect \"24992\"",
        "expect \"Pages\" == 24992",
        "expect \"88 / 304\"",
        "expect \"Read\" == 88",
        "expect not \"25,000\"",
    ] {
        assert!(drill(line), "{line}");
    }
    assert!(!drill("expect not \"88 / 304\""));
}

#[test]
fn a_large_metric_is_grouped_without_the_page_of_an_app_too() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("lend.shr");
    let start = LEND.split("    form ").next().unwrap();
    let start = start.replace("    bar \"Read\" from 0 to 88 of 304\n", "");
    fs::write(&app, start).unwrap();
    let seed = json!({"loans":[{"id":1,"tool":"Saw","who":null,"back":false}]});
    fs::write(dir.path().join("lend.seed.json"), seed.to_string()).unwrap();
    let out = dir.path().join("lend.html");
    let (ok, report) = frag(&["--app", text(&app), "page", "--out", text(&out)]);
    assert!(ok, "{report}");
    let page = fs::read_to_string(&out).unwrap();
    assert!(page.contains("<strong>24,992</strong>"), "{page}");
    assert!(page.contains("class=\"button primary\" data-tone=\"good\""));
}
