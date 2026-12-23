//! `me()` is whoever acts or looks. A page can be for one person then, so
//! nothing that the host sends to somebody else may have a part of it.
mod support;

use serde_json::{Value, json};
use shrapnel::room::{Access, Reply, Role, storage::Database};
use std::{
    fs,
    path::{Path, PathBuf},
};
use support::{Desk, frag, image, says, text};

const ROTA: &str = r#"app Rota

table people { id: Int, name: Text, boss: Bool = false }
table shifts { id: Int, day: Date, owner: Text = "", note: Text = "" }

fn boss() -> Bool:
    needs people.read
    return people.count(name: me(), boss: true) > 0

pub(web) spark take(id: Int):
    needs shifts.write
    let shift = shifts.get(id)
    require shift.owner == "" else "Somebody has it already."
    shifts.update(id, owner: me())
    say "It is for {me()} now."

pub(web) spark tell(note: Text):
    needs shifts.write
    let mine = shifts.find(owner: me())
    require mine != none else "{me()} has no shift."
    shifts.update(mine, note: note)

pub(web) final spark free(id: Int):
    needs shifts.write, people.read
    require boss() else "Only a boss can do that."
    shifts.update(id, owner: "", note: "")

pub(agent) draft ask(id: Int, why: Text):
    needs shifts.write
    shifts.update(id, owner: me(), note: why)

page "Rota":
    needs people.read, shifts.read
    title "For {me()}"
    metric "Mine" shifts.count(owner: me())
    for shift in shifts by day:
        let day = format(shift.day, "D MMM")
        if shift.owner == "":
            button "Take" detail day -> take(shift.id)
            form "Ask" detail day -> ask:
                bind id = shift.id
                field why "Why"
        else if shift.owner == me():
            text "{day} is yours: {shift.note}"
        if boss():
            text "{day} is for {shift.owner}"
            button "Free" detail day -> free(shift.id)
    form "Tell" -> tell:
        field note "Note"
    save "Mine" as "mine.csv":
        table "Day", "Note":
            for shift in shifts where shift.owner == me():
                row shift.day, shift.note
"#;

const ZOE: &str = "Zoë van der Berg";

fn rows() -> Value {
    json!({"people":[{"id":1,"name":"Maya","boss":true},{"id":2,"name":"Jonas"},{"id":3,"name":ZOE}],
        "shifts":[{"id":1,"day":"2026-08-03"},{"id":2,"day":"2026-08-04"}]})
}

fn write(dir: &Path, name: &str, source: &str) -> PathBuf {
    let app = dir.join(format!("{name}.shr"));
    fs::write(&app, source).unwrap();
    fs::write(app.with_extension("seed.json"), rows().to_string()).unwrap();
    app
}

fn rota(dir: &Path) -> (PathBuf, PathBuf, Desk) {
    let (app, file) = (write(dir, "rota", ROTA), dir.join("rota.sqlite"));
    let desk = Desk::new(&file, &app, "2026-08-01T09:00:00");
    (app, file, desk)
}

fn see(desk: &mut Desk, who: &str, role: Role, more: Value) -> Value {
    let mut body = json!({"op":"view"});
    let more = more.as_object().unwrap().clone();
    body.as_object_mut().unwrap().extend(more);
    let reply = desk.ask(who, role, &body);
    assert_eq!(reply.status, 200, "{}", reply.body);
    reply.body
}

/// Somebody presses a button that their own page has.
fn press(desk: &mut Desk, who: &str, role: Role, label: &str, fields: Value) -> Reply {
    let view = see(desk, who, role, json!({}));
    let (label, detail) = label.split_once('/').unwrap_or((label, ""));
    let mut choices = view["choices"].as_array().unwrap().iter();
    let choice = choices
        .find(|it| it["label"] == label && (detail.is_empty() || it["detail"] == detail))
        .unwrap_or_else(|| panic!("No {label} for {who} in {view}"));
    let at = view["at"].clone();
    desk.seed += 1;
    let body = json!({"op":"change","room":"main","at":at,"id":format!("{at}-{}", desk.seed),
        "offer":choice["form_id"],
        "action":{"kind":"choose","choice":choice["number"],"fields":fields}});
    desk.ask(who, role, &body)
}

fn does(desk: &mut Desk, who: &str, label: &str, fields: Value) -> Value {
    let role = match who {
        "Bot" => Role::Agent,
        _ => Role::Reviewer,
    };
    let reply = press(desk, who, role, label, fields);
    assert_eq!(reply.status, 200, "{label}: {}", reply.body);
    reply.body
}

/// What their page says, without the name of its file.
fn page(desk: &mut Desk, who: &str, role: Role) -> Vec<String> {
    let mut lines = says(&see(desk, who, role, json!({})));
    assert_eq!(lines.pop().as_deref(), Some("Mine"));
    lines
}

fn go(desk: &mut Desk, who: &str, to: usize) -> Reply {
    let at = see(desk, who, Role::Reviewer, json!({}))["at"].clone();
    let body = json!({"op":"change","room":"main","at":at,"id":format!("undo-{at}-{to}"),
        "action":{"kind":"undo","to":to}});
    desk.ask(who, Role::Reviewer, &body)
}

