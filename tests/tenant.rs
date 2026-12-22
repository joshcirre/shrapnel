//! A customer runs the same app with a rule of their own.
mod support;
use serde_json::json;
use shrapnel::room::{Role, storage::Database};
use std::fs;
use support::*;

#[test]
fn a_customers_version_travels_with_the_base_app() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("northwind.sqlite");
    let (base, v2) = (example("refunds.shr"), example("v2/refunds.shr"));
    let mut session = Session::new(&file, &example("northwind.shr"));
    session.refund("Lee", 1, 40).unwrap_err();
    session.request("Lee", 1, 40);
    session.approve("Ana");
    drop(session);

    // The base app brings their rules along. Losing them takes their name.
    let plain = ["--app", text(&base), "upgrade", text(&file)];
    fails(&plain, "already runs this program");
    let left = approve(&[&plain[..], &["--leave", "Northwind"]].concat());
    assert_eq!(left["leaves"]["name"], "Northwind");
    let allowed = &left["differences"][0];
    assert_eq!(
        (&allowed["kind"], &allowed["allowed"]),
        (&json!("refused"), &json!(true))
    );

    // Their file puts them back, and the versions say who ran what.
    let custom = example("northwind.shr");
    let back = approve(&["--app", text(&custom), "upgrade", text(&file)]);
    assert_eq!(back["returns_to"], 1);
    let (_, report) = frag(&["versions", text(&file)]);
    let names: Vec<_> = report["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|version| version["tenant"]["name"].as_str())
        .collect();
    assert_eq!(names, [Some("Northwind"), None, Some("Northwind")]);
    let (_, source) = frag(&["versions", text(&file), "--source", "1"]);
    assert_eq!(
        source.as_str().unwrap(),
        fs::read_to_string(&custom).unwrap()
    );

    // A new base reaches them with their own rule still in place.
    let rollout = ["--app", text(&v2), "rollout", text(&file)];
    let moved = approve(&[&rollout[..], &["--accept-untried"]].concat());
    assert_eq!(moved["moved"], 1, "{moved}");
    assert_eq!(
        moved["sessions"][0]["report"]["tenant"]["name"],
        "Northwind"
    );
    let mut db = Session {
        db: Database::open(&file, Database::read_image(&file).unwrap()).unwrap(),
        at: 5,
    };
    assert_eq!(db.refund("Lee", 2, 40).unwrap_err()["error"], SECOND);
    let error = db.refund("Lee", 1, 1).unwrap_err();
    assert_eq!(error["error"], "That is more than Mina paid.");
    assert_eq!(Database::verify(&file).unwrap()["upgrades"], 3);
}

#[test]
fn customize_starts_from_the_base_apps_own_answers() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("refunds.shr");
    fs::copy(example("refunds.shr"), &base).unwrap();
    fs::copy(
        example("refunds.seed.json"),
        dir.path().join("refunds.seed.json"),
    )
    .unwrap();
    let args = ["--app", text(&base), "customize", "Contoso"];
    let (ok, report) = frag(&args);
    assert!(ok, "{report}");
    let file = dir.path().join("contoso.shr");
    let start = fs::read_to_string(&file).unwrap();
    assert!(start.contains("//     return dollars > 100"), "{start}");
    assert!(start.contains("// drill \"A small refund"), "{start}");
    fails(&args, "already exists");
    fails(
        &["--app", text(&base), "customize", "Acme Corp"],
        "one word",
    );

    // A copy of the base's answer would miss every later change to it.
    let rule = "fn needs_second(dollars: Int) -> Bool:\n    return dollars > 100\n";
    let copy = format!("tenant Contoso of refunds\n\n{rule}");
    fs::write(&file, copy.replace("> 100", "  >  100")).unwrap();
    let (ok, report) = frag(&["test", text(&file)]);
    assert!(
        !ok && report.to_string().contains("Delete it here"),
        "{report}"
    );
    fs::write(&file, copy.replace("> 100", "> 50")).unwrap();
    let (ok, report) = frag(&["test", text(&file)]);
    assert!(ok, "{report}");

    // Their rule can break a drill of the app that is theirs to replace.
    fs::write(&file, copy.replace("> 100", "> 10")).unwrap();
    let (ok, report) = frag(&["test", text(&file)]);
    let hint = "write Contoso's own in their file";
    assert!(!ok && report.to_string().contains(hint), "{report}");
    fs::write(&file, copy.replace("> 100", "> 50")).unwrap();
    fails(
        &["--app", text(&file), "customize", "Sub"],
        "already a customer's file",
    );
}

#[test]
fn a_fix_that_cannot_reach_a_customer_holds_them() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("northwind.sqlite");
    let mut session = Session::new(&file, &example("northwind.shr"));
    session.refund("Lee", 1, 20).unwrap();
    drop(session);
    // Only the function they replaced changes, so their program stays equal.
    let fixed = variant(dir.path(), "refunds", |source| {
        source.replace("dollars > 100", "dollars > 50")
    });
    let args = ["--app", text(&fixed), "rollout", text(&file)];
    let (ok, report) = frag(&args);
    assert!(!ok, "{report}");
    let row = &report["sessions"][0];
    assert_eq!(row["status"], "held");
    assert_eq!(
        row["reasons"],
        json!(["the base changed needs_second, which this customer replaced"])
    );
    let (ok, read) = frag(&["--app", text(&fixed), "upgrade", text(&file)]);
    assert!(ok, "{read}");
    assert_eq!(read["tenant"]["overtaken"], json!(["needs_second"]));

    // Somebody looked, so the same release does not hold them again.
    let moved = approve(&[&args[..], &["--accept", "northwind"]].concat());
    assert_eq!(moved["moved"], 1, "{moved}");
    let (ok, again) = frag(&args);
    assert!(ok);
    assert_eq!(again["sessions"][0]["status"], "current");
    assert_eq!(Database::verify(&file).unwrap()["upgrades"], 1);
}

