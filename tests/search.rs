use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn git(root: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(root)
        .env_clear()
        .env("HOME", root)
        .env("PATH", "/usr/bin:/bin")
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgSign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn fixture(root: &Path) -> String {
    let repo = root.join("repo");
    fs::create_dir_all(repo.join("src")).unwrap();
    git(&repo, &["init", "-q"]);
    fs::write(
        repo.join("src/lib.rs"),
        "fn handle() { target(); target(); } // PRIVATE_SNIPPET\r\nfn target() {}\n",
    )
    .unwrap();
    fs::write(repo.join("src/space here.rs"), "fn last() { target(); }").unwrap();
    fs::write(repo.join("src/binary.rs"), b"target(\0").unwrap();
    fs::write(repo.join("src/.hidden.rs"), "target(").unwrap();
    fs::write(repo.join("unrelated.txt"), "target(").unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        "This manifest must never be loaded",
    )
    .unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("lib.rs", repo.join("src/link.rs")).unwrap();
    git(&repo, &["add", "-f", "."]);
    git(&repo, &["commit", "-qm", "Pinned sources"]);
    fs::write(repo.join("src/lib.rs"), "uncommitted replacement").unwrap();
    fs::write(repo.join("src/new.rs"), "target(").unwrap();
    git(&repo, &["rev-parse", "HEAD"])
}

fn cli(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_shrapnel"))
        .current_dir(root)
        .env("BLAZE_TOKEN", "FAKE_PRIVATE_TOKEN")
        .env("BLAZE_CODE_DB_URL", "https://unreachable.invalid")
        .env("GIT_DIR", "missing")
        .args(args)
        .output()
        .unwrap()
}

fn json(root: &Path, args: &[&str]) -> Value {
    let out = cli(root, args);
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(!text.contains("PRIVATE_SNIPPET") && !text.contains("FAKE_PRIVATE_TOKEN"));
    serde_json::from_str(&text).unwrap()
}

#[test]
fn a_search_reads_the_pinned_tree_and_recovery_needs_no_repository() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let rev = fixture(root);
    let args = [
        "search",
        "--root",
        "repo",
        "target(",
        "src",
        "--json",
        "--save",
        "review.shrun",
    ];
    let run = json(root, &args);
    assert_eq!(run["verified"], true);
    assert_eq!(run["committed"], false);
    assert_eq!(run["reused"], 1);
    assert_eq!(run["wait"]["provider"], "approval");
    let result = &run["wait"]["args"]["reports"][0];
    assert_eq!(result["revision"], rev);
    assert_eq!(result["limited"], false);
    assert_eq!(
        result["hits"],
        json!([
            {"path":"src/lib.rs","line":1,"enclosing":""},
            {"path":"src/lib.rs","line":2,"enclosing":""},
            {"path":"src/space here.rs","line":1,"enclosing":""},
        ])
    );
    let alias = json(
        root,
        &["search", "--root", "repo", "target(", "./src/", "--json"],
    );
    assert_eq!(alias["digest"], run["digest"]);
    let path = root.join("review.shrun");
    let saved = fs::read(&path).unwrap();
    assert!(!cli(root, &args).status.success());
    assert_eq!(fs::read(&path).unwrap(), saved);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(path).unwrap().permissions().mode() & 0o077, 0);
    }
    let limited = json(
        root,
        &[
            "search", "target(", "--root", "repo", "--ext", "rs", "--limit", "1", "--json",
        ],
    );
    let first = &limited["wait"]["args"]["reports"][0];
    assert_eq!(first["hits"].as_array().unwrap().len(), 1);
    assert_eq!(first["limited"], true);
    let no_hits = json(root, &["search", "empty", "--root", "repo", "--json"]);
    assert_eq!(no_hits["wait"]["args"]["reports"][0]["hits"], json!([]));
    let repo = root.join("repo");
    git(&repo, &["add", "src/lib.rs"]);
    git(&repo, &["commit", "-qm", "Newer checkout"]);
    let prior = json(
        root,
        &[
            "search", "target(", "src", "--root", "repo", "--json", "--rev", &rev,
        ],
    );
    assert_eq!(prior["digest"], run["digest"]);
    fs::remove_dir_all(repo).unwrap();
    let digest = run["digest"].as_str().unwrap();
    let restore = json(
        root,
        &[
            "recover",
            "review.shrun",
            "--preview",
            "--expect-digest",
            digest,
        ],
    );
    assert_eq!(restore["wait"], run["wait"]);
    assert_eq!(
        restore["answers"][0]["request"]["binding"],
        "repo.search/v1"
    );
    assert_eq!(
        json(root, &["recover", "review.shrun", "--through", "0"])["wait"]["effect"],
        "Repo.search"
    );
    assert!(
        !cli(
            root,
            &[
                "recover",
                "review.shrun",
                "--expect-digest",
                &"0".repeat(64)
            ]
        )
        .status
        .success()
    );
}

#[test]
fn invalid_scopes_cannot_search_the_parent_repository_or_run_a_query_expression() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fixture(root);
    for extra in [
        &["target", "../repo"][..],
        &["target", "src/.hidden.rs"],
        &["target", "/src"],
        &["target", "src/link.rs"],
        &["target", "--rev", "HEAD~1"],
        &["target", "--limit", "0"],
        &["target\nsecond"],
        &["name) | deps(", "--blaze", "unused"],
        &["name", "--blaze", "unused", "--ext", "js"],
        &["name", "--app", "untrusted.shr"],
    ] {
        let args = [
            &["search", "--root", "repo", "--save", "unexpected.shrun"][..],
            extra,
        ]
        .concat();
        assert!(!cli(root, &args).status.success(), "{args:?}");
    }
    assert!(
        !cli(root, &["search", "target", "--root", "repo/src"])
            .status
            .success()
    );
    assert!(!root.join("unexpected.shrun").exists());
}

