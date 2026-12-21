use serde_json::Value;
use shrapnel::{language::compile, room::Image};
use std::{fs, process::Command};

const LIVE: &str = include_str!("fixtures/fire-drill/live.shr");
const INPUT: &str = include_str!("fixtures/fire-drill/live.seed.json");
const BIN: &str = env!("CARGO_BIN_EXE_shrapnel");

fn fingerprint(source: &str) -> String {
    let grants = compile(source).unwrap().grants();
    Image {
        source: source.into(),
        seed: INPUT.into(),
        grants,
        tenant: None,
        drill_seed: None,
    }
    .compile()
    .unwrap()
    .fingerprint
}

#[test]
fn named_arguments_are_checked_and_canonical_across_declaration_order() {
    let positional = "emit Support.post(customers, minutes, message)";
    let named = "emit Support.post(message: message, minutes: minutes, customers: customers,)";
    assert!(LIVE.contains(positional));
    assert_eq!(
        fingerprint(LIVE),
        fingerprint(&LIVE.replace(positional, named))
    );
    for (args, message) in [
        (
            "minutes: minutes, message: message",
            "Missing argument customers",
        ),
        (
            "customers: customers, customers: customers",
            "Repeated argument customers",
        ),
        ("seconds: minutes", "Unknown argument seconds"),
        ("customers: true", "Expected Int"),
        (
            "customers, minutes: minutes, message: message",
            "named or positional",
        ),
        (
            "customers: customers, minutes, message",
            "named or positional",
        ),
    ] {
        let source = LIVE.replace(positional, &format!("emit Support.post({args})"));
        let error = compile(&source).unwrap_err();
        assert!(format!("{error:#}").contains(message), "{error:#}");
        assert!(
            error
                .downcast_ref::<shrapnel::language::Location>()
                .is_some()
        );
    }
}

#[test]
fn runner_collects_independent_failures_with_paths_and_step_locations() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("live.shr");
    let bad = LIVE
        .replace(
            r#"expect "Accounts reported" == 3"#,
            r#"expect "Accounts reported" == 91"#,
        )
        .replace(
            "expect blocked \"Count customer accounts again. Exclude the monitor.\"",
            "expect blocked \"Unrelated failure\"",
        );
    fs::write(&app, &bad).unwrap();
    fs::write(app.with_extension("seed.json"), INPUT).unwrap();
    fs::write(dir.path().join("broken.shr"), "workspace Bad { wrong }").unwrap();
    let output = Command::new(BIN)
        .args(["test", "--json", "."])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(!output.status.success());
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(data["files"], 2);
    assert_eq!(data["passed"], 3);
    assert_eq!(data["failed"], 3);
    let tests = data["suites"][1]["tests"].as_array().unwrap();
    assert_eq!(tests.len(), 5);
    let failures: Vec<_> = tests
        .iter()
        .filter(|case| case["passed"] == false)
        .collect();
    assert_eq!(failures.len(), 2);
    for case in failures {
        let location = &case["diagnostic"]["location"];
        let line = location["line"].as_u64().unwrap() as usize;
        let source = bad.lines().nth(line - 1).unwrap();
        assert!(
            source.contains("91") || source.contains("Unrelated failure"),
            "{source}"
        );
        assert!(location["file"].as_str().unwrap().ends_with("live.shr"));
        assert_eq!(location["column"], 5);
    }
    assert!(!dir.path().join(".shrapnel").exists());
}