fn cutting(file: &Path) -> Value {
    let (ok, state) = frag(&["state", text(file), "--json"]);
    assert!(ok, "{state}");
    state["tables"].clone()
}

#[test]
fn an_action_and_a_page_know_who_is_there() {
    let dir = tempfile::tempdir().unwrap();
    let (_, file, mut desk) = rota(dir.path());
    let receipt = does(&mut desk, ZOE, "Take/3 Aug", json!({}));
    assert_eq!(receipt["said"], json!([format!("It is for {ZOE} now.")]));
    does(&mut desk, "Jonas", "Take/4 Aug", json!({}));
    does(&mut desk, "Jonas", "Tell", json!({"note":"Late"}));

    // One after the other, so that a page that was kept is for somebody else.
    let pages = |desk: &mut Desk| {
        let each = [ZOE, "Jonas", "Maya", "Eve", ZOE, "Jonas"];
        each.map(|who| page(desk, who, Role::Reviewer))
    };
    let shown = pages(&mut desk);
    assert_eq!(
        shown[0],
        [&format!("For {ZOE}"), "Mine: 1", "3 Aug is yours: "]
    );
    assert_eq!(shown[1], ["For Jonas", "Mine: 1", "4 Aug is yours: Late"]);
    let boss = [
        "For Maya",
        "Mine: 0",
        &format!("3 Aug is for {ZOE}"),
        "4 Aug is for Jonas",
    ];
    assert_eq!(shown[2], boss);
    assert_eq!(shown[3], ["For Eve", "Mine: 0"]);
    assert_eq!((&shown[4], &shown[5]), (&shown[0], &shown[1]));
    for role in [Role::Agent, Role::Observer] {
        assert_eq!(page(&mut desk, "Jonas", role), shown[1]);
    }

    // The name is in the record, so whoever repeats it comes to the same.
    let proof = desk.verify();
    drop(desk);
    assert_eq!(Database::verify(&file).unwrap(), proof);
    let mut desk = Desk::again(&file, "2026-08-02T09:00:00");
    assert_eq!(pages(&mut desk), shown);
    assert_eq!(cutting(&file)["shifts"][0]["owner"], ZOE);
}

#[test]
fn nobody_gets_what_is_for_somebody_else() {
    let dir = tempfile::tempdir().unwrap();
    let (_, _, mut desk) = rota(dir.path());
    does(&mut desk, ZOE, "Take/3 Aug", json!({}));
    does(&mut desk, ZOE, "Tell", json!({"note":"My secret"}));
    let refused = press(
        &mut desk,
        "Jonas",
        Role::Reviewer,
        "Tell",
        json!({"note":"Hush"}),
    );
    assert_eq!(refused.body["error"], "Jonas has no shift.");
    does(&mut desk, "Bot", "Ask/4 Aug", json!({"why":"A plan"}));

    let whole = see(&mut desk, ZOE, Role::Reviewer, json!({}));
    let words: Vec<_> = (0..2)
        .map(|at| {
            (
                &whole["history"][at]["label"],
                &whole["history"][at]["filled"],
            )
        })
        .collect();
    let (take, tell, note) = (json!("Take"), json!("Tell"), json!("Note: My secret"));
    assert_eq!(words, [(&take, &Value::Null), (&tell, &note)]);
    assert_eq!(whole["history"][0]["said"], format!("It is for {ZOE} now."));
    assert!(whole.get("refused").is_none(), "{whole}");

    // Others see that something happened, whatever way they ask.
    let ways = [
        json!({}),
        json!({"brief":true}),
        json!({"at":2}),
        json!({"at":1}),
    ];
    for (who, role) in [
        ("Jonas", Role::Reviewer),
        ("Maya", Role::Reviewer),
        ("Other-bot", Role::Agent),
        ("Eve", Role::Observer),
    ] {
        for way in &ways {
            let view = see(&mut desk, who, role, way.clone());
            let shown = view.to_string();
            for secret in ["secret", "It is for", "Tell\",\"n", "Hush"] {
                let own = secret == "Hush" && who == "Jonas";
                assert!(own || !shown.contains(secret), "{who} {way}: {shown}");
            }
            assert_eq!(
                view["history"][0],
                json!({"at":1,"kind":"applied"}),
                "{who}"
            );
            if who != "Maya" {
                assert!(!shown.contains("Zoë"), "{who} {way}: {shown}");
            }
        }
        let file = desk.ask(
            who,
            role,
            &json!({"op":"file","at":3,"number":1,"file":"mine.csv"}),
        );
        assert_eq!(
            file.body["text"].as_str().unwrap().lines().count(),
            1,
            "{who}"
        );
    }
    let file = json!({"op":"file","at":3,"number":1,"file":"mine.csv"});
    let own = desk.ask(ZOE, Role::Reviewer, &file).body;
    assert!(own["text"].as_str().unwrap().contains("My secret"), "{own}");

    // What a rule said is between the app and whoever tried it.
    let own = see(&mut desk, "Jonas", Role::Reviewer, json!({}));
    assert_eq!(own["refused"][0]["reason"], "Jonas has no shift.");
    // And an undo that can't be names nobody.
    let reply = go(&mut desk, "Jonas", 1);
    let error = reply.body["error"].as_str().unwrap();
    assert!(
        error.starts_with("There is nothing to undo here."),
        "{error}"
    );
    // Nor does a check of it all tell by its size what a step had in it.
    let check = desk.ask("Jonas", Role::Reviewer, &json!({"op":"verify"}));
    assert_eq!(check.body["events"], 3);
    assert!(check.body.get("bytes").is_none(), "{}", check.body);
}

