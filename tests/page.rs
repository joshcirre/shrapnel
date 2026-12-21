use std::{fs, process::Command};
use tempfile::TempDir;

fn build(dir: &TempDir, program: &str, args: &[&str]) -> std::process::Output {
    fs::write(dir.path().join("app.shr"), program).unwrap();
    Command::new(env!("CARGO_BIN_EXE_shrapnel"))
        .current_dir(dir.path())
        .args(["--app", "app.shr", "page", "--out", "public/index.html"])
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn https_links_are_explicit_and_never_expand_local_asset_syntax() {
    let dir = tempfile::tempdir().unwrap();
    let good = r#"workspace Links { screen "Links" { link "Code" external "https://github.com/joshcirre/shrapnel" } }"#;
    let output = build(&dir, good, &[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let html = fs::read_to_string(dir.path().join("public/index.html")).unwrap();
    assert!(html.contains(r#"href="https://github.com/joshcirre/shrapnel""#));
    assert!(shrapnel::language::compile(&good.replace("external", "to")).is_err());
    for url in [
        "http://github.com",
        "javascript:alert(1)",
        "https://u:p@github.com",
        "https://a..b",
        "https://x.test/a/../b",
        "https://x.test/%00",
        "https://x.test/?q=x",
        "https://x.test/a b",
        "https://x.test/a#foo",
        "//outside.test",
        "/local/",
    ] {
        assert!(
            shrapnel::language::compile(
                &good.replace("https://github.com/joshcirre/shrapnel", url)
            )
            .is_err(),
            "{url}"
        );
    }
}

#[test]
fn pages_export_only_the_web_projection_with_escaped_content() {
    let dir = tempfile::tempdir().unwrap();
    let program = r#"workspace Hello {
      table notes { id: Int, subject: Text, secret: Text }
      screen "A <demo> & preview" needs notes.read {
        let note = notes.get(1)
        nav { link note.subject to "/" }
        title note.subject
        image "/assets/icon.svg" alt note.subject
        audience agent { text note.secret }
        footer { caption "Goodbye" }
      }
    }"#;
    fs::write(
        dir.path().join("app.seed.json"),
        r#"{"notes":[{"id":1,"subject":"\"><script> ' & ","secret":"private sentinel"}]}"#,
    )
    .unwrap();
    let output = build(
        &dir,
        program,
        &[
            "--stylesheet",
            "/style.css",
            "--icon",
            "/favicon.svg",
            "--description",
            "\"<intro>",
        ],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let html = fs::read_to_string(dir.path().join("public/index.html")).unwrap();
    for marker in [
        "<title>A &lt;demo&gt; &amp; preview</title>",
        "content=\"&quot;&lt;intro&gt;\"",
        "href=\"/style.css\"",
        "href=\"/favicon.svg\"",
        "alt=\"&quot;&gt;&lt;script&gt; &#39; &amp; \"",
        "<nav",
        "<footer",
    ] {
        assert!(html.contains(marker), "{marker}");
    }
    for marker in [
        "<script",
        "private sentinel",
        "notes.read",
        "workspace Hello",
        "secret",
    ] {
        assert!(!html.contains(marker), "{marker}");
    }
}

#[test]
fn a_finite_tree_keeps_parent_links_and_checks_the_declared_outcomes() {
    let dir = tempfile::tempdir().unwrap();
    let program = r#"workspace Tree {
      table state { id: Int, n: Int }
      expose web
      action add(by: Int) needs state.write {
        let row = state.get(1)
        state.update(1, n: row.n + by)
      }
      screen "Choices" needs state.read {
        let row = state.get(1)
        metric "Total" row.n
        if row.n < 2 {
          row {
            button "One" detail "1 & done" -> add(1)
            button "Two" -> add(2)
          }
        }
      }
      example "Count" { add(1) add(2) expect "Total" == 3 }
    }"#;
    fs::write(
        dir.path().join("app.seed.json"),
        r#"{"state":[{"id":1,"n":0}]}"#,
    )
    .unwrap();
    let result = build(&dir, program, &[]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["examples"], 1);
    assert_eq!(report["checkpoints"], 5);
    let html = fs::read_to_string(dir.path().join("public/index.html")).unwrap();
    assert!(html.contains("1 &amp; done"));
    assert!(html.contains("<strong>3</strong>"));
    assert_eq!(html.matches("class=\"rewind\" href=\"#step-1\"").count(), 2);
    assert_eq!(html.matches("class=\"rewind\" href=\"#step-0\"").count(), 2);
    assert!(html.rfind("id=\"step-0\"").unwrap() > html.rfind("id=\"step-4\"").unwrap());
    let broken = build(&dir, &program.replace("== 3", "== 9"), &[]);
    assert!(!broken.status.success());
    assert_eq!(
        fs::read_to_string(dir.path().join("public/index.html")).unwrap(),
        html
    );
}

#[test]
fn invalid_paths_forms_and_unbounded_trees_do_not_produce_files() {
    let dir = tempfile::tempdir().unwrap();
    let app = r#"workspace Demo { screen "Demo" { link "Go" to "/safe" } }"#;
    for path in [
        "https://example.com",
        "//host",
        "/../secret",
        "/%2e",
        "/a/./b",
        "/x#y",
        "/x/#",
        "/x/#step-2",
        "/x/#bad#name",
        "/x/#../file",
        "/x//y/#page",
        "//host/#section",
        "https://example.com/#section",
        "javascript:run",
        "data:foo",
        "/\"bad",
    ] {
        assert!(
            !build(&dir, &app.replace("/safe", path), &[])
                .status
                .success(),
            "{path}"
        );
        assert!(
            !build(&dir, app, &["--icon", path]).status.success(),
            "{path}"
        );
    }
    for (body, expected) in [
        (
            "form \"Enter\" -> choose { field n \"Number\" }",
            "do not support form",
        ),
        ("button \"Repeat\" -> choose(1)", "at most 64 checkpoints"),
        ("text \"{today()}\"", "can't show the date"),
    ] {
        let program = format!(
            "workspace Loop {{ expose web action choose(n: Int) {{ require n > 0 else \"positive\" }} screen \"Demo\" {{ {body} }} }}"
        );
        let output = build(&dir, &program, &[]);
        assert!(!output.status.success());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains(expected), "{error}");
    }
    assert!(!dir.path().join("public/index.html").exists());
}

#[test]
fn site_sections_support_local_links_and_literal_code_without_authorizing_remote_scripts() {
    let dir = tempfile::tempdir().unwrap();
    let program = r##"workspace Guide {
      screen "Guide" {
        nav { link "Example" to "#example" }
        section "example" { code raw "fn how() { <never html> }" }
      }
    }"##;
    let output = build(&dir, program, &["--module", "/assets/demo.js"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let html = fs::read_to_string(dir.path().join("public/index.html")).unwrap();
    assert!(html.contains(r##"href="#example""##));
    assert!(html.contains(r#"id="example" tabindex="-1""#));
    assert!(html.contains("fn how() { &lt;never html&gt; }"));
    assert!(html.contains(r#"<script type="module" src="/assets/demo.js"></script>"#));
    assert!(
        !build(&dir, program, &["--module", "//example.com/track.js"])
            .status
            .success()
    );
    for source in [
        program.replace("#example", "#typo"),
        program.replace("example", "step-1"),
        program.replace("example", "<form>"),
        program.replace("nav {", r#"section "example" { } nav {"#),
        program.replace("code raw", "code"),
    ] {
        assert!(!build(&dir, &source, &[]).status.success());
    }
}

#[test]
fn source_links_name_a_single_program_on_another_page() {
    use shrapnel::language::site_link;
    let path = "/lab/#edit/a-small_example2.shr";
    assert_eq!(site_link(path).unwrap(), path);
    for bad in [
        "#edit/a.shr",
        "/lab/#edit/../a.shr",
        "/lab/#edit//a.shr",
        "/lab/#edit/a.json",
        "/lab/#edit/.shr",
        "/lab/#edit/a%2fb.shr",
        "/lab/#edit/a.shr?x",
        "/lab/#edit/a.shr#run",
        "/lab/#read/a.shr",
        "//external/#edit/a.shr",
    ] {
        assert!(site_link(bad).is_err(), "{bad}");
    }
}

#[test]
fn page_links_stay_on_the_selected_branch_and_each_target_is_checked() {
    let dir = tempfile::tempdir().unwrap();
    let program = r##"workspace Example {
      table visits { id: Int, n: Int }
      expose web
      action go() needs visits.write { visits.update(1, n: 1) }
      screen "Two steps" needs visits.read {
        let visit = visits.get(1)
        link "Details" to "#details"
        link "All examples" to "/example/#details"
        if visit.n == 0 { button "Continue" -> go() }
        section "details" { metric "Visits" visit.n }
      }
    }"##;
    fs::write(
        dir.path().join("app.seed.json"),
        r#"{"visits":[{"id":1,"n":0}]}"#,
    )
    .unwrap();
    let result = build(&dir, program, &[]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let file = dir.path().join("public/index.html");
    let html = fs::read_to_string(&file).unwrap();
    assert_eq!(html.matches("href=\"/example/#details\"").count(), 2);
    for name in ["details", "step-1--details"] {
        assert_eq!(html.matches(&format!("id=\"{name}\"")).count(), 1);
        assert_eq!(html.matches(&format!("href=\"#{name}\"")).count(), 1);
    }
    let broken = program.replace(
        r#"section "details" { metric "Visits" visit.n }"#,
        r#"if visit.n == 0 { section "details" { metric "Visits" visit.n } }"#,
    );
    let result = build(&dir, &broken, &[]);
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stderr)
            .contains("No section named details at checkpoint 1")
    );
    assert_eq!(fs::read_to_string(file).unwrap(), html);
}

#[test]
fn a_page_asks_first_and_shows_amounts_and_tones() {
    let dir = tempfile::tempdir().unwrap();
    let program = r#"app Shelf

table books { id: Int, name: Text, cents: Int }

pub(web) spark remove(id: Int):
    needs books.write
    books.delete(id)

page "Shelf":
    needs books.read
    title "Shelf"
    metric "Worth" books.sum(cents) decimals 2
    for book in books:
        details "About {book.name}":
            text "{book.name} & more"
        button "Delete" confirm "Delete <{book.name}>?" tone danger -> remove(book.id)
"#;
    fs::write(
        dir.path().join("app.seed.json"),
        r#"{"books":[{"id":1,"name":"Dune","cents":123456}]}"#,
    )
    .unwrap();
    let out = build(&dir, program, &[]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let html = fs::read_to_string(dir.path().join("public/index.html")).unwrap();
    for part in [
        "<span>Worth</span><strong>1,234.56</strong>",
        r#"<details class="details" data-tone="normal"><summary>About Dune</summary>"#,
        "Dune &amp; more",
        r##"<details class="ask" data-tone="danger"><summary>Delete</summary><p>Delete &lt;Dune&gt;?</p><a class="button" data-tone="danger" href="#step-1"><strong>Delete</strong></a></details>"##,
        "<strong>0.00</strong>",
    ] {
        assert!(html.contains(part), "{part}\n{html}");
    }
    for block in ["tabs:\n        tab \"All\":", "search \"Find\":"] {
        let page = program.replace(
            "    title \"Shelf\"\n",
            &format!("    {block}\n            text \"A book\"\n"),
        );
        let out = build(&dir, &page, &[]);
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success());
        assert!(said.contains("nothing runs in them"), "{said}");
    }
}
