//! `break` and `continue`.
mod support;

use serde_json::{Value, json};
use shrapnel::language::compile;
use std::fs;
use support::{Desk, frag, says, text};

const TRIPS: &str = r#"app Trips

table stops { id: Int, place: Text, on: Date?, full: Bool = false }
table log { id: Int, place: Text }

fn first_free(from: Int) -> Int:
    needs stops.read
    for stop in stops where stop.id >= from:
        if stop.full:
            continue
        return stop.id
    return 0

fn until(last: Int) -> Text:
    var all = ""
    for a in 1 to 9:
        for b in [1, 2, 3]:
            if b == a:
                break
            all += "{a}{b} "
        if a == last:
            break
    return trim(all)

fn dated() -> Int:
    needs stops.read
    var days = 0
    for stop in stops by id desc:
        if stop.on == none:
            continue
        days += day(stop.on)
    return days

fn copy(most: Int) -> Int:
    needs stops.read, stops.write, log.write
    var count = 0
    for stop in stops:
        if count == most:
            break
        else:
            log.insert(place: stop.place)
        stops.update(stop.id, full: true)
        count += 1
    return count

component Few(most: Int):
    needs stops.read
    var count = 0
    for stop in stops:
        panel:
            count += 1
            text "{count}"
            if count > most:
                break
            text stop.place
    text "after"

pub(web) spark note(most: Int):
    needs stops.read, stops.write, log.write
    let count = copy(most)
    say "{count} of {stops.count()}, {stops.count(full: true)} full"

page "Trips":
    needs stops.read, log.read
    text "{first_free(1)} {first_free(3)} {dated()}"
    text until(3)
    for word in ["a", "b"]:
        audience web:
            if word == "a":
                continue
        Few(1)
    form "Note" -> note:
        field most "How many"
    for entry in log limit 3:
        text "log {entry.place}"
"#;

fn seed() -> Value {
    json!({"stops":[
        {"id":1,"place":"Ghent","on":"2026-03-02","full":true},
        {"id":2,"place":"Lille","on":null},
        {"id":3,"place":"Reims","on":"2026-03-05"},
    ]})
}

#[test]
fn a_loop_can_end_early_or_skip_a_round() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("trips.shr");
    fs::write(&app, TRIPS).unwrap();
    fs::write(app.with_extension("seed.json"), seed().to_string()).unwrap();
    let mut desk = Desk::new(
        &dir.path().join("trips.sqlite"),
        &app,
        "2026-03-01T09:00:00",
    );
    let shown = says(&desk.view());
    let few = ["1", "Ghent", "2", "after"];
    assert_eq!(shown[..2], ["2 3 7", "21 31 32"]);
    assert_eq!(shown[2..], few);

    let reply = desk.does("Note", json!({"most":2}));
    assert_eq!(reply["said"], json!(["2 of 3, 2 full"]));
    let shown = says(&desk.view());
    assert_eq!(shown[6..], ["log Ghent", "log Lille"]);
    desk.verify();
}

#[test]
fn each_is_a_statement_of_its_own() {
    let program = json!(compile(TRIPS).unwrap());
    let body = &program["functions"]["first_free"]["body"][0]["Each"]["body"];
    assert_eq!(body[0]["If"][1], json!(["Continue"]));
    let nested = &program["functions"]["until"]["body"][1]["For"][2];
    assert_eq!(nested[1]["If"][1], json!(["Break"]));
}

#[test]
fn lines_after_one_keep_their_place() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("trips.shr");
    let broken = TRIPS.replace("text \"after\"", "text \"{1 / (count - count)}\"");
    fs::write(&app, &broken).unwrap();
    fs::write(app.with_extension("seed.json"), seed().to_string()).unwrap();
    let (ok, report) = frag(&["--app", text(&app), "check", "--json"]);
    let line = broken
        .lines()
        .position(|line| line.contains("1 / ("))
        .unwrap()
        + 1;
    let place = format!("trips.shr:{line}:5");
    assert!(
        !ok && report["error"].as_str().unwrap().contains(&place),
        "{report}"
    );
}

#[test]
fn they_belong_at_the_end_of_an_if_in_a_loop() {
    let app = |body: &str| format!("app T\n\ntable t {{ id: Int, n: Int }}\n\n{body}\n");
    let page = |body: &str| app(&format!("page \"T\":\n    needs t.read\n    {body}"));
    let spark = |body: &str| {
        app(&format!(
            "pub(web) spark go(n: Int):\n    needs t.write\n    {body}\n\npage \"T\":\n    rule"
        ))
    };
    let alone = |word: &str| {
        format!("Write `{word}` alone, as the last line of an `if`. Nothing after it ever happens.")
    };
    for (source, place, reason) in [
        (
            page("break"),
            "7:5",
            "`break` is for a `for`, and there is none around this line".to_owned(),
        ),
        (
            page("for x in t:\n        text \"a\"\n    continue"),
            "9:5",
            "`continue` is for a `for`, and there is none around this line".into(),
        ),
        (
            page("for x in t:\n        break\n        rule"),
            "9:9",
            alone("break"),
        ),
        (
            page("for x in t:\n        continue if x.n > 3"),
            "8:18",
            alone("continue"),
        ),
        (
            page("for x in t:\n        if x.n > 3:\n            return"),
            "9:13",
            "Write `break` to leave a `for`, or `continue` for its next round.".into(),
        ),
        (
            spark("for x in t:\n        if x.n > 3:\n            return"),
            "9:13",
            "Write `break` to leave the `for`, or `continue` for its next round.".into(),
        ),
        (
            spark("if n > 3:\n        return"),
            "8:9",
            "Use `require … else` to stop, or `if` to skip the rest.".into(),
        ),
    ] {
        let error = format!("{:#}", compile(&source).expect_err(&source));
        let (line, column) = place.split_once(':').unwrap();
        let place = format!("Line {line}, column {column}");
        assert!(
            error.contains(&place) && error.contains(&reason),
            "{source}\n{error}"
        );
    }
}

#[test]
fn both_words_can_still_be_names() {
    let source = r#"app Names

table break { id: Int, n: Int }

fn continue(n: Int):
    needs break.write
    break.insert(n: n)

pub(web) spark go(n: Int):
    needs break.write
    var break = n
    break += 1
    continue(break)
    break.delete(1)

page "Names":
    needs break.read
    let continue = break.count()
    text "{continue}"
"#;
    compile(source).unwrap();
}
