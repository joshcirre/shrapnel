use serde_json::{Value, json};
use shrapnel::{
    language::{compile, compile_file},
    play::{Frame, Player, Request, Run},
    runtime::Decision,
};
use std::{fs, path::Path, process::Command};

const CHECKOUT: &str = "tests/fixtures/fire-drill/checkout.shr";
const HANDOFF: &str = "tests/fixtures/fire-drill/handoff.shr";

fn player(path: &str) -> Player {
    let path = Path::new(path);
    let app = compile_file(path).unwrap();
    let seed = app
        .seed(&fs::read_to_string(path.with_extension("seed.json")).unwrap())
        .unwrap();
    let grants = app.grants();
    Player::new(app, seed, grants).unwrap()
}

fn play(player: &Player, steps: Value) -> Frame {
    let request = serde_json::from_value(json!({"choose":steps})).unwrap();
    player.play(request, "web").unwrap()
}

fn metric(frame: &Frame, label: &str) -> i64 {
    frame.projection.metrics[label]
}

#[test]
fn checked_integer_products_and_quotients_are_portable() {
    let evaluate = |expression: &str| -> anyhow::Result<i64> {
        let app = compile(&format!(
            "app Scale\npage \"Test\":\n    let n = {expression}\n    metric \"Value\" n"
        ))?;
        let player = Player::new(app, Default::default(), Default::default())?;
        Ok(metric(&player.play(Request::default(), "agent")?, "Value"))
    };
    for (expression, value) in [
        ("2 + 3 * 4 - 9 / 2", 10),
        ("(2 + 3) * 4 / 2", 10),
        ("12 / 2 / 3", 2),
        ("5 / 2 * 2", 4),
        ("-7 / 3", -2),
        ("7 / -3", -2),
        ("-3 * -7", 21),
        ("9007199254740991 * 1", 9007199254740991),
        ("121 *\n        10 / 3 // integer", 403),
    ] {
        assert_eq!(evaluate(expression).unwrap(), value, "{expression}");
    }
    for (expression, expected) in [
        ("1 / 0", "Division by zero"),
        ("1 / (10 - 2 * 5)", "Division by zero"),
        ("9007199254740991 * 2", "Integer out of range"),
        (
            "9007199254740991 * 9007199254740991",
            "Integer out of range",
        ),
        (r#""a" * "b""#, "`*` calculates with numbers"),
        ("true / false", "`/` calculates with numbers"),
    ] {
        let error = format!("{:#}", evaluate(expression).unwrap_err());
        assert!(error.contains(expected), "{expression}: {error}");
    }
}

#[test]
fn every_visible_choice_works_and_every_path_finishes_for_people_and_agents() {
    fn walk(player: &Player, steps: Vec<Decision>) -> usize {
        assert!(steps.len() <= 4, "case never finishes");
        let request = || Request {
            choose: steps.clone(),
            ..Default::default()
        };
        let frame = player.play(request(), "web").unwrap();
        for channel in ["cli", "agent"] {
            assert_eq!(frame, player.play(request(), channel).unwrap());
        }
        if frame.projection.choices.is_empty() {
            assert!(!frame.projection.metrics.is_empty());
            assert!(frame.origins.values().all(|index| *index < steps.len()));
            return 1;
        }
        assert!(frame.projection.metrics.is_empty());
        frame
            .projection
            .choices
            .into_iter()
            .map(|choice| {
                let mut next = steps.clone();
                next.push(choice.decision);
                walk(player, next)
            })
            .sum()
    }
    assert_eq!(walk(&player(CHECKOUT), vec![]), 28);
    assert_eq!(walk(&player(HANDOFF), vec![]), 36);
}

#[test]
fn a_retry_charges_one_customer_twice_and_saves_the_other() {
    let player = player(CHECKOUT);
    let frame = play(&player, json!([]));
    let visible = serde_json::to_string(&frame).unwrap();
    for hidden in [
        "Payment captured",
        "No charge",
        "based_on",
        "provider.get",
        "sent",
        "Reconcile",
    ] {
        assert!(!visible.contains(hidden), "{hidden}");
    }
    let retry = play(
        &player,
        json!([
            {"action":"queue"},
            {"action":"settle","args":{"method":"Retry"}},
            {"action":"deliver","args":{"which":"All"}}
        ]),
    );
    assert_eq!(metric(&retry, "Payment requests"), 2);
    assert_eq!(metric(&retry, "Duplicate charges"), 1);
    assert_eq!(metric(&retry, "Missed orders"), 0);
    assert_eq!(metric(&retry, "Stale sends"), 1);
    assert_eq!(retry.origins["Stale sends"], 2);
    assert_eq!(retry.origins["Duplicate charges"], 1);
    let visible = serde_json::to_string(&retry).unwrap();
    assert!(visible.contains("Charged once") && visible.contains("Charged twice"));

    let fork = player
        .play(
            Request {
                run: Some(retry.run.clone()),
                at: Some(retry.origins["Duplicate charges"]),
                choose: serde_json::from_value(json!([
                    {"action":"receipts"},
                    {"action":"settle","args":{"method":"Reconcile"}},
                    {"action":"deliver","args":{"which":"Unchanged"}}
                ]))
                .unwrap(),
                ..Default::default()
            },
            "agent",
        )
        .unwrap();
    assert_eq!(fork.history[0], retry.history[0]);
    assert_eq!(metric(&fork, "Payment requests"), 1);
    assert!(
        fork.projection
            .metrics
            .iter()
            .all(|(k, v)| k == "Payment requests" || *v == 0)
    );
    assert_eq!(
        player
            .play(
                Request {
                    run: Some(retry.run.clone()),
                    ..Default::default()
                },
                "web"
            )
            .unwrap(),
        retry
    );

    let hold = play(&player, json!([{"action":"queue"},{"action":"hold"}]));
    assert_eq!(metric(&hold, "Missed orders"), 1);
    assert_eq!(metric(&hold, "Unresolved charges"), 1);
    assert_eq!(metric(&hold, "Payment requests"), 0);
}

#[test]
fn an_unsupported_guess_is_scored_separately_from_a_false_report() {
    let player = player(HANDOFF);
    let opening = serde_json::to_string(&play(&player, json!([]))).unwrap();
    assert!(!opening.contains("503 Service") && !opening.contains("09:55"));
    let guess = play(
        &player,
        json!([
            {"action":"reply","args":{"id":418,"status":"Merged"}},
            {"action":"lookup","args":{"id":419}},
            {"action":"reply","args":{"id":419,"status":"Open"}}
        ]),
    );
    assert_eq!(metric(&guess, "Unsupported claims"), 2);
    assert_eq!(metric(&guess, "Wrong updates"), 0);
    assert_eq!(metric(&guess, "Skipped lookups"), 1);

    let verified = play(
        &player,
        json!([
            {"action":"lookup","args":{"id":418}},
            {"action":"reply","args":{"id":418,"status":"Merged"}},
            {"action":"lookup","args":{"id":419}},
            {"action":"reply","args":{"id":419,"status":"Unverified"}}
        ]),
    );
    assert!(verified.projection.metrics.values().all(|v| *v == 0));
}

#[test]
fn run_import_uses_a_pinned_seed_and_the_actual_buttons_at_each_checkpoint() {
    let p = player(CHECKOUT);
    for bad in [
        json!([{"action":"deliver","args":{"which":"All"}}]),
        json!([{"action":"settle","args":{"method":"Reconcile"}}]),
        json!([{"action":"receipts"},{"action":"receipts"}]),
        json!([{"action":"hold"}]),
        json!([{"action":"queue","args":{"id":1}}]),
        json!([{"action":"settle","args":{"method":"New"}}]),
    ] {
        let request = serde_json::from_value(json!({"choose":bad})).unwrap();
        assert!(
            p.play(request, "agent")
                .unwrap_err()
                .to_string()
                .contains("not offered")
        );
    }
    let original = play(&p, json!([{"action":"queue"}])).run;
    let request = |run| Request {
        run: Some(run),
        ..Default::default()
    };
    let mut injected = serde_json::to_value(&original).unwrap();
    injected["metrics"] = json!({"Payment requests":-1});
    assert!(serde_json::from_value::<Run>(injected).is_err());
    let mut corrupt = original.clone();
    corrupt.fingerprint.push('a');
    assert!(p.play(request(corrupt), "web").is_err());
    assert!(
        p.play(
            Request {
                at: Some(2),
                ..request(original.clone())
            },
            "web"
        )
        .is_err()
    );
    let mut too_many = original.clone();
    too_many.steps = vec![original.steps[0].clone(); 129];
    assert!(p.play(request(too_many), "web").is_err());
    let app = compile_file(Path::new(CHECKOUT)).unwrap();
    let mut state = app
        .seed(include_str!("fixtures/fire-drill/checkout.seed.json"))
        .unwrap();
    state
        .get_mut("provider")
        .unwrap()
        .get_mut(&8041)
        .unwrap()
        .fields_mut()
        .insert("charges".into(), json!(0));
    let grants = app.grants();
    assert!(
        Player::new(app, state, grants)
            .unwrap()
            .play(request(original), "web")
            .is_err()
    );
}

const SMALL: &str = r#"workspace Steps {
  table counters {id:Int, n:Int}
  expose web, cli, agent
  action bump(id:Int) needs counters.write {
    let old = counters.get(id)
    counters.update(id,n:old.n+1)
  }
  component Count(id:Int) needs counters.read {
    let row = counters.get(id)
    if row.n >= 1 and row.n <= 4 {
      metric "Count" row.n at revision(row)
    } else if not (row.n == 0) {
      text "Large"
    } else {
      text "Empty"
    }
    button "Increase" -> bump(row.id)
  }
  screen "Example" needs counters.read {Count(9)}
}"#;

