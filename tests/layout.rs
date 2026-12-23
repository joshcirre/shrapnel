use serde_json::{Value, json};
use shrapnel::{
    language::{Bundle, Location, compile},
    play::{Player, Request},
    recovery::Checkpoint,
};
use std::{fs, process::Command};

const DISPATCH: &str = include_str!("../examples/frag/dispatch.shr");
const BRACED: &str = r#"workspace Dispatch {
  table tickets { id: Int, title: Text, owner: Text }
  struct Pick { name: Text }
  effect Model.suggest(title: Text) -> Pick
  effect Review.approve(name: Text) -> Bool
  provide {
    Model.suggest: model "Pick a teammate.",
    Review.approve: approval
  }
  expose cli
  workflow assign(id: Int) needs tickets.write, Model.suggest, Review.approve {
    let ticket = tickets.get(id)
    let pick = await Model.suggest(ticket.title)
    let ok = await Review.approve(pick.name)
    if ok { tickets.update(id, owner: pick.name) }
  }
}"#;

#[test]
fn indented_fuses_keep_the_original_program_and_capability_checks() {
    let expected = compile(BRACED).unwrap();
    let app = compile(DISPATCH).unwrap();
    assert!(app.uses_layout && !expected.uses_layout);
    assert_eq!(app.source, DISPATCH);
    assert_eq!(json!(app), json!(expected));
    assert_eq!(app.grants(), expected.grants());
    let multiline = DISPATCH
        .replace("Pick a teammate.", "Pick a \" +\n      \"teammate.")
        .replace(
            "id: Int, title: Text,",
            "\n    id: Int,\n    title: Text,\n   ",
        )
        .replace(
            "suggest(ticket.title)",
            "suggest(\n        ticket.title\n    ) // : }",
        )
        .replace("\n", "\r\n");
    assert_eq!(json!(compile(&multiline).unwrap()), json!(expected));
    for (find, change, message) in [
        ("pub(cli) fuse", "pub(cli) spark", "Only a fuse"),
        ("pick <- Model.suggest", "emit Model.suggest", "Use `<-`"),
        (
            "Model.suggest, Review.approve",
            "Review.approve",
            "Must declare Model.suggest",
        ),
        ("pick.name)", "ticket.id)", "Expected Text"),
        ("pub(cli)", "pub(cli agent)", "channels"),
        ("pub(cli)", "pub(root)", "Unknown channel"),
        ("pub(cli) fuse", "pub(cli) draft", "shared session"),
        (
            "wire Model.suggest =",
            "wire Model.suggest:",
            "wire Signal.name",
        ),
    ] {
        let err = compile(&DISPATCH.replace(find, change)).unwrap_err();
        assert!(format!("{err:#}").contains(message), "{err:#}");
        assert!(err.downcast_ref::<Location>().is_some());
    }
}

#[test]
fn pages_preserve_web_channel_and_drafts_wait_for_the_review_drill() {
    let app = compile(include_str!("../examples/frag/counter.shr")).unwrap();
    let seed = app
        .seed(include_str!("../examples/frag/counter.seed.json"))
        .unwrap();
    let grants = app.grants();
    let player = Player::new(app, seed, grants).unwrap();
    let press = || Request {
        picks: vec![1, 1],
        ..Default::default()
    };
    assert!(player.play(press(), "cli").is_err());
    assert!(player.play(press(), "agent").is_err());
    assert_eq!(
        player.play(press(), "web").unwrap().projection.metrics["Sparks"],
        2
    );
    let app = compile(include_str!("../examples/frag/outbox.shr")).unwrap();
    let seed = app
        .seed(include_str!("../examples/frag/outbox.seed.json"))
        .unwrap();
    assert!(app.actions["publish"].proposal);
    let grants = app.grants();
    let room = shrapnel::room::App::new(app, seed, grants).unwrap();
    assert_eq!(room.scenarios().unwrap().len(), 1);
}

#[test]
fn imports_examples_keywords_and_multi_line_expressions_keep_their_locations() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("app.shr");
    let module = tmp.path().join("helpers.shr");
    fs::write(
        tmp.path().join("old.shr"),
        "fn twice(n: Int) -> Int { return n + n }",
    )
    .unwrap();
    let helper = r#"// imported layout
fn total(n: Int) -> Int:
    if n < 0:
        return 0
    else if n == 0:
        return 1
    else:
        return n + n

component Meter(n: Int):
    metric "Total" total(n)
"#;
    fs::write(&module, helper).unwrap();
    let source = r#"app Page
import helpers
import old

table notes { id: Int, ready: Bool }
pub(web, cli) spark mark(id: Int):
    needs notes.write
    notes.update(id, ready: true)

example "agent <- not code // and no block:":
    mark(1)
    expect "Total" == 4

page "🌵 // page: ⇒":
    needs notes.read
    let draft = notes.count(ready: true)
    let fuse = old.twice(draft)
    helpers.Meter(fuse)
    code "signal wire pub(agent) draft // <-"
    if draft == 0:
        button "Mark" -> mark(1)
