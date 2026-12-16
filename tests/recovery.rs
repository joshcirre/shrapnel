use serde_json::{Value, json};
use shrapnel::recovery::Checkpoint;
use std::{fs, path::Path, process::Command};

const EXAMPLE: &[u8] = include_bytes!("../examples/on-call/review.shrun");
const APP: &str = include_str!("../apps/repair.shr");
const CODE: &str = include_str!("../examples/on-call/alerts.mjs");
const TESTS: &str = include_str!("../examples/on-call/check.mjs");
const INPUT: &str =
    r#"{"source_id":1,"test_id":2,"failure":"5 errors: expected true, received false"}"#;

fn cli(dir: &Path, args: &[&str], ok: bool) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_shrapnel"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert_eq!(
        out.status.success(),
        ok,
        "{args:?} {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(if ok { &out.stdout } else { &out.stderr }).unwrap()
}

fn run(dir: &Path, args: &[&str]) -> Value {
    cli(dir, args, true)
}
fn fail(dir: &Path, args: &[&str], reason: &str) {
    let result = cli(dir, args, false);
    assert!(
        result["error"].as_str().unwrap().contains(reason),
        "{result}"
    );
}

fn demo(dir: &Path) -> Value {
    run(dir, &["recover", "--demo", "--preview"])
}

#[test]
fn every_single_missing_or_damaged_block_can_be_recovered_in_any_order() {
    let mut data: Value = serde_json::from_slice(EXAMPLE).unwrap();
    let digest = data["digest"].as_str().unwrap().to_string();
    let replay = |data: Value| {
        serde_json::from_value::<Checkpoint>(data)
            .unwrap()
            .recover(Some(&digest), None)
    };
    let intact = replay(data.clone()).unwrap().preview().unwrap();
    assert_eq!(intact["repaired_block"], Value::Null);
    data["blocks"].as_array_mut().unwrap().reverse();
    assert_eq!(replay(data.clone()).unwrap().preview().unwrap(), intact);
    for i in 0..data["blocks"].as_array().unwrap().len() {
        for remove in [true, false] {
            let mut broken = data.clone();
            let index = broken["blocks"][i]["index"].take();
            if remove {
                broken["blocks"].as_array_mut().unwrap().remove(i);
            } else {
                broken["blocks"][i]["index"] = index.clone();
                broken["blocks"][i]["data"] = data["blocks"][0]["data"].clone();
                if i == 0 {
                    broken["blocks"][i]["data"] = json!("bad!");
                }
            }
            let mut repaired = replay(broken).unwrap().preview().unwrap();
            assert_eq!(repaired["repaired_block"].take(), index);
            assert_eq!(repaired, intact);
        }
    }
    for key in ["digest", "parity", "format"] {
        let mut bad = data.clone();
        bad[key] = json!("bad");
        assert!(replay(bad).is_err());
    }
    let mut bad = data.clone();
    bad["blocks"][1] = bad["blocks"][0].clone();
    assert!(replay(bad).is_err());
    data["blocks"].as_array_mut().unwrap().truncate(1);
    assert!(replay(data).is_err());
}