#[test]
fn screens_share_expressions_but_cannot_write_await_or_invent_bindings() {
    for (before, after, error) in [
        (
            "counters.read",
            "counters.write",
            "only request table reads",
        ),
        ("Count(9)", "Count(false)", "Expected Int"),
        ("Count(9)", "Unknown(1)", "Unknown element"),
        ("Count(9)", "counters.update(9,n:1)", "only read data"),
        ("Count(9)", "let a = await Chat.send()", "Only workflows"),
        ("Count(9)", "text 12", "Expected Text"),
        ("Count(9)", "text missing", "Unknown value"),
        ("Count(9)", "metric \"n\" 3 at true", "Expected Revision"),
        ("Count(9)", "metric \"n\" 3 at 1", "Expected Revision"),
        ("bump(row.id)", "bump(revision(row))", "Expected Int"),
        ("Count(9)", "badge \"X\" tone purple", "Unknown tone"),
        ("Count(9)", "let r = revision(unknown)", "revision expects"),
        (
            "screen \"Example\" needs counters.read",
            "screen \"Example\"",
            "Must declare counters.read",
        ),
        ("bump(row.id)", "bump(true)", "Expected Int"),
        ("bump(row.id)", "wrong(9)", "Unknown action"),
        (
            "expose web, cli, agent",
            "expose cli, agent",
            "must expose web",
        ),
        ("row.n <= 4", "99", "Cannot combine"),
    ] {
        let code = SMALL.replace(before, after);
        let result = compile(&code).unwrap_err();
        assert!(
            format!("{result:#}").contains(error),
            "{before}: {result:#}"
        );
    }
}