#[test]
fn a_fix_counts_wherever_it_stands_on_the_line() {
    let shop = |line: &str| {
        format!(
            r#"app Shop

table orders {{ id: Int, total: Int }}

fn link(host: Text) -> Text:
    return host

open fn label(total: Int) -> Text:
    return {line}

pub(web) spark pay(id: Int):
    needs orders.write
    orders.update(id, total: 0)

page "Shop":
    needs orders.read
    for o in orders:
        text label(o.total)
        button "Pay" -> pay(o.id)
"#
        )
    };
    let customer =
        "tenant North of shop\n\nfn label(total: Int) -> Text:\n    return \"N {total}\"\n";
    for (was, now, status) in [
        (
            r#""{link("http://x")} owes {total}""#,
            r#""{link("http://x")} owes {total * 2}""#,
            "held",
        ),
        (
            r#""http://x owes {total}""#,
            r#""http://x owes {total * 2}""#,
            "held",
        ),
        (
            r#"raw "{" + "a // {total}""#,
            r#"raw "{" + "a // {total * 2}""#,
            "held",
        ),
        (
            r#""{link("//")} {total}" // Once"#,
            r#""{link("//")} {total}" // Twice"#,
            "current",
        ),
        (
            r#"raw "a { b" // Once"#,
            r#"raw "a { b" // Twice"#,
            "current",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, source: &str| {
            let file = dir.path().join(name);
            fs::write(&file, source).unwrap();
            fs::write(
                file.with_extension("seed.json"),
                r#"{"orders":[{"id":1,"total":20}]}"#,
            )
            .unwrap();
            file
        };
        write("shop.shr", &shop(was));
        let file = dir.path().join("north.sqlite");
        let mut session = Session::new(&file, &write("north.shr", customer));
        session
            .act("Lee", &json!({"kind":"choose","choice":"pay"}))
            .unwrap();
        drop(session);
        fs::create_dir(dir.path().join("v2")).unwrap();
        let fixed = write("v2/shop.shr", &shop(now));
        let (_, report) = frag(&["--app", text(&fixed), "rollout", text(&file)]);
        assert_eq!(report["sessions"][0]["status"], status, "{now}: {report}");
    }
}

#[test]
fn leaving_works_even_when_the_base_took_up_their_rule() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("northwind.sqlite");
    drop(Session::new(&file, &example("northwind.shr")));
    let same = variant(dir.path(), "refunds", |source| {
        undrilled(&source).replace("dollars > 100", "dollars > 25")
    });
    let open = ["--app", text(&same), "--db", text(&file), "serve", "--demo"];
    fails(&open, "runs Northwind's version");
    let leave = ["--leave", "Northwind"];
    let left = approve(&[&["--app", text(&same), "upgrade", text(&file)][..], &leave].concat());
    assert_eq!(left["applied"], true, "{left}");
    assert!(Database::read_image(&file).unwrap().tenant.is_none());
    drop(Session::new(&file, &same));
}

#[test]
fn a_customer_starts_with_their_own_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    let base = variant(dir.path(), "refunds", |source| source);
    let custom = path("northwind.shr");
    fs::copy(example("northwind.shr"), &custom).unwrap();
    // None of the drills could run on these.
    let rows = r#"{"orders":[{"id":70,"buyer":"Ines","paid":90,"refunded":0}]}"#;
    fs::write(path("northwind.seed.json"), rows).unwrap();
    let (ok, report) = frag(&["test", text(&custom), "--json"]);
    assert!(ok, "{report}");
    assert_eq!(report["suites"][0]["tests"].as_array().unwrap().len(), 4);
    let file = path("northwind.sqlite");
    let mut session = Session::new(&file, &custom);
    session.refund("Lee", 1, 40).unwrap_err();
    session.refund("Lee", 1, 20).unwrap();
    drop(session);

    // A release with the same rules has nothing to move, whatever its rows.
    let (ok, report) = frag(&["--app", text(&base), "rollout", text(&file)]);
    assert!(ok, "{report}");
    assert_eq!(report["sessions"][0]["status"], "current");
    let release = ["--app", text(&example("v2/refunds.shr")), "rollout"].map(str::to_owned);
    let release: Vec<_> = release.iter().map(String::as_str).collect();
    let moved = approve(&[&release[..], &[text(&file), "--accept-untried"]].concat());
    assert_eq!(moved["moved"], 1, "{moved}");
    let mut session = Session {
        db: Database::open(&file, Database::read_image(&file).unwrap()).unwrap(),
        at: 2,
    };
    let view = session.view("Lee", Role::Reviewer);
    assert!(view["elements"].to_string().contains("Ines"), "{view}");
    assert_eq!(
        session.refund("Lee", 1, 60).unwrap_err()["error"],
        SECOND,
        "their own rule is still in place"
    );

    // Rows that do not fit are the customer's problem to hear about.
    fs::write(path("northwind.seed.json"), r#"{"orders":[{"id":1}]}"#).unwrap();
    let (ok, report) = frag(&["test", text(&custom), "--json"]);
    assert!(
        !ok && report.to_string().contains("northwind.seed.json"),
        "{report}"
    );
}
