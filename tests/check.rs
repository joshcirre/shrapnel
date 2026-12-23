//! What `frag check` finds in a program that compiles and passes its drills.
mod support;

use serde_json::{Value, json};
use std::{fs, path::Path};
use support::{fails, frag, text};

fn check(dir: &Path, source: &str) -> (bool, Value) {
    let app = dir.join("shop.shr");
    fs::write(&app, source).unwrap();
    frag(&["--app", text(&app), "check", "--json"])
}

const SHOP: &str = r#"app Shop

table sales { id: Int, cents: Int }

fn half(cents: Int, all: Vec<Int>) -> Int:
    return cents

page "Shop":
    needs sales.read
    let total = sales.sum(cents)
    metric "Half" half(total, [1, 2])
"#;

#[test]
fn two_slashes_after_a_value_are_hardly_a_remark() {
    let dir = tempfile::tempdir().unwrap();
    let note = |line: &str| {
        let source = SHOP.replace("    return cents\n", &format!("    {line}\n"));
        let (ok, report) = check(dir.path(), &source);
        assert!(ok, "{line}\n{report}");
        report["warnings"][0].as_str().map(str::to_owned)
    };
    for line in [
        "return cents // 2",
        "return cents //2",
        "return (cents + 1) // 2",
        "return all[0] // len(all)",
        "return cents // (cents + 1)",
        "return cents // cents",
        "return cents // max(2, len(all)) * 2",
    ] {
        let found = note(line).unwrap_or_else(|| panic!("{line}"));
        let remark = &line[line.find("//").unwrap()..];
        let column = line.find("//").unwrap() + 5;
        assert!(
            found.contains(&format!("shop.shr:6:{column}: `{remark}` is a comment")),
            "{found}"
        );
    }
    for line in [
        "return cents // 2 of them",
        "return cents // half",
        "return cents // days",
        "return cents // TODO",
        "return cents // (why)",
        "return cents // 1-7",
        "return 3 // 2026-07-31",
        "return 10 // 50%",
        "return cents // cents, not euros",
        "return cents // \"2\"",
        "return cents /// 2",
        "return cents // 2 + ",
        "return cents //",
        "// 2\n    return cents",
    ] {
        assert_eq!(note(line), None, "{line}");
    }
}

#[test]
fn a_remark_in_place_of_a_sum_is_told_next_to_the_drill_that_fails() {
    let dir = tempfile::tempdir().unwrap();
    let drill = "\ndrill \"Half of it\":\n    human sell(10)\n    expect \"Half\" == 5\n";
    let spark = "\npub(web) spark sell(cents: Int):\n    needs sales.write\n    sales.insert(cents: cents)\n\npage \"Shop\":";
    let source = SHOP
        .replace("return cents", "return cents // 2")
        .replace("\npage \"Shop\":", spark)
        + "    button \"Sell\" -> sell(10)\n"
        + drill;
    let (ok, report) = check(dir.path(), &source);
    let error = report["error"].as_str().unwrap();
    assert!(
        !ok && error.contains("Expected Half == 5, got 10\n"),
        "{error}"
    );
    assert!(error.contains(":6:18: `// 2` is a comment"), "{error}");
    assert!(report["location"]["line"].as_u64() > Some(15), "{report}");
    let (_, tests) = frag(&["test", text(&dir.path().join("shop.shr")), "--json"]);
    let notes = &tests["suites"][0]["notes"];
    assert!(notes[0].as_str().unwrap().contains("`// 2`"), "{tests}");

    // The colon of the line went into the remark too.
    let source = SHOP.replace(
        "    return cents\n",
        "    if cents // 2 > 1:\n        return 1\n    return 2\n",
    );
    let (ok, report) = check(dir.path(), &source);
    let error = report["error"].as_str().unwrap();
    assert!(!ok && error.contains("so its `:` doesn't count"), "{error}");
}

const TEAM: &str = r#"app Team

