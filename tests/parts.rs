//! Small things that the parts of a page can do, such as go on paper. The page,
//! an agent and a static page each show what they can of them.
mod support;

use serde_json::{Value, json};
use shrapnel::{
    language::compile,
    play::{Player, Request},
    runtime::{Clock, Projection, measured},
};
use std::{fs, path::Path};

const APP: &str = r#"app Lab

enum Mood { Calm, Cross }
table t { id: Int, name: Text, n: Int, due: Date?, mood: Mood?, next: Int? }

pub(web) spark drop(id: Int):
    needs t.write
    t.delete(id)

pub(web) spark plan(id: Int, due: Date, mood: Mood, n: Int):
    needs t.write
    t.update(id, due: due, mood: mood, n: n)
"#;

/// `|` starts a new line and `~` indents it.
fn source(body: &str) -> String {
    let body = body.replace(" | ", "\n").replace('~', "    ");
    let lines = body.lines().map(|line| format!("    {line}\n"));
    let body: String = lines.collect();
    format!("{APP}\npage \"T\":\n    needs t.read\n{body}")
}

fn seed() -> String {
    json!({"t":[
        {"id":1,"name":"Milk","n":0,"due":null,"mood":null,"next":2},
        {"id":2,"name":"Bread","n":3,"due":"2026-12-20","mood":"Cross","next":null},
    ]})
    .to_string()
}

fn player(body: &str) -> Result<Player, String> {
    let program = compile(&source(body)).map_err(|error| format!("{error:#}"))?;
    let rows = program.seed(&seed()).unwrap();
    let grants = program.grants();
    Player::new(program, rows, grants).map_err(|error| format!("{error:#}"))
}

fn now() -> Request {
    Request {
        clock: Some(Clock {
            now: "2026-12-24T09:00:00".into(),
            seed: 1,
        }),
        ..Default::default()
    }
}

fn shows(body: &str, channel: &str) -> Result<Projection, String> {
    player(body)?
        .play(now(), channel)
        .map(|frame| frame.projection)
        .map_err(|error| format!("{error:#}"))
}

/// The first file on this page.
fn saves(body: &str) -> Result<Value, String> {
    player(body)?
        .file(now(), 1)
        .map_err(|error| format!("{error:#}"))
}

fn elements(body: &str) -> Value {
    json!(shows(body, "web").unwrap().elements)
}

fn refused(body: &str, why: &str) {
    let error = shows(body, "web").unwrap_err();
    assert!(error.contains(why), "{body}\n{error}");
}

fn fixture(name: &str) -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pages");
    dir.join(name).to_str().unwrap().to_owned()
}

/// A file of HTML, or why there is none.
fn still(body: &str) -> Result<String, String> {
    let dir = tempfile::tempdir().unwrap();
    let [app, out] = ["app.shr", "out.html"].map(|name| dir.path().join(name));
    fs::write(&app, source(body)).unwrap();
    fs::write(dir.path().join("app.seed.json"), seed()).unwrap();
    let path = |file: &Path| file.to_str().unwrap().to_owned();
    let (ok, report) = support::frag(&["--app", &path(&app), "page", "--out", &path(&out)]);
    match ok {
        true => Ok(fs::read_to_string(out).unwrap()),
        false => Err(report.to_string()),
    }
}

