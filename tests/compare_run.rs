//! A candidate program is compared at the recorded review, over the
//! checkpoint's own tables and replies, and can never approve or write.
use serde_json::{Value, json};
use shrapnel::{
    language::compile,
    recovery::Checkpoint,
    runtime::{Call, Row},
    store::Store,
};
use std::{fs, path::Path, process::Command};

const ORIGINAL: &str = r#"workspace Shop {
  table orders { id: Int, cents: Int, state: Text }
  table notes { id: Int, body: Text }
  enum Status { Captured, Unpaid, Unknown }
  enum Decision { Charge, Reconcile, Hold }
  struct Receipt { id: Int, cents: Int, status: Status }
  effect Ledger.lookup(id: Int) -> Receipt
  effect Review.retry(id: Int, cents: Int, status: Status, decision: Decision) -> Bool
  effect Payments.charge(id: Int, cents: Int)
  provide {
    Ledger.lookup: read "ledger.lookup/v1",
    Review.retry: approval,
    Payments.charge: preview
  }

  fn decide(status: Status) -> Decision {
    return Decision.Charge
  }

  expose cli
  action adjust(id: Int, cents: Int) needs orders.write {
    orders.update(id, cents: cents)
  }

  expose cli
  workflow retry(id: Int) needs { orders.write, Ledger.lookup, Review.retry, Payments.charge } {
    let order = orders.get(id)
    let receipt = await Ledger.lookup(id)
    require receipt.id == id and receipt.cents == order.cents else "Wrong order or amount"
    let decision = decide(receipt.status)
    let ok = await Review.retry(id, order.cents, receipt.status, decision)
    if ok {
      if decision == Decision.Charge { emit Payments.charge(id: id, cents: order.cents) }
      orders.update(id, state: "reviewed")
    }
  }
}
"#;

const FAULT: &str = "    return Decision.Charge\n";
const FIX: &str = "    if status == Status.Captured { return Decision.Reconcile }
    if status == Status.Unpaid { return Decision.Charge }
    return Decision.Hold
";
const SEED: &str = r#"{"orders":[{"id":7,"cents":1000,"state":"open"}]}"#;

fn fixed() -> String {
    ORIGINAL.replace(FAULT, FIX)
}

/// Save a run whose tables differ from the seed: the order was adjusted first.
fn checkpoint(dir: &Path, source: &str, status: &str, through: Option<usize>) -> Checkpoint {
    let program = compile(source).unwrap();
    let (seed, grants) = (program.seed(SEED).unwrap(), program.grants());
    static RUNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = dir.join(format!("run-{n}.sqlite"));
    let mut db = Store::create(&path, program, seed, grants).unwrap();
    let call = |action: &str, args: Value| Call {
        channel: "cli".into(),
        action: action.into(),
        args: serde_json::from_value::<Row>(args).unwrap(),
    };
    db.call("main", call("adjust", json!({"id":7,"cents":4800})), None)
        .unwrap();
    db.call("main", call("retry", json!({"id":7})), None)
        .unwrap();
    db.resume_bound(
        1,
        1,
        Some("ledger.lookup/v1"),
        json!({"id":7,"cents":4800,"status":status}),
    )
    .unwrap();
    db.save_run(1, through).unwrap()
}

fn compare(checkpoint: &Checkpoint, candidate: &str) -> anyhow::Result<Value> {
    let digest = checkpoint.digest.clone();
    checkpoint.compare(&digest, candidate)
}

fn rejects(checkpoint: &Checkpoint, candidate: &str, reason: &str) {
    let error = format!("{:#}", compare(checkpoint, candidate).unwrap_err());
    assert!(error.contains(reason), "{reason}: {error}");
}

fn side(result: &Value, name: &str) -> (Value, Value, Value) {
    let side = &result[name];
    (
        side["wait"]["args"].clone(),
        side["effects"].clone(),
        side["records"].clone(),
    )
}

