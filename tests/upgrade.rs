//! A session keeps its history when its program changes.
mod support;
use serde_json::{Value, json};
use shrapnel::{
    language::compile,
    room::{
        Actor, Image, Role, parse_request,
        storage::Database,
        upgrade::{Fill, Fills, Plan},
    },
};
use std::path::{Path, PathBuf};
use support::{Desk, Host, approve, fails, frag, lending::LoanDesk, text};

// The first payment went through, but the reply was lost.
const SEED: &str =
    r#"{"orders":[{"id":42,"price":48,"paid":48,"charges":1,"status":"timed out"}]}"#;
const BUGGY: &str = r#"
workspace Checkout {
  table orders { id: Int, price: Int, paid: Int, charges: Int, status: Text }
  effect Card.charge(order: Int, dollars: Int)
  provide { Card.charge: preview }

  expose web
  action note(order: Int, status: Text) needs orders.write { orders.update(order, status: status) }

  expose agent
  proposal retry(order: Int) needs orders.write, Card.charge {
    let o = orders.get(order)
    emit Card.charge(order, o.price)
    orders.update(order, paid: o.paid + o.price, charges: o.charges + 1, status: "complete")
  }

  screen "Checkout" needs orders.read {
    let o = orders.get(42)
    metric "Charged" o.paid
    text o.status
    audience agent { form "Retry" -> retry { field order "Order" } }
    audience web { form "Note" -> note { field order "Order" field status "Status" } }
  }
}
"#;
const CHARGE: &str = r#"emit Card.charge(order, o.price)
    orders.update(order, paid: o.paid + o.price, charges: o.charges + 1, status: "complete")"#;

fn fixed() -> String {
    let source = BUGGY.replace(
        CHARGE,
        &format!(
            "if o.charges > 0 {{ orders.update(order, status: \"complete\") }} else {{ {CHARGE} }}"
        ),
    );
    assert_ne!(source, BUGGY);
    source
}
fn image(source: &str, seed: &str) -> Image {
    Image {
        source: source.into(),
        seed: seed.into(),
        grants: compile(source).unwrap().grants(),
        tenant: None,
        drill_seed: None,
    }
}
fn actor(role: Role) -> Actor {
    Actor {
        id: format!("{role:?}"),
        role,
    }
}
fn send(db: &mut Database, role: Role, body: Value) -> Result<Value, Value> {
    let request = parse_request(&serde_json::to_vec(&body).unwrap()).unwrap();
    let reply = db.dispatch(&actor(role), request).unwrap();
    if reply.status == 200 {
        Ok(reply.body)
    } else {
        Err(reply.body)
    }
}
fn act(db: &mut Database, room: &str, at: usize, action: Value) -> Result<Value, Value> {
    let role = if action["choice"] == "retry" {
        Role::Agent
    } else {
        Role::Reviewer
    };
    let id = format!("{room}-{at}-{}", action["kind"].as_str().unwrap());
    send(
        db,
        role,
        json!({"op":"change","room":room,"at":at,"id":id,"action":action}),
    )
}
fn retry(db: &mut Database, room: &str, at: usize) {
    act(
        db,
        room,
        at,
        json!({"kind":"choose","choice":"retry","fields":{"order":42}}),
    )
    .unwrap();
    act(
        db,
        room,
        at + 1,
        json!({"kind":"approve","proposal":at + 1}),
    )
    .unwrap();
}
fn charged(db: &mut Database, room: &str, at: Option<usize>) -> Value {
    let view = send(db, Role::Reviewer, json!({"op":"view","room":room,"at":at})).unwrap();
    view["metrics"]["Charged"].clone()
}
/// The customer has been charged twice, live.
fn incident(path: &Path) {
    let mut db = Database::open(path, image(BUGGY, SEED)).unwrap();
    retry(&mut db, "main", 0);
    assert_eq!(charged(&mut db, "main", None), 96);
}
fn upgrade(
    path: &Path,
    source: &str,
    seed: &str,
    fills: Fills,
    code: Option<&str>,
) -> anyhow::Result<Value> {
    let plan = Plan {
        fills,
        ..Plan::default()
    };
    Database::upgrade(path, image(source, seed), plan, "Maya", code)
}
fn switch(path: &Path, source: &str, seed: &str, fills: Fills) -> Value {
    let preview = upgrade(path, source, seed, fills.clone(), None).unwrap();
    upgrade(path, source, seed, fills, preview["approve"].as_str()).unwrap()
}

