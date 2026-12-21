//! One app, many sessions, and the questions to ask before a change ships.
mod support;
use serde_json::{Value, json};
use shrapnel::room::{Role, storage::Database};
use std::fs;
use support::*;

#[test]
fn refused_attempts_are_kept_and_checked_again() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("northwind.sqlite");
    let mut session = Session::new(&file, &example("northwind.shr"));
    let error = session.refund("Lee", 1, 40).unwrap_err();
    assert_eq!(error["error"], SECOND);
    // The same attempt again, and a typo, add nothing.
    session.refund("Lee", 1, 40).unwrap_err();
    session
        .act("Lee", &json!({"kind":"choose","choice":1,"fields":{}}))
        .unwrap_err();
    session.request("Lee", 1, 40);
    session.approve("Ana");
    assert_eq!(session.at, 2);

    let view = session.view("Ana", Role::Reviewer);
    let refused = view["refused"].as_array().unwrap();
    assert_eq!(refused.len(), 1, "{view}");
    assert_eq!(refused[0]["reason"], SECOND);
    assert_eq!(refused[0]["actor"]["id"], "Lee");
    // Someone who only watches does not see another person's attempts.
    assert!(session.view("Kim", Role::Observer)["refused"].is_null());
    drop(session);

    let v2 = example("v2/refunds.shr");
    let (_, report) = frag(&[
        "--app",
        text(&v2),
        "upgrade",
        text(&file),
        "--leave",
        "Northwind",
    ]);
    assert_eq!(report["refusals_checked"], 1, "{report}");
    // A download has only decisions, so its report never counts attempts.
    assert!(Database::verify(&file).unwrap()["refused_attempts"].is_null());
    let disk = rusqlite::Connection::open(&file).unwrap();
    disk.execute_batch("UPDATE refusals SET refusal=replace(refusal,'second','third')")
        .unwrap();
    let error = format!("{:#}", Database::verify(&file).unwrap_err());
    assert!(error.contains("Refused attempt 1"), "{error}");
}

#[test]
fn a_rollout_moves_what_is_safe_and_holds_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let (base, v2) = (example("refunds.shr"), example("v2/refunds.shr"));
    let file = |name: &str| dir.path().join(format!("{name}.sqlite"));
    let mut quiet = Session::new(&file("quiet"), &base);
    quiet.refund("Sam", 1, 10).unwrap();
    drop(quiet);
    let mut twice = Session::new(&file("twice"), &base);
    twice.refund("Sam", 1, 40).unwrap();
    twice.refund("Sam", 1, 40).unwrap();
    drop(twice);

    let folder = text(dir.path());
    let args = ["--app", text(&v2), "rollout", folder];
    let status = |report: &Value| -> Vec<String> {
        let rows = report["sessions"].as_array().unwrap().iter();
        rows.map(|row| row["status"].as_str().unwrap().into())
            .collect()
    };
    let (ok, preview) = frag(&args);
    assert!(!ok);
    assert_eq!(status(&preview), ["held", "held"]);
    assert_eq!(
        preview["sessions"][0]["reasons"],
        json!(["untried changes"])
    );
    let change = &preview["sessions"][1]["report"]["differences"][0];
    assert_eq!(change["blocked"], "That is more than Mina paid.");

    // A code for one set of choices does not cover another.
    let code = preview["approve"].as_str().unwrap();
    fails(
        &[&args[..], &["--accept", "twice", "--approve", code]].concat(),
        "Preview the rollout again",
    );
    fails(&[&args[..], &["--accept", "thrice"]].concat(), "no session");

    let first = approve(&[&args[..], &["--accept-untried"]].concat());
    assert_eq!(status(&first), ["moved", "held"]);
    // Running it again picks up where it stopped.
    let second = approve(&[&args[..], &["--accept", "twice"]].concat());
    assert_eq!(status(&second), ["current", "moved"]);
    assert_eq!(second["held"], 0);
    for name in ["quiet", "twice"] {
        assert_eq!(Database::verify(&file(name)).unwrap()["verified"], true);
    }
}