table settings { id: Int, target: Int }
table people { id: Int, name: Text }

pub(web) spark add(name: Text):
    needs people.write
    people.insert(name: name)

fn remove(id: Int):
    needs people.write
    people.delete(id)

pub(web) spark leave(id: Int):
    needs people.write
    remove(id)

component Share():
    needs people.read, settings.read
    let goal = settings.get(1)
    metric "Each" goal.target / people.count()

page "Team":
    needs people.read, settings.read
    panel:
        Share()
    for person in people:
        button "Leave" detail person.name -> leave(person.id)
    form "Add" -> add:
        field name "Name"
"#;

fn team(dir: &Path, source: &str, rows: &str) -> (bool, Value) {
    fs::write(dir.join("shop.seed.json"), rows).unwrap();
    check(dir, source)
}

fn package(dir: &Path) -> (bool, Value) {
    let out = dir.join("Team.app");
    let made = frag(&[
        "--app",
        text(&dir.join("shop.shr")),
        "desktop",
        "--out",
        text(&out),
    ]);
    if made.0 {
        fs::remove_dir_all(out).unwrap();
    }
    made
}

#[test]
fn a_page_that_fails_names_the_line_and_the_rows() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let fails = |(ok, report): (bool, Value), error: &str, line: u64| {
        assert!(!ok, "{report}");
        let said = report["error"].as_str().unwrap();
        assert!(said.ends_with(error), "{said}");
        assert!(said.contains(&format!("shop.shr:{line}:")), "{said}");
        assert_eq!(report["location"]["line"], line);
    };
    let alone = r#"{"settings":[{"id":1,"target":10}],"people":[]}"#;
    let full = r#"{"settings":[{"id":1,"target":10}],"people":[{"id":4,"name":"Ana"}]}"#;

    let starts =
        "fails with the rows it starts with: Rendering Team: Rendering Share: Division by zero";
    fails(team(dir, TEAM, alone), starts, 21);
    fails(package(dir), starts, 21);
    let nothing = "fails without any rows: Rendering Team: Rendering Share: Missing settings #1";
    fails(team(dir, TEAM, "{}"), nothing, 20);

    // Nothing is wrong until the last person leaves.
    let (ok, report) = team(dir, TEAM, full);
    assert!(ok, "{report}");
    let left = "The page fails once somebody has deleted all the rows they can, the last with \"Leave\": Rendering Team: Rendering Share: Division by zero";
    let said = report["warnings"][0].as_str().unwrap();
    assert!(said.ends_with(&format!("shop.shr:21:5: {left}")), "{said}");
    fails(package(dir), left, 21);
    let (ok, tests) = frag(&["test", text(&dir.join("shop.shr")), "--json"]);
    assert!(ok, "{tests}");
    assert_eq!(tests["suites"][0]["notes"], report["warnings"]);

    // The one row of settings always stays.
    let asks = TEAM.replace("people.count()", "max(people.count(), 1)");
    let (ok, report) = team(dir, &asks, full);
    assert!(ok && report.get("warnings").is_none(), "{report}");
    assert!(package(dir).0);

    // So do the people if nothing deletes them.
    let stays = TEAM.replace("people.delete(id)", "people.update(id, name: \"\")");
    let (ok, report) = team(dir, &stays, full);
    assert!(ok && report.get("warnings").is_none(), "{report}");
}