#[test]
fn a_fix_reaches_the_live_session_without_rewriting_the_mistake() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("live.sqlite");
    incident(&path);
    let before = std::fs::read(&path).unwrap();

    let preview = upgrade(&path, &fixed(), SEED, Fills::new(), None).unwrap();
    assert_eq!(
        std::fs::read(&path).unwrap(),
        before,
        "a preview writes nothing"
    );
    assert_eq!(preview["applied"], false);
    let differences = preview["differences"].as_array().unwrap();
    assert_eq!(differences.len(), 1);
    assert_eq!(differences[0]["action"], "retry");
    assert_eq!(
        differences[0]["metrics"],
        json!([{"metric":"Charged","recorded":96,"new":48}])
    );
    assert_eq!(differences[0]["effects"]["new"], json!([]));

    let report = upgrade(
        &path,
        &fixed(),
        SEED,
        Fills::new(),
        preview["approve"].as_str(),
    )
    .unwrap();
    assert_eq!(report["applied"], true);
    assert_eq!(report["journal"]["upgrades"], 1);

    // The original program can no longer open it. The new one can.
    assert!(Database::open(&path, image(BUGGY, SEED)).is_err());
    let mut db = Database::open(&path, image(&fixed(), SEED)).unwrap();
    assert_eq!(
        charged(&mut db, "main", None),
        96,
        "the charge really happened"
    );
    assert_eq!(charged(&mut db, "main", Some(0)), 48);
    let view = send(&mut db, Role::Reviewer, json!({"op":"view"})).unwrap();
    assert_eq!(view["at"], 3);
    assert_eq!(view["history"][2]["kind"], "upgraded");
    assert_eq!(view["history"][2]["actor"]["id"], "Maya");
    let label = "Updated the app to version 2";
    assert_eq!(view["history"][2]["label"], label);

    // Go back to before the mistake and make the same choice on the fix.
    act(&mut db, "main", 0, json!({"kind":"fork","name":"again"})).unwrap();
    retry(&mut db, "again", 1);
    assert_eq!(charged(&mut db, "again", None), 48);
    assert_eq!(charged(&mut db, "main", None), 96);
    let verified = send(&mut db, Role::Reviewer, json!({"op":"verify"})).unwrap();
    assert_eq!(verified["verified"], true);
    drop(db);
    assert_eq!(Database::verify(&path).unwrap(), verified);
}

#[test]
fn a_decision_after_the_preview_voids_the_approval() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("live.sqlite");
    incident(&path);
    let preview = upgrade(&path, &fixed(), SEED, Fills::new(), None).unwrap();
    let code = preview["approve"].as_str();
    let mut db = Database::open(&path, image(BUGGY, SEED)).unwrap();
    let note = json!({"kind":"choose","choice":"note","fields":{"order":42,"status":"refund due"}});
    act(&mut db, "main", 2, note.clone()).unwrap();

    let error = upgrade(&path, &fixed(), SEED, Fills::new(), code).unwrap_err();
    assert!(error.to_string().contains("Preview the upgrade again"));
    // A code for one program cannot install another.
    let other = fixed().replace("Retry\" ->", "Try again\" ->");
    let preview = upgrade(&path, &fixed(), SEED, Fills::new(), None).unwrap();
    assert!(
        upgrade(
            &path,
            &other,
            SEED,
            Fills::new(),
            preview["approve"].as_str()
        )
        .is_err()
    );

    // A host still running the old program cannot write after the switch.
    switch(&path, &fixed(), SEED, Fills::new());
    let request = json!({"op":"change","room":"main","at":3,"id":"late","action":note});
    let request = parse_request(&serde_json::to_vec(&request).unwrap()).unwrap();
    let reply = db.dispatch(&actor(Role::Reviewer), request).unwrap();
    assert_eq!(reply.status, 409);
    assert_eq!(reply.body["code"], "session_upgraded");
    assert!(db.refresh().is_err());
    assert_eq!(Database::verify(&path).unwrap()["events"], 3);
}