#[test]
fn a_draft_is_by_whoever_wrote_it() {
    let dir = tempfile::tempdir().unwrap();
    let (_, file, mut desk) = rota(dir.path());
    does(&mut desk, "Bot", "Ask/3 Aug", json!({"why":"A plan"}));
    let reviews = |desk: &mut Desk, who: &str, role| {
        let view = see(desk, who, role, json!({}));
        view["reviews"].as_array().unwrap().len()
    };
    assert_eq!(reviews(&mut desk, "Bot", Role::Agent), 1);
    assert_eq!(reviews(&mut desk, "Maya", Role::Reviewer), 1);
    assert_eq!(reviews(&mut desk, "Other-bot", Role::Agent), 0);
    assert_eq!(reviews(&mut desk, "Eve", Role::Observer), 0);

    let decide = |desk: &mut Desk, at: usize, action: Value| {
        let body =
            json!({"op":"change","room":"main","at":at,"id":format!("d{at}"),"action":action});
        let reply = desk.ask("Maya", Role::Reviewer, &body);
        assert_eq!(reply.status, 200, "{}", reply.body);
    };
    let no = json!({"kind":"reject","proposal":1,"reason":"Not that one"});
    decide(&mut desk, 1, no);
    does(&mut desk, "Bot", "Ask/4 Aug", json!({"why":"Another plan"}));
    decide(&mut desk, 3, json!({"kind":"approve","proposal":3}));
    assert_eq!(cutting(&file)["shifts"][1]["owner"], "Bot");

    // Whoever wrote it gets to know what became of it.
    let own = see(&mut desk, "Bot", Role::Agent, json!({}));
    assert_eq!(own["history"][1]["reason"], "Not that one");
    assert_eq!(own["history"][3]["actor"]["id"], "Maya");
    let other = see(&mut desk, "Other-bot", Role::Agent, json!({}));
    let kinds = ["proposed", "rejected", "proposed", "approved"];
    let bare = kinds.iter().enumerate();
    let bare: Vec<_> = bare
        .map(|(at, kind)| json!({"at":at + 1,"kind":kind}))
        .collect();
    assert_eq!(other["history"], json!(bare));

    // The host goes on from what it saved, and then still knows whose it was.
    drop(desk);
    let mut desk = Desk::again(&file, "2026-08-02T09:00:00");
    let again = see(&mut desk, "Bot", Role::Agent, json!({}));
    assert_eq!(again["history"], own["history"]);
}

#[test]
fn a_decision_that_nobody_can_take_back() {
    let dir = tempfile::tempdir().unwrap();
    let (_, file, mut desk) = rota(dir.path());
    does(&mut desk, "Maya", "Take/3 Aug", json!({}));
    let undo = |desk: &mut Desk| see(desk, "Maya", Role::Reviewer, json!({}))["undo"].clone();
    assert_eq!(undo(&mut desk)["label"], "Take");
    does(&mut desk, "Maya", "Free/3 Aug", json!({}));
    assert_eq!(undo(&mut desk), Value::Null);
    let ended = "The last change can't be taken back, and neither can what was done before it.";
    for to in 0..2 {
        assert_eq!(go(&mut desk, "Maya", to).body["error"], ended);
    }
    drop(desk);
    let mut desk = Desk::again(&file, "2026-08-01T09:00:00");
    assert_eq!(go(&mut desk, "Maya", 1).body["error"], ended);

    // Undo starts again with the next one, and stops there.
    does(&mut desk, "Maya", "Take/4 Aug", json!({}));
    assert_eq!(undo(&mut desk)["to"], 2);
    assert_eq!(go(&mut desk, "Maya", 2).status, 200);
    assert_eq!(undo(&mut desk), Value::Null);
    assert_ne!(go(&mut desk, "Maya", 1).status, 200);
    desk.verify();
}

/// The drill in an app of its own, and what went wrong in it.
fn drill(steps: &str) -> Result<(), String> {
    let source = format!(
        "{ROTA}\ndrill \"D\":\n    {}\n",
        steps.trim().replace(" | ", "\n    ")
    );
    let program = shrapnel::language::compile(&source).map_err(|error| format!("{error:#}"))?;
    let (seed, grants) = (program.seed(&rows().to_string()).unwrap(), program.grants());
    shrapnel::room::App::new(program, seed, grants)
        .and_then(|app| app.scenario("D").map(|_| ()))
        .map_err(|error| format!("{error:#}"))
}

