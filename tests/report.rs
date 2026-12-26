//! What failed on one machine fails the same way on another, with fewer rows
//! and without people's words.
mod support;
use serde_json::{Value, json};
use shrapnel::{
    language::compile,
    room::{
        Actor, Image, Reply, Role, parse_request,
        report::Report,
        storage::{Database, Moved},
        upgrade::{Fill, Plan, Release},
    },
};
use std::time::{Duration, Instant};
use support::{
    Desk, frag, frag_at,
    lending::{LoanDesk, changed, own},
    text,
};

const TAB: &str = include_str!("../examples/tab/tab.shr");
const SHARE: &str = "    return dollars / people\n";
const FIXED: &str = "    if people == 0:\n        return dollars\n    return dollars / people\n";
const EMPTY: &str = r#"{"people":[],"bills":[]}"#;

fn edit(source: &str, old: &str, new: &str) -> String {
    assert_eq!(source.matches(old).count(), 1, "{old}");
    source.replace(old, new)
}
fn image(source: &str, seed: &str) -> Image {
    Image {
        source: source.into(),
        seed: seed.into(),
        grants: compile(source).unwrap().grants(),
        tenant: None,
        drill_seed: None,
    }
}
fn tab(old: &str, new: &str) -> Image {
    image(&edit(TAB, old, new), EMPTY)
}
fn person(id: &str, role: Role) -> Actor {
    Actor {
        id: id.into(),
        role,
    }
}

struct Session {
    db: Database,
    path: std::path::PathBuf,
    turns: usize,
    _dir: tempfile::TempDir,
}

impl Session {
    fn new(image: Image) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.sqlite");
        Self {
            db: Database::open(&path, image).unwrap(),
            path,
            turns: 0,
            _dir: dir,
        }
    }
    fn reopen(&mut self) {
        let image = Database::read_image(&self.path).unwrap();
        self.db = Database::open(&self.path, image).unwrap();
    }
    fn send(&mut self, actor: &Actor, body: Value) -> (u16, Value) {
        let input = parse_request(&serde_json::to_vec(&body).unwrap()).unwrap();
        let Reply { status, body } = self.db.dispatch(actor, input).unwrap();
        (status, body)
    }
    fn view(&mut self) -> Value {
        self.send(&person("Lead", Role::Reviewer), json!({"op":"view"}))
            .1
    }
    /// By the words on the button, or by the action behind it.
    fn try_as(&mut self, actor: &Actor, choice: &str, fields: Value) -> (u16, Value) {
        let view = self.send(actor, json!({"op":"view"})).1;
        let choices = view["choices"].as_array().unwrap();
        let mut found = choices.iter();
        let found = found.find(|item| item["label"] == choice || item["action"] == choice);
        let number = &found.unwrap_or_else(|| panic!("{choice} in {view}"))["number"];
        self.turns += 1;
        let body = json!({"op":"change","room":"main","at":view["at"],"id":format!("t{}", self.turns),
            "action":{"kind":"choose","choice":number,"fields":fields}});
        self.send(actor, body)
    }
    fn choose(&mut self, choice: &str, fields: Value) -> Value {
        let (status, body) = self.try_as(&person("Lead", Role::Reviewer), choice, fields);
        assert_eq!(status, 200, "{choice}: {body}");
        body
    }
    fn fails(&mut self, choice: &str, fields: Value) -> Value {
        let (status, body) = self.try_as(&person("Lead", Role::Reviewer), choice, fields);
        assert_eq!(status, 422, "{choice}: {body}");
        body
    }
    fn report(&self, number: usize) -> Value {
        json!(Database::report(&self.path, number, false).unwrap())
    }
}

/// As its maker gets it: from bytes, with nothing else.
fn read(report: &Value) -> Report {
    Report::read(&serde_json::to_vec(report).unwrap()).unwrap()
}

/// Nobody is home, and somebody splits a bill.
fn nobody_home() -> Session {
    let mut session = Session::new(image(TAB, EMPTY));
    for name in ["Priya Raman", "Tomás"] {
        session.choose("join", json!({"name":name}));
    }
    for number in 1..40 {
        session.choose(
            "add",
            json!({"what":format!("Corner Café {number}"),"dollars":10 + number}),
        );
    }
    session.choose("Priya Raman is away", json!({}));
    session.choose("Tomás is away", json!({}));
    session
}

#[test]
fn a_mistake_in_the_app_is_not_a_rule_and_changes_nothing() {
    let mut session = nobody_home();
    let before = session.view();
    let body = session.fails("Split Corner Café 7", json!({}));
    assert_eq!(
        body,
        json!({"attempt":1,"code":"app_fault","error":"Division by zero"})
    );
    let rule = session.fails("add", json!({"what":"Tea","dollars":0}));
    assert_eq!(rule["code"], "invalid_choice");
    let after = session.view();
    assert_eq!(after["at"], before["at"]);
    assert_eq!(after["refused"][0]["fault"], true);
    assert!(after["refused"][1].get("fault").is_none());
    let tried = Database::attempts(&session.path).unwrap();
    assert_eq!(
        (&tried[0]["fault"], &tried[1]["fault"]),
        (&json!(true), &json!(false))
    );
    Database::verify(&session.path).unwrap();
    session.reopen();
    assert_eq!(session.view()["refused"], after["refused"]);
}

#[test]
fn a_report_has_what_the_action_read_and_none_of_the_words() {
    let mut session = nobody_home();
    session.fails("Split Corner Café 7", json!({}));
    let report = session.report(1);
    for word in ["Priya", "Tom", "Corner", "Café", "Lead"] {
        assert!(!report.to_string().contains(word), "{word} in {report}");
    }
    // One bill of 39, and both people, since the action counted them.
    assert_eq!(
        report["rows"],
        json!({"bills":[{"id":7,"what":"text 1","dollars":17,"each":0}],
            "people":[{"id":1,"name":"text 2","home":false},{"id":2,"name":"text 3","home":false}]})
    );
    assert_eq!(report["place"][0]["in"], "fn share");
    assert_eq!(report["place"][0]["code"], "return dollars / people");
    assert_eq!(report["place"][1]["in"], "spark split");
    assert_eq!(report["values"], json!({"dollars":17,"people":0}));
    let before = report["before"].as_array().unwrap();
    assert_eq!(
        before.last().unwrap(),
        &json!({"action":"leave","args":{"person":2}})
    );

    let report = read(&report);
    assert!(report.runs());
    let again = report.repeat().unwrap();
    assert_eq!(
        (&again["result"], &again["error"]),
        (&json!("fails"), &json!("Division by zero"))
    );

    // A fix that misses what happened still fails, and a real one does not.
    let count = "    let home = people.count(home: true)\n";
    let guard = |rule: &str| format!("{count}    require {rule} else \"Nobody is home.\"\n");
    let none = Plan::default();
    let wrong = tab(count, &guard("people.count() > 0"));
    assert_eq!(report.with(&wrong, &none).unwrap()["result"], "fails");
    let rule = report.with(&tab(count, &guard("home > 0")), &none).unwrap();
    assert_eq!(
        (&rule["result"], &rule["error"]),
        (&json!("refused"), &json!("Nobody is home."))
    );
    let fixed = report.with(&tab(SHARE, FIXED), &none).unwrap();
    assert_eq!(fixed["result"], "works");
    assert_eq!(
        fixed["changes"],
        json!([{"table":"bills","id":7,"column":"each","recorded":0,"new":17}])
    );
}

#[test]
fn a_fix_can_take_the_choice_away_and_says_what_it_could_not_see() {
    let mut session = nobody_home();
    session.fails("Split Corner Café 39", json!({}));
    let report = session.report(1);
    assert_eq!(report["left_out"], json!({"bills":38}));
    // The same words get the same stand-in as in the rows.
    let bill = json!({"action":"add","args":{"what":"text 1","dollars":49}});
    assert!(report["before"].as_array().unwrap().contains(&bill));
    let report = read(&report);
    let with = |old: &str, new: &str| report.with(&tab(old, new), &Plan::default()).unwrap();

    let button = "            button \"Split {b.what}\" -> split(b.id)\n";
    let hidden = format!("            if people.count(home: true) > 0:\n    {button}");
    let gone = with(button, &hidden);
    assert_eq!(gone["result"], "withdrawn", "{gone}");
    assert_eq!(gone["unseen"], json!({"bills":38}));

    // It read all people, and has them. It has one bill of 39.
    let count = "    let home = people.count(home: true)\n";
    let rule = format!("{count}    require bills.count() < 900 else \"Start a new tab.\"\n");
    let unsure = with(count, &rule);
    assert_eq!(unsure["result"], "fails");
    assert_eq!(unsure["unseen"], json!({"bills":38}));
    assert_eq!(with(SHARE, FIXED)["unseen"], json!({}));
}

#[test]
fn the_same_mistake_has_the_same_name_for_everyone() {
    let mut one = nobody_home();
    one.fails("Split Corner Café 7", json!({}));
    one.fails("Split Corner Café 9", json!({}));
    let mut two = Session::new(image(TAB, EMPTY));
    two.choose("add", json!({"what":"Rent","dollars":900}));
    two.fails("Split Rent", json!({}));
    let id = one.report(1)["id"].clone();
    assert_eq!((&one.report(2)["id"], &two.report(1)["id"]), (&id, &id));
    two.fails("add", json!({"what":"Rent","dollars":0}));
    assert_ne!(two.report(2)["id"], id);
}

#[test]
fn a_customers_files_have_the_limits_of_a_strangers() {
    let mut session = nobody_home();
    session.fails("Split Corner Café 7", json!({}));
    let mut report = session.report(1);
    let deep = |text: &str, times: usize| {
        let nested = format!("{}dollars / people{}", "(".repeat(times), ")".repeat(times));
        text.replace("dollars / people", &nested)
    };
    let base = edit(TAB, "fn share(", "open fn share(");
    let start = base.find("open fn share(").unwrap();
    let share = base[start + 5..].split("\n\n").next().unwrap();
    let own = format!("tenant Acme of tab\n\n{share}\n");
    for (base, own) in [
        (deep(&base, 60), own.clone()),
        (base.clone(), deep(&own, 60)),
        // Enough to overflow the stack of whoever opens it.
        (deep(&base, 300_000), own.clone()),
        (base.clone(), deep(&own, 300_000)),
    ] {
        report["image"]["tenant"] = json!({"name":"Acme","source":own,"base":base});
        let error = format!("{:#}", read(&report).repeat().unwrap_err());
        assert!(
            error.contains("cannot open the program") && error.contains("48"),
            "{error}"
        );
    }
}

#[test]
fn an_edited_report_is_not_believed() {
    let mut session = nobody_home();
    session.fails("Split Corner Café 7", json!({}));
    let report = session.report(1);
    let mut edited = report.clone();
    edited["rows"]["people"][0]["home"] = json!(true);
    let error = read(&edited).repeat().unwrap_err().to_string();
    assert!(error.contains("were edited"), "{error}");
    let mut other = report.clone();
    other["format"] = json!("shrapnel.report/9");
    assert!(Report::read(&serde_json::to_vec(&other).unwrap()).is_err());
    let image = image(&edit(TAB, "app Tab", "app Other"), EMPTY);
    assert!(read(&report).with(&image, &Plan::default()).is_err());
}

const NOTES: &str = r#"app Notes

table notes { id: Int, body: Text, kind: Text }

pub(web) spark swap(id: Int, from: Text, to: Text):
    needs notes.write
    let n = notes.get(id)
    if n.kind == "plain":
        notes.update(id, body: replace_once(n.body, from, to))

pub(agent) draft count(id: Int, by: Int):
    needs notes.write
    let share = 100 / by
    notes.insert(id: id + 1, body: "Made {share}", kind: "plain")

page "Notes":
    needs notes.read
    metric "Notes" notes.count()
    audience web:
        form "Swap" -> swap:
            field id "Note"
            field from "From"
            field to "To"
    audience agent:
        form "Count" -> count:
            field id "Note"
            field by "By"
    for n in notes:
        let place = 100 / (4 - n.id)
        text "{n.body} {place}"
"#;

#[test]
fn text_stays_behind_unless_someone_sends_it() {
    let seed = r#"{"notes":[{"id":1,"body":"my secret plan","kind":"plain"}]}"#;
    let app = r#"{"notes":[]}"#;
    let mut started = image(NOTES, seed);
    started.drill_seed = Some(app.into());
    let mut session = Session::new(started);
    let error = session.fails("swap", json!({"id":1,"from":"hidden","to":"x"}));
    assert_eq!(error["error"], "replace_once found no match");
    // Every mask also fails to match, so nothing real is needed.
    let report = session.report(1);
    assert!(read(&report).runs());
    assert!(!report.to_string().contains("secret") && !report.to_string().contains("hidden"));
    // The app compares this one with its own text.
    assert_eq!(report["rows"]["notes"][0]["kind"], "plain");

    session.fails("swap", json!({"id":1,"from":"e","to":"x"}));
    let report = session.report(2);
    assert!(!report.to_string().contains("secret"), "{report}");
    assert_eq!(report["error"], "replace_once found multiple matches");
    assert_eq!(report["needs_text"], json!(["notes.body", "swap.from"]));
    assert_eq!(report["values"], json!({}));
    let error = read(&report).repeat().unwrap_err().to_string();
    assert!(error.contains("notes.body and swap.from"), "{error}");
    let full = Database::report(&session.path, 2, true).unwrap();
    assert!(json!(full).to_string().contains("my secret plan"));
    assert_eq!(read(&json!(full)).repeat().unwrap()["result"], "fails");
}

