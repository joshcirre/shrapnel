use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn cli(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_shrapnel"))
        .current_dir(root)
        .env_clear()
        .env("HOME", root)
        .env("PATH", "")
        .args(args)
        .output()
        .unwrap()
}

fn json_ok(root: &Path, args: &[&str]) -> Value {
    let out = cli(root, args);
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn a_closed_report_pipe_preserves_the_command_status() {
    let root = tempfile::tempdir().unwrap();
    let closed = |args: &[&str]| {
        // Deterministic equivalent of a consumer exiting after its first match.
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        Command::new(env!("CARGO_BIN_EXE_frag"))
            .current_dir(root.path())
            .env_clear()
            .args(args)
            .stdout(writer)
            .output()
            .unwrap()
    };
    for args in [
        &["boom", "--json"][..],
        &["demo", "--json"],
        &["recover", "--demo"],
        &["test", "--flak", "--json"],
    ] {
        let out = closed(args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        assert!(out.stderr.is_empty());
    }
    // So does what a person reads, as with `| head`.
    let example = |name: &str| format!("{}/examples/{name}", env!("CARGO_MANIFEST_DIR"));
    let (tab, fixed) = (example("tab/tab.shr"), example("tab/v2/tab.shr"));
    for (args, status) in [
        (&["boom"][..], 0),
        (&["demo"], 0),
        (&["recover", "--demo", "--emoji"], 0),
        (&["test", "--flak"], 0),
        (&["version"], 0),
        (&["new", "inbox", "--emoji"], 0),
        (&["check", &fixed, "--emoji"], 0),
        (&["test", &fixed], 0),
        (&["query", "--reads", "bills", &fixed], 0),
        (&["blast", "bills", &fixed], 0),
        (&["--app", &tab, "hunt", "--text", "--tries", "500"], 1),
        (&["--app", &fixed, "hunt", "--text", "--tries", "500"], 0),
    ] {
        let out = closed(args);
        let said = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(status), "{args:?}: {said}");
        assert!(said.is_empty(), "{args:?}: {said}");
    }
    fs::write(root.path().join(".shrapnel-version"), "99.9.9\n").unwrap();
    let out = closed(&["doctor", "--json"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stderr.is_empty());
}

#[test]
fn offline_demo_carries_the_decision_and_never_overwrites_or_approves() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let out = cli(dir, &["demo"]);
    assert!(out.status.success());
    assert!(
        String::from_utf8(out.stdout)
            .unwrap()
            .contains("0 GitHub requests. 0 model calls.")
    );
    assert_eq!(fs::read_dir(dir).unwrap().count(), 0);
    for (choice, expected, pin) in [
        (
            "parent",
            "CompareParent",
            "bbf2b5f77d9a4915866bc594aaa4e9764ca884093116d666265833c42420b1be",
        ),
        (
            "isolate",
            "Isolate",
            "3dd7ca8cd5893e18a52af3c248cd68704bdb35efd8ff5885e49bc0dfad045b83",
        ),
    ] {
        let file = format!("{choice}.shrun");
        let args = ["demo", "--try", choice, "--save", &file, "--json"];
        let preview = json_ok(dir, &args);
        assert_eq!(preview["original"]["experiment"], "TraceTiming");
        assert_eq!(preview["alternate"]["experiment"], expected);
        assert_eq!(preview["reused_reads"], 2);
        assert_eq!(preview["digest"], pin);
        assert_eq!(preview["committed"], false);
        let bytes = fs::read(dir.join(&file)).unwrap();
        assert!(!cli(dir, &args).status.success());
        assert_eq!(bytes, fs::read(dir.join(&file)).unwrap());
        let replay = json_ok(dir, &["recover", &file, "--expect-digest", pin]);
        assert_eq!(replay["format"], "shrapnel.checkpoint/2");
        assert_eq!(replay["runtime"]["writer"], env!("CARGO_PKG_VERSION"));
        assert_eq!(
            replay["runtime"]["bindings"],
            json!(["github.check/v1", "github.evidence/v1"])
        );
        assert_eq!(replay["wait"]["provider"], "approval");
        assert_eq!(replay["wait"]["args"], preview["alternate"]);
        assert_eq!(replay["committed"], false);
    }
    assert!(!cli(dir, &["demo", "--try", "approve"]).status.success());
    assert!(!cli(dir, &["demo", "--save", "wrong.txt"]).status.success());
    assert!(
        !cli(dir, &["--db", "untouched.sqlite", "demo"])
            .status
            .success()
    );
    assert!(!dir.join("untouched.sqlite").exists());
}

#[test]
fn incompatible_replays_fail_before_creating_a_workspace() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    json_ok(dir, &["demo", "--save", "good.shrun", "--json"]);
    let mut saved: Value =
        serde_json::from_slice(&fs::read(dir.join("good.shrun")).unwrap()).unwrap();
    let original = saved.clone();
    for (pointer, replacement, message) in [
        ("/runtime/abi", json!(99), "interpreter ABI 99"),
        (
            "/runtime/requires/2",
            json!("wait-until/v2"),
            "wait-until/v2",
        ),
        ("/runtime/requires", json!(["workflow/v1"]), "do not match"),
        ("/runtime/bindings", json!([]), "do not match"),
        (
            "/runtime/writer",
            json!("9\nrun something"),
            "writer version",
        ),
        (
            "/format",
            json!("shrapnel.checkpoint/3"),
            "Unsupported checkpoint format",
        ),
        ("/format", json!("shrapnel.checkpoint/1"), "runtime header"),
        ("/runtime", Value::Null, "runtime header"),
    ] {
        let mut changed = original.clone();
        *changed.pointer_mut(pointer).unwrap() = replacement;
        fs::write(dir.join("bad.shrun"), changed.to_string()).unwrap();
        let out = cli(
            dir,
            &[
                "recover",
                "bad.shrun",
                "--through",
                "0",
                "--out",
                "no.sqlite",
            ],
        );
        assert!(!out.status.success());
        let error = String::from_utf8(out.stderr).unwrap();
        assert!(error.contains(message), "{error}");
        assert!(!dir.join("no.sqlite").exists());
    }
    // Versions alone never select or download software. The full workflow still has to verify.
    saved["runtime"]["writer"] = json!("9.9.9");
    fs::write(dir.join("compatible.shrun"), saved.to_string()).unwrap();
    assert_eq!(
        json_ok(dir, &["recover", "compatible.shrun"])["verified"],
        true
    );
}

