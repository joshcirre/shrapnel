//! Where parts of the language meet that were made apart from each other.
mod support;

use serde_json::{Value, json};
use shrapnel::room::{Reply, Role};
use std::{
    fs,
    path::{Path, PathBuf},
};
use support::{Desk, frag, frag_at, says, text};

const VOTES: &str = r#"app Votes

table votes { id: Int, who: Text, dish: Text, at: DateTime }

pub(web) final spark vote(dish: Text):
    needs votes.write
    require votes.find(who: me()) == none else "{me()} voted already."
    votes.insert(who: me(), dish: dish, at: now())
    say "Thank you, {me()}."

page "Votes":
    metric "Votes" votes.count()
    for one in votes where one.who == me():
        fact "Yours" "{one.dish} at {format(one.at, "H:mm:ss")}"
    form "Vote" -> vote:
        field dish "Dish" suggest votes.dish
"#;

/// Each line of a drill, with four spaces for each `~`.
fn check(dir: &Path, drill: &str) -> (bool, Value) {
    let steps = drill.replace('~', "    ").replace('\n', "\n    ");
    let file = dir.join("votes.shr");
    fs::write(&file, format!("{VOTES}\ndrill \"One\":\n    {steps}\n")).unwrap();
    frag(&["--app", text(&file), "check", "--json"])
}

#[test]
fn a_loop_in_a_drill_goes_there_as_each_person() {
    let dir = tempfile::tempdir().unwrap();
    let all = "now 2026-07-04T10:00:30\nfor who in [\"Ana\", \"Bo\"]:\n~me who\n~human vote(\"Soup for {who}\")\n~expect says \"Thank you, {who}.\"\n~expect \"Yours\" == \"Soup for {who} at 10:00:30\"\n~expect not undo\n~human vote(\"Pie\") expect blocked \"{who} voted already.\"\nfor who in [\"Ana\", \"Bo\"]:\n~me \"{who}\"\n~expect \"Soup for {who}\"\nexpect not \"Soup for Ana\"\nexpect \"Votes\" == 2";
    let (ok, report) = check(dir.path(), all);
    assert!(ok, "{report}");
    let said = |drill: &str| {
        let (ok, report) = check(dir.path(), drill);
        assert!(!ok, "{drill}\n{report}");
        report["error"].as_str().unwrap().to_owned()
    };
    let twice =
        "for who in [\"Ana\", \"Ana\"]:\n~me who\n~human vote(\"Soup\")\nexpect \"Votes\" == 2";
    let error = said(twice);
    assert!(
        error.ends_with("step 4 with who = \"Ana\": Ana voted already."),
        "{error}"
    );
    let error = said("for who in [\" Ana\"]:\n~me who\nexpect \"Votes\" == 0");
    assert!(
        error.contains("Say who it is, as in `me \"Maya\"`"),
        "{error}"
    );
    let error = said("for who in [me(), \"Ana\"]:\n~me who\nexpect \"Votes\" == 0");
    assert!(
        error.ends_with("so it can't ask who is there. Write the name itself, as in `\"Maya\"`"),
        "{error}"
    );
}

#[test]
fn a_look_has_the_suggestions_of_whoever_looks() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("votes.shr");
    // A list with this many texts is on the page once for two forms.
    let own = "suggest votes(who: me()).dish";
    let swap = "pub(web) spark swap(dish: Text):\n    needs votes.write\n    let own = votes.find(who: me())\n    if own != none:\n        votes.update(own, dish: dish)\n\npage ";
    let source = VOTES
        .replace("suggest votes.dish", own)
        .replace("page ", swap);
    assert!(source.contains(own));
    let again = "    form \"Take another\" -> swap:\n        field dish \"Other dish\" ";
    fs::write(&app, format!("{source}{again}{own}\n")).unwrap();
    let dish = |id: i64, who: &str, dish: String| json!({"id":id,"who":who,"dish":dish,"at":"2026-07-04T10:00:00"});
    let mut rows: Vec<_> = (1..=30)
        .map(|at| dish(at, "Ana", format!("Dish {at:02}")))
        .collect();
    rows.push(dish(31, "Bo", "Pie".into()));
    let seed = json!({"votes":rows}).to_string();
    fs::write(dir.path().join("votes.seed.json"), seed).unwrap();
    let look = |who: &str| {
        let (ok, page) = frag(&["look", text(&app), "--as", who]);
        assert!(ok, "{page}");
        page.as_str().unwrap().to_owned()
    };
    let page = look("Ana");
    for field in ["  Dish: ", "  Other dish: "] {
        let line = format!("{field}(empty) · text, or one of Dish 01, Dish 02, ");
        assert!(page.contains(&line) && page.contains(" more\n"), "{page}");
    }
    assert!(!page.contains("Pie"), "{page}");
    assert!(look("Bo").contains("  Dish: (empty) · text, or one of Pie\n"));
    assert!(look("Cy").contains("  Dish: (empty) · text\n"));
}

