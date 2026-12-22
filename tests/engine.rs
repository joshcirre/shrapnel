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
            "Must declare rows.write",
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
fn an_agent_proposes_dates_and_deletions_that_hold_on_a_later_day() {
    let lab = Lab::program(
        r#"app Loans

table loans { id: Int, item: Text, due: Date?, back_by: Time, value: Int }

pub(cli, agent) spark lend(item: Text, due: Date?, back_by: Time, value: Int):
    needs loans.write
    loans.insert(item: item, due: due, back_by: back_by, value: value)

pub(cli, agent) spark later(id: Int, days: Int):
    needs loans.write
    let loan = loans.get(id)
    require loan.due != none and loan.due >= today() else "That one is late."
    loans.update(id, due: loan.due + days)

pub(cli, agent) spark give_back(id: Int):
    needs loans.write
    loans.delete(id)
"#,
    );
    let on = |day: &str, args: &[&str]| {
        let output = lab.command().env("SHRAPNEL_NOW", day).args(args).output();
        let output = output.unwrap();
        let text = if output.status.success() {
            output.stdout
        } else {
            output.stderr
        };
        serde_json::from_slice::<Value>(&text).unwrap()
    };
    let tools = on("2026-12-24", &["tools"]);
    let lend = &tools["tools"][2]["inputSchema"]["properties"];
    assert_eq!(
        lend["due"]["anyOf"],
        json!([{"type":"string","format":"date"},{"type":"null"}])
    );
    assert_eq!(
        lend["back_by"]["description"],
        "A time of day, such as 14:05"
    );
    let drill = r#"{"item":"Drill","due":"2026-12-30","back_by":"18:00","value":8900}"#;
    on("2026-12-24", &["call", "lend", drill]);
    for (args, reason) in [
        (
            r#"{"item":"Saw","back_by":"18:00","value":1}"#,
            "Missing due. Write null if there is none",
        ),
        (
            r#"{"item":"Saw","due":"tomorrow","back_by":"18:00","value":1}"#,
            "Expected due to be Date?, such as 2026-07-31",
        ),
        (
            r#"{"item":"Saw","due":null,"back_by":"6pm","value":1}"#,
            "Expected back_by to be Time, such as 14:05",
        ),
    ] {
        let reply = on("2026-12-24", &["call", "lend", args]);
        assert_eq!(reply["error"], reason);
    }
    on("2026-12-24", &["fork", "try"]);
    on(
        "2026-12-24",
        &["agent", "try", "later", r#"{"id":1,"days":3}"#],
    );
    on("2026-12-24", &["agent", "try", "give_back", r#"{"id":1}"#]);
    let gone = &on("2026-12-24", &["diff", "try"])["proposals"][1]["entry"]["records"][0];
    assert_eq!(
        (&gone["before"]["due"], &gone["after"], &gone["deleted"]),
        (&json!("2027-01-02"), &Value::Null, &json!(true))
    );
    // It was in time when the agent asked, so it still is.
    let applied = on("2027-01-20", &["apply", "try", "4", "5"]);
    assert!(applied["error"].is_null(), "{applied}");
    let state = on("2027-01-20", &["state"]);
    assert_eq!(state["state"]["loans"], json!({}));
    on("2027-01-20", &["call", "lend", drill]);
    let state = on("2027-01-20", &["state"]);
    assert_eq!(state["state"]["loans"]["2"]["fields"]["id"], 2, "{state}");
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
            "has no column `absent`",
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

/// Each of these was written by somebody who had to guess.
#[test]
fn a_wrong_guess_leads_to_the_right_spelling() {
    let app = |declared: &str, body: &str, page: &str| {
        format!(
            r#"app Loans

enum Kind {{ Tool, Book }}
table loans {{ id: Int, item: Text, kind: Kind, back: Bool, due: Date?, cents: Int, since: DateTime }}
{declared}
pub(web) spark go(id: Int):
    needs loans.write
    let loan = loans.get(id)
    var last: Date? = none
    var total = 0
    {body}
    loans.update(id, cents: total)

page "Loans":
    needs loans.read
    {page}
"#
        )
    };
    let fine = r#"title "Loans""#;
    compile(&app("", "total += 1", fine)).unwrap();
    let check = |source: String, line: &str, advice: &str| {
        let error = format!("{:#}", compile(&source).unwrap_err());
        assert!(error.contains(advice), "{line}: {error}");
    };
    for (line, advice) in [
        ("table a { id: Int, price: Money }", "Store cents as an Int"),
        ("table a { id: Int, name: String }", "Write `Text`"),
        ("table a { id: Int, names: Text[] }", "`Vec<Text>`"),
        ("table a { id: Int, loan: loans }", "loans.get(id)"),
        (
            "table a { id: Int, done: Bool default false }",
            "Write `=` before the default of a column",
        ),
        ("const LIMIT = 20", "`fn limit() -> Int:`"),
        ("class Size:\n    wide: Int", "Write `struct Size:`"),
        ("from helpers import tidy", "`import helpers`"),
        ("enum Size { Small | Large }", "names with commas"),
        (
            "table a { id: Int primary key }",
            "Begin a table with `id: Int`",
        ),
        (
            "table a { id: Int, name: Text unique }",
            "`require tasks.count",
        ),
        ("table a { id: Int, name: Text not null }", "ends in `?`"),
        ("table a { id: Int, name Text }", "Write `name: Text`."),
        (
            "fn half(Int n) -> Int:\n    return n / 2",
            "Write `n: Int`.",
        ),
        (
            "fn check(id: Int):\n    return id",
            "as in `fn name(…) -> Bool:`",
        ),
        (
            "fn all() -> Int:\n    return one()",
            "above the first place",
        ),
    ] {
        check(app(line, "total += 1", fine), line, advice);
    }
    for (line, advice) in [
        ("total++", "`total += 1`"),
        ("total--", "`total -= 1`"),
        ("let day = date.today()", "Write `today()`."),
        ("let when = datetime.now()", "Write `now()`"),
        ("int count = 0", "Write `let count = …`, or `var count = …`"),
        ("Int count = 0", "Write `let count = …`, or `var count = …`"),
        (
            "const count = 0",
            "Write `let count = …`, or `var count = …`",
        ),
        ("let name = f\"Hi {total}\"", "Leave out the `f`"),
        ("let name = 'Hi'", "between double quotes"),
        ("let year = loan.due?.year", "`due ?? today()`"),
        ("let due = last!", "`due ?? today()`"),
        ("let power = total ** 2", "There are no powers"),
        ("let names = [one.item for one in loans]", "names += [name]"),
        (
            "let names = loans.map(one => one.item)",
            "no functions without a name",
        ),
        ("let start = loan.item[0:3]", "`slice(text, 0, 3)`"),
        (
            "loans.update(id, cents = 3)",
            "Write `cents: …` with a colon.",
        ),
        ("alert(\"Saved.\")", "`say \"Saved.\"`"),
        ("\"Adds it up.\"", "A remark goes after `//`"),
        ("total = len(loans)", "`loans.count()`"),
        ("total = loans.length", "`loans.count()`"),
        ("let mut n = 0", "`var n = …`"),
        ("total = 12.50", "Store cents as an Int"),
        (
            "total = loans.where(back: false)",
            "for found in loans where",
        ),
        ("total = loans.get(id).cents", "let found = loans.get(id)"),
        ("let item = loans.get(id).item", "then write `found.name`"),
        ("let late = today() < \"2026-07-31\"", "without quotes"),
        ("let opens = 2pm", "written as 14:05"),
        ("fail \"Too many.\"", "require false else"),
        ("loans.delete(loan)", "as in `loan.id`"),
        ("loan.cents = 3", "`table.update(id, column: value)`"),
        ("total = loan.item.length", "`len(name)`"),
        ("total = loan.price", "loan has no column price"),
        ("total = loan.cent", "Did you mean `cents`?"),
        ("total = laon.cents", "Did you mean `loan`?"),
        ("total = loans.sum(cent)", "Did you mean `cents`?"),
        (
            "total = loans.count(bakc: true)",
            "loans has no column `bakc`. Did you mean `back`?",
        ),
        (
            "loans.update(id, kind: Kind.Boook)",
            "Kind has no `Boook`. Did you mean `Book`?",
        ),
        (
            "loans.update(id, kind: Kind.Pen)",
            "Kind has no `Pen`. It has Tool, Book.",
        ),
        ("total = laons.count()", "Did you mean `loans`?"),
        ("laons.delete(1)", "Did you mean `loans`?"),
        ("totl += 1", "Unknown value totl"),
        ("loans.update(id, kind: \"Tool\")", "`Kind.Tool`"),
        ("loans.update(id, kind: Tool)", "`Kind.Tool`"),
        (
            "loans.update(id, due: today() + 7.days)",
            "`date + 7` counts days",
        ),
        (
            "loans.update(id, due: \"2026-07-31\")",
            "2026-07-31, without quotes",
        ),
        ("loans.update(id, due: loan.since)", "date(moment)"),
        ("loans.update(id, due: null)", "Write `none`"),
        ("total = loan.back ? 1 : 2", "Use `if`"),
        ("total = today() - loan.due", "`loan.due ?? today()`"),
        (
            "total = today() - (loan.due or today())",
            "`loan.due ?? today()`",
        ),
        ("total = loan.cents ?? 0", "leave out `??`"),
        (
            "total = day(loan.due.unwrap_or(today()))",
            "`due ?? today()`",
        ),
        ("total = day(loan.due ?: today())", "`due ?? today()`"),
        (
            "total = loans.count(back == false and cents > 3)",
            "Put a comma",
        ),
        (
            "total = loans.count(not back)",
            "Begin a condition with a column",
        ),
        (
            "let same = last != none and last < today()",
            "Keep it with `let`",
        ),
        ("loans.update(id, item: \"a\" + total)", "between braces"),
        ("require loan.back", "Say why not"),
        ("let same = not id == 2", "`not (a == b)`"),
        ("print(total)", "`text` or `fact`"),
        (
            "let parts = \"a,b\".split(\",\")",
            "Write split(\"a,b\", …)",
        ),
        (
            "let word = split(loan.item, \" \")[0].upper()",
            "Write upper(split(loan.item, \" \")[0])",
        ),
        (
            "let all = split(loan.item, \",\").join(\" \")",
            "Write join(split(loan.item, \",\"), …)",
        ),
        ("total = year(today().year)", "Write year(today())"),
        (
            "total = split(loan.item, \" \").length",
            "Write `len(name)`",
        ),
    ] {
        check(app("", line, fine), line, advice);
    }
    for (line, advice) in [
        ("while total < 3:", "with `for`"),
        ("elif total < 3:", "`else if`"),
        ("if !loan.back:", "Write `not`"),
        ("if total = 3:", "Compare with `==`."),
        ("if total === 3:", "Compare with `==`."),
        ("if total !== 3:", "Compare with `!=`."),
        ("if loan.back && loan.back:", "Write `and`"),
        ("for (one in loans):", "Leave out the brackets"),
        (
            "for one in loans if one.back:",
            "`for one in loans where …:`",
        ),
        (
            "for one in loans where one.cents = 3:",
            "Compare with `==`.",
        ),
        ("for one in loans order by due:", "Leave out `order`"),
        ("if loan.back || loan.back:", "Write `or`"),
        ("if loan.due:", "`!= none`"),
        ("for day in 0..7:", "`for i in 0 to 6:`"),
        ("for day in 0...6:", "`for i in 0 to 6:`"),
        ("for day in range(7):", "`for i in 0 to 6:`"),
        ("for day in 7:", "`for day in 0 to 6`"),
        ("for day in 6 downto 0:", "`let back = 6 - i`"),
        ("for day in 0 to 6 by 2:", "`let even = i * 2`"),
        ("for day in 0 to loan.due:", "`loan.due ?? today()`"),
        ("for one in loans where back == false:", "Name its row too"),
        ("for one in loans limit 5 by due:", "Place `limit` last"),
        ("for one in loans by due take 5:", "`limit 5` at the end"),
        ("for one in loans.take(5):", "by … limit …"),
        ("for one in loans[:3]:", "end with `limit 3`"),
        ("for one in loans by due[0:3]:", "end with `limit 3`"),
        ("for i, one in enumerate(loans):", "`place += 1`"),
        (
            "for one in loans by due limit one.cents:",
            "so it can't use one",
        ),
    ] {
        check(
            app("", &format!("{line}\n        total += 1"), fine),
            line,
            advice,
        );
    }
    for (line, advice) in [
        ("text loans.count()", "between braces"),
        ("metric \"Worth\" decimal(loans.sum(cents), 2)", "Leave out"),
        ("input search \"Search\"", "Use `search`"),
        ("h1 \"Loans\"", "`heading`"),
        (
            "button \"Go\" -> go(1) confirm \"Sure?\"",
            "before the `->`",
        ),
        ("Loan(1)", "Declare a component"),
        ("\"Loans\"", "begin the line with `text`"),
    ] {
        check(app("", "total += 1", line), line, advice);
    }
    for (line, advice) in [
        ("at 2026-07-31", "`now 2026-07-31T14:05`"),
        ("go(1)", "`human go(…)`"),
        ("expect \"Worth\" == 12.50", "`== 1250`"),
    ] {
        let drill = format!("drill \"A guess\":\n        {line}\n");
        let source = app("", "total += 1", fine).replace("page ", &format!("{drill}\npage "));
        check(source, line, advice);
    }
}

/// What is missing at the end of a line is not the fault of the next one.
#[test]
fn a_message_points_at_the_line_that_is_wrong() {
    let app = |declared: &str, page: &str| {
        format!(
            "app Shelf\ntable books {{ id: Int, name: Text }}\n{declared}\n\npub(web) spark add(book: Int):\n    needs books.write\n    books.update(book, name: \"\")\n\npage \"Shelf\":\n    needs books.read\n    {page}\n    text \"After\"\n"
        )
    };
    let fine = ("", "text \"Before\"");
    compile(&app(fine.0, fine.1)).unwrap();
    for (declared, page, place, advice) in [
        (
            "fn half(n: Int) -> Int:\n    if n > 2:\n        return n / 2",
            fine.1,
            "Line 3, column 4: Near `half`",
            "must return on every path",
        ),
        (
            "table more:\n    id: Int\n    name",
            fine.1,
            "Line 5, column 5: Near `name`",
            "Expected `:`",
        ),
        (
            "",
            "image \"a b.png\"\n    text \"More\"",
            "Line 11, column 11: Near `\"a b.png\"`",
            "",
        ),
        (
            "",
            "section",
            "Line 11, column 5: Near `section`",
            "quoted section name",
        ),
        (
            "",
            "divider",
            "Line 11, column 5: Near `divider`",
            "Unknown element divider",
        ),
        (
            "",
            "form \"Rename\" -> add:\n        field book \"Book\" from books(name: \"\")",
            "Line 12, column 32: Near `books`",
            "Say which columns name a row, as in `from books show name`",
        ),
    ] {
        let error = format!("{:#}", compile(&app(declared, page)).unwrap_err());
        assert!(error.starts_with(place), "{page}: {error}");
        assert!(
            error.contains(advice) && !error.contains("at line 1"),
            "{page}: {error}"
        );
    }
}

/// The name of a function can be a word that another language has.
#[test]
fn a_function_that_comes_further_down_is_not_a_habit() {
    let app = |line: &str| {
        format!(
            "app Shelf\ntable books {{ id: Int, name: Text }}\n\npub(web) spark add(book: Int):\n    needs books.write\n    {line}\n    books.delete(book)\n\nfn size(n: Int) -> Int:\n    return n\n\nfn log(n: Int):\n    needs books.write\n    log(n)\n    books.insert(name: \"\")\n"
        )
    };
    for (line, place) in [
        ("let n = size(book)", "Line 6, column 13: Near `size`"),
        (
            "books.insert(name: \"{size(book)}\")",
            "Line 6, column 26: Near `size`",
        ),
        ("log(book)", "Line 6, column 5: Near `log`"),
        ("let n = book", "Line 14, column 5: Near `log`"),
    ] {
        let error = format!("{:#}", compile(&app(line)).unwrap_err());
        let advice = "Declare a function above the first place that uses it. It can't use itself.";
        assert!(error.starts_with(place), "{line}: {error}");
        assert!(error.contains(advice), "{line}: {error}");
    }
}

/// What to write instead is about this line, not about another use of the word.
#[test]
fn a_habit_from_another_language_gets_the_advice_for_its_place() {
    let app = |line: &str| {
        format!(
            "app Shelf\ntable books {{ id: Int, name: Text, due: Date, back: Date? }}\n\n{line}\n\npage \"Shelf\":\n    title \"a\"\n"
        )
    };
    let gives = |line: &str| {
        app(&format!(
            "fn first_of(names: Vec<Text>, n: Int) -> Int:\n    needs books.write\n    let book = books.get(n)\n    var one = 1\n    {line}"
        ))
    };
    let over = |rest: &str| {
        app(&format!(
            "fn all():\n    needs books.read\n    for book in {rest}:\n        return"
        ))
    };
    let back = "Write `return` in front of what the function gives back.";
    let rows = "Choose rows with `where`, as in `for task in tasks where …:`.";
    let optional = "A type whose value can be none ends in `?`, as in `due: Date?`";
    let ask = "Ask first, as in `if tasks.count(id: id) > 0:`.";
    for (source, place, advice) in [
        (gives("n * one"), "Near `n`", back),
        (gives("book.id"), "Near `book`", back),
        (gives("one == n"), "Near `one`", back),
        (
            gives("one *= 2"),
            "Near `one`",
            "Write `one += 1` or `one = one * 2`.",
        ),
        (
            gives("book.name = \"\""),
            "Near `book`",
            "Change a row with",
        ),
        (
            gives("names.push(\"\")"),
            "Near `names`",
            "Write `names += [name]`.",
        ),
        (
            gives("max(one, n)"),
            "Near `max`",
            "Keep what it gives back, as in `let result = max(…)`.",
        ),
        (
            gives("let new = books.create(name: \"\")"),
            "Near `books`",
            "Write `let id = books.insert(…)`.",
        ),
        (
            gives("return books.count"),
            "Near `books`",
            "Write `books.count()`.",
        ),
        (
            gives("let other = books[one]"),
            "Near `books`",
            "Write `books.get(id)`.",
        ),
        (
            gives("if book == none:\n        return 1"),
            "Near `book`",
            ask,
        ),
        (gives("if not book:\n        return 1"), "Near `book`", ask),
        (
            gives("say book.due.strftime(\"%d\")"),
            "Near `book`",
            "Write `format(due, \"D MMM YYYY\")`.",
        ),
        (
            gives("say book.due.other"),
            "Near `book`",
            "book.due is Date.",
        ),
        (gives("say book.deu"), "Near `book`", "Did you mean `due`?"),
        (over("books with book.id > 1"), "Near `with`", rows),
        (over("books filter book.id > 1"), "Near `filter`", rows),
        (over("books and book.id > 1"), "Near `and`", rows),
        (over("books by id when book.id > 1"), "Near `when`", rows),
        (
            over("books whre book.id > 1"),
            "Near `whre`",
            "Did you mean `where`?",
        ),
        (
            over("books take 5"),
            "Near `take`",
            "Write `limit 5` at the end",
        ),
        (
            over("books by due desc name"),
            "Near `name`",
            "Put a comma between two columns",
        ),
        (
            over("books by due limit 5 name"),
            "Near `name`",
            "The line is complete without it.",
        ),
        (
            app("struct Loan:\n    due: Date | none"),
            "Near `|`",
            optional,
        ),
        (
            app("fn none_of(n: Int | none) -> Int:\n    return 1"),
            "Near `|`",
            optional,
        ),
        (
            app("fn none_of(n: Int or none) -> Int:\n    return 1"),
            "Near `or`",
            optional,
        ),
        (
            app("export spark add(n: Int):\n    return"),
            "Line 4",
            "as in `pub(web) spark add(name: Text):`",
        ),
        (
            app("pub fn one() -> Int:\n    return 1"),
            "Line 4",
            "Leave out `pub`.",
        ),
        (
            app("-- A remark"),
            "Near `-`",
            "A comment starts with `//`.",
        ),
        (
            app("fn one() -> Int:\n    needs books.read\n    needs books.write\n    return 1"),
            "Line 6, column 5: Near `needs`",
            "There is one `needs`",
        ),
        (
            app("fn one() -> Int:\n    needs books.read books.write\n    return 1"),
            "Line 5, column 22: Near `books`",
            "with a comma between what is in it",
        ),
        (
            app("fn one() -> Int:\n    needs book.read\n    return 1"),
            "Line 5, column 11: Near `book`",
            "Unknown capability book.read. Did you mean `books`?",
        ),
        (
            app("fn one() -> Int:\n    needs books.change\n    return 1"),
            "Line 5, column 11: Near `books`",
            "Write `books.read`, or `books.write` to change rows",
        ),
    ] {
        let error = format!("{:#}", compile(&source).unwrap_err());
        assert!(error.contains(place), "{source}: {error}");
        assert!(error.contains(advice), "{source}: {error}");
    }
}

/// `email` is a habit where a link belongs, and elsewhere a name that somebody
/// forgot to declare.
#[test]
fn a_name_that_is_not_there_gets_no_advice_about_a_part_of_the_page() {
    for (line, message) in [
        ("return email", "Unknown value email"),
        ("return limit - 1", "Unknown value limit"),
        ("return max(size, 1)", "Unknown value size"),
        ("return new", "Unknown value new"),
        ("return card", "Unknown value card. Did you mean `cards`?"),
        ("return size(cards)", "Write `len(name)`."),
        ("return new Thing(1)", "Leave out `new`."),
        ("return null", "Write `none`."),
    ] {
        let source = format!(
            "app Cards\n\nfn all(cards: Vec<Text>) -> Int:\n    {line}\n\npage \"Cards\":\n    title \"a\"\n"
        );
        let error = format!("{:#}", compile(&source).unwrap_err());
        assert!(error.ends_with(message), "{line}: {error}");
    }
}

/// One wrong letter gets an answer about that word, not about its neighbours.
#[test]
fn a_word_with_a_wrong_letter_is_the_one_that_gets_the_blame() {
    let app = |top: &str, line: &str| {
        format!(
            "app Shelf\ntable books {{ id: Int, name: Text, due: Date? }}\n{top}\npage \"Shelf\":\n    needs books.read\n    let names = [\"a\"]\n    for book in books:\n        text book.name\n    {line}\n"
        )
    };
    let card = "component Card(id: Int):\n    needs books.read\n    text \"a\"";
    compile(&app(card, "text \"{len(names)}\"")).unwrap();
    for (top, line, place, advice) in [
        (
            "",
            "for b in books wehre b.id > 1:\n        text b.name",
            "Line 9, column 20: Near `wehre`",
            "Did you mean `where`?",
        ),
        (
            "",
            "for b in books by due dsc:\n        text b.name",
            "Line 9, column 27: Near `dsc`",
            "Did you mean `desc`?",
        ),
        (
            "",
            "notice tnoe good:\n        text \"a\"",
            "Line 9, column 12: Near `tnoe`",
            "Did you mean `tone`?",
        ),
        (
            "\npub(web) spark add(name: Text):\n    needs books.write\n    books.insert(name: name, due: today())",
            "form \"Add\" -> add:\n        bind name = \"\"\n        feild name \"Name\"",
            "Line 14, column 9: Near `feild`",
            "Expected `field`.",
        ),
        (
            "\nenum Kind { Book }\nsturct Pick { name: Text }",
            "title \"a\"",
            "Line 5, column 1: Near `sturct`",
            "Expected an app declaration. Did you mean `struct`?",
        ),
        (
            "",
            "details \"More\" tone danger:\n        text \"a\"",
            "Line 9, column 20: Near `tone`",
            "`details` has no tone.",
        ),
        (
            "",
            "print \"On paper\" tone danger:\n        text \"a\"",
            "Line 9, column 22: Near `tone`",
            "`print` has no tone.",
        ),
        (
            "",
            "copy \"Copy\" \"a\" tone danger",
            "Line 9, column 21: Near `tone`",
            "`copy` has no tone.",
        ),
        (
            "",
            "panel \"More\":\n        text \"a\"",
            "Line 9, column 11: Near `\"More\"`",
            "`panel:` has no name. Put a `heading` in it or above it.",
        ),
        (
            "",
            "if 1 == 1 then:\n        text \"a\"",
            "Line 9, column 15: Near `then`",
            "`then` doesn't go here.",
        ),
        (
            "",
            "text \"{naems.size}\"",
            "Line 9, column 10",
            "Did you mean `names`?",
        ),
        (
            "",
            "for b in books:\n        text \"{b.days}\"",
            "Line 10, column 14",
            "b has no column days.",
        ),
        (
            "",
            "for b in books:\n        text \"{b.name.size}\"",
            "Line 10, column 14",
            "Write `len(name)`.",
        ),
        (
            "",
            "for b in books:\n        text \"{b.due.year}\"",
            "Line 10, column 14",
            "Write `year(b.due)`.",
        ),
        (
            "",
            "if not names:\n        text \"a\"",
            "Line 9, column 12: Near `names`",
            "Expected Bool, got Vec<Text>",
        ),
        (
            "",
            "button \"Go\" => go()",
            "Line 9, column 17",
            "Write `->`.",
        ),
        (
            "",
            "if names == []:\n        text \"a\"",
            "Line 9, column 18",
            "as in `len(names) == 0`",
        ),
        (
            "",
            "if 1 = 1:\n        text \"a\"",
            "Line 9, column 10: Near `=`",
            "Compare with `==`.",
        ),
        (
            "",
            "# later",
            "Line 9, column 5: Near `#`",
            "starts with `//`",
        ),
        (
            &card.replace("component", "componnet"),
            "text \"a\"",
            "Line 3, column 1",
            "Expected an app declaration. Did you mean `component`?",
        ),
        (
            &card.replace("needs", "text \"b\"\n    needs"),
            "text \"a\"",
            "Line 5, column 5",
            "Place `needs` at the start",
        ),
    ] {
        let error = format!("{:#}", compile(&app(top, line)).unwrap_err());
        assert!(error.starts_with(place), "{top}{line}: {error}");
        assert!(error.contains(advice), "{top}{line}: {error}");
    }
}

/// An arrow begins with a minus, and is not the minus of a number.
#[test]
fn nothing_before_an_arrow_is_a_mistake_like_any_other() {
    for (line, column) in [
        ("button -> add()", 12),
        ("button \"Add\" confirm -> add()", 26),
        ("button \"Add\" --> add()", 19),
        ("text ->", 10),
    ] {
        let source = format!(
            "app Shelf\ntable books {{ id: Int }}\n\npub(web) spark add():\n    needs books.write\n    books.insert()\n\npage \"Shelf\":\n    {line}\n"
        );
        let error = format!("{:#}", compile(&source).unwrap_err());
        let place = format!("Line 9, column {column}: Near `->`");
        assert!(error.starts_with(&place), "{line}: {error}");
        assert!(error.contains("missing before the arrow"), "{error}");
    }
}

#[test]
fn a_backslash_that_means_nothing_gets_an_answer() {
    for text in [r#""\{""#, r#""C:\docs""#, r#"raw "\d""#, r#""{1 + 1} \{""#] {
        let source = format!("app Shelf\n\npage \"Shelf\":\n    text {text}\n");
        let error = format!("{:#}", compile(&source).unwrap_err());
        assert!(error.starts_with("Line 4, column 1"), "{text}: {error}");
        assert!(
            error.contains("Show a brace with `raw \"{like this}\"`"),
            "{text}: {error}"
        );
    }
    // Also where only a fixed text can stand.
    for line in [
        "drill \"\\d\":\n    expect \"a\"",
        "drill \"a\":\n    expect \"\\d\"",
        "drill \"a\":\n    expect \"a\" == \"\\d\"",
    ] {
        let source = format!("app Shelf\n\npage \"Shelf\":\n    text \"a\"\n\n{line}\n");
        let error = format!("{:#}", compile(&source).unwrap_err());
        assert!(error.contains(r"In a text, `\` goes"), "{line}: {error}");
    }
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
    for (body, page) in [
        (body, page),
        ("minutes % 60", page),
        (body, "text \"{e.minutes / 60} h\""),
        (body, "text \"{part(e.minutes)} h\""),
    ] {
        compile(&app(body, page)).unwrap();
    }
    for (body, page, line, message) in [
        ("minutes * 1.5", page, 6, "Numbers are whole"),
        (body, "text \"{}\"", 15, "Put a value between"),
    ] {
        let error = fails(body, page);
        assert!(error.contains(message), "{error}");
        assert!(error.contains(&format!("Line {line},")), "{error}");
    }
    for (call, message) in [
        ("entries.delete(", "takes the ID of one row"),
        ("entries.remove(", "Use `entries.delete(id)`"),
    ] {
        let gone = app(body, page).replace("entries.insert(id: entries.count() + 1, ", call);
        let gone = format!("{:#}", compile(&gone).unwrap_err());
        assert!(gone.contains(message), "{gone}");
    }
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