#[test]
fn reports_separate_a_new_outcome_from_an_old_one_coming_back() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("live.sqlite");
    let source = fs::read_to_string(example("refunds.shr")).unwrap();
    let strict = source
        .replace("dollars > 100", "dollars > 20")
        .replace("human refund(1, 40)", "human refund(1, 20)")
        .replace("\"Refunded\" == 40", "\"Refunded\" == 20");
    let seed = fs::read_to_string(example("refunds.seed.json")).unwrap();
    let (old, new) = pair(dir.path(), &source, &strict, &seed);
    let mut session = Session::new(&file, &old);
    session.refund("Sam", 1, 40).unwrap();
    session.refund("Sam", 3, 10).unwrap();
    drop(session);

    let report = approve(&["--app", text(&new), "upgrade", text(&file)]);
    assert_eq!(report["differences"][0]["blocked"], SECOND);
    assert_eq!(report["differences"].as_array().unwrap().len(), 1);
    // Carried forward, the first refund never happens.
    let ending = &report["if_it_had_always_run"][0];
    assert_eq!(
        ending["metrics"],
        json!([{"metric":"Refunded","recorded":50,"new":10}])
    );
    assert_eq!(ending["refused"], 1);

    // The way back agrees with what people first saw, so it is not news.
    let (ok, back) = frag(&["revert", text(&file)]);
    assert!(ok, "{back}");
    assert_eq!(back["returns_to"], 1);
    assert_eq!(back["differences"], json!([]));
    assert_eq!(back["restored"].as_array().unwrap().len(), 1);
    let report = approve(&["revert", text(&file)]);
    assert_eq!(report["applied"], true);
    fails(&["revert", text(&file), "--to", "3"], "from 1 to 2");
}

#[test]
fn a_code_covers_one_file_and_everything_that_was_in_the_report() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("a.sqlite"), dir.path().join("b.sqlite"));
    let mut session = Session::new(&a, &example("refunds.shr"));
    session.refund("Sam", 1, 40).unwrap();
    session.refund("Sam", 1, 40).unwrap();
    drop(session);
    fs::copy(&a, &b).unwrap();
    let v2 = example("v2/refunds.shr");
    let args = ["--app", text(&v2), "rollout", text(dir.path()), "--accept"];
    let (_, preview) = frag(&[&args[..], &["a"]].concat());
    let code = preview["approve"].as_str().unwrap();
    // The other customer has the very same history.
    fails(
        &[&args[..], &["b", "--approve", code]].concat(),
        "Preview the rollout again",
    );

    // An attempt that changed no row can still change what the report says.
    let args = ["--app", text(&v2), "upgrade", text(&a)];
    let (_, preview) = frag(&args);
    let mut session = Session::new(&a, &example("refunds.shr"));
    session.at = 2;
    session.refund("Lee", 2, 180).unwrap_err();
    drop(session);
    let code = preview["approve"].as_str().unwrap();
    fails(
        &[&args[..], &["--approve", code]].concat(),
        "Preview the upgrade again",
    );

    let disk = rusqlite::Connection::open(&b).unwrap();
    disk.execute_batch("DELETE FROM turns WHERE seq=1").unwrap();
    let base = example("refunds.shr");
    let (ok, report) = frag(&["--app", text(&base), "rollout", text(&b)]);
    assert!(!ok);
    assert_eq!(report["sessions"][0]["status"], "failed");
}

#[test]
fn a_new_review_step_is_a_difference_in_both_directions() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("live.sqlite");
    let direct = variant(dir.path(), "direct", |source| source);
    let reviewed = variant(dir.path(), "reviewed", |source| {
        undrilled(&source).replace("spark refund", "draft refund")
    });
    let mut session = Session::new(&file, &direct);
    session.refund("Lee", 1, 40).unwrap();
    session.request("Lee", 3, 20);
    session.approve("Ana");
    drop(session);

    let report = approve(&["--app", text(&reviewed), "upgrade", text(&file)]);
    let differences = report["differences"].as_array().unwrap();
    assert_eq!(differences.len(), 1, "{report}");
    assert_eq!(differences[0]["waits"], true);
    let ending = &report["if_it_had_always_run"][0];
    // Nobody approved Lee's refund. Ana did approve the request.
    assert_eq!(ending["metrics"][0]["new"], 20);
    assert_eq!(ending["waiting"], 1);

    let loose = variant(dir.path(), "loose", |source| {
        undrilled(&source).replace("web, agent) draft request", "web, agent) spark request")
    });
    let (_, report) = frag(&["--app", text(&loose), "upgrade", text(&file)]);
    let waits: Vec<_> = report["differences"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| (&item["action"], &item["waits"]))
        .collect();
    assert_eq!(waits, [(&json!("request"), &json!(false))], "{report}");
    assert_eq!(report["restored"][0]["waits"], false);
}