#[test]
fn a_drill_says_who_is_there() {
    let right = [
        "expect \"For Human\" | human take(1) | expect \"Mine\" == 1",
        "me \"Jonas\" | human take(1) | expect says \"for Jonas\" | me \"Eve\" | expect \"Mine\" == 0 | expect not \"yours\"",
        "me \"Zoë van der Berg\" | human take(1) | human tell(\"Hi\") | expect \"3 Aug is yours: Hi\"",
        "me \"Jonas\" | human take(1) | expect undo | human undo | expect redo | expect not undo | human redo | expect \"Mine\" == 1",
        "me \"Jonas\" | human take(1) | me \"Maya\" | expect not undo | human undo expect blocked \"There is nothing to undo here. You can take back your own latest changes, until somebody else decides something.\"",
        "me \"Jonas\" | human take(1) | me \"Maya\" | human free(1) | expect not undo | human undo expect blocked \"The last change can't be taken back, and neither can what was done before it.\"",
        "agent ask(1, \"Why\") | me \"Maya\" | approve | expect \"3 Aug is for Agent\" | me \"Agent\" | expect \"Mine\" == 1",
        "me \"Jonas\" | expect saves \"mine.csv\" with \"Day,Note\" | human take(1) | expect saves \"mine.csv\" with \"2026-08-03,\"",
        "me \"Jonas\" | human tell(\"Hi\") expect blocked \"Jonas has no shift.\"",
        "me \"Jonas\" | expect not free(1) | me \"Maya\" | expect free(1)",
    ];
    for steps in right {
        assert_eq!(drill(steps), Ok(()), "{steps}");
    }
    let wrong = [
        ("me Jonas", "me \"Maya\""),
        ("me \" Jonas\"", "1 to 60"),
        ("me \"\"", "1 to 60"),
        ("as \"Jonas\"", "Write `me \"Maya\"` for who does and sees"),
        ("human \"Jonas\" take(1)", "me \"Jonas\""),
        (
            "human take(1) | expect not undo",
            "Human can undo \"Take\".",
        ),
        ("expect undo", "Human has nothing to undo here."),
        ("expect redo", "Human has nothing to redo here."),
        (
            "human undo expect blocked",
            "Give the exact rejection message",
        ),
        (
            "human take(1) | human undo expect blocked \"No\"",
            "Expected the decision to be blocked with \"No\"",
        ),
        (
            "me \"Jonas\" | human free(1) expect blocked \"Only a boss can do that.\"",
            "If that is how it should be, write `expect not free(id: 1)`.",
        ),
    ];
    for (steps, reason) in wrong {
        let error = drill(steps).unwrap_err();
        assert!(error.contains(reason), "{steps}\n{error}");
    }
}

const SPLIT: &str = r#"
pub(web) spark split():
    needs shifts.read
    say "{100 / shifts.count(owner: me(), note: "")} each"
"#;

/// The app with a mistake in it, that only shows for some people.
fn split() -> String {
    let button = "    form \"Tell\"";
    let source = ROTA.replace("\npage \"Rota\"", &format!("{SPLIT}\npage \"Rota\""));
    source.replace(
        button,
        &format!("    button \"Split\" -> split()\n{button}"),
    )
}

#[test]
fn a_report_names_nobody_and_fails_again() {
    let dir = tempfile::tempdir().unwrap();
    let app = write(dir.path(), "split", &split());
    let file = dir.path().join("split.sqlite");
    let mut desk = Desk::new(&file, &app, "2026-08-01T09:00:00");
    does(&mut desk, "Jonas", "Take/4 Aug", json!({}));
    does(&mut desk, ZOE, "Take/3 Aug", json!({}));
    does(&mut desk, ZOE, "Split", json!({}));
    does(&mut desk, ZOE, "Tell", json!({"note":"My secret"}));
    let reply = press(&mut desk, ZOE, Role::Reviewer, "Split", json!({}));
    assert_eq!(reply.body["code"], "app_fault", "{}", reply.body);

    let out = dir.path().join("report.json");
    let (ok, made) = frag(&["report", text(&file), "1", "--out", text(&out)]);
    assert!(ok, "{made}");
    let report = fs::read_to_string(&out).unwrap();
    let report: Value = serde_json::from_str(&report).unwrap();
    let owners = [0, 1].map(|at| &report["rows"]["shifts"][at]["owner"]);
    assert_eq!(owners, ["person 1", "person 2"], "{report}");
    assert_eq!(report["me"], "person 1");
    let mut told = report.clone();
    // The seed is the maker's own.
    told["image"] = Value::Null;
    for name in [ZOE, "Jonas", "Maya", "secret"] {
        assert!(!told.to_string().contains(name), "{told}");
    }

    let again = dir.path().join("again.sqlite");
    let args = ["--app", text(&app), "reproduce", text(&out)];
    let (ok, result) = frag(&[&args[..], &["--out", text(&again)]].concat());
    assert!(!ok && result["reports"][0]["passes"] == false, "{result}");
    // Whoever signs in there has the names of the demo.
    assert_eq!(cutting(&again)["shifts"][0]["owner"], "Lead");

    let count = "shifts.count(owner: me(), note: \"\")";
    let fixed = split().replace(count, &format!("max({count}, 1)"));
    let fixed = write(dir.path(), "fixed", &fixed);
    let (ok, result) = frag(&["--app", text(&fixed), "reproduce", text(&out)]);
    assert!(ok && result["reports"][0]["passes"] == true, "{result}");
}