#[test]
fn recover_recreates_the_exact_review_from_the_current_example_and_a_fresh_capture() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let example = demo(dir);
    assert_eq!(example["state"]["files"]["1"]["fields"]["content"], CODE);
    assert_eq!(example["state"]["files"]["2"]["fields"]["content"], TESTS);
    assert_eq!(
        example["preview"]["state"]["files"]["1"]["fields"]["content"],
        CODE.replace("> 5", ">= 5")
    );
    fs::write(dir.join("agent.shr"), APP).unwrap();
    fs::write(dir.join("alerts.mjs"), CODE).unwrap();
    fs::write(dir.join("check.mjs"), TESTS).unwrap();
    run(
        dir,
        &[
            "--app",
            "agent.shr",
            "capture",
            "--root",
            ".",
            "--out",
            "run.sqlite",
            "alerts.mjs",
            "check.mjs",
        ],
    );
    let saved = |args: &[&str]| run(dir, &[&["--app", "run.sqlite"][..], args].concat());
    saved(&["call", "repair", INPUT]);
    for i in 0..2 {
        saved(&[
            "resume",
            "1",
            "--step",
            &(i + 1).to_string(),
            &example["answers"][i]["value"].to_string(),
        ]);
    }
    let seal = saved(&["save-run", "1", "--out", "captured.shrun"]);
    assert_eq!(seal["digest"], example["digest"]);
    let bytes = fs::read(dir.join("captured.shrun")).unwrap();
    // Upgrading the transport preserves every payload byte, block and hash.
    let mut captured: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(captured["format"], "shrapnel.checkpoint/2");
    assert_eq!(
        captured["runtime"]["requires"],
        json!(["workflow/v1", "model/v1"])
    );
    captured.as_object_mut().unwrap().remove("runtime");
    captured["format"] = json!("shrapnel.checkpoint/1");
    assert_eq!(captured, serde_json::from_slice::<Value>(EXAMPLE).unwrap());
    fail(
        dir,
        &[
            "--app",
            "run.sqlite",
            "save-run",
            "1",
            "--out",
            "captured.shrun",
        ],
        "new file",
    );
    fs::remove_file(dir.join("run.sqlite")).unwrap();
    fs::remove_file(dir.join("agent.shr")).unwrap();
    let restored = run(
        dir,
        &[
            "recover",
            "captured.shrun",
            "--out",
            "new.sqlite",
            "--expect-digest",
            seal["digest"].as_str().unwrap(),
        ],
    );
    assert_eq!(restored["wait"], example["wait"]);
    assert_eq!(restored["reused"], 2);
    let new = |args: &[&str]| run(dir, &[&["--app", "new.sqlite"][..], args].concat());
    assert_eq!(new(&["replay", "1"])["verified"], true);
    fail(
        dir,
        &["recover", "--demo", "--out", "new.sqlite"],
        "new private",
    );
    fail(
        dir,
        &["--app", "new.sqlite", "resume", "1", "--step", "2", "true"],
        "Stale",
    );
    new(&["resume", "1", "--step", "3", "true"]);
    new(&["export-files", "--out", "fixed"]);
    new(&["export-files", "--at", "1", "--out", "before"]);
    assert_eq!(
        fs::read_to_string(dir.join("fixed/alerts.mjs")).unwrap(),
        CODE.replace("> 5", ">= 5")
    );
    for file in ["before/alerts.mjs", "alerts.mjs"] {
        assert_eq!(fs::read_to_string(dir.join(file)).unwrap(), CODE);
    }
    assert_eq!(
        fs::read_to_string(dir.join("fixed/check.mjs")).unwrap(),
        TESTS
    );
    fail(
        dir,
        &["--app", "new.sqlite", "export-files", "--out", "fixed"],
        "new directory",
    );
    fail(
        dir,
        &[
            "--app",
            "new.sqlite",
            "save-run",
            "1",
            "--out",
            "approval.shrun",
        ],
        "waiting run",
    );
    assert!(!dir.join("approval.shrun").exists());
    // The completed run can reproduce what the reviewer saw, but its
    // approval and the later table contents never cross that boundary.
    let historical = new(&["save-run", "1", "--through", "2", "--out", "earlier.shrun"]);
    assert_eq!(historical["digest"], example["digest"]);
    assert_eq!(fs::read(dir.join("earlier.shrun")).unwrap(), bytes);
    fail(
        dir,
        &[
            "--app",
            "new.sqlite",
            "save-run",
            "1",
            "--through",
            "3",
            "--out",
            "accepted.shrun",
        ],
        "Approvals require",
    );
    assert!(!dir.join("accepted.shrun").exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for item in ["new.sqlite", "captured.shrun", "fixed", "fixed/check.mjs"] {
            assert_eq!(
                fs::metadata(dir.join(item)).unwrap().permissions().mode() & 0o077,
                0
            );
        }
    }
}

#[test]
fn through_rewinds_only_replies_and_a_denial_never_writes_the_patch() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for (keep, next) in [
        ("0", "Model.diagnose"),
        ("1", "Model.fix"),
        ("2", "Review.approve"),
    ] {
        let db = format!("stage{keep}.sqlite");
        let restored = run(dir, &["recover", "--demo", "--through", keep, "--out", &db]);
        assert_eq!(restored["wait"]["effect"], next);
        let run = run(dir, &["--app", &db, "runs", "1"]);
        assert_eq!(
            run["entry"]["answers"].as_array().map_or(0, Vec::len),
            keep.parse::<usize>().unwrap()
        );
        assert_eq!(run["wait"], restored["wait"]);
    }
    let denied = run(
        dir,
        &[
            "--app",
            "stage2.sqlite",
            "resume",
            "1",
            "--step",
            "3",
            "false",
        ],
    );
    assert_eq!(denied["failure"], "Approval.Denied");
    assert_eq!(
        run(dir, &["--app", "stage2.sqlite", "checkpoint"])["checkpoint"],
        1
    );
    fail(
        dir,
        &[
            "recover",
            "--demo",
            "--through",
            "3",
            "--out",
            "never.sqlite",
        ],
        "Unknown workflow checkpoint",
    );
    fail(
        dir,
        &[
            "recover",
            "--demo",
            "--expect-digest",
            "bad",
            "--out",
            "never.sqlite",
        ],
        "Unexpected checkpoint",
    );
    let mut data: Value = serde_json::from_slice(EXAMPLE).unwrap();
    data["blocks"].as_array_mut().unwrap().drain(..2);
    fs::write(dir.join("bad.shrun"), data.to_string()).unwrap();
    fail(
        dir,
        &["recover", "bad.shrun", "--out", "never.sqlite"],
        "More than one",
    );
    assert!(!dir.join("never.sqlite").exists());
}