"#;
    fs::write(&file, source).unwrap();
    let bundle = Bundle::read(&file).unwrap();
    let (app, index) = bundle.index().unwrap();
    assert_eq!(json!(app), json!(compile(bundle.source()).unwrap()));
    let meter = index
        .iter()
        .find(|item| item.name == "helpers.Meter")
        .unwrap();
    assert_eq!(meter.location.line, 10);
    assert_eq!(meter.location.column, 11);
    assert!(
        meter
            .location
            .file
            .as_deref()
            .unwrap()
            .ends_with("helpers.shr")
    );
    assert_eq!(meter.references[0].location.line, 11);
    assert_eq!(meter.references[0].location.column, 20);
    let page = index.iter().find(|item| item.kind == "screen").unwrap();
    assert_eq!(page.location.line, 14);
    assert_eq!(page.location.column, 6);
    let seed = app.seed(r#"{"notes":[{"id":1,"ready":false}]}"#).unwrap();
    let grants = app.grants();
    let player = Player::new(app, seed, grants).unwrap();
    assert_eq!(player.examples().unwrap().len(), 1);
    fs::write(
        &module,
        helper
            .replace("        return 1", "      return 1")
            .replace("    else:", "   else:"),
    )
    .unwrap();
    let err = Bundle::read(&file).unwrap().compile().unwrap_err();
    let location = err.downcast_ref::<Location>().unwrap();
    assert!(location.file.as_deref().unwrap().ends_with("helpers.shr"));
    assert_eq!((location.line, location.column), (7, 4));
    // The frozen bundle is still usable after editing or deleting the import.
    fs::remove_file(&module).unwrap();
    bundle.compile().unwrap();
}

#[test]
fn malformed_layout_is_diagnosed_at_the_physical_line() {
    for (source, line, message) in [
        ("app", 1, "Give the app a name of one word"),
        ("app Bad:\n    page \"Oops\":", 1, "app Name"),
        (
            "app Bad\ndraft send():\n    return true",
            2,
            "pub(agent) draft",
        ),
        ("app Bad\nfuse send():\n    return true", 2, "pub(cli) fuse"),
        (
            "app Bad\npage Demo:\n    title \"Hello\"",
            2,
            "Give the page a quoted title",
        ),
        (
            "app Bad\ndrill Demo:\n    expect clear",
            2,
            "Give the drill a quoted name",
        ),
        ("app Bad\npage \"Demo\":\ntitle \"no\"", 3, "indented block"),
        ("app Bad\npage \"Demo\":\n    // blank", 2, "indented block"),
        ("app Bad\npage \"Demo\":\n\ttitle \"tab\"", 3, "spaces"),
        (
            "app Bad\npage \"Demo\":\n    panel:\n        title \"x\"\n  text \"y\"",
            5,
            "indentation",
        ),
        (
            "app Bad\npage \"Demo\":\n    title \"a\"\n    needs notes.read",
            4,
            "start of the declaration",
        ),
        (
            "app Bad\npage \"Demo\":\n    text \"a\"\n        text \"b\"",
            4,
            "indentation",
        ),
        ("app Bad\npage \"Demo\":\n    text fn(1]", 3, "Unmatched"),
        ("app Bad\npage \"Demo\":\n    text fn(1", 3, "Unclosed"),
        (
            "app Bad\npage \"Demo\":\n    text \"{max(1, 7 // 2)}\"\n    metric \"Half\" max(1, 7 // 2)",
            4,
            "To divide, write `/`",
        ),
    ] {
        let e = compile(source).unwrap_err();
        assert_eq!(e.downcast_ref::<Location>().unwrap().line, line, "{e:#}");
        assert!(format!("{e:#}").contains(message), "{e:#}");
    }
}

#[test]
fn a_layout_checkpoint_replays_offline_and_requires_the_matching_reader() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("app.shr"), DISPATCH).unwrap();
    fs::write(
        root.join("app.seed.json"),
        include_str!("../examples/frag/dispatch.seed.json"),
    )
    .unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_frag"))
            .current_dir(root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let found = run(&[
        "query",
        "--kind",
        "fuse",
        "--calls",
        "Review.approve",
        "--json",
    ]);
    let action = &found["results"][0];
    assert_eq!(action["location"]["line"], 12);
    assert_eq!(action["location"]["column"], 15);
    assert_eq!(action["references"][1]["location"]["line"], 16);
    assert_eq!(action["references"][1]["location"]["column"], 13);
    assert_eq!(found, run(&["blast", "tickets", "--json"]));
    run(&["--db", "store.sqlite", "call", "assign", r#"{"id":1}"#]);
    run(&[
        "--app",
        "store.sqlite",
        "resume",
        "1",
        "--step",
        "1",
        r#"{"name":"Maya"}"#,
    ]);
    let saved = run(&[
        "--app",
        "store.sqlite",
        "save-run",
        "1",
        "--out",
        "inbox.shrun",
    ]);
    fs::remove_file(root.join("app.shr")).unwrap();
    fs::remove_file(root.join("app.seed.json")).unwrap();
    fs::remove_file(root.join("store.sqlite")).unwrap();
    let digest = saved["digest"].as_str().unwrap();
    let report = run(&["recover", "inbox.shrun", "--expect-digest", digest]);
    assert_eq!(report["wait"]["effect"], "Review.approve");
    assert_eq!(report["wait"]["args"]["name"], "Maya");
    assert_eq!(report["reused"], 1);
    assert_eq!(report["committed"], false);
    assert_eq!(
        report["runtime"]["requires"],
        json!(["workflow/v1", "model/v1", "layout/v1"])
    );
    let mut checkpoint: Value =
        serde_json::from_slice(&fs::read(root.join("inbox.shrun")).unwrap()).unwrap();
    checkpoint["runtime"]["requires"]
        .as_array_mut()
        .unwrap()
        .pop();
    assert!(
        serde_json::from_value::<Checkpoint>(checkpoint)
            .unwrap()
            .recover(Some(digest), None)
            .is_err()
    );
}

#[test]
fn agent_starter_is_the_same_program_as_the_pinned_investigation() {
    let starter = compile(include_str!("../src/templates/agent.shr")).unwrap();
    let pinned = compile(include_str!("../apps/junior-check.shr")).unwrap();
    assert!(starter.uses_layout && !pinned.uses_layout);
    assert_eq!(json!(starter), json!(pinned));
}
