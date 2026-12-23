use serde_json::Value;
use std::{fs, path::Path, process::Command};

const BIN: &str = env!("CARGO_BIN_EXE_frag");

fn frag(cwd: &Path, args: &[&str]) -> std::process::Output {
    Command::new(BIN)
        .current_dir(cwd)
        .args(args)
        .output()
        .unwrap()
}

fn frag_json(cwd: &Path, args: &[&str], expect_ok: bool) -> Value {
    let out = frag(cwd, args);
    assert_eq!(
        out.status.success(),
        expect_ok,
        "args={args:?}\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let body = if out.stdout.is_empty() {
        &out.stderr
    } else {
        &out.stdout
    };
    serde_json::from_slice(body).unwrap_or_else(|e| {
        panic!(
            "invalid json ({e}) for {args:?}: stdout={} stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    })
}

#[test]
fn fuse_drills_cover_waits_crash_replies_approvals_emits_and_failures() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("dispatch.shr");
    fs::write(
        &app,
        r#"app Dispatch

table tickets { id: Int, title: Text, owner: Text }
struct Pick { name: Text }
enum Problem { EmptyTitle }

signal Model.suggest(title: Text) -> Pick
signal Review.approve(name: Text) -> Bool
signal Notify.assigned(owner: Text)

wire Model.suggest = model "Pick a teammate."
wire Review.approve = approval
wire Notify.assigned = preview

pub(cli) fuse assign(title: Text):
    needs tickets.write, Model.suggest, Review.approve, Notify.assigned
    fails { Problem }
    if trim(title) == "":
        fail Problem.EmptyTitle
    pick <- Model.suggest(title)
    ok <- Review.approve(pick.name)
    if ok:
        tickets.insert(title: title, owner: pick.name)
        emit Notify.assigned(owner: pick.name)

always "Every ticket has an owner":
    tickets.count(owner: "") == 0

drill "Happy path survives crash":
    start assign("Fix login")
    expect waiting Model.suggest(title: "Fix login")
    crash
    reply Model.suggest Pick { name: "Maya" }
    expect asks Review.approve(name: "Maya")
    crash
    approve
    expect emits Notify.assigned(owner: "Maya")
    expect done

drill "Rejected approval is denied cleanly":
    cli assign("Fix login")
    reply Pick { name: "Maya" }
    reject
    expect denied

drill "Empty title returns declared failure":
    start assign("   ")
    expect failed Problem.EmptyTitle
"#,
    )
    .unwrap();

    let test = frag_json(
        dir.path(),
        &["--app", "dispatch.shr", "test", "--json"],
        true,
    );
    assert_eq!(test["passed"], 3, "{test}");
    assert_eq!(test["failed"], 0, "{test}");

    let check = frag_json(
        dir.path(),
        &["--app", "dispatch.shr", "check", "--json"],
        true,
    );
    assert_eq!(
        check["verified_scenarios"].as_array().unwrap().len(),
        3,
        "{check}"
    );
}

#[test]
fn always_invariants_catch_bugs_in_drills_hunt_and_upgrade() {
    let dir = tempfile::tempdir().unwrap();
    let broken_drill = dir.path().join("broken_drill.shr");
    fs::write(
        &broken_drill,
        r#"app Refunds

table orders { id: Int, paid: Int, refunded: Int }

pub(web) spark refund(id: Int, cents: Int):
    needs orders.write
    let o = orders.get(id)
    orders.update(id, refunded: o.refunded + cents)

always "Never refund more than paid":
    for o in orders:
        expect o.refunded <= o.paid

drill "Over-refunding breaks the invariant":
    human refund(1, 500)
    expect "Refunded" == 500

page "Refunds":
    needs orders.read
    metric "Refunded" orders.sum(refunded)
    for o in orders:
        form "Refund" -> refund:
            field id "Order" default o.id
            field cents "Cents" default 100
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("broken_drill.seed.json"),
        r#"{"orders":[{"id":1,"paid":200,"refunded":0}]}"#,
    )
    .unwrap();

    let test = frag_json(
        dir.path(),
        &["--app", "broken_drill.shr", "test", "--json"],
        false,
    );
    assert_eq!(test["failed"], 1, "{test}");
    let diag = &test["suites"][0]["tests"][0]["diagnostic"];
    assert_eq!(diag["code"], "invariant_violation", "{diag}");

    // Now test `frag hunt` finding the invariant violation without any drill!
    let hunt_app = dir.path().join("hunt_inv.shr");
    fs::write(
        &hunt_app,
        r#"app Refunds

table orders { id: Int, paid: Int, refunded: Int }

pub(web) spark refund(id: Int, cents: Int):
    needs orders.write
    let o = orders.get(id)
    orders.update(id, refunded: o.refunded + cents)

always "Never refund more than paid":
    for o in orders:
        expect o.refunded <= o.paid

page "Refunds":
    needs orders.read
    metric "Refunded" orders.sum(refunded)
    for o in orders:
        button "Refund 300" -> refund(o.id, 300)
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("hunt_inv.seed.json"),
        r#"{"orders":[{"id":1,"paid":200,"refunded":0}]}"#,
    )
    .unwrap();

    let hunt = frag_json(
        dir.path(),
        &["--app", "hunt_inv.shr", "hunt", "--json"],
        false,
    );
    assert_eq!(hunt["found"], true, "{hunt}");
    let mistakes = hunt["mistakes"].as_array().unwrap();
    assert!(
        mistakes
            .iter()
            .any(|m| m.to_string().contains("Never refund more than paid")),
        "{hunt}"
    );
}

#[test]
fn hunt_explores_pageless_fuses_and_emits_reproducible_drill() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("fuse_bug.shr");
    fs::write(
        &app,
        r#"app AutoAssign

table tickets { id: Int, owner: Text }
enum Owner { Maya, Blank }
struct Pick { who: Owner }

signal Model.pick() -> Pick
signal Review.ok(who: Owner) -> Bool

wire Model.pick = model "Pick an owner."
wire Review.ok = approval

pub(cli) fuse assign():
    needs tickets.write, Model.pick, Review.ok
    p <- Model.pick()
    ok <- Review.ok(p.who)
    if ok:
        if p.who == Owner.Blank:
            tickets.insert(owner: "")
        else:
            tickets.insert(owner: "Maya")

always "Owner cannot be empty":
    tickets.count(owner: "") == 0
"#,
    )
    .unwrap();

    let hunt = frag_json(
        dir.path(),
        &["--app", "fuse_bug.shr", "hunt", "--json"],
        false,
    );
    assert_eq!(hunt["found"], true, "{hunt}");
    let mistakes = hunt["mistakes"].as_array().unwrap();
    assert!(!mistakes.is_empty(), "{hunt}");
    let drill = mistakes[0]["drill"].as_str().unwrap();
    assert!(drill.contains("start assign()"), "{drill}");
    assert!(
        drill.contains("reply Model.pick Pick { who: Owner.Blank }"),
        "{drill}"
    );
    assert!(drill.contains("approve"), "{drill}");

    // Paste the generated drill into the app and verify it compiles and catches the bug!
    let with_drill = format!("{}\n\n{drill}\n", fs::read_to_string(&app).unwrap());
    fs::write(dir.path().join("repro.shr"), with_drill).unwrap();
    let repro = frag_json(dir.path(), &["--app", "repro.shr", "test", "--json"], false);
    assert_eq!(repro["failed"], 1, "{repro}");
    assert_eq!(
        repro["suites"][0]["tests"][0]["diagnostic"]["code"], "invariant_violation",
        "{repro}"
    );
}

#[test]
fn affected_explain_list_failed_slowest_and_diagnostic_codes_work() {
    let dir = tempfile::tempdir().unwrap();
    let apps = dir.path().join("apps");
    fs::create_dir(&apps).unwrap();
    fs::write(
        apps.join("good.shr"),
        r#"app Good
table t { id: Int }
page "Good":
    needs t.read
    title "Good"
"#,
    )
    .unwrap();
    fs::write(
        apps.join("bad.shr"),
        r#"app Bad
table t { id: Int }
fn broken(x: String) -> Int:
    return 1
"#,
    )
    .unwrap();

    // First run populates cache and exposes structured code + suggestion on bad.shr.
    let first = frag_json(
        dir.path(),
        &[
            "test",
            "--affected",
            "--explain",
            "--slowest",
            "2",
            "--json",
        ],
        false,
    );
    assert_eq!(first["failed"], 1, "{first}");
    assert!(
        first["affected"]["reasons"].as_array().unwrap().len() == 2,
        "{first}"
    );
    assert!(first["slowest"].as_array().unwrap().len() == 2, "{first}");

    let bad_suite = first["suites"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["path"].as_str().unwrap().ends_with("bad.shr"))
        .unwrap();
    let diag = &bad_suite["tests"][0]["diagnostic"];
    assert_eq!(diag["code"], "unknown_type", "{diag}");
    assert!(
        diag["suggestion"]
            .as_str()
            .is_some_and(|s| s.contains("Write `Text`")),
        "{diag}"
    );

    // `--list --explain` plans without executing: good.shr skips, bad.shr runs (previously failed).
    let plan = frag_json(
        dir.path(),
        &["test", "--affected", "--list", "--explain", "--json"],
        true,
    );
    let planned = plan["planned"].as_array().unwrap();
    let good_plan = planned
        .iter()
        .find(|p| p["path"].as_str().unwrap().ends_with("good.shr"))
        .unwrap();
    let bad_plan = planned
        .iter()
        .find(|p| p["path"].as_str().unwrap().ends_with("bad.shr"))
        .unwrap();
    assert_eq!(good_plan["action"], "skip", "{plan}");
    assert_eq!(good_plan["reason"], "inputs unchanged", "{plan}");
    assert_eq!(bad_plan["action"], "run", "{plan}");
    assert_eq!(bad_plan["reason"], "previously failed", "{plan}");

    // `--failed` only runs bad.shr.
    let only_failed = frag_json(dir.path(), &["test", "--failed", "--json"], false);
    assert_eq!(only_failed["files"], 1, "{only_failed}");
}

#[test]
fn upgrade_rehearsal_reports_broken_invariants_and_single_hunt_reports_never_reached() {
    let dir = tempfile::tempdir().unwrap();
    let v1 = dir.path().join("v1.shr");
    let v2 = dir.path().join("v2.shr");
    let base = r#"app Refunds

table orders { id: Int, paid: Int, refunded: Int }

pub(web) spark refund(id: Int, cents: Int):
    needs orders.write
    let o = orders.get(id)
    require cents > 0 else "Need a positive amount."
    orders.update(id, refunded: o.refunded + cents)

drill "Record an over-refund":
    human refund(1, 500)
    expect "Refunded" == 500

page "Refunds":
    needs orders.read
    metric "Refunded" orders.sum(refunded)
    for o in orders:
        button "Refund 500" -> refund(o.id, 500)
"#;
    fs::write(&v1, base).unwrap();
    fs::write(
        dir.path().join("v1.seed.json"),
        r#"{"orders":[{"id":1,"paid":200,"refunded":0}]}"#,
    )
    .unwrap();
    let v2_src = format!(
        "{base}\nalways \"Never refund more than paid\":\n    for o in orders:\n        expect o.refunded <= o.paid\n"
    );
    // Remove the failing drill from v2 and change a button label so v2 is a new release.
    let v2_src = v2_src
        .replace(
            "drill \"Record an over-refund\":\n    human refund(1, 500)\n    expect \"Refunded\" == 500\n\n",
            "",
        )
        .replace("button \"Refund 500\"", "button \"Issue refund\"");
    fs::write(&v2, &v2_src).unwrap();
    fs::write(
        dir.path().join("v2.seed.json"),
        r#"{"orders":[{"id":1,"paid":200,"refunded":0}]}"#,
    )
    .unwrap();

    // Record v1's drill into a real SQLite session, then preview upgrading it to v2.
    let rec = frag(
        dir.path(),
        &[
            "--app",
            "v1.shr",
            "record",
            "Record an over-refund",
            "--out",
            "live.sqlite",
        ],
    );
    assert!(
        rec.status.success(),
        "{}{}",
        String::from_utf8_lossy(&rec.stdout),
        String::from_utf8_lossy(&rec.stderr)
    );
    let preview = frag_json(
        dir.path(),
        &["--app", "v2.shr", "upgrade", "live.sqlite", "--json"],
        true,
    );
    let broken = preview["broken_invariants"].as_array().unwrap();
    assert!(
        broken.iter().any(|b| b["error"]
            .as_str()
            .unwrap_or("")
            .contains("Never refund more than paid")),
        "{preview}"
    );

    // Single-version hunt on v1 also surfaces `never_reached` for the `cents > 0` guard (never refused).
    let hunt = frag_json(dir.path(), &["--app", "v1.shr", "hunt", "--json"], true);
    let never = hunt["never_reached"].as_array().unwrap();
    assert!(!never.is_empty(), "{hunt}");
}

const DESK: &str = r#"app Desk

table tickets { id: Int, title: Text, owner: Text, day: Date }
struct Pick { name: Text }

signal Model.suggest(title: Text) -> Pick
signal Review.approve(name: Text) -> Bool

wire Model.suggest = model "Pick a teammate."
wire Review.approve = approval

fn open(name: Text) -> Int:
    return tickets.count(owner: name)

pub(cli) fuse assign(title: Text):
    needs tickets.write, Model.suggest, Review.approve
    pick <- Model.suggest(title)
    ok <- Review.approve(pick.name)
    if ok:
        tickets.insert(title: title, owner: pick.name, day: today())

always "Nobody has more than three":
    for ticket in tickets:
        expect open(ticket.owner) <= 3

always "Nothing is older than a week":
    tickets.count(day < today() - 7) == 0

drill "Three is enough":
    for n in 1 to 3:
        start assign("Job {n}")
        reply Pick { name: "Maya" }
        approve
        expect done
    expect open("Maya") == 3
    today 2026-01-05
    start assign("Another")
    reply Pick { name: "Ben" }
    reject
    expect denied
    expect open("Ben") == 0
"#;

/// Whether `frag check` is content with it, and what it says.
fn checked(source: &str) -> (bool, String) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("desk.shr"), source).unwrap();
    let out = frag(dir.path(), &["check", "desk.shr"]);
    let said = [out.stdout, out.stderr].concat();
    (out.status.success(), String::from_utf8(said).unwrap())
}