#[test]
fn waiting_drafts_are_withdrawn_because_nobody_reviewed_them_on_the_new_code() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("live.sqlite");
    let mut db = Database::open(&path, image(BUGGY, SEED)).unwrap();
    let draft = json!({"kind":"choose","choice":"retry","fields":{"order":42}});
    act(&mut db, "main", 0, draft).unwrap();
    drop(db);
    assert_eq!(
        switch(&path, &fixed(), SEED, Fills::new())["drafts_withdrawn"],
        1
    );
    let mut db = Database::open(&path, image(&fixed(), SEED)).unwrap();
    let error = act(&mut db, "main", 2, json!({"kind":"approve","proposal":1})).unwrap_err();
    assert_eq!(error["code"], "closed_proposal");
}

#[test]
fn new_columns_and_tables_carry_over_through_repeated_upgrades() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("live.sqlite");
    incident(&path);
    let wider = fixed().replace(
        "status: Text }",
        "status: Text, refunded: Int, first: Int }\n  table rules { id: Int, name: Text }",
    );
    let seed = r#"{"orders":[{"id":42,"price":48,"paid":0,"charges":0,"status":"new","refunded":0,"first":0}],"rules":[{"id":1,"name":"One charge"}]}"#;
    let error = upgrade(&path, &wider, seed, Fills::new(), None).unwrap_err();
    assert!(format!("{error:#}").contains("--fill"), "{error:#}");
    let fills = Fills::from([
        ("orders.refunded".into(), Fill::Value(json!(0))),
        ("orders.first".into(), Fill::Copy("price".into())),
    ]);
    let wrong = Fills::from([
        ("orders.refunded".into(), Fill::Value(json!("none"))),
        ("orders.first".into(), Fill::Copy("price".into())),
    ]);
    assert!(upgrade(&path, &wider, seed, wrong, None).is_err());
    let mut typo = fills.clone();
    typo.insert("orders.paid".into(), Fill::Value(json!(0)));
    assert!(upgrade(&path, &wider, seed, typo, None).is_err());

    // Two upgrades in a row, the second with no decisions in between.
    switch(&path, &fixed(), SEED, Fills::new());
    let report = switch(&path, &wider, seed, fills);
    assert_eq!(report["new_tables"]["rules"], 1);
    // Both decisions were made on the first program. They are checked again.
    assert_eq!(report["decisions_checked"], 2);
    let mut db = Database::open(&path, image(&wider, seed)).unwrap();
    // The live order wins over the new program's seed.
    assert_eq!(charged(&mut db, "main", None), 96);
    // Forking the first checkpoint crosses both upgrades.
    act(&mut db, "main", 0, json!({"kind":"fork","name":"again"})).unwrap();
    retry(&mut db, "again", 1);
    assert_eq!(charged(&mut db, "again", None), 48);
    drop(db);
    assert_eq!(Database::verify(&path).unwrap()["upgrades"], 2);

    // Going back to the older tables would lose a column.
    let error = upgrade(&path, &fixed(), SEED, Fills::new(), None).unwrap_err();
    assert!(format!("{error:#}").contains("--drop rules"));
}

#[test]
fn a_refused_upgrade_leaves_the_file_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("live.sqlite");
    incident(&path);
    let before = std::fs::read(&path).unwrap();
    let dropped = BUGGY
        .replace(", status: Text }", " }")
        .replace(", status: \"complete\"", "")
        .replace("text o.status", "text \"Order\"")
        .replace(
            "orders.update(order, status: status)",
            "orders.update(order, paid: 0)",
        );
    // Fine on its own seed, but not on the live row.
    let blind = BUGGY.replace("let o = orders.get(42)", "let o = orders.get(43)");
    for (source, seed) in [
        (BUGGY.to_owned(), SEED.to_owned()),
        (
            BUGGY.replace("workspace Checkout", "workspace Other"),
            SEED.to_owned(),
        ),
        (dropped, SEED.replace(",\"status\":\"timed out\"", "")),
        (blind, SEED.replace("\"id\":42", "\"id\":43")),
    ] {
        compile(&source).unwrap();
        let error = upgrade(&path, &source, &seed, Fills::new(), None).unwrap_err();
        eprintln!("{error:#}");
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}

