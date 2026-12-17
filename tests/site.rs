use serde_json::Value;
use shrapnel::language::compile;
use std::{fs, process::Command};
use tempfile::{TempDir, tempdir};

const EDIT: &str = include_str!("../examples/browser/editor.shr");
const PALETTE: &str = include_str!("../examples/browser/palette.shr");

fn palette() -> TempDir {
    let root = tempdir().unwrap();
    for (name, source) in [
        ("picker.shr", include_str!("../examples/browser/picker.shr")),
        (
            "picker.seed.json",
            include_str!("../examples/browser/picker.seed.json"),
        ),
        (
            "picker.run.json",
            include_str!("../examples/browser/picker.run.json"),
        ),
    ] {
        fs::write(root.path().join(name), source).unwrap();
    }
    root
}

fn check(root: &TempDir, file: &str, code: &str) -> Result<Value, String> {
    fs::write(root.path().join(file), code).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_shrapnel"))
        .current_dir(root)
        .args(["--app", file, "check"])
        .output()
        .unwrap();
    if out.status.success() {
        Ok(serde_json::from_slice(&out.stdout).unwrap())
    } else {
        Err(String::from_utf8(out.stderr).unwrap())
    }
}

#[test]
fn recovery_needs_a_pinned_checkpoint_and_usable_fallback() {
    let root = tempdir().unwrap();
    let source = r#"workspace Recover {
      screen "Test" {
        section "incident" {
          stack { badge "Test" heading "Incident" text "Cause" label "Try it" caption "Saved" }
          panel { text "Summary" }
        }
      }
      browser {
        sources "case.shr"
        recovery "incident" agent "Junior"
          digest "b41a222e39f35241f4f0341d7668a60d23ff129e705a39f05783b9cb62082ca2" omit 3
      }
    }"#;
    let inspect = |code: &str| check(&root, "case.shr", code);
    assert_eq!(inspect(source).unwrap()["browser"]["recovery"]["omit"], 3);
    let download =
        |name: &str| inspect(&source.replace("omit 3", &format!(r#"omit 3 download "{name}""#)));
    assert!(download("test-case_1.shrun").is_ok());
    for name in [
        "",
        ".shrun",
        "../a.shrun",
        "a/b.shrun",
        "a b.shrun",
        "a.shrun.txt",
        "a%20.shrun",
    ] {
        assert!(download(name).is_err(), "{name}");
    }
    assert!(download(&format!("{}.shrun", "a".repeat(65))).is_err());
    for (old, new) in [
        ("omit 3", "omit 3 simulate"),
        (r#"caption "Saved""#, ""),
        ("stack {", "row {"),
        ("panel {", "row {"),
        ("b41a222e", "xxx"),
        ("omit 3", "omit 3 history"),
        (r#"agent "Junior""#, ""),
    ] {
        assert!(inspect(&source.replace(old, new)).is_err(), "{old}");
    }
}

#[test]
fn hosted_and_portable_projections_are_distinct_and_pure() {
    let program = compile(
        r#"workspace Target {
        screen "Test" {
            audience web { label "Both" }
            audience online { label "Hosted" }
            audience offline { label "Download" }
            audience agent { label "Tool" }
            text grouped(1234567)
            text grouped(-1000)
            text grouped(0)
        }
    }"#,
    )
    .unwrap();
    let state = program.seed("{}").unwrap();
    let grants = program.grants();
    let text = |projection: shrapnel::runtime::Projection| {
        projection
            .elements
            .iter()
            .map(|n| n["text"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        text(program.project(&state, &grants, "web").unwrap()),
        ["Both", "Hosted", "1,234,567", "-1,000", "0"]
    );
    assert_eq!(
        text(program.offline_screen(&state, &grants).unwrap()),
        ["Both", "Download", "1,234,567", "-1,000", "0"]
    );
    assert_eq!(
        text(program.project(&state, &grants, "agent").unwrap()),
        ["Tool", "1,234,567", "-1,000", "0"]
    );
}

#[test]
fn check_verifies_renamed_bindings_and_one_reply_without_a_host() {
    let root = palette();
    let report = check(&root, "palette.shr", PALETTE).unwrap();
    assert_eq!(report["browser"]["checkpoints"], 2);
    assert_eq!(
        report["browser"]["benchmark"]["runs"],
        serde_json::json!([20, 50])
    );
    assert_eq!(report["browser"]["editor_choices"], 0);
    let simple = PALETTE
        .lines()
        .filter(|line| !line.trim_start().starts_with("step "))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(
        check(&root, "palette.shr", &simple).unwrap()["browser"]["checkpoints"],
        2
    );
    assert!(!root.path().join(".shrapnel").exists());
    let editor = check(&root, "editor.shr", EDIT).unwrap();
    assert_eq!(editor["browser"]["editor_choices"], 1);
    assert_eq!(editor["browser"]["checkpoints"], 0);
}

#[test]
fn a_changed_workflow_cannot_publish_a_misleading_demo() {
    let root = palette();
    for (old, new, message) in [
        (
            "request.subject",
            "request.missing",
            "Missing request.missing",
        ),
        ("color: Text", "color: Int", "expected Int"),
        (
            "review.color, approved",
            "review.color, review.color",
            "expected Bool",
        ),
        (
            "answer { color: \"Cobalt\" }",
            "answer { color: \"Mauve\" }",
            "Checking fork",
        ),
        (
            "answer { color: \"Cobalt\" }",
            "answer { color: \"Mint\" }",
            "different review",
        ),
        (
            "step \"Brief\" icon file show Brief()",
            "",
            "Expected 2 steps",
        ),
        (
            "show Brief()",
            "show Missing()",
            "Declare component Missing",
        ),
        ("icon file", "icon imaginary", "Unknown checkpoint icon"),
        (
            "section \"speed\"",
            "section \"other\"",
            "Missing browser section",
        ),
        (
            "benchmark \"speed\" runs 20",
            "benchmark \"speed\" runs 24",
            "multiple of 10",
        ),
        ("runs 20, 50", "runs 20, 20", "Duplicate replay count"),
        ("\"picker.run.json\", ", "", "make it public"),
        (
            "history \"Picked Cobalt\"",
            "history \"Picked Cobalt\" change \"Edit\" replace \"April\" with \"May\" explain \"Changed\"",
            "match exactly once",
        ),
    ] {
        assert!(PALETTE.contains(old));
        let err = check(&root, "palette.shr", &PALETTE.replace(old, new)).unwrap_err();
        assert!(err.contains(message), "{old} -> {new} gave {err}");
    }
}

#[test]
fn comparing_drafts_checks_the_code_change_and_both_component_bindings() {
    let root = palette();
    let demo = PALETTE
        .replace(
            "component Brief()",
            r#"component Diff(before: Text, after: Text, same: Bool) {
          if same { badge "Restored" } else { badge "Changed" }
          fact "Saved" before
          fact "Updated" after
        }
        component Brief()"#,
        )
        .replace(
            "runs 20, 50",
            r#"runs 20, 50 {
          change "Change" replace "Review.swatch(choice.color)"
            with "Review.swatch(Color.Cobalt)" restore "Restore"
          step "Swatch" icon check show Diff(original.color, changed.color, matched)
        }"#,
        );
    check(&root, "palette.shr", &demo).unwrap();
    for (from, to, error) in [
        ("Color.Cobalt", "Color.Mint", "different review"),
        ("changed.color", "changed.size", "Missing changed.size"),
        ("changed.color", "reused", "accept Int"),
        ("changed.color", "matched", "accept Bool"),
        ("badge \"Restored\"", "caption \"Restored\"", "one badge"),
        ("matched)", "approved)", "Unknown recording binding"),
        (
            "Review.swatch(choice.color)",
            "Review.unknown()",
            "match exactly once",
        ),
    ] {
        assert!(demo.contains(from));
        let err = check(&root, "palette.shr", &demo.replace(from, to)).unwrap_err();
        assert!(err.contains(error), "{err}");
    }
}

#[test]
fn browser_inputs_are_an_explicit_allowlist() {
    let root = tempdir().unwrap();
    for path in [
        "/etc/passwd",
        "../hidden.shr",
        "./private.txt",
        "a//b.shr",
        "notes.sqlite",
        ".env.txt",
        "file.js",
        "app.shr?key=1",
        "a/../b.txt",
        "app.shr%00",
    ] {
        let result = EDIT.replace(
            "sources \"editor.shr\"",
            &format!("sources \"editor.shr\", \"{path}\""),
        );
        assert!(compile(&result).is_err(), "{path}");
    }
    for extra in [
        "history history",
        "sound sound",
        "sources \"editor.shr\"",
        "benchmark \"bench\" runs 20",
        "timeline \"intro\" voxels",
        "script \"a.js\"",
    ] {
        let result = EDIT.replace(
            "sources \"editor.shr\"",
            &format!("sources \"editor.shr\" {extra}"),
        );
        assert!(compile(&result).is_err(), "{extra}");
    }
    let broken=EDIT.replace("from \"editor.shr\" {}", r#"from "editor.shr" { change "Oops" replace "unmatched string" with "" history "Example" }"#);
    let with_source = broken
        .replace(
            "sources \"editor.shr\"",
            "sources \"editor.shr\", \"sample.shr\"",
        )
        .replace("from \"editor.shr\"", "from \"sample.shr\"");
    fs::write(root.path().join("sample.shr"), "workspace One {}").unwrap();
    assert!(
        check(&root, "editor.shr", &with_source)
            .unwrap_err()
            .contains("match exactly once")
    );
    let missing = EDIT.replace("panel {", "stack {");
    assert!(
        check(&root, "editor.shr", &missing)
            .unwrap_err()
            .contains("fallback panel")
    );
}

#[cfg(unix)]
#[test]
fn even_an_explicit_source_cannot_follow_a_symlink() {
    use std::os::unix::fs::symlink;
    let root = tempdir().unwrap();
    let hidden = tempdir().unwrap();
    let source = hidden.path().join("private.txt");
    fs::write(&source, "Do not publish me").unwrap();
    symlink(source, root.path().join("public.txt")).unwrap();
    let result = EDIT.replace(
        "sources \"editor.shr\"",
        "sources \"editor.shr\", \"public.txt\"",
    );
    let error = check(&root, "editor.shr", &result).unwrap_err();
    assert!(error.contains("without symlinks"), "{error}");
    assert!(!error.contains("Do not publish me"));
}

#[test]
fn check_validates_both_pages_and_every_declared_asset() {
    let root = tempdir().unwrap();
    let editor =
        |addition: &str| EDIT.replace("    sources", &format!("    {addition}\n    sources"));
    for (site, message) in [
        (
            editor(r#"styles "missing.css""#),
            "Missing site file missing.css",
        ),
        (
            editor(r#"assets "missing.svg""#),
            "Missing site file missing.svg",
        ),
        (
            editor(r#"page "/index.html" from "editor.shr" description "Oops""#),
            "public page path",
        ),
        (
            editor(r#"page "/portable/index.html" from "editor.shr" description "Oops""#),
            "public page path",
        ),
        (
            EDIT.replace("/editor.shr.txt", "#missing"),
            "No section named missing",
        ),
        (
            EDIT.replace("/editor.shr.txt", "/missing/"),
            "Unbundled offline link",
        ),
        (
            EDIT.replace("panel {", r#"panel { section "nested" { text "Hidden" }"#),
            "outside the fallback panel",
        ),
        (
            EDIT.replace(
                r#"section "code" {"#,
                r#"section "code" {} section "code" {"#,
            ),
            "fallback panel",
        ),
    ] {
        let error = check(&root, "editor.shr", &site).unwrap_err();
        assert!(error.contains(message), "{site} gave {error}");
    }
    let css = editor(r#"styles "custom.css""#);
    fs::write(
        root.path().join("custom.css"),
        r#"body{background:url("/missing.png")}"#,
    )
    .unwrap();
    let error = check(&root, "editor.shr", &css).unwrap_err();
    assert!(error.contains("Unbundled CSS asset"), "{error}");
    fs::write(root.path().join("custom.css"), "body{color:#123}").unwrap();
    let checked = check(&root, "editor.shr", &css).unwrap();
    assert_eq!(checked["browser"]["editor_choices"], 1);
    assert_eq!(checked["browser"]["checkpoints"], 0);
    assert!(!root.path().join("target").exists());
}

#[test]
fn replay_paths_drop_only_the_final_source_extension() {
    let root = palette();
    let source = PALETTE.replace("picker.", "picker.shr.");
    for suffix in ["shr", "seed.json", "run.json"] {
        fs::copy(
            root.path().join(format!("picker.{suffix}")),
            root.path().join(format!("picker.shr.{suffix}")),
        )
        .unwrap();
    }
    let checked = check(&root, "palette.shr", &source).unwrap();
    assert_eq!(checked["browser"]["checkpoints"], 2);
    let missing = PALETTE
        .replace("from \"picker.shr\"", "from \"picker.shr.shr\"")
        .replace(" \"picker.shr\",", " \"picker.shr.shr\",");
    let err = check(&root, "palette.shr", &missing).unwrap_err();
    assert!(err.contains("List picker.shr.run.json"), "{err}");
}

#[test]
fn comparisons_reapply_both_paths_to_the_same_order_before_publication() {
    const APP: &str = r#"workspace Orders {
        table orders { id: Int, cents: Int }
        expose web, agent
        action pay(n: Int) needs orders.write {
            orders.update(1, cents: n)
        }
        screen "Pay" needs orders.read {
            let order = orders.get(1)
            metric "Cost" order.cents
            if order.cents == 0 {
                button "Start" -> pay(1)
                button "Start elsewhere" -> pay(2)
            } else if order.cents <= 2 {
                button "Retry" -> pay(96)
                button "Check" -> pay(48)
            }
        }
        example "Retry" { pay(1) pay(96) expect "Cost" == 96 }
        example "Check" { pay(1) pay(48) expect "Cost" == 48 }
    }"#;
    const SITE: &str = r#"workspace Receipt {
        screen "Compare" {
            section "order" { panel { heading "Order" label "Timeout" } }
            section "project" { panel { code raw "Fix the retry." } }
        }
        browser {
            sources "order.shr", "order.seed.json", "new.shr", "new.seed.json"
            compare "order" from "order.shr" {
                original "Retry" alternative "Check" metric "Cost"
                action "Check the receipt" explain "Retry charged twice."
                retest "new.shr" expect 48 action "Try the fix" explain "The retry checks first."
            }
            prompt "project" {
                task "Fix it" from panel include "order.shr"
                task "Inspect it" text "Read this sample." include "order.seed.json"
            }
        }
    }"#;
    let root = tempdir().unwrap();
    let put = |name: &str, source: &str| fs::write(root.path().join(name), source).unwrap();
    let seed = r#"{"orders":[{"id":1,"cents":0}]}"#;
    put("order.shr", APP);
    put("order.seed.json", seed);
    put("new.seed.json", seed);
    let fixed = APP
        .replace(
            "orders.update(1, cents: n)",
            "if n == 96 { orders.update(1, cents: 48) } else { orders.update(1, cents: n) }",
        )
        .replace("== 96 }", "== 48 }");
    put("new.shr", &fixed);
    let check_site = |s: &str| check(&root, "site.shr", s);
    check_site(SITE).unwrap();
    for (old, new, message) in [
        ("expect 48", "expect 49", "Retest expected Cost == 49"),
        ("metric \"Cost\"", "metric \"Missing\"", "Missing Missing"),
        ("code raw", "text", "Add a code block"),
        (
            "include \"order.shr\"",
            "include \"private.shr\"",
            "List private.shr",
        ),
        (
            "task \"Inspect it\"",
            "task \"Fix it\"",
            "Duplicate prompt label",
        ),
    ] {
        let error = check_site(&SITE.replace(old, new)).unwrap_err();
        assert!(error.contains(message), "{error}");
    }
    put("new.shr", APP);
    let error = check_site(SITE).unwrap_err();
    assert!(
        error.contains("Retest expected Cost == 48, got 96"),
        "{error}"
    );
    put("new.shr", &fixed);
    put("new.seed.json", r#"{"orders":[{"id":1,"cents":2}]}"#);
    let error = check_site(SITE).unwrap_err();
    assert!(error.contains("same seed"), "{error}");
    put("new.seed.json", seed);
    put(
        "order.shr",
        &APP.replace("pay(1) pay(48)", "pay(2) pay(48)"),
    );
    let error = check_site(SITE).unwrap_err();
    assert!(
        error.contains("differ only in their final choice"),
        "{error}"
    );
}

#[test]
fn instruments_check_each_demo_beat_and_require_agent_evidence() {
    const APP: &str = r#"workspace Notes {
        table notes { id: Int, block: Int }
        struct Note { block: Int, pitch: Int }
        expose web, agent
        action add(block: Int) needs notes.write {
            notes.insert(id: notes.count() + 1, block: block)
        }
        screen "Music" needs notes.read {
            metric "Notes" notes.count()
            for note in notes {
                if note.block == 111 {
                    evidence Note { block: note.block, pitch: 50 }
                } else {
                    evidence Note { block: note.block, pitch: 48 }
                }
            }
            if notes.count() < 2 {
                form "Play" -> add { field block "Block" }
            }
        }
        example "Song" { add(111) add(123) expect "Notes" == 2 }
    }"#;
    const SITE: &str = r#"workspace Keys {
        screen "Play" {
            section "intro" { image "/assets/poster.svg" alt "Keys" }
        }
        browser {
            assets "assets/poster.svg"
            sources "tune.shr"
            timeline "intro" voxels instrument "tune.shr" beats 2 demo "Song"
            sound
        }
    }"#;
    let root = tempdir().unwrap();
    fs::create_dir(root.path().join("assets")).unwrap();
    fs::write(
        root.path().join("assets/poster.svg"),
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"/>"#,
    )
    .unwrap();
    let put = |source: &str| fs::write(root.path().join("tune.shr"), source).unwrap();
    let check_site = |s: &str| check(&root, "site.shr", s);
    put(APP);
    check_site(SITE).unwrap();
    for (old, new, message) in [
        ("beats 2", "beats 1", "2 to 16 beats"),
        ("beats 2", "beats 17", "2 to 16 beats"),
        ("beats 2", "beats 3", "one form"),
        ("demo \"Song\"", "demo \"Lost\"", "Unknown example Lost"),
        ("sound", "", "Enable sound"),
    ] {
        let error = check_site(&SITE.replace(old, new)).unwrap_err();
        assert!(error.contains(message), "{error}");
    }
    for (old, new, message) in [
        ("pitch: 50", "pitch: 150", "MIDI pitch"),
        (
            "block: note.block, pitch: 50",
            "block: 1, pitch: 50",
            "chosen block",
        ),
        ("add(123)", "add(111)", "distinct blocks"),
        ("add(123)", "add(730)", "distinct blocks"),
        ("block", "input", "Int field named block"),
    ] {
        put(&APP.replace(old, new));
        let error = check_site(SITE).unwrap_err();
        assert!(error.contains(message), "{error}");
    }
}