#[test]
fn a_new_column_is_never_reported_as_coming_back() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("live.sqlite");
    let base = example("refunds.shr");
    let bonus = |times: i64| {
        let app = variant(dir.path(), &format!("bonus{times}"), |source| {
            source
                .replace("refunded: Int }", "refunded: Int, bonus: Int }")
                .replace(
                    "o.refunded + dollars)",
                    &format!("o.refunded + dollars, bonus: o.bonus + {times})"),
                )
        });
        let seed = fs::read_to_string(example("refunds.seed.json")).unwrap();
        fs::write(
            app.with_extension("seed.json"),
            seed.replace("\"refunded\":0", "\"refunded\":0,\"bonus\":0"),
        )
        .unwrap();
        app
    };
    Session::new(&file, &base).refund("Sam", 1, 40).unwrap();
    let (once, twice) = (bonus(1), bonus(2));
    let fill = ["--fill", "orders.bonus=0"];
    let report = approve(&[&["--app", text(&once), "upgrade", text(&file)][..], &fill].concat());
    assert_eq!(report["new_writes"], json!({"orders.bonus":1}));
    assert_eq!(report["differences"], json!([]));
    let (_, report) = frag(&["--app", text(&twice), "upgrade", text(&file)]);
    assert_eq!(report["restored"], json!([]), "{report}");
    assert_eq!(report["differences"][0]["rows"][0]["new"], 2);
}

#[test]
fn a_withheld_capability_comes_back_only_when_someone_lists_it() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("live.sqlite");
    let app = |name: &str, limit: &str| {
        variant(dir.path(), name, |source| {
            undrilled(&source).replace("dollars > 100", limit)
        })
    };
    let (one, two, three) = (
        app("one", "dollars > 100"),
        app("two", "dollars > 120"),
        app("three", "dollars > 140"),
    );
    Session::new(&file, &one).refund("Sam", 1, 40).unwrap();
    let only = ["--allow", "orders.read,orders.write"];
    let [two, three] = [&two, &three].map(|app| ["--app", text(app), "upgrade", text(&file)]);
    approve(&[&only[..], &two].concat());
    fails(&three, "started without Card.refund");
    let all = ["--allow", "orders.read,orders.write,Card.refund"];
    let (ok, report) = frag(&[&all[..], &three].concat());
    assert!(ok, "{report}");
    assert_eq!(report["new_capabilities"], json!(["Card.refund"]));
    // So does choosing a version that had it.
    let (ok, report) = frag(&["revert", text(&file)]);
    assert!(ok, "{report}");
    assert_eq!(report["new_capabilities"], json!(["Card.refund"]));
}

#[test]
fn rows_can_be_left_behind_and_stay_in_the_past() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("live.sqlite");
    let source = fs::read_to_string(example("refunds.shr")).unwrap();
    let seed = fs::read_to_string(example("refunds.seed.json")).unwrap();
    let noted = source
        .replace(
            "refunded: Int }",
            "refunded: Int, note: Text }\ntable memos { id: Int }",
        )
        .replace("text \"Paid", "text \"{o.note} Paid");
    let more = seed
        .replace("\"refunded\":0", "\"refunded\":0,\"note\":\"vip\"")
        .replace("]}", "],\"memos\":[{\"id\":7}]}");
    let (old, new) = pair(dir.path(), &noted, &source, &more);
    fs::write(dir.path().join("new.seed.json"), &seed).unwrap();
    Session::new(&file, &old).refund("Sam", 1, 40).unwrap();

    let args = ["--app", text(&new), "upgrade", text(&file)];
    // Everything is asked for at once.
    fails(&args, "--drop memos --drop orders.note");
    let drops = ["--drop", "memos", "--drop", "orders.note"];
    fails(
        &[&args[..], &drops, &["--drop", "orders"]].concat(),
        "orders",
    );
    let report = approve(&[&args[..], &drops].concat());
    assert_eq!(report["dropped"]["memos"]["main"], 1);
    assert_eq!(report["differences"], json!([]));

    let mut session = Session::new(&file, &new);
    let then = json!({"op":"view","at":1});
    let view = session.send("Sam", Role::Reviewer, &then).unwrap();
    assert!(view["elements"].to_string().contains("vip"), "{view}");
    drop(session);
    let renamed = variant(dir.path(), "renamed", |source| {
        source.replace("paid", "price")
    });
    fs::write(
        renamed.with_extension("seed.json"),
        seed.replace("paid", "price"),
    )
    .unwrap();
    fails(
        &["--app", text(&renamed), "upgrade", text(&file)],
        "Add --drop orders.paid --fill orders.price=@paid",
    );
    // Coming back needs a value for the column, and gets the table's seed.
    fails(&["revert", text(&file)], "--fill 'orders.note=\"\"'");
    let back = approve(&["revert", text(&file), "--fill", "orders.note=\"\""]);
    assert_eq!(back["new_tables"]["memos"], 1);
    assert_eq!(Database::verify(&file).unwrap()["upgrades"], 2);
}