#[test]
fn candidate_depth_is_a_located_error_and_independent_statements_still_compile() {
    let tmp = tempfile::tempdir().unwrap();
    let saved = checkpoint(tmp.path(), ORIGINAL, "Captured", None);
    let n = 64;
    let check = |body: String, issue: &str| {
        let source =
            format!("workspace Example {{\n expose cli\n action check() {{\n{body}\n}}\n}}");
        let error = format!("{:#}", compare(&saved, &source).unwrap_err());
        assert!(error.contains(issue) && error.contains("Line 4"), "{error}");
    };
    check(
        format!("let value = {}true{}", "(".repeat(n), ")".repeat(n)),
        "nesting",
    );
    check(format!("let value = {}true", "not ".repeat(n)), "nesting");
    for n in [n, 50_000] {
        let text = format!("{}1{}", "\"{".repeat(n), "}\"".repeat(n));
        check(format!("let value = {text}"), "nesting");
    }
    check(format!("let value = {}1", "- ".repeat(n)), "nesting");
    check(
        format!("let value = {}1", "1 + ".repeat(n)),
        "Operator chain",
    );
    check(
        format!("{}{}", "if true { ".repeat(n), " }".repeat(n)),
        "nesting",
    );
    check(
        format!("{}if true {{}}", "if true {} else ".repeat(n)),
        "nesting",
    );
    check(
        format!("let value = {}", "a.".repeat(n) + "b"),
        "Field path",
    );
    let types = format!(
        "workspace Example {{ struct Items {{ data: {}Int{} }} }}",
        "Vec<".repeat(n),
        ">".repeat(n)
    );
    assert!(format!("{:#}", compare(&saved, &types).unwrap_err()).contains("nesting"));
    let text = format!("{}{}", "(".repeat(n), ")".repeat(n));
    let body = format!(
        "// {text}\nlet message = \"{text}\"\n{}{}",
        "if (true) {}\n".repeat(n),
        FAULT
    );
    assert_eq!(
        compare(&saved, &ORIGINAL.replace(FAULT, &body)).unwrap()["matches"],
        true
    );
}

#[test]
fn a_comparison_limit_never_invalidates_an_installed_program_or_checkpoint() {
    let tmp = tempfile::tempdir().unwrap();
    let old = ORIGINAL.replace(FAULT, &format!("let sum = {}1\n{FAULT}", "1 + ".repeat(54)));
    let saved = checkpoint(tmp.path(), &old, "Captured", None);
    // Installed code can still run, reopen and serve as evidence for a patch.
    saved.recover(Some(&saved.digest), None).unwrap();
    assert_eq!(compare(&saved, &fixed()).unwrap()["verified"], true);
    rejects(&saved, &old, "Operator chain");
}

#[test]
fn combined_expression_and_call_depth_is_checked_before_candidate_execution() {
    let tmp = tempfile::tempdir().unwrap();
    let saved = checkpoint(tmp.path(), ORIGINAL, "Captured", None);
    let chain = " and true".repeat(32);
    let grouped = format!("let check = ((true{chain}){chain}){chain}\n{FAULT}");
    rejects(
        &saved,
        &ORIGINAL.replace(FAULT, &grouped),
        "Candidate evaluation",
    );

    // Each helper is small. A shallow reference to the same function must
    // not exclude a longer path through it from the check.
    let mut helpers = "fn step0() -> Decision { return Decision.Charge }\n".to_owned();
    for i in 1..=40 {
        helpers += &format!("fn step{i}() -> Decision {{ return step{}() }}\n", i - 1);
    }
    helpers += "fn decide";
    let source = ORIGINAL.replace("fn decide", &helpers);
    let short = source.replace(FAULT, "let saved = step0() return step5()\n");
    let long = source.replace(FAULT, "let saved = step0() return step40()\n");
    rejects(&saved, &long, "Candidate evaluation");
    assert_eq!(compare(&saved, &short).unwrap()["matches"], true);
}