#[test]
fn the_starter_replays_its_own_code_and_flags_a_changed_plan() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for args in [&["check"][..], &["test"], &["dev"]] {
        let out = cli(dir, args);
        assert!(!out.status.success());
        assert!(String::from_utf8(out.stderr).unwrap().contains("frag new"));
    }
    json_ok(dir, &["new", "my agent", "--template", "agent"]);
    let app = dir.join("my agent");
    let out = json_ok(&app, &["test", "--json"]);
    assert_eq!(out["passed"], 1);
    assert_eq!(out["suites"][0]["tests"][0]["kind"], "replay");
    assert_eq!(
        json_ok(&app, &["playback", "app.test.json"])["wait"]["args"]["experiment"],
        "TraceTiming"
    );
    let fork = json_ok(
        &app,
        &[
            "playback",
            "app.test.json",
            "--through",
            "2",
            "--answer",
            r#"{"experiment":"Isolate"}"#,
        ],
    );
    assert_eq!(fork["wait"]["args"]["experiment"], "Isolate");
    assert_eq!(fork["reused"], 2);
    let file = app.join("app.shr");
    let changed = fs::read_to_string(&file)
        .unwrap()
        .replace("Record when each wait", "Ignore when each wait");
    fs::write(file, changed).unwrap();
    let out = cli(&app, &["test", "--json"]);
    assert!(!out.status.success());
    let failure: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(failure["failed"], 1);
    assert!(!app.join(".shrapnel").exists());
}

#[test]
fn project_pins_and_private_recordings_are_visible_to_the_toolchain() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let info = json_ok(dir, &["version", "--json"]);
    assert_eq!(info["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(info["revision"], json!(option_env!("SHRAPNEL_REVISION")));
    assert_eq!(info["target"], env!("SHRAPNEL_TARGET"));
    assert_eq!(info["cloud"], cfg!(feature = "cloud"));
    assert_eq!(
        info["embedded_project"].is_string(),
        cfg!(feature = "embed")
    );
    assert_eq!(json_ok(dir, &["doctor", "--json"])["build"], info);
    assert_eq!(info["writes"], "shrapnel.checkpoint/2");
    assert_eq!(info["reads"].as_array().unwrap().len(), 2);
    for template in ["agent", "inbox"] {
        json_ok(dir, &["new", template, "--template", template]);
        let path = dir.join(template);
        for file in [
            "README.md",
            "AGENTS.md",
            ".shrapnel-version",
            "app.shr",
            "app.seed.json",
        ] {
            assert!(path.join(file).is_file());
        }
        let ignored = fs::read_to_string(path.join(".gitignore")).unwrap();
        for line in ["*.shrun", "members*.json", "*.links.txt"] {
            assert!(ignored.lines().any(|own| own == line), "{line}");
        }
        let ok = json_ok(&path, &["doctor", "--json"]);
        assert_eq!(ok["project_version"], info["version"]);
        assert_eq!(ok["offline_replay"], true);
        fs::write(path.join(".shrapnel-version"), "9.2.1\n").unwrap();
        let failed = cli(&path, &["doctor", "--json"]);
        assert!(!failed.status.success());
        let result: Value = serde_json::from_slice(&failed.stdout).unwrap();
        assert_eq!(result["ok"], false);
        assert_eq!(result["project_version"], "9.2.1");
    }
}