#[test]
fn a_draft_that_fails_later_is_reported_with_its_author() {
    // It only fails for whoever wrote it, when somebody else approves it.
    let left = "100 / (shifts.count(owner: \"\") - shifts.count(owner: me()))";
    let source = ROTA.replace(
        "    shifts.update(id, owner: me(), note: why)",
        &format!("    let left = {left}\n    shifts.update(id, owner: me(), note: \"{{left}}\")"),
    );
    let dir = tempfile::tempdir().unwrap();
    let (app, file) = (
        write(dir.path(), "late", &source),
        dir.path().join("late.sqlite"),
    );
    let mut desk = Desk::new(&file, &app, "2026-08-01T09:00:00");
    does(&mut desk, "Bot", "Ask/3 Aug", json!({"why":"Hi"}));
    let approve = json!({"op":"change","room":"main","at":1,"id":"a","action":{"kind":"approve","proposal":1}});
    assert_eq!(desk.ask("Maya", Role::Reviewer, &approve).status, 200);
    let reply = press(
        &mut desk,
        "Bot",
        Role::Agent,
        "Ask/4 Aug",
        json!({"why":"Hi"}),
    );
    assert_eq!(reply.body["code"], "app_fault", "{}", reply.body);
    let out = dir.path().join("report.json");
    let (ok, made) = frag(&["report", text(&file), "1", "--out", text(&out)]);
    assert!(ok && made["runs"] == true, "{made}");
    let (_, result) = frag(&["--app", text(&app), "reproduce", text(&out)]);
    assert_eq!(result["reports"][0]["passes"], false, "{result}");
}

#[test]
fn a_hunt_goes_there_as_somebody_that_the_rows_know() {
    let dir = tempfile::tempdir().unwrap();
    let old = write(dir.path(), "old", ROTA);
    let rule = "    require boss() else \"Only a boss can do that.\"\n";
    assert!(ROTA.contains(rule));
    let more =
        format!("{rule}    require shifts.count(owner: me()) > 0 else \"Take one yourself.\"\n");
    let new = write(dir.path(), "new", &ROTA.replace(rule, &more));
    let report = support::hunt(&new, &old);
    let case = &report["case"];
    assert_eq!(case["steps"][0]["actor"], "Maya", "{report}");
    let drill = case["drill"].as_str().unwrap();
    assert!(drill.contains("me \"Maya\"\n    human free("), "{drill}");
    let app = write(
        dir.path(),
        "drilled",
        &format!("{}\n{drill}", ROTA.replace(rule, &more)),
    );
    let (ok, result) = frag(&["test", text(&app)]);
    assert!(ok, "{result}");

    // Only on the page of a boss is there something to divide by.
    let wrong = "text \"{day} is for {shift.owner}: {10 / shifts.count(owner: \"\")}\"";
    let source = ROTA.replace("text \"{day} is for {shift.owner}\"", wrong);
    let (_, report) = frag(&["hunt", text(&write(dir.path(), "wrong", &source))]);
    let mistake = &report["mistakes"][0];
    assert_eq!(mistake["error"], "Division by zero", "{report}");
    let last = mistake["steps"].as_array().unwrap().last().unwrap();
    assert_eq!(last["actor"], "Maya", "{report}");
}

/// Only a boss has these words, and they need a shift that nobody took.
fn shared() -> String {
    let wrong = "text \"{day} is for {shift.owner}: {10 / shifts.count(owner: \"\")}\"";
    ROTA.replace("text \"{day} is for {shift.owner}\"", wrong)
}

#[test]
fn a_decision_leaves_the_page_of_others_open() {
    let dir = tempfile::tempdir().unwrap();
    let app = write(dir.path(), "shared", &shared());
    let file = dir.path().join("shared.sqlite");
    let mut desk = Desk::new(&file, &app, "2026-08-01T09:00:00");
    does(&mut desk, "Jonas", "Take/3 Aug", json!({}));
    // This is fine for Zoë, and would lock Maya out.
    let reply = press(&mut desk, ZOE, Role::Reviewer, "Take/4 Aug", json!({}));
    assert_eq!(reply.body["code"], "app_fault", "{}", reply.body);
    let said = reply.body["error"].as_str().unwrap();
    assert!(
        said.starts_with("The page of somebody else fails after that: "),
        "{said}"
    );
    page(&mut desk, "Maya", Role::Reviewer);
    desk.verify();

    let out = dir.path().join("report.json");
    let (ok, made) = frag(&["report", text(&file), "1", "--out", text(&out)]);
    assert!(ok && made["runs"] == true, "{made}");
    let again = |source: &str| {
        let app = write(dir.path(), "again", source);
        let (_, result) = frag(&["--app", text(&app), "reproduce", text(&out)]);
        result["reports"][0]["passes"].clone()
    };
    assert_eq!(again(&shared()), false);
    assert_eq!(again(&ROTA.replace("Take", "Take it")), true);
}