#[test]
fn a_history_that_never_reached_the_new_code_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let source = fs::read_to_string(example("refunds.shr")).unwrap();
    let seed = fs::read_to_string(example("refunds.seed.json")).unwrap();
    let mut seen = vec![];
    for (n, new) in [
        // Ran, and gave the same answer every time.
        source.replace("dollars > 100", "dollars > 120"),
        // Half of it was decided by the other half.
        source.replace(
            "require dollars > 0 else \"Refund at least one dollar.\"\n    require not",
            "require dollars > 0 and dollars != 13 else \"Refund at least one dollar.\"\n    require not",
        ),
        // A rule nobody has broken yet.
        source.replace(
            "    emit Card.refund(order, dollars)",
            "    require o.paid > 5 else \"Too small.\"\n    emit Card.refund(order, dollars)",
        ),
    ]
    .iter()
    .enumerate()
    {
        let folder = dir.path().join(n.to_string());
        fs::create_dir(&folder).unwrap();
        let (old, new) = pair(&folder, &source, new, &seed);
        let file = folder.join("live.sqlite");
        let mut session = Session::new(&file, &old);
        session.refund("Sam", 1, 0).unwrap_err();
        session.refund("Sam", 1, 40).unwrap();
        drop(session);
        let (_, report) = frag(&["--app", text(&new), "upgrade", text(&file)]);
        assert_eq!(report["differences"], json!([]), "{report}");
        seen.push(report["untested"][0]["seen"].as_str().unwrap().to_owned());
    }
    assert_eq!(
        seen,
        [
            "same answer as before every time",
            "`dollars != 13` was always true",
            "never refused anyone"
        ]
    );
}

#[test]
fn a_renamed_column_keeps_its_values_or_the_report_says_what_is_lost() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("live.sqlite");
    let base = variant(dir.path(), "base", |source| source);
    let renamed = variant(dir.path(), "renamed", |source| {
        undrilled(&source)
            .replace("refunded: Int", "returned: Int")
            .replace("refunded:", "returned:")
            .replace(".refunded", ".returned")
            .replace("(refunded)", "(returned)")
    });
    let seed = fs::read_to_string(example("refunds.seed.json")).unwrap();
    let seed = seed.replace("refunded", "returned");
    fs::write(renamed.with_extension("seed.json"), seed).unwrap();
    Session::new(&file, &base).refund("Sam", 1, 40).unwrap();

    let args = ["--app", text(&renamed), "upgrade", text(&file)];
    fails(
        &args,
        "--drop orders.refunded --fill orders.returned=@refunded",
    );
    let args = [&args[..], &["--drop", "orders.refunded", "--fill"]].concat();
    let (_, lost) = frag(&[&args[..], &["orders.returned=0"]].concat());
    let numbers = json!([{"metric":"Refunded","recorded":40,"new":0}]);
    assert_eq!(lost["numbers_today"][0]["metrics"], numbers, "{lost}");
    let kept = approve(&[&args[..], &["orders.returned=@refunded"]].concat());
    assert_eq!(kept["numbers_today"], json!([]));
    assert_eq!(kept["filled"]["orders.returned"]["copy"], "refunded");
}

#[test]
fn a_report_leaves_out_what_an_earlier_version_already_did() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("live.sqlite");
    let mut session = Session::new(&file, &example("refunds.shr"));
    session.refund("Lee", 1, 40).unwrap();
    session.refund("Sam", 1, 40).unwrap();
    drop(session);
    let v2 = example("v2/refunds.shr");
    let first = approve(&["--app", text(&v2), "upgrade", text(&file)]);
    assert_eq!(first["if_it_had_always_run"][0]["refused"], 1);

    // Nobody has been refused since, so the rule on its way out stopped nobody.
    let (_, back) = frag(&["revert", text(&file)]);
    assert_eq!(back["removed_rules"][0]["refused"], 0, "{back}");
    // A new title changes no decision on top of that.
    let retitled = variant(dir.path(), "retitled", |_| {
        let source = fs::read_to_string(&v2).unwrap();
        source.replace("title \"Refunds\"", "title \"Refund desk\"")
    });
    let (_, report) = frag(&["--app", text(&retitled), "upgrade", text(&file)]);
    assert_eq!(report["if_it_had_always_run"], json!([]), "{report}");

    let mut session = Session::new(&file, &v2);
    session.at = 3;
    session.refund("Sam", 1, 1).unwrap_err();
    drop(session);
    let (_, back) = frag(&["revert", text(&file)]);
    let counts: Vec<_> = back["removed_rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|rule| &rule["refused"])
        .collect();
    assert_eq!(counts, [1, 0], "{back}");
    assert_eq!(back["if_it_had_always_run"], json!([]), "{back}");
}
