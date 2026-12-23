use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn run(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_frag"))
        .env_clear()
        .current_dir(cwd)
        .args(args)
        .output()
        .unwrap()
}

fn stdout(cwd: &Path, args: &[&str]) -> String {
    let result = run(cwd, args);
    assert!(
        result.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(result.stderr.is_empty());
    String::from_utf8(result.stdout).unwrap()
}

fn json(cwd: &Path, args: &[&str]) -> Value {
    serde_json::from_str(&stdout(cwd, args)).unwrap()
}

#[test]
fn boom_and_flak_exercise_real_recovery_with_no_project_or_writes() {
    let temp = tempfile::tempdir().unwrap();
    let cwd = temp.path();
    assert!(stdout(cwd, &["--version"]).starts_with("frag "));
    let review = json(cwd, &["boom", "--emoji", "--json"]);
    assert_eq!(review, json(cwd, &["recover", "--demo"]));
    assert_eq!(review["verified"], true);
    assert_eq!(review["repaired_block"], 3);
    assert_eq!(review["reused"], 2);
    assert_eq!(review["wait"]["effect"], "Review.approve");
    assert_eq!(review["committed"], false);
    assert_eq!(
        json(cwd, &["--emoji", "test", "--flak", "--json"]),
        json!({"suite":"Flak", "passed":78, "counts":{
            "reversed":1, "missing":11, "damaged":11, "refused":55
        }, "waiting":"Review.approve", "committed":false})
    );
    for args in [
        &["test", "--flak", "--affected"][..],
        &["test", "--flak", "."],
        &["--app", "app.shr", "test", "--flak"],
        &["test", "--flak", "--db", "main.sqlite"],
        &["test", "--flak", "--allow", "x.read"],
        &["--db", "main.sqlite", "boom"],
    ] {
        assert!(!run(cwd, args).status.success(), "{args:?}");
    }
    assert_eq!(fs::read_dir(cwd).unwrap().count(), 0);
}

#[test]
fn human_output_respects_redirects_flags_and_no_emoji() {
    let temp = tempfile::tempdir().unwrap();
    let cwd = temp.path();
    let plain = stdout(cwd, &["boom"]);
    assert!(plain.starts_with("JuniorRepair"));
    assert!(plain.contains("shard #3"));
    assert!(stdout(cwd, &["boom", "--emoji"]).starts_with("🧨"));
    assert!(stdout(cwd, &["--emoji", "test", "--flak"]).starts_with("💣"));
    assert_eq!(plain, stdout(cwd, &["--no-emoji", "boom", "--emoji"]));
    let opted_out = Command::new(env!("CARGO_BIN_EXE_frag"))
        .env_clear()
        .env("NO_EMOJI", "")
        .current_dir(cwd)
        .args(["--emoji", "boom"])
        .output()
        .unwrap();
    assert!(opted_out.status.success());
    assert_eq!(plain.as_bytes(), opted_out.stdout);
}

#[test]
fn blast_shares_the_compiler_query_and_fails_on_partial_results() {
    let temp = tempfile::tempdir().unwrap();
    let cwd = temp.path();
    fs::write(
        cwd.join("app.shr"),
        include_str!("../src/templates/inbox.shr"),
    )
    .unwrap();
    let result = json(cwd, &["blast", "inbox", "--json", "--emoji"]);
    assert_eq!(result, json(cwd, &["query", "--writes", "inbox", "--json"]));
    assert_eq!(result["count"], 1);
    let text = stdout(cwd, &["--emoji", "blast", "inbox"]);
    assert!(text.starts_with("💥"));
    assert!(text.contains("Triage.route   app.shr:"));
    assert_eq!(json(cwd, &["blast", "unknown", "--json"])["count"], 0);
    assert!(!run(cwd, &["blast", "inbox.write"]).status.success());
    fs::write(cwd.join("bad.shr"), "workspace Bad {").unwrap();
    let failed = run(cwd, &["blast", "inbox", ".", "--json"]);
    assert!(!failed.status.success());
    let report: Value = serde_json::from_slice(&failed.stdout).unwrap();
    assert_eq!(report["count"], 1);
    assert_eq!(report["errors"].as_array().unwrap().len(), 1);
    assert_eq!(fs::read_dir(cwd).unwrap().count(), 2);
}

#[test]
fn terminal_summaries_leave_json_and_legacy_callers_unchanged() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let created = stdout(root, &["--emoji", "new", "my inbox"]);
    assert!(created.contains("🧨  Created MyInbox") && created.contains("frag test"));
    let cwd = root.join("my inbox");
    assert!(
        fs::read_to_string(cwd.join("app.shr"))
            .unwrap()
            .starts_with("app MyInbox\n")
    );
    assert!(stdout(&cwd, &["check", "--emoji"]).starts_with("💥  MyInbox is fine. "));
    assert!(stdout(&cwd, &["test"]).contains("pass  drill"));
    assert!(stdout(&cwd, &["query", "--kind", "spark"]).contains("spark route"));
    assert_eq!(
        json(&cwd, &["query", "--kind", "spark", "--json"]),
        json(&cwd, &["query", "--kind", "action", "--json"])
    );
    assert_eq!(
        json(&cwd, &["check", "--emoji", "--json"]),
        json(&cwd, &["check", "--json"])
    );
    let agent = json(
        root,
        &["new", "agent", "--template", "agent", "--json", "--emoji"],
    );
    assert_eq!(agent["run_in_project"][0], "frag test");
    let report = stdout(&cwd, &["recover", "--demo", "--emoji"]);
    assert!(report.contains("Rebuilt shard #3") && report.contains("Waiting for Review.approve"));
    assert_eq!(
        json(&cwd, &["recover", "--demo", "--emoji", "--json"]),
        json(&cwd, &["boom", "--json"])
    );
    assert_eq!(
        json(&cwd, &["recover", "--demo", "--preview", "--emoji"])["verified"],
        true
    );
    let legacy = Command::new(env!("CARGO_BIN_EXE_shrapnel"))
        .current_dir(&cwd)
        .args(["--emoji", "check"])
        .output()
        .unwrap();
    assert!(legacy.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&legacy.stdout).unwrap(),
        json(&cwd, &["check", "--json"])
    );
}