const DAYS: &str = r#"app Days

table members { id: Int, name: Text, boss: Bool = false }
table days { id: Int, who: Text, day: Date, by: Text = "" }

fn is_boss() -> Bool:
    return members.count(name: me(), boss: true) > 0

pub(web) spark ask(day: Date):
    needs days.write
    days.insert(who: me(), day: day)

pub(web) spark agree(id: Int):
    needs days.write
    days.update(id, by: me())

page "Days off":
    for asked in days where asked.who == me() or is_boss():
        panel:
            fact asked.who format(asked.day, "D MMMM")
            if asked.by != "":
                text "{asked.by} agreed"
            else if is_boss():
                button "Agree" detail asked.who -> agree(asked.id)
    form "Ask for a day" -> ask:
        field day "Day"

drill "Jo asks":
    me "Jo"
    human ask(2026-08-03)
"#;

const CLUB: &str = r#"
    expect "Jo" == "3 August"
drill "Maya looks":
    me "Jo"
    human ask(2026-08-03)
    me "Maya"
    expect agree(1)
drill "Nobody says who":
    expect "Ask for a day"
"#;

#[test]
fn a_look_at_a_page_is_by_somebody() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("days.shr");
    fs::write(&app, format!("{DAYS}{}", CLUB.trim_start_matches('\n'))).unwrap();
    let rows = r#"{"members":[{"id":1,"name":"Maya","boss":true},{"id":2,"name":"Jo"}]}"#;
    fs::write(dir.path().join("days.seed.json"), rows).unwrap();
    let look = |file: &Path, args: &[&str]| {
        let (ok, page) = frag(&[&["look", text(file)], args].concat());
        assert!(ok, "{args:?}\n{page}");
        page.as_str().unwrap().to_owned()
    };

    // Whoever the drill was at, and not whoever decided last.
    has(
        &look(&app, &["--after", "Jo asks"]),
        &["Page \"Days off\" for Jo\n", "Undo: "],
    );
    let page = look(&app, &["--after", "Maya looks"]);
    has(&page, &["Page \"Days off\" for Maya\n", "[Agree: Jo]"]);
    assert!(!page.contains("Undo: "), "{page}");
    has(&look(&app, &["--after", "Nobody"]), &["for Human\n"]);
    has(&look(&app, &[]), &["for You\n"]);

    let kept = dir.path().join("kept.sqlite");
    let page = look(
        &app,
        &[
            "--as",
            "Jo",
            "fill Day: 2026-08-03",
            "press Ask for a day",
            "fill Day: 2026-08-04",
            "me Maya",
            "press Agree: Jo",
            "--keep",
            text(&kept),
        ],
    );
    has(
        &page,
        &[
            "Gone with its form, and not sent: Day: 2026-08-04",
            "for Maya\n",
            "Maya agreed",
            "Undo: Agree · Jo",
        ],
    );
    // The history has no names of others in it, so the session itself says it.
    has(&look(&kept, &[]), &["for Maya\n", "Undo: Agree · Jo"]);
    let page = look(&kept, &["--as", "Jo"]);
    has(&page, &["for Jo\n", "Maya agreed"]);
    assert!(!page.contains("Undo: "), "{page}");
    let page = look(&kept, &["--as", "Sam"]);
    assert!(!page.contains("3 August"), "{page}");
    let (ok, report) = frag(&["look", text(&app), "me", "--json"]);
    assert!(
        !ok && report["error"]
            .as_str()
            .unwrap()
            .starts_with("Write who it is as `me Maya`")
    );
}