#[test]
fn a_page_that_failed_before_stops_nobody_else() {
    // On the second of a month a boss can't look.
    let late = "text \"{day} is for {shift.owner}: {10 / (day(today()) - 2)}\"";
    let source = ROTA.replace("text \"{day} is for {shift.owner}\"", late);
    // A name of a column goes before a function.
    let source = source
        .replace("let day = ", "let on = ")
        .replace("{day}", "{on}");
    let source = source.replace("detail day", "detail on");
    let dir = tempfile::tempdir().unwrap();
    let app = write(dir.path(), "late", &source);
    let file = dir.path().join("late.sqlite");
    let mut desk = Desk::new(&file, &app, "2026-08-02T09:00:00");
    does(&mut desk, "Jonas", "Take/3 Aug", json!({}));
    let look = json!({"op":"view"});
    assert_ne!(desk.ask("Maya", Role::Reviewer, &look).status, 200);
}

#[test]
fn a_check_looks_at_the_page_of_those_in_the_first_rows() {
    let dir = tempfile::tempdir().unwrap();
    let check = |source: &str| {
        let app = write(dir.path(), "check", source);
        frag(&["check", text(&app), "--json"]).1
    };
    // The page of a boss has the most on it.
    assert_eq!(check(ROTA)["page"]["seen_by"], "Maya");
    let app = text(&dir.path().join("check.shr")).to_owned();
    let (_, short) = frag(&["check", &app]);
    let whose =
        |line: &str| line.starts_with("The page takes ") && line.ends_with("seed, for Maya.");
    assert!(short.as_str().unwrap().lines().any(whose), "{short}");
    assert!(check(&plain())["page"].get("seen_by").is_none());

    // Only she can delete a shift, and the page can't do without.
    let source = ROTA
        .replace("update(id, owner: \"\", note: \"\")", "delete(id)")
        .replace(
            "title \"For",
            "text \"{1 / shifts.count()}\"\n    title \"For",
        );
    let error = check(&source).to_string();
    assert!(
        error.contains("The page fails once somebody has deleted all"),
        "{error}"
    );
    assert!(error.contains("the last with \\\"Free"), "{error}");
}

#[test]
fn a_hunt_brings_others_where_the_rows_name_nobody() {
    let source = r#"app Deploys

table deploys { id: Int, what: Text, by: Text }
table oks { id: Int, deploy: Int, who: Text }

pub(web) spark ask(what: Text):
    needs deploys.write
    deploys.insert(what: what, by: me())

pub(web) spark agree(id: Int):
    needs deploys.read, oks.write
    let deploy = deploys.get(id)
    require deploy.by != me() else "Somebody else has to agree."
    require oks.count(deploy: id, who: me()) == 0 else "You did."
    oks.insert(deploy: id, who: me())
    say "{1 / (oks.count(deploy: id) - 2)}"

page "Deploys":
    needs deploys.read
    for deploy in deploys:
        button "Agree" detail "{deploy.id}" -> agree(deploy.id)
    form "Ask" -> ask:
        field what "What"
"#;
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("deploys.shr");
    fs::write(&app, source).unwrap();
    let (_, report) = frag(&["hunt", text(&app)]);
    let mistake = &report["mistakes"][0];
    assert_eq!(mistake["error"], "Division by zero", "{report}");
    let steps = mistake["steps"].as_array().unwrap().iter();
    let actors: Vec<_> = steps.map(|step| step["actor"].as_str().unwrap()).collect();
    assert_eq!(actors, ["Human", "Somebody", "Somebody else"]);
}

/// How long a note was needs that note, and no names.
#[test]
fn a_report_asks_for_no_names_that_make_no_difference() {
    let source = ROTA.replace(
        "    shifts.update(mine, note: note)",
        "    let part = 12 / (len(note) - 3)\n    shifts.update(mine, note: \"{note}{part}\")",
    );
    let dir = tempfile::tempdir().unwrap();
    let app = write(dir.path(), "long", &source);
    let file = dir.path().join("long.sqlite");
    let mut desk = Desk::new(&file, &app, "2026-08-01T09:00:00");
    does(&mut desk, ZOE, "Take/3 Aug", json!({}));
    let reply = press(
        &mut desk,
        ZOE,
        Role::Reviewer,
        "Tell",
        json!({"note":"abc"}),
    );
    assert_eq!(reply.body["code"], "app_fault", "{}", reply.body);
    let out = dir.path().join("report.json");
    let args = [
        "report",
        text(&file),
        "1",
        "--with-text",
        "--out",
        text(&out),
    ];
    let (ok, made) = frag(&args);
    assert!(ok, "{made}");
    assert_eq!(made["needs_text"], json!(["tell.note"]));
    let report: Value = serde_json::from_slice(&fs::read(&out).unwrap()).unwrap();
    assert_eq!(report["rows"]["shifts"][0]["owner"], "person 1");
}

