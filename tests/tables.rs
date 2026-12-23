//! A `table` with named columns: what the compiler makes of it, what the page
//! holds, and what people, drills and other commands read in it.
mod support;

use serde_json::json;
use shrapnel::{
    language::compile,
    play::{Player, Request},
    runtime::Projection,
};
use std::fs;
use support::*;

const APP: &str = r#"app Desk

enum Kind { Work, Travel }
struct Pair { a: Int, b: Int }
table lines { id: Int, what: Text, hours: Int, price: Int, note: Text?, due: Date? }

pub(web) spark remove(line: Int):
    needs lines.write
    lines.delete(line)

pub(web) spark change(line: Int, hours: Int):
    needs lines.write
    require hours > 0 else "Write how many hours."
    lines.update(line, hours: hours)

component Remove(id: Int):
    button "Remove" detail "{id}" -> remove(id)

component Line(id: Int):
    needs lines.read
    let line = lines.get(id)
    row line.what, line.hours, decimal(line.hours * line.price, 2):
        Remove(line.id)
        details "Change":
            form "Save" detail line.what -> change:
                bind line = line.id
                field hours "Hours" default line.hours

component Words(id: Int):
    text "{id}"
"#;

const SEED: &str = r#"{"lines":[
    {"id":1,"what":"Design","hours":3,"price":8000,"note":null,"due":null},
    {"id":2,"what":"Bicycles","hours":10,"price":12500,"note":"Two of them","due":"2026-12-20"}]}"#;

/// `|` starts a new line and `~` indents it. What stands before ` ## ` comes
/// above the page.
fn source(body: &str) -> String {
    let (above, body) = body.split_once(" ## ").unwrap_or(("", body));
    let lines = |text: &str| text.replace(" | ", "\n").replace('~', "    ");
    let body: String = lines(body).lines().map(|s| format!("    {s}\n")).collect();
    let above = lines(above);
    format!("{APP}\n{above}\n\npage \"Desk\":\n    needs lines.read\n{body}")
}

fn shows(body: &str) -> Result<Projection, String> {
    let program = compile(&source(body)).map_err(|error| format!("{error:#}"))?;
    let rows = program.seed(SEED).unwrap();
    let grants = program.grants();
    Player::new(program, rows, grants)
        .and_then(|player| player.play(Request::default(), "web"))
        .map(|frame| frame.projection)
        .map_err(|error| format!("{error:#}"))
}

fn refused(body: &str, why: &str) {
    let error = shows(body).unwrap_err();
    assert!(error.contains(why), "{body}\n{error}");
}

#[test]
fn a_table_holds_names_and_rows_with_a_value_for_each() {
    let page = shows(
        "table \"What\", \"Hours\", \"\", \"Amount\": | ~var total = 0 | ~for line in lines: | ~~total += line.hours * line.price | ~~row line.what, line.hours, line.note ?? \"\", decimal(line.hours * line.price, 2) tone muted if line.hours < 5 | ~row \"Together\", \"\", \"\", \"€ {decimal(total, 2)}\" tone accent",
    );
    assert_eq!(
        json!(page.unwrap().elements),
        json!([{"kind":"table","columns":["What","Hours","","Amount"],"right":[1,3],"children":[
            {"kind":"row","tone":"muted","cells":["Design","3","","240.00"]},
            {"kind":"row","tone":"normal","cells":["Bicycles","10","Two of them","1,250.00"]},
            {"kind":"row","tone":"accent","cells":["Together","","","€ 1,490.00"]}]}])
    );
    // Nothing is at the right here, and nothing can be done with this row.
    let page = shows("table \"What\": | ~row \"Design\"").unwrap();
    assert_eq!(
        json!(page.elements),
        json!([{"kind":"table","columns":["What"],"children":[
            {"kind":"row","tone":"normal","cells":["Design"]}]}])
    );
    // Only the names would be left.
    let page = shows(
        "table \"What\": | ~for line in lines where line.hours > 99: | ~~row line.what | text \"Nothing yet\"",
    );
    assert_eq!(page.unwrap().elements.len(), 1);
}

