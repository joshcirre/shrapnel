use serde_json::{Value, json};
use shrapnel::{
    language::compile,
    room::{Access, Actor, Image, Journal, Reply, Request, Role, parse_request, storage::Database},
};
use std::{
    path::Path,
    sync::{Arc, Barrier},
    thread,
};

const LIVE: &str = include_str!("fixtures/fire-drill/live.shr");
const SEED: &str = include_str!("fixtures/fire-drill/live.seed.json");

fn image() -> Image {
    Image {
        source: LIVE.into(),
        seed: SEED.into(),
        grants: compile(LIVE).unwrap().grants(),
        tenant: None,
        drill_seed: None,
    }
}
fn actor(id: &str, role: Role) -> Actor {
    Actor {
        id: id.into(),
        role,
    }
}
fn reviewer() -> Actor {
    actor("Lead", Role::Reviewer)
}
fn agent() -> Actor {
    actor("Junior", Role::Agent)
}
fn request(data: Value) -> Request {
    parse_request(&serde_json::to_vec(&data).unwrap()).unwrap()
}
fn change(at: usize, action: Value) -> Value {
    json!({"op":"change","room":"main","at":at,"id":format!("turn-{at}"),"action":action})
}
fn notify(at: usize, customers: usize) -> Value {
    change(
        at,
        json!({"kind":"choose","choice":"notify","fields":{"message":"Investigating.","minutes":10,"customers":customers}}),
    )
}
fn approve(at: usize, proposal: usize) -> Value {
    let mut request = change(at, json!({"kind":"approve","proposal":proposal}));
    request["id"] = json!(format!("review-{at}-{proposal}"));
    request
}
fn open(path: &Path) -> Database {
    Database::open(path, image()).unwrap()
}
fn send(db: &mut Database, actor: &Actor, body: Value, expected: u16) -> Value {
    let Reply { status, body } = db.dispatch(actor, request(body)).unwrap();
    assert_eq!(status, expected, "{body}");
    body
}
fn look(db: &mut Database) -> Value {
    send(db, &reviewer(), json!({"op":"view"}), 200)
}

#[test]
fn serialized_commands_enforce_identity_and_only_expose_offered_choices() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = open(&dir.path().join("test.sqlite"));
    let lead = look(&mut db);
    assert_eq!(lead["revision"], 0);
    assert_eq!(lead["choices"][0]["action"], "late_batch");
    assert!(!lead.to_string().contains("Request approval"));
    let observation = send(&mut db, &agent(), json!({"op":"view","brief":true}), 200);
    assert_eq!(observation["choices"][0]["action"], "notify");
    assert_eq!(observation["choices"][0]["fields"][0]["default"], 2);
    // Every time they look, they read what the page says.
    for _ in 0..2 {
        let observation = send(&mut db, &agent(), json!({"op":"view","brief":true}), 200);
        let evidence = observation["evidence"].to_string();
        assert!(evidence.contains("Synthetic monitor"), "{evidence}");
        look(&mut db);
    }
    assert!(observation.get("elements").is_none());
    assert!(observation.get("state").is_none());
    assert!(!observation.to_string().contains("late_batch"));
    for data in [
        json!({"op":"view","role":"reviewer"}),
        json!({"op":"change","actor":"Lead","id":"new","at":0,"room":"main","action":{"kind":"approve","proposal":1}}),
        json!({"op":"change","id":"new","at":0,"room":"main","action":{"kind":"approve","proposal":1,"role":"reviewer"}}),
    ] {
        assert_eq!(
            parse_request(&serde_json::to_vec(&data).unwrap())
                .unwrap_err()
                .status,
            400
        );
    }
    let observer = actor("Riley", Role::Observer);
    assert_eq!(
        send(&mut db, &observer, json!({"op":"view"}), 200)["choices"],
        json!([])
    );
    send(&mut db, &observer, notify(0, 2), 403);
    send(&mut db, &reviewer(), notify(0, 2), 422);
    send(&mut db, &agent(), notify(0, 3), 422);
    send(&mut db, &agent(), notify(0, 2), 200);
    send(&mut db, &agent(), approve(1, 1), 403);
    let pending = look(&mut db);
    assert_eq!(pending["metrics"]["Updates sent"], 0);
    assert_eq!(pending["reviews"][0]["previews"][0]["args"]["customers"], 2);
    assert_eq!(pending["reviews"][0]["can_approve"], true);
    assert_eq!(
        pending["reviews"][0]["changes"],
        json!([
            {"metric":"Accounts reported", "from":null,"to":2},
            {"metric":"Updates sent", "from":0,"to":1}
        ])
    );
    assert_eq!(
        send(&mut db, &reviewer(), json!({"op":"view","since":1}), 200)["unchanged"],
        true
    );
}

