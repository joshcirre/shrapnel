//! Values of an enum that people read in other words.
mod support;

use serde_json::{Value, json};
use shrapnel::{language::compile, room::Role};
use std::{fs, path::Path, time::Instant};
use support::{Desk, frag, pair, says, text};

const SHELF: &str = r#"app Shelf

enum Kind {
    Book "A book"
    DvdBox "DVD box"
    VeryLarge
}

table things { id: Int, title: Text, kind: Kind, other: Kind? = none }
table loans { id: Int, thing: Int, note: Text }

fn line(title: Text, kind: Kind) -> Text:
    return "{title} ({kind})"

pub(web, cli) spark add(title: Text, kind: Kind, other: Kind?):
    needs things.write
    things.insert(title: title, kind: kind, other: other)
    say "Added {title}, {kind}."

pub(web, cli) spark lend(thing: Int):
    needs things.read, loans.write
    let it = things.get(thing)
    loans.insert(thing: thing, note: "{it.kind}")

pub(agent) draft suggest(title: Text, kind: Kind):
    needs things.write
    things.insert(title: title, kind: kind)

page "Shelf":
    needs things.read, loans.read
    for thing in things by kind:
        text "{thing.title}: {thing.kind}, {thing.other ?? Kind.VeryLarge}"
        fact "Kind" line(thing.title, thing.kind)
        if thing.kind == Kind.DvdBox:
            text "{Kind.DvdBox}"
    form "Add" -> add:
        field title "Title"
        field kind "Kind" default Kind.DvdBox
        field other "Other"
    form "Lend" -> lend:
        field thing "Thing" from things show title, kind
    audience agent:
        form "Suggest" -> suggest:
            field title "Title"
            field kind "Kind"
    for loan in loans:
        text loan.note

drill "One":
    human add(title: "Saw", kind: Kind.DvdBox, other: none)
    expect "Saw (DVD box)"
    expect not "DvdBox"
"#;

const ROWS: &str = r#"{"things":[
    {"id":1,"title":"Alien","kind":"DvdBox"},
    {"id":2,"title":"Dune","kind":"Book","other":"Book"}
],"loans":[]}"#;

fn plain(source: &str) -> String {
    let source = source.replace("Book \"A book\"", "Book,");
    let source = source.replace("DvdBox \"DVD box\"", "DvdBox,");
    source
        .replace("(DVD box)", "(DvdBox)")
        .replace("    expect not \"DvdBox\"\n", "")
}

fn desk(dir: &Path, source: &str) -> Desk {
    let app = dir.join("shelf.shr");
    fs::write(&app, source).unwrap();
    fs::write(app.with_extension("seed.json"), ROWS).unwrap();
    Desk::new(&dir.join("shelf.sqlite"), &app, "2026-03-01T09:00:00")
}

/// Nothing compares each value with all the others, or a row with each value.
#[test]
fn an_enum_can_be_long() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("sizes.shr");
    let time = |count: usize| {
        let row = |id| json!({"id":id,"size":format!("S{}", id % count)});
        let seed = json!({"things":(1..4000).map(row).collect::<Vec<_>>()}).to_string();
        fs::write(app.with_extension("seed.json"), seed).unwrap();
        let sizes: Vec<_> = (0..count).map(|n| format!("S{n} \"Size {n}\"")).collect();
        let source = "app Sizes\n\nenum Size { LIST }\ntable things { id: Int, size: Size }\n\npage \"Sizes\":\n    needs things.read\n    for thing in things by size desc limit 1:\n        text \"{thing.size}\"\n";
        let source = source.replace("LIST", &sizes.join(", "));
        fs::write(&app, source).unwrap();
        // A busy computer is slow for a moment, and hardly ever three times.
        let play = |_| {
            let start = Instant::now();
            let (ok, page) = frag(&["--app", text(&app), "play"]);
            assert!(
                ok && page["elements"].as_array().unwrap().len() == 1,
                "{page}"
            );
            start.elapsed()
        };
        (0..3).map(play).min().unwrap()
    };
    let (short, long) = (time(20), time(4000));
    assert!(long < short * 10, "{short:?} and {long:?}");
}

