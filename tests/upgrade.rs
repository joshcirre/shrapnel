//! A session keeps its history when its program changes.
use serde_json::{Value, json};
use shrapnel::{
    language::compile,
    room::{
        Actor, Image, Role, parse_request,
        storage::Database,
        upgrade::{Fill, Fills, Plan},
    },
};
use std::path::Path;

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
