use serde_json::{Value, json};
use shrapnel::language::compile;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

const ARG: &str = r#"{"id":42}"#;
const REC: &str = r#"{"team":"Identity","evidence":["Invalid token"]}"#;

struct Lab {
    root: tempfile::TempDir,
    app: PathBuf,
}
impl Lab {
    fn new(app: &str) -> Self {
        Self {
            root: tempfile::tempdir().unwrap(),
            app: PathBuf::from(app),
        }
    }
    fn file(&self) -> PathBuf {
        self.root.path().join("work.sqlite")
    }
    fn command(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_shrapnel"));
        cmd.arg("--app").arg(&self.app);
        if self.file() != self.app {
            cmd.arg("--db").arg(self.file());
        }
        cmd
    }
    fn raw(&self, args: &[&str]) -> Output {
        self.command().args(args).output().unwrap()
    }
    fn ok(&self, args: &[&str]) -> Value {
        let o = self.raw(args);
        assert!(
            o.status.success(),
            "{args:?} {}",
            String::from_utf8_lossy(&o.stderr)
        );
        serde_json::from_slice(&o.stdout).unwrap()
    }
    fn fails(&self, args: &[&str], msg: &str) {
        let output = self.raw(args);
        assert!(!output.status.success(), "{args:?}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains(msg), "{error}");
    }
    fn start(&self) {
        self.ok(&["call", "route", ARG]);
    }
    fn wait(&self) {
        self.start();
        self.ok(&["resume", "1", "--step", "1", REC]);
    }
    fn dispatch() -> Self {
        Self::new("apps/dispatch.shr")
    }
    fn program(code: &str) -> Self {
        let mut lab = Self::new("app.shr");
        lab.app = lab.root.path().join("temp.shr");
        fs::write(&lab.app, code).unwrap();
        lab
    }
}

#[test]
fn layered_types_and_capabilities_are_checked_transitively() {
    let app = r#"workspace Test {
        enum Problem { Closed }
        table rows { id: Int open: Bool }
        layer Read = { rows.read }
        layer Review = { Read }
        fn available(id: Int) -> Bool needs { Read } fails { Problem } {
            let row = rows.get(id)
            if row.open { return true }
            fail Problem.Closed
        }
        expose cli
        action check(id: Int) needs { Review } fails { Problem } {
            let ok = available(id)
        }
    }"#;
    assert!(compile(app).is_ok());
    for (old, new, reason) in [
        ("needs { Review }", "", "Must declare rows.read"),
        (
            "{ Review } fails { Problem }",
            "{ Review }",
            "Must declare failures",
        ),
        ("fail Problem.Closed", "fail Problem.Other", "Unknown error"),
        ("fail Problem.Closed", "", "must return"),
        ("return true", "return 0", "Expected Bool"),
        (
            "return true",
            "rows.update(id, open: false)",
            "cannot write tables",
        ),
        (
            "let ok = available(id)",
            "let ok = await Check.get(id)",
            "Only workflows",
        ),
    ] {
        let err = format!("{:#}", compile(&app.replace(old, new)).unwrap_err());
        assert!(err.contains(reason), "{err}");
    }
}

#[test]
fn provider_contracts_are_checked() {
    let app = r#"workspace A {
        fn lookup(id: Int) -> Text {return "hello"}
        effect Lookup.get(id: Int) -> Text
        provide { Lookup.get: lookup }
    }"#;
    assert!(compile(app).is_ok());
    for handler in ["approval", "outbox", "missing"] {
        assert!(compile(&app.replace(": lookup", &format!(": {handler}"))).is_err());
    }
    assert!(compile(&app.replace("fn lookup(id: Int)", "fn lookup(id: Bool)")).is_err());
}