#[test]
fn people_read_the_name_and_a_row_keeps_the_word() {
    let dir = tempfile::tempdir().unwrap();
    let mut desk = desk(dir.path(), SHELF);
    let view = desk.view();
    assert_eq!(
        says(&view),
        [
            "Dune: A book, A book",
            "Kind: Dune (A book)",
            "Alien: DVD box, VeryLarge",
            "Kind: Alien (DVD box)",
            "DVD box"
        ]
    );
    let fields = &view["choices"][0]["fields"];
    assert_eq!(fields[1]["options"], json!(["Book", "DvdBox", "VeryLarge"]));
    assert_eq!(
        fields[1]["names"],
        json!({"Book":"A book","DvdBox":"DVD box"})
    );
    assert_eq!(fields[1]["default"], "DvdBox");
    assert_eq!(fields[2]["names"], fields[1]["names"]);
    let lent = &view["choices"][1]["fields"][0]["choices"];
    assert_eq!(lent[0]["label"], "Alien · DVD box");

    let entry = json!({"title":"Jaws","kind":"Book","other":null});
    assert_eq!(
        desk.does("Add", entry)["said"],
        json!(["Added Jaws, A book."])
    );
    let wrong = json!({"title":"Jaws","kind":"A book","other":null});
    desk.refuses("Add", wrong, "Choose a listed option for “Kind”.");
    desk.does("Lend", json!({"thing":1}));
    assert_eq!(says(&desk.view()).last().unwrap(), "DVD box");
    desk.verify();
    drop(desk);
    let (_, state) = frag(&["state", "--json", text(&dir.path().join("shelf.sqlite"))]);
    let rows = &state["tables"]["things"];
    assert_eq!(rows[2]["kind"], "Book", "{state}");
    assert_eq!(state["tables"]["loans"][0]["note"], "DVD box");
}

#[test]
fn a_program_without_names_stays_the_same() {
    let without = json!(compile(&plain(SHELF)).unwrap());
    assert!(without.get("names").is_none());
    let function = &without["functions"]["line"];
    assert!(!function.to_string().contains("Named\":["), "{function}");
    assert_eq!(
        without["types"]["Kind"],
        json!(compile(SHELF).unwrap())["types"]["Kind"]
    );

    let dir = tempfile::tempdir().unwrap();
    let view = desk(dir.path(), &plain(SHELF)).view();
    let field = json!({"kind":"Enum","label":"Kind","name":"kind","default":"DvdBox",
        "options":["Book","DvdBox","VeryLarge"]});
    assert_eq!(view["choices"][0]["fields"][1], field);
    assert_eq!(says(&view)[1], "Kind: Dune (Book)");
}

#[test]
fn another_name_is_no_change_of_the_rows() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let renamed = SHELF
        .replace("DVD box", "Disc")
        .replace("Book \"A book\"", "Book");
    let (_, new) = pair(dir, SHELF, &renamed, ROWS);
    let mut desk = desk(dir, SHELF);
    let entry = json!({"title":"Jaws","kind":"DvdBox","other":null});
    desk.does("Add", entry);

    let view = desk.ask("Bot", Role::Agent, &json!({"op":"view"})).body;
    let choice = &view["choices"][0];
    let draft = json!({"op":"change","room":"main","at":view["at"],"id":"draft",
        "offer":choice["offer"],
        "action":{"kind":"choose","choice":1,"fields":{"title":"Emma","kind":"Book"}}});
    assert_eq!(desk.ask("Bot", Role::Agent, &draft).status, 200);
    let review = &desk.view()["reviews"][0];
    assert_eq!(review["fields"][1]["value"], "Book", "{review}");
    assert_eq!(review["fields"][1]["text"], "A book", "{review}");
    let number = review["id"].as_u64().unwrap() as usize;
    assert_eq!(desk.review("Ana", "approve", number).status, 200);
    drop(desk);

    let file = dir.join("shelf.sqlite");
    let upgrade = ["--app", text(&new), "upgrade", text(&file)];
    let (ok, report) = frag(&upgrade);
    assert!(ok, "{report}");
    assert_eq!(report["decisions_checked"], 3, "{report}");
    assert_eq!(report["differences"], json!([]), "{report}");
    assert_eq!(report["if_it_had_always_run"], json!([]), "{report}");
    let code = ["--approve", report["approve"].as_str().unwrap()];
    let (ok, done) = frag(&[&upgrade[..], &code].concat());
    assert!(ok, "{done}");
    let mut desk = Desk::again(&file, "2026-03-02T09:00:00");
    let shown = says(&desk.view());
    for line in ["Kind: Jaws (Disc)", "Kind: Emma (Book)"] {
        assert!(shown.contains(&line.into()), "{shown:?}");
    }
    desk.verify();
}

