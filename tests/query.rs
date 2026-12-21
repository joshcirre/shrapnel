use serde_json::{Value, json};
use shrapnel::language::Bundle;
use std::{fs, path::Path, process::Command};

fn query(root: &Path, args: &[&str], success: bool) -> Value {
    let result = Command::new(env!("CARGO_BIN_EXE_shrapnel"))
        .current_dir(root)
        .args(["query", "--json"])
        .args(args)
        .output()
        .unwrap();
    assert_eq!(result.status.success(), success, "{result:?}");
    serde_json::from_slice(&result.stdout).unwrap()
}

const APP: &str = r#"workspace Reporter {
  table rows { id: Int, n: Int }
  import metrics
  effect Report.send(n: Int)
  effect Report.skipped()
  struct Info { n: Int }
  effect Remote.info() -> Info
  layer Writer = { rows.write, Report.send, Report.skipped, Remote.info }
  provide { Remote.info: read "repo.info/v1" }

  expose cli, agent
  workflow refresh(id: Int) needs Writer {
    // emit Report.skipped()
    let label = "Report.skipped() rows.insert(id: 1, n: 5)"
    let reply = await Remote.info()
    if reply.n > 0 {
      rows.update(id, n: reply.n)
      emit Report.send(metrics.total())
    }
  }
  expose web
  action add(id: Int) needs rows.write {
    rows.insert(id: id, n: 0)
  }
  component Summary() needs rows.read {
    metric "Count" metrics.total()
    button "Add" -> add(2)
  }
  screen "Report" needs rows.read { Summary() }
  example "Add a row" { add(2) expect "Count" == 0 }
}"#;
const MODULE: &str = r#"fn combined() -> Int needs rows.read { return rows.sum(n) }
fn total() -> Int needs rows.read { return combined() + rows.count() }
"#;

#[test]
fn declared_authority_and_executed_operations_are_distinct() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("app.shr"), APP).unwrap();
    fs::write(root.join("metrics.shr"), MODULE).unwrap();
    // Static analysis must not try to interpret a seed or interact with a host.
    fs::write(root.join("app.seed.json"), "malformed").unwrap();
    let unused = query(root, &["--capability", "Report.skipped"], true);
    assert_eq!(unused["count"], 1);
    assert_eq!(
        query(root, &["--effect", "Report.skipped"], true)["count"],
        0
    );
    let report = query(
        root,
        &[
            "--writes",
            "rows",
            "--kind",
            "workflow",
            "--binding",
            "repo.info/v1",
        ],
        true,
    );
    assert_eq!(report["count"], 1);
    let row = &report["results"][0];
    assert_eq!(row["name"], "refresh");
    assert_eq!(row["channels"], json!(["agent", "cli"]));
    assert_eq!(row["reads"], json!(["rows"]));
    assert_eq!(row["writes"], json!(["rows"]));
    assert_eq!(
        row["calls"],
        json!(["Remote.info", "Report.send", "metrics.total"])
    );
    assert_eq!(row["effects"]["Remote.info"]["binding"], "repo.info/v1");
    assert_eq!(row["effects"]["Report.send"]["provider"], "outbox");
    assert_eq!(
        row["references"][0]["location"],
        json!({"file":"app.shr","line":15,"column":23})
    );
    assert_eq!(row["references"][1]["op"], "update");
    assert_eq!(row["references"][2]["op"], "emit");
    assert_eq!(row["references"][3]["op"], "call");
    assert_eq!(query(root, &["--writes", "rows"], true)["count"], 2);
    assert_eq!(
        query(root, &["--reads", "rows", "--kind", "screen"], true)["count"],
        1
    );
    assert_eq!(
        query(root, &["--writes", "rows", "--kind", "screen"], true)["count"],
        0
    );
    assert_eq!(query(root, &["--calls", "add"], true)["count"], 2);
    assert!(!root.join(".shrapnel").exists());

    let input = Bundle::read(&root.join("app.shr")).unwrap();
    assert_eq!(
        serde_json::to_value(input.compile().unwrap()).unwrap(),
        serde_json::to_value(input.index().unwrap().0).unwrap()
    );
}

#[test]
fn module_locations_handlers_and_errors_are_reported_without_losing_other_results() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("app.shr"), APP).unwrap();
    fs::write(root.join("metrics.shr"), MODULE).unwrap();
    fs::write(root.join("other.shr"), "workspace Other { oops }").unwrap();
    fs::write(root.join("unreadable.shr"), [0xff]).unwrap();
    let result = query(root, &[".", "--calls", "metrics.combined"], false);
    assert_eq!(result["files"], 3);
    assert_eq!(result["errors"].as_array().unwrap().len(), 2);
    assert_eq!(result["count"], 1);
    let row = &result["results"][0];
    assert_eq!(row["name"], "metrics.total");
    assert_eq!(row["location"]["line"], 2);
    assert_eq!(row["references"][0]["location"]["line"], 2);
    assert!(
        row["location"]["file"]
            .as_str()
            .unwrap()
            .ends_with("metrics.shr")
    );
    assert_eq!(result["errors"][0]["diagnostic"]["location"]["line"], 1);
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"));
    let result = query(
        repo,
        &[
            "--app",
            "apps/dispatch.shr",
            "--callers",
            "routing.destination",
        ],
        true,
    );
    let row = &result["results"][0];
    assert_eq!(row["name"], "route");
    assert_eq!(
        row["effects"]["Directory.channel"]["provider"],
        "routing.destination"
    );
    assert_eq!(row["effects"]["Review.approve"]["provider"], "approval");
    assert_eq!(row["effects"]["Chat.post"]["provider"], "preview");
    assert_eq!(
        query(repo, &["apps/dispatch.shr", "--calls", "route"], true)["results"][0]["kind"],
        "view"
    );
    let actors = query(
        repo,
        &[
            "src/templates/inbox.shr",
            "--kind",
            "scenario",
            "--calls",
            "route",
        ],
        true,
    );
    assert_eq!(actors["count"], 2);
    for row in actors["results"].as_array().unwrap() {
        assert_eq!(row["references"][0]["op"], "choose");
    }
}

#[test]
fn a_deletion_is_a_write_and_a_list_to_pick_from_is_a_read() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"));
    let app = "tests/fixtures/lending/desk.shr";
    let names = |args: &[&str]| -> Vec<String> {
        let found = query(repo, &[&[app], args].concat(), true);
        let found = found["results"].as_array().unwrap().iter();
        found
            .map(|row| row["name"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        names(&["--writes", "loans"]),
        ["lend", "hand_on", "give_back"]
    );
    assert_eq!(names(&["--reads", "friends"]), ["Lending desk"]);
    let output = Command::new(env!("CARGO_BIN_EXE_shrapnel"))
        .current_dir(repo)
        .args(["blast", "loans", app])
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("3 possible writers of loans"), "{text}");
    assert!(text.contains("LendingDesk.give_back"), "{text}");
}