#[test]
fn what_goes_on_paper_is_content_and_its_button_is_not() {
    let body = r#"print "Print the list": | ~heading "List" | ~for row in t by name: | ~~fact row.name "{row.n}" | ~~button "Gone" detail row.name -> drop(row.id)"#;
    let page = shows(body, "web").unwrap();
    assert_eq!(page.elements.len(), 1);
    let part = &page.elements[0];
    assert_eq!(part["kind"], "print");
    assert_eq!(part["text"], "Print the list");
    assert_eq!(part["children"].as_array().unwrap().len(), 5);
    assert_eq!(page.evidence(), ["List", "Bread · 3", "Milk · 0"]);
    // Pressing it is nobody's decision.
    let offered: Vec<_> = page.choices.iter().map(|choice| &choice.label).collect();
    assert_eq!(offered, ["Gone", "Gone"]);
    for channel in ["agent", "cli"] {
        assert_eq!(
            shows(body, channel).unwrap().evidence(),
            page.evidence(),
            "{channel}"
        );
    }

    refused(
        r#"print: | ~text "x""#,
        "as in `print \"Print the invoice\":`",
    );
    refused(r#"print "x""#, "Show a value with `text` or `fact`");
    refused(r#"print("x")"#, "Show a value with `text` or `fact`");
    refused(r#"print "": | ~text "x""#, "Empty name for print");
    refused(
        r#"print "x": | ~tab "y": | ~~text "z""#,
        "every `tab` in `tabs`",
    );
    // It is only a word at the start of a line on a page.
    assert_eq!(
        elements(r#"var print = 1 | print += 1 | text "{print}""#),
        json!([{"kind":"text","tone":"normal","text":"2"}])
    );
}

#[test]
fn a_static_page_leaves_printing_to_the_browser() {
    let html = still(r#"print "Print the list": | ~text "Milk & bread""#).unwrap();
    assert!(html.contains("Milk &amp; bread"), "{html}");
    assert!(!html.contains("Print the list"), "{html}");
}

#[test]
fn a_drill_sees_what_is_in_a_part_that_prints() {
    let (ok, report) = support::frag(&["test", &fixture("invoices.shr"), "--json"]);
    assert!(ok, "{report}");
    assert_eq!(report["passed"], 1, "{report}");
}

#[test]
fn a_text_for_the_clipboard_keeps_its_lines_and_tabs() {
    let body = r#"var list = "" | for row in t by id: | ~list += "{row.name}\t{row.n}\n" | copy "Copy for a spreadsheet" list | copy upper("all") "\"{len(list)}\"""#;
    let page = shows(body, "web").unwrap();
    assert_eq!(
        json!(page.elements),
        json!([
            {"kind":"copy","text":"Copy for a spreadsheet","value":"Milk\t0\nBread\t3\n"},
            {"kind":"copy","text":"ALL","value":"\"15\""},
        ])
    );
    // It is a button, and a drill or an agent reads its name.
    assert_eq!(page.evidence(), ["Copy for a spreadsheet", "ALL"]);
    assert!(page.choices.is_empty());
    assert_eq!(elements(r#"copy "Copy" """#)[0]["value"], "");

    let place = "as in `copy \"Copy the list\" list`";
    refused(r#"copy "Copy the list""#, place);
    refused(r#"copy "Copy the list": | ~text "x""#, place);
    refused(r#"copy "Copy the list" -> drop(1)"#, place);
    refused(r#"copy "Copy" ["a", "b"]"#, "Expected Text, got Vec<Text>");
    refused(r#"copy "" "x""#, "Empty name for copy");
    refused("copy(1)", "Expected Text, got Int");
    assert_eq!(
        elements(r#"var copy = "a" | copy += "b" | text copy"#)[0]["text"],
        "ab"
    );
}

#[test]
fn a_guess_at_paper_or_the_clipboard_gets_an_answer() {
    refused(
        r#"button "Copy" -> copy_to_clipboard("x")"#,
        "Unknown action copy_to_clipboard. Write `copy",
    );
    let save = "write `save \"Save the list\" as \"list.csv\":` with a `table` below it";
    refused(r#"button "Save" -> export()"#, save);
    for guess in [
        r#"download "x""#,
        "export csv",
        "to_csv(t)",
        r#"button "x" -> write_file("a.csv", "x")"#,
        r#"let x = to_csv(t)"#,
    ] {
        refused(guess, save);
    }
    refused(r#"button "Print" -> print()"#, "puts a part on paper");
    refused(r#"pdf "x""#, "gives paper or a PDF");
    refused(r#"button "x" -> other()"#, "Unknown action other");
}

#[test]
fn a_static_page_shows_the_text_that_it_cannot_copy() {
    let html = still(r#"copy "Copy <it>" "a\tb\n<c>""#).unwrap();
    let block = "<details class=\"copy\"><summary>Copy &lt;it&gt;</summary><pre>a\tb\n&lt;c&gt;</pre></details>";
    assert!(html.contains(block), "{html}");
}

#[test]
fn what_is_in_a_file_waits_until_somebody_asks() {
    let share = r#"save upper("all") as "list {len("ab")}.csv": | ~table "Name", "Share": | ~~for row in t by name: | ~~~row row.name, 12 / row.n"#;
    let page = shows(share, "web").unwrap();
    assert_eq!(
        json!(page.elements),
        json!([{"kind":"save","text":"ALL","file":"list 2.csv","number":1}])
    );
    assert!(page.choices.is_empty() && page.files[0].text.is_none());
    for channel in ["web", "agent", "cli"] {
        let page = shows(share, channel).unwrap();
        assert_eq!(page.evidence(), ["ALL \u{b7} list 2.csv"], "{channel}");
    }
    let error = saves(share).unwrap_err();
    assert!(error.contains("Division by zero"), "{error}");
    let fixed = saves(&share.replace("/ row.n", "/ (row.n + 1)")).unwrap();
    let text = "\u{feff}Name,Share\r\nBread,3\r\nMilk,12\r\n";
    assert_eq!(fixed, json!({"file":"list 2.csv","text":text}));

    // A name that some computer can't have doesn't stop the page.
    for (name, file) in [
        (r#""{"a/b: c"}.csv""#, "a b c.csv"),
        (r#""{"???"}.csv""#, "For Ana.csv"),
    ] {
        let body = format!(r#"save "For Ana" as {name}: | ~table "a": | ~~row "b""#);
        assert_eq!(elements(&body)[0]["file"], file);
    }
    // It is only a word at the start of a line on a page.
    assert_eq!(
        elements(r#"var save = 1 | save += 1 | text "{save}""#)[0]["text"],
        "2"
    );
}

#[test]
fn a_file_has_numbers_and_days_for_a_spreadsheet() {
    let body = |with: &str| {
        format!(
            r#"var all = 0 | for row in t: | ~all += row.n | save "Save" as "list.csv"{with}: | ~table "Name; or not", "Price", "All, together", "On": | ~~var line = 0 | ~~for row in t by name: | ~~~line += 1 | ~~~if row.n > 0: | ~~~~row "{{line}} {{row.name}}", decimal(row.n * 50000, 2), grouped(all * 1000), today() | ~~row "- \"x\"", decimal(-5, 1), "", "" | text decimal(125000, 2)"#
        )
    };
    let text = |with: &str| saves(&body(with)).unwrap()["text"].clone();
    assert_eq!(
        text(""),
        "\u{feff}\"Name; or not\",Price,\"All, together\",On\r\n1 Bread,1500.00,3000,2026-12-24\r\n\"'- \"\"x\"\"\",-0.5,,\r\n"
    );
    assert_eq!(
        text(r#" with ";""#),
        "\u{feff}\"Name; or not\";Price;All, together;On\r\n1 Bread;1500,00;3000;2026-12-24\r\n\"'- \"\"x\"\"\";-0,5;;\r\n"
    );
    // On the page a number is for people, also below a file.
    assert_eq!(elements(&body(""))[1]["text"], "1,250.00");
}

/// A page that takes out the commas itself, or writes an amount as they do in
/// Dutch, has functions for that. Between semicolons, they would take the cents
/// for thousands otherwise.
#[test]
fn an_amount_between_semicolons_keeps_its_cents() {
    let plain = r#"replace(decimal(-125000, 2), ",", "")"#;
    let dutch = r#"replace(replace(replace(decimal(125000, 2), ",", "_"), ".", ","), "_", ".")"#;
    let body = |with: &str| {
        format!(
            r#"save "Save" as "list.csv"{with}: | ~table "A", "B", "C": | ~~row {plain}, {dutch}, "€ {{decimal(125000, 2)}}" | ~~row "1.50", len(decimal(5, 2)), upper(decimal(5, 2))"#
        )
    };
    let text = |with: &str| saves(&body(with)).unwrap()["text"].clone();
    assert_eq!(
        text(r#" with ";""#),
        "\u{feff}A;B;C\r\n-1250,00;1250,00;€ 1250,00\r\n1.50;4;0,05\r\n"
    );
    assert_eq!(
        text(""),
        "\u{feff}A,B,C\r\n-1250.00,\"1250,00\",€ 1250.00\r\n1.50,4,0.05\r\n"
    );
}

#[test]
fn a_file_has_steps_of_its_own() {
    let long = |rounds: usize| {
        let body = format!(
            r#"save "Save" as "list.csv": | ~table "n": | ~~var n = 0 | ~~for i in 1 to {rounds}: | ~~~n += i | ~~row n"#
        );
        saves(&format!(
            "var m = 0 | for i in 1 to 120000: | ~m += i | {body}"
        ))
    };
    assert!(long(120000).is_ok());
    let error = long(300000).unwrap_err();
    assert!(error.contains("Instruction budget exhausted"), "{error}");
}

#[test]
fn a_save_that_is_not_one_table_in_a_csv_says_what_to_write() {
    let like = "as in `save \"Save the list\" as \"list.csv\":`";
    let table = r#"table "a": | ~~row "b""#;
    for (line, why) in [
        (r#"save "x""#, like),
        (r#"save "x": | ~text "y""#, like),
        (r#"save "x" as "list": | ~text "y""#, "`.csv` at the end"),
        (r#"save "x" as "a.xlsx": | ~text "y""#, "`.csv` at the end"),
        (
            r#"let n = "a.csv" | save "x" as n: | ~text "y""#,
            "between quotes",
        ),
        (r#"save "x" as "{"a"}": | ~text "y""#, "`.csv` at the end"),
        (
            r#"save "x" as "a/b.csv": | ~text "y""#,
            "can't have `/` in it",
        ),
        (
            r#"save "x" as "a.csv" with ",": | ~text "y""#,
            "only comes `\";\"`",
        ),
        (r#"save "x" as "a.csv""#, "put a `table` below it"),
        (r#"save "x" as "a.csv" "y""#, "put a `table` below it"),
        (r#"save "x" "y""#, like),
        (
            r#"save "x" as "a.csv" -> drop(1)"#,
            "put a `table` below it",
        ),
        (
            r#"save "x" as "a.csv": | ~text "y""#,
            "Put `text` above or below",
        ),
        (
            r#"save "x" as "a.csv": | ~let n = 1"#,
            "A file has one `table`",
        ),
        (
            r#"save "x" as "a.csv": | ~if 1 == 1: | ~~table "a": | ~~~row "b""#,
            "an `if` or a `for` inside of it",
        ),
        (
            r#"save "x" as "a.csv": | ~table "a": | ~~row "b" tone danger"#,
            "a file has no colors",
        ),
        (
            r#"save "x" as "a.csv": | ~table "a": | ~~row "b": | ~~~button "Gone" -> drop(1)"#,
            "nothing to press",
        ),
        (
            "save \"All\" as \"a.csv\": | ~row \"a\"",
            "Name the columns first, as in `table \"What\", \"Price\":`",
        ),
        (
            r#"save "x" as "a.csv": | ~table "a": | ~~button "Gone" -> drop(1)"#,
            "Put `button` above or below the `save`",
        ),
        (
            r#"var n = 0 | save "x" as "a.csv": | ~table "a": | ~~n += 1 | ~~row n"#,
            "it can't change n. Declare a `var` inside of it.",
        ),
        (
            r#"for row in t: | ~save "x" as "a.csv": | ~~table "a": | ~~~break"#,
            "break",
        ),
        (
            r#"table "a": | ~save "x" as "a.csv": | ~~table "b": | ~~~row "c""#,
            "end the `row` with `:`",
        ),
    ] {
        refused(line, why);
    }
    refused(
        &format!(r#"save "x" as "a.csv": | ~{table} | ~{table}"#),
        "another `save`",
    );
    refused(
        &format!(r#"save "" as "a.csv": | ~{table}"#),
        "Empty name for save",
    );
}

#[test]
fn a_static_page_has_the_whole_file_in_a_link() {
    let html = still(r#"save "For <Ana>" as "{"R&D"}.csv": | ~table "Name": | ~~for row in t by name: | ~~~row row.name"#).unwrap();
    let data = "77u/TmFtZQ0KQnJlYWQNCk1pbGsNCg==";
    let link = format!(
        r#"<a class="save" download="R&amp;D.csv" href="data:text/csv;charset=utf-8;base64,{data}">For &lt;Ana&gt;</a>"#
    );
    assert!(html.contains(&link), "{html}");
    let error = still(r#"save "x" as "a.csv": | ~table "a": | ~~row 1 / 0"#).unwrap_err();
    assert!(error.contains("Division by zero"), "{error}");
}

#[test]
fn a_drill_says_what_is_in_a_file() {
    let source = fs::read_to_string(fixture("payments.shr")).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("payments.shr");
    fs::copy(
        fixture("payments.seed.json"),
        dir.path().join("payments.seed.json"),
    )
    .unwrap();
    let (start, _) = source.split_once("drill ").unwrap();
    let run = |lines: &str| {
        let lines = lines.replace(" | ", "\n    ");
        fs::write(&app, format!("{start}drill \"One\":\n    {lines}\n")).unwrap();
        support::frag(&["test", app.to_str().unwrap(), "--json"])
    };
    let (ok, report) = support::frag(&["test", &fixture("payments.shr"), "--json"]);
    assert!(ok && report["passed"] == 1, "{report}");
    let all = r#"\"payments-2026.csv\", \"payments 3.csv\", \"Rent.csv\""#;
    let missing = r#"\"2026-01-03,BAKKER JANSEN,-4.39\""#;
    for (line, why) in [
        (r#"saves "payments-2025.csv""#, all),
        (r#"not saves "payments-2026.csv""#, "The page has a file"),
        (
            r#"saves "payments-2026.csv" with "2026-01-03,BAKKER JANSEN,4.39""#,
            missing,
        ),
        (
            r#"not saves "payments-2026.csv" with "2026-01-03,BAKKER JANSEN,-4.39""#,
            "has the line",
        ),
        // Else a mistake in the name would go by unseen.
        (
            r#"not saves "payment.csv" with "x""#,
            "The page has no file",
        ),
        ("saves payments", "Say which file"),
        (r#"saves "Rent.csv" with 4"#, "Give a whole line"),
    ] {
        let (ok, report) = run(&format!("expect {line}"));
        assert!(!ok && report.to_string().contains(why), "{line}: {report}");
    }
    let free = r#"human add(2026-04-01, "Free", 0) | expect saves "Free.csv""#;
    let (ok, report) = run(free);
    let report = report.to_string();
    assert!(!ok && report.contains("Free.csv can't be made"), "{report}");
    assert!(report.contains("Division by zero"), "{report}");
}

#[test]
fn a_tone_can_depend_on_the_rows() {
    let parts = [
        r#"text "x" {tone}"#,
        r#"badge "x" {tone}"#,
        r#"fact "x" "y" {tone}"#,
        r#"metric "x" 1 {tone}"#,
        r#"metric "x" 1 decimals 2 {tone}"#,
        r#"bar "x" from 0 to 1 of 2 unit "g" {tone}"#,
        r#"panel {tone}: | ~text "x""#,
        r#"link "x" external "https://example.com" {tone}"#,
    ];
    let shown = |part: &str, tone: &str| elements(&part.replace("{tone}", tone))[0].clone();
    for part in parts {
        let [plain, loud] = ["", "tone danger"].map(|tone| shown(part, tone));
        assert_eq!(loud["tone"], "danger", "{part}");
        for (condition, expected) in [
            ("t.count(n > 2) == 1", &loud),
            ("t.count(n > 3) > 0 or t.count() == 0", &plain),
        ] {
            let tone = format!("tone danger if {condition}");
            assert_eq!(&shown(part, &tone), expected, "{part} {tone}");
        }
        // What comes next is a statement of its own, also an `if`.
        let body = part.replace("{tone}", "tone good if 1 == 2");
        let all = elements(&format!("{body} | if 1 == 1: | ~text \"next\""));
        assert_eq!(all.as_array().unwrap().len(), 2, "{part}");
    }

    let tones = |body: &str| -> Vec<Value> {
        let choices = shows(body, "web").unwrap().choices;
        choices.iter().map(|c| json!(c)["tone"].clone()).collect()
    };
    let buttons = r#"for row in t: | ~button "Gone" tone danger if row.n == 0 detail row.name -> drop(row.id)"#;
    assert_eq!(tones(buttons), [json!("danger"), Value::Null]);
    let form = r#"form "Plan" confirm "Sure?" tone good if t.count() == 2 -> plan: | ~bind id = 1 | ~field due "Due" | ~field mood "Mood" | ~field n "N""#;
    assert_eq!(tones(form), ["good"]);
    // A date that may be missing is known after its check.
    let due = r#"for row in t: | ~fact row.name "x" tone danger if row.due != none and row.due < today()"#;
    assert_eq!(elements(due)[0]["tone"], "normal");
    assert_eq!(elements(due)[1]["tone"], "danger");

    refused(r#"text "x" tone if 1 == 1"#, "Say which tone first");
    refused(
        r#"text "x" tone danger if 1 == 1 else good"#,
        "A part has one tone",
    );
    refused(
        r#"text "x" tone danger if 1 == 1 tone good if 1 == 2"#,
        "A part has one tone",
    );
    refused(r#"text "x" tone danger if 1"#, "Expected Bool, got Int");
    refused(r#"text "x" tone red if 1 == 1"#, "Unknown tone red");
    refused(
        r#"button "x" tone danger if 1 == 1 tone good -> drop(1)"#,
        "A part has one tone",
    );
}

#[test]
fn a_number_says_what_it_counts() {
    let told = [
        (125_000, Some(2), "€", "€ 1,250.00"),
        (-1366, Some(2), "€", "-€ 13.66"),
        (1250, Some(2), "$", "$12.50"),
        (-5, Some(2), "US$", "-US$0.05"),
        (3000, None, "¥", "¥3,000"),
        (1250, Some(2), "EUR", "12.50 EUR"),
        (-1250, None, "kg", "-1,250 kg"),
        (100, None, "¢", "100 ¢"),
        (21, None, "%", "21 %"),
        (i64::MIN, None, "", "-9,223,372,036,854,775,808"),
    ];
    for (number, places, unit, text) in told {
        assert_eq!(measured(number, places, unit), text);
    }

    // Programs from before have neither, and look the same as they did.
    let part = |more: &str| elements(&format!("metric \"Worth\" 1250{more}"))[0].clone();
    let plain = json!({"kind":"metric","tone":"normal","text":"Worth","value":1250});
    assert_eq!(part(""), plain);
    assert_eq!(part(" unit \"\""), plain);
    let with = |more: Value| {
        let mut part = plain.clone();
        let more = more.as_object().unwrap().clone();
        part.as_object_mut().unwrap().extend(more);
        part
    };
    assert_eq!(part(" decimals 2"), with(json!({"decimals":2})));
    assert_eq!(part(" unit \"kg\""), with(json!({"unit":"kg"})));
    let euros = with(json!({"decimals":2,"unit":"€","tone":"danger"}));
    for more in [
        r#" decimals 2 unit "€" tone danger"#,
        r#" unit "€" decimals 2 tone danger if 1 > 0"#,
        r#" decimals 2 unit " {"€"}" tone danger"#,
    ] {
        assert_eq!(part(more), euros, "{more}");
    }

    // A word that a program already uses for something else.
    let body = "var unit = 1 | metric \"One\" 1 | unit = 2 | metric \"Two\" 2 | unit += 1 | metric \"Three\" unit";
    let names: Vec<_> = elements(body).as_array().unwrap().clone();
    assert_eq!(names.len(), 3);
    assert_eq!(names[2]["value"], 3);

    refused(r#"metric "x" 1 unit 2"#, "Expected Text");
    refused(r#"metric "x" 1 tone danger unit "€""#, "before `tone`");
    refused(r#"metric "x" 1 currency "EUR""#, "2 unit");
}

#[test]
fn an_agent_and_a_static_page_get_the_unit_as_well() {
    let body = r#"metric "Worth" 0 - 1250 decimals 2 unit "€" | metric "Bread" 3 unit "loaves" | bar "Used" from 0 to 1250 of 200000 decimals 2 unit "€" | bar "Time" from 8 to 1200 of 3000 unit "ms""#;
    let page = shows(body, "agent").unwrap();
    assert_eq!(
        page.evidence(),
        [
            "Used · € 0.00–€ 12.50 / € 2,000.00",
            "Time · 8–1200 / 3000 ms"
        ]
    );
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app.shr");
    fs::write(&app, source(body)).unwrap();
    fs::write(dir.path().join("app.seed.json"), seed()).unwrap();
    let app = app.to_str().unwrap();
    let (_, brief) = support::frag(&["--app", app, "play", "--agent", "--brief"]);
    assert_eq!(brief["units"], json!({"Bread":"loaves","Worth":"€"}));
    assert_eq!(brief["metrics"], json!({"Bread":3,"Worth":-1250}));

    let html =
        still(r#"metric "Worth" 0 - 1250 decimals 2 unit "€" | metric "Bread" 3000 unit "<b>""#)
            .unwrap();
    assert!(html.contains("-€ 12.50"), "{html}");
    assert!(html.contains("3,000 &lt;b&gt;"), "{html}");
}

// A goal of 1,000 stopped the page of somebody who saved 1,200 for it.
#[test]
fn a_bar_past_its_ends_keeps_its_real_numbers() {
    let body = r#"bar "Bike" from 0 to 120000 of 100000 decimals 2 unit "€" | bar "Trip" from 0 to 0 - 5000 of 50000 unit "g" | bar "Left" from 900 to 400 of 0 unit "ms""#;
    let page = shows(body, "agent").unwrap();
    assert_eq!(
        page.evidence(),
        [
            "Bike · € 0.00–€ 1,200.00 / € 1,000.00",
            "Trip · 0–-5000 / 50000 g",
            "Left · 900–400 / 0 ms"
        ]
    );
    let bar = &json!(page.elements)[0];
    assert_eq!((&bar["to"], &bar["of"]), (&json!(120000), &json!(100000)));
    let (ok, report) = support::frag(&["test", &fixture("goals.shr")]);
    assert!(ok, "{report}");
}

#[test]
fn a_field_starts_empty_when_its_default_is_none() {
    let form = |due: &str, next: &str| {
        let fields = format!(
            "field due \"Due\" default {due} | ~~field mood \"Mood\" default row.mood | ~~field n \"Next\" from t show name default {next}"
        );
        format!(
            "for row in t by id: | ~form \"Plan {{row.name}}\" -> plan: | ~~bind id = row.id | ~~{fields}"
        )
    };
    let fields = |body: &str| {
        let page = json!(shows(body, "web").unwrap().choices);
        let rows = page.as_array().unwrap().clone();
        let fields = rows
            .iter()
            .flat_map(|row| row["fields"].as_array().unwrap());
        fields
            .map(|field| {
                // It still has to be filled in.
                assert_eq!(field.get("optional"), None);
                field.get("default").cloned()
            })
            .collect::<Vec<_>>()
    };
    let bread = [json!("2026-12-20"), json!("Cross")].map(Some);
    assert_eq!(
        fields(&form("row.due", "row.next")),
        [&[None, None, Some(json!(2))], &bread[..], &[None]].concat()
    );
    assert_eq!(
        fields(&form("none", "none"))[..3],
        [None, None, None],
        "Milk"
    );
    refused(&form("\"soon\"", "1"), "Expected Date, got Text");
    refused(&form("1", "1"), "Expected Date, got Int");
}

#[test]
fn a_link_goes_where_its_row_says() {
    let links = |body: &str| -> Vec<Value> {
        let all = elements(body).as_array().unwrap().clone();
        all.into_iter().map(|node| node["href"].clone()).collect()
    };
    for (to, href) in [
        (
            r#""mailto:{row.name}@example.com?subject=Order #{row.n} of {row.due}""#,
            json!("mailto:Bread@example.com?subject=Order%20%233%20of%202026-12-20"),
        ),
        (
            r#""https://example.com/{row.name}/{row.n}?mood={row.mood}""#,
            json!("https://example.com/Bread/3?mood=Cross"),
        ),
        (
            r#""tel:+31 (0)6 1234 567{row.n}""#,
            json!("tel:+31612345673"),
        ),
        (
            r#""{site}?page={row.n}""#,
            json!("https://example.com/a?page=3"),
        ),
        ("site", json!("https://example.com/a")),
        ("row.name", Value::Null),
        (r#""mailto:{trim("")}?subject=Hi""#, Value::Null),
        (
            r#""mailto:help@example.com""#,
            json!("mailto:help@example.com"),
        ),
        (r#""tel:112""#, json!("tel:112")),
    ] {
        let body = format!(
            "for row in t where row.n == 3 and row.due != none and row.mood != none: | ~let site = \"example.com/a\" | ~link \"Go\" to {to} tone danger if row.n > 2"
        );
        assert_eq!(links(&body), [href], "{to}");
    }
    // One that always goes to the same place is what it was.
    let fixed = r##"link "x" external "https://example.com/help" | link "y" to "/safe" | link "z" to "#here""##;
    assert_eq!(links(fixed), ["https://example.com/help", "/safe", "#here"]);

    // Words without an address stay. An address without words is nothing to press.
    let body = r#"link "Mail" to "mailto:{trim(" ")}" | link " " to "tel:112" | text "End""#;
    let left = shows(body, "agent").unwrap();
    assert_eq!(left.evidence(), ["Mail", "End"]);
    assert_eq!(left.elements.len(), 2);

    for (to, why) in [
        (r#""javascript:alert(1)""#, "Start with `https://`"),
        (r#""http://example.com/{n}""#, "Start with `https://`"),
        (r#""file:///{n}""#, "Start with `https://`"),
        ("\"\"", "Start with `https://`"),
        (r#""mailto:""#, "It goes nowhere"),
        (r#""mailto:Anna""#, "It goes nowhere"),
        (r#""https://example.com/help""#, "Write `external`"),
        (r#""https://example.com/?q=1""#, "in a `let`"),
        ("n", "Expected Text, got Int"),
    ] {
        refused(&format!(r#"let n = 1 | link "Go" to {to}"#), why);
    }
    for (link, why) in [
        (
            r#"link "Go" external "https://example.com/{n}""#,
            "Write `to`",
        ),
        (
            r#"link "Go" external "https://example.com/?q=1""#,
            "in a `let`",
        ),
        (r#"a "Go" href "https://example.com""#, "Write `link "),
    ] {
        refused(link, why);
    }
}

#[test]
fn a_static_page_has_the_same_links() {
    let html = still(r#"let tea = "Tea & \"cake\"" | link "Write" to "mailto:a@example.com?subject={tea}&cc=b@example.com" | link "Nobody" to "mailto:{trim("")}""#).unwrap();
    let write = r#"href="mailto:a@example.com?subject=Tea%20%26%20%22cake%22&amp;cc=b@example.com">Write</a>"#;
    assert!(html.contains(write), "{html}");
    assert!(html.contains("Nobody</span>"), "{html}");
}

#[test]
fn a_draft_survives_when_its_button_turns_red() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("posts.shr");
    let app = r#"app Posts

table posts { id: Int, live: Bool }
table notes { id: Int }

pub(web) spark note():
    needs notes.write
    notes.insert()

pub(agent) draft publish(id: Int):
    needs posts.write
    posts.update(id, live: true)

page "Posts":
    needs posts.read, notes.read
    metric "Live" posts.count(live: true)
    button "Publish" tone danger if notes.count() > 0 -> publish(1)
    button "Note" -> note()

drill "Publish":
    agent publish(1)
    human note()
    expect pending
    approve
    expect "Live" == 1
"#;
    fs::write(&file, app).unwrap();
    let rows = r#"{"posts":[{"id":1,"live":false}]}"#;
    fs::write(dir.path().join("posts.seed.json"), rows).unwrap();
    let (ok, report) = support::frag(&["test", file.to_str().unwrap(), "--json"]);
    assert!(ok, "{report}");
}

#[test]
fn between_braces_an_if_with_a_block_is_still_the_next_statement() {
    let app = |body: &str| {
        format!("workspace Lab {{ table t {{ id: Int }}\nscreen \"T\" needs t.read {{ {body} }} }}")
    };
    let shown = |body: &str| {
        let program = compile(&app(body)).unwrap_or_else(|error| panic!("{body}\n{error:#}"));
        let grants = program.grants();
        let rows = program.seed("{}").unwrap();
        let player = Player::new(program, rows, grants).unwrap();
        let frame = player.play(Request::default(), "web").unwrap();
        let tone = |part: &Value| (part["text"].clone(), part["tone"].clone());
        let parts: Vec<_> = frame.projection.elements.iter().map(tone).collect();
        json!(parts)
    };
    for old in [
        r#"text "a" tone danger if t.count() == 0 { text "b" }"#,
        r#"text "a" tone danger if t.count() == 1 { text "c" } else { text "b" }"#,
        "text \"a\" tone danger if t.count() == 0\n{ text \"b\" }",
        "text \"a\" tone danger if t.count() == 0 and\n1 == 1 { text \"b\" }",
    ] {
        assert_eq!(shown(old), json!([["a", "danger"], ["b", "normal"]]));
    }
    let new = r#"text "a" tone danger if t.count() == 0 text "b" tone good if t.count() == 1"#;
    assert_eq!(shown(new), json!([["a", "danger"], ["b", "normal"]]));
    let group = r#"panel tone danger if t.count() == 0 { text "a" }"#;
    assert_eq!(shown(group), json!([[null, "danger"]]));

    // Going back to read it again leaves no second trace of the table.
    let dir = tempfile::tempdir().unwrap();
    let found = |body: &str| {
        let file = dir.path().join("app.shr");
        fs::write(&file, app(body)).unwrap();
        let (ok, report) =
            support::frag(&["query", file.to_str().unwrap(), "--reads", "t", "--json"]);
        assert!(ok, "{report}");
        report.to_string().matches("\"column\"").count()
    };
    let apart = r#"text "a" if t.count() == 0 { text "b" }"#;
    let close = r#"text "a" tone danger if t.count() == 0 { text "b" }"#;
    assert!(found(apart) > 0);
    assert_eq!(found(close), found(apart));
}