#[test]
fn a_new_process_replays_the_pending_handshake_and_retry_receipts() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("portable.sqlite");
    let mut first = open(&file);
    send(&mut first, &agent(), notify(0, 2), 200);
    let mut second = open(&file);
    send(
        &mut second,
        &reviewer(),
        change(1, json!({"kind":"choose","choice":1})),
        200,
    );
    assert_eq!(look(&mut first)["reviews"][0]["status"], "stale");
    assert_eq!(look(&mut first)["reviews"][0]["changes"], json!([]));
    let conflict = send(&mut first, &reviewer(), approve(1, 1), 409);
    assert_eq!(conflict["code"], "stale_checkpoint");
    assert_eq!(conflict["revision"], 2);
    assert_eq!(
        send(&mut second, &reviewer(), approve(2, 1), 409)["code"],
        "stale_proposal"
    );
    assert_eq!(
        send(&mut second, &agent(), notify(0, 3), 409)["code"],
        "id_reused"
    );
    assert_eq!(
        send(&mut first, &agent(), notify(0, 2), 200)["reused"],
        true
    );
    assert_eq!(
        send(&mut first, &agent(), notify(2, 3), 200)["event"]["kind"],
        "revised"
    );
    assert_eq!(
        send(&mut second, &reviewer(), approve(3, 1), 409)["code"],
        "closed_proposal"
    );
    send(&mut second, &reviewer(), approve(3, 3), 200);
    drop((first, second));
    let mut next = Database::open(&file, Database::read_image(&file).unwrap()).unwrap();
    assert_eq!(
        send(&mut next, &reviewer(), approve(3, 3), 200)["reused"],
        true
    );
    let view = look(&mut next);
    assert_eq!(view["metrics"]["Updates sent"], 1);
    assert_eq!(view["metrics"]["Accounts reported"], 3);
    assert_eq!(view["revision"], 4);
    assert_eq!(view["reviews"], json!([]));
    let verify = Database::verify(&file).unwrap();
    assert_eq!(verify["events"], 4);
    assert_eq!(verify["verified"], true);
}

#[test]
fn two_simultaneous_approvers_and_a_lost_reply_produce_one_write() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("race.sqlite");
    let mut main = open(&file);
    send(&mut main, &agent(), notify(0, 2), 200);
    let barrier = Arc::new(Barrier::new(2));
    let workers = ["A", "B"].map(|id| {
        let barrier = barrier.clone();
        let file = file.clone();
        thread::spawn(move || {
            let mut db = open(&file);
            barrier.wait();
            db.dispatch(&actor(id, Role::Reviewer), request(approve(1, 1)))
                .unwrap()
                .status
        })
    });
    let mut statuses = workers.map(|t| t.join().unwrap());
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 409]);
    assert_eq!(look(&mut main)["metrics"]["Updates sent"], 1);
    assert_eq!(Database::verify(&file).unwrap()["events"], 2);
}

#[test]
fn a_failed_durable_append_never_publishes_a_mutation_or_consumes_its_id() {
    let app = image().compile().unwrap();
    let mut journal = Journal::new(&app);
    let response = journal.dispatch(&app, &agent(), request(notify(0, 2)), |_| {
        anyhow::bail!("disk error")
    });
    assert_eq!(response.status, 503);
    assert!(journal.is_empty());
    assert_eq!(
        journal
            .dispatch(&app, &agent(), request(notify(0, 2)), |_| Ok(()))
            .status,
        200
    );
    assert_eq!(journal.len(), 1);
}

#[test]
fn a_fork_keeps_evidence_but_cannot_inherit_a_pending_approval() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = open(&dir.path().join("test.sqlite"));
    send(&mut db, &agent(), notify(0, 2), 200);
    send(
        &mut db,
        &reviewer(),
        change(1, json!({"kind":"fork","name":"copy"})),
        200,
    );
    let branch = send(
        &mut db,
        &reviewer(),
        json!({"op":"view","room":"copy"}),
        200,
    );
    assert_eq!(branch["revision"], 2);
    assert_eq!(branch["reviews"], json!([]));
    let mut forged = approve(2, 1);
    forged["room"] = json!("copy");
    send(&mut db, &reviewer(), forged, 409);
    let prefix = send(
        &mut db,
        &reviewer(),
        json!({"op":"view","room":"copy","at":1}),
        200,
    );
    assert_eq!(prefix["reviews"][0]["can_approve"], false);
    assert_eq!(look(&mut db)["reviews"][0]["can_approve"], true);
    let mut accept = approve(1, 1);
    accept["id"] = json!("new");
    send(&mut db, &reviewer(), accept, 200);
    assert_eq!(
        send(
            &mut db,
            &reviewer(),
            json!({"op":"view","room":"copy"}),
            200
        )["metrics"]["Updates sent"],
        0
    );
}

