//! Reports have to show what a person needs before they approve a move.
mod support;
use serde_json::{Value, json};
use shrapnel::room::storage::Database;
use std::{
    fs,
    path::{Path, PathBuf},
};
use support::*;

/// Lee refunds Mina, then Priya. Sam refunds Mina again.
fn busy(file: &Path) {
    let mut session = Session::new(file, &example("refunds.shr"));
    session.refund("Lee", 1, 40).unwrap();
    session.refund("Lee", 3, 20).unwrap();
    session.refund("Sam", 1, 40).unwrap();
}

/// Every order starts with one more column.
fn grow(app: PathBuf, column: &str) -> PathBuf {
    let seed = fs::read_to_string(example("refunds.seed.json")).unwrap();
    let seed = seed.replace("\"refunded\":0", &format!("\"refunded\":0,{column}"));
    fs::write(app.with_extension("seed.json"), seed).unwrap();
    app
}

fn rollout(app: &Path, file: &Path, more: &[&str]) -> Value {
    frag(&[&["--app", text(app), "rollout", text(file)], more].concat()).1["sessions"][0].clone()
}

#[test]
fn a_change_that_needs_two_decisions_to_show_holds_a_session() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("live.sqlite");
    busy(&file);
    // Each refund remembers its amount for the next one to trip over.
    let bonus = |name: &str, change: [&str; 2]| {
        let app = variant(dir.path(), name, |source| {
            undrilled(&source)
                .replace("refunded: Int }", "refunded: Int, bonus: Int }")
                .replace("refunded: o.refunded + dollars)", change[0])
                .replacen("Card.refund(order, dollars)", change[1], 1)
        });
        grow(app, "\"bonus\":0")
    };
    let writes = "refunded: o.refunded + dollars, bonus: dollars)";
    let fill = ["--fill", "orders.bonus=0"];
    let pays = bonus("pays", [writes, "Card.refund(order, dollars + o.bonus)"]);
    let row = rollout(&pays, &file, &fill);
    // The request was never tried either.
    let together = json!([
        "untried changes",
        "the same decisions together would end differently"
    ]);
    assert_eq!(
        (&row["status"], &row["reasons"]),
        (&json!("held"), &together)
    );
    let report = &row["report"];
    assert_eq!(report["differences"], json!([]));
    let later = &report["if_it_had_always_run"][0]["decisions"];
    assert_eq!(later.as_array().unwrap().len(), 1, "{later}");
    assert_eq!(
        (&later[0]["seq"], &later[0]["actor"]),
        (&json!(3), &json!("Sam"))
    );
    assert_eq!(later[0]["effects"]["new"][0]["args"]["dollars"], 80);

    let sums = "refunded: o.refunded + dollars + o.bonus, bonus: dollars)";
    let row = rollout(
        &bonus("sums", [sums, "Card.refund(order, dollars)"]),
        &file,
        &fill,
    );
    assert_eq!(
        (&row["status"], &row["reasons"]),
        (&json!("held"), &together)
    );

    // Once per order. The second refund of the same order shows it.
    let once = variant(dir.path(), "once", |source| {
        undrilled(&source)
            .replace("refunded: Int }", "refunded: Int, times: Int }")
            .replace(
                "refunded: o.refunded + dollars)",
                "refunded: o.refunded + dollars, times: o.times + 1)",
            )
            .replace(
                "    require dollars > 0",
                "    require o.times < 1 else \"Already refunded.\"\n    require dollars > 0",
            )
    });
    let once = grow(once, "\"times\":0");
    let row = rollout(&once, &file, &["--fill", "orders.times=0"]);
    assert!(row["reasons"].to_string().contains("together"), "{row}");
    let ending = &row["report"]["if_it_had_always_run"][0];
    assert_eq!(ending["decisions"][0]["blocked"], "Already refunded.");
    assert_eq!(ending["refused"], 1);

    // Only the new column fills up, which is what it is for.
    let row = rollout(
        &bonus("counts", [writes, "Card.refund(order, dollars)"]),
        &file,
        &fill,
    );
    assert_eq!(row["reasons"], json!(["untried changes"]), "{row}");
    let ending = &row["report"]["if_it_had_always_run"][0];
    assert_eq!(ending["rows"][0]["is_new"], true);
}

#[test]
fn a_code_is_for_one_file_and_one_report() {
    let dir = tempfile::tempdir().unwrap();
    let (file, copy) = (
        dir.path().join("live.sqlite"),
        dir.path().join("copy.sqlite"),
    );
    busy(&file);
    fs::copy(&file, &copy).unwrap();
    let v2 = example("v2/refunds.shr");
    let args = ["--app", text(&v2), "upgrade"];
    let (_, preview) = frag(&[&args[..], &[text(&file)]].concat());
    let code = preview["approve"].as_str().unwrap();
    let other = [&args[..], &[text(&copy), "--approve", code]].concat();
    fails(&other, "Preview the upgrade again");
    // The same rules, but the report points at other lines.
    let moved = variant(dir.path(), "moved", |_| {
        let source = fs::read_to_string(&v2).unwrap();
        source.replace("\ntable", "\n// Orders.\ntable")
    });
    let args = [
        "--app",
        text(&moved),
        "upgrade",
        text(&file),
        "--approve",
        code,
    ];
    fails(&args, "Preview the upgrade again");
}

