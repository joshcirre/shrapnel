use serde_json::{Value, json};
use shrapnel::{
    language::compile,
    playback::{Playback, Recording, Request},
    recovery::{Checkpoint, host},
    runtime::Call,
    store::Store,
};
use std::{
    io::Write,
    process::{Command, Stdio},
};

const SOURCE: &str = r#"workspace Incident {
  struct Note { note: Text }
  effect Model.pick() -> Note
  effect Tracker.lookup(key: Text) -> Note
  effect Model.report(evidence: Text) -> Note
  effect Review.keep(body: Text) -> Bool
  effect Draft.show(body: Text)
  provide {
    Model.pick: model "Pick a key.",
    Tracker.lookup: read "tracker.lookup/v1",
    Model.report: model "Summarize the observation.",
    Review.keep: approval,
    Draft.show: preview
  }
  expose cli
  workflow investigate() needs { Model.pick, Tracker.lookup, Model.report, Review.keep, Draft.show } {
    let key = await Model.pick()
    let fact = await Tracker.lookup(key.note)
    let report = await Model.report(fact.note)
    let keep = await Review.keep(report.note)
    if keep { emit Draft.show(body: report.note) }
  }
}
"#;

fn begin(path: &std::path::Path, source: &str) -> Store {
    let p = compile(source).unwrap();
    let (seed, grants) = (p.seed("{}").unwrap(), p.grants());
    let mut db = Store::create(path, p, seed, grants).unwrap();
    db.call(
        "main",
        Call {
            channel: "cli".into(),
            action: "investigate".into(),
            args: Default::default(),
        },
        None,
    )
    .unwrap();
    db
}

fn host(input: Value) -> anyhow::Result<Value> {
    serde_json::from_value::<host::Request>(input)?.execute()
}

fn answer(last: &Value, value: Value) -> Value {
    json!({"op":"resume", "checkpoint":last["checkpoint"],
        "digest":last["checkpoint"]["digest"], "request":last["wait"], "value":value })
}

#[test]
fn a_read_is_explicit_typed_and_cannot_be_answered_by_the_model_driver() {
    for bad in [
        "",
        "/a",
        "a//b",
        "../x",
        "https://some.site",
        " contains space",
        &"x".repeat(97),
    ] {
        assert!(compile(&SOURCE.replace("tracker.lookup/v1", bad)).is_err());
    }
    assert!(
        compile(&SOURCE.replace("lookup(key: Text) -> Note", "lookup(key: Text) -> Bool")).is_err()
    );
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("run.sqlite");
    let mut db = begin(&path, SOURCE);
    let key = json!({"note":"build-42"});
    let evidence = json!({"note":"2 of 3"});
    assert!(
        db.resume_bound(1, 1, Some("tracker.lookup/v1"), key.clone())
            .is_err()
    );
    let pending = db.resume(1, 1, key).unwrap();
    assert_eq!(pending["wait"]["args"]["key"], "build-42");
    assert_eq!(pending["wait"]["binding"], "tracker.lookup/v1");
    assert!(pending["wait"].get("instruction").is_none());
    assert!(db.resume(1, 2, evidence.clone()).is_err());
    assert!(
        db.resume_bound(1, 2, Some("tracker.lookup/v2"), evidence.clone())
            .is_err()
    );
    assert!(
        db.resume_bound(
            1,
            2,
            Some("tracker.lookup/v1"),
            json!({"note":"ok","raw":"secret"})
        )
        .is_err()
    );
    assert_eq!(db.replay_run(1).unwrap()["run"], pending);
    let cli = |args: &[&str], input: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_shrapnel"))
            .arg("--app")
            .arg(&path)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input.as_bytes()).ok();
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let stop = cli(
        &["drive", "1"],
        r#"{"id":1,"step":2,"value":{"note":"invented"}}"#,
    );
    assert_eq!(
        stop,
        json!({"id":1,"kind":"stop","status":"waiting","reason":"read"})
    );
    assert_eq!(db.replay_run(1).unwrap()["run"], pending);
    let report = cli(
        &[
            "resume",
            "1",
            "--step",
            "2",
            "--read",
            "tracker.lookup/v1",
            "-",
        ],
        &evidence.to_string(),
    );
    assert_eq!(report["wait"]["args"]["evidence"], "2 of 3");
    assert!(
        db.resume_bound(1, 2, Some("tracker.lookup/v1"), evidence)
            .is_err()
    );
}