#[test]
fn corruption_and_program_drift_stop_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.sqlite");
    send(&mut open(&path), &agent(), notify(0, 2), 200);
    let mut edited = image();
    edited.seed = SEED.replace("Alex", "Alexandra");
    assert!(Database::open(&path, edited).is_err());
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute(
        "UPDATE turns SET event=replace(event,'Investigating.', 'Changed.')",
        [],
    )
    .unwrap();
    assert!(Database::verify(&path).is_err());
    db.execute("DELETE FROM turns", []).unwrap();
    assert!(Database::open(&path, image()).is_err());
}

#[test]
fn authentication_has_no_implicit_fallback_and_handles_duplicate_configuration() {
    let make =
        |name: &str, role: &str, key: &str| json!({"id":name,"role":role,"key":key.repeat(32)});
    let lead = make("Lead", "reviewer", "r");
    let robot = make("Bot", "agent", "a");
    let access = Access::keyed(&json!([&lead, &robot]).to_string()).unwrap();
    assert_eq!(
        access
            .authenticate(&format!("Bearer {}", "r".repeat(32)))
            .unwrap(),
        reviewer()
    );
    assert_eq!(
        access
            .authenticate(&format!("Bearer {}", "a".repeat(32)))
            .unwrap()
            .role,
        Role::Agent
    );
    for value in ["Demo lead", "", "Bearer r", "Basic actor"] {
        assert!(access.authenticate(value).is_none());
    }
    for other in [
        make("Bot", "agent", "r"),
        make("lead", "agent", "b"),
        json!({"id":"Bot","role":"agent","key":"short"}),
    ] {
        assert!(Access::keyed(&json!([&lead, other]).to_string()).is_err());
    }
}

// The same screen can be used as a human action, a review-only operation
// and an agent proposal. Its controls read an independent visibility flag.
fn counter(verb: &str, visible: &str) -> Image {
    let source = format!(
        r#"
    workspace Counter {{
      table totals {{ id: Int, amount: Int }}
      table settings {{ id: Int, allowed: Bool, step: Int }}

      expose web, agent
      {verb} add(by: Int) needs totals.write {{
        let total = totals.get(1)
        totals.update(1, amount: total.amount + by)
      }}
      expose web
      action change() needs settings.write {{
        settings.update(1, allowed: false, step: 5)
      }}
      screen "Counter" needs totals.read, settings.read {{
        let total = totals.get(1)
        let options = settings.get(1)
        metric "Count" total.amount
        {visible}
        button "Change" -> change()
      }}
    }}
    "#
    );
    Image {
        grants: compile(&source).unwrap().grants(),
        source,
        seed: r#"{"totals":[{"id":1,"amount":0}],"settings":[{"id":1,"allowed":true,"step":1}]}"#
            .into(),
        tenant: None,
        drill_seed: None,
    }
}

#[test]
fn every_agent_write_requires_review_and_web_proposals_require_a_different_person() {
    let dir = tempfile::tempdir().unwrap();
    let option = r#"button "Add one" -> add(1)"#;
    let choose = change(0, json!({"kind":"choose","choice":"add"}));
    let mut normal =
        Database::open(&dir.path().join("a.sqlite"), counter("action", option)).unwrap();
    send(&mut normal, &agent(), choose.clone(), 200);
    let view = look(&mut normal);
    assert_eq!(view["metrics"]["Count"], 0);
    assert_eq!(view["reviews"][0]["can_approve"], true);
    send(&mut normal, &reviewer(), approve(1, 1), 200);
    assert_eq!(look(&mut normal)["metrics"]["Count"], 1);

    let mut guarded =
        Database::open(&dir.path().join("b.sqlite"), counter("proposal", option)).unwrap();
    send(&mut guarded, &reviewer(), choose, 200);
    assert_eq!(look(&mut guarded)["reviews"][0]["can_approve"], false);
    assert_eq!(
        send(&mut guarded, &reviewer(), approve(1, 1), 403)["code"],
        "different_reviewer"
    );
    send(
        &mut guarded,
        &actor("Second", Role::Reviewer),
        approve(1, 1),
        200,
    );
    assert_eq!(look(&mut guarded)["metrics"]["Count"], 1);
}

#[test]
fn hidden_controls_and_new_suggestions_are_rechecked_even_when_the_action_read_set_is_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    for (i, controls) in [
        r#"if options.allowed { button "Add one" -> add(1) }"#,
        r#"form "Add" -> add { field by "Increment" default options.step }"#,
    ]
    .iter()
    .enumerate()
    {
        let mut db = Database::open(
            &dir.path().join(format!("counter-{i}.sqlite")),
            counter("proposal", controls),
        )
        .unwrap();
        let fields = if i == 0 { json!({}) } else { json!({"by":1}) };
        send(
            &mut db,
            &agent(),
            change(0, json!({"kind":"choose","choice":"add","fields":fields})),
            200,
        );
        send(
            &mut db,
            &reviewer(),
            change(1, json!({"kind":"choose","choice":"change"})),
            200,
        );
        assert_eq!(look(&mut db)["reviews"][0]["status"], "stale");
        assert_eq!(
            send(&mut db, &reviewer(), approve(2, 1), 409)["code"],
            "stale_proposal"
        );
        assert_eq!(look(&mut db)["metrics"]["Count"], 0);
    }
}