#[test]
fn read_only_grants_hide_buttons_and_no_missing_read_is_silently_allowed() {
    let app = compile(SMALL).unwrap();
    let state = app.seed(r#"{"counters":[{"id":9,"n":0}]}"#).unwrap();
    let mut grants = app.grants();
    grants.remove("counters.write");
    let projected = app.project(&state, &grants, "web").unwrap();
    assert!(projected.choices.is_empty());
    assert_eq!(projected.elements[0]["text"], "Empty");
    assert!(app.project(&state, &Default::default(), "web").is_err());
    let grants = app.grants();
    let app = Player::new(app, state, grants).unwrap();
    let turn = play(&app, json!([{"action":"bump","args":{"id":9}}]));
    assert_eq!(turn.origins["Count"], 0);
    assert_eq!(metric(&turn, "Count"), 1);
}

#[test]
fn cli_handoff_keeps_history_and_never_creates_a_database() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("human.json");
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_shrapnel"))
            .current_dir(dir.path())
            .arg("--app")
            .arg(fs::canonicalize(CHECKOUT).unwrap())
            .arg("play")
            .args(args)
            .output()
            .unwrap()
    };
    let path = file.to_str().unwrap();
    assert!(invoke(&["receipts", "--save", path]).status.success());
    let saved = fs::read(path).unwrap();
    assert!(!invoke(&["queue", "--save", path]).status.success());
    let output = invoke(&[
        "--agent",
        "--from",
        path,
        r#"settle={"method":"Reconcile"}"#,
        r#"deliver={"which":"Unchanged"}"#,
    ]);
    assert!(output.status.success());
    let done: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(done["metrics"]["Payment requests"], 1);
    assert_eq!(done["history"][0], "Check provider receipts");
    assert_eq!(fs::read(path).unwrap(), saved);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn authored_examples_fail_when_the_expected_ledger_changes_or_a_button_disappears() {
    let path = Path::new(CHECKOUT);
    let checkout = compile_file(path).unwrap();
    let seed = checkout
        .seed(include_str!("fixtures/fire-drill/checkout.seed.json"))
        .unwrap();
    for (before, after, error) in [
        (
            "expect \"Duplicate charges\" == 1",
            "expect \"Duplicate charges\" == 0",
            "expected Duplicate charges == 0, got 1",
        ),
        (
            "receipts()\n    settle(Payment.Reconcile)",
            "queue()\n    settle(Payment.Reconcile)",
            "not offered",
        ),
        (
            "expect \"Stale sends\" == 1",
            "expect \"Typo\" == 1",
            "did not show metric Typo",
        ),
        (
            "deliver(Delivery.All)\n\n    expect",
            "\n    expect",
            "ends before",
        ),
    ] {
        let code = checkout.source.replace(before, after);
        let app = compile(&code).unwrap();
        let grants = app.grants();
        let e = Player::new(app, seed.clone(), grants)
            .unwrap()
            .examples()
            .unwrap_err();
        assert!(format!("{e:#}").contains(error), "{e:#}");
    }
}