/// Everybody has a row, so what somebody else does can break their page.
#[test]
fn a_decision_has_to_leave_a_page_for_whoever_makes_it() {
    let source = ROTA.replace(
        "    form \"Tell\"",
        "    text \"{12 / (2 - shifts.count(owner: me()))} hours\"\n    form \"Tell\"",
    );
    let dir = tempfile::tempdir().unwrap();
    let (app, file) = (
        write(dir.path(), "both", &source),
        dir.path().join("both.sqlite"),
    );
    let mut desk = Desk::new(&file, &app, "2026-08-01T09:00:00");
    does(&mut desk, "Jonas", "Take/3 Aug", json!({}));
    let reply = press(&mut desk, "Jonas", Role::Reviewer, "Take/4 Aug", json!({}));
    assert_eq!(reply.body["code"], "app_fault", "{}", reply.body);
    does(&mut desk, "Maya", "Take/4 Aug", json!({}));

    // A new version opens for everybody who was here, not only for strangers.
    drop(desk);
    let source = source.replace(
        "(2 - shifts.count(owner: me()))",
        "(1 - shifts.count(owner: me()))",
    );
    let next = write(dir.path(), "next", &source);
    let (ok, report) = frag(&["--app", text(&next), "upgrade", text(&file)]);
    assert!(
        !ok && report.to_string().contains("Division by zero"),
        "{report}"
    );
}

/// The same app from before there was `me()`.
fn plain() -> String {
    ROTA.replace("me()", "\"Jonas\"")
        .replace("title \"For {\"Jonas\"}\"", "title \"For Jonas\"")
        .replace("\"It is for {\"Jonas\"} now.\"", "\"It is taken.\"")
        .replace("\"{\"Jonas\"} has no shift.\"", "\"No shift.\"")
}

#[test]
fn an_older_session_begins_to_ask_who_is_there() {
    let dir = tempfile::tempdir().unwrap();
    let (app, file) = (
        write(dir.path(), "plain", &plain()),
        dir.path().join("plain.sqlite"),
    );
    let mut desk = Desk::new(&file, &app, "2026-08-01T09:00:00");
    does(&mut desk, "Jonas", "Take/3 Aug", json!({}));
    does(&mut desk, "Maya", "Tell", json!({"note":"Mine"}));
    let shared = see(&mut desk, "Eve", Role::Reviewer, json!({}));
    assert_eq!(shared["history"][0]["label"], "Take");
    drop(desk);

    let next = write(dir.path(), "next", ROTA);
    let args = ["--app", text(&next), "upgrade", text(&file)];
    let (_, preview) = frag(&args);
    let changed = preview["differences"].as_array().unwrap();
    assert_eq!(changed.len(), 1, "{preview}");
    assert_eq!(changed[0]["blocked"], "Maya has no shift.", "{preview}");
    assert_eq!(preview["numbers_today"][0]["seen_by"], "Maya", "{preview}");
    let code = preview["approve"].as_str().unwrap();
    let (ok, done) = frag(&[&args[..], &["--approve", &code[..12]]].concat());
    assert!(ok, "{done}");
    let mut desk = Desk::again(&file, "2026-08-02T09:00:00");
    let view = see(&mut desk, "Eve", Role::Reviewer, json!({}));
    assert_eq!(view["history"][0], json!({"at":1,"kind":"applied"}));
    assert_eq!(view["history"][2]["kind"], "upgraded");
    assert!(view["history"][2]["label"].is_string(), "{view}");
    does(&mut desk, "Maya", "Take/4 Aug", json!({}));
    desk.verify();
    drop(desk);

    // Back to a version that doesn't ask, others still aren't told who it was.
    let (_, preview) = frag(&["revert", text(&file)]);
    let code = preview["approve"].as_str().unwrap();
    let (ok, done) = frag(&["revert", text(&file), "--approve", code]);
    assert!(ok, "{done}");
    let mut desk = Desk::again(&file, "2026-08-02T09:00:00");
    does(&mut desk, "Maya", "Tell", json!({"note":"Ours"}));
    let view = see(&mut desk, "Eve", Role::Reviewer, json!({}));
    assert_eq!(
        view["history"].as_array().unwrap().last(),
        Some(&json!({"at":6,"kind":"applied"}))
    );
    let reply = go(&mut desk, "Eve", 5);
    assert_eq!(reply.status, 409, "{}", reply.body);
    assert!(!reply.body.to_string().contains("Maya"), "{}", reply.body);
}