#[test]
fn drafts_approvals_and_pages_can_fail_too() {
    let mut session = Session::new(image(NOTES, r#"{"notes":[]}"#));
    let agent = person("Junior", Role::Agent);
    let (status, body) = session.try_as(&agent, "count", json!({"id":0,"by":0}));
    assert_eq!((status, &body["code"]), (422, &json!("app_fault")));
    let report = session.report(1);
    assert_eq!(report["attempt"]["role"], "agent");
    assert_eq!(
        read(&report).repeat().unwrap()["place"][0]["in"],
        "draft count"
    );

    // The draft is fine. The page it leads to is not.
    let (status, body) = session.try_as(&agent, "count", json!({"id":3,"by":5}));
    assert_eq!(status, 200, "{body}");
    let approve = json!({"op":"change","room":"main","at":1,"id":"yes","action":{"kind":"approve","proposal":1}});
    let (status, body) = session.send(&person("Lead", Role::Reviewer), approve);
    assert_eq!(
        (status, &body["error"]),
        (422, &json!("Rendering Notes: Division by zero"))
    );
    let report = session.report(2);
    assert_eq!(report["attempt"]["drafted_by"], "agent");
    assert_eq!(report["place"][0]["in"], "page Notes");
    let report = read(&report);
    report.repeat().unwrap();
    let fixed = image(&edit(NOTES, "4 - n.id", "9 - n.id"), r#"{"notes":[]}"#);
    assert_eq!(
        report.with(&fixed, &Plan::default()).unwrap()["result"],
        "works"
    );
}

#[test]
fn a_report_opens_as_a_session_one_step_before() {
    let mut session = nobody_home();
    session.fails("Split Corner Café 7", json!({}));
    let report = read(&session.report(1));
    let mut again = Session::new(report.session(None, &Plan::default()).unwrap());
    assert_eq!(again.fails("split", json!({}))["code"], "app_fault");
    let mut fixed = Session::new(
        report
            .session(Some(tab(SHARE, FIXED)), &Plan::default())
            .unwrap(),
    );
    fixed.choose("split", json!({}));
    assert_eq!(fixed.view()["metrics"]["Split so far"], 17);
}

#[test]
fn after_an_update_people_can_finish_what_failed() {
    let mut session = nobody_home();
    session.fails("Split Corner Café 7", json!({}));
    session.fails("Split Corner Café 9", json!({}));
    session.fails("add", json!({"what":"Tea","dollars":0}));
    assert!(session.view().get("unfinished").is_none());
    let fixed = tab(SHARE, FIXED);
    let moved = Database::bring_up(&session.path, &fixed, &Plan::default(), 2, None).unwrap();
    assert!(matches!(moved, Moved::Updated));
    session.reopen();
    let view = session.view();
    let offers = view["unfinished"].as_array().unwrap();
    let labels: Vec<_> = offers.iter().map(|item| &item["label"]).collect();
    assert_eq!(
        labels,
        ["Split Corner Café 9", "Split Corner Café 7"],
        "the rule still says no"
    );
    // Nobody else is offered what this person tried.
    let maya = session
        .send(&person("Maya", Role::Reviewer), json!({"op":"view"}))
        .1;
    assert!(maya.get("unfinished").is_none());
    session.choose("Split Corner Café 7", offers[1]["fields"].clone());
    let left = session.view()["unfinished"].clone();
    assert_eq!(left.as_array().unwrap().len(), 1, "{left}");
    // An older copy of the app leaves the newer version alone.
    let old = image(TAB, EMPTY);
    for released in [1, 2] {
        let moved =
            Database::bring_up(&session.path, &old, &Plan::default(), released, None).unwrap();
        assert!(matches!(moved, Moved::Same));
    }
    // Somebody can still take a release back.
    let moved = Database::bring_up(&session.path, &old, &Plan::default(), 3, None).unwrap();
    assert!(matches!(moved, Moved::Updated));
    session.reopen();
    assert_eq!(session.view()["metrics"]["Split so far"], 17);
    Database::verify(&session.path).unwrap();
}

#[test]
fn a_package_with_other_comments_is_no_update() {
    let mut session = nobody_home();
    session.fails("Split Corner Café 7", json!({}));
    let before = session.view();
    assert_eq!(before["undo"]["label"], "Tomás is away");
    let line = |report: &Value| {
        let place = report["place"][0].clone();
        let source = report["image"]["source"].as_str().unwrap().to_owned();
        let line = place["line"].as_u64().unwrap();
        let code = source.lines().nth(line as usize - 1).unwrap().trim();
        assert_eq!(place["code"], code);
        line
    };
    let first = line(&session.report(1));
    let noted = image(&format!("// What we owe\n// each other.\n\n{TAB}"), EMPTY);
    let old = image(TAB, EMPTY);
    for (released, image, more) in [(2, &noted, 3), (3, &old, 0), (4, &noted, 3)] {
        let moved = Database::bring_up(&session.path, image, &Plan::default(), released, None);
        assert!(matches!(moved.unwrap(), Moved::Same));
        session.reopen();
        assert_eq!(session.view(), before);
        // An error is on the line of the package that they have.
        let report = session.report(1);
        assert_eq!(line(&report), first + more);
        assert_eq!(report["image"]["source"], image.source);
        assert_eq!(read(&report).repeat().unwrap()["result"], "fails");
        let failure = Database::failure(&session.path, 1).unwrap();
        assert_eq!(failure["place"], report["place"]);
        let versions = Database::versions(&session.path).unwrap();
        assert!(versions == [image.clone()]);
    }
    let fixed = image(&edit(&noted.source, SHARE, FIXED), EMPTY);
    let moved = Database::bring_up(&session.path, &fixed, &Plan::default(), 5, None).unwrap();
    assert!(matches!(moved, Moved::Updated));
    let versions = Database::versions(&session.path).unwrap();
    assert!(versions == [noted.clone(), fixed.clone()]);
    session.reopen();
    assert_eq!(
        session.view()["unfinished"][0]["label"],
        "Split Corner Café 7"
    );
    assert_eq!(line(&session.report(1)), first + 3);
    // The same after an update.
    let last = image(&format!("// Fixed.\n{}", fixed.source), EMPTY);
    let moved = Database::bring_up(&session.path, &last, &Plan::default(), 6, None).unwrap();
    assert!(matches!(moved, Moved::Same));
    let versions = Database::versions(&session.path).unwrap();
    assert!(versions == [noted.clone(), last]);
    session.reopen();
    assert_eq!(session.view()["unfinished"].as_array().unwrap().len(), 1);
    Database::verify(&session.path).unwrap();
    // Both files are the first version.
    for image in [old, noted] {
        let back = Database::upgrade(&session.path, image, Plan::default(), "Ana", None);
        assert_eq!(back.unwrap()["returns_to"], 1);
    }
}

#[test]
fn an_update_that_does_not_fit_is_not_applied() {
    let mut session = nobody_home();
    let shown = session.view()["elements"].clone();
    let mut released = 10;
    let mut bring = |image: &Image, plan: &Plan| {
        released += 1;
        Database::bring_up(&session.path, image, plan, released, None).unwrap()
    };
    // The page divides by the number of people at home.
    let broken = tab(
        "    metric \"Split so far\" bills.sum(each)\n",
        "    metric \"Split so far\" bills.sum(each)\n    if people.count() > 0:\n        let part = 100 / people.count(home: true)\n        text \"{part}% each\"\n",
    );
    let Moved::Kept { why, report } = bring(&broken, &Plan::default()) else {
        panic!("the page cannot open");
    };
    assert!(
        why.contains("Division by zero") && !why.contains("Priya"),
        "{why}"
    );
    let report = json!(report.unwrap());
    assert!(report["attempt"].is_null());
    assert_eq!(report["place"][0]["in"], "page Tab");
    assert!(!report.to_string().contains("Priya"));
    assert_eq!(read(&report).repeat().unwrap()["result"], "fails");

    let wider = edit(TAB, "home: Bool }", "home: Bool, phone: Text }");
    let join = "name: name, home: true)";
    let wider = image(
        &edit(&wider, join, "name: name, home: true, phone: \"\")"),
        EMPTY,
    );
    let Moved::Kept { why, report } = bring(&wider, &Plan::default()) else {
        panic!("a new column needs a value");
    };
    assert!(why.contains("people.phone") && report.is_none(), "{why}");
    session.reopen();
    assert_eq!(
        session.view()["elements"],
        shown,
        "the earlier version still runs"
    );

    let plan = Plan {
        fills: [("people.phone".into(), Fill::Value(json!("")))].into(),
        ..Plan::default()
    };
    // The wrong kind of value is heard about before anybody has the release.
    let number = Plan {
        fills: [("people.phone".into(), Fill::Value(json!(7)))].into(),
        ..Plan::default()
    };
    let error = number.fits(&wider).unwrap_err().to_string();
    assert!(error.contains("people.phone can't be 7"), "{error}");
    plan.fits(&wider).unwrap();
    let moved = Database::bring_up(&session.path, &wider, &plan, 99, None).unwrap();
    assert!(matches!(moved, Moved::Updated));
}

#[test]
fn two_apps_with_one_name_do_not_share_rows() {
    let session = nobody_home();
    let cards = image(
        r#"app Tab

table cards { id: Int, title: Text }

page "Recipes":
    needs cards.read
    metric "Cards" cards.count()
"#,
        r#"{"cards":[]}"#,
    );
    let before = std::fs::read(&session.path).unwrap();
    let bring =
        |plan: &Plan, released| Database::bring_up(&session.path, &cards, plan, released, None);
    let error = bring(&Plan::default(), 2).err().unwrap().to_string();
    assert!(error.contains("another app called Tab"), "{error}");
    assert_eq!(std::fs::read(&session.path).unwrap(), before);
    // Its own maker can still leave everything behind, on purpose.
    let plan = Plan {
        drops: ["bills".into(), "people".into()].into(),
        ..Plan::default()
    };
    assert!(matches!(bring(&plan, 3).unwrap(), Moved::Updated));
}

#[test]
fn what_an_app_sends_goes_to_its_own_maker() {
    let shelf = |table: &str| {
        let source = format!(
            "app Shelf\n\ntable {table} {{ id: Int, size: Int }}\n\npage \"Shelf\":\n    needs {table}.read\n    metric \"All\" {table}.count()\n"
        );
        image(&source, &json!({table:[{"id":1,"size":2}]}).to_string())
    };
    let (jars, tins, cups) = (shelf("jars"), shelf("tins"), shelf("cups"));
    let none = Plan::default();
    let leave = |table: &str| Plan {
        drops: [table.into()].into(),
        ..Plan::default()
    };
    let (us, them) = (Some("https://a@sentry.io/1"), Some("https://b@sentry.io/2"));
    let start = |image: &Image| {
        let session = Session::new(image.clone());
        let moved = Database::bring_up(&session.path, image, &none, 5, us).unwrap();
        assert!(matches!(moved, Moved::Same));
        session
    };
    let refused = |session: &Session, image: &Image, released, maker| {
        let moved = Database::bring_up(&session.path, image, &none, released, maker);
        let error = moved.err().unwrap().to_string();
        assert!(error.contains("another app called Shelf"), "{error}");
        assert!(error.contains("keep using the copy you had"), "{error}");
    };
    // Somebody else's app, packaged before this one or after it.
    let session = start(&jars);
    refused(&session, &tins, 3, them);
    refused(&session, &tins, 7, them);
    // Our own release that forgot what became of the jars. They keep them, and
    // we hear why.
    let moved = Database::bring_up(&session.path, &tins, &none, 7, us).unwrap();
    let Moved::Kept { why, .. } = moved else {
        panic!("the jars have no place to go");
    };
    assert!(why.contains("--drop jars"), "{why}");
    for (image, table, released) in [(&tins, "jars", 8), (&cups, "tins", 9)] {
        let moved = Database::bring_up(&session.path, image, &leave(table), released, us);
        assert!(matches!(moved.unwrap(), Moved::Updated));
    }
    // A copy of any of them that they forgot to replace still opens the rows.
    for (image, released) in [(&jars, 5), (&tins, 8)] {
        for maker in [us, them, None] {
            let moved = Database::bring_up(&session.path, image, &none, released, maker);
            assert!(matches!(moved.unwrap(), Moved::Same));
        }
    }
}

#[test]
fn an_attempt_keeps_its_name_when_the_first_decision_comes_after_it() {
    let mut session = Session::new(
        logged(
            0,
            "    for n in lines:\n        let part = 8 / n.size\n        text \"{part}\"\n",
        )
        .0,
    );
    session.fails("add", json!({"size":0}));
    let key = |session: &Session, number| Database::report_key(&session.path, number).unwrap();
    let first = key(&session, 1);
    session.choose("add", json!({"size":4}));
    assert_eq!(key(&session, 1), first);
    session.fails("add", json!({"size":0}));
    assert_ne!(key(&session, 2), first);
}

const DEBTS: &str = r#"app Debts

table people { id: Int, name: Text, owes: Int }

enum Problem { Settled }

pub(web) spark borrow(name: Text, dollars: Int):
    needs people.write
    people.insert(id: people.count() + 1, name: name, owes: dollars)

pub(web) spark settle(person: Int):
    needs people.write
    fails { Problem }
    let p = people.get(person)
    if p.owes == 0:
        fail Problem.Settled
    people.update(person, owes: 0)

pub(web) spark split(from: Int):
    needs people.write
    let wanted = people.get(from + 1)
    people.update(from, owes: wanted.owes)

page "Debts":
    needs people.read
    title "Debts"
    form "Borrow" -> borrow:
        field name "Name"
        field dollars "Dollars"
    for p in people:
        metric p.name p.owes
        button "Settle {p.name}" -> settle(p.id)
        button "Match {p.name}" -> split(p.id)
"#;

fn debts(edits: &[(&str, &str)]) -> Image {
    let mut source = DEBTS.to_owned();
    for (old, new) in edits {
        source = edit(&source, old, new);
    }
    image(&source, r#"{"people":[]}"#)
}

#[test]
fn an_error_that_quotes_a_row_does_not_carry_it_out() {
    let mut session = Session::new(debts(&[]));
    session.choose("borrow", json!({"name":"Priya Raman","dollars":5}));
    let body = session.fails("borrow", json!({"name":"Priya Raman","dollars":7}));
    assert_eq!(
        body["error"],
        "Rendering Debts: Duplicate metric Priya Raman"
    );
    let report = session.report(1);
    assert!(!report.to_string().contains("Priya"), "{report}");
    assert_eq!(report["error"], "Duplicate metric text 1");
    assert_eq!(read(&report).repeat().unwrap()["result"], "fails");
    // Whoever it happens to, it is the same mistake.
    session.choose("borrow", json!({"name":"Tomás","dollars":5}));
    session.fails("borrow", json!({"name":"Tomás","dollars":7}));
    assert_eq!(session.report(2)["id"], report["id"]);

    // An update that cannot open the page says no more than that.
    let calm = [("        metric p.name p.owes\n", "        text p.name\n")];
    let mut session = Session::new(debts(&calm));
    for dollars in [5, 7] {
        session.choose("borrow", json!({"name":"Priya Raman","dollars":dollars}));
    }
    let moved = Database::bring_up(&session.path, &debts(&[]), &Plan::default(), 2, None).unwrap();
    let Moved::Kept { why, report } = moved else {
        panic!("two people have one name");
    };
    assert!(!why.contains("Priya"), "{why}");
    let report = json!(report.unwrap());
    assert!(!report.to_string().contains("Priya"), "{report}");
}

#[test]
fn a_page_with_two_forms_that_can_send_the_same_is_a_mistake_in_the_app() {
    let mut session = Session::new(debts(&[
        (
            "page \"Debts\":\n",
            "pub(web) spark pay(id: Int, dollars: Int):\n    needs people.write\n    people.update(id, owes: dollars)\n\npage \"Debts\":\n",
        ),
        (
            "        button \"Settle {p.name}\" -> settle(p.id)\n",
            "        form \"Settle {p.name}\" -> pay:\n            bind id = p.owes\n            field dollars \"Dollars\"\n",
        ),
    ]));
    session.choose("borrow", json!({"name":"Ana","dollars":5}));
    let body = session.fails("borrow", json!({"name":"Ben","dollars":5}));
    assert_eq!(body["code"], "app_fault", "{body}");
    // It names both forms, and their names stay on this computer.
    let error = body["error"].as_str().unwrap();
    let both =
        "same decision for pay: “Settle Ana” and “Settle Ben”. People can send anything in a field";
    assert!(error.contains(both), "{error}");
    let report = session.report(1);
    assert!(!report.to_string().contains("Ben"), "{report}");
    let report = read(&report);
    let again = report.repeat().unwrap();
    let error = again["error"].as_str().unwrap();
    assert!(error.contains("same decision for pay"), "{error}");
    let fixed = report.with(&debts(&[]), &Plan::default()).unwrap();
    assert_eq!(fixed["result"], "works");

    // A session that was told less about it still checks out.
    let path = session.path.clone();
    let db = rusqlite::Connection::open(&path).unwrap();
    let short = "Two choices offer the same decision for pay. Bind different arguments.";
    let edited = db.execute(
        "UPDATE refusals SET refusal=json_set(refusal,'$.reason',?1)",
        [short],
    );
    assert_eq!(edited.unwrap(), 1);
    drop(db);
    Database::verify(&path).unwrap();
}

#[test]
fn a_failure_with_a_name_and_a_missing_row_can_be_reported() {
    let mut session = Session::new(debts(&[]));
    session.choose("borrow", json!({"name":"Ana","dollars":5}));
    session.choose("Settle Ana", json!({}));
    let body = session.fails("Settle Ana", json!({}));
    assert_eq!(
        body,
        json!({"attempt":1,"code":"invalid_choice","error":"Problem.Settled"})
    );
    let report = session.report(1);
    assert_eq!(
        (&report["rule"], &report["error"]),
        (&json!(true), &json!("Problem.Settled"))
    );
    assert_eq!(report["place"][0]["code"], "fail Problem.Settled");
    read(&report).repeat().unwrap();

    session.choose("borrow", json!({"name":"Ben","dollars":8}));
    let body = session.fails("Match Ben", json!({}));
    assert_eq!(
        body,
        json!({"attempt":2,"code":"app_fault","error":"Missing people #3"})
    );
    let report = session.report(2);
    // Which rows are there is why one is missing.
    assert_eq!(report["rows"]["people"].as_array().unwrap().len(), 2);
    read(&report).repeat().unwrap();
}

/// A log that a page goes through. The last line has a zero in it.
fn logged(rows: usize, page: &str) -> (Image, String) {
    let source = format!(
        "app Log\n\ntable lines {{ id: Int, size: Int }}\n\npub(web) spark add(size: Int):\n    needs lines.write\n    lines.insert(id: lines.count() + 1, size: size)\n\npage \"Log\":\n    needs lines.read\n    title \"Log\"\n    form \"Add\" -> add:\n        field size \"Size\"\n{page}"
    );
    let rows: Vec<_> = (1..=rows).map(|id| json!({"id":id,"size":4})).collect();
    (image(&source, &json!({"lines":rows}).to_string()), source)
}

#[test]
fn a_report_keeps_enough_of_a_long_table_to_judge_a_fix() {
    let page = "    for n in lines:\n        text \"{n.size} \"\n        if 100 / n.size > 50:\n            text \"small\"\n";
    let (start, source) = logged(1_000, page);
    let mut session = Session::new(start);
    session.fails("add", json!({"size":0}));
    let report = session.report(1);
    assert_eq!(report["left_out"], json!({"lines":800}));
    let report = read(&report);
    let with = |new: &str| {
        let fixed = edit(&source, "if 100 / n.size > 50:", new);
        report
            .with(&image(&fixed, r#"{"lines":[]}"#), &Plan::default())
            .unwrap()
    };
    // This only helps somebody with next to nothing in their table.
    let wrong = with("if lines.count() < 20 or 100 / n.size > 50:");
    assert_eq!(wrong["result"], "fails", "{wrong}");
    assert_eq!(
        with("if n.size > 0 and 100 / n.size > 50:")["result"],
        "works"
    );
}

/// A short row takes hundreds of times its size in the file once it is read.
#[test]
fn a_report_with_more_in_it_than_one_can_have_is_not_read() {
    let mut session = nobody_home();
    session.fails("Split Corner Café 7", json!({}));
    let report = session.report(1);
    for (key, part, fine, many) in [
        ("place", json!({}), 95_000, 100_000),
        ("values", json!([]), 390_000, 400_000),
    ] {
        let with = |count: usize| {
            let mut report = report.clone();
            let parts = vec![part.clone(); count];
            report[key] = match key {
                "values" => json!({"parts":parts}),
                _ => json!(parts),
            };
            Report::read(report.to_string().as_bytes())
        };
        with(fine).unwrap();
        let error = with(many).err().unwrap().to_string();
        assert!(error.contains("more rows and lists"), "{key} {error}");
    }
}

#[test]
fn a_page_with_too_much_to_do_keeps_everything_it_has_to_do() {
    let page = "    if lines.count(size: 0) > 0:\n        for a in lines:\n            for b in lines:\n                if a.size + b.size == 9:\n                    text \"none\"\n";
    let (start, source) = logged(400, page);
    let mut session = Session::new(start);
    let body = session.fails("add", json!({"size":0}));
    assert_eq!(body["code"], "app_fault");
    let report = session.report(1);
    assert_eq!(report["error"], "Instruction budget exhausted");
    assert_eq!(report["rows"]["lines"].as_array().unwrap().len(), 400);
    let report = read(&report);
    report.repeat().unwrap();
    let image = |page: &str| {
        image(
            &edit(
                &source,
                &source[source.find("    if lines").unwrap()..],
                page,
            ),
            r#"{"lines":[]}"#,
        )
    };
    let fixed = report.with(
        &image("    for a in lines:\n        text \"{a.size}\"\n"),
        &Plan::default(),
    );
    assert_eq!(fixed.unwrap()["result"], "works");
}

#[test]
fn a_fix_with_other_inputs_has_to_be_tried_by_hand() {
    let mut session = nobody_home();
    session.fails("Split Corner Café 7", json!({}));
    let report = read(&session.report(1));
    let with = |source: &str| {
        report
            .with(&image(source, EMPTY), &Plan::default())
            .unwrap()
    };
    let wider = edit(TAB, "split(bill: Int):", "split(bill: Int, people: Int):");
    let wider = edit(&wider, "split(b.id)", "split(b.id, 2)");
    let wider = edit(&wider, "human split(1)", "human split(1, 2)");
    let now = with(&wider);
    let error = now["error"].as_str().unwrap();
    assert!(
        now["result"] == "missing" && error.contains("other inputs"),
        "{now}"
    );
    let renamed = TAB.replace("split(", "divide(");
    let now = with(&renamed);
    assert_eq!(now["result"], "missing", "{now}");
    assert_eq!(now["error"], "It has no split.");
}

#[test]
fn an_attempt_that_no_longer_checks_out_does_not_lock_people_out() {
    let mut session = nobody_home();
    session.fails("Split Corner Café 7", json!({}));
    let path = session.path.clone();
    let edit = |set: &str| {
        let db = rusqlite::Connection::open(&path).unwrap();
        let query = format!("UPDATE refusals SET refusal=replace(refusal,{set})");
        db.execute(&query, []).unwrap()
    };
    // Before mistakes in the app had their own code, they were like a rule.
    assert_eq!(edit("'app_fault','invalid_choice'"), 1);
    Database::verify(&session.path).unwrap();
    session.reopen();
    edit("'by zero','by one'");
    let error = format!("{:#}", Database::verify(&session.path).unwrap_err());
    assert!(error.contains("Refused attempt 1"), "{error}");
    session.reopen();
    assert_eq!(session.view()["refused"][0]["label"], "Split Corner Café 7");
    session.choose("Tomás is back", json!({}));
}

#[test]
fn a_report_names_the_line_after_a_loop_with_a_condition_and_in_a_tab() {
    const LIST: &str = r#"app List

table items { id: Int, n: Int }

pub(web) spark within():
    needs items.write
    for a in items where a.n > 0 by n:
        let half = 6 / (a.n - 1)
        items.update(a.id, n: half)

pub(web) spark after():
    needs items.write
    for a in items where a.n > 0:
        items.update(a.id, n: 2)
        items.update(a.id, n: 1)
    items.insert(n: 1 / (items.count() - 2))

pub(web) spark page():
    needs items.write
    items.insert(n: 9)

page "List":
    needs items.read
    tabs:
        tab "One":
            text "a"
            for a in items where a.n > 0:
                text "{1 / (a.n - 9)}"
    button "Page" -> page()
"#;
    let page = LIST.replace(
        "-> page()",
        "-> page()\n    button \"W\" -> within()\n    button \"A\" -> after()",
    );
    let seed = r#"{"items":[{"id":1,"n":1},{"id":2,"n":3}]}"#;
    let mut session = Session::new(image(&page, seed));
    for (number, (action, code)) in [
        ("within", "let half = 6 / (a.n - 1)"),
        ("after", "items.insert(n: 1 / (items.count() - 2))"),
        ("page", "text \"{1 / (a.n - 9)}\""),
    ]
    .into_iter()
    .enumerate()
    {
        session.fails(action, json!({}));
        assert_eq!(session.report(number + 1)["place"][0]["code"], code);
    }
}

#[test]
fn an_attempt_that_had_too_much_to_do_once_can_go_through_now() {
    let mut session = nobody_home();
    session.fails("add", json!({"what":"Tea","dollars":0}));
    let before = Database::verify(&session.path).unwrap();
    let edits = [
        ("\"dollars\":0", "\"dollars\":5"),
        ("Enter at least one dollar.", "Instruction budget exhausted"),
        ("invalid_choice", "app_fault"),
    ];
    for (old, new) in edits {
        let db = rusqlite::Connection::open(&session.path).unwrap();
        let query = "UPDATE refusals SET refusal=replace(refusal,?1,?2) WHERE instr(refusal,?1)";
        assert_eq!(db.execute(query, [old, new]).unwrap(), 1, "{old}");
    }
    assert_eq!(Database::verify(&session.path).unwrap(), before);
    session.reopen();
    let refused = &session.view()["refused"][0];
    assert_eq!(refused["reason"], "Instruction budget exhausted");
    let report = Database::report(&session.path, 1, false);
    assert_eq!(
        format!("{:#}", report.err().unwrap()),
        "This had too much to do in an earlier version of Frag. This version gets further with it."
    );
    session.choose("add", json!({"what":"Tea","dollars":5}));
    Database::verify(&session.path).unwrap();
}

/// A shop where the button on a thing says what it costs.
const SHOP: &str = r#"app Shop

table goods { id: Int, name: Text, price: Int, parts: Int }

pub(web) spark rename(good: Int, name: Text):
    needs goods.write
    goods.update(good, name: name)

pub(web) spark sell(good: Int):
    needs goods.write
    let g = goods.get(good)
    goods.update(good, price: g.price / g.parts)

page "Shop":
    needs goods.read
    for g in goods:
        text g.name
        form "Rename" -> rename:
            field good "Number"
            field name "New name"
        button "Sell {g.name}" -> sell(g.id)
"#;

#[test]
fn an_offer_still_says_what_the_button_said() {
    let seed = r#"{"goods":[{"id":1,"name":"Coffee","price":4,"parts":0}]}"#;
    let mut session = Session::new(image(SHOP, seed));
    session.fails("Sell Coffee", json!({}));
    let fixed = image(&edit(SHOP, "g.price / g.parts", "g.price - 1"), seed);
    Database::bring_up(&session.path, &fixed, &Plan::default(), 2, None).unwrap();
    session.reopen();
    assert_eq!(session.view()["unfinished"][0]["label"], "Sell Coffee");
    // The same button would now sell something else.
    let rename = json!({"good":1,"name":"Laptop"});
    session.choose("Rename", rename);
    assert!(
        session
            .view()
            .get("unfinished")
            .is_none_or(|v| v == &json!([]))
    );
    session.choose("Rename", json!({"good":1,"name":"Coffee"}));
    assert_eq!(session.view()["unfinished"][0]["label"], "Sell Coffee");
    // Only the person who ran into it can turn it down.
    let dismiss = json!({"op":"dismiss","number":1});
    session.send(&person("Maya", Role::Reviewer), dismiss.clone());
    assert_eq!(session.view()["unfinished"][0]["number"], 1);
    session.send(&person("Lead", Role::Reviewer), dismiss);
    session.reopen();
    assert!(
        session
            .view()
            .get("unfinished")
            .is_none_or(|v| v == &json!([]))
    );
}

#[test]
fn reports_from_two_versions_can_share_one_answer() {
    let mut old = nobody_home();
    old.fails("Split Corner Café 7", json!({}));
    let wider = |source: &str| {
        let wider = edit(source, "home: Bool }", "home: Bool, floor: Int }");
        edit(
            &wider,
            "name: name, home: true)",
            "name: name, home: true, floor: 1)",
        )
    };
    let mut new = Session::new(image(&wider(TAB), EMPTY));
    new.choose("join", json!({"name":"Ana"}));
    new.choose("add", json!({"what":"Tea","dollars":9}));
    new.choose("Ana is away", json!({}));
    new.fails("Split Tea", json!({}));
    let fixed = image(&edit(&wider(TAB), SHARE, FIXED), EMPTY);
    let plan = Plan {
        fills: [("people.floor".into(), Fill::Value(json!(1)))].into(),
        ..Plan::default()
    };
    let first = read(&old.report(1)).with(&fixed, &plan).unwrap();
    assert_eq!(
        (&first["result"], &first["used"]),
        (&json!("works"), &json!(["people.floor"]))
    );
    let second = read(&new.report(1)).with(&fixed, &plan).unwrap();
    assert_eq!(
        (&second["result"], &second["used"]),
        (&json!("works"), &json!([]))
    );
    // The rows of the older one move along into a session, too.
    let image = read(&old.report(1)).session(Some(fixed), &plan).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut db = Database::open(&dir.path().join("try.sqlite"), image).unwrap();
    let input = parse_request(br#"{"op":"view"}"#).unwrap();
    let view = db.dispatch(&person("Lead", Role::Reviewer), input).unwrap();
    assert_eq!(view.status, 200);
}

#[test]
fn text_that_differs_in_capitals_still_does() {
    let source = r#"app Names

table people { id: Int, name: Text }

pub(web) spark add(name: Text):
    needs people.write
    people.insert(id: people.count() + 1, name: name)

pub(web) spark swap(name: Text):
    needs people.write
    let others = people.count() - people.count(name: name)
    require 1 / (others - 1) > 0 else "Too many"
    people.update(1, name: name)

page "Names":
    needs people.read
    form "Add" -> add { field name "Name" }
    form "Swap" -> swap { field name "Name" }
"#;
    let mut session = Session::new(image(source, r#"{"people":[]}"#));
    session.choose("add", json!({"name":"Maya"}));
    session.choose("add", json!({"name":"maya"}));
    session.fails("swap", json!({"name":"Maya"}));
    let report = session.report(1);
    let text = report.to_string();
    assert!(!text.contains("Maya") && !text.contains("maya"), "{text}");
    let name = |row: &Value| row["name"].as_str().unwrap().to_owned();
    let rows = report["rows"]["people"].as_array().unwrap();
    assert_eq!(name(&rows[0]), name(&report["attempt"]["args"]));
    assert!(rows.len() < 2 || name(&rows[1]) != name(&rows[0]), "{text}");
    assert_eq!(read(&report).repeat().unwrap()["result"], "fails");
}

/// An app whose clients have these columns, each with what a new client gets.
/// Dividing a cost by nothing is its mistake.
fn clients(columns: &[(&str, i64)], page: &str) -> Image {
    let fields: String = columns.iter().map(|(n, _)| format!(", {n}: Int")).collect();
    let values: String = columns.iter().map(|(n, v)| format!(", {n}: {v}")).collect();
    let shown: String = columns
        .iter()
        .map(|(n, _)| format!(" {n} {{c.{n}}}"))
        .collect();
    let source = format!(
        r#"app Clients

table clients {{ id: Int, name: Text{fields} }}

pub(web) spark add(name: Text):
    needs clients.write
    clients.insert(id: clients.count() + 1, name: name{values})

pub(web) spark spread(dollars: Int):
    needs clients.write
    let each = dollars / clients.count(name: "Nobody")
    clients.update(1, name: "{{each}}")

page "Clients":
    needs clients.read
    form "Add" -> add {{ field name "Name" }}
    form "Spread" -> spread {{ field dollars "Dollars" }}
    for c in clients:
        text "{{c.name}}{shown}"
{page}"#
    );
    image(&source, r#"{"clients":[]}"#)
}

fn answers(fills: &[(&str, &str)], drops: &[&str]) -> Plan {
    let fill = |text: &str| match text.strip_prefix('@') {
        Some(source) => Fill::Copy(source.into()),
        None => Fill::Value(serde_json::from_str(text).unwrap()),
    };
    let key = |name: &str| format!("clients.{name}");
    Plan {
        fills: fills.iter().map(|(n, v)| (key(n), fill(v))).collect(),
        drops: drops.iter().map(|name| key(name)).collect(),
        ..Plan::default()
    }
}

/// Every release with what it knows about the ones before it.
fn line(releases: Vec<(Image, Plan)>) -> Vec<(Image, Plan)> {
    let mut earlier = vec![];
    let mut line = vec![];
    for (image, plan) in releases {
        let app = image.compile().unwrap();
        let plan = Plan { earlier, ..plan };
        plan.covers(&app).unwrap();
        earlier = plan.earlier.clone();
        earlier.push(Release::new(&app, &plan).unwrap());
        line.push((image, plan));
    }
    line
}

/// Start on one release, skip to another, and read the page there.
fn skip(line: &[(Image, Plan)], from: usize, to: usize) -> Vec<String> {
    let mut session = Session::new(line[from].0.clone());
    session.choose("add", json!({"name":"Ana"}));
    let (image, plan) = &line[to];
    match Database::bring_up(&session.path, image, plan, 9, None).unwrap() {
        Moved::Updated => {}
        Moved::Same => panic!("nothing to update"),
        Moved::Kept { why, .. } => panic!("from {from} to {to}: {why}"),
    }
    session.reopen();
    session.choose("add", json!({"name":"Ben"}));
    Database::verify(&session.path).unwrap();
    let view = session.view();
    let elements = view["elements"].as_array().unwrap().iter();
    let texts = elements.filter_map(|item| item["text"].as_str().map(str::to_owned));
    texts.collect()
}

#[test]
fn people_can_skip_releases_that_renamed_what_others_added() {
    let line = line(vec![
        (clients(&[("rate", 50)], ""), Plan::default()),
        (
            clients(&[("rate", 50), ("terms", 14)], ""),
            answers(&[("terms", "30")], &[]),
        ),
        (
            clients(&[("hourly", 50), ("net", 14)], ""),
            answers(
                &[("hourly", "@rate"), ("net", "@terms")],
                &["rate", "terms"],
            ),
        ),
        // Its page fails for everybody who has a client.
        (
            clients(
                &[("price", 50), ("net", 14)],
                "    if clients.count() > 0:\n        let x = 1 / clients.count(name: \"Nobody\")\n        text \"{x}\"\n",
            ),
            answers(&[("price", "@hourly")], &["hourly"]),
        ),
        // The first name is back, for something else.
        (
            clients(&[("price", 50), ("rate", 3)], ""),
            answers(&[("rate", "7")], &["net"]),
        ),
        (
            clients(&[("price", 50), ("stars", 3)], ""),
            answers(&[("stars", "@rate")], &["rate"]),
        ),
    ]);
    let ben = "Ben price 50 stars 3";
    for from in 0..3 {
        assert_eq!(
            skip(&line, from, 5),
            ["Ana price 50 stars 7", ben],
            "{from}"
        );
        assert_eq!(
            skip(&line, from, 4),
            ["Ana price 50 rate 7", "Ben price 50 rate 3"],
            "{from}"
        );
    }
    assert_eq!(skip(&line, 4, 5), ["Ana price 50 stars 3", ben]);
    assert_eq!(skip(&line, 0, 2)[0], "Ana hourly 50 net 30");
    assert_eq!(skip(&line, 1, 2)[0], "Ana hourly 50 net 14");

    // Whoever has something older than the first release it knows goes through
    // that one, too.
    let (last, plan) = &line[2];
    let shorter = Plan {
        earlier: plan.earlier[1..].to_vec(),
        ..plan.clone()
    };
    let shorter = [line[0].clone(), (last.clone(), shorter)];
    assert_eq!(skip(&shorter, 0, 1)[0], "Ana hourly 50 net 30");

    // A report from the first release runs with the last program.
    let mut session = Session::new(line[0].0.clone());
    session.choose("add", json!({"name":"Ana"}));
    session.fails("spread", json!({"dollars":45}));
    let report = read(&session.report(1));
    let (last, plan) = &line[5];
    let last_rows = report.session(Some(last.clone()), plan).unwrap().seed;
    assert!(last_rows.contains(r#""price":50,"stars":7"#), "{last_rows}");
    assert_eq!(report.with(last, plan).unwrap()["result"], "fails");
}

#[test]
fn a_release_that_leaves_somebody_behind_is_not_made() {
    let first = clients(&[("rate", 50)], "");
    let next = clients(&[("rate", 50), ("terms", 14)], "")
        .compile()
        .unwrap();
    let after = |plan: Plan| Plan {
        earlier: vec![Release::new(&first.compile().unwrap(), &Plan::default()).unwrap()],
        ..plan
    };
    let error = after(Plan::default()).covers(&next).unwrap_err();
    assert!(
        format!("{error:#}").contains("--fill 'clients.terms=0'"),
        "{error:#}"
    );
    let error = after(answers(&[("terms", "@days")], &[])).covers(&next);
    let error = format!("{:#}", error.unwrap_err());
    assert!(
        error.contains("clients has no column days to copy"),
        "{error}"
    );
    after(answers(&[("terms", "30")], &[]))
        .covers(&next)
        .unwrap();
}

/// A gym whose members have one more column, and what a new member gets in it.
fn gym(head: &str, column: &str, new: &str) -> Image {
    let name = column.split(':').next().unwrap();
    let source = format!(
        r#"app Gym

{head}table members {{ id: Int, name: Text, {column} }}

pub(web) spark join(name: Text):
    needs members.write
    members.insert(id: members.count() + 1, name: name, {name}: {new})

page "Gym":
    needs members.read
    form "Join" -> join {{ field name "Name" }}
    for m in members:
        text "{{m.name}} {{m.{name}}}"
"#
    );
    image(&source, r#"{"members":[]}"#)
}

fn members(fills: &[(&str, Fill)], drops: &[&str]) -> Plan {
    let key = |name: &str| format!("members.{name}");
    Plan {
        fills: (fills.iter().map(|(n, v)| (key(n), v.clone()))).collect(),
        drops: drops.iter().map(|name| key(name)).collect(),
        ..Plan::default()
    }
}

/// What somebody has who joined on the first of these and then opened the
/// others, and what their maker hears.
fn gone_through(releases: &[&(Image, Plan)]) -> (Vec<String>, Vec<String>) {
    let mut session = Session::new(releases[0].0.clone());
    session.choose("join", json!({"name":"Zoe Quill"}));
    let mut why = vec![];
    for (n, (image, plan)) in releases.iter().enumerate().skip(1) {
        let moved = Database::bring_up(&session.path, image, plan, n as u64, None);
        match moved.unwrap() {
            Moved::Kept { why: said, .. } => why.push(said),
            _ => session.reopen(),
        }
    }
    let view = session.view();
    let elements = view["elements"].as_array().unwrap().iter();
    let texts = elements.filter_map(|item| item["text"].as_str().map(str::to_owned));
    (texts.collect(), why)
}

#[test]
fn what_somebody_wrote_is_not_in_the_reason_an_update_did_not_fit() {
    let plans = "enum Plan { Day, Night }\n\n";
    let chosen = gym(plans, "plan: Plan", "Plan.Day");
    let typed = gym("", "plan: Text", "name");
    let none = || Plan::default();
    let said = |releases: Vec<(Image, Plan)>| {
        let releases = line(releases);
        let (rows, mut why) = gone_through(&releases.iter().collect::<Vec<_>>());
        assert_eq!((rows.len(), why.len()), (1, 1), "{rows:?} {why:?}");
        why.remove(0)
    };
    let none_of = "members.plan has a value that is none of Day, Night.";
    // It was free text, or is filled from one.
    assert_eq!(
        said(vec![(typed, none()), (chosen.clone(), none())]),
        none_of
    );
    let copied = members(&[("plan", Fill::Copy("name".into()))], &["level"]);
    let level = gym("", "level: Int", "41977");
    assert_eq!(said(vec![(level, none()), (chosen, copied)]), none_of);
    // It was one of the old program's own words.
    let night = gym(plans, "plan: Plan", "Plan.Night");
    let day = |column| gym("enum Plan { Day }\n\n", column, "Plan.Day");
    let why = said(vec![(night.clone(), none()), (day("plan: Plan"), none())]);
    assert!(why.contains(r#"members.plan can be "Night""#), "{why}");
    let renamed = members(&[("time", Fill::Copy("plan".into()))], &["plan"]);
    let why = said(vec![(night, none()), (day("time: Plan"), renamed)]);
    assert!(why.contains(r#"members.time can be "Night""#), "{why}");
}

#[test]
fn a_column_of_another_type_needs_an_answer_that_later_releases_keep() {
    let number = gym("", "visits: Int", "12");
    let words = |title: &str| {
        let mut text = gym("", "visits: Text", "\"many\"");
        text.source = edit(&text.source, "page \"Gym\"", &format!("page \"{title}\""));
        text
    };
    let none = || members(&[("visits", Fill::Value(json!("none")))], &["visits"]);
    let first = (number.clone(), Plan::default());
    let after = |plan: Plan| Plan {
        earlier: vec![Release::new(&number.compile().unwrap(), &Plan::default()).unwrap()],
        ..plan
    };
    let covers = |plan: Plan| after(plan).covers(&words("Gym").compile().unwrap());
    let error = format!("{:#}", covers(Plan::default()).unwrap_err());
    assert_eq!(
        error,
        "members.visits has another type now, so no old value fits. Say what existing rows get with --drop members.visits --fill 'members.visits=\"\"'."
    );
    covers(none()).unwrap();
    // Any word could be one of the new ones. Only the rows can tell.
    let plans = "enum Plan { Day, Night }\n\n";
    let chosen = gym(plans, "plan: Plan", "Plan.Day").compile().unwrap();
    let typed = gym("", "plan: Text", "\"Day\"").compile().unwrap();
    for (from, to) in [(&chosen, &typed), (&typed, &chosen)] {
        let earlier = vec![Release::new(from, &Plan::default()).unwrap()];
        let plan = Plan {
            earlier,
            ..Plan::default()
        };
        plan.covers(to).unwrap();
    }

    // One release went out without an answer. The next one gives it, and then
    // the column gets another name.
    let late = {
        let mut earlier = after(Plan::default()).earlier;
        let mut line = vec![first.clone()];
        let renamed = members(&[("times", Fill::Copy("visits".into()))], &["visits"]);
        for (image, plan) in [
            (words("Two"), Plan::default()),
            (words("Three"), none()),
            (gym("", "times: Text", "\"many\""), renamed),
        ] {
            let plan = Plan {
                earlier: earlier.clone(),
                ..plan
            };
            earlier.push(Release::new(&image.compile().unwrap(), &plan).unwrap());
            line.push((image, plan));
        }
        line
    };
    let path = |steps: &[usize]| {
        let steps: Vec<_> = steps.iter().map(|step| &late[*step]).collect();
        gone_through(&steps)
    };
    let (rows, why) = path(&[0, 1]);
    assert_eq!(rows, ["Zoe Quill 12"]);
    assert!(why[0].contains("no longer fits"), "{why:?}");
    for steps in [&[0, 2][..], &[0, 1, 2], &[0, 3], &[0, 1, 3], &[0, 1, 2, 3]] {
        assert_eq!(path(steps).0, ["Zoe Quill none"], "{steps:?}");
    }
    for steps in [&[1, 2][..], &[1, 3], &[1, 2, 3], &[2, 3]] {
        assert_eq!(path(steps), (vec!["Zoe Quill many".into()], vec![]));
    }
}

/// A gym whose members have these columns, which can all be empty. A new
/// member gets 1 March in each.
fn empties(columns: &[&str]) -> Image {
    let list = |each: &dyn Fn(&&str) -> String| columns.iter().map(each).collect::<String>();
    let fields = list(&|name| format!(", {name}: Date?"));
    let given = list(&|name| format!(", {name}: 2026-03-01"));
    let shown = list(&|name| {
        format!(
            "        if m.{name} == none:\n            text \"no {name}\"\n        else:\n            text \"{name} {{m.{name}}}\"\n"
        )
    });
    let source = format!(
        r#"app Gym

table members {{ id: Int, name: Text{fields} }}

pub(web) spark join(name: Text):
    needs members.write
    members.insert(name: name{given})

page "Gym":
    needs members.read
    form "Join" -> join {{ field name "Name" }}
    for m in members:
        text m.name
{shown}"#
    );
    image(&source, r#"{"members":[]}"#)
}

#[test]
fn an_update_fills_a_new_column_that_can_be_empty_by_itself() {
    let renamed = || members(&[("back", Fill::Copy("due".into()))], &["due"]);
    let line = line(vec![
        (empties(&[]), Plan::default()),
        (empties(&["due"]), Plan::default()),
        (empties(&["back"]), renamed()),
        (empties(&["back", "seen"]), Plan::default()),
    ]);
    let path = |steps: &[usize]| {
        let steps: Vec<_> = steps.iter().map(|step| &line[*step]).collect();
        let (rows, why) = gone_through(&steps);
        assert_eq!(why, Vec::<String>::new());
        rows
    };
    for steps in [&[0, 3][..], &[0, 1, 3], &[0, 2, 3], &[0, 1, 2, 3]] {
        assert_eq!(
            path(steps),
            ["Zoe Quill", "no back", "no seen"],
            "{steps:?}"
        );
    }
    for steps in [&[1, 3][..], &[1, 2, 3]] {
        assert_eq!(path(steps), ["Zoe Quill", "back 2026-03-01", "no seen"]);
    }
    // A column that only got another name still needs its maker's answer.
    let unsaid = Plan {
        earlier: line[2].1.earlier.clone(),
        ..Plan::default()
    };
    let error = unsaid.covers(&line[2].0.compile().unwrap()).unwrap_err();
    let hint = "--drop members.due --fill members.back=@due";
    assert!(format!("{error:#}").contains(hint), "{error:#}");
}

#[test]
fn a_table_that_comes_back_has_none_of_its_old_rows() {
    let gym = |head: &str, body: &str, needs: &str, seed: &str| {
        let source = format!(
            "app Gym\n\ntable members {{ id: Int }}\n{head}\npage \"Gym\":\n    needs members.read{needs}\n    metric \"All\" members.count()\n{body}"
        );
        image(&source, seed)
    };
    let write = "\npub(web) spark join(name: Text):\n    needs diary.write\n    diary.insert(id: diary.count() + 1, line: name MORE)\n";
    let show = "    form \"Join\" -> join { field name \"Name\" }\n    for d in diary:\n        text d.line\n";
    let with = |column: &str, value: &str, seed: &str| {
        let write = write.replace(" MORE", value);
        let head = format!("table diary {{ id: Int, line: Text{column} }}\n{write}");
        gym(&head, show, ", diary.read", seed)
    };
    let gone = Plan {
        drops: ["diary".into()].into(),
        ..Plan::default()
    };
    let hello = r#"{"members":[],"diary":[{"id":1,"line":"Welcome back","mood":5}]}"#;
    let line = line(vec![
        (
            with("", "", r#"{"members":[],"diary":[]}"#),
            Plan::default(),
        ),
        (gym("", "", "", r#"{"members":[]}"#), gone),
        (with(", mood: Int", ", mood: 1", hello), Plan::default()),
    ]);
    for steps in [&[0, 1, 2][..], &[0, 2]] {
        let steps: Vec<_> = steps.iter().map(|step| &line[*step]).collect();
        let (rows, why) = gone_through(&steps);
        assert_eq!(
            (rows, why),
            (vec!["All".into(), "Welcome back".into()], vec![])
        );
    }
}

#[test]
fn somebodys_own_version_goes_on_from_the_release_it_has_the_tables_of() {
    let line = line(vec![
        (clients(&[("rate", 50)], ""), Plan::default()),
        (
            clients(&[("rate", 50), ("level", 5)], ""),
            answers(&[("level", "5")], &[]),
        ),
        (
            clients(&[("rate", 50), ("level", 5), ("age", 12)], ""),
            answers(&[("age", "12")], &[]),
        ),
        (
            clients(&[("rate", 50), ("level", 5), ("age", 12), ("room", 1)], ""),
            answers(&[("room", "3")], &[]),
        ),
    ]);
    for from in 0..3 {
        let mut line = line.clone();
        let source = &mut line[from].0.source;
        *source = edit(source, "page \"Clients\"", "page \"Our clients\"");
        assert_eq!(
            skip(&line, from, 3)[0],
            "Ana rate 50 level 5 age 12 room 3",
            "{from}"
        );
    }
}

#[test]
fn a_fix_that_does_nothing_says_so_and_finishes_nothing() {
    let mut session = Session::new(clients(&[("rate", 50)], ""));
    session.choose("add", json!({"name":"Ana"}));
    session.fails("spread", json!({"dollars":45}));
    let source = clients(&[("rate", 50)], "").source;
    let spread = "    let each = dollars / clients.count(name: \"Nobody\")\n";
    let update = "    clients.update(1, name: \"{each}\")\n";
    let body = format!("{spread}{update}");
    let quiet = edit(
        &source,
        &body,
        "    if dollars < 0:\n        clients.update(1, name: \"\")\n",
    );
    let quiet = image(&quiet, r#"{"clients":[]}"#);
    let now = read(&session.report(1))
        .with(&quiet, &Plan::default())
        .unwrap();
    assert_eq!(
        (&now["result"], &now["changes"]),
        (&json!("nothing"), &json!([]))
    );
    let moved = Database::bring_up(&session.path, &quiet, &Plan::default(), 2, None).unwrap();
    assert!(matches!(moved, Moved::Updated));
    session.reopen();
    assert!(session.view().get("unfinished").is_none());
}

#[test]
fn an_answer_is_all_that_a_question_does() {
    let app = |rest: &str, lines: &str| {
        image(
            &format!(
                r#"app Shares

table log {{ id: Int, euros: Int }}

pub(web) spark share(euros: Int, people: Int):
    needs log.{rest}
{lines}

page "Shares":
    needs log.read
    form "Share" -> share:
        field euros "Euros"
        field people "People"
"#
            ),
            r#"{"log":[]}"#,
        )
    };
    let each = "say \"{euros / people} each.\"";
    let some = format!("    if people > 0:\n        {each}\n    else:\n        say \"Nobody.\"");
    let keeps = |line: &str| format!("{line}\n        log.insert(euros: euros)");
    // With something to save, saying that nobody is there saves nothing.
    for (rest, was, now, result) in [
        ("read", format!("    {each}"), some.clone(), "works"),
        (
            "read",
            format!("    {each}"),
            some.replace("else:", "if people > 9:"),
            "nothing",
        ),
        (
            "write",
            keeps(&format!("    if true:\n        {each}")),
            some.replace(each, &keeps(each)),
            "nothing",
        ),
    ] {
        let mut session = Session::new(app(rest, &was));
        session.fails("Share", json!({"euros":30,"people":0}));
        let fixed = app(rest, &now);
        let now = read(&session.report(1))
            .with(&fixed, &Plan::default())
            .unwrap();
        assert_eq!(now["result"], result, "{now}");
        Database::bring_up(&session.path, &fixed, &Plan::default(), 2, None).unwrap();
        session.reopen();
        let view = session.view();
        assert_eq!(
            view.get("unfinished").is_some(),
            result == "works",
            "{view}"
        );
    }
}

#[test]
fn an_offer_says_what_somebody_entered_since() {
    let mut session = Session::new(clients(&[("rate", 50)], ""));
    session.choose("add", json!({"name":"Ana"}));
    session.fails("spread", json!({"dollars":45}));
    let source = clients(&[("rate", 50)], "").source;
    let fixed = edit(
        &source,
        "dollars / clients.count(name: \"Nobody\")",
        "dollars",
    );
    let fixed = image(&fixed, r#"{"clients":[]}"#);
    Database::bring_up(&session.path, &fixed, &Plan::default(), 2, None).unwrap();
    session.reopen();
    let offer = |session: &mut Session| session.view()["unfinished"][0].clone();
    assert!(offer(&mut session)["since"].is_null());
    session.choose("add", json!({"name":"Ben"}));
    assert!(offer(&mut session)["since"].is_null());
    session.choose("spread", json!({"dollars":46}));
    assert_eq!(offer(&mut session)["since"], json!({"dollars":46}));
    session.reopen();
    let again = offer(&mut session);
    assert_eq!(again["since"], json!({"dollars":46}));
    assert_eq!(again["fields"], json!({"dollars":45}));
    session.choose("spread", json!({"dollars":45}));
    assert!(session.view().get("unfinished").is_none());
}

/// They did it again in other words, and then something else in the same way.
#[test]
fn an_offer_asks_about_what_has_most_in_common_with_it() {
    let source = edit(
        TILL,
        "what: Text, people: Int",
        "what: Text, dollars: Int, people: Int",
    );
    let source = edit(&source, "100 / people", "dollars / people");
    let source = source + "        field dollars \"Dollars\"\n";
    let fixed = image(&edit(&source, "/ people", "/ max(people, 1)"), "{}");
    let sold = |what, dollars, people| json!({"what":what,"dollars":dollars,"people":people});
    let dir = tempfile::tempdir().unwrap();
    let (app, file) = (dir.path().join("till.shr"), dir.path().join("till.sqlite"));
    std::fs::write(&app, source).unwrap();
    let now = "2026-03-01T09:00:00";
    Desk::new(&file, &app, now).refuses("Sell", sold("Rent", 900, 0), "Division by zero");
    Database::bring_up(&file, &fixed, &Plan::default(), 2, None).unwrap();
    let mut desk = Desk::again(&file, now);
    let since = |desk: &mut Desk| desk.view()["unfinished"][0]["since"].clone();
    desk.does("Sell", sold("Rent May", 900, 4));
    desk.does("Sell", sold("Tea", 5, 2));
    assert_eq!(since(&mut desk), sold("Rent May", 900, 4));
    // Of two that have as much of it, the last one.
    desk.does("Sell", sold("Rent June", 900, 4));
    assert_eq!(since(&mut desk), sold("Rent June", 900, 4));
    drop(desk);
    let mut desk = Desk::again(&file, now);
    assert_eq!(since(&mut desk), sold("Rent June", 900, 4));
}

const TILL: &str = r#"app Till

table sales { id: Int, what: Text, on: Date, each: Int }

pub(web) spark sell(what: Text, people: Int):
    needs sales.write
    require people < 10 else "At most 9 people."
    sales.insert(what: what, on: today(), each: 100 / people)

page "Till":
    needs sales.read
    for s in sales:
        text "{s.what} {s.each}"
    form "Sell" -> sell:
        field what "What"
        field people "People"
"#;

#[test]
fn an_offer_is_about_something_recent_and_a_rule_only_about_the_last_thing() {
    let fixed = edit(TILL, "100 / people)", "100 / max(people, 1))");
    let fixed = edit(
        &fixed,
        "people < 10 else \"At most 9",
        "people < 100 else \"At most 99",
    );
    let tea = |people: u64| json!({"what":"Tea","people":people});
    // What they did from the first of March on, and when they open the next version.
    let after = |tries: &dyn Fn(&mut Desk), day: &str| {
        let dir = tempfile::tempdir().unwrap();
        let (app, file) = (dir.path().join("till.shr"), dir.path().join("till.sqlite"));
        std::fs::write(&app, TILL).unwrap();
        tries(&mut Desk::new(&file, &app, "2026-03-01T09:00:00"));
        let moved =
            Database::bring_up(&file, &image(&fixed, "{}"), &Plan::default(), 2, None).unwrap();
        assert!(matches!(moved, Moved::Updated));
        let mut desk = Desk::again(&file, &format!("{day}T09:00:00"));
        let view = desk.view();
        let offers = view["unfinished"].as_array().cloned().unwrap_or_default();
        let offers = offers
            .iter()
            .map(|it| it["fields"]["people"].as_u64().unwrap());
        offers.collect::<Vec<_>>()
    };
    let fails = |desk: &mut Desk| desk.refuses("Sell", tea(0), "Division by zero");
    let refused = |desk: &mut Desk, people| desk.refuses("Sell", tea(people), "At most 9");
    let sells = |desk: &mut Desk| drop(desk.does("Sell", tea(4)));

    assert_eq!(after(&fails, "2026-03-31"), [0]);
    assert_eq!(after(&fails, "2026-04-01"), [0; 0], "that was a month ago");
    assert_eq!(after(&|desk| refused(desk, 50), "2026-03-02"), [50]);
    assert_eq!(after(&|desk| refused(desk, 50), "2026-05-02"), [0; 0]);
    let went_on = |desk: &mut Desk| {
        fails(desk);
        refused(desk, 50);
        sells(desk);
    };
    assert_eq!(
        after(&went_on, "2026-03-02"),
        [0],
        "only the mistake is left"
    );
    let tried_more = |desk: &mut Desk| {
        refused(desk, 50);
        refused(desk, 60);
    };
    assert_eq!(after(&tried_more, "2026-03-02"), [60]);
    let others = |desk: &mut Desk| {
        refused(desk, 50);
        let body = desk.offer("Sell", tea(4));
        assert_eq!(desk.ask("Bo", Role::Reviewer, &body).status, 200);
    };
    assert_eq!(after(&others, "2026-03-02"), [50], "somebody else went on");
}

const REVIEW: &str = r#"app Review

table docs { id: Int, words: Int }
table checks { id: Int, doc: Int, based: Revision, score: Int }

pub(web) spark write(id: Int, words: Int):
    needs docs.write
    docs.update(id, words: words)

pub(web) spark request(id: Int):
    needs docs.read, checks.write
    let d = docs.get(id)
    checks.insert(id: checks.count() + 1, doc: id, based: revision(d), score: 0)

pub(web) spark grade(id: Int):
    needs docs.read, checks.write
    let c = checks.get(id)
    let d = docs.get(c.doc)
    checks.update(id, score: 100 / d.words)

page "Review":
    needs docs.read, checks.read
    for d in docs:
        form "Write {d.id}" -> write:
            bind id = d.id
            field words "Words"
        button "Request {d.id}" -> request(d.id)
    for c in checks:
        button "Grade {c.id}" -> grade(c.id)
"#;

#[test]
fn a_fix_can_compare_revisions_as_the_app_does() {
    let seed = r#"{"docs":[{"id":1,"words":10}]}"#;
    let mut session = Session::new(image(REVIEW, seed));
    session.choose("Write 1", json!({"words":0}));
    session.choose("Request 1", json!({}));
    session.fails("Grade 1", json!({}));
    let report = read(&session.report(1));
    assert_eq!(
        json!(report.revisions),
        json!({"checks":{"1":3},"docs":{"1":2}})
    );
    let update = "    checks.update(id, score: 100 / d.words)\n";
    let with = |body: &str| {
        let image = image(&edit(REVIEW, update, body), seed);
        report.with(&image, &Plan::default()).unwrap()["result"].clone()
    };
    // Nobody changed the document in between, so this rule stops nothing.
    let rule = "    require revision(d) == c.based else \"Somebody changed it.\"\n";
    assert_eq!(with(&format!("{rule}{update}")), "fails");
    let right =
        "    if revision(d) == c.based:\n        checks.update(id, score: 100 / (d.words + 1))\n";
    assert_eq!(with(right), "works");
    let mut edited = json!(report);
    edited["revisions"]["docs"] = json!({"9":2});
    let error = read(&edited).repeat().unwrap_err();
    assert!(
        format!("{error:#}").contains("belongs to no row"),
        "{error:#}"
    );
}

const ROTA: &str = r#"app Rota

table people { id: Int, kind: Text, load: Int }
table turns { id: Int, each: Int }
table flags { id: Int }

fn alike(one: Text, other: Text) -> Bool:
    return one == other

fn size(kind: Text) -> Int:
    if kind == "Day":
        return 8
    return 0

pub(web) spark join(kind: Text):
    needs people.write
    people.insert(id: people.count() + 1, kind: kind, load: 0)

pub(web) spark share(person: Int):
    needs people.read, turns.write
    let p = people.get(person)
    turns.insert(id: person, each: 40 / size(p.kind))

pub(agent) spark check(person: Int):
    needs people.write
    people.update(person, load: 1)

page "Rota":
    needs people.read, turns.read, flags.read
    form "Join" -> join { field kind "Kind" }
    for p in people:
        button "Share {p.id}" -> share(p.id)
    metric "Shared" turns.sum(each)
    audience agent:
        let each = 100 / flags.count()
        text "{each}"
"#;

#[test]
fn a_verdict_says_what_the_report_could_not_show() {
    let turns = |ids: std::ops::RangeInclusive<i64>| {
        let turns: Vec<_> = ids.map(|id| json!({"id":id,"each":1})).collect();
        json!({"turns":turns,"flags":[{"id":1},{"id":2}]}).to_string()
    };
    let end = "    return 0\n";
    let five = |seed: &str| image(&edit(ROTA, end, "    return 5\n"), seed);
    let fails = |seed: &str| {
        let mut session = Session::new(image(ROTA, seed));
        session.choose("join", json!({"kind":"Day"}));
        session.choose("join", json!({"kind":"Night"}));
        session.fails("Share 2", json!({}));
        session.report(1)
    };
    // It stopped before it added a turn. There is one with that ID already.
    for ids in [2..=7, 1..=250] {
        let seed = turns(ids);
        let now = read(&fails(&seed))
            .with(&five(&seed), &Plan::default())
            .unwrap();
        assert_eq!(
            (&now["result"], &now["error"]),
            (&json!("fails"), &json!("turns #2 already exists"))
        );
    }

    let seed = turns(10..=230);
    let report = fails(&seed);
    // One flag stays, or the page for agents could not open before it.
    assert_eq!(report["rows"]["flags"].as_array().unwrap().len(), 1);
    assert_eq!(report["left_out"], json!({"people":1,"turns":21,"flags":1}));
    let report = read(&report);
    let with = |body: &str| {
        let image = image(&edit(ROTA, end, body), &seed);
        report.with(&image, &Plan::default()).unwrap()
    };
    let now = with("    return 5\n");
    assert_eq!(
        (&now["result"], &now["unseen"]),
        (&json!("works"), &json!({"turns":21}))
    );
    assert_eq!(now["page_unseen"], json!({"people":1,"turns":21,"flags":1}));
    assert_eq!(now["compares"], json!([]));
    let now = with("    if kind == \"Night\":\n        return 5\n    return 0\n");
    assert_eq!(
        (&now["result"], &now["compares"]),
        (&json!("fails"), &json!(["Night"]))
    );
    // However it gets there.
    for body in [
        "    let late = \"Night\"\n    if kind == late:\n        return 5\n    return 0\n",
        "    for late in [\"Eve\", \"Night\"]:\n        if late == kind:\n            return 5\n    return 0\n",
        "    let rest = replace_once(kind, \"Night\", \"\")\n    return 5\n",
        "    if alike(kind, \"Night\"):\n        return 5\n    return 0\n",
    ] {
        let now = with(body);
        assert_eq!(now["result"], "fails", "{now}");
        assert!(now["compares"].to_string().contains("Night"), "{now}");
    }
    // Words that nothing is compared with are no reason to doubt it.
    let now = with("    require kind != \"\" else \"Choose a kind.\"\n    return 5\n");
    assert_eq!(
        (&now["result"], &now["compares"]),
        (&json!("works"), &json!([]))
    );
    // It opens for a try, for everybody.
    Session::new(report.session(None, &Plan::default()).unwrap());
}

/// Whoever is first takes a turn. The page lists them by name.
const TURNS: &str = r#"app Turns

enum Pace { Slow, Fast }

table people { id: Int, name: Text, pace: Pace, weight: Int }
table turns { id: Int, who: Int, points: Int }

fn points(name: Text, weight: Int) -> Int:
    return 100 / weight

pub(web) spark add(name: Text, pace: Pace, weight: Int):
    needs people.write
    people.insert(name: name, pace: pace, weight: weight)

pub(web) spark next():
    needs people.read, turns.write
    var who = 0
    for p in people:
        if who == 0:
            who = p.id
    let p = people.get(who)
    turns.insert(who: who, points: points(p.name, p.weight))

page "Turns":
    needs people.read, turns.read
    metric "Turns" turns.count()
    for p in people by name:
        text "{p.name} {len(p.name)} {p.weight}"
    form "Add" -> add:
        field name "Name"
        field pace "Pace"
        field weight "Weight"
    button "Next turn" -> next()
"#;

#[test]
fn a_fix_that_goes_by_the_number_length_or_order_of_text_says_so() {
    let fails = |source: &str, people: &[(&str, i64)]| {
        let mut session = Session::new(image(source, "{}"));
        for (name, weight) in people {
            session.choose("add", json!({"name":name,"pace":"Slow","weight":weight}));
        }
        session.fails("Next turn", json!({}));
        read(&session.report(1))
    };
    let two = [("Zoe 7", 0), ("Ana", 5)];
    let takes = |source: &str, people: &[(&str, i64)], new: &str| {
        let now = fails(source, people).with(&image(new, "{}"), &Plan::default());
        now.unwrap()["takes"].clone()
    };
    let points = |body: &str| edit(TURNS, "    return 100 / weight\n", body);
    let rows = |by: &str| {
        edit(
            TURNS,
            "    for p in people:\n",
            &format!("    for p in people{by}:\n"),
        )
    };
    let guard = "    if weight == 0:\n        return 0\n    return 100 / weight\n";
    let count =
        "    let n = number(name)\n    if n == none:\n        return 0\n    return 100 / n\n";
    let longer = "    if len(name) > 20:\n        return 20\n    return 100 / weight\n";
    for (new, expected) in [
        (points(guard), json!([])),
        (points(count), json!(["number"])),
        (
            points("    let on = read_date(name) ?? date(2026, 1, 1)\n    return 100 / day(on)\n"),
            json!(["date"]),
        ),
        (
            points(
                "    let on = read_date(name, \"D-M-YYYY\") ?? date(2026, 1, 1)\n    return 100 / day(on)\n",
            ),
            json!(["date"]),
        ),
        (
            points("    return 100 / (read_decimal(name, 2) ?? 100)\n"),
            json!(["number"]),
        ),
        (
            points("    return 100 / len(read_csv(name))\n"),
            json!(["cells"]),
        ),
        (
            points("    return 100 / len(trim(name))\n"),
            json!(["length"]),
        ),
        (rows(" by name desc"), json!(["order"])),
        // These have the same order there. Only what people wrote has not.
        (rows(" by pace, weight desc"), json!([])),
        (rows(" where p.weight > 0 by name"), json!([])),
    ] {
        assert_eq!(takes(TURNS, &two, &new), expected, "{new}");
    }
    // It went by the same before, so that is nothing new.
    let (was, now) = (points(longer), points(&longer.replace("100 / weight", "5")));
    assert_eq!(takes(&was, &two, &now), json!([]));
    assert_eq!(takes(TURNS, &two, &now), json!(["length"]));

    let dir = tempfile::tempdir().unwrap();
    let [fix, saved] = ["fix.shr", "report.json"].map(|name| dir.path().join(name));
    let by_name = rows(" by name").replace("100 / weight", "len(name)");
    std::fs::write(&fix, by_name).unwrap();
    std::fs::write(&saved, json!(fails(TURNS, &two)).to_string()).unwrap();
    let (ok, said) = frag(&["--app", text(&fix), "reproduce", text(&saved), "--text"]);
    let note = "It goes by how long a text is and the order of texts. The report has stand-ins for what they wrote, so it can turn out differently there.";
    assert!(ok && said.as_str().unwrap().contains(note), "{said}");
}

/// One `require` with an answer for each thing that can be wrong.
const HALL: &str = r#"app Hall

table seats { id: Int, name: Text }

fn problem(name: Text, day: Int) -> Text:
    needs seats.read
    if len(name) > 12:
        return "Too long."
    if seats.count() >= 250:
        return "All {seats.count()} seats are taken."
    if seats.count(name: name) > 0:
        return "{upper(trim(name))} has a seat on day {day}."
    if day == 7:
        return "We are closed on Sunday."
    return ""

pub(web) spark book(name: Text, day: Int):
    needs seats.write
    require problem(name, day) == "" else problem(name, day)
    seats.insert(name: name)

page "Hall":
    needs seats.read
    metric "Seats" seats.count()
    form "Book" -> book:
        field name "Name"
        field day "Day"
"#;

#[test]
fn a_report_about_a_rule_gives_the_answer_they_got() {
    let seats = |count: i64| {
        let rows: Vec<_> = (1..=count)
            .map(|id| json!({"id":id,"name":format!("Guest {id}")}))
            .collect();
        image(HALL, &json!({"seats":rows}).to_string())
    };
    let refused = |image: Image, name: &str, text: bool| {
        let mut session = Session::new(image);
        session.choose("book", json!({"name":" Bo Derek ","day":1}));
        let body = session.fails("book", json!({"name":name,"day":7}));
        let report = Database::report(&session.path, 1, text).unwrap();
        (body["error"].clone(), json!(report))
    };
    // Its stand-in is short, so another answer comes first.
    let (said, report) = refused(seats(3), "Bartholomew Longname", false);
    assert_eq!(said, "Too long.");
    assert_eq!(report["needs_text"], json!(["book.name"]));
    assert!(!read(&report).runs(), "{report}");
    let (said, report) = refused(seats(3), "Bartholomew Longname", true);
    let again = read(&report).repeat().unwrap();
    assert_eq!((&again["error"], &report["error"]), (&said, &said));

    // With fewer rows there would be room, and it is Sunday.
    let (said, report) = refused(seats(249), "Ana", false);
    assert_eq!(said, "All 250 seats are taken.");
    assert_eq!(read(&report).repeat().unwrap()["error"], said);
    assert!(
        report.get("left_out").is_none_or(Value::is_null),
        "{report}"
    );

    // What it says about the text itself is the same with a stand-in.
    let (said, report) = refused(seats(3), " Bo Derek ", false);
    assert_eq!(said, "BO DEREK has a seat on day 7.");
    let again = read(&report).repeat().unwrap();
    assert_eq!(again["error"], "TEXT 1 has a seat on day 7.");
    assert!(!report.to_string().to_lowercase().contains("derek"));
}

#[test]
fn a_page_that_left_rows_out_says_so() {
    let lines: Vec<_> = (1..=301)
        .map(|id| json!({"id":id,"size":if id == 5 { 0 } else { 4 }}))
        .collect();
    let seed = json!({"lines":lines}).to_string();
    let source = |bar: &str| {
        let head = "app Bars\n\ntable lines { id: Int, size: Int }\n\npage \"Bars\":\n    needs lines.read\n    metric \"Lines\" lines.count()\n";
        image(&format!("{head}{bar}"), &seed)
    };
    let session = Session::new(source(""));
    let bar = "    for n in lines:\n        bar \"{n.id}\" from 0 to 100 / n.size of 100\n";
    let moved = Database::bring_up(
        &session.path,
        &Image {
            seed: r#"{"lines":[]}"#.into(),
            ..source(bar)
        },
        &Plan::default(),
        1,
        None,
    );
    let Moved::Kept {
        report: Some(report),
        ..
    } = moved.unwrap()
    else {
        panic!("one line has no size");
    };
    let fixed = "    for n in lines:\n        if n.size != 0:\n            bar \"{n.id}\" from 0 to 100 / n.size of 100\n";
    let fixed = Image {
        seed: r#"{"lines":[]}"#.into(),
        ..source(fixed)
    };
    let now = report.with(&fixed, &Plan::default()).unwrap();
    assert_eq!(
        (&now["result"], &now["page_unseen"]),
        (&json!("works"), &json!({"lines":100}))
    );
}

#[test]
fn a_draft_that_was_out_of_date_is_no_mistake() {
    let source = edit(TAB, "pub(web) spark split", "pub(web, agent) spark split");
    let mut session = Session::new(image(&source, EMPTY));
    session.choose("join", json!({"name":"Ana"}));
    session.choose("add", json!({"what":"Rent","dollars":900}));
    let (status, body) = session.try_as(&person("Junior", Role::Agent), "split", json!({}));
    assert_eq!(status, 200, "{body}");
    session.choose("join", json!({"name":"Ben"}));
    let approve = json!({"op":"change","room":"main","at":4,"id":"yes","action":{"kind":"approve","proposal":3}});
    let (status, body) = session.send(&person("Lead", Role::Reviewer), approve);
    assert_eq!(
        (status, &body["code"]),
        (409, &json!("stale_proposal")),
        "{body}"
    );
    let error = Database::report(&session.path, 1, false).err().unwrap();
    assert!(error.to_string().contains("out of date"), "{error}");
}

#[test]
fn making_a_report_never_keeps_somebody_from_saving() {
    let mut session = nobody_home();
    session.fails("Split Corner Café 7", json!({}));
    let path = session.path.clone();
    let until = Instant::now() + Duration::from_secs(1);
    std::thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| {
                while Instant::now() < until {
                    let _ = Database::report(&path, 1, false);
                    let _ = Database::attempts(&path);
                }
            });
        }
        while Instant::now() < until {
            let start = Instant::now();
            session.choose("add", json!({"what":"Tea","dollars":1}));
            assert!(start.elapsed().as_secs() < 4, "{:?}", start.elapsed());
        }
    });
}

#[test]
fn a_fix_can_go_on_to_what_the_action_had_not_reached() {
    let source = r#"app Jobs

table jobs { id: Int, hours: Int, people: Int }
table totals { id: Int, sum: Int }
table notes { id: Int }

pub(web) spark finish(job: Int):
    needs jobs.read, totals.write
    let j = jobs.get(job)
    let each = j.hours / j.people
    let t = totals.get(3)
    totals.update(3, sum: t.sum + each)

page "Jobs":
    needs jobs.read, totals.read, notes.read
    metric "Notes" notes.count()
    for j in jobs:
        button "Finish {j.id}" -> finish(j.id)
"#;
    let seed = r#"{"jobs":[{"id":1,"hours":8,"people":0},{"id":2,"hours":8,"people":1}],
        "totals":[{"id":1,"sum":0},{"id":3,"sum":5}],"notes":[{"id":1}]}"#;
    let mut session = Session::new(image(source, seed));
    session.fails("Finish 1", json!({}));
    let report = session.report(1);
    assert_eq!(report["rows"]["totals"].as_array().unwrap().len(), 2);
    assert_eq!(report["left_out"], json!({"jobs":1,"notes":1}));
    let fixed = image(&edit(source, "j.hours / j.people", "j.hours"), seed);
    let now = read(&report).with(&fixed, &Plan::default()).unwrap();
    assert_eq!(
        (&now["result"], &now["changes"][0]["new"]),
        (&json!("works"), &json!(13))
    );
}

/// Columns and arguments with the names that a report, a row or a clock uses
/// itself, and a mistake behind every button.
const DIARY: &str = r#"app Diary

enum Mood { Good, Bad }
struct Contact { name: Text, phone: Text? }

table notes {
    id: Int, last: Text?, clock: Text, tags: Vec<Text>, contact: Contact
    day: Date, at: Time, seen: DateTime?, mood: Mood, size: Int
}

pub(web) spark write(last: Text?, clock: Text, day: Date, at: Time):
    needs notes.write
    let words = split(lower(clock), " ")
    notes.insert(last: last, clock: trim(clock), tags: words, contact: Contact { name: upper(clock), phone: last }, day: day, at: at, seen: now(), mood: Mood.Good, size: 0)

pub(web) spark share(id: Int, rows: Text, values: Text?):
    needs notes.write
    let n = notes.get(id)
    let first = split(lower(trim(n.clock)), " ")[0]
    let loud = upper(n.contact.name)
    let late = n.day + 1
    let each = 100 / n.size
    notes.update(id, size: each, last: "{first} {loud} {late} {rows}")

pub(web) spark shape(id: Int, pattern: Text):
    needs notes.write
    let n = notes.get(id)
    notes.update(id, clock: format(n.day, pattern))

pub(web) spark born(id: Int, year: Text):
    needs notes.write
    let found = number(year)
    require found != none else "{year} is not a year."
    notes.update(id, day: date(found, 13, 1))

pub(web) spark call(id: Int, phone: Text):
    needs notes.write
    let found = number(phone)
    require found != none else "{phone} is not a number."
    notes.update(found, size: 1)

pub(web) spark pick(id: Int):
    needs notes.write
    let n = notes.get(id)
    notes.update(id, clock: split(n.clock, "-")[2])

page "Diary":
    needs notes.read
    form "Write" -> write:
        field last "Last" optional
        field clock "Clock"
        field day "Day"
        field at "At"
    search "Find a note":
        for n in notes where starts_with(lower(n.clock), "a") by clock desc:
            row:
                text n.clock
    tabs:
        tab "All":
            for n in notes:
                form "Share" -> share:
                    bind id = n.id
                    field rows "Rows"
                    field values "Values" optional
                form "Shape" -> shape:
                    bind id = n.id
                    field pattern "Pattern"
                form "Born" -> born:
                    bind id = n.id
                    field year "Year"
                form "Call" -> call:
                    bind id = n.id
                    field phone "Phone"
                button "Pick" -> pick(n.id)
"#;

#[test]
fn no_text_that_somebody_typed_is_in_a_report() {
    let dir = tempfile::tempdir().unwrap();
    let mut desk = LoanDesk::new(&dir.path().join("diary.sqlite"), own(DIARY));
    let typed = [
        "Quokka",
        "Zebra",
        "4155550123",
        "Wombat",
        "Yy Xylophone",
        "1987",
    ];
    let note = json!({"last":"Quokka 4155550123","clock":" Zebra-4155550123 Wombat ",
        "day":"2026-07-31","at":"14:05"});
    desk.done("write", note);
    desk.fails("share", json!({"rows":"Wombat","values":"Quokka"}));
    desk.fails("shape", json!({"pattern":"Yy Xylophone"}));
    desk.fails("born", json!({"year":"1987"}));
    desk.fails("call", json!({"phone":"4155550123"}));
    desk.fails("pick", json!({}));
    let said: Vec<_> = (1..=5)
        .map(|number| {
            let report = json!(Database::report(&desk.path, number, false).unwrap());
            let failure = Database::failure(&desk.path, number).unwrap();
            for text in [report.to_string(), failure.to_string()] {
                // The program itself has none of these words.
                let text = text.replace(&json!(DIARY).to_string(), "").to_lowercase();
                for word in typed.iter().flat_map(|word| word.split(' ')) {
                    let word = word.to_lowercase();
                    assert!(word.len() < 3 || !text.contains(&word), "{word} in {text}");
                }
            }
            // Dates, times and numbers are what a mistake is often about.
            let row = &report["rows"]["notes"][0];
            assert_eq!(
                [&row["day"], &row["at"], &row["seen"], &row["size"]],
                [
                    &json!("2026-07-31"),
                    &json!("14:05"),
                    &json!("2026-12-24T09:00:00"),
                    &json!(0)
                ]
            );
            let repeated = read(&report).repeat();
            (
                report,
                repeated
                    .map(|it| it["error"].clone())
                    .map_err(|it| it.to_string()),
            )
        })
        .collect();
    let error = |number: usize| said[number - 1].0["error"].as_str().unwrap().to_owned();
    assert_eq!(error(1), "Division by zero");
    let (share, _) = &said[0];
    assert_eq!(share["values"]["late"], "2026-08-01", "{share}");
    assert!(
        share["values"]["loud"]
            .as_str()
            .unwrap()
            .starts_with("TEXT"),
        "{share}"
    );
    assert_eq!(share["needs_text"], Value::Null);
    assert!(
        error(2).starts_with("This pattern does not fit."),
        "{}",
        error(2)
    );
    // These take a number out of the text, so the error has it too.
    assert_eq!(error(3), "There is no day … in month … of the year …");
    assert_eq!(said[2].0["needs_text"], json!(["born.year"]));
    assert_eq!(error(4), "Missing notes #…");
    assert_eq!(said[3].0["needs_text"], json!(["call.phone"]));
    assert_eq!(
        error(5),
        "There is no item … in a list of …. The first is …."
    );
    assert_eq!(said[4].0["needs_text"], json!(["notes.clock"]));
    assert_eq!(said[0].1, Ok(json!("Division by zero")));
    // Somebody who agreed to send the text has a report that runs.
    let full = Database::report(&desk.path, 3, true).unwrap();
    assert_eq!(
        json!(full)["error"],
        "There is no day 1 in month 13 of the year 1987"
    );
}

/// Reads a file from a bank by itself, line by line.
const MONEY: &str = r#"app Money

table payments { id: Int, day: Date?, name: Text, account: Text, cents: Int, share: Int }

fn read_cents(text: Text) -> Int:
    let parts = split(replace(text, ".", ""), ",")
    return (number(parts[0]) ?? 0) * 100 + (number(parts[1]) ?? 0)

pub(web) spark add_file(content: Text):
    needs payments.write
    for line in split(content, "\n"):
        let cells = split(line, ";")
        if lower(cells[0]) == "day" or line == "":
            continue
        let parts = split(cells[0], "-")
        let cents = read_cents(cells[3])
        let known = payments.count(name: cells[1], account: cells[2])
        payments.insert(day: read_date("{parts[2]}-{parts[1]}-{parts[0]}"), name: cells[1], account: cells[2], cents: cents, share: 100000 * known / cents)

page "Money":
    needs payments.read
    metric "Payments" payments.count()
    form "Add the payments" -> add_file { field content "The file from your bank" }
"#;

#[test]
fn a_file_that_cannot_be_read_gives_a_report_that_runs() {
    let head = "Day;Name;Account;Amount;Note\r\n";
    let file = |lines: &str| json!({"content":format!("{head}{lines}")});
    let mut session = Session::new(image(MONEY, "{}"));
    session.choose(
        "add_file",
        file("30-06-2026;Quokka Bakery;4155550123;-1.012,50;rent for Zebra\r\n"),
    );
    // It only divides by zero for somebody who was there before.
    let second = "01-07-2026;Wombat; NL91ABNA0417164300;0,00;\r\n\
        31-07-2026;Quokka Bakery;4155550123;0,00;Zebra, again\r\n";
    let error = session.fails(
        "add_file",
        file(&second.replace(
            "Wombat; NL91ABNA0417164300;0,00",
            "Wombat; NL91ABNA0417164300;3,00",
        )),
    );
    assert_eq!(error["error"], "Division by zero");
    let report = session.report(1);
    let sent = report.to_string();
    for word in [
        "Quokka",
        "Zebra",
        "Wombat",
        "Bakery",
        "4155550123",
        "NL91",
        "Account",
        "rent",
    ] {
        let sent = sent.replace(&json!(MONEY).to_string(), "");
        assert!(!sent.contains(word), "{word} in {sent}");
    }
    let row = &report["rows"]["payments"][0];
    let account = row["account"].as_str().unwrap();
    assert!(
        account.len() == 10 && account.parse::<u64>().is_ok(),
        "{account}"
    );
    assert_eq!(
        report["attempt"]["args"]["content"],
        format!(
            "Day;text 1;text 2;text 3;text 4\r\n\
            01-07-2026;text 5; text 6;3,00;\r\n\
            31-07-2026;text 7;{account};0,00;text 8, text 8\r\n"
        )
    );
    assert_eq!(row["name"], "text 7");
    // The step before it had the same people in it.
    let before = report["before"][0]["args"]["content"].as_str().unwrap();
    let line = format!("30-06-2026;text 7;{account};-1.012,50;");
    assert!(before.contains(&line), "{before}");
    assert_eq!(report["needs_text"], Value::Null);
    let report = read(&report);
    assert_eq!(report.repeat().unwrap()["error"], "Division by zero");
    let fixed = edit(MONEY, "100000 * known / cents", "0");
    let now = report.with(&image(&fixed, "{}"), &Plan::default()).unwrap();
    assert_eq!(now["result"], "works", "{now}");
    let days = now["changes"].as_array().unwrap().iter();
    let days: Vec<_> = days
        .filter(|it| it["column"] == "day")
        .map(|it| &it["new"])
        .collect();
    assert_eq!(days, [&json!("2026-07-01"), &json!("2026-07-31")], "{now}");

    // What only goes wrong with the real names says so.
    let by_name = edit(MONEY, "/ cents)", "/ (len(cells[1]) - 13))");
    let mut session = Session::new(image(&by_name, "{}"));
    session.fails("add_file", file(second));
    let report = session.report(1);
    assert_eq!(report["needs_text"], json!(["add_file.content"]));
    assert!(!report.to_string().contains("Wombat"), "{report}");
    assert!(
        read(&report)
            .repeat()
            .unwrap_err()
            .to_string()
            .contains("add_file.content")
    );
    let full = Database::report(&session.path, 1, true).unwrap();
    assert_eq!(
        full.attempt.as_ref().unwrap().args["content"],
        format!("{head}{second}")
    );
    assert_eq!(full.repeat().unwrap()["result"], "fails");
}

const CONTACTS: &str = r#"app Contacts

table contacts { id: Int, name: Text, host: Text }

fn names() -> Vec<Text>:
    needs contacts.read
    var names: Vec<Text> = []
    for contact in contacts by name:
        names += [contact.name]
    return names

pub(web) spark add_file(content: Text):
    needs contacts.write
    for line in split(content, "\n"):
        let cells = split(line, ";")
        contacts.insert(name: cells[0], host: split(cells[1], "@")[1])

page "Contacts":
    needs contacts.read
    for name in names():
        text "{100 / (100 - contacts.count(name: name))}"
    form "Add the contacts" -> add_file { field content "Your contacts" }
"#;

/// Otherwise the right repair doesn't help the report.
#[test]
fn a_file_fails_again_at_the_same_line_or_not_at_all() {
    let good = "Quokka;ann@example.com\nWombat;bo@example.com\nZebra;";
    // The stand-in of the first address has no @ in it either.
    let mut session = Session::new(image(CONTACTS, "{}"));
    session.fails("add_file", json!({"content":format!("{good}\n")}));
    let report = session.report(1);
    assert_eq!(
        report["needs_text"],
        json!(["add_file.content"]),
        "{report}"
    );

    // This is the third line both times.
    let whole = edit(
        CONTACTS,
        "split(cells[1], \"@\")[1]",
        "split(\"at @\", \"@\")[len(cells) - 1]",
    );
    let mut session = Session::new(image(&whole, "{}"));
    session.fails("add_file", json!({"content":format!("{good};;\n")}));
    let report = session.report(1);
    assert_eq!(report["needs_text"], Value::Null, "{report}");
    assert_eq!(read(&report).repeat().unwrap()["result"], "fails");

    // Both of these are known. Without the first one it would stop at the other.
    let new = "let new = 1 / (1 - contacts.count(name: cells[0]))";
    let twice = edit(
        &whole,
        "contacts.insert(name: cells[0]",
        &format!("{new}\n        contacts.insert(name: cells[0]"),
    );
    let mut session = Session::new(image(&twice, "{}"));
    let known: Vec<_> = (0..250).map(|n| format!("Quokka {n};a")).collect();
    session.choose("add_file", json!({"content":known.join("\n")}));
    session.fails(
        "add_file",
        json!({"content":"Zebra;1\nQuokka 0;2\nQuokka 249;3"}),
    );
    let report = session.report(1);
    assert_eq!(report["needs_text"], Value::Null, "{report}");
    assert_eq!(report["values"]["cells"][0], "text 2", "{report}");
    assert_eq!(report["rows"]["contacts"][0]["name"], "text 2");

    // The page has them in the order of their names, and stand-ins have another.
    let page = edit(
        &whole,
        "100 - contacts.count(name: name)",
        "2 - contacts.count(name: name)",
    );
    let mut session = Session::new(image(&page, "{}"));
    session.fails(
        "add_file",
        json!({"content":"Zebra;1\nQuokka;2\nWombat;3\nZebra;4"}),
    );
    let report = session.report(1);
    assert_eq!(report["place"][0]["in"], "page Contacts", "{report}");
    assert_eq!(report["needs_text"], Value::Null, "{report}");
}

/// The fourth loan ever fails, and so does more time for one that is due today.
fn mistaken() -> String {
    changed(&[
        (
            "    require id > 0 else \"That can't happen.\"",
            "    let share = value / (id - 4)\n    loans.update(id, value: share)",
        ),
        (
            "    if loan.due == none:\n        loans.update(id, due: today() + days)",
            "    if loan.due == none:\n        loans.update(id, due: today() + days)\n    elif_due",
        ),
    ])
    .replace(
        "    elif_due",
        "    for other in loans where other.id == id and other.due != none:\n        let left = 100 / (other.due - today())\n        loans.update(id, value: left)\n    if loan.due == none:\n        loans.update(id, note: none)",
    )
}

#[test]
fn a_row_that_is_gone_still_counts_where_it_fails_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut desk = LoanDesk::new(&dir.path().join("live.sqlite"), own(&mistaken()));
    desk.done("befriend", json!({"name":"Ana"}));
    for item in ["Drill", "Saw", "Tent"] {
        desk.lend(item, Some("2026-12-30"));
    }
    let lamp = json!({"item":"Lamp","kind":"Tool","friend":1,"since":"2026-12-01",
        "due":"2026-12-30","note":null,"value":100});
    // Nobody deleted anything, so the rows that don't matter stay behind.
    desk.fails("lend", lamp.clone());
    desk.done("Delete Tent", json!({}));
    desk.done("Delete Saw", json!({}));
    desk.fails("lend", lamp.clone());
    for number in [1, 2] {
        let report = json!(Database::report(&desk.path, number, false).unwrap());
        // Their friend is number 1, so the loan with that number stays too.
        let kept: Vec<_> = report["rows"]["loans"].as_array().unwrap().iter().collect();
        assert_eq!((kept.len(), &kept[0]["id"]), (1, &json!(1)), "{report}");
        assert_eq!(report["last_ids"]["loans"], 3, "{report}");
        assert_eq!(report["values"]["id"], 4, "{report}");
        let place = &report["place"][0];
        assert_eq!(place["code"], "let share = value / (id - 4)", "{place}");
        let report = read(&report);
        assert_eq!(report.repeat().unwrap()["result"], "fails");

        // So does a session that starts from it, one step before.
        let file = dir.path().join(format!("again-{number}.sqlite"));
        let image = report.session(None, &Plan::default()).unwrap();
        let mut again = LoanDesk::new(&file, image);
        let error = again.fails("lend", lamp.clone());
        assert_eq!(error["error"], "Division by zero");
        // A report of that one is the same mistake, with the same ID.
        let second = Database::report(&file, 1, false).unwrap();
        assert_eq!((&second.id, second.last_ids["loans"]), (&report.id, 3));

        // And with a program that was changed.
        let fixed = own(&mistaken().replace("(id - 4)", "(id - 5)"));
        let now = report.with(&fixed, &Plan::default()).unwrap();
        assert_eq!(
            (&now["result"], &now["changes"][0]["id"]),
            (&json!("works"), &json!(4))
        );
        let image = report.session(Some(fixed), &Plan::default()).unwrap();
        let mut moved = LoanDesk::new(&dir.path().join(format!("moved-{number}.sqlite")), image);
        moved.done("lend", lamp.clone());
        assert!(moved.view().to_string().contains("Delete Lamp"));
        moved.fails("lend", lamp.clone());
    }
}

#[test]
fn a_mistake_about_the_date_says_when_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    let mut desk = LoanDesk::new(&path("live.sqlite"), own(&mistaken()));
    desk.done("befriend", json!({"name":"Ana"}));
    desk.lend("Drill", Some("2026-12-24"));
    desk.fails("More time for Drill", json!({"days":7}));
    let file = path("report.json");
    let args = ["report", text(&desk.path), "1", "--out", text(&file)];
    assert!(frag(&args).0);
    // The loop and the line in it have their place.
    let report = read(&serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap());
    let codes: Vec<_> = report
        .place
        .iter()
        .map(|at| at["code"].as_str().unwrap())
        .collect();
    assert_eq!(codes[0], "let left = 100 / (other.due - today())");

    // Months later, on another computer.
    let out = path("again.sqlite");
    let args = ["reproduce", text(&file), "--out", text(&out)];
    let (_, found) = frag_at("2027-03-01", &args);
    assert_eq!(
        found["reports"][0]["when"], "24 December 2026 at 09:00",
        "{found}"
    );
    let open = format!(
        "SHRAPNEL_NOW=2026-12-24T09:00 frag --app {} serve --demo",
        out.display()
    );
    assert_eq!(found["open"], open, "{found}");
    std::fs::remove_file(&out).unwrap();
    let (_, said) = frag_at("2027-03-01", &[&args[..], &["--text"]].concat());
    let said = said.as_str().unwrap();
    for line in [
        "  It happened on 24 December 2026 at 09:00.\n",
        "due 2026-12-24",
        "returned none",
        &open,
    ] {
        assert!(said.contains(line), "{line} in {said}");
    }
    assert!(!said.contains("Random"), "{said}");
    let image = Database::read_image(&out).unwrap();
    let mut again = LoanDesk {
        db: Database::open(&out, image).unwrap(),
        path: out,
        now: desk.now.clone(),
        ..desk
    };
    again.fails("More time for text 1", json!({"days":7}));
    again
        .on("2026-12-25T09:00:00")
        .done("More time for text 1", json!({"days":7}));
}

#[test]
fn a_fix_can_ask_for_the_date_where_the_program_before_it_did_not() {
    let source = edit(TAB, SHARE, FIXED);
    let source = edit(
        &source,
        "    return dollars / people\n",
        "    if today() > 2020-01-01:\n        return dollars / people\n    return 0\n",
    );
    let mut session = nobody_home();
    session.fails("Split Corner Café 7", json!({}));
    let report = read(&session.report(1));
    assert!(report.clock.is_none() && report.moment().is_none());
    let now = report
        .with(&image(&source, EMPTY), &Plan::default())
        .unwrap();
    assert_eq!(now["result"], "works", "{now}");
}
