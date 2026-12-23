use serde_json::Value;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn run(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_shrapnel"))
        .current_dir(cwd)
        .args(args)
        .env_remove("SHRAPNEL_MEMBERS")
        .output()
        .unwrap()
}
fn invoke(cwd: &Path, args: &[&str]) -> Value {
    let result = run(cwd, args);
    assert!(
        result.status.success(),
        "{} {}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    serde_json::from_slice(&result.stdout).unwrap()
}

#[test]
fn a_starter_has_no_repository_dependencies_and_never_overwrites_an_existing_path() {
    let root = tempfile::tempdir().unwrap();
    let repo = root.path();
    let result = invoke(repo, &["new", "customer-inbox"]);
    assert_eq!(result["workspace"], "CustomerInbox");
    let cwd = repo.join("customer-inbox");
    let report = invoke(&cwd, &["test", "--json"]);
    assert_eq!(report["failed"], 0);
    assert_eq!(report["passed"], 3);
    assert_eq!(report["files"], 1);
    assert!(!cwd.join(".shrapnel").exists());
    assert_eq!(invoke(&cwd, &["check"])["workspace"], "CustomerInbox");
    assert_eq!(
        invoke(&cwd, &["trial", "--list"])["scenarios"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let agent = invoke(
        &cwd,
        &[
            "play",
            "--agent",
            "--brief",
            r#"1={"team":"Payments","urgent":false}"#,
            r#"1={"team":"Identity","urgent":true}"#,
        ],
    );
    assert_eq!(agent["metrics"]["Assigned"], 2);
    assert_eq!(agent["run"]["steps"][0]["args"]["id"], 42);
    assert_eq!(agent["run"]["steps"][1]["args"]["id"], 43);
    fs::write(cwd.join("app.shr"), "local changes").unwrap();
    assert!(!run(repo, &["new", "customer-inbox"]).status.success());
    assert_eq!(
        fs::read_to_string(cwd.join("app.shr")).unwrap(),
        "local changes"
    );
    assert!(!run(repo, &["new", "."]).status.success());
    assert_eq!(
        invoke(repo, &["new", "42 work items"])["workspace"],
        "App42WorkItems"
    );
}

#[test]
fn membership_files_are_private_and_never_printed_or_replaced() {
    let root = tempfile::tempdir().unwrap();
    let cwd = root.path();
    let result = invoke(cwd, &["keys"]);
    let file = cwd.join(".shrapnel/members.json");
    let members = fs::read_to_string(&file).unwrap();
    let keys = serde_json::from_str::<Vec<Value>>(&members).unwrap();
    assert_eq!(keys.len(), 3);
    let access = shrapnel::room::Access::keyed(&members).unwrap();
    for row in keys {
        assert!(row.get("can_export").is_none());
        let key = row["key"].as_str().unwrap();
        assert!((32..=64).contains(&key.len()));
        assert!(!result.to_string().contains(key));
        let actor = access.authenticate(&format!("Bearer {key}")).unwrap();
        assert_eq!(actor.id, row["id"]);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    assert!(!run(cwd, &["keys"]).status.success());
    assert_eq!(fs::read_to_string(file).unwrap(), members);
    invoke(cwd, &["keys", "--with-export", "--out", "owner.json"]);
    let list: Vec<Value> =
        serde_json::from_slice(&fs::read(cwd.join("owner.json")).unwrap()).unwrap();
    assert_eq!(list[0]["id"], "Lead");
    assert_eq!(list[0]["can_export"], true);
    assert!(list[1..].iter().all(|m| m.get("can_export").is_none()));
}