/// Lengths in a pool: a clock calls, people press buttons and type commands,
/// and everybody has a page of their own.
fn pool(dir: &Path) -> PathBuf {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let app = dir.join("pool.shr");
    fs::copy(folder.join("pool.shr"), &app).unwrap();
    fs::copy(folder.join("pool.seed.json"), dir.join("pool.seed.json")).unwrap();
    app
}

/// The same program with something else in it.
fn changed(app: &Path, name: &str, from: &str, to: &str) -> PathBuf {
    let source = fs::read_to_string(app).unwrap();
    assert!(source.contains(from), "{from}");
    let file = app.with_file_name(format!("{name}.shr"));
    fs::write(&file, source.replace(from, to)).unwrap();
    fs::copy(
        app.with_extension("seed.json"),
        file.with_extension("seed.json"),
    )
    .unwrap();
    file
}

const MORNING: &str = "2026-07-04T09:00:30";

fn at_the_pool(file: &Path) -> Desk {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    Desk::new(file, &folder.join("pool.shr"), MORNING)
}

/// What the clock at the end of a lane sends.
fn touch(desk: &mut Desk, name: &str) -> Reply {
    let call = json!({"op":"call","action":"touch","args":{"name":name}});
    desk.ask("Lane 1", Role::Device, &call)
}

fn shown(args: &[&str]) -> String {
    let (ok, page) = frag_at(MORNING, args);
    assert!(ok, "{args:?}\n{page}");
    page.as_str().unwrap().to_owned()
}

fn has(page: &str, words: &[&str]) {
    for word in words {
        assert!(page.contains(word), "{word}\n--- isn't in\n{page}");
    }
}

#[test]
fn a_look_says_who_looks_and_what_stands_out() {
    let dir = tempfile::tempdir().unwrap();
    let app = pool(dir.path());
    let hint = "Nobody said who looks, so `me()` is \"You\". See the page of somebody else with `--me Cleo`, or from a step on with `'me Cleo'`.\n";
    let page = shown(&["look", text(&app)]);
    has(
        &page,
        &[
            "Page \"Pool\" for You, ",
            "[One more lap] (primary)\n",
            hint,
        ],
    );
    for args in [
        &["look", text(&app), "--me", "Ana"][..],
        &["look", text(&app), "me Ana"],
        &["look", text(&app), "--as", "agent"],
    ] {
        assert!(!shown(args).contains("Nobody said"), "{args:?}");
    }
    let page = shown(&[
        "look",
        text(&app),
        "--me",
        "Ana",
        "press One more lap",
        "open Goals",
        "fill Goal: A mile",
        "press Ask for a goal",
        "me Cleo",
        "press Agree: A mile",
        "me Ana",
        "open Goals",
    ]);
    has(
        &page,
        &[
            "Page \"Pool\" for Ana, ",
            "(Cleo agreed)",
            "Goal: (empty) · text, or one of A mile\n",
        ],
    );
    assert!(!page.contains("\nUndo: "), "{page}");
    let (ok, page) = frag(&[
        "look",
        text(&app),
        "--me",
        "Ana",
        "press One more lap",
        "undo",
        "undo",
    ]);
    assert!(!ok);
    has(
        page.as_str().unwrap(),
        &[
            "Undid: One more lap",
            "What is `final` stays, and so does what came before it.",
        ],
    );
}

#[test]
fn a_look_at_a_session_with_calls_is_by_the_person_in_it() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("pool.sqlite");
    let mut desk = at_the_pool(&file);
    desk.does("One more lap", json!({}));
    assert_eq!(touch(&mut desk, "ana").body["gives"], 2);
    drop(desk);
    // The clock has no page, so this isn't about it.
    let page = shown(&["look", text(&file)]);
    has(
        &page,
        &["for Ana, ", "9:00:30", "Lane 1", "My laps today: 2"],
    );
    assert!(
        !page.contains("Nobody said") && !page.contains("Undo: "),
        "{page}"
    );
}