#[test]
fn language_scenarios_exercise_the_real_guards_and_do_not_leak_state_between_cases() {
    let app = image().compile().unwrap();
    assert_eq!(app.scenarios().unwrap().len(), 5);
    assert!(app.into_player().is_err());
    for (old, new, expected) in [
        (
            "human late_batch()",
            "human handoff()",
            "Expected approval to be stale",
        ),
        ("expect pending", "expect clear", "still pending"),
        (
            r#"expect "Accounts reported" == 3"#,
            r#"expect "Accounts reported" == 7"#,
            "Expected Accounts reported == 7",
        ),
        (
            "agent notify(customers: 2, minutes: 10, message:",
            "agent notify(customers: 2, minutes: 99, message:",
            "5 to 15 minutes",
        ),
        (
            "agent notify(customers: 2, minutes: 10, message:",
            "human notify(customers: 2, minutes: 10, message:",
            "not available to human",
        ),
        (
            "agent notify(customers: 2, minutes: 10, message:",
            "agent notify(customers: true, minutes: 10, message:",
            "Expected Int",
        ),
        ("default total", r#"default "two""#, "Expected Int"),
        ("expose agent", "expose cli", "requires a shared session"),
        ("audience web", "audience junior", "Expected audience"),
    ] {
        let mut invalid = image();
        invalid.source = invalid.source.replacen(old, new, 1);
        let err = invalid
            .compile()
            .err()
            .expect("invalid case should be caught");
        assert!(
            format!("{err:#}").contains(expected),
            "{old} -> {new}: {err:#}"
        );
    }
    let mut limited = image();
    limited.grants.remove("Support.post");
    assert!(limited.compile().is_err());
}

#[test]
fn warm_verification_reloads_durable_events_and_checks_the_stored_program_identity() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.sqlite");
    let mut host = open(&path);
    send(&mut host, &agent(), notify(0, 2), 200);
    let disk = rusqlite::Connection::open(&path).unwrap();
    disk.execute("UPDATE turns SET event=replace(event,'Junior','Other')", [])
        .unwrap();
    assert!(
        host.dispatch(&reviewer(), request(json!({"op":"verify"})))
            .is_err()
    );
    disk.execute("UPDATE turns SET event=replace(event,'Other','Junior')", [])
        .unwrap();
    assert!(Database::verify(&path).is_ok());
    disk.execute("UPDATE session SET fingerprint='bad'", [])
        .unwrap();
    assert!(Database::verify(&path).is_err());
}

#[test]
fn scans_reject_reverted_edits_even_on_rows_excluded_by_a_filter() {
    let dir = tempfile::tempdir().unwrap();
    let source = r#"workspace Impact {
        table events { id: Int, count: Int, customer: Bool }
        expose agent
        proposal mark() needs events.write {
            require events.count(customer: true) == 1 else "Changed"
            events.update(1, count: 9)
            events.insert(id: 3, count: 0, customer: true)
            require events.count(customer: true) == 2 else "Missing insert"
        }
        expose web
        action toggle() needs events.write {
            let source = events.get(2)
            events.update(2, count: 1 - source.count)
        }
        screen "Impact" needs events.read {
            metric "Customers" events.count(customer: true)
            metric "Events" events.sum(count)
            audience agent { button "Mark" -> mark() }
            audience web { button "Toggle" -> toggle() }
        }
    }"#;
    let app = Image {
        source: source.into(),
        grants: compile(source).unwrap().grants(),
        seed:
            r#"{"events":[{"id":1,"count":2,"customer":true},{"id":2,"count":0,"customer":false}]}"#
                .into(),
        tenant: None,
        drill_seed: None,
    };
    let path = dir.path().join("events.sqlite");
    let mut db = Database::open(&path, app).unwrap();
    let choose = |at, action| change(at, json!({"kind":"choose","choice":action}));
    send(&mut db, &agent(), choose(0, "mark"), 200);
    send(&mut db, &reviewer(), choose(1, "toggle"), 200);
    send(&mut db, &reviewer(), choose(2, "toggle"), 200);
    drop(db);
    let mut db = Database::open(&path, Database::read_image(&path).unwrap()).unwrap();
    let state = look(&mut db);
    assert_eq!(state["metrics"], json!({"Customers":1,"Events":2}));
    assert_eq!(state["reviews"][0]["status"], "stale");
    assert!(
        state["reviews"][0]["reason"]
            .as_str()
            .unwrap()
            .contains("events #2 changed")
    );
    assert_eq!(
        send(&mut db, &reviewer(), approve(3, 1), 409)["code"],
        "stale_proposal"
    );
    let original = send(&mut db, &reviewer(), json!({"op":"view","at":1}), 200);
    assert_eq!(original["reviews"][0]["status"], "ready");
    send(&mut db, &agent(), choose(3, "mark"), 200);
    send(&mut db, &reviewer(), approve(4, 4), 200);
    assert_eq!(look(&mut db)["metrics"], json!({"Customers":2,"Events":9}));
    assert_eq!(Database::verify(&path).unwrap()["events"], 5);
}

