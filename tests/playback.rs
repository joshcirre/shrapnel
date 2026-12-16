use serde_json::{Value, json};
use shrapnel::{
    language::compile,
    playback::{Playback, Request},
};

const PROGRAM: &str = r#"workspace Example {
    struct Team { name: Text }
    effect Model.route(request: Text) -> Team
    effect Review.approve(name: Text) -> Bool
    effect Chat.post(name: Text)
    provide { Model.route: model "Pick a team", Review.approve: approval, Chat.post: preview }
    expose cli
    workflow route() needs { Model.route, Review.approve, Chat.post } {
        let owner = await Model.route("Trace 42")
        let approved = await Review.approve(owner.name)
        if approved { emit Chat.post(owner.name) }
    }
}"#;

fn load(program: &str, recording: Value) -> anyhow::Result<Playback> {
    let app = compile(program)?;
    let state = app.seed("{}")?;
    let grants = app.grants();
    Playback::new(app, state, grants, serde_json::from_value(recording)?)
}
fn recording() -> Value {
    let app = compile(PROGRAM).unwrap();
    let state = app.seed("{}").unwrap();
    let call = shrapnel::runtime::Call {
        channel: "cli".into(),
        action: "route".into(),
        args: Default::default(),
    };
    let run = |answers: &[_]| {
        app.execute(&state, 2, call.clone(), &app.grants(), answers)
            .unwrap()
    };
    let answers = [shrapnel::runtime::Answer {
        request: run(&[]).wait.unwrap(),
        value: json!({"name":"Identity"}),
    }];
    let wait = run(&answers).wait.unwrap();
    json!({"call":call,"answers":answers,"wait":wait})
}

#[test]
fn a_fork_needs_its_own_review_and_preserves_the_recording() {
    let playback = load(PROGRAM, recording()).unwrap();
    let first = playback.run(Request::default()).unwrap();
    assert_eq!(first["reused"], 1);
    assert_eq!(first["wait"]["args"]["name"], "Identity");
    let fork = |review: Value| {
        playback.run(
            serde_json::from_value(json!({
                "through":0, "answer":{"name":"Checkout"}, "approval":review
            }))
            .unwrap(),
        )
    };
    let branch = fork(Value::Null).unwrap();
    assert_eq!(branch["wait"]["args"]["name"], "Checkout");
    assert_eq!(branch["effects"], json!([]));
    assert_eq!(branch["reused"], 0);
    assert!(fork(first["wait"].clone()).is_err());
    let accepted = fork(branch["wait"].clone()).unwrap();
    assert_eq!(
        accepted["effects"],
        json!([{"effect":"Chat.post","args":{"name":"Checkout"},"preview":true}])
    );
    assert_eq!(playback.run(Request::default()).unwrap(), first);
    for input in [
        json!({"through":2}),
        json!({"through":0,"answer":{"name":false}}),
        json!({"answer":true}),
    ] {
        assert!(
            playback
                .run(serde_json::from_value(input).unwrap())
                .is_err()
        );
    }
}

#[test]
fn comparing_code_keeps_the_original_model_requests_and_never_approves() {
    let original = recording();
    let playback = load(PROGRAM, original.clone()).unwrap();
    let compare = |source: &str| playback.compare_review(&compile(source).unwrap());
    let changed = PROGRAM.replace("approve(owner.name)", r#"approve("Checkout")"#);
    let diff = compare(&changed).unwrap();
    assert_eq!(diff["matches"], false);
    assert_eq!(diff["reused"], 1);
    assert_eq!(diff["original"], original["wait"]);
    assert_eq!(diff["wait"]["args"]["name"], "Checkout");
    assert!(
        playback
            .run(serde_json::from_value(json!({"approval":diff["wait"]})).unwrap())
            .is_err()
    );
    for invalid in [
        PROGRAM.replace("Trace 42", "Trace 13"),
        PROGRAM.replace("Pick a team", "Ask a different question"),
        PROGRAM.replace(
            "let approved =",
            "emit Chat.post(owner.name) let approved =",
        ),
        PROGRAM.replace(
            "let approved = await Review.approve(owner.name)",
            "let approved = false",
        ),
        PROGRAM.replace("struct Team", "table users { id: Int } struct Team"),
    ] {
        assert!(compare(&invalid).is_err(), "{invalid}");
    }
    let fixed = compare(PROGRAM).unwrap();
    assert_eq!(fixed["matches"], true);
    assert_eq!(fixed["wait"], original["wait"]);
    assert_eq!(
        playback.run(Request::default()).unwrap()["wait"],
        original["wait"]
    );
}

#[test]
fn mismatched_evidence_and_stored_approvals_do_not_travel() {
    for changed in [
        PROGRAM.replace("Trace 42", "Trace 13"),
        PROGRAM.replace("Pick a team", "Route an incident"),
        PROGRAM.replace("approve(owner.name)", r#"approve("New destination")"#),
    ] {
        assert!(load(&changed, recording()).is_err());
    }
    let mut bad = recording();
    bad["answers"][0]["request"]["provider"] = json!("approval");
    assert!(load(PROGRAM, bad).is_err());
    let mut bad = recording();
    bad["wait"]["args"]["name"] = json!("Other");
    assert!(load(PROGRAM, bad).is_err());
}

#[test]
fn the_cli_plays_a_file_without_opening_a_store_or_calling_a_provider() {
    use std::{fs, process::Command};
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("example.shr"), PROGRAM).unwrap();
    let data = serde_json::to_vec(&recording()).unwrap();
    fs::write(dir.path().join("run.json"), data).unwrap();
    let cli = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_shrapnel"))
            .current_dir(dir.path())
            .args(["--app", "example.shr"])
            .args(args)
            .output()
            .unwrap()
    };
    let result = cli(&[
        "playback",
        "run.json",
        "--through",
        "0",
        "--answer",
        r#"{"name":"Checkout"}"#,
    ]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let branch: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(branch["wait"]["args"]["name"], "Checkout");
    assert_eq!(branch["reused"], 0);
    assert_eq!(branch["replaced"], true);
    assert!(
        !cli(&["playback", "run.json", "--answer", "true"])
            .status
            .success()
    );
    assert!(
        !cli(&["--db", "scratch.sqlite", "playback", "run.json"])
            .status
            .success()
    );
    assert!(
        !cli(&["--allow", "Model.route", "playback", "run.json"])
            .status
            .success()
    );
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    fs::write(
        dir.path().join("candidate.shr"),
        PROGRAM.replace("approve(owner.name)", r#"approve("Checkout")"#),
    )
    .unwrap();
    let result = cli(&["playback", "run.json", "--compare", "candidate.shr"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let draft: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(draft["matches"], false);
    assert_eq!(draft["original"]["args"]["name"], "Identity");
    assert_eq!(draft["wait"]["args"]["name"], "Checkout");
    assert!(
        !cli(&[
            "playback",
            "run.json",
            "--compare",
            "candidate.shr",
            "--through",
            "0"
        ])
        .status
        .success()
    );
}

#[test]
fn preview_is_required_even_after_the_current_draft_is_approved() {
    let live = PROGRAM.replace(", Chat.post: preview", "");
    let data = recording();
    let player = load(&live, data.clone()).unwrap();
    let request = serde_json::from_value(json!({"approval":data["wait"]})).unwrap();
    let error = player.run(request).unwrap_err().to_string();
    assert!(error.contains("preview effects only"), "{error}");
}