#[test]
fn damaged_versions_stop_the_session_from_opening() {
    let dir = tempfile::tempdir().unwrap();
    for (n, damage) in [
        "DELETE FROM versions WHERE n=0",
        "DELETE FROM versions WHERE n=1",
        "DROP TABLE versions",
        "UPDATE versions SET upgrade=replace(upgrade,'Maya','Otto') WHERE n=1",
        "UPDATE versions SET upgrade=replace(upgrade,'\"after\":2','\"after\":1') WHERE n=1",
        "UPDATE versions SET image=replace(image,'Charged','Paid') WHERE n=0",
        "DELETE FROM turns WHERE seq=2",
    ]
    .into_iter()
    .enumerate()
    {
        let path = dir.path().join(format!("{n}.sqlite"));
        incident(&path);
        switch(&path, &fixed(), SEED, Fills::new());
        let disk = rusqlite::Connection::open(&path).unwrap();
        disk.execute_batch(damage).unwrap();
        drop(disk);
        assert!(Database::verify(&path).is_err(), "{damage}");
        assert!(
            Database::open(&path, image(&fixed(), SEED)).is_err(),
            "{damage}"
        );
    }
}

// The drills are no part of the fingerprint, so one that fails by now says who
// still runs them.
#[test]
fn a_package_runs_the_drills_of_each_program_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("live.sqlite");
    let drilled = |source: &str| {
        let drill = r#"scenario "It stays" { human note(42, "late") expect "Charged" == 48 }
  screen"#;
        source.replacen("screen", drill, 1)
    };
    let expects = |from: u8, to: u8| {
        let db = rusqlite::Connection::open(&path).unwrap();
        let query = format!("UPDATE session SET image=replace(image,'== {from}','== {to}')");
        assert_eq!(db.execute(&query, []).unwrap(), 1);
    };
    let again = |package| Database::reopen_in(&path, package).map(drop);
    let fails = |opened: anyhow::Result<()>| {
        let error = format!("{:#}", opened.unwrap_err());
        assert!(error.contains("Expected Charged == 49, got 48"), "{error}");
    };
    drop(Database::open(&path, image(&drilled(BUGGY), SEED)).unwrap());
    again(1).unwrap();
    expects(48, 49);
    again(1).unwrap();
    fails(again(2));
    fails(Database::reopen(&path).map(drop));
    expects(49, 48);
    // Somebody moves it on without a package.
    switch(&path, &drilled(&fixed()), SEED, Fills::new());
    expects(48, 49);
    fails(again(1));
}

#[test]
fn tools_that_read_one_version_say_so() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("live.sqlite");
    incident(&path);
    switch(&path, &fixed(), SEED, Fills::new());
    let refusals = [
        Database::export(&path).map(|_| ()).unwrap_err(),
        Database::compare(&path, compile(&fixed()).unwrap(), false).unwrap_err(),
    ];
    for error in refusals {
        assert!(error.to_string().contains("has been upgraded"), "{error}");
    }
}