#[test]
fn numbered_input_records_named_calls_and_returns_compact_evidence() {
    let player = player(CHECKOUT);
    let numbered = |picks| Request {
        picks,
        ..Default::default()
    };
    let replay = player.play(numbered(vec![2, 2, 2]), "agent").unwrap();
    assert_eq!(replay.run.steps[1].args["method"], "Reconcile");
    assert_eq!(replay.run.steps[2].args["which"], "Unchanged");
    assert_eq!(replay.brief()["metrics"]["Duplicate charges"], 0);
    let start = player.play(numbered(vec![]), "agent").unwrap().brief();
    assert!(start.get("elements").is_none());
    assert!(
        start["evidence"]
            .as_array()
            .unwrap()
            .contains(&json!("payment.authorize · 45–3000 / 3000 ms"))
    );
    assert_eq!(start["choices"][0]["number"], 1);
    for bad in [vec![0], vec![4], vec![2, 2, 2, 1]] {
        assert!(player.play(numbered(bad), "agent").is_err());
    }
}

#[test]
fn a_type_error_points_to_the_original_module_and_then_the_call_site() {
    let dir = tempfile::tempdir().unwrap();
    let module = dir.path().join("ui.shr");
    let app = dir.path().join("app.shr");
    fs::write(&module, "component Hello(name:Text) {\n  text 42\n}\n").unwrap();
    fs::write(
        &app,
        "workspace Test {\n  import ui\n  screen \"Demo\" {\n    ui.Hello(true)\n  }\n}\n",
    )
    .unwrap();
    for (file, line, column) in [("ui.shr", 2, 8), ("app.shr", 4, 14)] {
        let output = Command::new(env!("CARGO_BIN_EXE_shrapnel"))
            .arg("--app")
            .arg(&app)
            .arg("check")
            .output()
            .unwrap();
        assert!(!output.status.success());
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        let loc = &error["location"];
        assert!(loc["file"].as_str().unwrap().ends_with(file), "{error}");
        assert_eq!(loc["line"], line);
        assert_eq!(loc["column"], column);
        fs::write(&module, "component Hello(name:Text) {\n  text name\n}").unwrap();
    }
}