#[test]
fn stateless_workers_and_sqlite_produce_identical_checkpoints_and_independent_reviews() {
    let tmp = tempfile::tempdir().unwrap();
    let mut db = begin(&tmp.path().join("example.sqlite"), SOURCE);
    let mut state =
        host(json!({"op":"start","source":SOURCE,"action":"investigate","args":{}})).unwrap();
    for (index, note) in ["build-42", "2 of 3", "Trace the delay"].iter().enumerate() {
        assert_eq!(state["checkpoint"], json!(db.save_run(1, None).unwrap()));
        let value = json!({"note":note});
        db.resume_bound(
            1,
            index + 1,
            state["wait"]["binding"].as_str(),
            value.clone(),
        )
        .unwrap();
        let input = answer(&state, value);
        let mut stale = input.clone();
        stale["request"]["step"] = json!(77);
        assert!(host(stale).is_err());
        let mut extra = input.clone();
        extra["request"]["approve"] = json!(true);
        assert!(host(extra).is_err());
        let mut forged = input.clone();
        forged["request"]["binding"] = json!("other/v1");
        assert!(host(forged).is_err());
        let mut corrupt = input.clone();
        corrupt["digest"] = json!("unexpected");
        assert!(host(corrupt).is_err());
        state = host(input).unwrap();
    }
    assert_eq!(state["wait"]["provider"], "approval");
    assert_eq!(state["checkpoint"], json!(db.save_run(1, None).unwrap()));
    assert!(host(answer(&state, Value::Bool(true))).is_err());
    let saved: Checkpoint = serde_json::from_value(state["checkpoint"].clone()).unwrap();
    let snapshot = saved.recover(Some(&saved.digest), Some(2)).unwrap();
    assert_eq!(snapshot.report["reused"], 2);
    let mut change = answer(&state, json!({"note":"Try a quiet worker"}));
    change["request"] = snapshot.report["wait"].clone();
    change["through"] = json!(2);
    let fork = host(change).unwrap();
    assert_ne!(fork["checkpoint"]["digest"], state["checkpoint"]["digest"]);
    assert_eq!(fork["wait"]["args"]["body"], "Try a quiet worker");
    assert_eq!(
        db.replay_run(1).unwrap()["run"]["wait"]["args"]["body"],
        "Trace the delay"
    );
    let view = saved.recover(None, None).unwrap().preview().unwrap();
    let recording: Recording = serde_json::from_value(
        json!({"call":view["call"],"answers":view["answers"],"wait":view["wait"]}),
    )
    .unwrap();
    let p = compile(SOURCE).unwrap();
    let (seed, grants) = (p.seed("{}").unwrap(), p.grants());
    let player = Playback::new(p, seed, grants, recording).unwrap();
    assert!(
        player
            .run(Request {
                through: Some(1),
                answer: Some(json!({"note":"forged read"})),
                ..Default::default()
            })
            .is_err()
    );
    assert!(
        player
            .compare_review(&compile(&SOURCE.replace("lookup/v1", "lookup/v2")).unwrap())
            .is_err()
    );
    assert!(
        player
            .compare_review(&compile(&SOURCE.replace("key.note)", r#""other")"#)).unwrap())
            .is_err()
    );
    db.resume(1, 4, json!(true)).unwrap();
    assert!(db.save_run(1, Some(4)).is_err());
    assert_eq!(json!(db.save_run(1, Some(3)).unwrap()), state["checkpoint"]);
}

#[test]
fn manual_replies_and_external_writes_are_outside_the_portable_host() {
    let manual = SOURCE.replace(r#"read "tracker.lookup/v1""#, "manual");
    let tmp = tempfile::tempdir().unwrap();
    let mut db = begin(&tmp.path().join("private.sqlite"), &manual);
    db.resume(1, 1, json!({"note":"build-42"})).unwrap();
    let saved = json!(db.save_run(1, None).unwrap());
    let pending = json!({"checkpoint":saved, "wait":db.runs(Some(1)).unwrap()["wait"]});
    assert!(host(answer(&pending, json!({"note":"private"}))).is_err());
    db.resume(1, 2, json!({"note":"private"})).unwrap();
    assert!(db.save_run(1, None).is_err());
    assert!(db.save_run(1, Some(2)).is_err());
    assert!(db.save_run(1, Some(1)).is_ok());
    let send = "workspace Draft { effect Mail.send() expose cli action send() needs Mail.send { emit Mail.send() } }";
    assert!(
        host(json!({"op":"start","source":send,"action":"send","args":{}}))
            .unwrap_err()
            .to_string()
            .contains("deliver")
    );
    let local = send.replace("expose cli", "provide { Mail.send: preview } expose cli");
    let done = host(json!({"op":"start","source":local,"action":"send","args":{}})).unwrap();
    assert_eq!(done["effects"][0]["preview"], true);
    assert_eq!(done["committed"], false);
}

#[test]
fn a_run_opens_after_its_last_write_was_cut_short() {
    let dir = tempfile::tempdir().unwrap();
    let (live, cut) = (
        dir.path().join("live.sqlite"),
        dir.path().join("cut.sqlite"),
    );
    drop(begin(&live, SOURCE));
    // Force an unfinished write out to the file, and keep both files as they are.
    let writer = rusqlite::Connection::open(&live).unwrap();
    writer
        .execute_batch(
            "PRAGMA cache_size=1; BEGIN IMMEDIATE; UPDATE runs SET data='{}';
             CREATE TABLE junk(x);
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<200)
             INSERT INTO junk SELECT randomblob(4000) FROM n;",
        )
        .unwrap();
    let journal = |path: &std::path::Path| path.with_extension("sqlite-journal");
    std::fs::copy(&live, &cut).unwrap();
    std::fs::copy(journal(&live), journal(&cut)).unwrap();
    drop(writer);
    let runs = |path: &std::path::Path| {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_frag"))
            .args(["--app", path.to_str().unwrap(), "runs", "1"])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(output.status.success(), "{said}");
        output.stdout
    };
    // The file alone is enough. Nobody has to find the program again.
    assert_eq!(runs(&cut), runs(&live));
    assert!(!journal(&cut).exists());

    let other = dir.path().join("notes.sqlite");
    std::fs::write(
        &other,
        "Not a database, but long enough to look like one. ".repeat(40),
    )
    .unwrap();
    let error = shrapnel::store::Store::source(&other).unwrap_err();
    assert!(format!("{error:#}").starts_with("Expected a Shrapnel SQLite workspace"));
}