#[test]
fn a_value_is_what_fits_between_the_braces_of_a_text() {
    let one = |value: &str| {
        let page = shows(&format!("table \"A\": | ~row {value}")).unwrap();
        page.elements[0]["children"][0]["cells"][0].clone()
    };
    for (value, text) in [
        ("3 * 4", "12"),
        ("true", "true"),
        ("Kind.Travel", "Travel"),
        ("(Pair { a: 4, b: 5 }.b)", "5"),
        ("2026-12-31", "2026-12-31"),
        ("2026-12-31T09:30", "2026-12-31 09:30"),
        ("\"{1 + 1} days\"", "2 days"),
        ("(1 + 2) * 3", "9"),
        ("max(1, 2)", "2"),
        ("[4, 5][0]", "4"),
        ("join([\"a\", \"b\"], \", \")", "a, b"),
        ("lines.count()", "2"),
        ("raw \"{1}\"", "{1}"),
    ] {
        assert_eq!(one(value), text, "{value}");
    }
    let shown = "table \"A\", \"B\": | ~for line in lines: | ~~if line.due != none: | ~~~row line.due, line.note ?? \"-\"";
    let page = shows(shown).unwrap();
    assert_eq!(
        page.elements[0]["children"][0]["cells"],
        json!(["2026-12-20", "Two of them"])
    );

    let first = "table \"A\": | ~for line in lines: | ~~row ";
    for (value, why) in [
        ("line.note", "line.note can be none. Check it first"),
        ("line.note", "`line.note ?? \"\"`"),
        ("none", "Write `\"\"` for an empty place"),
        ("[1]", "Make a text of a list with `join(names, \", \")`"),
        ("Pair { a: 1, b: 2 }", "Pair has no short form"),
        ("line.nope", "line has no column nope"),
    ] {
        refused(&format!("{first}{value}"), why);
    }
}

#[test]
fn the_buttons_of_a_row_need_no_column() {
    refused(
        "table \"What\", \"Hours\", \"\": | ~row \"a\", 1",
        "This `row` has 2 values, and the table has 3 columns. Buttons and `details` of a row need no column, so leave the `\"\"` out of the names.",
    );
    // This one lacks a value as well.
    refused(
        "table \"What\", \"Hours\", \"\": | ~row \"a\"",
        "Missing: Hours, `\"\"`.",
    );
}

#[test]
fn each_row_has_a_value_for_every_column() {
    let table = "table \"What\", \"Hours\", \"Price\": | ~";
    for (row, why) in [
        (
            "row \"a\", 1",
            "This `row` has 2 values, and the table has 3 columns. Missing: Price. They go in this order: What, Hours, Price. Write `\"\"` for an empty place.",
        ),
        ("row \"a\"", "Missing: Hours, Price."),
        (
            "row \"a\", 1, 2, 3",
            "This `row` has 4 values, and the table has 3 columns: What, Hours, Price",
        ),
        ("Remove(1)", "For a `Remove` in one, end the `row` with `:`"),
        ("Words(1)", "Put `Words` above or below the table"),
        (
            "row \"a\" 1, 2",
            "Put a comma between the values of a `row`",
        ),
        (
            "row \"a\", 1, 2, tone muted",
            "Leave out the comma before `tone`",
        ),
        (
            "row(\"a\", 1, 2)",
            "Leave out the brackets around the values",
        ),
        ("row \"a\", 1, 2 tone pink", "Unknown tone pink"),
        (
            "row: | ~~text \"a\"",
            "Give this `row` a value for each column: What, Hours, Price.",
        ),
        (
            "text \"a\"",
            "Only a `row` with a value for each column goes in a `table`",
        ),
        (
            "panel: | ~~row \"a\", 1, 2",
            "Put `panel` above or below the table",
        ),
        (
            "button \"Remove\" -> remove(1)",
            "For a `button` in one, end the `row` with `:` and indent the `button` below it.",
        ),
        ("\"a\", 1, 2", "Begin this line with `row`"),
        (
            "for line in lines: | ~~line.what, line.hours, 1",
            "Begin this line with `row`",
        ),
        ("decimal(5, 2), 1, 2", "Begin this line with `row`"),
        (
            "row \"a\", 1, button \"Remove\" -> remove(1)",
            "End the `row` with `:` and indent the `button` below it.",
        ),
        ("row \"a\", 1, metric \"b\" 2", "Write only what it shows."),
        ("row \"a\", 1, 2 -> remove(1)", "A `row` is no button."),
        ("row \"a\", 1, 2 if 1 == 1", "Put `if …:` on the line above"),
        (
            "row \"a\", 1, 200 decimals 2",
            "A value is the text that people see, as in `\"€ {decimal(line.price, 2)}\"`.",
        ),
        ("row \"a\", 1, 2: text \"b\"", "Start a new line after `:`"),
        ("td \"a\"", "Write `table \"What\", \"Price\":`"),
    ] {
        refused(&format!("{table}{row}"), why);
    }
    refused(
        "table \"What\", \"\", \"{1 + 1}\": | ~row \"a\"",
        "Missing: `\"\"`, {1 + 1}.",
    );
    refused(
        "table \"What\": | ~Line(1)",
        "Each row of Line has 3 values",
    );
}

