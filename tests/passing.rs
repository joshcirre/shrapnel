//! Functions and components that take a row instead of its ID.
mod support;

use serde_json::{Value, json};
use shrapnel::language::compile;
use std::{fs, path::Path};
use support::{Desk, frag, pair, says, text};

const LENT: &str = r#"app Lent

table friends { id: Int, name: Text }
table loans { id: Int, item: Text, friend: Int, due: Date?, back: Bool = false }

fn late(loan: loans) -> Bool:
    return not loan.back and loan.due != none and loan.due < today()

fn who(loan: loans) -> Text:
    needs friends.read
    let friend = friends.get(loan.friend)
    if late(loan):
        return "{loan.item}, late with {friend.name}"
    return "{loan.item} with {friend.name}"

fn give(loan: loans) -> Text:
    needs loans.write
    require not loan.back else "{loan.item} is back already."
    loans.update(loan.id, back: true)
    let now = loans.get(loan.id)
    return "{late(loan)} {late(now)} {revision(loan) == revision(now)}"

pub(web) spark give_back(id: Int):
    needs loans.write
    let loan = loans.get(id)
    let result = give(loan)
    say "{result} {loan.back}"

component Line(loan: loans):
    needs friends.read
    caption "{loan.id}. {who(loan)}"

component Loan(loan: loans, friend: friends):
    needs friends.read
    text "{friend.name} {revision(loan)}"
    Line(loan)

page "Lent":
    needs loans.read, friends.read
    for loan in loans where late(loan) by item desc:
        heading loan.item
    for loan in loans:
        let friend = friends.get(loan.friend)
        Loan(friend: friend, loan: loan)
        button "Back" detail loan.item -> give_back(loan.id)
"#;

fn seed() -> String {
    json!({"friends":[{"id":7,"name":"Maya"}],"loans":[
        {"id":1,"item":"Dune","friend":7,"due":"2026-02-01"},
        {"id":2,"item":"Saw","friend":7,"due":null},
        {"id":3,"item":"Emma","friend":7,"due":"2026-01-01"},
    ]})
    .to_string()
}

fn desk(dir: &Path, source: &str) -> Desk {
    let app = dir.join("lent.shr");
    fs::write(&app, source).unwrap();
    fs::write(app.with_extension("seed.json"), seed()).unwrap();
    Desk::new(&dir.join("lent.sqlite"), &app, "2026-03-01T09:00:00")
}

#[test]
fn a_row_goes_along_as_it_was_read() {
    let dir = tempfile::tempdir().unwrap();
    let mut desk = desk(dir.path(), LENT);
    let shown = says(&desk.view());
    let loan = |id: i64, line: &str| ["Maya 1".to_owned(), format!("{id}. {line}")];
    let mut wanted = vec!["Emma".to_owned(), "Dune".into()];
    wanted.extend(loan(1, "Dune, late with Maya"));
    wanted.extend(loan(2, "Saw with Maya"));
    wanted.extend(loan(3, "Emma, late with Maya"));
    assert_eq!(shown, wanted);

    // What somebody read stays what it was after the update.
    let reply = desk.does("Back/Dune", json!({}));
    assert_eq!(reply["said"], json!(["true false false false"]));
    let shown = says(&desk.view());
    assert!(shown.contains(&"Maya 2".into()) && shown.contains(&"1. Dune with Maya".into()));
    desk.refuses("Back/Dune", json!({}), "Dune is back already.");
    desk.verify();
}