#[test]
fn every_value_has_words_of_its_own() {
    for (source, place, reason) in [
        (
            "enum A { Book \"\", Dvd }",
            "3:15",
            "Write what people read for Book.",
        ),
        (
            "enum A { Book \"{x}\" }",
            "3:15",
            "It is always the same, so it has no values in braces.",
        ),
        (
            "enum A { Book, Dvd \"Book\" }",
            "3:20",
            "People can't tell Book from Dvd. Both are “Book”.",
        ),
        (
            "enum A { Book \"Dvd\", Dvd }",
            "3:22",
            "People can't tell Book from Dvd. Both are “Dvd”.",
        ),
        ("enum A { Book, Dvd, Book }", "3:21", "Duplicate name Book"),
        (
            "enum A { Book: \"A book\" }",
            "3:14",
            "Write only `Book \"A book\"`",
        ),
        (
            "enum A { Book = \"A book\" }",
            "3:15",
            "as in `enum Kind { DvdBox \"DVD box\" }`.",
        ),
        (
            "enum A { Book = \"A book\", Dvd = \"DVD\" }",
            "3:15",
            "as in `enum Kind { DvdBox \"DVD box\" }`.",
        ),
        (
            "enum A:\n    Book = \"A book\"\n    Dvd = \"DVD\"",
            "4:10",
            "Write only `Book \"A book\"`",
        ),
        (
            "enum A { Book \"A book\" Dvd }",
            "3:24",
            "Put a comma between the values of an enum.",
        ),
        (
            "enum A { Book 'A book' }",
            "3:15",
            "Put text between double quotes.",
        ),
        (
            "enum A { Other, Book \"A book\" }\n\nfn a(of: A) -> Bool:\n    return of == \"A book\"",
            "6:15",
            "Write `A.Book`.",
        ),
    ] {
        let source = format!("app T\n\n{source}\n\npage \"T\":\n    rule\n");
        let error = format!("{:#}", compile(&source).expect_err(&source));
        let (line, column) = place.split_once(':').unwrap();
        let place = format!("Line {line}, column {column}");
        assert!(
            error.contains(&place) && error.contains(reason),
            "{source}\n{error}"
        );
    }
}

#[test]
fn values_below_each_other_need_no_comma() {
    let lists = [
        "enum Kind { Book \"A book\", Dvd, Tool \"Tool\" }",
        "enum Kind {\n    Book \"A book\"\n    Dvd\n    Tool \"Tool\"\n}",
        "enum Kind:\n    Book \"A book\"\n    Dvd\n    Tool \"Tool\"",
        "enum Kind:\n    Book \"A book\",\n    Dvd,\n    Tool \"Tool\",",
    ];
    let programs = lists.map(|list| {
        let source = format!("app T\n\n{list}\n\npage \"T\":\n    rule\n");
        let mut program =
            json!(compile(&source).unwrap_or_else(|error| panic!("{source}{error:#}")));
        program["source"] = Value::Null;
        program
    });
    assert!(programs.iter().all(|program| *program == programs[0]));
    assert_eq!(
        programs[0]["names"]["Kind"],
        json!({"Book":"A book","Tool":"Tool"})
    );
}