#[test]
fn a_mistake_in_the_first_line_says_how_to_write_it() {
    for (line, why) in [
        (
            "table: | ~row \"a\"",
            "Name the columns, as in `table \"What\", \"Price\":`",
        ),
        (
            "table lines: | ~row \"a\"",
            "Then go through the rows with `for found in lines:`",
        ),
        (
            "table line in lines: | ~row \"a\"",
            "with `for line in lines:`",
        ),
        (
            "table What, Hours: | ~row \"a\", 1",
            "between double quotes",
        ),
        ("table line in", "Did you mean `lines`?"),
        (
            "table ->",
            "Near `->`: In Desk: Something is missing before the arrow",
        ),
        (
            "table \"What\" \"Hours\": | ~row \"a\", 1",
            "Put a comma between the names",
        ),
        (
            "table(\"What\", \"Hours\"): | ~row \"a\", 1",
            "Leave out the brackets around the names",
        ),
        (
            "table \"What\" tone muted: | ~row \"a\"",
            "A `table` has no tone",
        ),
        (
            "table \"What\", 3: | ~row \"a\", 1",
            "Expected Text, got Int",
        ),
        ("table \"What\"", "End this line with `:`"),
        (
            "table \"What\" align right: | ~row \"a\"",
            "one with only numbers stands at the right",
        ),
        (
            "columns \"What\": | ~row \"a\"",
            "Write `table \"What\", \"Price\":`",
        ),
        ("th \"What\"", "Write `table \"What\", \"Price\":`"),
        (
            "grid \"What\", \"Price\": | ~row \"a\", 1",
            "For columns with names, write `table",
        ),
        ("list: | ~text \"a\"", "with a `row` in a `table`"),
        (
            "row \"a\", 1",
            "A `row` with values goes in a `table` that names them",
        ),
        (
            "panel: | ~row \"a\"",
            "A `row:` without values puts parts next to each other",
        ),
        ("Line(1)", "Line gives rows, so it goes in a `table`"),
        (
            "tabs: | ~table \"What\": | ~~row \"a\"",
            "under a `tab \"Name\"`",
        ),
    ] {
        refused(line, why);
    }
}