#[test]
fn a_recording_is_made_again_with_the_same_names() {
    let dir = tempfile::tempdir().unwrap();
    let (app, file, mut desk) = rota(dir.path());
    does(&mut desk, ZOE, "Take/3 Aug", json!({}));
    does(&mut desk, "Maya", "Free/3 Aug", json!({}));
    does(&mut desk, "Bot", "Ask/3 Aug", json!({"why":"A plan"}));
    let whole = dir.path().join("whole.json");
    fs::write(&whole, desk.recording().to_string()).unwrap();
    let copy = dir.path().join("copy.sqlite");
    let proof = Database::restore_recording(&whole, &copy, image(&app), None).unwrap();
    assert_eq!(proof, desk.verify());

    let page = "text \"{day} is yours: {shift.note}\"";
    let other = ROTA.replace(page, "text \"{day} is all yours: {shift.note}\"");
    let other = write(dir.path(), "other", &other);
    let (_, report) = frag(&["--app", text(&other), "compare", "--from", text(&file)]);
    assert_eq!(report["first_difference"]["seen_by"], ZOE, "{report}");
}

#[test]
fn where_one_person_uses_it_they_are_you() {
    let source = ROTA.replace("pub(web) spark take", "pub(web, cli) spark take");
    let dir = tempfile::tempdir().unwrap();
    let app = write(
        dir.path(),
        "alone",
        &source.replace("pub(agent) draft", "pub(web, agent) spark"),
    );
    let play = |more: &[&str]| frag(&[&["--app", text(&app), "play"], more].concat());
    let (ok, frame) = play(&["1"]);
    assert!(ok, "{frame}");
    let shown = frame["elements"].to_string();
    assert!(
        shown.contains("For You") && shown.contains("is yours"),
        "{shown}"
    );
    let db = dir.path().join("alone.db");
    let db = text(&db);
    let (ok, done) = frag(&[
        "--app",
        text(&app),
        "--db",
        db,
        "call",
        "take",
        "{\"id\":1}",
    ]);
    assert!(ok, "{done}");
    let (_, state) = frag(&["--app", text(&app), "--db", db, "state"]);
    assert!(state.to_string().contains("\"owner\":\"You\""), "{state}");
}

#[test]
fn a_person_can_have_any_name() {
    let member = |id: &str, n: usize| json!({"id":id,"role":"reviewer","key":format!("{n:0>40}")});
    let keyed = |ids: &[&str]| {
        let list: Vec<_> = ids
            .iter()
            .enumerate()
            .map(|(n, id)| member(id, n))
            .collect();
        Access::keyed(&json!(list).to_string()).map_err(|error| error.to_string())
    };
    let long = "é".repeat(60);
    let access = keyed(&[ZOE, "李雷", "o'Brien, J.", &long]).unwrap();
    let found = access.authenticate(&format!("Bearer {:0>40}", 0)).unwrap();
    assert_eq!(found.id, ZOE);
    for wrong in ["", " Ana", "Ana ", "An\na", &format!("{long}e")] {
        let error = keyed(&["Bo", wrong]).err().unwrap();
        assert!(error.contains("1 to 60 letters"), "{wrong:?}: {error}");
    }
    let error = keyed(&["Zoë", "ZOË"]).err().unwrap();
    assert!(error.contains("Capitals make no difference"), "{error}");
}

#[test]
fn other_words_for_whoever_is_there_lead_to_me() {
    let wrong = |from: &str, to: &str| {
        assert!(ROTA.contains(from), "{from}");
        let source = ROTA.replacen(from, to, 1);
        format!("{:#}", shrapnel::language::compile(&source).err().unwrap())
    };
    for word in [
        "actor()",
        "user()",
        "whoami()",
        "current_user",
        "current_user()",
        "user.name",
        "me",
    ] {
        let error = wrong(
            "require mine != none else \"{me()}",
            &format!("require mine != none else \"{{{word}}}"),
        );
        assert!(error.contains("Write `me()`."), "{word}: {error}");
        let error = wrong("find(owner: me())", &format!("find(owner: {word})"));
        assert!(error.contains("Write `me()`."), "{word}: {error}");
    }
    for (from, to, why) in [
        ("find(owner: me())", "find(owner: me(1))", "me()"),
        (
            "find(owner: me())",
            "find(owner: me().name)",
            "`me()` is only the name",
        ),
        (
            "find(owner: me())",
            "find(owner: me.name)",
            "`me()` is only the name",
        ),
        (
            "shifts.find(owner: me())",
            "shifts.first(owner: me())",
            "`shifts.find(…)` gives the ID of the first row",
        ),
        (
            "pub(web) final spark",
            "pub(web) spark final",
            "pub(web) final spark",
        ),
        (
            "pub(web) final spark",
            "final pub(web) spark",
            "pub(web) final spark",
        ),
        (
            "pub(web) final spark free(id: Int)",
            "pub(web, final) spark free(id: Int)",
            "pub(web) final spark",
        ),
        (
            "pub(web) final spark free(id: Int)",
            "pub(web) spark free(id: Int) final",
            "pub(web) final spark",
        ),
        (
            "pub(agent) draft",
            "pub(agent) final draft",
            "Leave out `final`.",
        ),
    ] {
        let error = wrong(from, to);
        assert!(error.contains(why), "{to}: {error}");
    }
}
