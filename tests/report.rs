//! What failed on one machine fails the same way on another, with fewer rows
//! and without people's words.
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
    assert_eq!(body, json!({"code":"app_fault","error":"Division by zero"}));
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
fn a_page_with_the_same_button_twice_is_a_mistake_in_the_app() {
    let mut session = Session::new(debts(&[("settle(p.id)", "settle(p.owes)")]));
    session.choose("borrow", json!({"name":"Ana","dollars":5}));
    let body = session.fails("borrow", json!({"name":"Ben","dollars":5}));
    assert_eq!(body["code"], "app_fault", "{body}");
    let report = read(&session.report(1));
    let again = report.repeat().unwrap();
    let error = again["error"].as_str().unwrap();
    assert!(error.contains("same decision for settle"), "{error}");
    let fixed = report.with(&debts(&[]), &Plan::default()).unwrap();
    assert_eq!(fixed["result"], "works");
}

#[test]
fn a_failure_with_a_name_and_a_missing_row_can_be_reported() {
    let mut session = Session::new(debts(&[]));
    session.choose("borrow", json!({"name":"Ana","dollars":5}));
    session.choose("Settle Ana", json!({}));
    let body = session.fails("Settle Ana", json!({}));
    assert_eq!(
        body,
        json!({"code":"invalid_choice","error":"Problem.Settled"})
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
        json!({"code":"app_fault","error":"Missing people #3"})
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

#[test]
fn skipping_releases_ends_where_opening_each_of_them_does() {
    // A small generator, so that a failure comes back with the same seed.
    let mut seed = 7_u64;
    let mut dice = |sides: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as usize % sides
    };
    let names = ["a", "b", "c", "d"];
    for round in 0..20 {
        let mut columns: Vec<(&str, i64)> = vec![("a", 1), ("b", 2)];
        let mut releases = vec![(clients(&columns, ""), Plan::default())];
        for release in 1..6_i64 {
            let was: Vec<_> = columns.iter().map(|(name, _)| *name).collect();
            let mut fills = vec![];
            // Keep each column, rename it or leave it behind, then add others.
            let mut next: Vec<(&str, i64)> = vec![];
            for (name, value) in &columns {
                let free: Vec<_> = names
                    .iter()
                    .filter(|new| !was.contains(new) && next.iter().all(|(n, _)| n != *new))
                    .collect();
                match dice(4) {
                    0 if !free.is_empty() => {
                        let new = free[dice(free.len())];
                        fills.push((*new, format!("@{name}")));
                        next.push((new, *value));
                    }
                    1 => {}
                    _ => next.push((name, *value)),
                }
            }
            for name in names {
                if !was.contains(&name) && next.iter().all(|(n, _)| *n != name) && dice(3) == 0 {
                    fills.push((name, (release * 10).to_string()));
                    next.push((name, release * 100));
                }
            }
            let gone: Vec<_> = was
                .iter()
                .copied()
                .filter(|name| next.iter().all(|(n, _)| n != name))
                .collect();
            let fills: Vec<_> = fills.iter().map(|(n, v)| (*n, v.as_str())).collect();
            columns = next;
            // Two releases with the same program are the same release.
            let page = format!("    text \"Release {release}\"\n");
            releases.push((clients(&columns, &page), answers(&fills, &gone)));
        }
        let line = line(releases);
        let last = line.len() - 1;
        for from in 0..last {
            let end = |stops: Vec<usize>| {
                let mut session = Session::new(line[from].0.clone());
                session.choose("add", json!({"name":"Ana"}));
                for (n, stop) in stops.into_iter().enumerate() {
                    let (image, plan) = &line[stop];
                    let moved = Database::bring_up(&session.path, image, plan, n as u64 + 1, None);
                    assert!(
                        matches!(moved.unwrap(), Moved::Updated),
                        "{round}: {from} to {stop}"
                    );
                }
                session.reopen();
                session.view()["elements"].clone()
            };
            let each = end((from + 1..=last).collect());
            assert_eq!(end(vec![last]), each, "{round}: {from}");
            let stop = from + 1 + dice(last - from);
            if stop < last {
                assert_eq!(end(vec![stop, last]), each, "{round}: {from}, {stop}");
            }
        }
    }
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