#[test]
fn taking_a_row_reads_its_table() {
    let program = compile(LENT).unwrap();
    let needs = |name: &str| {
        program.functions[name]
            .needs
            .iter()
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(needs("late"), ["loans.read"]);
    assert_eq!(needs("who"), ["friends.read", "loans.read"]);
    assert_eq!(needs("give"), ["loans.read", "loans.write"]);
    let line = &json!(program)["components"]["Line"];
    assert_eq!(line["params"], json!([["loan", {"Row":"loans"}]]));
    // Any function without one is stored as it always was.
    let plain = compile(&LENT.replace(
        "fn late(loan: loans)",
        "fn half(n: Int) -> Int:\n    return n / 2\n\nfn late(loan: loans)",
    ));
    let half = &json!(plain.unwrap())["functions"]["half"];
    assert_eq!(half["params"], json!([["n", "Int"]]));
}

#[test]
fn a_column_or_a_row_comes_right_from_its_table() {
    let long = "fn try(id: Int) -> Text:
    let loan = loans.get(id)
    let friend = friends.get(loan.friend)
    let more = loan.id + 1
    if late(loan):
        return \"{friend.name} {more}\"
    return loan.item";
    let short = "fn try(id: Int) -> Text:
    let more = loans.get(id).id + 1
    if late(loans.get(id)):
        return \"{friends.get(loans.get(id).friend).name} {more}\"
    return loans.get(id).item";
    let dir = tempfile::tempdir().unwrap();
    let mut shown = vec![];
    for (name, code) in [("long", long), ("short", short)] {
        let page = "text \"{try(1)}, {try(2)}\"\n    for loan in loans";
        let source = LENT
            .replace("component Line", &format!("{code}\n\ncomponent Line"))
            .replacen(
                "for loan in loans",
                page,
                usize::from(LENT.contains("page")),
            );
        let program = compile(&source).unwrap();
        let needs = &program.functions["try"].needs;
        assert!(needs.contains("loans.read") && needs.contains("friends.read"));
        let place = dir.path().join(name);
        fs::create_dir(&place).unwrap();
        shown.push(says(&desk(&place, &source).view()));
    }
    assert_eq!(shown[0], shown[1]);
    assert!(shown[0].contains(&"Maya 2, Saw".into()), "{:?}", shown[0]);
}

#[test]
fn a_row_goes_nowhere_else() {
    let keep = "Keep the ID of the row here, which is an Int, and read it with `loans.get(id)`.";
    let name = "This takes a row of loans by its name. That is one from `for found in loans:`, or from `let found = loans.get(id)`.";
    let unknown = "loan is a row. Name one of its columns, as in `loan.id`.";
    let try_ = |body: &str| {
        format!("fn try(id: Int, loan: loans) -> Bool:\n    needs friends.read\n    {body}")
    };
    for (code, reason) in [
        (try_("return late(id)"), name),
        (
            try_("return late(friends.get(id))"),
            "This takes a row of loans",
        ),
        (
            try_("return loans.get(id)"),
            "This is a whole row. Name one of its columns, as in `loans.get(id).id`",
        ),
        (try_("return late(loan: none)"), name),
        (
            try_("return late(loan.id)"),
            "This takes a row of loans, so write only `loan`.",
        ),
        (
            try_("let friend = friends.get(id)\n    return late(friend)"),
            "This takes a row of loans, and friend is one of friends.",
        ),
        (try_("return loan"), unknown),
        (try_("let all = [loan]\n    return true"), unknown),
        (try_("return loan == loan"), unknown),
        (try_("return \"{loan}\" == \"\""), unknown),
        (
            try_("return loan.itme == \"\""),
            "loan has no column itme. Did you mean `item`?",
        ),
        (
            try_("let loan = 1\n    return true"),
            "There is a `loan` here already.",
        ),
        (
            "fn try(all: Vec<loans>) -> Bool:\n    return true".into(),
            keep,
        ),
        ("fn try(id: Int) -> loans:\n    return id".into(), keep),
        ("table tries { id: Int, loan: loans }".into(), keep),
        ("struct Try { loan: loans }".into(), keep),
        (
            "pub(web) spark try(loan: loans):\n    needs loans.write\n    loans.delete(loan.id)"
                .into(),
            keep,
        ),
        (
            "fn try(loan: loans?) -> Bool:\n    return true".into(),
            "A row that was read is always there, so it needs no `?`",
        ),
        (
            "fn try(loan: loans) -> Bool:\n    loans.delete(loan.id)\n    return true".into(),
            "Must declare loans.write",
        ),
        (
            "fn try(pot: pots) -> Bool:\n    return true\n\ntable pots { id: Int }".into(),
            "Unknown type pots. It comes further down. Put it above this.",
        ),
        (
            "fn try(all: Vec<Tally<Text>>) -> Bool:\n    return true".into(),
            "Unknown type Tally. Give a function the item and the count apart",
        ),
    ] {
        let source = LENT.replace("component Line", &format!("{code}\n\ncomponent Line"));
        let error = format!("{:#}", compile(&source).expect_err(&code));
        assert!(error.contains(reason), "{code}\n{error}");
    }
}

#[test]
fn a_type_of_the_program_wins_over_a_table() {
    let source = r#"app Old

table size { id: Int, wide: Int }
struct size { wide: Int }

fn double(of: size) -> Int:
    return of.wide * 2

page "Old":
    metric "Double" double(size { wide: 2 })
"#;
    let program = compile(source).unwrap();
    let params = &json!(program)["functions"]["double"]["params"];
    assert_eq!(params, &json!([["of", {"Named":"size"}]]));
}

#[test]
fn an_update_asks_a_changed_function_again() {
    let dir = tempfile::tempdir().unwrap();
    let new = LENT.replace("loan.due < today()", "loan.due <= today()");
    let (_, new) = pair(dir.path(), LENT, &new, &seed());
    let mut desk = desk(dir.path(), LENT);
    desk.does("Back/Emma", json!({}));
    drop(desk);
    let file = dir.path().join("lent.sqlite");
    let (_, report) = frag(&["--app", text(&new), "upgrade", text(&file)]);
    assert_eq!(report["differences"], json!([]), "{report}");
    let untested = &report["untested"][0];
    assert_eq!(
        untested["seen"], "same answer as before every time",
        "{report}"
    );
    assert!(untested["calls"].as_u64() > Some(3), "{report}");

    // With this rule the same rows give other answers, so it was tried.
    let new = LENT.replace("loan.due < today()", "loan.due < today() - 90");
    fs::write(dir.path().join("other.shr"), new).unwrap();
    let other = dir.path().join("other.shr");
    let (_, report) = frag(&["--app", text(&other), "upgrade", text(&file)]);
    assert_eq!(report["untested"], json!([]), "{report}");
}

#[test]
fn an_old_function_never_gets_rows_that_it_cannot_read() {
    let dir = tempfile::tempdir().unwrap();
    let total =
        "fn behind() -> Int:\n    needs loans.read\n    return loans.count(due < today())\n";
    let old = LENT
        .replace("fn who(", &format!("{total}\nfn who("))
        .replace(
            "    for loan in loans where",
            "    metric \"Late\" behind()\n    for loan in loans where",
        );
    let mut desk = desk(dir.path(), &old);
    desk.does("Back/Dune", json!({}));
    drop(desk);
    let new = dir.path().join("new.shr");
    fs::write(&new, old.replace("due", "until")).unwrap();
    fs::write(
        new.with_extension("seed.json"),
        seed().replace("due", "until"),
    )
    .unwrap();
    let file = dir.path().join("lent.sqlite");
    let renamed = ["--fill", "loans.until=@due", "--drop", "loans.due"];
    let (ok, report) =
        frag(&[&["--app", text(&new), "upgrade", text(&file)][..], &renamed].concat());
    assert!(ok && report["differences"] == json!([]), "{report}");
    let (ok, report) = frag(&[&["--app", text(&new), "hunt", text(&file)][..], &renamed].concat());
    assert!(ok && report["mistakes"] == json!([]), "{report}");
}

#[test]
fn a_customer_can_have_a_rule_about_a_row() {
    let dir = tempfile::tempdir().unwrap();
    let base = LENT.replace("fn late(", "open fn late(");
    fs::write(dir.path().join("lent.shr"), base).unwrap();
    fs::write(dir.path().join("lent.seed.json"), seed()).unwrap();
    let own = dir.path().join("acme.shr");
    let rule =
        "tenant Acme of lent\n\nfn late(loan: loans) -> Bool:\n    return loan.item == \"Saw\"\n";
    fs::write(&own, rule).unwrap();
    let mut desk = Desk::new(&dir.path().join("acme.sqlite"), &own, "2026-03-01T09:00:00");
    let shown: Value = json!(says(&desk.view()));
    assert_eq!(shown[0], "Saw");
    assert_eq!(shown[4], "2. Saw, late with Maya");
}