#[test]
fn a_customers_history_names_the_right_version_and_notices_a_swapped_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("northwind.sqlite");
    drop(Session::new(&file, &example("northwind.shr")));
    // Northwind replaced this rule, so all of these run the same program.
    for dollars in [50, 60, 70] {
        let base = variant(dir.path(), &format!("at{dollars}"), |source| {
            undrilled(&source).replace("dollars > 100", &format!("dollars > {dollars}"))
        });
        let moved = approve(&["--app", text(&base), "upgrade", text(&file)]);
        assert!(moved["returns_to"].is_null(), "{moved}");
    }
    let back = approve(&["revert", text(&file), "--to", "3"]);
    assert_eq!(back["returns_to"], 3);
    let mut session = Session {
        db: Database::open(&file, Database::read_image(&file).unwrap()).unwrap(),
        at: 4,
    };
    let history = session.view("Ana", shrapnel::room::Role::Reviewer)["history"].to_string();
    assert!(
        history.contains("Returned the app to version 3"),
        "{history}"
    );
    drop(session);

    let disk = rusqlite::Connection::open(&file).unwrap();
    let swap = "UPDATE session SET image=(SELECT image FROM versions WHERE n=1)";
    disk.execute_batch(swap).unwrap();
    let error = Database::verify(&file).unwrap_err().to_string();
    assert!(
        error.contains("do not end at the current program"),
        "{error}"
    );
    let swap = "UPDATE session SET image=(SELECT image FROM versions WHERE n=4);
        UPDATE versions SET image=(SELECT image FROM versions WHERE n=1) WHERE n=3";
    disk.execute_batch(swap).unwrap();
    let error = Database::verify(&file).unwrap_err().to_string();
    assert!(
        error.contains("not the one this session moved from"),
        "{error}"
    );
}

#[test]
fn a_review_that_goes_away_does_not_hide_a_refusal() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("live.sqlite");
    let mut session = Session::new(&file, &example("refunds.shr"));
    session.refund("Lee", 2, 180).unwrap_err();
    session.request("Lee", 2, 180);
    session.approve("Ana");
    drop(session);
    let direct = variant(dir.path(), "direct", |source| {
        let (top, rest) = source.split_once("draft request").unwrap();
        let rest = rest.replacen("dollars > 0", "dollars > 200", 1);
        undrilled(&format!("{top}spark request{rest}"))
    });
    let (_, report) = frag(&["--app", text(&direct), "upgrade", text(&file)]);
    let differences = report["differences"].as_array().unwrap();
    assert_eq!(differences.len(), 1, "{report}");
    assert_eq!(differences[0]["action"], "request");
    assert_eq!(differences[0]["blocked"], "Refund at least one dollar.");
    assert_eq!(report["if_it_had_always_run"][0]["refused"], 1);

    // Asking for a review is not the same as going through.
    let asks = variant(dir.path(), "asks", |source| {
        let rule = "    require not needs_second(dollars) else";
        let lines = source.lines().filter(|line| !line.starts_with(rule));
        let source = lines.collect::<Vec<_>>().join("\n") + "\n";
        undrilled(&source).replace("spark refund", "draft refund")
    });
    let args = ["--app", text(&asks), "upgrade", text(&file)];
    let (_, report) = frag(&args);
    let first = &report["differences"][0];
    assert_eq!(
        (&first["allowed"], &first["waits"]),
        (&json!(true), &json!(true))
    );
    assert!(first["effects"].is_null(), "{first}");
    let (_, page) = frag(&[&args[..], &["--text"]].concat());
    let page = page.as_str().unwrap();
    assert!(
        page.contains("and would wait for a second person"),
        "{page}"
    );
}

#[test]
fn a_number_that_leaves_the_page_holds_a_session() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("live.sqlite");
    busy(&file);
    let quiet = variant(dir.path(), "quiet", |source| {
        let lines = source.lines().filter(|line| !line.contains("metric"));
        undrilled(&(lines.collect::<Vec<_>>().join("\n") + "\n"))
    });
    let row = rollout(&quiet, &file, &[]);
    assert_eq!(row["reasons"], json!(["numbers on the page would change"]));
    assert_eq!(
        row["report"]["numbers_today"][0]["metrics"],
        json!([{"metric":"Refunded","recorded":100,"gone":true}])
    );
}

#[test]
fn a_renamed_choice_can_be_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("live.sqlite");
    let tier = |name: &str, second: &str| {
        let app = variant(dir.path(), name, |source| {
            undrilled(&source)
                .replace(
                    "\ntable",
                    &format!("\nenum Tier {{ Silver, {second} }}\ntable"),
                )
                .replace("refunded: Int }", "refunded: Int, tier: Tier }")
        });
        grow(app, &format!("\"tier\":\"{second}\""))
    };
    Session::new(&file, &tier("gold", "Gold"))
        .refund("Lee", 1, 40)
        .unwrap();
    let app = tier("platinum", "Platinum");
    let args = ["--app", text(&app), "upgrade", text(&file)];
    fails(
        &args,
        "has tier \"Gold\", and the new program only knows Platinum, Silver",
    );
    let fill = "orders.tier=\"Platinum\"";
    let moved = approve(&[&args[..], &["--drop", "orders.tier", "--fill", fill]].concat());
    assert_eq!(moved["applied"], true);
    assert_eq!(moved["differences"], json!([]), "nobody decided this");
    Database::verify(&file).unwrap();
}