#[test]
fn runner_checks_the_workspace_without_counting_module_files_as_tests() {
    let result = Command::new(BIN)
        .args(["test", "tests/fixtures/fire-drill", "--json"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["files"], 4);
    assert_eq!(report["passed"], 11);
    let only = Command::new(BIN)
        .args(["--app", "tests/fixtures/fire-drill/live.shr", "test"])
        .output()
        .unwrap();
    assert!(only.status.success());
    assert!(
        String::from_utf8(only.stdout)
            .unwrap()
            .contains("5 passed, 0 failed")
    );
    let dir = tempfile::tempdir().unwrap();
    let empty = Command::new(BIN)
        .args(["test", "."])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(!empty.status.success());
}

#[test]
fn a_guard_expectation_fails_if_the_decision_was_applied_instead() {
    let valid = LIVE.replace("customers: 500, minutes: 10", "customers: 2, minutes: 10");
    let image = Image {
        source: valid,
        seed: INPUT.into(),
        grants: compile(LIVE).unwrap().grants(),
        tenant: None,
        drill_seed: None,
    };
    let error = image.compile().err().unwrap();
    assert!(format!("{error:#}").contains("Expected the decision to be blocked"));
}

#[test]
fn offline_example_failures_point_to_the_actual_call_or_assertion_after_imports() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("impact.shr");
    let source = include_str!("fixtures/fire-drill/impact.shr")
        .replace("accounts: 500, minutes: 30", "accounts: 500, minutes: 61")
        .replace(
            r#"expect "Count error" == 0"#,
            r#"expect "Count error" == 9"#,
        );
    fs::write(&file, &source).unwrap();
    fs::write(
        dir.path().join("drill.shr"),
        include_str!("fixtures/fire-drill/drill.shr"),
    )
    .unwrap();
    fs::write(
        file.with_extension("seed.json"),
        include_str!("fixtures/fire-drill/impact.seed.json"),
    )
    .unwrap();
    let output = Command::new(BIN)
        .args(["test", "--json"])
        .arg(&file)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["failed"], 2);
    for (case, expected) in report["suites"][0]["tests"]
        .as_array()
        .unwrap()
        .iter()
        .zip(["minutes: 61", "== 9"])
    {
        let at = &case["diagnostic"]["location"];
        assert!(at["file"].as_str().unwrap().ends_with("impact.shr"));
        assert_eq!(at["column"], 5);
        let line = source
            .lines()
            .nth(at["line"].as_u64().unwrap() as usize - 1)
            .unwrap();
        assert!(line.contains(expected), "{case}");
    }
}

#[test]
fn preview_assertions_check_the_actual_draft_and_an_exactly_once_effect() {
    let call = "emit Support.post(customers, minutes, message)";
    let preview =
        "expect preview Support.post(customers: 3, minutes: draft.minutes, message: draft.message)";
    assert!(LIVE.contains(preview));
    for (before, after, expected) in [
        ("draft.minutes", "draft.customers + 1", "differs at minutes"),
        ("draft.minutes", "draft.message", "Expected Int"),
        ("draft.minutes", "draft.missing", "Unknown value draft"),
        (
            "expect preview Support.post",
            "expect preview Unknown.send",
            "Unknown effect",
        ),
        (
            "expect preview Support.post",
            "approve expect preview Support.post",
            "before its review",
        ),
        (
            call,
            "emit Support.post(customers, minutes, \"Different wording\")",
            "differs at message",
        ),
        (call, &format!("{call} {call}"), "Expected just one preview"),
        (call, "", "Missing preview of Support.post"),
        (
            "Support.post: preview",
            "Support.post: outbox",
            "Missing preview of Support.post",
        ),
    ] {
        let source = LIVE.replace(before, after);
        let image = Image {
            grants: compile(LIVE).unwrap().grants(),
            source,
            seed: INPUT.into(),
            tenant: None,
            drill_seed: None,
        };
        let error = image.compile().err().expect("a failing assertion");
        assert!(
            format!("{error:#}").contains(expected),
            "{after}: {error:#}"
        );
        assert!(
            error
                .downcast_ref::<shrapnel::language::Location>()
                .is_some(),
            "{after}"
        );
    }
    assert_eq!(
        fingerprint(LIVE),
        fingerprint(&LIVE.replace(preview, "expect pending"))
    );
}

#[test]
fn record_saves_only_verified_scenario_events_and_refuses_to_replace_any_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("saved.sqlite");
    let record = |scenario: &str| {
        Command::new(BIN)
            .args([
                "--app",
                "tests/fixtures/fire-drill/live.shr",
                "record",
                scenario,
                "--out",
            ])
            .arg(&path)
            .output()
            .unwrap()
    };
    assert!(!record("Missing scenario").status.success());
    assert!(!path.exists());
    let saved = record("A wrong follow-up interval leaves the original draft intact");
    assert!(
        saved.status.success(),
        "{}",
        String::from_utf8_lossy(&saved.stderr)
    );
    let report: Value = serde_json::from_slice(&saved.stdout).unwrap();
    assert_eq!(report["journal"]["events"], 2);
    let contents = fs::read(&path).unwrap();
    assert!(
        !record("An unrelated handoff leaves the draft valid")
            .status
            .success()
    );
    assert_eq!(contents, fs::read(&path).unwrap());
    assert_eq!(
        shrapnel::room::storage::Database::verify(&path).unwrap(),
        report["journal"]
    );
}

