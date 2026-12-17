use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

fn run(root: &Path, args: &[&str], success: bool) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_shrapnel"))
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(output.status.success(), success, "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

const AFFECTED: &[&str] = &["test", "--affected", "--json"];

#[test]
fn shared_modules_select_their_importers_and_failures_are_retried() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let apps = root.join("apps");
    fs::create_dir(&apps).unwrap();
    for entry in fs::read_dir("tests/fixtures/fire-drill").unwrap() {
        let entry = entry.unwrap();
        fs::copy(entry.path(), apps.join(entry.file_name())).unwrap();
    }
    let full = run(root, &["test", "--json"], true);
    assert_eq!(full["files"], 4);
    assert!(full.get("affected").is_none());
    assert!(!root.join(".shrapnel").exists());
    let cold = run(root, AFFECTED, true);
    assert_eq!(cold["suites"], full["suites"]);
    assert_eq!(cold["affected"]["cache"], "cold");
    let warm = run(root, AFFECTED, true);
    assert_eq!(warm["affected"]["skipped"].as_array().unwrap().len(), 4);
    assert_eq!(warm["files"], 0);
    assert_eq!(warm["passed"], 0);

    let module = apps.join("drill.shr");
    let original = fs::read_to_string(&module).unwrap();
    fs::write(
        &module,
        original.replace("if condition { return 1 }", "if condition { return 2 }"),
    )
    .unwrap();
    let changed = run(root, AFFECTED, false);
    assert_eq!(
        changed["affected"]["skipped"],
        json!([Path::new("apps").join("live.shr")])
    );
    assert_eq!(changed["files"], 3);
    assert_eq!(changed["failed"], 3);
    assert_eq!(changed["passed"], 3);
    assert_eq!(
        run(root, &["test", "--json"], false)["failed"],
        changed["failed"]
    );
    assert_eq!(run(root, AFFECTED, false)["failed"], 3);

    fs::remove_file(&module).unwrap();
    let broken = run(root, AFFECTED, false);
    assert_eq!(broken["failed"], 3);
    assert_eq!(broken["suites"][0]["tests"][0]["kind"], "check");
    fs::write(&module, original).unwrap();
    assert_eq!(run(root, AFFECTED, true)["files"], 3);
    let seed = apps.join("impact.seed.json");
    let original = fs::read_to_string(&seed).unwrap();
    fs::write(
        seed,
        original.replace("480, \"customer\": false", "480, \"customer\": true"),
    )
    .unwrap();
    let changed = run(root, AFFECTED, false);
    assert_eq!(changed["files"], 1);
    assert_eq!(changed["failed"], 2);
    assert_eq!(changed["suites"][0]["workspace"], "Impact");
}

#[test]
fn fixture_lifecycle_grants_and_a_corrupt_cache_cannot_hide_failures() {
    let tmp = tempfile::tempdir().unwrap();
    run(
        tmp.path(),
        &["new", "investigate", "--template", "agent"],
        true,
    );
    let dir = tmp.path().join("investigate");
    let root = dir.as_path();
    assert_eq!(run(root, AFFECTED, true)["passed"], 1);
    assert_eq!(run(root, AFFECTED, true)["files"], 0);
    let fixture = root.join("app.test.json");
    let recorded = fs::read(&fixture).unwrap();
    fs::remove_file(&fixture).unwrap();
    let removed = run(root, AFFECTED, true);
    assert_eq!(removed["files"], 1);
    assert_eq!(removed["passed"], 0);
    fs::write(&fixture, &recorded).unwrap();
    assert_eq!(run(root, AFFECTED, true)["passed"], 1);
    fs::write(&fixture, b"{}").unwrap();
    assert_eq!(
        run(root, AFFECTED, false)["suites"][0]["tests"][0]["kind"],
        "replay"
    );
    fs::write(&fixture, recorded).unwrap();
    assert_eq!(run(root, AFFECTED, true)["passed"], 1);
    let limited = run(
        root,
        &["test", "--json", "--affected", "--allow", "Unknown.grant"],
        false,
    );
    assert_eq!(limited["failed"], 1);
    assert_eq!(run(root, AFFECTED, true)["passed"], 1);

    let cache = fs::read_dir(root.join(".shrapnel"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert!(!fs::read_to_string(&cache).unwrap().contains("app.shr"));
    fs::write(cache, b"{").unwrap();
    assert_eq!(run(root, AFFECTED, true)["affected"]["cache"], "cold");
    assert_eq!(run(root, AFFECTED, true)["files"], 0);
    let seed = root.join("app.seed.json");
    fs::remove_file(&seed).unwrap();
    assert_eq!(run(root, AFFECTED, true)["passed"], 1);
    fs::write(seed, "{}").unwrap();
    assert_eq!(run(root, AFFECTED, true)["passed"], 1);
}

#[test]
fn discovery_tracks_added_removed_and_edited_workspaces_and_falls_back_without_a_cache() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let apps = root.join("apps");
    fs::create_dir(&apps).unwrap();
    fs::write(apps.join("one.shr"), "workspace One {}").unwrap();
    assert_eq!(run(root, AFFECTED, true)["files"], 1);
    let second = apps.join("two.shr");
    fs::write(&second, "workspace Two {}").unwrap();
    assert_eq!(run(root, AFFECTED, true)["suites"][0]["workspace"], "Two");
    fs::remove_file(&second).unwrap();
    assert_eq!(run(root, AFFECTED, true)["files"], 0);
    fs::write(&second, "workspace Two {}").unwrap();
    assert_eq!(run(root, AFFECTED, true)["files"], 1);
    fs::write(&second, "workspace Broken { invalid }").unwrap();
    assert_eq!(run(root, AFFECTED, false)["failed"], 1);

    fs::rename(root.join(".shrapnel"), root.join("old")).unwrap();
    fs::write(root.join(".shrapnel"), "reserved").unwrap();
    let result = run(root, AFFECTED, false);
    assert_eq!(result["affected"]["cache"], "unavailable");
    assert_eq!(result["files"], 2);
    assert_eq!(
        fs::read_to_string(root.join(".shrapnel")).unwrap(),
        "reserved"
    );
}
