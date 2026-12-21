//! One app, many sessions, and the questions to ask before a change ships.
mod support;
use serde_json::{Value, json};
use shrapnel::room::{Role, storage::Database};
use std::{fs, path::Path};
use support::{lending::*, *};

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

#[test]
fn a_report_finds_the_line_inside_every_kind_of_block() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("live.sqlite");
    let mut desk = LoanDesk::new(&file, own(LENDING));
    desk.done("befriend", json!({"name":"Ana"}));
    desk.lend("Drill", Some("2026-12-20"));
    desk.lend("Saw", None);
    drop(desk);
    // Nobody has ever been forgotten here, and nothing has come back.
    let edits = [
        (
            "where loan.friend == friend:",
            "where loan.friend == friend and loan.returned != none:",
        ),
        ("gone < 100", "gone < 50"),
        (
            "where loan.returned == none by due",
            "where loan.returned == none and (loan.due == none or loan.due > 2020-01-01) by due",
        ),
        ("text \"{loan.item} came", "caption \"{loan.item} came"),
        (
            "loans.update(id, returned: today())",
            "loans.update(id, returned: today(), note: none)",
        ),
        (
            "-> forget(friend.id)",
            "confirm \"Sure?\" -> forget(friend.id)",
        ),
    ];
    let source = changed(&edits);
    let new = write(dir.path(), "new", &source);
    let (_, report) = frag(&["--app", text(&new), "upgrade", text(&file)]);
    let gaps = report["untested"].as_array().unwrap();
    let line = |code: &str| source.lines().position(|line| line.contains(code)).unwrap() + 1;
    let found: Vec<_> = gaps
        .iter()
        .map(|gap| {
            (
                gap["in"].as_str().unwrap(),
                gap["line"].as_u64().unwrap(),
                gap["seen"].as_str().unwrap(),
            )
        })
        .collect();
    let at = |code: &str| line(code) as u64;
    let page = at("where loan.returned == none and");
    assert_eq!(
        found,
        [
            (
                "spark forget",
                at("where loan.friend == friend and"),
                "never ran"
            ),
            (
                "spark give_back",
                at("returned: today(), note"),
                "never ran"
            ),
            ("page Lending", page, "never left a row out"),
            (
                "page Lending",
                at("caption \"{loan.item} came"),
                "never ran"
            ),
        ],
        "{report}"
    );
    for gap in gaps {
        let code = source
            .lines()
            .nth(gap["line"].as_u64().unwrap() as usize - 1);
        assert_eq!(gap["code"], code.unwrap().trim(), "{gap}");
    }
    // One part of a condition that only went one way is quoted as typed.
    let rule = "if loan.due == none or days > 400 and loan.due + 1 * 2 < 2020-01-01:";
    let source = changed(&[("if loan.due == none:", rule)]);
    let mut desk = LoanDesk::new(&dir.path().join("more.sqlite"), own(LENDING));
    desk.done("befriend", json!({"name":"Ana"}));
    desk.lend("Drill", Some("2026-12-20"));
    desk.lend("Saw", None);
    desk.done("More time for Drill", json!({"days":7}));
    desk.done("More time for Saw", json!({"days":7}));
    let new = write(dir.path(), "more", &source);
    let (_, report) = frag(&["--app", text(&new), "upgrade", text(&desk.path)]);
    let seen: Vec<_> = report["untested"].as_array().unwrap().iter().collect();
    let seen: Vec<_> = seen
        .iter()
        .map(|gap| gap["seen"].as_str().unwrap())
        .collect();
    assert_eq!(
        seen,
        [
            "`days > 400` was always false",
            "`loan.due + 1 * 2 < 2020-01-01` was never checked"
        ],
        "{report}"
    );
}

/// What a person reads, on a day after the history.
fn read(args: &[&str]) -> String {
    let (_, said) = frag_at("2027-01-10", &[args, &["--text"]].concat());
    said.as_str().unwrap_or_else(|| panic!("{said}")).to_owned()
}

#[test]
fn dates_amounts_and_rows_that_are_gone_read_the_way_people_write_them() {
    let dir = tempfile::tempdir().unwrap();
    let mut desk = LoanDesk::new(&dir.path().join("lent.sqlite"), own(LENDING));
    desk.done("befriend", json!({"name":"Ana"}));
    desk.lend("Drill", Some("2026-12-20"));
    desk.lend("Saw", None);
    desk.done("More time for Drill", json!({"days":7}));
    desk.done("Drill is back", json!({}));
    desk.done("Delete Saw", json!({}));
    let said = |command: &str, edits: &[(&str, &str)]| {
        let new = write(dir.path(), "new", &changed(edits));
        read(&["--app", text(&new), command, text(&desk.path)])
    };
    let forever = ("due: max(loan.due, today()) + days", "due: none");
    let gone = ("loans.update(id, returned: today())", "loans.delete(id)");
    let kept = (
        "pub(web) spark remove(id: Int):\n    needs loans.write\n    loans.delete(id)",
        "pub(web) spark remove(id: Int):\n    needs loans.write\n    loans.update(id, returned: today())",
    );
    let dearer = (
        "note: note, value: value",
        "note: \"Lent\", value: value * 2",
    );
    let cases = [
        (
            forever,
            "loans #1 due 2026-12-31 → none",
            ["loans #3 due 2027-01-31", "loans #3 due none"],
        ),
        (
            gone,
            "loans #1 is gone",
            ["loans #3 with item", "no loans #3"],
        ),
        (
            kept,
            "loans #2 is there, with item \"Saw\", kind \"Tool\"",
            ["no loans #3", "loans #3 with item"],
        ),
        (
            dearer,
            "Worth out there 89.00 → 178.00",
            ["loans #3 note \"A note\"", "loans #3 note \"Lent\""],
        ),
    ];
    for (edit, line, [old, new]) in cases {
        for command in ["upgrade", "rollout"] {
            let said = said(command, &[edit]);
            assert!(said.contains(line), "{command}: {line}\n{said}");
        }
        let said = said("hunt", &[edit]);
        for (side, line) in [("old", old), ("new", new)] {
            let line = format!("{side}  goes through, {line}");
            assert!(said.contains(&line), "{line}\n{said}");
        }
    }
    // What somebody entered reads the same way.
    let said = said("upgrade", &[dearer]);
    for line in [
        "lend(due: 2026-12-20, friend: 1, item: \"Drill\", kind: \"Tool\", note: none,",
        "loans #1 note none → \"Lent\"",
    ] {
        assert!(said.contains(line), "{line}\n{said}");
    }
    assert!(
        !said.contains("null") && !said.contains("nothing"),
        "{said}"
    );
}