#[test]
fn an_app_with_only_a_fuse_has_drills_with_loops_days_and_functions() {
    let (fine, said) = checked(DESK);
    assert!(fine && said.contains("1 drill passed"), "{said}");
    for (old, new, reason) in [
        (
            "1 to 3:",
            "1 to 4:",
            "with n = 4: Invariant \"Nobody has more than three\" broken",
        ),
        (
            "today 2026-01-05\n    start",
            "today 2026-01-12\n    call open(\"Ben\")\n    start",
            "",
        ),
        ("== 3\n", "== 2\n", "3"),
        ("    expect denied\n", "    expect done\n", ""),
    ] {
        assert!(DESK.contains(old), "{old}");
        let (fine, said) = checked(&DESK.replacen(old, new, 1));
        assert!(!fine && said.contains(reason), "{new}: {said}");
    }
}

#[test]
fn nobody_can_open_an_app_with_only_a_fuse() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("desk.shr"), DESK).unwrap();
    let out = frag(dir.path(), &["--app", "desk.shr", "serve", "--demo"]);
    let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
    assert!(!out.status.success());
    assert!(said.contains("Nobody can use this app yet"), "{said}");
    let out = frag(dir.path(), &["run", "desk.shr", "assign", "Lamp"]);
    let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
    assert!(said.contains("assign is a fuse"), "{said}");
    assert!(said.contains("frag --app desk.shr"), "{said}");
}

#[test]
fn an_always_says_what_is_wrong_with_it() {
    let rule = "tickets.count(day < today() - 7) == 0";
    for (new, reason) in [
        ("tickets.count(dya: today()) == 0", "Did you mean `day`?"),
        ("tickets.count()", "Expected Bool"),
        (
            "tickets.count() < 9\n    tickets.count() > 1",
            "Put `and` between two conditions",
        ),
        (
            "for ticket in tickets:\n        tickets.delete(ticket.id)",
            "write",
        ),
        ("expect random(1, 6) > 0", "random"),
    ] {
        let (fine, said) = checked(&DESK.replace(rule, new));
        assert!(!fine && said.contains(reason), "{new}: {said}");
    }
}