#[test]
fn a_component_can_give_rows_or_what_stands_at_the_end_of_one() {
    let page =
        shows("table \"What\", \"Hours\", \"Amount\": | ~for line in lines: | ~~Line(line.id)");
    let page = page.unwrap();
    let row = &page.elements[0]["children"][1];
    assert_eq!(row["cells"], json!(["Bicycles", "10", "1,250.00"]));
    assert_eq!(
        row["children"],
        json!([{"kind":"button","index":2},{"kind":"details","text":"Change","children":[{"kind":"form","index":3}]}])
    );
    assert_eq!(page.choices.len(), 4);
    // Rows by way of two of them, and only in some cases.
    let through = "component Deep(id: Int): | ~needs lines.read | ~if id > 1: | ~~Line(id) | ~row \"More\", id, \"\" ## ";
    let page = shows(&format!(
        "{through}table \"a\", \"b\", \"c\": | ~Deep(1) | ~Deep(2)"
    ));
    let rows = &page.unwrap().elements[0]["children"];
    let first: Vec<_> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|row| &row["cells"][0])
        .collect();
    assert_eq!(first, ["More", "Bicycles", "More"]);
    refused(&format!("{through}Deep(1)"), "Deep gives rows");
    refused(
        &format!("{through}table \"a\": | ~Deep(1)"),
        "Each row of Deep has 3 values",
    );

    let component = "component Odd(id: Int): | ~";
    for (body, why) in [
        (
            "row \"a\", 1 | ~row \"b\"",
            "This `row` has 1 value, and the one above has 2",
        ),
        (
            "row \"a\" | ~Line(id)",
            "Each row of Line has 3 values, and the one above has 1",
        ),
        (
            "row \"a\" | ~text \"b\"",
            "either rows for a `table` or other parts",
        ),
        (
            "Remove(id) | ~row \"a\"",
            "either rows for a `table` or other parts",
        ),
        ("panel: | ~~row \"a\"", "goes in a `table`"),
    ] {
        refused(&format!("{component}{body} ## Odd(1)"), why);
    }
    let end = "table \"a\": | ~row \"b\": | ~~";
    for part in [
        "text \"c\"",
        "Words(1)",
        "row \"c\"",
        "Line(1)",
        "form \"Save\" -> change: | ~~~field line \"Line\" | ~~~field hours \"Hours\"",
    ] {
        refused(
            &format!("{end}{part}"),
            "At the end of a `row` only go buttons, `details`, `copy`, `save` and links.",
        );
    }
    // What somebody opens has room for anything, also for a table.
    let page = shows(&format!(
        "{end}if 1 == 1: | ~~~Remove(1) | ~~copy \"Copy\" \"b\" | ~~link \"Open\" to \"https://example.com/{{1}}\" | ~~details \"More\": | ~~~text \"c\" | ~~~table \"d\": | ~~~~row \"e\""
    ));
    let tools = &page.unwrap().elements[0]["children"][0]["children"];
    let kinds: Vec<_> = tools
        .as_array()
        .unwrap()
        .iter()
        .map(|part| part["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["button", "copy", "link", "details"]);
    assert_eq!(tools[3]["children"][1]["kind"], "table");
}

#[test]
fn a_row_without_values_is_still_a_group() {
    let page = shows(
        "row tone muted: | ~text \"a\" | ~button \"Remove\" -> remove(1) | row: | ~text \"b\"",
    );
    assert_eq!(
        json!(page.unwrap().elements),
        json!([
            {"kind":"row","tone":"muted","children":[
                {"kind":"text","text":"a","tone":"normal"},{"kind":"button","index":0}]},
            {"kind":"row","tone":"normal","children":[{"kind":"text","text":"b","tone":"normal"}]}])
    );
    // A name can be any word, and so can a value.
    let names = "let tone = \"x\" | let row = 1 | let table = \"t\" | table table, \"{row}\": | ~row tone, row | ~row tone, row tone muted";
    let rows = &shows(names).unwrap().elements[0]["children"];
    assert_eq!(rows[0]["cells"], json!(["x", "1"]));
    assert_eq!(rows[1]["tone"], "muted");
    // The other way to write a program has the same parts.
    let braces = r#"workspace Old {
  screen "Old" {
    table "A", "B" { row 1, 2 row 3, 4 tone muted { link "Go" to "/go" } row 5, 6 }
    row { text "b" }
  }
}"#;
    let page = Player::new(
        compile(braces).unwrap(),
        Default::default(),
        Default::default(),
    );
    let page = page.unwrap().play(Request::default(), "web").unwrap();
    let rows = page.projection.elements[0]["children"].as_array().unwrap();
    let cells: Vec<_> = rows
        .iter()
        .map(|row| row["cells"][1].as_str().unwrap())
        .collect();
    assert_eq!(cells, ["2", "4", "6"]);
    assert_eq!(rows[1]["children"][0]["kind"], "link");
}