#[test]
fn functions_structs_collections_arithmetic_and_nested_fields_execute() {
    let l = Lab::program(
        r#"workspace Orders {
        enum Tier { Basic, Pro }
        struct Item { id: Int, tier: Tier }
        fn make(id: Int) -> Item {return Item { id: id + 1, tier: Tier.Pro }}
        effect Invoice.create(line: Item)
        expose cli, agent
        action batch(items: Vec<Item>) needs Invoice.create {
            for item in items {
                if item.tier == Tier.Basic {
                    let upgraded = make(item.id)
                    emit Invoice.create(upgraded)
                } else {
                    emit Invoice.create(item)
                }
            }
            let fixed = [make(0), make(1)]
            require len(fixed) > 1 else "Wrong size"
        }
    }"#,
    );
    let value = l.ok(&[
        "call",
        "batch",
        r#"{"items":[{"id":4,"tier":"Basic"},{"id":9,"tier":"Pro"}]}"#,
    ]);
    let intents = &value["entry"]["effects"];
    assert_eq!(intents[0]["args"]["line"], json!({"id":5,"tier":"Pro"}));
    assert_eq!(intents[1]["args"]["line"]["id"], 9);
    l.fails(
        &["call", "batch", r#"{"items":[{"id":0,"tier":"Invalid"}]}"#],
        "Expected items",
    );
    l.fails(
        &[
            "call",
            "batch",
            r#"{"items":[{"id":9007199254740991,"tier":"Basic"}]}"#,
        ],
        "Integer out of range",
    );
    let tools = l.ok(&["tools"]);
    assert_eq!(
        tools["tools"][0]["inputSchema"]["properties"]["items"]["items"]["properties"]["tier"]["enum"],
        json!(["Basic", "Pro"])
    );
}

#[test]
fn a_durable_run_can_move_between_processes_without_its_modules() {
    let mut l = Lab::dispatch();
    l.start();
    l.app = l.file();
    assert_eq!(
        l.ok(&["plan"])["waiting"][0]["wait"]["effect"],
        "Triage.suggest"
    );
    l.fails(
        &[
            "resume",
            "1",
            "--step",
            "1",
            r#"{"team":"Bad","evidence":[]}"#,
        ],
        "Invalid reply",
    );
    let wait = l.ok(&["resume", "1", "--step", "1", REC]);
    assert_eq!(wait["wait"]["args"]["channel"], "#identity");
    l.fails(&["resume", "1", "--step", "1", REC], "Stale reply");
    l.fails(
        &[
            "--allow",
            "issues.write",
            "resume",
            "1",
            "--step",
            "2",
            "true",
        ],
        "Missing grant",
    );
    assert_eq!(l.ok(&["checkpoint"])["checkpoint"], 1);
    let result = l.ok(&["resume", "1", "--step", "2", "true"]);
    assert_eq!(result["status"], "completed");
    assert_eq!(result["entry"]["effects"][0]["preview"], true);
    assert_eq!(result["entry"]["answers"].as_array().unwrap().len(), 2);
    l.fails(&["resume", "1", "--step", "2", "true"], "no longer waiting");
    assert_eq!(l.ok(&["replay", "1"])["reused"], 2);
    assert_eq!(l.ok(&["replay", "1"])["verified"], true);
    assert_eq!(l.ok(&["history"]).as_array().unwrap().len(), 2);
    assert_eq!(
        l.ok(&["state"])["state"]["issues"]["42"]["fields"]["owner"],
        "#identity"
    );
}

#[test]
fn typed_failures_and_denials_do_not_commit() {
    let l = Lab::dispatch();
    l.wait();
    let denied = l.ok(&["resume", "1", "--step", "2", "false"]);
    assert_eq!(denied["failure"], "Approval.Denied");
    assert_eq!(l.ok(&["replay", "1"])["verified"], true);
    l.start();
    let failed = l.ok(&[
        "resume",
        "2",
        "--step",
        "1",
        r#"{"team":"Platform","evidence":[]}"#,
    ]);
    assert_eq!(failed["failure"], "routing.Error.MissingEvidence");
    assert_eq!(failed["entry"]["effects"], json!([]));
    assert_eq!(l.ok(&["checkpoint"])["checkpoint"], 1);
    assert_eq!(l.ok(&["replay", "2"])["verified"], true);
}

