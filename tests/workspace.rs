use serde_json::{Value, json};
use shrapnel::{language::compile, runtime::Call, store::Store};
use std::{fs, process::Command};

const DESK: &str = include_str!("../apps/desk.shr");
const SEED: &str = include_str!("../apps/desk.seed.json");
const MAYA: &str = r#"{"id":42,"next":"Maya"}"#;

fn call(action: &str, args: Value) -> Call {
    Call {
        channel: "cli".into(),
        action: action.into(),
        args: serde_json::from_value(args).unwrap(),
    }
}

struct Lab(tempfile::TempDir);
impl Lab {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }
    fn run(&self, args: &[&str], success: bool) -> Value {
        let o = Command::new(env!("CARGO_BIN_EXE_shrapnel"))
            .arg("--db")
            .arg(self.0.path().join("demo.sqlite"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(o.status.success(), success, "{args:?} {o:?}");
        serde_json::from_slice(if success { &o.stdout } else { &o.stderr }).unwrap()
    }
    fn ok(&self, args: &[&str]) -> Value {
        self.run(args, true)
    }
    fn fails(&self, args: &[&str], msg: &str) {
        let error = self.run(args, false);
        assert!(error["error"].as_str().unwrap().contains(msg), "{error}");
    }
}

#[test]
fn compiler_diagnoses_bad_declarations_before_running() {
    for (old, new, msg) in [
        (
            "tickets.write, Mail.send",
            "tickets.write",
            "Must declare Mail.send",
        ),
        ("ticket.email,", "ticket.id,", "Expected Text"),
        ("owner: next", "id: next", "IDs cannot change"),
        (
            "require ticket.open else",
            "require ticket.owner else",
            "Expected Bool",
        ),
        ("{ticket.owner}", "{typo}", "Unknown value"),
        ("show owner", "show missing", "Unknown tickets field"),
        ("flag open", "flag owner", "Bool field"),
        ("label handoff.next", "label handoff.typo", "Unknown input"),
        ("expose web, cli, agent", "expose cli, agent", "expose web"),
        ("id: Int\n", "id: Text\n", "requires id"),
        ("owner: next", "owner: id", "Expected Text"),
        ("open: true)", "open: true, open: false)", "Duplicate field"),
    ] {
        let diagnostic = format!("{:#}", compile(&DESK.replace(old, new)).unwrap_err());
        assert!(
            diagnostic.contains("Line") && diagnostic.contains(msg),
            "{diagnostic}"
        );
    }
    assert!(compile(&(DESK.to_owned() + "extra")).is_err());
    let app = compile(DESK).unwrap();
    assert!(app.seed(r#"{"tickets":[{"id":1}]}"#).is_err());
    assert!(app.seed(&SEED.replace("43", "42")).is_err());
}

#[test]
fn agent_access_and_type_errors_leave_no_trace() {
    let l = Lab::new();
    let tools = l.ok(&["tools"]);
    assert_eq!(tools["tools"].as_array().unwrap().len(), 1);
    assert_eq!(tools["tools"][0]["name"], "handoff");
    l.fails(&["agent", "main", "handoff", MAYA], "fork");
    l.ok(&["fork", "night"]);
    l.fails(&["agent", "night", "close", r#"{"id":42}"#], "unavailable");
    l.fails(
        &["agent", "night", "handoff", r#"{"id":"42","next":"Maya"}"#],
        "Expected id",
    );
    l.fails(
        &["agent", "night", "handoff", r#"{"id":45,"next":"Leo"}"#],
        "Reopen",
    );
    l.fails(
        &["call", "handoff", r#"{"id":42,"next":"Maya","admin":true}"#],
        "Unexpected",
    );
    l.fails(
        &[
            "call",
            "handoff",
            r#"{"id":9007199254740992,"next":"Maya"}"#,
        ],
        "Expected id",
    );
    assert_eq!(l.ok(&["checkpoint", "night"])["checkpoint"], 2);
    assert_eq!(l.ok(&["checkpoint"])["checkpoint"], 1);
}

#[test]
fn stale_owner_and_good_proposal_rollback_then_select() {
    let l = Lab::new();
    l.ok(&["fork", "night"]);
    let preview = l.ok(&["agent", "night", "handoff", MAYA]);
    assert_eq!(
        preview["entry"]["effects"][0]["args"],
        json!({"to":"mira@example.test","body":"Maya is taking over your case from Ana."})
    );
    l.ok(&["agent", "night", "handoff", r#"{"id":43,"next":"Maya"}"#]);
    assert_eq!(l.ok(&["history"]).as_array().unwrap().len(), 1);
    l.ok(&["call", "handoff", r#"{"id":42,"next":"Leo"}"#]);
    let diff = l.ok(&["diff", "night"]);
    assert_eq!(diff["proposals"][0]["status"], "blocked");
    assert_eq!(diff["proposals"][1]["status"], "ready");
    l.fails(&["apply", "night", "4", "3"], "changed");
    assert_eq!(l.ok(&["checkpoint"])["checkpoint"], 5);
    l.ok(&["apply", "night", "4"]);
    l.fails(&["apply", "night", "4"], "already applied");
    let state = l.ok(&["state"]);
    assert_eq!(state["state"]["tickets"]["42"]["fields"]["owner"], "Leo");
    assert_eq!(state["state"]["tickets"]["43"]["fields"]["owner"], "Maya");
    assert_eq!(state["history"].as_array().unwrap().len(), 3);
    assert_eq!(
        state["history"][2]["entry"]["effects"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        l.ok(&["diff", "night"])["proposals"][1]["status"],
        "applied"
    );
}

#[test]
fn revision_matters_even_if_value_restored() {
    let l = Lab::new();
    l.ok(&["fork", "test"]);
    l.ok(&["agent", "test", "handoff", MAYA]);
    l.ok(&["call", "close", r#"{"id":42}"#]);
    l.ok(&["call", "reopen", r#"{"id":42}"#]);
    l.fails(&["apply", "test", "3"], "changed");
}

#[test]
fn fork_an_old_snapshot_and_keep_the_outbox_separate() {
    let l = Lab::new();
    l.ok(&["call", "handoff", MAYA]);
    l.ok(&["fork", "before", "--at", "1"]);
    l.ok(&["fork", "after"]);
    let branch = l.ok(&["state", "after"]);
    assert_eq!(branch["state"]["tickets"]["42"]["fields"]["owner"], "Maya");
    assert_eq!(branch["history"].as_array().unwrap().len(), 1);
    assert!(branch["history"][0]["entry"].is_null());
    assert_eq!(
        l.ok(&["state", "before"])["state"]["tickets"]["42"]["fields"]["owner"],
        "Ana"
    );
    l.fails(&["fork", "after"], "already exists");
    l.fails(&["fork", "nested", "--at", "3"], "Unknown");
}

#[test]
fn revoked_grant_and_wrong_branch_cannot_approve() {
    let l = Lab::new();
    l.ok(&["fork", "a"]);
    l.ok(&["agent", "a", "handoff", MAYA]);
    l.ok(&["fork", "b"]);
    l.fails(&["apply", "b", "3"], "Unknown proposal");
    l.fails(
        &["--allow", "tickets.write", "apply", "a", "3"],
        "Missing grant Mail.send",
    );
    l.fails(&["apply", "a", "3", "3"], "already applied");
    assert_eq!(l.ok(&["checkpoint"])["checkpoint"], 1);
}

#[test]
fn insert_conflict_and_dependent_changes() {
    let l = Lab::new();
    l.ok(&["fork", "a"]);
    let args = r#"{"id":100,"owner":"Léo","email":"new@example.test","subject":"📚"}"#;
    l.ok(&["call", "create_ticket", args, "--branch", "a"]);
    l.ok(&["call", "close", r#"{"id":100}"#, "--branch", "a"]);
    l.fails(&["apply", "a", "4"], "changed");
    l.ok(&["apply", "a", "3"]);
    l.ok(&["apply", "a", "4"]);
    l.fails(&["call", "create_ticket", args], "already exists");
    l.ok(&["fork", "b", "--at", "1"]);
    l.ok(&["call", "create_ticket", args, "--branch", "b"]);
    l.fails(&["apply", "b", "8"], "changed");
    assert_eq!(
        l.ok(&["state"])["state"]["tickets"]["100"]["fields"]["open"],
        false
    );
}

#[test]
fn late_failure_discards_edits_and_intents() {
    let p = compile(&DESK.replace(
        "from {ticket.owner}.\")",
        "from {ticket.owner}.\")\n    require false else \"Stop\"",
    ))
    .unwrap();
    let grants = p.grants();
    let mut db = Store::open(":memory:".as_ref(), p, populate(), grants).unwrap();
    let before = db.state("main").unwrap();
    assert!(
        db.call(
            "main",
            call("handoff", json!({"id":42,"next":"Maya"})),
            None
        )
        .is_err()
    );
    assert_eq!(before, db.state("main").unwrap());
}
fn populate() -> shrapnel::runtime::State {
    compile(DESK).unwrap().seed(SEED).unwrap()
}

#[test]
fn read_only_dependencies_block_an_otherwise_unchanged_write() {
    let p = compile(
        r#"
        workspace Ops {
          table shifts { id: Int active: Bool }
          table jobs { id: Int shift: Int }
          expose cli
          action assign(id: Int, shift: Int) needs shifts.read, jobs.write {
            let s = shifts.get(shift)
            require s.active else "Off duty"
            jobs.update(id, shift: shift)
          }
          expose cli
          action end(id: Int) needs shifts.write { shifts.update(id, active: false) }
        }
    "#,
    )
    .unwrap();
    let seed = p
        .seed(r#"{"shifts":[{"id":1,"active":true}],"jobs":[{"id":77,"shift":0}]}"#)
        .unwrap();
    let grants = p.grants();
    let mut db = Store::open(":memory:".as_ref(), p, seed, grants).unwrap();
    db.fork("schedule", None).unwrap();
    db.call("schedule", call("assign", json!({"id":77,"shift":1})), None)
        .unwrap();
    db.call("main", call("end", json!({"id":1})), None).unwrap();
    assert!(
        db.apply("schedule", &[3])
            .unwrap_err()
            .to_string()
            .contains("shifts #1")
    );
}

#[test]
fn portable_workspace_reopens_without_source_or_fixture() {
    let l = Lab::new();
    l.ok(&["fork", "night"]);
    l.ok(&["agent", "night", "handoff", MAYA]);
    let temp = tempfile::tempdir().unwrap();
    fs::copy(
        l.0.path().join("demo.sqlite"),
        temp.path().join("copy.sqlite"),
    )
    .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_shrapnel"))
        .current_dir(temp.path())
        .args(["--app", "copy.sqlite", "apply", "night", "3"])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(l.ok(&["checkpoint"])["checkpoint"], 1);
    l.fails(
        &["--app", "tests/fixtures/release.shr", "state"],
        "Program changed",
    );
}

#[test]
fn pr_rehearsal_blocks_new_commit_even_after_checks_pass() {
    let l = Lab::new();
    let app = "tests/fixtures/release.shr";
    l.ok(&["--app", app, "fork", "test"]);
    l.ok(&["--app", app, "agent", "test", "ready", r#"{"id":81}"#]);
    l.ok(&["--app", app, "call", "push", r#"{"id":81,"commit":"new"}"#]);
    l.fails(
        &[
            "--app",
            app,
            "call",
            "pass_checks",
            r#"{"id":81,"commit":"old"}"#,
        ],
        "another commit",
    );
    l.ok(&[
        "--app",
        app,
        "call",
        "pass_checks",
        r#"{"id":81,"commit":"new"}"#,
    ]);
    l.fails(&["--app", app, "apply", "test", "3"], "changed");
}

#[test]
fn two_reviewers_cannot_apply_the_same_change_twice() {
    let l = Lab::new();
    l.ok(&["fork", "night"]);
    l.ok(&["agent", "night", "handoff", MAYA]);
    let spawn = || {
        Command::new(env!("CARGO_BIN_EXE_shrapnel"))
            .arg("--db")
            .arg(l.0.path().join("demo.sqlite"))
            .args(["apply", "night", "3"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap()
    };
    let (mut a, mut b) = (spawn(), spawn());
    assert_ne!(a.wait().unwrap().success(), b.wait().unwrap().success());
    assert_eq!(l.ok(&["history"]).as_array().unwrap().len(), 2);
}