/// An app on disk with this page, and its rows.
fn app(dir: &std::path::Path, name: &str, body: &str) -> std::path::PathBuf {
    let file = dir.join(format!("{name}.shr"));
    fs::write(&file, source(body)).unwrap();
    fs::write(dir.join(format!("{name}.seed.json")), SEED).unwrap();
    file
}

const PAGE: &str = "table \"What\", \"Hours\", \"Amount\": | ~for line in lines: | ~~Line(line.id) | ~row \"Together\", lines.sum(hours), \"\" tone accent";

#[test]
fn drills_agents_and_the_terminal_read_a_table() {
    let dir = tempfile::tempdir().unwrap();
    let drill = |steps: &str| {
        let body = format!("drill \"Reads\": | ~{steps} ## {PAGE}");
        frag(&["test", text(&app(dir.path(), "drill", &body))])
    };
    let good = "expect \"1,250.00\" | ~expect \"Hours\" | ~expect \"Together\" == \"13\" | ~expect \"Bicycles\" == \"10\" | ~expect \"Hours\" == \"3\" | ~expect \"Hours\" == \"13\" | ~human change(2, 4) | ~expect \"Together\" == \"7\" | ~expect \"500.00\" | ~human remove(1) | ~expect not \"Design\" | ~expect remove(2)";
    let (ok, report) = drill(good);
    assert!(ok, "{report}");
    for (step, why) in [
        ("expect \"1,250.01\"", "Closest are \\\"1,250.00\\\" (row)"),
        (
            "expect not \"Amount\"",
            "The page says \\\"Amount\\\" (column)",
        ),
        (
            "expect \"Together\" == \"12\"",
            "Expected Together == \\\"12\\\", got \\\"13\\\"",
        ),
        (
            "expect \"Bicycles\" == \"12\"",
            "got \\\"10\\\" and \\\"1,250.00\\\"",
        ),
        (
            "expect \"Bicycle\" == \"10\"",
            "The page has no fact \\\"Bicycle\\\". Columns are \\\"What\\\", \\\"Hours\\\" and \\\"Amount\\\". Rows begin with \\\"Design\\\", \\\"Bicycles\\\" and \\\"Together\\\".",
        ),
        (
            "expect \"Hours\" == \"14\"",
            "Expected Hours == \\\"14\\\", got \\\"3\\\", \\\"10\\\" and \\\"13\\\"",
        ),
    ] {
        let (ok, report) = drill(step);
        assert!(!ok && report.to_string().contains(why), "{step}\n{report}");
    }

    let file = app(dir.path(), "desk", PAGE);
    let (_, view) = frag(&["--app", text(&file), "play", "--brief"]);
    assert_eq!(
        view["evidence"],
        json!([
            "What | Hours | Amount",
            "Design | 3 | 240.00",
            "Change",
            "Bicycles | 10 | 1,250.00",
            "Change",
            "Together | 13 | "
        ])
    );
    let (_, checked) = frag(&["--app", text(&file), "check", "--json"]);
    let page = shows(PAGE).unwrap();
    let least = json!(page.elements).to_string().len() as u64;
    assert!(
        checked["page"]["bytes"].as_u64().unwrap() > least,
        "{checked}"
    );
}

