use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

fn run(dir: &Path, args: &[&str], input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_shrapnel"))
        .current_dir(dir)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).ok();
    child.wait_with_output().unwrap()
}
fn success(result: Output) -> String {
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap()
}
fn command(dir: &Path, args: &[&str]) -> Value {
    serde_json::from_str(&success(run(dir, args, ""))).unwrap()
}
fn saved(dir: &Path, args: &[&str]) -> Value {
    command(dir, &[&["--app", "runs.sqlite"][..], args].concat())
}
fn drive(dir: &Path, args: &[&str], input: &str) -> Vec<Value> {
    let result = run(
        dir,
        &[&["--app", "runs.sqlite", "drive"][..], args].concat(),
        input,
    );
    success(result)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}
fn junior(dir: &Path, id: i64) -> Value {
    let program = concat!(env!("CARGO_MANIFEST_DIR"), "/apps/junior.shr");
    let args = json!({"id":id,"question":"Which step was slow and what changed?"}).to_string();
    command(
        dir,
        &[
            "--app",
            program,
            "--db",
            "runs.sqlite",
            "call",
            "investigate",
            &args,
        ],
    )
}

#[test]
fn the_model_sees_only_requested_evidence_and_cannot_continue_an_approval() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let start = junior(path, 42);
    let first = drive(
        path,
        &["1", "--limit", "1"],
        r#"{"id":1,"step":1,"value":{"intent":"Question","source":"Trace"}}
"#,
    );
    assert_eq!(first.len(), 2);
    assert_eq!(first[0]["request"], start["wait"]);
    assert_eq!(first[0]["request"]["provider"], "model");
    assert_eq!(first[0]["request"]["schema"]["additionalProperties"], false);
    assert!(
        !first[0]["request"]["instruction"]
            .as_str()
            .unwrap()
            .is_empty()
    );
    for hidden in [
        "#checkout",
        "4810",
        "14:02",
        "Identity",
        "channel",
        "last_reply",
    ] {
        assert!(!first[0].to_string().contains(hidden), "{hidden}");
    }
    assert_eq!(first[1]["reason"], "limit");
    assert_eq!(saved(path, &["replay", "1"])["reused"], 1);
    // Restart with only the journal. An extra line must not approve anything.
    let rest = drive(
        path,
        &["1"],
        r#"{"id":1,"step":2,"value":{"needs_deployment":true,"needs_ownership":false,"needs_timing":false}}
{"id":1,"step":3,"value":{"answerable":true,"metric":"refresh latency","baseline":"BeforeRelease"}}
{"id":1,"step":4,"value":true}
"#,
    );
    assert_eq!(rest.len(), 3);
    let trace = rest[0]["request"]["args"]["evidence"].as_str().unwrap();
    assert!(trace.contains("Token refresh was slower (4810 ms)"));
    assert!(!trace.contains("v91"));
    let evidence = rest[1]["request"]["args"]["evidence"].as_str().unwrap();
    assert!(evidence.contains("v91"));
    assert!(!evidence.contains("owns token refresh"));
    assert_eq!(
        rest[2],
        json!({"kind":"stop","reason":"approval","id":1,"status":"waiting"})
    );
    assert!(!json!(rest).to_string().contains("#checkout"));
    assert_eq!(drive(path, &["1"], ""), vec![rest[2].clone()]);
    let pending = saved(path, &["runs", "1"]);
    assert_eq!(pending["wait"]["step"], 4);
    assert_eq!(pending["wait"]["args"]["channel"], "#checkout");
    assert!(
        pending["wait"]["args"]["body"]
            .as_str()
            .unwrap()
            .contains("Compare refresh latency before and after this release.")
    );
    assert!(pending["checkpoint"].is_null());
    assert_eq!(pending["entry"]["effects"], json!([]));
    let accepted = saved(path, &["resume", "1", "--step", "4", "true"]);
    assert_eq!(accepted["status"], "completed");
    assert_eq!(
        accepted["entry"]["effects"],
        json!([{"effect":"Chat.post","args":pending["wait"]["args"],"preview":true}])
    );
    assert_eq!(saved(path, &["replay", "1"])["reused"], 4);
    assert_eq!(drive(path, &["1"], "")[0]["reason"], "terminal");
    let fork = saved(path, &["fork-run", "1", "alternative"]);
    assert_eq!(fork["wait"], pending["wait"]);
    assert_eq!(drive(path, &["2"], "")[0]["reason"], "approval");
    let denied = saved(path, &["resume", "2", "--step", "4", "false"]);
    assert_eq!(denied["failure"], "Approval.Denied");
    assert!(denied["checkpoint"].is_null());
    assert_eq!(denied["entry"]["effects"], json!([]));
    assert_eq!(saved(path, &["replay", "2"])["verified"], true);
}

