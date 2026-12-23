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
        ("minutes: minutes, message: message", "Missing: customers."),
        (
            "customers: customers, customers: customers",
            "Repeated argument customers",
        ),
        (
            "seconds: minutes",
            "Support.post has no `seconds`. It takes customers, minutes, message.",
        ),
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
fn a_call_with_the_wrong_values_says_what_is_missing_or_too_much() {
    let app = |action: &str, page: &str, drill: &str| {
        format!(
            r#"app Clients

struct Size {{ wide: Int, high: Int }}
table clients {{ id: Int, name: Text, phone: Text, since: Date, vip: Bool }}

fn late(due: Date, days: Int) -> Bool:
    return due + days < today()

component Row(id: Int, name: Text):
    text "{{id}} {{name}}"

pub(web) spark add_client(name: Text, phone: Text, email: Text, since: Date, vip: Bool):
    needs clients.write
    let size = Size {{ wide: 1, high: 2 }}
    {action}

pub(web) spark remove(client: Int):
    needs clients.write
    clients.delete(client)

pub(web) spark reset():
    needs clients.write
    clients.delete(1)

page "Clients":
    needs clients.read
    title "Clients"
    metric "Clients" clients.count()
    {page}

component Below(id: Int):
    text "{{id}}"

pub(web) spark later(client: Int):
    needs clients.write
    clients.delete(client)

drill "One client":
    {drill}
"#
        )
    };
    let good = "clients.insert(name: name, phone: phone, since: since, vip: vip)";
    let same = r#"expect "Clients" == 0"#;
    let title = r#"text "Fine""#;
    compile(&app(good, title, same)).unwrap();
    let check = |source: String, line: &str, place: &str, message: &str| {
        let error = compile(&source).unwrap_err();
        let at: &shrapnel::language::Location = error.downcast_ref().unwrap();
        let error = format!("{error:#}");
        assert!(error.contains(message), "{line}: {error}");
        assert!(
            error.contains(&format!("Near `{place}`")),
            "{line}: {error}"
        );
        let row = source.lines().position(|text| text.contains(line)).unwrap();
        assert_eq!(at.line, row + 1, "{line}");
    };
    for (line, message) in [
        (
            "clients.insert(vip: vip, name: name)",
            "`clients.insert` leaves out phone: Text, since: Date. If one is nearly always the same, give it a default in the table, as in `phone: Text = \"\"`.",
        ),
        (
            "clients.insert(since: since, phone: phone)",
            "leaves out name: Text, vip: Bool. If one is nearly always the same, give it a default in the table, as in `vip: Bool = false`.",
        ),
        (
            "clients.insert(name: name, phone: phone, vip: vip)",
            "leaves out since: Date. If one isn't always known, let it be none in the table, as in `since: Date?`.",
        ),
        (
            "clients.insert()",
            "leaves out name: Text, phone: Text, since: Date, vip: Bool. Name each column, as in `name: …`.",
        ),
    ] {
        check(app(line, title, same), line, "clients", message);
    }
    for (line, place, message) in [
        (
            "button \"Add\" -> add_client(\"Jo\", \"1\", \"a@b\")",
            "add_client",
            "add_client takes 5 values and this gives 3. Missing: since, vip. They go in this order: name, phone, email, since, vip.",
        ),
        (
            "button \"Add\" -> add_client(\"Jo\", today(), true)",
            "add_client",
            "gives 3. Missing: phone, email. They go",
        ),
        (
            "button \"Add\" -> add_client()",
            "add_client",
            "gives none. Missing: name, phone, email, since, vip.",
        ),
        (
            "button \"Add\" -> add_client(name: \"Jo\", vip: true)",
            "add_client",
            "gives 2. Missing: phone, email, since.",
        ),
        (
            "button \"Add\" -> add_client(name: \"Jo\", mail: \"a@b\")",
            "mail",
            "add_client has no `mail`. It takes name, phone, email, since, vip.",
        ),
        (
            "button \"Remove\" -> remove(1, 2)",
            "remove",
            "remove takes 1 value and this gives 2. It takes client.",
        ),
        (
            "button \"Remove\" -> remoev(1)",
            "remoev",
            "Unknown action remoev. Did you mean `remove`?",
        ),
        (
            "button \"Reset\" -> reset(1)",
            "reset",
            "reset takes no values. Write `reset()`.",
        ),
        (
            "button \"Stop\" -> stop(1)",
            "stop",
            "Unknown action stop. There is add_client, remove, reset.",
        ),
        (
            "button \"Later\" -> later(1)",
            "later",
            "Unknown action later. It comes further down. Put it above this.",
        ),
        (
            "Below(1)",
            "Below",
            "Unknown element Below. It comes further down. Put it above this.",
        ),
        (
            "text \"{late(2)}\"",
            "late",
            "late takes 2 values and this gives 1. Missing: due. They go in this order: due, days.",
        ),
        (
            "text \"{late(today(), min(1, 2), 3)}\"",
            "late",
            "late takes 2 values and this gives 3. It takes due, days.",
        ),
        (
            "text \"{layte(today(), 2)}\"",
            "layte",
            "Unknown value layte. Did you mean `late`?",
        ),
        (
            "text \"{add_month(today(), 2)}\"",
            "add_month",
            "Did you mean `add_months`?",
        ),
        (
            "Row(1)",
            "Row",
            "Row takes 2 values and this gives 1. Missing: name.",
        ),
        (
            "Rwo(1, \"Jo\")",
            "Rwo",
            "Unknown element Rwo. Did you mean `Row`?",
        ),
    ] {
        check(app(good, line, same), line, place, message);
    }
    for (line, place, message) in [
        (
            "field name \"Name\"",
            "add_client",
            "The form for add_client needs a `field` or a `bind` for each of its values. Missing: phone, email, since, vip.",
        ),
        (
            "field mail \"Mail\"",
            "mail",
            "add_client has no `mail`. It takes name, phone, email, since, vip.",
        ),
        (
            "field name \"Name\" field name \"Name\"",
            "name",
            "add_client has its name already",
        ),
        (
            "field name \"Name\" lenght 4",
            "lenght",
            "What follows a label is `default`,",
        ),
        (
            "if clients.count() > 0:\n            field name \"Name\"",
            "if",
            "A form only has a `field` or a `bind` on each line. Put `if` around the whole form.",
        ),
        (
            "field name \"Name\"\n        text \"Any name\"",
            "text",
            "Put `text` above the form.",
        ),
    ] {
        let form = format!("form \"Add\" -> add_client:\n        {line}");
        let error = format!("{:#}", compile(&app(good, &form, same)).unwrap_err());
        let place = format!("Near `{place}`: ");
        assert!(
            error.contains(&place) && error.contains(message),
            "{line}: {error}"
        );
    }
    for (line, place, message) in [
        (
            "clients.insert(\"Jo\", \"1\", since, vip)",
            "\"Jo\"",
            "Name each column, as in `clients.insert(name: …)`",
        ),
        (
            "clients.insert(name: name, mail: email)",
            "mail",
            "clients has no column `mail`. It has id, name, phone, since, vip.",
        ),
        (
            "clients.insert(name: name, phone: phone)",
            "clients",
            "leaves out since: Date, vip: Bool.",
        ),
        (
            "clients.update(1, name)",
            "name",
            "Name each column, as in `clients.update(id, name: …)`",
        ),
        (
            "clients.update(1)",
            ")",
            "Say what changes, as in `clients.update(id, name: …)`",
        ),
        (
            "let large = Size { wide: 1 }",
            "Size",
            "Size needs all of its fields. Missing: high.",
        ),
        (
            "let large = Size { wide: 1, deep: 2 }",
            "deep",
            "Size has no `deep`. It has wide, high.",
        ),
    ] {
        check(app(line, title, same), line, place, message);
    }
    for (line, place, message) in [
        (
            "human add_client(\"Jo\", \"1\")",
            "add_client",
            "add_client takes 5 values and this gives 2. Missing: email, since, vip.",
        ),
        (
            "human add_client(\"Jo\", \"1\", \"a@b\", 2026-12-18, true, 3)",
            "add_client",
            "gives 6. It takes name, phone, email, since, vip.",
        ),
        (
            "human ad_client(\"Jo\")",
            "ad_client",
            "Unknown action ad_client. Did you mean `add_client`?",
        ),
    ] {
        check(app(good, title, line), line, place, message);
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
            // Only the whole sentence will do.
            "expect blocked \"Count customer accounts again.\"",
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
            source.contains("91") || source.contains("customer accounts again"),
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
    let guide = include_str!("../docs/syntax.md").replace("\r\n", "\n");
    let mut programs = guide
        .split("```shrapnel\n")
        .skip(1)
        .map(|block| block.split_once("```").unwrap().0);
    let postcard = programs.next().unwrap();
    let assign = programs.next().unwrap();
    let outbox = programs.next().unwrap();
    assert_eq!(
        assign,
        include_str!("../examples/frag/dispatch.shr").replace("\r\n", "\n")
    );
    assert_eq!(
        outbox,
        include_str!("../examples/frag/outbox.shr").replace("\r\n", "\n")
    );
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

/// The blocks of a guide in one language, as they are written there.
fn blocks<'a>(guide: &'a str, language: &str) -> Vec<&'a str> {
    let lf = format!("```{language}\n");
    let crlf = format!("```{language}\r\n");
    let mut out = vec![];
    let mut rest = guide;
    loop {
        let next_lf = rest.find(&lf).map(|i| (i, lf.len()));
        let next_crlf = rest.find(&crlf).map(|i| (i, crlf.len()));
        let Some((at, len)) = (match (next_lf, next_crlf) {
            (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
            (a, b) => a.or(b),
        }) else {
            break;
        };
        let after = &rest[at + len..];
        let (block, tail) = after.split_once("```").unwrap();
        out.push(block);
        rest = tail;
    }
    out
}

fn test_app(source: &str, seed: &str) {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app.shr");
    fs::write(&app, source).unwrap();
    fs::write(app.with_extension("seed.json"), seed).unwrap();
    let result = Command::new(BIN)
        .arg("--app")
        .arg(&app)
        .arg("test")
        .output();
    let result = result.unwrap();
    assert!(
        result.status.success(),
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn syntax_guide_reference_compiles_and_shows_true_results() {
    let guide = include_str!("../docs/syntax.md").replace("\r\n", "\n");
    let programs = blocks(&guide, "shrapnel");
    let base = programs[3];
    assert!(base.starts_with("app Borrowed\n"));
    test_app(base, blocks(&guide, "json")[1]);

    // A fragment belongs to the app above it. One with a page replaces the page.
    let (program, page) = base.split_at(base.find("\npage \"").unwrap());
    let tables = &base[..base.find("\ndrill \"").unwrap()];
    assert!(programs.len() > 8);
    for part in &programs[4..] {
        let source = if part.starts_with("page ") {
            format!("{tables}\n{part}")
        } else {
            format!("{program}\n{part}{page}")
        };
        compile(&source).unwrap_or_else(|error| panic!("{error:#}\n{part}"));
    }

    let table = guide.split_once("## Functions\n").unwrap().1;
    let table = table.split_once("\n## ").unwrap().0;
    let mut facts = String::new();
    let mut expected = String::new();
    let mut rows = 0;
    for row in table.lines().filter(|line| line.starts_with("| `")) {
        let cells: Vec<_> = row.split(" | ").collect();
        let code = |cell: &str| cell.trim_end_matches(" |").replace('`', "");
        if !cells[2].starts_with('`') {
            continue;
        }
        let (example, result) = (code(cells[1]), code(cells[2]));
        facts += &format!("    fact {example:?} \"{{{example} == {result}}}\"\n");
        expected += &format!("    expect {example:?} == \"true\"\n");
        rows += 1;
    }
    assert!(rows > 30, "{rows}");
    test_app(
        &format!(
            "app Results\n\ntable things {{ id: Int }}\n\ndrill \"The table is right\":\n    now 2026-07-31T14:05\n{expected}\npage \"Results\":\n{facts}"
        ),
        "{}",
    );
}

/// What a person copies out of a guide should work as it is.
#[test]
fn complete_programs_in_the_guides_compile() {
    let template = include_str!("../src/templates/agents.md");
    for part in blocks(template, "shrapnel") {
        if part.lines().any(|line| line.starts_with("app ")) {
            test_app(part, "{}");
        }
    }
    let mut guides = vec![template.to_string()];
    for entry in fs::read_dir("docs").unwrap() {
        guides.push(fs::read_to_string(entry.unwrap().path()).unwrap());
    }
    let mut checked = 0;
    for guide in &guides {
        for part in blocks(guide, "shrapnel") {
            let program = part.lines().any(|line| line.starts_with("app "));
            if program {
                compile(part).unwrap_or_else(|error| panic!("{error:#}\n{part}"));
                checked += 1;
            }
        }
    }
    assert!(checked >= 6, "{checked}");
}

#[test]
fn documented_frag_commands_and_guides_stay_in_sync_with_cli() {
    let help = Command::new(BIN).arg("--help").output().unwrap();
    assert!(help.status.success());
    let help_text = String::from_utf8(help.stdout).unwrap();
    let mut commands = std::collections::BTreeSet::new();
    let mut in_commands = false;
    for line in help_text.lines() {
        if line.trim() == "Commands:" {
            in_commands = true;
            continue;
        }
        if in_commands {
            if line.trim().is_empty() {
                break;
            }
            if let Some(cmd) = line.split_whitespace().next() {
                commands.insert(cmd.to_owned());
            }
        }
    }
    assert!(commands.contains("guide"), "{commands:?}");

    let skill = include_str!("../skills/shrapnel/SKILL.md");
    assert!(
        skill.len() <= 6 * 1024,
        "Keep skills/shrapnel/SKILL.md thin (<= 6 KiB), got {} bytes",
        skill.len()
    );

    let list_out = Command::new(BIN)
        .args(["guide", "list", "--json"])
        .output()
        .unwrap();
    assert!(list_out.status.success());
    let list_json: Value = serde_json::from_slice(&list_out.stdout).unwrap();
    let mut guide_texts = vec![
        include_str!("../README.md").to_owned(),
        include_str!("../src/templates/agents.md").to_owned(),
        skill.to_owned(),
    ];
    for entry in list_json["topics"].as_array().unwrap() {
        let name = entry["name"].as_str().unwrap();
        let out = Command::new(BIN)
            .args(["guide", name, "--json"])
            .output()
            .unwrap();
        assert!(out.status.success(), "frag guide {name} failed");
        let parsed: Value = serde_json::from_slice(&out.stdout).unwrap();
        guide_texts.push(parsed["content"].as_str().unwrap().to_owned());
    }

    let check_invocation = |snippet: &str, context: &str| {
        let Some(tail) = snippet.strip_prefix("frag ") else {
            return;
        };
        let mut tokens = tail.split_whitespace();
        let mut candidate = tokens.next();
        while let Some(tok) = candidate {
            if tok == "--app" || tok == "--db" || tok == "--allow" {
                let _ = tokens.next();
                candidate = tokens.next();
            } else if tok.starts_with('-') {
                candidate = tokens.next();
            } else {
                break;
            }
        }
        if let Some(sub) = candidate {
            let clean = sub.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-');
            if !clean.is_empty() && clean.chars().all(|c| c.is_ascii_lowercase() || c == '-') {
                assert!(
                    commands.contains(clean),
                    "Documented `frag {clean}` not found in CLI commands: {context}"
                );
            }
        }
    };

    for doc in &guide_texts {
        let mut in_fence = false;
        for line in doc.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("```") {
                in_fence = !in_fence;
                continue;
            }
            if in_fence || line.starts_with("  frag ") {
                check_invocation(trimmed, line);
            }
            // Also check inline backtick spans like `` `frag guide fuses` ``.
            let mut rest = line;
            while let Some((_, after)) = rest.split_once('`') {
                if let Some((span, tail)) = after.split_once('`') {
                    check_invocation(span.trim(), line);
                    rest = tail;
                } else {
                    break;
                }
            }
        }
    }
}

const SHELF: &str = r#"app Shelf

enum Kind { Book, Tool }
table friends { id: Int, name: Text }
table loans { id: Int, item: Text, kind: Kind, friend: Int, cents: Int, due: Date? }

pub(web) spark lend(item: Text, kind: Kind, friend: Int, cents: Int, due: Date?):
    needs loans.write
    loans.insert(item: item, kind: kind, friend: friend, cents: cents, due: due)

pub(web) spark remove(id: Int):
    needs loans.write
    loans.delete(id)

pub(agent) draft forgive(id: Int):
    needs loans.write
    loans.update(id, cents: 0)

STEPS
page "Shelf":
    needs loans.read, friends.read
    title "What is out"
    metric "Worth" loans.sum(cents) decimals 2
    for loan in loans:
        panel:
            heading loan.item
            if loan.due != none:
                badge "Back on {format(loan.due, "D MMMM")}"
            fact "Price" decimal(loan.cents, 2)
            link "Look it up" to "https://example.com/{loan.item}"
            copy "Copy the title" "{loan.item} at {loan.cents}"
            print "Print the note":
                metric "To pay, loan {loan.id}" loan.cents decimals 2 unit "€"
            bar "Used" from 0 to 30 of 60 unit "min"
            details "More about {loan.item}":
                button "Remove" detail "From the shelf" confirm "Remove {loan.item}?" -> remove(loan.id)
                button "Forgive" -> forgive(loan.id)
    form "Lend it" -> lend:
        field item "What"
        field kind "Sort"
        field friend "Who" from friends show name
        field cents "Value" decimals 2
        field due "Due back"
"#;

/// Run a drill with these steps after somebody lent out a book.
fn drill(step: &str) -> Result<(), String> {
    let steps = format!(
        "drill \"D\":\n    human lend(\"Dune\", Kind.Book, 1, 125000, 2026-03-15)\n    {step}\n"
    );
    let source = SHELF.replace("STEPS", &steps);
    let image = Image {
        seed: r#"{"friends":[{"id":1,"name":"Maya"}]}"#.into(),
        grants: ["loans.write", "loans.read", "friends.read"]
            .map(str::to_owned)
            .into(),
        tenant: None,
        drill_seed: None,
        source,
    };
    image
        .compile()
        .map(|_| ())
        .map_err(|error| format!("{error:#}"))
}

/// Everything that a person can read counts, wherever it stands.
#[test]
fn a_drill_reads_what_the_page_says() {
    for said in [
        "What is out",
        "Worth",
        "1,250.00",
        "Dune",
        "Back on 15 March",
        "Price",
        "Used",
        "30 min",
        "Look it up",
        "Copy the title",
        "Print the note",
        "€ 1,250.00",
        "More about",
        "Remove",
        "From the shelf",
        "Remove Dune?",
        "Lend it",
        "Who",
        "Due back",
    ] {
        drill(&format!("expect {said:?}")).unwrap();
        let error = drill(&format!("expect not {said:?}")).unwrap_err();
        assert!(error.contains("The page says "), "{error}");
        assert!(error.contains(said), "{error}");
    }
    for missing in ["dune", "Late", "Forgive", "Maya", "125000", "example.com"] {
        drill(&format!("expect not {missing:?}")).unwrap();
        drill(&format!("expect {missing:?}")).unwrap_err();
    }
    // With `==` it is the number or the fact with that name, as before.
    drill("expect \"Worth\" == 125000").unwrap();
    drill("expect \"Price\" == \"1,250.00\"").unwrap();
    // A bar has a number too, as long as it is.
    drill("expect \"Used\" == 30").unwrap();
}

/// The page offers exactly what `human` would do.
#[test]
fn a_drill_asks_what_somebody_can_do() {
    for (step, offered) in [
        ("remove(1)", true),
        ("remove(id: 1)", true),
        ("remove(2)", false),
        ("lend(\"Emma\", Kind.Tool, 1, 0, none)", true),
        ("lend(\"\", Kind.Tool, 1, 0, none)", false),
        ("lend(\"Emma\", Kind.Tool, 9, 0, none)", false),
    ] {
        let [yes, no] = ["", "not "].map(|not| drill(&format!("expect {not}{step}")));
        assert_eq!(yes.is_ok(), offered, "{step} {yes:?}");
        assert_eq!(no.is_ok(), !offered, "{step} {no:?}");
        // The step itself agrees.
        let done = drill(&format!("human {step}\n    expect clear"));
        assert_eq!(done.is_ok(), offered, "{step} {done:?}");
    }
}

#[test]
fn a_drill_that_fails_says_what_is_there() {
    for (step, reason) in [
        (
            "expect \"Back on 16 March\"",
            "The page doesn't say \"Back on 16 March\". Closest is \"Back on 15 March\" (badge).",
        ),
        (
            "expect \"dune\"",
            "Closest are \"Dune\" (heading), \"Remove Dune?\" (question) and \"More about Dune\" (details).",
        ),
        (
            "expect \"Zzz\"",
            "It says \"What is out\" (title), \"Worth\" (metric), \"1,250.00\" (metric)",
        ),
        (
            "expect remove(2)",
            "The page doesn't offer remove(id: 2) at this point. It offers remove(id: 1).",
        ),
        (
            "human remove(2)\n    expect clear",
            "The page doesn't offer remove(id: 2) at this point. It offers remove(id: 1).",
        ),
        (
            "human remove(1)\n    expect remove(1)",
            "It only offers lend(item: …, kind: …, friend: …, cents: …, due: …).",
        ),
        (
            "expect not remove(1)",
            "The page offers remove(id: 1), with \"Remove\" (From the shelf).",
        ),
        (
            "expect not lend(\"Emma\", Kind.Tool, 1, 0, none)",
            "The page offers lend(item: \"Emma\", kind: Kind.Tool, friend: 1, cents: 0, due: none), with \"Lend it\".",
        ),
        (
            "agent forgive(3)\n    expect clear",
            "It offers forgive(id: 1).",
        ),
        (
            "expect \"Worht\" == 1",
            "The page has no metric \"Worht\". It has \"To pay, loan 1\" and \"Worth\". Bars are \"Used\".",
        ),
        ("expect \"Used\" == 60", "Expected Used == 60, got 30"),
        (
            "expect \"Used\" == \"30 min\"",
            "Used is a number here. Leave out the quotes, as in `== 30`.",
        ),
        (
            "expect \"Worth\" == \"1,250.00\"",
            "Worth is a number here. Leave out the quotes, as in `== 125000`.",
        ),
        (
            "expect not \"Price\" == \"2.00\"",
            "Write `expect not \"2.00\"` if the page shouldn't say that anywhere, or say what it is instead, as in `expect \"Price\" == \"…\"`",
        ),
        (
            "expect \"Prize\" == \"1\"",
            "The page has no fact \"Prize\". It has \"Price\".",
        ),
        ("expect \"\"", ":21:12: Near `\"\"`: Give some text"),
        (
            "expect \"Worth\" > 1",
            "Compare a metric or a fact with `==`.",
        ),
        (
            "expect not \"Worth\" == 1",
            ":21:12: Near `not`: Say what it is instead, as in `expect \"Worth\" == 1`",
        ),
        (
            "expect remove",
            "Say with which values, as in `expect remove(1)`",
        ),
        (
            "expect not pending",
            "After `expect not` comes a text in quotes or an action",
        ),
        (
            "expect forgive(1)",
            "forgive is not available to human in a drill",
        ),
        (
            "click remove(1)",
            "Line 21, column 5: Near `click`: A step in D begins with human, agent,",
        ),
        (
            "remove(1)",
            "column 5: Near `remove`: A step in D begins with human, agent, approve, reject, today, now or expect. Say who does it, as in `human remove(…)`.",
        ),
    ] {
        let error = drill(step).unwrap_err();
        let reason = reason.replace(":21:12", "Line 21, column 12");
        assert!(error.contains(&reason), "{step}\n{error}");
    }
}

/// A drill from before an action could stand after `expect` keeps its meaning.
#[test]
fn what_a_drill_expects_wins_over_an_action_with_that_name() {
    test_app(
        r#"app Words

table days { id: Int, n: Int }

pub(agent) draft pending(id: Int):
    needs days.write
    days.update(id, n: 2)

pub(web) spark clear(id: Int):
    needs days.write
    days.update(id, n: 0)

drill "Names":
    agent pending(1)
    expect pending
    approve
    expect clear
    expect clear(1)

page "Words":
    needs days.read
    metric "All" days.sum(n)
    button "Two" -> pending(1)
    button "None" -> clear(1)
"#,
        r#"{"days":[{"id":1,"n":1}]}"#,
    );
}

/// Words that only mean something here can still name what they named before.
#[test]
fn an_action_can_be_called_like_a_step() {
    let source = r#"workspace Words {
      table days { id: Int, n: Int }
      expose web action pending(id: Int) needs days.write { days.update(id, n: 2) }
      expose web action not(id: Int) needs days.write { days.update(id, n: 3) }
      scenario "Names" {
        expect pending(1)
        expect not pending(2)
        human not(1)
        expect "N" == 3
        human pending(1)
        expect "N" == 2
        expect not "Three"
      }
      screen "Days" needs days.read {
        for day in days {
          metric "N" day.n
          button "Two" -> pending(day.id)
          button "3" -> not(day.id)
        }
      }
    }"#;
    test_app(source, r#"{"days":[{"id":1,"n":1}]}"#);
}

#[test]
fn two_forms_that_could_send_the_same_are_named() {
    let app = |more: &str| {
        let page = format!(
            "{}    form \"Lend a book\" -> lend:\n        field item \"What\"\n        bind kind = Kind.Book\n        bind friend = 1\n        bind cents = 0\n        bind due = none\n{more}",
            SHELF
                .replace("STEPS\n", "")
                .split("    form \"Lend it\"")
                .next()
                .unwrap()
        );
        let seed = r#"{"friends":[{"id":1,"name":"Maya"}]}"#.into();
        let image = Image {
            seed,
            grants: compile(&page).unwrap().grants(),
            tenant: None,
            drill_seed: None,
            source: page,
        };
        let app = image.compile().and_then(|app| app.fits(&image.seed));
        app.map_err(|error| format!("{error:#}"))
    };
    let tool = |kind: &str| {
        format!(
            "    form \"Lend a tool\" -> lend:\n        field item \"What\"\n        {kind}\n        bind friend = 1\n        bind cents = 0\n        bind due = none\n"
        )
    };
    assert_eq!(app(&tool("bind kind = Kind.Tool")), Ok(()));
    let error = app(&tool("field kind \"Sort\"")).unwrap_err();
    assert!(
        error.contains("for lend: “Lend a book” and “Lend a tool”. People can send anything in a field, so give each a fixed value that differs"),
        "{error}"
    );
}