#[test]
fn a_change_in_a_row_is_found_on_its_own_line() {
    let dir = tempfile::tempdir().unwrap();
    let old = app(dir.path(), "old", PAGE);
    let saved = dir.path().join("live.sqlite");
    let mut desk = Desk::new(&saved, &old, "2026-12-18T09:00:00");
    desk.does("Remove/1", json!({}));
    drop(desk);

    // Nobody ever had more than 99 hours.
    let more = PAGE.replace("~~Line(line.id)", "~~Line(line.id) | ~~if line.hours > 99: | ~~~row \"A lot\", line.hours, \"\" | ~~if line.hours > 2: | ~~~row \"Some\", line.hours, \"\":  | ~~~~details \"Why\": | ~~~~~text \"b\"");
    let new = app(dir.path(), "new", &more);
    let (_, report) = frag(&["--app", text(&new), "upgrade", text(&saved)]);
    let gaps = report["untested"].as_array().unwrap();
    let code: Vec<_> = gaps
        .iter()
        .map(|gap| gap["code"].as_str().unwrap())
        .collect();
    assert_eq!(
        code,
        ["if line.hours > 99:", "if line.hours > 2:"],
        "{report}"
    );
    assert_eq!(gaps[0]["seen"], "always false");
    assert_eq!(gaps[1]["seen"], "always true");

    // What somebody can do there is found too, with its mistakes.
    let careless = source(PAGE).replace(
        "require hours > 0 else \"Write how many hours.\"",
        "let each = 100 / hours",
    );
    fs::write(&new, careless).unwrap();
    let (ok, report) = frag(&["--app", text(&new), "hunt"]);
    assert!(
        !ok && report["mistakes"][0]["error"] == "Division by zero",
        "{report}"
    );
}

#[test]
fn a_static_page_has_the_same_table() {
    let dir = tempfile::tempdir().unwrap();
    let still = |body: &str| {
        let (file, out) = (app(dir.path(), "still", body), dir.path().join("out.html"));
        let (ok, report) = frag(&["--app", text(&file), "page", "--out", text(&out)]);
        assert!(ok, "{report}");
        fs::read_to_string(out).unwrap()
    };
    let page = still(
        "table \"What\", \"Price\": | ~row \"<b>\", \"€ 4.00\" | ~row \"Tea\", \"\" tone accent: | ~~details \"More\": | ~~~text \"Ceylon\" | ~~link \"Order\" to \"/order\"",
    );
    for part in [
        ".table{",
        "<th class=\"about whole\" scope=\"col\" role=\"columnheader\">What</th><th class=\"number sum whole\" scope=\"col\" role=\"columnheader\">Price</th>",
        "<td class=\"about whole\" data-name=\"What\" role=\"cell\">&lt;b&gt;</td><td class=\"number sum whole\" data-name=\"Price\" role=\"cell\">€ 4.00</td>",
        "<tr class=\"accent\" data-tone=\"accent\" role=\"row\">",
        "href=\"/order\">Order</a></div></td></tr><tr class=\"more\" role=\"row\"><td colspan=\"3\" role=\"cell\"><details",
        "<p class=\"text\" data-tone=\"normal\">Ceylon</p>",
    ] {
        assert!(
            page.replace(".table {", ".table{").contains(part),
            "{part}\n{page}"
        );
    }
    // Other pages stay as light as they were.
    let page = still("text \"Hi\"");
    assert!(!page.contains("table"), "{page}");
}

#[test]
fn a_customer_can_have_other_columns() {
    let dir = tempfile::tempdir().unwrap();
    let base = format!(
        "open fn head() -> Text: | ~return \"Hours\" ## {}",
        PAGE.replace("\"Hours\"", "head()")
    );
    app(dir.path(), "desk", &base);
    let own = dir.path().join("northwind.shr");
    let theirs = "tenant Northwind of desk\n\nfn head() -> Text:\n    return \"Time\"\n";
    fs::write(&own, theirs).unwrap();
    let (_, view) = frag(&["--app", text(&own), "play", "--brief"]);
    assert_eq!(view["evidence"][0], "What | Time | Amount", "{view}");
}