#[test]
fn previews_are_private_rehearsals_at_an_exact_checkpoint_and_never_reach_storage() {
    let app = image().compile().unwrap();
    let mut log = Journal::new(&app);
    let preview = |at, customers| {
        request(json!({"op":"preview","at":at,"choice":"notify",
        "fields":{"customers":customers,"minutes":10,"message":"Investigating."}}))
    };
    let no_write =
        |_: &shrapnel::room::Event| -> anyhow::Result<()> { panic!("preview tried to persist") };
    let json_before = log.verify(&app).unwrap();
    for actor in [reviewer(), actor("Viewer", Role::Observer)] {
        assert_eq!(
            log.dispatch(&app, &actor, preview(0, 2), |_| panic!())
                .status,
            403
        );
    }
    assert_eq!(
        log.dispatch(&app, &agent(), preview(0, 500), |_| panic!())
            .status,
        422
    );
    let result = log.dispatch(&app, &agent(), preview(0, 2), no_write);
    assert_eq!(result.status, 200);
    assert_eq!(result.body["committed"], false);
    assert_eq!(result.body["review_required"], true);
    assert_eq!(result.body["previews"][0]["effect"], "Support.post");
    assert!(result.body["replaces"].is_null());
    assert_eq!(json_before, log.verify(&app).unwrap());
    assert_eq!(
        log.dispatch(&app, &agent(), request(notify(0, 2)), |_| Ok(()))
            .status,
        200
    );
    assert_eq!(
        log.dispatch(&app, &agent(), preview(0, 2), |_| panic!())
            .body["code"],
        "stale_checkpoint"
    );
    let view = request(json!({"op":"observe"}));
    let before = log.dispatch(&app, &agent(), view, |_| panic!()).body;
    assert_eq!(result.body["changes"], before["reviews"][0]["changes"]);
    let revision = log.dispatch(&app, &agent(), preview(1, 2), |_| panic!());
    assert_eq!(revision.body["replaces"], 1);
    assert_eq!(
        log.dispatch(
            &app,
            &agent(),
            request(json!({"op":"observe"})),
            |_| panic!()
        )
        .body,
        before
    );
    assert_eq!(log.verify(&app).unwrap()["events"], 1);
    let mut private = image();
    private.source = private
        .source
        .replace("expect preview Support.post(customers: 3, minutes: draft.minutes, message: draft.message)", "expect pending")
        .replace("Support.post: preview", "Support.post: outbox");
    let private = private.compile().unwrap();
    let mut log = Journal::new(&private);
    let hidden = log.dispatch(&private, &agent(), preview(0, 2), |_| panic!());
    assert_eq!(hidden.status, 200);
    assert_eq!(hidden.body["previews"], json!([]));
    assert!(!hidden.body.to_string().contains("Investigating."));
}