#[test]
fn lexer_preserves_strings_whitespace_and_unicode_source_columns() {
    for space in [
        " ",
        " \t",
        "\u{b}",
        " \u{a0}",
        "\t\u{2000}\u{b}\t",
        "\u{3000}",
    ] {
        let source = format!("workspace{space}_Valid1{space}{{{space}}}");
        assert_eq!(compile(&source).unwrap().workspace, "_Valid1");
    }
    for text in [
        "",
        "Café 東京 ☕",
        "a//b /// c",
        "\"escape\"",
        "literal \\n",
        "x\t\"❄\"",
        "ends in a backslash\\",
        "ends in two\\\\",
        "before\\\"after",
        "𝄞\r\nline two",
    ] {
        let token = serde_json::to_string(text).unwrap();
        let source = format!(
            "workspace\u{2003}Unicode {{\r\n screen \"Message\" {{ text {token} }} // \"comment\r\n}}"
        );
        let p = compile(&source).unwrap();
        let projection = p
            .project(&p.seed("{}").unwrap(), &p.grants(), "web")
            .unwrap();
        assert_eq!(projection.evidence(), vec![text], "{source}");
    }
    let prefix = "  screen \"例 ☕\" { text \"é\" text ";
    let bad = format!("workspace C {{\n{prefix}\"missing end\\\"");
    let failure = compile(&bad).unwrap_err();
    let location = failure
        .downcast_ref::<shrapnel::language::Location>()
        .unwrap();
    assert_eq!(location.line, 2);
    assert_eq!(location.column, prefix.chars().count() + 1);
    assert!(format!("{failure:#}").contains("Unterminated string"));
    let invalid = compile("workspace C { screen \"例\" { title \"Hi\" ⌘ } }").unwrap_err();
    assert!(format!("{invalid:#}").contains("Expected an identifier"));
}

#[test]
fn lexer_and_module_loader_reject_invalid_names() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("app.shr");
    for name in [
        "1st",
        "true",
        "false",
        "__proto__",
        "café",
        "one.two",
        "A/b",
    ] {
        assert!(
            compile(&format!("workspace {name} {{}}")).is_err(),
            "{name}"
        );
        fs::write(&file, format!("workspace Demo {{\n import {name}\n}}")).unwrap();
        let error = shrapnel::language::compile_file(&file).unwrap_err();
        assert!(
            format!("{error:#}").contains("Expected a sibling module name"),
            "{name}: {error:#}"
        );
    }
}

#[test]
fn syntax_guide_renders_a_page_and_stops_for_review() {
    let guide = include_str!("../docs/syntax.md");
    let mut programs = guide
        .split("```shrapnel\n")
        .skip(1)
        .map(|block| block.split_once("```").unwrap().0);
    let postcard = programs.next().unwrap();
    let assign = programs.next().unwrap();
    let outbox = programs.next().unwrap();
    assert_eq!(assign, include_str!("../examples/frag/dispatch.shr"));
    assert_eq!(outbox, include_str!("../examples/frag/outbox.shr"));
    let seed = guide
        .split_once("```json\n")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("postcard.shr"), postcard).unwrap();
    fs::write(root.join("assign.shr"), assign).unwrap();
    fs::write(root.join("assign.seed.json"), seed).unwrap();
    let run = |args: &[&str]| {
        let output = Command::new(BIN)
            .current_dir(root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    run(&["--app", "postcard.shr", "page", "--out", "postcard.html"]);
    assert!(
        fs::read_to_string(root.join("postcard.html"))
            .unwrap()
            .contains("Hello, Maya.")
    );
    run(&[
        "--app",
        "assign.shr",
        "--db",
        "tickets.sqlite",
        "call",
        "assign",
        r#"{"id":1}"#,
    ]);
    run(&[
        "--app",
        "tickets.sqlite",
        "resume",
        "1",
        "--step",
        "1",
        r#"{"name":"Maya"}"#,
    ]);
    let report = run(&["--app", "tickets.sqlite", "runs", "1"]);
    assert_eq!(report["wait"]["effect"], "Review.approve", "{report}");
    assert_eq!(report["wait"]["args"]["name"], "Maya");
}