#[cfg(unix)]
fn script(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    fs::write(path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

#[cfg(unix)]
const LOCAL_BLAZE: &str = r#"
case "$*" in
  --version) echo 'blaze 0.2-dev (src-76d71ac1, nightly-2026-10-27)'; exit ;;
  "query --help") echo 'composable workspace query callers(F) --limit <N>'; exit ;;
esac
"#;

#[cfg(unix)]
#[test]
fn each_optional_reader_sees_only_its_scoped_copy_and_replay_uses_neither() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fixture(root);
    let scoped = r#"
test -z "${BLAZE_TOKEN-}${BLAZE_CODE_DB_URL-}${GIT_DIR-}"
test ! -e .git && test ! -e src/link.rs && test ! -e src/.hidden.rs
test ! -e unrelated.txt && test ! -e src/new.rs
grep -q PRIVATE_SNIPPET src/lib.rs
"#;
    script(&root.join("bgrep"),&[r#"
if [ "$1" = --version ]; then echo 'bgrep 0.1.7'; exit; fi
test "$*" = '--no-config --no-ignore -F --sort path --json -e target( -- .'
"#,scoped,r#"
test ! -e Cargo.toml
printf '%s\n' '{"type":"match","data":{"path":{"text":"./src/lib.rs"},"line_number":1,"lines":{"text":"PRIVATE_SNIPPET"}}}' '{"type":"summary","data":{"stats":{"matched_lines":1}}}'
echo changed >src/lib.rs
"#].concat());
    script(&root.join("blaze"),&[LOCAL_BLAZE,scoped,r#"
test "$*" = 'query callers(target) --json --limit 1'
grep -q inspection Cargo.toml
echo '{"kind":"callers","total":2,"shown":1,"results":[{"path":"src/lib.rs","line":1,"enclosing":"handle","snippet":"PRIVATE_SNIPPET"}]}'
"#].concat());
    let run = json(
        root,
        &[
            "search",
            "--root",
            "repo",
            "target(",
            "--limit",
            "1",
            "--bgrep",
            "bgrep",
            "--blaze",
            "blaze",
            "--json",
            "--save",
            "both.shrun",
        ],
    );
    assert_eq!(run["wait"]["args"]["reports"][1]["limited"], true);
    assert_eq!(
        run["wait"]["args"]["reports"][1]["hits"][0]["enclosing"],
        "handle"
    );
    fs::remove_file(root.join("bgrep")).unwrap();
    fs::remove_file(root.join("blaze")).unwrap();
    fs::remove_dir_all(root.join("repo")).unwrap();
    for (cut, effect) in ["Repo.search", "Rust.references", "Review.inspect"]
        .into_iter()
        .enumerate()
    {
        let recovered = json(
            root,
            &[
                "recover",
                "both.shrun",
                "--through",
                &cut.to_string(),
                "--preview",
            ],
        );
        assert_eq!(recovered["wait"]["effect"], effect);
        assert_eq!(recovered["reused"], cut);
        assert_eq!(recovered["committed"], false);
        if cut == 2 {
            assert_eq!(recovered["wait"], run["wait"]);
            assert_eq!(
                recovered["answers"][1]["request"]["binding"],
                "rust.references/v1"
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn remote_blaze_incomplete_results_and_bogus_locations_fail_closed() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fixture(root);
    let reader = root.join("reader");
    let reject = |flag: &str, reason: &str| {
        let result = cli(
            root,
            &[
                "search",
                "target",
                "--root",
                "repo",
                flag,
                "reader",
                "--save",
                "invalid.shrun",
            ],
        );
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(reason),
            "{result:?}"
        );
        assert!(!root.join("invalid.shrun").exists());
    };
    script(&reader, "echo 'blaze new-remote-version'");
    reject("--blaze", "local workspace reader");
    script(
        &reader,
        &LOCAL_BLAZE.replace("composable workspace query", "remote Code DB"),
    );
    reject("--blaze", "Unsupported Blaze");
    script(&reader, &[LOCAL_BLAZE,r#"
echo '{"kind":"callers","total":1,"shown":1,"results":[{"path":"../src/lib.rs","line":1,"enclosing":"handle"}]}'
"#].concat());
    reject("--blaze", "outside the snapshot");
    let bgrep = r#"if [ "$1" = --version ]; then echo 'bgrep 0.1.7'; exit; fi
"#;
    script(
        &reader,
        &[
            bgrep,
            r#"
echo '{"type":"match","data":{"path":{"text":"./src/lib.rs"},"line_number":5000}}'
echo '{"type":"summary","data":{"stats":{"matched_lines":1}}}'
"#,
        ]
        .concat(),
    );
    reject("--bgrep", "invalid file location");
    script(&reader, &[bgrep, "exit 1"].concat());
    reject("--bgrep", "Incomplete bgrep");
    script(
        &reader,
        &[bgrep, "echo PRIVATE_SNIPPET >&2; exit 2"].concat(),
    );
    reject("--bgrep", "status 2");
    script(
        &reader,
        &[
            bgrep,
            r#"
echo '{"type":"summary","data":{"stats":{"matched_lines":0}}}'
exit 1
"#,
        ]
        .concat(),
    );
    let empty = json(
        root,
        &[
            "search", "nothing", "--root", "repo", "--bgrep", "reader", "--json",
        ],
    );
    assert_eq!(empty["wait"]["args"]["reports"][0]["hits"], json!([]));
}