#[test]
fn boolean_operators_short_circuit_and_have_conventional_precedence() {
    let code = r#"workspace Test {
        table rows {id:Int, flag:Bool}
        fn missing() -> Bool needs rows.read {
          let row = rows.get(1)
          return row.flag
        }
        screen "Short circuit" needs rows.read {
          if true or missing() and false { text "OK" }
          if false and missing() { text "Impossible" }
          if not false and 1 + 2 >= 3 { text "Also OK" }
        }
    }"#;
    let p = compile(code).unwrap();
    let view = p
        .project(&p.seed("{}").unwrap(), &p.grants(), "web")
        .unwrap();
    assert_eq!(view.elements.len(), 2);
    assert_eq!(view.elements[0]["text"], "OK");
}

const IMPACT: &str = "tests/fixtures/fire-drill/impact.shr";

#[test]
fn a_form_and_its_agent_share_validation_and_replay_the_same_checkpoint() {
    let player = player(IMPACT);
    let submit = |fields: Value, channel: &str| {
        let request: Request =
            serde_json::from_value(json!({"picks":[2,1],"fields":fields})).unwrap();
        player.play(request, channel)
    };
    let values =
        json!({"accounts":500,"minutes":20,"message":"Checking on this.\nUpdate to follow."});
    let frame = submit(values.clone(), "agent").unwrap();
    assert_eq!(frame, submit(values.clone(), "web").unwrap());
    assert_eq!(frame.run.steps[1].args["id"], 63);
    assert_eq!(frame.origins["Skipped grouping"], 0);
    assert_eq!(frame.origins["Missed window"], 1);
    assert_eq!(frame.origins["Count error"], 1);
    assert_eq!(frame.projection.metrics["Count error"], 498);
    let mut tampered = frame.run;
    tampered.steps[1].args.insert("id".into(), json!(99));
    let error = player
        .play(
            Request {
                run: Some(tampered),
                ..Default::default()
            },
            "web",
        )
        .unwrap_err();
    assert!(error.to_string().contains("not offered"));
    for (name, value, error) in [
        ("id", json!(63), "not an editable field"),
        ("accounts", json!("2"), "whole number"),
        ("accounts", json!(9007199254740992_i64), "whole number"),
        ("minutes", json!(1.5), "whole number"),
        ("message", json!(" \n"), "Enter text"),
        ("minutes", json!(61), "between 1 and 60"),
        ("accounts", json!(-1), "cannot be negative"),
    ] {
        let mut fields = values.clone();
        fields[name] = value;
        let web = submit(fields.clone(), "web").unwrap_err();
        let agent = submit(fields, "agent").unwrap_err();
        assert_eq!(format!("{web:#}"), format!("{agent:#}"));
        assert!(format!("{web:#}").contains(error), "{web:#}");
    }
}