#[test]
fn a_call_is_by_whoever_has_the_key_and_others_hear_nothing_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("pool.sqlite");
    let mut desk = at_the_pool(&file);
    let call = |desk: &mut Desk, who: &str, role, action: &str, args: Value| {
        let body = json!({"op":"call","action":action,"args":args,"id":"one"});
        desk.ask(who, role, &body)
    };
    let mine = call(
        &mut desk,
        "Ana",
        Role::Reviewer,
        "touch",
        json!({"name":"Ben"}),
    );
    assert_eq!(
        mine.body["said"],
        json!(["Lap 1 for Ben."]),
        "{}",
        mine.body
    );
    // The same name for a request of somebody else is another request.
    let other = call(
        &mut desk,
        "Ben",
        Role::Reviewer,
        "touch",
        json!({"name":"Ben"}),
    );
    assert_eq!(other.body["gives"], 2);
    let day = json!({"day":"2026-07-04"});
    for (who, role, laps) in [
        ("Ben", Role::Reviewer, 2),
        ("Ana", Role::Observer, 0),
        ("Lane 1", Role::Device, 0),
    ] {
        let reply = call(&mut desk, who, role, "pace", day.clone());
        assert_eq!(reply.body["gives"], laps, "{who}");
    }
    let view = desk.ask("Ben", Role::Reviewer, &json!({"op":"view"})).body;
    let history = view["history"].to_string();
    assert!(history.contains("Lap 2 for Ben."), "{history}");
    assert!(
        !history.contains("Lap 1") && !history.contains("Ana"),
        "{history}"
    );
    has(&says(&view).join("\n"), &["Hello Ben", "My laps today: 2"]);
    assert_eq!(desk.verify()["verified"], true);
}

#[test]
fn a_command_can_be_by_somebody_with_a_key() {
    let dir = tempfile::tempdir().unwrap();
    let app = pool(dir.path());
    let data = dir.path().join("data");
    let run = |words: &[&str]| {
        let all = [&["run", text(&app), "--data", text(&data)], words].concat();
        let (ok, said) = frag_at(MORNING, &all);
        (ok, said.as_str().map_or(said.to_string(), str::to_owned))
    };
    assert_eq!(run(&["add", "2"]), (true, "You has 2 laps today.\n".into()));
    let ana = (true, "Ana has 3 laps today.\n".into());
    assert_eq!(run(&["--me", "Ana", "add", "3", "back"]), ana);
    assert_eq!(run(&["pace", "today", "--me=Ana"]).1, "3");
    assert_eq!(run(&["day"]).1, "Ana  3\nYou  2\n");
    // Each takes back their own.
    let (ok, why) = run(&["undo"]);
    assert!(
        !ok && why.contains("There is nothing to take back."),
        "{why}"
    );
    let (ok, said) = run(&["undo", "--me", "Ana"]);
    assert!(
        ok && said.starts_with("Took back: add · count: 3"),
        "{said}"
    );
    let (ok, why) = run(&["add", "1", "--me", " "]);
    assert!(
        !ok && why.starts_with("Write who it is as --me Maya."),
        "{why}"
    );
    let (ok, why) = run(&["history", "--me", "Ana"]);
    assert!(!ok && why.contains("Leave out --me."), "{why}");
    has(&run(&["--help"]).1, &["--me NAME"]);
    // Their page has it too.
    let page = shown(&["look", text(&data), "--me", "You"]);
    has(&page, &["My laps today: 2"]);

    // An action can take somebody by that name.
    let own = changed(
        &app,
        "own",
        "pub(cli, http) fn pace(day: Date)",
        "pub(cli, http) fn pace(day: Date, me: Text)",
    );
    let args = ["run", text(&own), "pace", "today", "--me", "Ana", "--json"];
    let source = fs::read_to_string(&own)
        .unwrap()
        .replace("swam(me(), day)", "len(me) + swam(me(), day)");
    fs::write(&own, source).unwrap();
    let (ok, said) = frag_at(
        MORNING,
        &[&args[..], &["--data", text(&dir.path().join("own"))]].concat(),
    );
    assert!(ok && said["gives"] == 3, "{said}");
}

