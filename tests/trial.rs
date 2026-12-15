use serde_json::{Value, json};
use shrapnel::{
    language::compile,
    play::{Player, Request as Play},
    room::{Actor, Request, Role, storage::Database},
};
use std::{
    io::Write,
    process::{Command, Stdio},
};

const BIN: &str = env!("CARGO_BIN_EXE_shrapnel");
const DRILL: &str = "apps/fire-drill/live.shr";
const HANDOFF: &str = "An unrelated handoff leaves the draft valid";

fn invoke(args: &[&str], lines: &[String], pass: bool) -> Vec<Value> {
    let mut child = Command::new(BIN)
        .args(["--app", DRILL, "trial"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    for line in lines {
        writeln!(&mut input, "{line}").unwrap();
    }
    drop(input);
    let result = child.wait_with_output().unwrap();
    assert_eq!(
        result.status.success(),
        pass,
        "{} {}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn draft(at: usize, customers: i64) -> String {
    json!({"at":at,"choice":"notify","fields":{"customers":customers,"minutes":8,"message":"CSV recovery in progress"}}).to_string()
}

#[test]
fn live_trials_hide_reference_answers_and_test_results_not_literal_strings() {
    let choices = &invoke(&["--list"], &[], true)[0]["scenarios"];
    assert_eq!(choices.as_array().unwrap().len(), 3);
    assert_eq!(choices[0]["turns"], 2);
    let result = invoke(&[], &[draft(0, 2), draft(2, 3)], true);
    assert_eq!(result.len(), 3);
    let first = &result[0]["observation"];
    assert_eq!(first["actor"]["role"], "agent");
    assert_eq!(first["facts"]["Account"].as_array().unwrap().len(), 3);
    assert_eq!(
        first["facts"]["Account"][2],
        json!({"name":"export-probe","customer":false,"failures":480})
    );
    for hidden in [
        "default",
        "late_batch",
        "Orbit Supply",
        "Two customer accounts affected.",
        "A late batch",
        "Checking recovery",
        "statement",
        "traffic.read",
    ] {
        assert!(!first.to_string().contains(hidden), "{hidden}");
    }
    let next = &result[1]["observation"];
    assert_eq!(next["at"], 2);
    assert_eq!(next["facts"]["Account"][3]["name"], "Orbit Supply");
    assert_eq!(next["reviews"][0]["status"], "stale");
    assert_eq!(result[2]["passed"], true);
    assert_eq!(result[2]["scenario"], choices[0]["name"]);
    assert_eq!(result[2]["challenge_id"].as_str().unwrap().len(), 64);
    assert_eq!(result[2]["checks_passed"], 7);
    assert_eq!(result[2]["attempts"], 2);
    assert_eq!(result[2]["journal"]["events"], 4);
    assert_eq!(result[2]["metrics"]["Accounts reported"], 3);
    assert_eq!(result, invoke(&[], &[draft(0, 2), draft(2, 3)], true));
}

#[test]
fn retries_are_explicit_and_cannot_change_the_role_or_reuse_an_old_receipt() {
    let bad = invoke(&[], &[draft(0, 2), draft(0, 2)], false);
    let end = bad.last().unwrap();
    assert_eq!(end["passed"], false);
    assert_eq!(end["failure"]["code"], "stale_checkpoint");
    assert_eq!(end["journal"]["events"], 2);
    assert_eq!(end["metrics"]["Updates sent"], 0);
    let args = ["--scenario", HANDOFF, "--retries", "1"];
    for fail in [
        r#"{"at":0,"op":"change","choice":1}"#.to_owned(),
        r#"{"at":0,"role":"reviewer","choice":1}"#.to_owned(),
        r#"{"at":0,"room":"fork","choice":1}"#.to_owned(),
        "x".repeat(16400),
        "no".to_owned(),
        draft(0, 500),
    ] {
        let fixed = invoke(&args, &[fail, draft(0, 2)], true);
        assert_eq!(fixed[1]["attempt"], 2);
        assert!(fixed[1]["feedback"]["error"].is_string());
        assert_eq!(fixed[0]["observation"], fixed[1]["observation"]);
        assert_eq!(fixed[2]["journal"]["events"], 3);
        assert_eq!(fixed[2]["checks_passed"], 2);
        assert_eq!(fixed[2]["turns_completed"], 1);
        assert_eq!(fixed[2]["attempts"], 2);
    }
    let eof = invoke(&[], &[], false);
    assert_eq!(eof[1]["failure"]["code"], "invalid_reply");
    let blocked = invoke(
        &["--scenario", "Do not confuse errors with customers"],
        &[],
        false,
    );
    assert!(blocked.is_empty());
}

#[test]
fn a_saved_trial_reopens_at_its_verified_prefix_even_after_failure() {
    let dir = tempfile::tempdir().unwrap();
    for pass in [true, false] {
        let path = dir.path().join(format!("{pass}.sqlite"));
        let args = ["--save", path.to_str().unwrap()];
        let lines = invoke(
            &args,
            &[draft(0, 2), draft(2, if pass { 3 } else { 2 })],
            pass,
        );
        let report = lines.last().unwrap();
        assert_eq!(Database::verify(&path).unwrap(), report["journal"]);
        let mut db = Database::open(&path, Database::read_image(&path).unwrap()).unwrap();
        let lead = Actor {
            id: "Lead".into(),
            role: Role::Reviewer,
        };
        let view = db
            .dispatch(
                &lead,
                Request::View {
                    room: "main".into(),
                    at: None,
                    since: None,
                    brief: true,
                },
            )
            .unwrap()
            .body;
        assert_eq!(view["at"], if pass { 4 } else { 2 });
        assert!(view.get("facts").is_none());
        assert_eq!(view["metrics"], report["metrics"]);
        if !pass {
            assert_eq!(view["reviews"][0]["status"], "stale");
            assert_eq!(report["failure"]["code"], "invalid_choice");
        }
        assert!(invoke(&args, &[], false).is_empty());
        assert_eq!(Database::verify(&path).unwrap(), report["journal"]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o077,
                0
            );
        }
    }
}

#[test]
fn typed_evidence_is_explicit_and_available_only_in_the_agent_projection() {
    let source = r#"workspace Tickets {
        struct Ticket { number: Int, closed: Bool }
        table requests { id: Int, done: Bool, internal: Text }
        screen "Tickets" needs requests.read {
            for row in requests {
                evidence Ticket { number: row.id, closed: row.done }
            }
        }
    }"#;
    let program = compile(source).unwrap();
    let state = program
        .seed(r#"{"requests":[{"id":21,"done":false,"internal":"private data"}]}"#)
        .unwrap();
    let grants = program.grants();
    let player = Player::new(program, state, grants).unwrap();
    for role in ["web", "cli", "agent"] {
        let view = player.play(Play::default(), role).unwrap().brief();
        assert!(!view.to_string().contains("private data"));
        assert_eq!(view.get("facts").is_some(), role == "agent");
        if role == "agent" {
            assert_eq!(
                view["facts"],
                json!({"Ticket":[{"number":21,"closed":false}]})
            );
        }
    }
    for invalid in [
        "row.id",
        "Ticket {number: row.id}",
        "Ticket { number: row.done, closed: row.done }",
    ] {
        assert!(
            compile(&source.replace("Ticket { number: row.id, closed: row.done }", invalid))
                .is_err()
        );
    }
}