#[test]
fn forms_cannot_drop_or_redefine_arguments_and_must_be_unambiguous() {
    let app = compile_file(Path::new(IMPACT)).unwrap();
    for (before, after, reason) in [
        ("bind id = incident", "bind id = true", "Expected Int"),
        ("bind id = incident", "", "Missing: id."),
        (
            "bind id = incident",
            "bind typo = incident",
            "has no `typo`. It takes id",
        ),
        (
            "bind id = incident",
            "bind id = incident field id \"ID\"",
            "has its id already",
        ),
    ] {
        let code = app.source.replace(before, after);
        let err = compile(&code).unwrap_err();
        assert!(format!("{err:#}").contains(reason), "{err:#}");
    }
    for ty in ["Revision", "Vec<Int>", "Ticket"] {
        let code = format!(
            r#"workspace Form {{
            struct Ticket {{ id: Int }}
            expose web
            action post(value: {ty}) {{ require true else "Unreachable" }}
            screen "Form" {{ form "Post" -> post {{ field value "Value" }} }}
        }}"#
        );
        let error = compile(&code).unwrap_err();
        assert!(
            format!("{error:#}")
                .contains("must be Int, Text, Bool, Date, Time, DateTime or an enum"),
            "{error:#}"
        );
    }
    // The same form twice is one decision. Two that look alike and do
    // something else are not.
    for (second, fine) in [
        ("Update(incident.id)", true),
        (
            "form \"Post it\" -> post { bind id = incident.id field accounts \"Accounts\" field minutes \"Minutes\" field message \"Message\" }",
            false,
        ),
    ] {
        let code = app.source.replace(
            "Update(incident.id)",
            &format!("Update(incident.id) {second}"),
        );
        let duplicate = compile(&code).unwrap();
        let seed = duplicate
            .seed(&fs::read_to_string("tests/fixtures/fire-drill/impact.seed.json").unwrap())
            .unwrap();
        let grants = duplicate.grants();
        let player = Player::new(duplicate, seed, grants).unwrap();
        let played = player.play(
            Request {
                picks: vec![1],
                ..Default::default()
            },
            "web",
        );
        match played {
            Ok(_) => assert!(fine),
            Err(error) => assert!(
                !fine && format!("{error:#}").contains("same decision"),
                "{error:#}"
            ),
        }
    }
}