#[test]
fn the_fix_changes_the_review_and_intents_over_recorded_nonseed_tables() {
    let tmp = tempfile::tempdir().unwrap();
    let charge = json!([{"preview":true,"effect":"Payments.charge","args":{"id":7,"cents":4800}}]);
    for (status, decision, effects) in [
        ("Captured", "Reconcile", json!([])),
        ("Unpaid", "Charge", charge.clone()),
        ("Unknown", "Hold", json!([])),
    ] {
        let saved = checkpoint(tmp.path(), ORIGINAL, status, None);
        let before = serde_json::to_vec(&saved).unwrap();
        let result = compare(&saved, &fixed()).unwrap();
        assert_eq!(result["verified"], true);
        assert_eq!(result["committed"], false);
        assert_eq!(result["digest"], json!(saved.digest));
        assert_eq!(result["reused"], 1);
        let (args, old_effects, old_records) = side(&result, "original");
        // The amount comes from the checkpoint's tables, never the seed.
        assert_eq!(
            args,
            json!({"id":7,"cents":4800,"status":status,"decision":"Charge"})
        );
        assert_eq!(old_effects, charge);
        let (args, new_effects, new_records) = side(&result, "candidate");
        assert_eq!(
            args,
            json!({"id":7,"cents":4800,"status":status,"decision":decision})
        );
        assert_eq!(new_effects, effects);
        // Only the in-memory change is reported, not the read of the order.
        assert_eq!(old_records, new_records);
        assert_eq!(old_records.as_array().unwrap().len(), 1);
        assert_eq!(old_records[0]["before"]["state"], "open");
        assert_eq!(old_records[0]["after"]["state"], "reviewed");
        // An unpaid order still gets exactly one charge for the right amount.
        assert_eq!(result["matches"], status == "Unpaid");
        assert_eq!(result["original"]["source_digest"], sha256(ORIGINAL));
        assert_eq!(result["candidate"]["source_digest"], sha256(&fixed()));
        assert_ne!(
            result["original"]["source_digest"],
            result["candidate"]["source_digest"]
        );
        // Comparison leaves the saved run and its pending review untouched.
        assert_eq!(serde_json::to_vec(&saved).unwrap(), before);
        let reopened = saved.recover(Some(&saved.digest), None).unwrap();
        assert_eq!(reopened.report["wait"], result["original"]["wait"]);
    }
    let saved = checkpoint(tmp.path(), ORIGINAL, "Captured", None);
    let same = compare(&saved, ORIGINAL).unwrap();
    assert_eq!(same["matches"], true);
    assert_eq!(same["original"], same["candidate"]);
    // Same review, different intent: only the effects differ.
    let altered = ORIGINAL.replace("cents: order.cents) }", "cents: order.cents + 1) }");
    let result = compare(&saved, &altered).unwrap();
    assert_eq!(result["original"]["wait"], result["candidate"]["wait"]);
    assert_eq!(result["candidate"]["effects"][0]["args"]["cents"], 4801);
    assert_eq!(result["matches"], false);
    // Same review and effects, different row change.
    let rows = ORIGINAL.replace(r#"state: "reviewed""#, r#"state: "charged""#);
    assert_eq!(compare(&saved, &rows).unwrap()["matches"], false);
}

fn sha256(text: &str) -> String {
    use sha2::Digest;
    let bytes = sha2::Sha256::digest(text.as_bytes());
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn a_write_of_the_same_value_still_advances_the_order_revision() {
    let tmp = tempfile::tempdir().unwrap();
    let update = r#"orders.update(id, state: "reviewed")"#;
    let unchanged = ORIGINAL.replace(update, "");
    let saved = checkpoint(tmp.path(), &unchanged, "Captured", None);
    let candidate = ORIGINAL.replace(update, "orders.update(id, state: order.state)");
    let result = compare(&saved, &candidate).unwrap();
    assert_eq!(result["matches"], false);
    assert_eq!(result["original"]["records"], json!([]));
    let row = &result["candidate"]["records"][0];
    assert_eq!(row["version"], 2);
    assert_eq!(row["before"], row["after"]);
}

#[test]
fn pending_changes_are_visible_even_if_the_final_order_is_identical() {
    let tmp = tempfile::tempdir().unwrap();
    let saved = checkpoint(tmp.path(), ORIGINAL, "Captured", None);
    let early = ORIGINAL.replace(
        "    let ok = await",
        "    orders.update(id, state: \"early\")\n    let ok = await",
    );
    let result = compare(&saved, &early).unwrap();
    assert_eq!(result["matches"], false);
    assert_eq!(result["original"]["pending_records"], json!([]));
    assert_eq!(
        result["candidate"]["pending_records"][0]["after"]["state"],
        "early"
    );
    assert_eq!(
        result["original"]["records"],
        result["candidate"]["records"]
    );
    assert_eq!(
        result["original"]["effects"],
        result["candidate"]["effects"]
    );
    assert_eq!(result["original"]["wait"], result["candidate"]["wait"]);
}

#[test]
fn candidates_cannot_change_requests_contracts_authority_or_the_review() {
    let tmp = tempfile::tempdir().unwrap();
    let saved = checkpoint(tmp.path(), ORIGINAL, "Captured", None);
    let swap = |from: &str, to: &str| {
        assert!(ORIGINAL.contains(from), "{from}");
        ORIGINAL.replace(from, to)
    };
    // A changed request, an extra input and a skipped input.
    rejects(
        &saved,
        &swap("await Ledger.lookup(id)", "await Ledger.lookup(id + 1)"),
        "Divergent replay",
    );
    rejects(
        &saved,
        &swap(
            "let decision = decide(receipt.status)",
            "let again = await Ledger.lookup(id)\n    let decision = decide(again.status)",
        ),
        "only the recorded replies",
    );
    rejects(
        &saved,
        &swap(
            "let receipt = await Ledger.lookup(id)",
            "let receipt = Receipt { id: id, cents: order.cents, status: Status.Captured }",
        ),
        "Divergent replay",
    );
    // Effects before review, a bypassed review and a second wait after it.
    rejects(
        &saved,
        &swap(
            "    let ok = await",
            "    emit Payments.charge(id: id, cents: 1)\n    let ok = await",
        ),
        "Unexpected effect before review",
    );
    rejects(
        &saved,
        &swap(
            "let ok = await Review.retry(id, order.cents, receipt.status, decision)",
            "let ok = true",
        ),
        "only the recorded replies",
    );
    rejects(
        &saved,
        &swap(
            r#"orders.update(id, state: "reviewed")"#,
            r#"let more = await Ledger.lookup(id)
      orders.update(id, state: "reviewed")"#,
        ),
        "after the projected approval",
    );
    // Interface, provider, delivery and capability substitutions.
    for (from, to, reason) in [
        (
            "Payments.charge: preview",
            "Payments.charge: outbox",
            "provider",
        ),
        ("ledger.lookup/v1\"", "ledger.lookup/v2\"", "provider"),
        (
            "Charge, Reconcile, Hold",
            "Charge, Reconcile, Hold, Refund",
            "types",
        ),
        ("table notes { id: Int, body: Text }", "", "tables"),
        (
            "effect Payments.charge(id: Int, cents: Int)",
            "effect Payments.charge(id: Int, cents: Int, note: Text)",
            "signature",
        ),
        ("workspace Shop", "workspace Store", "workspace"),
        (
            "workflow retry(id: Int)",
            "workflow retry(id: Int, force: Bool)",
            "workflow retry",
        ),
        (
            "expose cli\n  workflow",
            "expose cli, agent\n  workflow",
            "workflow retry",
        ),
        // An action cannot await at all, so this fails at compilation.
        ("workflow retry(id: Int)", "action retry(id: Int)", ""),
        (
            "needs { orders.write,",
            "needs { notes.write, orders.write,",
            "capabilities",
        ),
        (
            "expose cli\n  action adjust",
            "expose cli, web\n  action adjust",
            "workflow adjust",
        ),
        (
            "needs orders.write",
            "needs { orders.write, notes.write }",
            "capabilities",
        ),
        ("action adjust", "action adjustAgain", "set of actions"),
    ] {
        let mut candidate = swap(from, to);
        if to.contains("note: Text") {
            candidate =
                candidate.replace("cents: order.cents) }", "cents: order.cents, note: \"\") }");
        }
        assert!(
            compile(&candidate).is_ok() || matches!(reason, "provider" | ""),
            "{to}"
        );
        rejects(&saved, &candidate, reason);
    }
    // A review on another effect or at another step is not the same review.
    let other = swap(
        "  effect Payments.charge",
        "  effect Review.other(id: Int) -> Bool\n  effect Payments.charge",
    );
    assert!(compile(&other).is_ok());
    rejects(&saved, &other, "effect or request signature");
    // A program is explicit text, never a module or path to load.
    rejects(&saved, &format!("import helpers\n{ORIGINAL}"), "");
    assert!(compare(&saved, &format!("import helpers\n{ORIGINAL}")).is_err());
    rejects(&saved, "not a program", "");
    rejects(&saved, &"x".repeat(1024 * 1024 + 1), "too large");
}

#[test]
fn the_checkpoint_must_be_trusted_complete_and_stopped_at_its_only_review() {
    let tmp = tempfile::tempdir().unwrap();
    let saved = checkpoint(tmp.path(), ORIGINAL, "Captured", None);
    let digest = saved.digest.clone();
    for bad in [
        String::new(),
        digest.to_uppercase(),
        format!("{digest}0"),
        digest[..63].to_owned(),
        format!("{}g", &digest[..63]),
    ] {
        assert!(saved.compare(&bad, &fixed()).is_err(), "{bad}");
    }
    let mut other = digest.into_bytes();
    other[0] = if other[0] == b'0' { b'1' } else { b'0' };
    let error = saved
        .compare(std::str::from_utf8(&other).unwrap(), &fixed())
        .unwrap_err();
    assert!(format!("{error:#}").contains("Unexpected checkpoint digest"));
    // Tampered payload bytes, even with a matching self-reported digest.
    let mut data: Value = serde_json::to_value(&saved).unwrap();
    let blocks = data["blocks"].as_array().unwrap().len();
    data["blocks"][0]["data"] = data["blocks"][blocks - 1]["data"].clone();
    data["blocks"][blocks - 1]["data"] = json!("AAAA");
    let tampered: Checkpoint = serde_json::from_value(data).unwrap();
    assert!(compare(&tampered, &fixed()).is_err());
    // A checkpoint saved before the review is not a review to compare.
    let early = checkpoint(tmp.path(), ORIGINAL, "Unpaid", Some(0));
    rejects(&early, &fixed(), "stop at a review");
    // The original itself must not act before its review.
    let eager = ORIGINAL.replace(
        "    let ok = await",
        "    emit Payments.charge(id: id, cents: 1)\n    let ok = await",
    );
    let eager = checkpoint(tmp.path(), &eager, "Unknown", None);
    rejects(&eager, &fixed(), "Unexpected effect before review");
}

fn cli(dir: &Path, args: &[&str]) -> (bool, Value) {
    let out = Command::new(env!("CARGO_BIN_EXE_shrapnel"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    let ok = out.status.success();
    let text = if ok { &out.stdout } else { &out.stderr };
    (
        ok,
        serde_json::from_slice(text).unwrap_or_else(|_| json!(String::from_utf8_lossy(text))),
    )
}

fn listing(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            (
                e.file_name().to_string_lossy().into_owned(),
                fs::read(e.path()).unwrap(),
            )
        })
        .collect();
    files.sort();
    files
}

#[test]
fn the_cli_reads_one_explicit_program_and_writes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let saved = checkpoint(tmp.path(), ORIGINAL, "Captured", None);
    let dir = tmp.path().join("work");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("run.shrun"), serde_json::to_vec(&saved).unwrap()).unwrap();
    fs::write(dir.join("fix.shr"), fixed()).unwrap();
    // Ambient files beside the candidate must not be consulted.
    fs::write(dir.join("fix.seed.json"), r#"{"orders":"not a table""#).unwrap();
    fs::write(dir.join("helpers.shr"), "garbage").unwrap();
    fs::write(
        dir.join("imports.shr"),
        format!("import helpers\n{}", fixed()),
    )
    .unwrap();
    let before = listing(&dir);
    let digest = saved.digest.as_str();
    let (ok, result) = cli(
        &dir,
        &[
            "recover",
            "run.shrun",
            "--expect-digest",
            digest,
            "--compare",
            "fix.shr",
        ],
    );
    assert!(ok, "{result}");
    assert_eq!(result, compare(&saved, &fixed()).unwrap());
    assert_eq!(result["candidate"]["wait"]["args"]["decision"], "Reconcile");
    assert_eq!(result["candidate"]["effects"], json!([]));
    for args in [
        &["recover", "run.shrun", "--compare", "fix.shr"][..],
        &[
            "recover",
            "--demo",
            "--expect-digest",
            digest,
            "--compare",
            "fix.shr",
        ],
        &[
            "recover",
            "run.shrun",
            "--expect-digest",
            digest,
            "--compare",
            "fix.shr",
            "--preview",
        ],
        &[
            "recover",
            "run.shrun",
            "--expect-digest",
            digest,
            "--compare",
            "fix.shr",
            "--through",
            "0",
        ],
        &[
            "recover",
            "run.shrun",
            "--expect-digest",
            digest,
            "--compare",
            "fix.shr",
            "--out",
            "x.sqlite",
        ],
        &[
            "recover",
            "run.shrun",
            "--expect-digest",
            digest,
            "--compare",
            "imports.shr",
        ],
        &[
            "recover",
            "run.shrun",
            "--expect-digest",
            digest,
            "--compare",
            "missing.shr",
        ],
        &[
            "recover",
            "run.shrun",
            "--expect-digest",
            "abc",
            "--compare",
            "fix.shr",
        ],
        &[
            "--app",
            "fix.shr",
            "recover",
            "run.shrun",
            "--expect-digest",
            digest,
            "--compare",
            "fix.shr",
        ],
    ] {
        let (ok, result) = cli(&dir, args);
        assert!(!ok, "{args:?} {result}");
    }
    // Existing recovery modes are unchanged.
    let (ok, report) = cli(&dir, &["recover", "run.shrun", "--expect-digest", digest]);
    assert!(ok, "{report}");
    assert_eq!(report["wait"], result["original"]["wait"]);
    assert_eq!(listing(&dir), before);
}