#[test]
fn a_fork_never_carries_approval_and_matching_inputs_are_mandatory() {
    let l = Lab::dispatch();
    l.wait();
    l.ok(&["resume", "1", "--step", "2", "true"]);
    l.fails(
        &["fork-run", "1", "unsafe", "--after", "2"],
        "fresh decision",
    );
    l.fails(
        &[
            "fork-run",
            "1",
            "other",
            "--after",
            "1",
            "--args",
            r#"{"id":43}"#,
        ],
        "Divergent",
    );
    let fork = l.ok(&["fork-run", "1", "other"]);
    assert_eq!(fork["wait"]["effect"], "Review.approve");
    assert_eq!(fork["parent"], 1);
    assert_eq!(
        l.ok(&["fork-run", "1", "new", "--after", "0"])["wait"]["step"],
        1
    );
    l.ok(&["resume", "2", "--step", "2", "true"]);
    assert_eq!(l.ok(&["checkpoint"])["checkpoint"], 2);
    assert_eq!(
        l.ok(&["diff", "other"])["proposals"][0]["status"],
        "blocked"
    );
}

#[test]
fn intervening_edits_are_preserved_across_wakes() {
    let l = Lab::dispatch();
    l.wait();
    l.ok(&["call", "resolve", r#"{"id":43}"#]);
    l.ok(&["resume", "1", "--step", "2", "true"]);
    let state = l.ok(&["state"]);
    assert_eq!(state["state"]["issues"]["43"]["fields"]["open"], false);
    let l = Lab::dispatch();
    l.wait();
    l.ok(&["call", "resolve", ARG]);
    l.fails(&["resume", "1", "--step", "2", "true"], "changed while");
    assert_eq!(l.ok(&["history"]).as_array().unwrap().len(), 2);
}

#[test]
fn approval_inside_a_loop_replays_without_publishing_early_writes() {
    let l = Lab::program(
        r#"workspace A {
        table rows { id: Int }
        effect Ask.check(id: Int) -> Bool
        effect Mail.send(id: Int)
        provide { Ask.check: approval }
        expose cli
        workflow add(ids: Vec<Int>) needs { rows.write, Ask.check, Mail.send } {
            for id in ids {
                rows.insert(id: id)
                emit Mail.send(id)
                let ok = await Ask.check(id)
            }
        }
    }"#,
    );
    l.ok(&["call", "add", r#"{"ids":[1,2]}"#]);
    let next = l.ok(&["resume", "1", "--step", "1", "true"]);
    assert_eq!(next["wait"]["args"]["id"], 2);
    assert_eq!(l.ok(&["state"])["state"]["rows"], json!({}));
    assert_eq!(l.ok(&["checkpoint"])["checkpoint"], 1);
    let done = l.ok(&["resume", "1", "--step", "2", "true"]);
    assert_eq!(done["entry"]["effects"].as_array().unwrap().len(), 2);
    assert_eq!(l.ok(&["replay", "1"])["verified"], true);
}

#[test]
fn a_proposing_agent_finishes_on_its_fork_then_main_rechecks_the_journal() {
    let l = Lab::dispatch();
    l.ok(&["fork", "trial"]);
    l.ok(&["agent", "trial", "route", ARG]);
    l.ok(&["resume", "1", "--step", "1", REC]);
    l.ok(&["resume", "1", "--step", "2", "true"]);
    assert_eq!(l.ok(&["checkpoint"])["checkpoint"], 1);
    let plan = l.ok(&["why", "3"]);
    assert_eq!(plan["pending_intents"], 1);
    assert_eq!(
        plan["steps"][0]["entry"]["answers"][1]["request"]["provider"],
        "approval"
    );
    l.ok(&["apply", "trial", "3"]);
    l.fails(&["apply", "trial", "3"], "already applied");
}

#[test]
fn plan_distinguishes_a_prerequisite_from_a_conflict() {
    let l = Lab::new("tests/fixtures/release.shr");
    l.ok(&["fork", "trial"]);
    l.ok(&[
        "call",
        "pass_checks",
        r#"{"id":82,"commit":"a206c17"}"#,
        "--branch",
        "trial",
    ]);
    l.ok(&["agent", "trial", "ready", r#"{"id":81}"#]);
    l.ok(&["agent", "trial", "ready", r#"{"id":82}"#]);
    let plan = l.ok(&["explain", "5"]);
    assert_eq!(plan["order"], json!([3, 5]));
    assert_eq!(plan["steps"][1]["status"], "dependent");
    assert_eq!(plan["requires_selection"], json!([3]));
    assert_eq!(plan["can_apply_selection"], false);
    assert_eq!(
        l.ok(&["plan", "trial", "5", "3"])["can_apply_selection"],
        true
    );
    l.fails(&["apply", "trial", "5"], "changed");
    l.ok(&["apply", "trial", "5", "3"]);
    assert_eq!(l.ok(&["diff", "trial"])["proposals"][1]["status"], "ready");
}

#[test]
fn plans_propagate_blockers_through_a_chain() {
    let l = Lab::new("apps/desk.shr");
    l.ok(&["fork", "trial"]);
    for owner in ["A", "B", "C"] {
        l.ok(&[
            "agent",
            "trial",
            "handoff",
            &json!({"id":42,"next":owner}).to_string(),
        ]);
    }
    let value = l.ok(&["why", "5"]);
    assert_eq!(value["requires_selection"], json!([3, 4]));
    assert_eq!(value["steps"][2]["dependencies"], json!([4]));
    l.ok(&["call", "close", ARG]);
    assert_eq!(l.ok(&["why", "5"])["blocked"], json!([3, 4, 5]));
    l.fails(&["apply", "trial", "3", "4", "5"], "changed");
}

#[test]
fn concurrent_resumes_commit_exactly_once() {
    let l = Lab::dispatch();
    l.wait();
    let spawn = || {
        l.command()
            .args(["resume", "1", "--step", "2", "true"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap()
    };
    let (mut a, mut b) = (spawn(), spawn());
    assert_ne!(a.wait().unwrap().success(), b.wait().unwrap().success());
    assert_eq!(l.ok(&["history"]).as_array().unwrap().len(), 2);
}

#[test]
fn preflight_explains_the_first_wait_without_creating_a_run() {
    let l = Lab::dispatch();
    let result = l.ok(&["plan", "--action", "route", "--args", ARG]);
    assert_eq!(result["complete"], false);
    assert_eq!(result["wait"]["effect"], "Triage.suggest");
    assert_eq!(result["declared_providers"]["Review.approve"], "approval");
    assert_eq!(l.ok(&["runs"]), json!([]));
    assert_eq!(l.ok(&["checkpoint"])["checkpoint"], 1);
}

#[test]
fn disabled_handlers_and_function_failure_propagate_to_the_caller() {
    let app = r#"workspace C {
      enum Fault { NotAllowed }
      fn allowed(id: Int) -> Bool fails { Fault } {
        if id < 1 { fail Fault.NotAllowed }
        return true
      }
      effect Chat.post(id: Int)
      provide { Chat.post: disabled }
      expose cli
      action post(id: Int) needs Chat.post fails { Fault } {
        if allowed(id) { emit Chat.post(id) }
      }
    }"#;
    let l = Lab::program(app);
    l.fails(&["call", "post", ARG], "disabled by provider");
    let failure: Value =
        serde_json::from_slice(&l.raw(&["call", "post", r#"{"id":0}"#]).stderr).unwrap();
    assert_eq!(failure["failure"], "Fault.NotAllowed");
    assert_eq!(l.ok(&["checkpoint"])["checkpoint"], 1);
}

const INVENTORY: &str = r#"workspace Inventory {
  table items { id: Int, price: Int, sold: Bool }
  effect Review.confirm(count: Int) -> Bool
  effect Audit.send(value: Int)
  provide { Review.confirm: approval }

  expose cli, agent
  action add(id: Int) needs items.write {
    items.insert(id: id, price: id, sold: false)
  }

  expose cli, agent
  action report() needs items.read, Audit.send {
    emit Audit.send(items.count())
    emit Audit.send(items.count(sold: true))
    emit Audit.send(items.sum(price))
  }

  expose cli
  workflow check() needs items.read, Review.confirm {
    let approved = await Review.confirm(items.count(sold: false))
  }

  expose cli, agent
  action duplicate() needs items.write, Audit.send {
    for item in items {
      items.insert(id: item.id + 100, price: item.price, sold: false)
      emit Audit.send(item.id)
    }
  }
}"#;

#[test]
fn an_insert_invalidates_an_empty_scan_before_approval_or_workflow_resume() {
    let l = Lab::program(INVENTORY);
    l.ok(&["fork", "branch"]);
    l.ok(&["agent", "branch", "report"]);
    l.ok(&["call", "check"]);
    l.ok(&["call", "add", r#"{"id":42}"#]);
    let reason = "Table items changed from 0 to 1 rows";
    l.fails(&["apply", "branch", "3"], reason);
    l.fails(&["resume", "1", "--step", "1", "true"], reason);
    assert_eq!(l.ok(&["why", "3"])["blocked"], json!([3]));
    assert_eq!(l.ok(&["runs", "1"])["status"], "waiting");
}

#[test]
fn table_iteration_uses_id_order_and_does_not_visit_its_own_inserts() {
    let l = Lab::program(INVENTORY);
    l.ok(&["call", "add", r#"{"id":9}"#]);
    l.ok(&["call", "add", r#"{"id":2}"#]);
    l.ok(&["fork", "trial"]);
    l.ok(&["agent", "trial", "duplicate"]);
    l.ok(&["agent", "trial", "report"]);
    let plan = l.ok(&["why", "6"]);
    assert_eq!(plan["requires_selection"], json!([5]));
    l.ok(&["apply", "trial", "5", "6"]);
    let history = l.ok(&["history"]);
    let duplicate = &history[3]["entry"];
    assert_eq!(duplicate["table_sizes"]["items"], 2);
    assert_eq!(duplicate["effects"][0]["args"]["value"], 2);
    assert_eq!(duplicate["effects"][1]["args"]["value"], 9);
    let report = &history[4]["entry"]["effects"];
    assert_eq!(report[0]["args"]["value"], 4);
    assert_eq!(report[1]["args"]["value"], 0);
    assert_eq!(report[2]["args"]["value"], 22);
}

#[test]
fn table_reads_require_grants_and_aggregates_check_their_columns() {
    for (before, after, expected) in [
        (
            "items.read, Audit.send",
            "Audit.send",
            "Must declare items.read",
        ),
        (
            "items.write, Audit.send",
            "Audit.send",
            "Must declare items.read",
        ),
        ("items.sum(price)", "items.sum(sold)", "Expected an Int"),
        (
            "items.count(sold: true)",
            "items.count(sold: 0)",
            "Expected Bool",
        ),
        (
            "items.sum(price)",
            "items.sum(absent)",
            "Unknown field absent",
        ),
    ] {
        let e = compile(&INVENTORY.replace(before, after)).unwrap_err();
        assert!(format!("{e:#}").contains(expected), "{e:#}");
    }
    let l = Lab::program(INVENTORY);
    l.ok(&["call", "add", r#"{"id":9007199254740991}"#]);
    l.ok(&["call", "add", r#"{"id":1}"#]);
    l.fails(&["call", "report"], "Integer out of range");
}

#[test]
fn a_point_edit_preserves_the_original_tree_and_its_ordered_wire_format() {
    let program = compile(INVENTORY).unwrap();
    let seed = program
        .seed(r#"{"items":[{"id":9,"price":99,"sold":false},{"id":2,"price":7,"sold":true}]}"#)
        .unwrap();
    let original = serde_json::to_string(&seed).unwrap();
    assert_eq!(
        original,
        r#"{"items":{"2":{"version":1,"fields":{"id":2,"price":7,"sold":true}},"9":{"version":1,"fields":{"id":9,"price":99,"sold":false}}}}"#
    );
    let (after, _) = program
        .plan(
            &seed,
            2,
            shrapnel::runtime::Call {
                channel: "cli".into(),
                action: "duplicate".into(),
                args: Default::default(),
            },
            &program.grants(),
        )
        .unwrap();
    assert_eq!(after["items"].size(), 4);
    assert_eq!(serde_json::to_string(&seed).unwrap(), original);
    let mut copy = after.clone();
    copy.get_mut("items")
        .unwrap()
        .get_mut(&2)
        .unwrap()
        .fields_mut()
        .insert("price".into(), json!(500));
    assert_eq!(after["items"][&2].fields["price"], 7);
    assert_eq!(seed["items"][&2].fields["price"], 7);
}

#[test]
fn reused_loop_bindings_preserve_outer_values_local_scopes_and_entry_revisions() {
    let p = compile(
        r#"workspace Rebind {
        table issues { id: Int, title: Text, attempts: Int }
        effect Audit.note(id: Int, line: Text, version: Revision)
        expose agent
        action inspect() needs issues.write, Audit.note {
            let anchor = issues.get(2)
            for item in issues {
                let original = item.attempts
                for offset in [1, 2] {
                    let next = original + offset
                    let note = "{anchor.title} · {item.title} · {next}"
                    issues.update(item.id, attempts: next)
                    emit Audit.note(item.id, note, revision(item))
                }
            }
            let item = issues.get(1)
            emit Audit.note(item.id, "{item.title} · {item.attempts}", revision(item))
        }
    }"#,
    )
    .unwrap();
    let initial = p
        .seed(
            r#"{"issues":[
        {"id":2,"title":"Second","attempts":20},
        {"id":1,"title":"First","attempts":10}
    ]}"#,
        )
        .unwrap();
    let call = shrapnel::runtime::Call {
        channel: "agent".into(),
        action: "inspect".into(),
        args: Default::default(),
    };
    let (after, entry) = p.plan(&initial, 2, call, &p.grants()).unwrap();
    assert_eq!(
        entry
            .effects
            .iter()
            .map(|effect| &effect.args["line"])
            .collect::<Vec<_>>(),
        vec![
            "Second · First · 11",
            "Second · First · 12",
            "Second · Second · 21",
            "Second · Second · 22",
            "First · 12"
        ]
    );
    assert!(
        entry.effects[..4]
            .iter()
            .all(|effect| effect.args["version"] == 1)
    );
    assert_eq!(entry.effects[4].args["version"], 2);
    assert_eq!(initial["issues"][&1].fields["attempts"], 10);
    assert_eq!(after["issues"][&1].fields["attempts"], 12);
    assert_eq!(after["issues"][&2].fields["attempts"], 22);
}

#[test]
fn habits_from_other_languages_get_an_answer() {
    let app = |body: &str, page: &str| {
        format!(
            r#"app Hours

table entries {{ id: Int, minutes: Int }}

fn part(minutes: Int) -> Int:
    return {body}

pub(web) spark add(minutes: Int):
    needs entries.write
    entries.insert(id: entries.count() + 1, minutes: minutes)

page "Hours":
    needs entries.read
    for e in entries:
        {page}
"#
        )
    };
    let fails = |body: &str, page: &str| format!("{:#}", compile(&app(body, page)).unwrap_err());
    let (body, page) = ("minutes / 60", "text \"{e.minutes}\"");
    assert!(compile(&app(body, page)).is_ok());
    for (body, page, line, message) in [
        ("minutes % 60", page, 6, "There is no `%`"),
        ("minutes * 1.5", page, 6, "Numbers are whole"),
        (
            body,
            "text \"{e.minutes / 60} h\"",
            15,
            "not `e.minutes / 60`",
        ),
        (
            body,
            "text \"{part(e.minutes)} h\"",
            15,
            "not `part(e.minutes)`",
        ),
        (body, "text \"{}\"", 15, "Only a name or a field"),
    ] {
        let error = fails(body, page);
        assert!(error.contains(message), "{error}");
        assert!(error.contains(&format!("Line {line},")), "{error}");
    }
    let gone = app(body, page).replace(
        "entries.insert(id: entries.count() + 1, ",
        "entries.delete(",
    );
    let gone = format!("{:#}", compile(&gone).unwrap_err());
    assert!(gone.contains("Rows cannot be deleted"), "{gone}");
    let unread = app(body, page).replace(
        "    return minutes / 60",
        "    for e in entries:\n        return e.minutes\n    return minutes / 60",
    );
    let unread = format!("{:#}", compile(&unread).unwrap_err());
    assert!(
        unread.contains("Must declare entries.read") && unread.contains("`entries`"),
        "{unread}"
    );
}