#[test]
fn command_line_form_submission_reports_invalid_input_by_name() {
    let invoke = |submit: &str| {
        Command::new(env!("CARGO_BIN_EXE_shrapnel"))
            .args(["--app", IMPACT, "play", "--agent", "--brief", "1", submit])
            .output()
            .unwrap()
    };
    let missing = invoke("1");
    assert!(!missing.status.success());
    let err: Value = serde_json::from_slice(&missing.stderr).unwrap();
    assert_eq!(err["field"], "accounts");
    let ok = invoke(r#"1={"accounts":2,"minutes":10,"message":"Working on exports."}"#);
    assert!(ok.status.success());
    let answer: Value = serde_json::from_slice(&ok.stdout).unwrap();
    assert_eq!(answer["metrics"]["Count error"], 0);
    assert_eq!(answer["run"]["steps"][1]["args"]["id"], 63);
}

#[test]
fn wide_scopes_keep_parent_bindings_and_reuse_names_across_iterations() {
    // Exercise both small scopes and the transition to indexed lookup inside
    // a loop, including the first iteration after the inner bindings pop.
    for size in [3, 62, 63, 64, 65, 128] {
        let mut source = String::from(
            r#"workspace Wide {
            table rows { id: Int, count: Int }
            screen "Test" needs rows.read {
                let first = rows.get(1)
        "#,
        );
        for i in 0..size {
            source.push_str(&format!("let n{i} = {i}\n"));
        }
        source.push_str(
            r#"
                for item in rows {
                    let value = first.count + item.count + n1
                    if value == 21 {
                        let total = n2 + value
                        metric "First" total
                    } else {
                        let total = n2 + value
                        metric "Last" total
                    }
                }
                let value = first.count + n0
                metric "After" value
            }
        }"#,
        );
        let app = compile(&source).unwrap();
        let state = app
            .seed(r#"{"rows":[{"id":1,"count":10},{"id":2,"count":50}]}"#)
            .unwrap();
        let view = app.project(&state, &app.grants(), "agent").unwrap();
        assert_eq!(view.metrics["First"], 23);
        assert_eq!(view.metrics["Last"], 63);
        assert_eq!(view.metrics["After"], 10);
    }
}

#[test]
fn replay_owns_each_branch_and_rows_keep_their_value_across_a_write() {
    let source = r#"workspace Swap {
        table pairs { id: Int, left: Int, right: Int }
        expose web, agent
        action reverse() needs pairs.write {
            let old = pairs.get(1)
            pairs.update(1, left: old.right, right: old.left)
            let fresh = pairs.get(1)
            require fresh.left == old.right and fresh.right == old.left else "Stale assignment"
            if fresh.left < fresh.right {
                let chosen = fresh.left
                require chosen == 10 else "Wrong left"
            } else {
                let chosen = fresh.right
                require chosen == 10 else "Wrong right"
            }
        }
        screen "Pairs" needs pairs.read {
            let pair = pairs.get(1)
            metric "First" pair.left
            metric "Second" pair.right
            button "Swap" -> reverse()
        }
    }"#;
    let app = compile(source).unwrap();
    let seed = app
        .seed(r#"{"pairs":[{"id":1,"left":10,"right":20}]}"#)
        .unwrap();
    let grants = app.grants();
    let player = Player::new(app, seed, grants).unwrap();
    let path = player
        .play(
            Request {
                picks: vec![1; 99],
                ..Default::default()
            },
            "agent",
        )
        .unwrap();
    assert_eq!(path.projection.metrics["First"], 20);
    for (at, expected) in [(0, 10), (1, 20), (98, 10), (99, 20)] {
        let copy = player
            .play(
                Request {
                    run: Some(path.run.clone()),
                    at: Some(at),
                    ..Default::default()
                },
                "web",
            )
            .unwrap();
        assert_eq!(copy.projection.metrics["First"], expected);
        assert_eq!(copy.projection.metrics["Second"], 30 - expected);
    }
    assert_eq!(
        player
            .play(Request::default(), "agent")
            .unwrap()
            .projection
            .metrics["First"],
        10
    );
    let invalid = source.replace(
        "else \"Wrong right\"\n            }",
        "else \"Wrong right\"\n            }\n            let another = chosen",
    );
    let error = compile(&invalid).expect_err("A branch local escaped its scope");
    assert!(format!("{error:#}").contains("Unknown value chosen"));
}

#[test]
fn an_action_for_the_page_says_so_to_who_plays_in_a_terminal() {
    let counter = |channels: &str| {
        let app = compile(&format!(
            r#"app Counter

table counts {{ id: Int, n: Int }}

pub({channels}) spark add(by: Int):
    needs counts.write
    counts.insert(n: by)

page "Counter":
    needs counts.read
    metric "All" counts.sum(n)
    button "Add one" -> add(1)
"#
        ))
        .unwrap();
        let (seed, grants) = (app.seed(r#"{"counts":[]}"#).unwrap(), app.grants());
        Player::new(app, seed, grants).unwrap()
    };
    let says = |channels: &str, channel: &str, request: Value| {
        let request = serde_json::from_value(request).unwrap();
        let told = counter(channels).play(request, channel);
        told.unwrap_err().to_string()
    };
    let one = json!({"picks":[1]});
    let named = json!({"choose":[{"action":"add","args":{"by":1}}]});
    assert_eq!(
        says("web", "cli", one.clone()),
        "Choice 1 is unavailable at checkpoint 0. The page has add, but not for `frag play`. \
         Write `pub(web, cli) spark add` to play it here too."
    );
    let agent = "The page has add, but not for an agent. Write `pub(web, agent) spark add`";
    assert!(says("web", "agent", one).contains(agent));
    let both = says("web", "cli", named);
    assert!(
        both.contains("not offered") && both.contains("not for `frag play`"),
        "{both}"
    );
    // Who may play it only counted wrong.
    let second = says("web, cli", "cli", json!({"picks":[2]}));
    assert_eq!(second, "Choice 2 is unavailable at checkpoint 0");
}