#[test]
fn an_edited_program_is_checked_against_the_verified_original_including_forks() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("incident.sqlite");
    let mut db = open(&file);
    let choose = |at, name| change(at, json!({"kind":"choose","choice":name}));
    let in_fork = |mut request: Value| {
        request["room"] = json!("other");
        request["id"] = json!(format!("other-{}", request["id"].as_str().unwrap()));
        request
    };
    send(&mut db, &agent(), notify(0, 2), 200);
    send(&mut db, &reviewer(), choose(1, "handoff"), 200);
    send(&mut db, &reviewer(), approve(2, 1), 200);
    let mut fork = change(1, json!({"kind":"fork","name":"other"}));
    fork["id"] = json!("forked");
    send(&mut db, &reviewer(), fork, 200);
    send(&mut db, &reviewer(), in_fork(choose(2, "late_batch")), 200);
    send(&mut db, &agent(), in_fork(notify(3, 3)), 200);
    send(&mut db, &reviewer(), in_fork(approve(4, 4)), 200);
    drop(db);
    let original = std::fs::read(&file).unwrap();
    let compare = |from: &str, to: &str, values| {
        assert!(LIVE.contains(from));
        Database::compare(&file, compile(&LIVE.replace(from, to)).unwrap(), values).unwrap()
    };
    // Rephrasing a pure condition and changing presentation are both fine.
    for report in [
        compare("minutes <= 15", "minutes < 16", false),
        compare("tone danger", "tone warning", false),
    ] {
        assert_eq!(report["matches"], true, "{report}");
        assert_eq!(report["matched_events"], 7);
        assert_ne!(
            report["candidate_fingerprint"],
            report["recording"]["fingerprint"]
        );
    }
    let diff = compare(
        "require customers == traffic.",
        "require customers < 3 else \"Private reason\" require customers == traffic.",
        false,
    );
    assert_eq!(diff["matched_events"], 5);
    assert_eq!(
        diff["first_difference"],
        json!({"kind":"blocked","room":"other","at":3,"seq":6,"action":"notify"})
    );
    assert!(!diff.to_string().contains("Private reason"));
    let diff = compare("owner: \"Maya\"", "owner: \"Morgan\"", true);
    assert_eq!(diff["first_difference"]["kind"], "record");
    assert_eq!(diff["first_difference"]["table"], "shift");
    assert_eq!(diff["first_difference"]["seq"], 2);
    assert_eq!(diff["first_difference"]["candidate"], "Morgan");
    for (from, to, kind) in [
        ("workspace Response", "workspace Other", "schema"),
        (
            "table shift { id: Int, owner: Text }",
            "table shift { id: Int, owner: Text, present: Bool }",
            "schema",
        ),
        ("default 10", "default 8", "choice"),
        ("action late_batch", "proposal late_batch", "review"),
        ("name: source.account", "name: \"Anonymous\"", "facts"),
        (
            "metric \"Updates sent\" 0",
            "metric \"Updates sent\" 4",
            "metric",
        ),
        ("caption \"CSV export", "caption \"All exports", "evidence"),
        ("screen \"Fire Drill\"", "screen \"Alert\"", "title"),
    ] {
        let diff = compare(from, to, false);
        assert_eq!(diff["first_difference"]["kind"], kind, "{diff}");
        assert_eq!(diff["first_difference"]["seq"], 0);
    }
    let diff = compare(
        "needs traffic.read, updates.write",
        "needs traffic.read, updates.write, shift.read",
        false,
    );
    assert_eq!(diff["matches"], true);
    let extra = LIVE
        .replace(
            "effect Support.post",
            "effect Extra.send() effect Support.post",
        )
        .replace(
            "needs traffic.read, updates.write",
            "needs Extra.send, traffic.read, updates.write",
        );
    let diff = Database::compare(&file, compile(&extra).unwrap(), false).unwrap();
    assert_eq!(
        diff["first_difference"],
        json!({"kind":"capability","seq":0,"requested":"Extra.send"})
    );
    assert_eq!(std::fs::read(&file).unwrap(), original);
    rusqlite::Connection::open(&file)
        .unwrap()
        .execute("DELETE FROM turns WHERE seq=4", [])
        .unwrap();
    assert!(Database::compare(&file, compile(LIVE).unwrap(), false).is_err());
}

/// A draft can be one that breaks the page if somebody approves it.
#[test]
fn compare_goes_on_past_a_draft_that_breaks_the_page_in_both_versions() {
    let source = r#"app Split

table pot { id: Int, people: Int }

pub(web, agent) draft set(people: Int):
    needs pot.write
    pot.update(1, people: people)

page "Split":
    needs pot.read
    for p in pot:
        metric "Each" 100 / p.people
    form "Set" -> set:
        field people "People"
"#;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("split.sqlite");
    let image = Image {
        grants: compile(source).unwrap().grants(),
        source: source.into(),
        seed: r#"{"pot":[{"id":1,"people":4}]}"#.into(),
        tenant: None,
        drill_seed: None,
    };
    let mut db = Database::open(&file, image).unwrap();
    let set = |people| json!({"kind":"choose","choice":"set","fields":{"people":people}});
    send(&mut db, &agent(), change(0, set(0)), 200);
    let no = json!({"kind":"reject","proposal":1,"reason":"Not now"});
    send(&mut db, &reviewer(), change(1, no), 200);
    send(&mut db, &agent(), change(2, set(5)), 200);
    drop(db);

    let compare = |from: &str, to: &str| {
        assert!(source.contains(from));
        Database::compare(&file, compile(&source.replace(from, to)).unwrap(), true).unwrap()
    };
    for same in [
        compare("", ""),
        compare("100 / p.people", "200 / p.people / 2"),
    ] {
        assert_eq!(same["matches"], true, "{same}");
        assert_eq!(same["matched_events"], 3);
    }
    let line = "metric \"Each\" 100 / p.people";
    let opens = compare(line, &format!("if p.people > 0:\n            {line}"));
    assert_eq!(
        opens["first_difference"],
        json!({"kind":"screen_opens","role":"reviewer","seq":1,"room":"main","at":0,"action":"set"})
    );
    let first = "let first = [1, 2, 3, 4, 5][p.people - 1]";
    let other = compare(line, &format!("{first}\n        {line}"));
    let diff = &other["first_difference"];
    assert_eq!(diff["kind"], "screen_blocked", "{other}");
    assert!(diff["error"].as_str().unwrap().contains("no item -1"));
}