#[test]
fn file_table_rejects_unsafe_paths_and_replace_once_rejects_ambiguous_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("agent.shr"), APP).unwrap();
    fs::write(dir.join("src.txt"), "aaa").unwrap();
    fs::write(dir.join("check.txt"), TESTS).unwrap();
    let capture = [
        "--app",
        "agent.shr",
        "capture",
        "--root",
        ".",
        "--out",
        "d.sqlite",
    ];
    for path in [
        "../outside",
        "/dev/null",
        "file/.env",
        "a/./a",
        "x\\y",
        "NUL.txt",
        ".git/config",
        "c:/bin",
        "x//y",
    ] {
        fail(dir, &[&capture[..], &[path]].concat(), "relative file");
    }
    fail(
        dir,
        &[&capture[..], &["src.txt", "SRC.txt"]].concat(),
        "Duplicate file",
    );
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("src.txt", dir.join("link.txt")).unwrap();
        fail(dir, &[&capture[..], &["link.txt"]].concat(), "symlink");
    }
    assert!(!dir.join("d.sqlite").exists());
    run(dir, &[&capture[..], &["src.txt", "check.txt"]].concat());
    run(dir, &["--app", "d.sqlite", "call", "repair", INPUT]);
    run(
        dir,
        &[
            "--app",
            "d.sqlite",
            "resume",
            "1",
            "--step",
            "1",
            r#"{"cause":"duplicate"}"#,
        ],
    );
    for (before, why) in [
        ("aa", "multiple matches"),
        ("", "nonempty text"),
        ("zz", "no match"),
    ] {
        let patch = json!({"before":before,"after":"a"}).to_string();
        fail(
            dir,
            &["--app", "d.sqlite", "resume", "1", "--step", "2", &patch],
            why,
        );
    }
    assert_eq!(
        run(dir, &["--app", "d.sqlite", "runs", "1"])["wait"]["step"],
        2
    );
}

#[test]
fn a_different_workflow_can_resume_from_a_non_seed_checkpoint() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let app = concat!(env!("CARGO_MANIFEST_DIR"), "/apps/junior.shr");
    let args = r#"{"id":42,"question":"What was slow?"}"#;
    run(
        dir,
        &[
            "--app",
            app,
            "--db",
            "first.sqlite",
            "call",
            "investigate",
            args,
        ],
    );
    let db = |args: &[&str]| run(dir, &[&["--app", "first.sqlite"][..], args].concat());
    for (step, answer) in [
        ("1", r#"{"intent":"Question","source":"Trace"}"#),
        (
            "2",
            r#"{"needs_deployment":false,"needs_ownership":false,"needs_timing":false}"#,
        ),
        (
            "3",
            r#"{"answerable":true,"metric":"time","baseline":"SimilarLoad"}"#,
        ),
        ("4", "true"),
    ] {
        db(&["resume", "1", "--step", step, answer]);
    }
    let second = db(&["call", "investigate", args]);
    db(&["save-run", "2", "--out", "second.shrun"]);
    let copy = run(dir, &["recover", "second.shrun", "--out", "other.sqlite"]);
    assert_eq!(copy["origin"]["checkpoint"], 2);
    assert_eq!(copy["wait"], second["wait"]);
    let state = run(dir, &["--app", "other.sqlite", "state"]);
    assert_eq!(state["checkpoint"], 2);
    assert_eq!(state["state"], db(&["state"])["state"]);
    assert_eq!(state["runs"].as_array().unwrap().len(), 1);
    assert_eq!(state["runs"][0]["base"], 2);
}
