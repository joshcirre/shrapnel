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