#[test]
fn a_download_is_explicit_per_reviewer_and_never_granted_by_request_fields() {
    let mut members = json!([
        {"id":"Lead", "key":"a".repeat(32), "role":"reviewer", "can_export":true},
        {"id":"Maya", "key":"b".repeat(32), "role":"reviewer"},
        {"id":"Junior", "key":"c".repeat(32), "role":"agent"}
    ]);
    let enabled = Access::keyed(&members.to_string()).unwrap();
    members[0]["can_export"] = json!(false);
    let disabled = Access::keyed(&members.to_string()).unwrap();
    members[2]["can_export"] = json!(true);
    assert!(Access::keyed(&members.to_string()).is_err());

    let dir = tempfile::tempdir().unwrap();
    let mut db = open(&dir.path().join("source.sqlite"));
    send(&mut db, &agent(), notify(0, 2), 200);
    let report = send(&mut db, &reviewer(), json!({"op":"verify"}), 200);
    let mut page = json!({"op":"recording","after":0,"through":1,"digest":report["digest"]});
    let fetch = |db: &mut Database, policy: &Access, actor: &Actor, input: &Value| {
        let request = policy
            .request(actor, &serde_json::to_vec(input).unwrap(), 60 * 1024)
            .unwrap();
        let reply = db.dispatch(actor, request).unwrap();
        policy.present(actor, reply)
    };
    let lead = reviewer();
    let maya = actor("Maya", Role::Reviewer);
    let junior = agent();
    for (policy, actor, status) in [
        (&enabled, &lead, 200),
        (&enabled, &maya, 403),
        (&enabled, &junior, 403),
        (&disabled, &lead, 403),
    ] {
        assert_eq!(fetch(&mut db, policy, actor, &page).status, status);
        let full = fetch(&mut db, policy, actor, &json!({"op":"view"}));
        assert_eq!(full.body["can_export"] == true, status == 200);
    }
    // A request parsed without a host grant must still fail closed.
    send(&mut db, &lead, page.clone(), 403);
    page["authorized"] = json!(true);
    assert_eq!(
        enabled
            .request(&junior, &serde_json::to_vec(&page).unwrap(), 60 * 1024)
            .unwrap_err()
            .status,
        400
    );
    assert_eq!(send(&mut db, &lead, json!({"op":"verify"}), 200), report);
}

#[test]
fn paginated_recordings_pin_the_verified_prefix_during_concurrent_updates() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = open(&dir.path().join("source.sqlite"));
    for n in 0..130 {
        send(&mut db, &agent(), notify(n, 2), 200);
    }
    let proof = send(&mut db, &reviewer(), json!({"op":"verify"}), 200);
    let page = |db: &mut Database, after: usize, through: usize, digest: &Value| {
        let request = json!({"op":"recording","after":after,"through":through,"digest":digest});
        let parsed = Access::local_demo()
            .request(
                &reviewer(),
                &serde_json::to_vec(&request).unwrap(),
                60 * 1024,
            )
            .unwrap();
        db.dispatch(&reviewer(), parsed).unwrap()
    };
    let mut data = page(&mut db, 0, 130, &proof["digest"]).body;
    assert_eq!(data["steps"].as_array().unwrap().len(), 128);
    send(&mut db, &reviewer(), approve(130, 130), 200);
    for (after, through) in [(0, 0), (10, 9), (130, 130), (0, 131), (2, usize::MAX)] {
        assert_eq!(page(&mut db, after, through, &proof["digest"]).status, 409);
    }
    let next = page(&mut db, 128, 130, &proof["digest"]);
    assert_eq!(next.status, 200);
    let rest = next.body["steps"].as_array().unwrap();
    assert_eq!(rest.len(), 2);
    data["steps"]
        .as_array_mut()
        .unwrap()
        .extend_from_slice(rest);
    let recording = dir.path().join("session.json");
    let out = dir.path().join("restored.sqlite");
    std::fs::write(&recording, serde_json::to_vec(&data).unwrap()).unwrap();
    let restored =
        Database::restore_recording(&recording, &out, image(), proof["digest"].as_str()).unwrap();
    assert_eq!(restored, proof);
    assert_eq!(look(&mut open(&out))["metrics"]["Updates sent"], 0);
    assert_eq!(look(&mut db)["metrics"]["Updates sent"], 1);
    assert!(Database::restore_recording(&recording, &out, image(), None).is_err());
    assert_eq!(Database::verify(&out).unwrap(), proof);
}