/// Things that were lent. Each one gets `given` in the other columns, and the
/// page shows them.
fn lent(columns: &[(&str, &str, &str)]) -> String {
    let list = |each: &dyn Fn(&(&str, &str, &str)) -> String| -> String {
        columns.iter().map(each).collect()
    };
    let table = list(&|(name, kind, _)| format!(", {name}: {kind}"));
    let given = list(&|(name, _, given)| format!(", {name}: {given}"));
    let shown = list(&|(name, kind, _)| {
        let text = format!("text \"{name} {{loan.{name}}}\"");
        match kind.ends_with('?') {
            true => format!(
                "        if loan.{name} != none:\n            {text}\n        else:\n            text \"{name} none\"\n"
            ),
            false => format!("        {text}\n"),
        }
    });
    format!(
        r#"app LoanDesk

enum Kind {{ Tool, Book }}
table loans {{ id: Int, item: Text{table} }}

pub(web) spark lend(item: Text):
    needs loans.write
    loans.insert(item: item{given})

page "LoanDesk":
    needs loans.read
    for loan in loans:
        text loan.item
{shown}    form "Lend" -> lend:
        field item "Item"
"#
    )
}

type Columns<'a> = &'a [(&'a str, &'a str, &'a str)];

/// A session with two things in it, and the command that moves it on.
struct Move {
    dir: tempfile::TempDir,
    file: PathBuf,
}

impl Move {
    fn new(columns: Columns) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("live.sqlite");
        let mut desk = LoanDesk::new(&file, image(&lent(columns), "{}"));
        for item in ["Drill", "Saw"] {
            desk.done("lend", json!({"item":item}));
        }
        Self { dir, file }
    }

    fn app(&self, columns: Columns) -> PathBuf {
        let app = self.dir.path().join("next.shr");
        std::fs::write(&app, lent(columns)).unwrap();
        app
    }

    fn says(&self, columns: Columns, more: &[&str], reason: &str) {
        let app = self.app(columns);
        let args = ["--app", text(&app), "upgrade", text(&self.file)];
        fails(&[&args, more].concat(), reason);
    }

    /// The report, and what the page says about the first row after the move.
    fn on(&self, columns: Columns, more: &[&str]) -> (Value, Vec<String>) {
        let app = self.app(columns);
        let args = ["--app", text(&app), "upgrade", text(&self.file)];
        let report = approve(&[&args, more].concat());
        assert_eq!(report["applied"], true, "{report}");
        Database::verify(&self.file).unwrap();
        let mut db = Database::reopen(&self.file).unwrap();
        let view = send(&mut db, Role::Reviewer, json!({"op":"view"})).unwrap();
        let texts = view["elements"].as_array().unwrap().iter();
        let texts = texts.filter_map(|item| item["text"].as_str().map(str::to_owned));
        (report, texts.skip(1).take(columns.len()).collect())
    }
}

const DUE: (&str, &str, &str) = ("due", "Date?", "none");
const NOTE: (&str, &str, &str) = ("note", "Text?", "none");

#[test]
fn a_new_column_that_can_be_empty_starts_empty() {
    let desk = Move::new(&[]);
    let (report, shown) = desk.on(&[DUE, NOTE], &[]);
    let none = json!({"value":null});
    assert_eq!(
        report["filled"],
        json!({"loans.due":none,"loans.note":none})
    );
    assert_eq!(report["differences"], json!([]), "{report}");
    assert_eq!(shown, ["due none", "note none"]);

    // One that has to be there still needs an answer.
    desk.says(
        &[
            DUE,
            NOTE,
            ("since", "Date", "2026-08-08"),
            ("at", "Time", "08:08"),
            ("when", "DateTime", "2026-08-08T08:08"),
        ],
        &[],
        "Add --fill 'loans.at=09:00' --fill 'loans.since=2026-01-31' --fill 'loans.when=2026-01-31T09:00'.",
    );

    // A release that goes to many sessions asks nobody either.
    let many = Move::new(&[]);
    let app = many.app(&[DUE, NOTE]);
    let moved = approve(&[
        "--app",
        text(&app),
        "rollout",
        text(&many.file),
        "--accept-untried",
    ]);
    assert_eq!(moved["moved"], 1, "{moved}");
    let still = Move::new(&[]);
    let (_, found) = frag(&["--app", text(&app), "hunt", text(&still.file)]);
    assert!(found["tried"].as_u64() > Some(0), "{found}");
}

#[test]
fn an_optional_column_under_a_new_name_is_not_emptied_in_silence() {
    for old in ["Date?", "Date"] {
        let desk = Move::new(&[("due", old, "2026-03-01")]);
        let new = &[("back", "Date?", "none")];
        desk.says(new, &[], "--drop loans.due --fill loans.back=@due");
        let both = "loans.back could be loans.due under a new name. Use --fill loans.back=@due to keep what is there, or --fill 'loans.back=none' to start without it.";
        desk.says(new, &["--drop", "loans.due"], both);
        let keep = ["--drop", "loans.due", "--fill", "loans.back=@due"];
        assert_eq!(desk.on(new, &keep).1, ["back 2026-03-01"]);
    }
}

#[test]
fn next_to_several_old_columns_a_new_one_is_not_taken_for_one_of_them() {
    let old = &[
        ("due", "Date", "2026-03-01"),
        ("note", "Text", "\"Old\""),
        ("spare", "Bool", "true"),
    ];
    let desk = Move::new(old);
    let drops = "--drop loans.due --drop loans.note --drop loans.spare";
    let new = &[("back", "Date?", "none"), ("late", "Bool = false", "false")];
    for said in [
        "loans.back could be loans.due under a new name. Use --fill loans.back=@due to keep what is there",
        "Use --fill loans.late=@spare to keep what is there, or --fill 'loans.late=false' to start",
        &format!("Add {drops} --fill 'loans.back=none' --fill 'loans.late=false'."),
    ] {
        desk.says(new, &[], said);
    }
    // One that needs a value anyway is more likely to have an old one.
    let new = &[
        ("back", "Date", "2026-04-01"),
        ("late", "Bool = false", "false"),
    ];
    let hint = format!("Add {drops} --fill loans.back=@due --fill 'loans.late=false'.");
    desk.says(new, &[], &hint);

    // Only one of them can be the old one, also if the other can be none.
    let desk = Move::new(&old[..1]);
    let new = &[("back", "Date", "2026-04-01"), ("seen", "Date?", "none")];
    let hint = "Add --drop loans.due --fill 'loans.back=2026-01-31' --fill 'loans.seen=none'.";
    desk.says(new, &[], hint);
    // After that the other one starts by itself.
    let keep = ["--drop", "loans.due", "--fill", "loans.back=@due"];
    assert_eq!(desk.on(new, &keep).1, ["back 2026-03-01", "seen none"]);
}

#[test]
fn a_fill_takes_what_people_type() {
    let columns = [
        ("day", "Date", "2026-08-08"),
        ("at", "Time", "08:08"),
        ("when", "DateTime", "2026-08-08T08:08"),
        DUE,
        ("kind", "Kind", "Kind.Tool"),
        ("note", "Text", "\"\""),
    ];
    let typed = [
        "loans.day=2026-07-31",
        "loans.at=14:05",
        "loans.when=2026-07-31T14:05",
        "loans.due=none",
        "loans.kind=\"Book\"",
        "loans.note=\"2 pm\"",
    ];
    let fills: Vec<_> = typed.iter().flat_map(|item| ["--fill", item]).collect();
    assert_eq!(
        Move::new(&[]).on(&columns, &fills).1,
        [
            "day 2026-07-31",
            "at 14:05",
            "when 2026-07-31 14:05",
            "due none",
            "kind Book",
            "note 2 pm"
        ]
    );
    let desk = Move::new(&[]);
    let [day, _, _, _, kind, note] = columns;
    for (column, value, reason) in [
        (day, "soon", "Write a value such as 0, true"),
        (day, "2026-02-30", "Write a value such as 0, true"),
        (
            day,
            "14:05",
            "loans.day can't be 14:05. Write it as in --fill 'loans.day=2026-01-31'.",
        ),
        (day, "none", "loans.day can't be none. Write it as in"),
        (note, "7", "Text needs quotes"),
        (kind, "\"Car\"", "as in --fill 'loans.kind=\"Book\"'"),
    ] {
        let fill = format!("loans.{}={value}", column.0);
        desk.says(&[column], &["--fill", &fill], reason);
    }
}

#[test]
fn a_column_of_another_type_says_what_to_do() {
    let due = &[("due", "Date", "2026-08-08")];
    let desk = Move::new(&[DUE]);
    desk.says(
        due,
        &[],
        "loans #1 has no due, and the new program needs one. Give it one in the app first, keep loans.due optional, or give one to every row that has none with --fill 'loans.due=2026-01-31'.",
    );
    let fill = ["--drop", "loans.due", "--fill", "loans.due=2026-05-01"];
    assert_eq!(desk.on(due, &fill).1, ["due 2026-05-01"]);

    // Only the rows with nothing there need one, also where it is a word.
    let desk = Move::new(&[("kind", "Kind?", "none")]);
    desk.says(
        &[("kind", "Kind", "Kind.Tool")],
        &[],
        "loans #1 has no kind, and the new program needs one. Give it one in the app first, keep loans.kind optional, or give one to every row that has none with --fill 'loans.kind=\"Book\"'.",
    );
    let fill = ["--fill", "loans.kind=\"Tool\""];
    assert_eq!(
        desk.on(&[("kind", "Kind", "Kind.Book")], &fill).1,
        ["kind Tool"]
    );

    let desk = Move::new(&[("cents", "Int", "1250")]);
    desk.says(
        &[("cents", "Text", "\"\"")],
        &[],
        "loans #1 has cents 1250, which no longer fits. Give the new column another name to keep the old values, or replace it in every row with --drop loans.cents --fill 'loans.cents=\"\"'.",
    );
    let words = &[("cents", "Text?", "none")];
    assert_eq!(desk.on(words, &["--drop", "loans.cents"]).1, ["cents none"]);

    // A value that was always there fits a column that can be empty.
    let desk = Move::new(&[("due", "Date", "2026-03-01")]);
    assert_eq!(desk.on(&[DUE], &[]).1, ["due 2026-03-01"]);
}

/// Bills, with a date that can be missing or not, and what the page says of one.
fn bills(kind: &str, shown: &str) -> String {
    format!(
        r#"app Bills

table bills {{ id: Int, what: Text, since: Date, due: {kind} }}

pub(web) spark add(what: Text, due: {kind}):
    needs bills.write
    bills.insert(what: what, since: 2026-02-02, due: due)

page "Bills":
    needs bills.read
    for bill in bills:
        text "{shown}"
    form "Add a bill" -> add:
        field what "What"
        field due "Due"
"#
    )
}

#[test]
fn a_column_that_now_needs_a_value_gets_one_where_it_had_none() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, source: &str| {
        let file = dir.path().join(format!("{name}.shr"));
        std::fs::write(&file, source).unwrap();
        file
    };
    let old = bills("Date?", "{bill.what}");
    let new = write("new", &bills("Date", "{bill.due}"));
    let start = |name: &str| {
        let file = dir.path().join(format!("{name}.sqlite"));
        let mut desk = LoanDesk::new(&file, image(&old, "{}"));
        for due in [json!("2026-03-01"), Value::Null] {
            desk.done("Add a bill", json!({"what":"Rent","due":due}));
        }
        file
    };
    let file = start("asks");
    fails(
        &["--app", text(&new), "upgrade", text(&file)],
        "bills #2 has no due, and the new program needs one. Give it one in the app first, keep bills.due optional, or give one to every row that has none with --fill 'bills.due=2026-01-31'.",
    );
    for (fill, given, line) in [
        (
            "2026-05-05",
            "2026-05-05",
            "bills.due becomes 2026-05-05 where it was none",
        ),
        (
            "@since",
            "2026-02-02",
            "bills.due gets a copy of since where it was none",
        ),
    ] {
        let file = start(given);
        let fill = format!("bills.due={fill}");
        let up = ["--app", text(&new), "upgrade", text(&file), "--fill", &fill];
        let (_, said) = frag(&[&up[..], &["--text"]].concat());
        assert!(said.as_str().unwrap().contains(line), "{said}");
        assert_eq!(approve(&up)["applied"], true);
        Database::verify(&file).unwrap();
        let mut db = Database::reopen(&file).unwrap();
        let view = send(&mut db, Role::Reviewer, json!({"op":"view"})).unwrap();
        let shown: Vec<_> = view["elements"].as_array().unwrap().iter().collect();
        assert_eq!(shown[0]["text"], "2026-03-01", "{view}");
        assert_eq!(shown[1]["text"], given, "{view}");
    }
}