#[test]
fn a_hunt_calls_as_people_and_its_drill_says_who() {
    let dir = tempfile::tempdir().unwrap();
    let app = pool(dir.path());
    let rule = "    laps.insert(who: who, day: today()";
    let new = changed(
        &app,
        "new",
        rule,
        &format!("    require not is_coach() else \"Coaches count with a pen.\"\n{rule}"),
    );
    let (ok, report) = frag(&["--app", text(&new), "hunt", text(&app), "--json"]);
    let drill = report["case"]["drill"].as_str().unwrap_or_default();
    assert!(ok, "{report}");
    has(
        drill,
        &[
            "me \"Cleo\"\n",
            "call touch(",
            "expect blocked \"Coaches count with a pen.\"",
        ],
    );
    // It holds for the new one and not for the old one.
    for (file, fine) in [(&new, true), (&app, false)] {
        let source = fs::read_to_string(file).unwrap();
        let source = &source[..source.find("\ndrill ").unwrap()];
        fs::write(file, format!("{source}\n{drill}\n")).unwrap();
        let (ok, said) = frag(&["check", text(file)]);
        assert_eq!(ok, fine, "{said}\n{drill}");
    }
}

#[test]
fn a_failed_call_of_a_device_is_a_report_that_runs() {
    let dir = tempfile::tempdir().unwrap();
    let app = pool(dir.path());
    let count = "    let count = swam(who, today())\n    say \"Lap";
    let broken = changed(
        &app,
        "broken",
        count,
        "    let count = swam(who, today()) * 2 / (2 - laps.count(by: me()))\n    say \"Lap",
    );
    let source = fs::read_to_string(&broken).unwrap();
    fs::write(&broken, &source[..source.find("\ndrill ").unwrap()]).unwrap();
    let file = dir.path().join("broken.sqlite");
    let mut desk = Desk::new(&file, &broken, MORNING);
    assert_eq!(touch(&mut desk, "Ana").body["gives"], 2);
    let reply = touch(&mut desk, "Ben");
    assert_eq!(reply.body["code"], "app_fault", "{}", reply.body);
    let out = dir.path().join("report.json");
    let (ok, made) = frag(&["report", text(&file), "1", "--out", text(&out)]);
    assert!(ok, "{made}");
    let mut report: Value = serde_json::from_str(&fs::read_to_string(&out).unwrap()).unwrap();
    let (ok, ran) = frag(&["reproduce", text(&out)]);
    assert!(
        ok && ran["reports"][0]["error"] == "Division by zero",
        "{ran}"
    );
    report["image"] = Value::Null;
    let told = report.to_string();
    for name in ["Lane 1", "Ana", "Ben"] {
        assert!(!told.contains(name), "{name} in {told}");
    }
    let (ok, ran) = frag(&["--app", text(&broken), "reproduce", text(&out)]);
    assert!(!ok, "{ran}");
    let (ok, ran) = frag(&["--app", text(&app), "reproduce", text(&out)]);
    assert!(ok && ran["reports"][0]["passes"] == true, "{ran}");
}

#[test]
fn a_program_that_is_only_called_is_checked_and_run() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("log.shr");
    let program = "app Log\n\ntable lines { id: Int, who: Text, at: DateTime }\n\npub(cli, http) spark note() -> Int:\n    needs lines.write\n    lines.insert(who: me(), at: now())\n    return seconds(lines.min(at) ?? now(), now())\n";
    fs::write(&app, program).unwrap();
    let say = |args: &[&str]| {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_frag"))
            .args(args)
            .output()
            .unwrap();
        let all = [output.stdout, output.stderr].concat();
        String::from_utf8(all).unwrap()
    };
    let check = ["check", text(&app)];
    assert_eq!(say(&check), "Log is fine. It has no drills yet.\n");
    let drill = "drill \"Two\":\n    now 2026-07-04T09:00:30\n    call note() expect gives 0\n    now 2026-07-04T09:01:15\n    me \"Ana\"\n    call note() expect gives 45\n    expect undo\n    human undo\n    expect not undo\n";
    fs::write(&app, format!("{program}\n{drill}")).unwrap();
    let said = say(&check);
    assert!(
        said.starts_with("Log is fine. 1 drill passed.\nThe heaviest action is note with ")
            && said.lines().count() == 2,
        "{said}"
    );
    let said = say(&["look", text(&app)]);
    let instead = format!("Use it with `frag run {}`, or add one", text(&app));
    assert!(said.contains(&instead), "{said}");
    let said = say(&["hunt", text(&app), "--text"]);
    assert!(said.contains("No mistake found"), "{said}");
}