#[test]
fn a_rule_can_keep_the_last_row() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let seed = r#"{"settings":[{"id":1,"target":10}],"people":[{"id":4,"name":"Ana"},{"id":7,"name":"Bo"}]}"#;
    let rule = "    require people.count() > 1 else \"Somebody has to stay.\"\n    remove(id)\n";
    let (ok, report) = team(dir, &TEAM.replace("    remove(id)\n", rule), seed);
    assert!(ok && report.get("warnings").is_none(), "{report}");
    assert!(package(dir).0);

    // Nobody can tell without pressing something else first, so it stays a
    // question, and the app can be packaged.
    let offered = "        if people.count() > 1:\n            button \"Leave\"";
    let (ok, report) = team(
        dir,
        &TEAM.replace("        button \"Leave\"", offered),
        seed,
    );
    assert!(ok, "{report}");
    let said = report["warnings"][0].as_str().unwrap();
    let asks = "The page fails without the rows that the app can delete: Rendering Team: Rendering Share: Division by zero. `frag hunt` looks for a way to get there.";
    assert!(said.ends_with(&format!("shop.shr:21:5: {asks}")), "{said}");
    assert!(package(dir).0);
}

#[test]
fn a_file_is_worked_out_once_and_its_mistake_is_one_of_the_program() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let save = |value: &str| {
        let shop = SHOP.replace("[1, 2]", "[1]");
        format!(
            "{shop}    save \"All\" as \"all.csv\":\n        table \"n\":\n            row {value}\n"
        )
    };
    let (_, plain) = check(dir, SHOP);
    let (ok, report) = check(dir, &save("100"));
    assert!(ok, "{report}");
    let file = &report["page"]["files"][0];
    assert_eq!(
        (&file["file"], &file["bytes"]),
        (&json!("all.csv"), &json!(11))
    );
    assert!(file["steps"].as_u64().unwrap() > 0 && file["limit"] == plain["page"]["limit"]);
    assert!(plain["page"].get("files").is_none(), "{plain}");

    let (ok, report) = check(dir, &save("100 / total"));
    let error = report["error"].as_str().unwrap();
    let wanted = "shop.shr:14:13: A file on the page fails with the seed today: Rendering Shop: Division by zero";
    assert!(!ok && error.ends_with(wanted), "{error}");
}

#[test]
fn a_page_that_fails_for_somebody_else_says_for_whom() {
    let dir = tempfile::tempdir().unwrap();
    let agent = SHOP.to_owned() + "    audience agent:\n        metric \"Rest\" 7 % total\n";
    let (ok, report) = check(dir.path(), &agent);
    let error = report["error"].as_str().unwrap();
    let wanted = "shop.shr:13:9: The page of an agent fails without any rows: Rendering Shop: Division by zero";
    assert!(!ok && error.ends_with(wanted), "{error}");
}

#[test]
fn a_row_that_stays_can_belong_to_one_that_is_gone() {
    // Nobody can leave while they have a task, and no task is ever deleted.
    let dir = tempfile::tempdir().unwrap();
    let source = r#"app Tasks

table people { id: Int, name: Text }
table tasks { id: Int, person: Int }

pub(web) spark leave(id: Int):
    needs people.write, tasks.read
    require tasks.count(person: id) == 0 else "They still have a task."
    people.delete(id)

page "Tasks":
    needs people.read, tasks.read
    for task in tasks:
        let person = people.get(task.person)
        text person.name
    for person in people:
        button "Leave" detail person.name -> leave(person.id)
"#;
    let rows = r#"{"people":[{"id":1,"name":"Ana"}],"tasks":[{"id":1,"person":1}]}"#;
    let (ok, report) = team(dir.path(), source, rows);
    assert!(ok && report.get("warnings").is_none(), "{report}");
    assert!(package(dir.path()).0);
}

#[test]
fn a_program_is_named_after_check_as_after_test() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("shop.shr");
    fs::write(&app, SHOP).unwrap();
    let named = frag(&["check", text(&app), "--json"]);
    assert!(named.0, "{}", named.1);
    assert_eq!(named, frag(&["--app", text(&app), "check", "--json"]));
    let one = "Name one program, as in `frag check app.shr`.";
    let gone = dir.path().join("gone.shr");
    fails(&["--app", text(&app), "check", text(&app), "--json"], one);
    fails(&["check", text(dir.path()), "--json"], one);
    fails(&["check", text(&gone), "--json"], "gone.shr");
}