#[test]
fn interrupted_wrong_or_malformed_responses_leave_the_same_wait() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let start = junior(path, 43);
    let huge = "x".repeat(17000);
    for input in [
        "",
        "bad json",
        &huge,
        r#"{"id":1,"step":2,"value":{"intent":"Question","source":"Trace"}}"#,
        r#"{"id":2,"step":1,"value":{"intent":"Question","source":"Trace"}}"#,
        r#"{"id":1,"step":1,"value":{"intent":"Question","source":"Bad"}}"#,
        r#"{"id":1,"step":1,"value":{"intent":"Question","source":"Trace","approve":true}}"#,
        r#"{"id":1,"step":1,"value":true}"#,
        r#"{"id":1,"step":1,"value":{"intent":"Question","source":"Release"},"step":2}"#,
    ] {
        let result = run(path, &["--app", "runs.sqlite", "drive", "1"], input);
        assert!(!result.status.success());
        assert_eq!(saved(path, &["runs", "1"]), start);
    }
    let denied = run(
        path,
        &[
            "--app",
            "runs.sqlite",
            "--allow",
            "issues.write",
            "drive",
            "1",
        ],
        "",
    );
    assert!(!denied.status.success());
    assert!(denied.stdout.is_empty());
    let trace = drive(
        path,
        &["1", "--limit", "1"],
        r#"{"id":1,"step":1,"value":{"intent":"Question","source":"Trace"}}"#,
    );
    assert_eq!(trace[1]["reason"], "limit");
    let current = saved(path, &["runs", "1"]);
    assert!(
        current["wait"]["args"]["evidence"]
            .as_str()
            .unwrap()
            .contains("Waiting for a worker was slower (92000 ms)")
    );
    let unsupported = junior(path, 42);
    assert_eq!(unsupported["id"], 2);
    let stop = drive(
        path,
        &["2"],
        r#"{"id":2,"step":1,"value":{"intent":"Question","source":"Unknown"}}"#,
    );
    assert_eq!(stop[1]["status"], "failed");
    assert_eq!(
        saved(path, &["runs", "2"])["failure"],
        "Problem.UnsupportedQuestion"
    );
    // A classified action must stop even with a well-formed source.
    assert_eq!(junior(path, 43)["id"], 3);
    let stop = drive(
        path,
        &["3"],
        r#"{"id":3,"step":1,"value":{"intent":"Action","source":"Runbook"}}"#,
    );
    assert_eq!(stop[1]["status"], "failed");
    assert_eq!(saved(path, &["runs", "3"])["failure"], "Problem.ReadOnly");
    assert_eq!(saved(path, &["replay", "3"])["reused"], 1);
}

#[test]
fn insufficient_evidence_stops_before_a_draft_or_write() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    junior(path, 42);
    let stop = drive(
        path,
        &["1"],
        r#"{"id":1,"step":1,"value":{"intent":"Question","source":"Runbook"}}
{"id":1,"step":2,"value":{"needs_deployment":false,"needs_ownership":false,"needs_timing":false}}
{"id":1,"step":3,"value":{"answerable":false,"metric":"unavailable","baseline":"SimilarLoad"}}
"#,
    );
    assert_eq!(stop.last().unwrap()["status"], "failed");
    let replay = saved(path, &["replay", "1"]);
    assert_eq!(replay["run"]["failure"], "Problem.InsufficientEvidence");
    assert_eq!(replay["reused"], 3);
    assert!(replay["run"]["wait"].is_null());
    assert!(replay["run"]["checkpoint"].is_null());
    assert_eq!(replay["run"]["entry"]["effects"], json!([]));
}

#[test]
fn instructions_must_be_static_and_manual_waits_are_never_model_requests() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let app = r#"workspace Example {
        struct Answer { ready: Bool }
        effect Decide.help() -> Answer
        provide { Decide.help: model "Answer carefully" }
        expose cli workflow ask() needs Decide.help { let result = await Decide.help() }
    }"#;
    for invalid in [
        app.replace("Answer carefully", " "),
        app.replace("\"Answer carefully\"", "variable"),
        app.replace("-> Answer", "-> Bool"),
        app.replace("-> Answer", ""),
    ] {
        fs::write(path.join("test.shr"), invalid).unwrap();
        assert!(
            !run(path, &["--app", "test.shr", "check"], "")
                .status
                .success()
        );
    }
    fs::write(
        path.join("test.shr"),
        app.replace("model \"Answer carefully\"", "manual"),
    )
    .unwrap();
    let start = command(
        path,
        &[
            "--app",
            "test.shr",
            "--db",
            "runs.sqlite",
            "call",
            "ask",
            "{}",
        ],
    );
    assert_eq!(start["wait"]["provider"], "manual");
    assert!(start["wait"].get("instruction").is_none());
    let result = drive(path, &["1"], r#"{"id":1,"step":1,"value":{"ready":true}}"#);
    assert_eq!(result.len(), 1);
    assert_eq!(result[0]["reason"], "manual");
    assert_eq!(saved(path, &["runs", "1"]), start);
}

#[test]
fn view_defaults_are_literals_or_text_from_the_selected_row() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let source = include_str!("../apps/desk.shr");
    let save = |suffix: &str| {
        fs::write(
            path.join("test.shr"),
            source.replace("label handoff.next \"New owner\"", suffix),
        )
        .unwrap();
    };
    let check = &["--app", "test.shr", "check"];
    save(
        r#"label handoff.next "New owner" default from owner
            label create_ticket.owner "Owner" default "On call""#,
    );
    let defaults = &command(path, check)["view"]["defaults"];
    assert_eq!(defaults["handoff.next"], json!({"from":"owner"}));
    assert_eq!(defaults["create_ticket.owner"], "On call");

    for invalid in [
        r#"label handoff.next "Owner" default from open"#,
        r#"label handoff.next "Owner" default from missing"#,
        r#"label create_ticket.owner "Owner" default from owner"#,
        r#"label create_ticket.id "Ticket" default "42""#,
        r#"label handoff.next "Owner" default from"#,
    ] {
        save(invalid);
        assert!(!run(path, check, "").status.success(), "{invalid}");
    }
}