const JARS: &str = r#"
app Pantry
table jars { id: Int, name: Text, grams: Int }

pub(web) spark add(name: Text, grams: Int):
    needs jars.write
    jars.insert(name: name, grams: grams)

pub(web) spark empty(jar: Int):
    needs jars.write
    jars.update(jar, grams: 0)

page "Pantry":
    needs jars.read
    metric "Grams" jars.sum(grams)
    for jar in jars where jar.grams > 0:
        button "Empty" detail jar.name -> empty(jar.id)
    form "Add a jar" -> add:
        field name "What"
        field grams "Grams"
"#;

/// The differences that moving this session to changed code would show.
fn rehearse(session: &Path, dir: &Path, edits: &[(&str, &str)]) -> Value {
    let mut source = JARS.to_owned();
    for (old, new) in edits {
        assert!(source.contains(old), "{old}");
        source = source.replacen(old, new, 1);
    }
    let new = dir.join("changed.shr");
    fs::write(&new, source).unwrap();
    let (_, report) = frag(&["--app", text(&new), "upgrade", text(session)]);
    assert!(report["approve"].is_string(), "{report}");
    report
}

#[test]
fn a_field_that_can_stay_empty_is_no_difference() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("pantry.shr");
    fs::write(&app, JARS).unwrap();
    let file = dir.path().join("pantry.sqlite");
    let mut desk = support::Desk::new(&file, &app, "2026-03-02T09:30:00");
    desk.does("Add a jar", json!({"name":"Rice","grams":500}));
    desk.does("Add a jar", json!({"name":"Salt","grams":200}));
    desk.does("Empty/Rice", json!({}));
    drop(desk);
    let run = |edits: &[(&str, &str)]| rehearse(&file, dir.path(), edits);
    let blocked = |report: &Value| {
        let list = report["differences"].as_array().unwrap().iter();
        list.map(|item| item["blocked"].clone()).collect::<Vec<_>>()
    };

    // A date that can be none, and a label that the button sets by itself.
    let column = ("grams: Int }", "grams: Int, until: Date? }");
    let until = [
        column,
        (
            "add(name: Text, grams: Int)",
            "add(name: Text, grams: Int, until: Date?)",
        ),
        ("grams: grams)", "grams: grams, until: until)"),
        ("empty(jar: Int)", "empty(jar: Int, why: Text)"),
        ("-> empty(jar.id)", "-> empty(jar.id, \"used up\")"),
        (
            "        field grams \"Grams\"",
            "        field grams \"Grams\"\n        field until \"Use until\"",
        ),
    ];
    let report = run(&until);
    assert_eq!(report["differences"], json!([]), "{report}");
    assert_eq!(report["if_it_had_always_run"], json!([]), "{report}");

    // Nobody knows what they would have entered here.
    let place = [
        column,
        (
            "add(name: Text, grams: Int)",
            "add(title: Text, grams: Text, until: Date)",
        ),
        (
            "name: name, grams: grams)",
            "name: title, grams: 1, until: until)",
        ),
        ("field name", "field title"),
        (
            "        field grams \"Grams\"",
            "        field grams \"Grams\"\n        field until \"Use until\"",
        ),
    ];
    let report = run(&place);
    let reason =
        "This takes other fields now: title (new), grams (now Text), until (new), name (gone).";
    assert_eq!(blocked(&report), [reason, reason], "{report}");
    let shown = read(&[
        "--app",
        text(&dir.path().join("changed.shr")),
        "upgrade",
        text(&file),
    ]);
    assert!(
        shown.contains(
            "\nNot compared, because the action takes other fields now\n  add: title (new), grams (now Text), until (new), name (gone) · 2 decisions, such as step 1\n"
        ) && !shown.contains("from the start"),
        "{shown}"
    );

    // Two buttons that only differ in the new field could both be meant.
    let two = [
        ("empty(jar: Int)", "empty(jar: Int, thrown: Bool)"),
        (
            "button \"Empty\" detail jar.name -> empty(jar.id)",
            "button \"Empty\" detail jar.name -> empty(jar.id, false)\n        button \"Thrown away\" detail jar.name -> empty(jar.id, true)",
        ),
    ];
    let report = run(&two);
    assert_eq!(
        blocked(&report),
        ["This takes other fields now: thrown (new)."]
    );

    // A form that is gone is still gone, whatever it would take.
    let gone = [
        ("empty(jar: Int)", "empty(jar: Int, thrown: Bool)"),
        ("where jar.grams > 0", "where jar.grams > 900"),
        ("-> empty(jar.id)", "-> empty(jar.id, true)"),
    ];
    assert_eq!(blocked(&run(&gone)), ["This action is no longer offered."]);
}