const SHARES: &str = r#"app Shares

table bills { id: Int, what: Text, each: Int }

pub(web) spark split(what: Text, cents: Int, people: Int):
    needs bills.write
    bills.insert(what: what, each: cents / people)

drill "Two people":
    human split("Dinner", 40, 2)
    expect "Dinner 20"

page "Shares":
    needs bills.read
    form "Split" -> split:
        field what "What"
        field cents "Cents"
        field people "People"
    for bill in bills:
        text "{bill.what} {bill.each}"
"#;

#[test]
fn a_repair_moves_the_session_in_one_step() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    let (app, file) = (path("shares.shr"), path("shares.sqlite"));
    let write = |source: &str| std::fs::write(&app, source).unwrap();
    std::fs::write(path("shares.seed.json"), r#"{"bills":[]}"#).unwrap();
    write(SHARES);
    let now = "2026-01-10T09:00:00";
    let mut desk = Desk::new(&file, &app, now);
    desk.does("Split", json!({"what":"Dinner","cents":90,"people":3}));
    let nobody = json!({"what":"Taxi","cents":50,"people":0});
    desk.refuses("Split", nobody.clone(), "Division by zero");
    drop(desk);

    // A host says what to do, and moves the session if it may.
    let division = "each: cents / people";
    let fixed = SHARES.replace(division, "each: cents / max(people, 1)");
    write(&fixed);
    let Err(said) = Host::start(&app, &file, None) else {
        panic!("the session is still on the old program");
    };
    assert!(said.contains("--if-safe"), "{said}");
    let step = ["--app", text(&app), "upgrade", text(&file), "--if-safe"];
    let (ok, report) = frag(&step);
    assert!(ok && report["applied"] == true, "{report}");
    assert_eq!(report["differences"][0]["kind"], "refused", "{report}");
    // A script can say so each time.
    let (ok, report) = frag(&step);
    assert!(ok && report["applied"] == false, "{report}");

    // They can do now what failed, and a program finds its form.
    let mut desk = Desk::again(&file, now);
    let view = desk.view();
    let left = &view["unfinished"][0];
    assert_eq!(left["offer"], view["choices"][0]["offer"], "{view}");
    desk.does("Split", nobody);
    desk.verify();
    drop(desk);

    // Here somebody has to look first, because a past decision is refused.
    let rule = "    bills.insert(";
    let strict = "    require cents < 60 else \"Too much.\"\n    bills.insert(";
    write(&fixed.replace(rule, strict));
    let before = std::fs::read(&file).unwrap();
    let (ok, report) = frag(&step);
    assert!(!ok && report["applied"] == false, "{report}");
    let Err(said) = Host::with(&app, &file, None, &["--upgrade"]) else {
        panic!("nobody looked at what changes");
    };
    assert!(said.contains("decisions would change"), "{said}");
    assert_eq!(std::fs::read(&file).unwrap(), before, "nothing changed");

    // Other rows than people got are a reason to look too.
    write(
        &fixed
            .replace("each: cents /", "each: 1 + cents /")
            .replace("Dinner 20", "Dinner 21"),
    );
    let (ok, report) = frag(&step);
    assert!(!ok && report["applied"] == false, "{report}");

    let words = fixed.replace("page \"Shares\"", "page \"Our shares\"");
    write(&words);
    let host = Host::with(&app, &file, None, &["--upgrade"]).unwrap();
    let (status, view) = host.post("", &json!({"op":"view"}));
    assert_eq!((status, &view["at"]), (200, &json!(4)), "{view}");
    drop(host);
    drop(Host::with(&app, &file, None, &["--upgrade"]).unwrap());
    assert_eq!(Database::versions(&file).unwrap().len(), 3);
}