#[test]
fn restoring_checks_every_event_and_rejects_bad_inputs_before_creating_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = open(&dir.path().join("source.sqlite"));
    send(&mut db, &agent(), notify(0, 2), 200);
    send(&mut db, &reviewer(), approve(1, 1), 200);
    let proof = send(&mut db, &reviewer(), json!({"op":"verify"}), 200);
    let msg = json!({"op":"recording","after":0,"through":2,"digest":proof["digest"]});
    let request = Access::local_demo()
        .request(&reviewer(), &serde_json::to_vec(&msg).unwrap(), 60 * 1024)
        .unwrap();
    let data = db.dispatch(&reviewer(), request).unwrap().body;
    let recording = dir.path().join("session.json");
    let out = dir.path().join("restored.sqlite");
    let rejects = |data: &Value, source: Image, expected: Option<&str>| {
        std::fs::write(&recording, serde_json::to_vec(data).unwrap()).unwrap();
        assert!(Database::restore_recording(&recording, &out, source, expected).is_err());
        assert!(!out.exists());
    };
    for (pointer, value) in [
        ("/format", json!("other")),
        ("/fingerprint", json!("other")),
        ("/events", json!(3)),
        ("/steps/0/seq", json!(2)),
        ("/steps/0/actor/id", json!("Other")),
        ("/steps/0/request/action/fields/minutes", json!(8)),
        ("/steps/0/digest", json!("bad")),
        ("/steps/1/request/action/proposal", json!(0)),
        ("/digest", json!("bad")),
    ] {
        let mut changed = data.clone();
        *changed.pointer_mut(pointer).unwrap() = value;
        rejects(&changed, image(), None);
    }
    let mut injected = data.clone();
    injected["steps"][0]["decision"] = json!(null);
    rejects(&injected, image(), None);
    let mut wrong = image();
    wrong.seed = wrong.seed.replace("Canyon Bikes", "Changed Bikes");
    rejects(&data, wrong, None);
    let mut clipped = data.clone();
    clipped["steps"].as_array_mut().unwrap().pop();
    clipped["events"] = json!(1);
    clipped["digest"] = clipped["steps"][0]["digest"].clone();
    rejects(&clipped, image(), proof["digest"].as_str());
    assert_eq!(
        send(&mut db, &reviewer(), json!({"op":"verify"}), 200),
        proof
    );
}

#[test]
fn a_button_that_passes_on_the_time_is_the_same_button_a_moment_later() {
    use shrapnel::runtime::Clock;
    let source = r#"app Shift
table marks { id: Int, at: DateTime, day: Date }
pub(web) spark mark(at: DateTime):
    needs marks.write
    marks.insert(at: at, day: date(at))
pub(web) spark plan(day: Date):
    needs marks.write
    marks.insert(at: datetime(day, 09:00), day: day)
page "Shift":
    needs marks.read
    metric "Marks" marks.count()
    button "Clock in" -> mark(now())
    button "Remind me" -> mark(now() + 30)
    button "Plan today" -> plan(today())
"#;
    let app = Image {
        source: source.into(),
        seed: r#"{"marks":[]}"#.into(),
        grants: compile(source).unwrap().grants(),
        tenant: None,
        drill_seed: None,
    };
    let dir = tempfile::tempdir().unwrap();
    let mut db = Database::open(&dir.path().join("shift.sqlite"), app).unwrap();
    let at = |now: &str| Clock {
        now: now.into(),
        ..Clock::fixed()
    };
    let names = |view: &Value| -> Vec<Value> {
        let choices = view["choices"].as_array().unwrap();
        choices.iter().map(|c| c["form_id"].clone()).collect()
    };
    let early = look(db.at(at("2026-12-18T09:00:10")));
    let late = look(db.at(at("2026-12-18T23:59:50")));
    let next = look(db.at(at("2026-12-19T00:00:10")));
    assert_eq!(names(&early), names(&late));
    assert_eq!(names(&early)[..2], names(&next)[..2]);
    assert_ne!(names(&early)[2], names(&next)[2]);
    assert_ne!(names(&early)[0], names(&early)[1]);

    let press = |number: usize, id: &str| {
        json!({"op":"change","room":"main","at":0,"id":id,"offer":names(&early)[number - 1],
            "action":{"kind":"choose","choice":number}})
    };
    // Yesterday's plan is not today's, but clocking in means now.
    let db = db.at(at("2026-12-19T00:00:10"));
    let refused = send(db, &reviewer(), press(3, "plan-it-1"), 409);
    assert_eq!(refused["code"], "stale_checkpoint");
    let db = db.at(at("2026-12-19T00:00:10"));
    send(db, &reviewer(), press(1, "clock-in-1"), 200);
}
