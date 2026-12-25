//! Loops in a drill, for whoever would otherwise write the same step for each
//! hour of a day.
mod support;

use serde_json::Value;
use std::{fs, path::Path};
use support::{frag, text};

const VALVES: &str = r#"app Valves

enum Place { Garden, Roof }
struct Pump { name: Text, litres: Int }
table readings { id: Int, place: Place, litres: Int, at: DateTime, by: Text }

pub(web) spark add(place: Place, litres: Int, at: DateTime, by: Text):
    needs readings.write
    require litres < 6000 else "{litres} is too much."
    readings.insert(place: place, litres: litres, at: at, by: by)

pub(web) spark drop(id: Int):
    needs readings.write
    readings.delete(id)

page "Valves":
    metric "Readings" readings.count()
    metric "Litres" readings.sum(litres)
    for one in readings by id desc limit 1:
        fact "Last" one.by
    for one in readings:
        text "{one.place} {one.litres} {format(one.at, "D MMM H:mm:ss")} {one.by}"
        button "Drop" detail "{one.id}" -> drop(one.id)
    form "Add" -> add:
        field place "Place"
        field litres "Litres"
        field at "At"
        field by "By"
"#;

/// Each line of a drill, with four spaces for each `~`.
fn check(dir: &Path, drill: &str) -> (bool, Value) {
    let steps = drill.replace('~', "    ").replace('\n', "\n    ");
    let file = dir.join("valves.shr");
    fs::write(&file, format!("{VALVES}\ndrill \"One\":\n    {steps}\n")).unwrap();
    frag(&["--app", text(&file), "check", "--json"])
}

#[test]
fn a_loop_in_a_drill_does_its_steps_for_each_value() {
    let dir = tempfile::tempdir().unwrap();
    for drill in [
        "for hour in 0 to 23:\n~human add(Place.Garden, 5000 + 3 * hour, 2026-07-04T00:00 + hour * 60, \"Ana\")\n~expect \"Readings\" == hour + 1\n~expect \"Garden {5000 + 3 * hour}\"\nexpect \"Litres\" == 120828\nfor id in 1 to 24:\n~human drop(id)\nexpect \"Readings\" == 0",
        "for day in 2026-07-30 to 2026-08-01:\n~today day\n~for who in [\"Ana\", \"Bea\"]:\n~~human add(Place.Roof, 6000, now(), who) expect blocked \"6000 is too much.\"\n~~human add(Place.Roof, 10, now(), \"{who} on {day}\")\nexpect \"Readings\" == 6\nexpect \"Roof 10 1 Aug 9:00:00 Bea on 2026-08-01\"",
        "for place in [Place.Garden, Place.Roof]:\n~human add(place, 1, now(), \"{place}\")\n~expect \"{place} 1\"\nnow 2026-07-04T10:00:30 + 90\nhuman add(Place.Roof, 2, now(), \"Ana\")\nexpect \"Roof 1\"\nexpect \"Roof 2 4 Jul 11:30:30 Ana\"",
        // Two values that belong together, and a fact that is one of them.
        "for pump in [Pump { name: \"Ana\", litres: 3 }, Pump { name: \"Bea\", litres: 5 }]:\n~human add(Place.Roof, pump.litres, now(), pump.name)\n~expect \"Last\" == pump.name\n~expect \"{pump.name}\"\nexpect \"Litres\" == 8",
        // In the last round there is nothing left to pair it with.
        "for one in 1 to 4:\n~for other in one + 1 to 4:\n~~human add(Place.Roof, one * other, now(), \"{one}-{other}\")\nexpect \"Readings\" == 6\nexpect \"Roof 12 1 Jan 9:00:00 3-4\"",
    ] {
        let (ok, report) = check(dir.path(), drill);
        assert!(ok, "{report}\n{drill}");
        assert_eq!(report["verified_scenarios"][0], "One");
    }
}

#[test]
fn a_step_that_fails_in_a_loop_says_in_which_round() {
    let dir = tempfile::tempdir().unwrap();
    let day = "human add(Place.Roof, 1, now(), \"Ana\")\nfor hour in 0 to 23:\n~for who in [\"Ana\", \"Bea\"]:\n~~human add(Place.Garden, 5000 + 50 * hour, now(), who)\nexpect \"Readings\" == 49";
    let (ok, report) = check(dir.path(), day);
    let said = report["error"].as_str().unwrap();
    assert!(
        !ok && said
            .ends_with("Drill One, step 42 with hour = 20, who = \"Ana\": 6000 is too much."),
        "{said}"
    );
    assert_eq!(report["location"]["line"], 34);

    // A step around the loop has no round.
    let (_, report) = check(dir.path(), &day.replace("50 * hour", "hour"));
    assert!(report.get("error").is_none(), "{report}");
    let last = day.replace("50 * hour", "hour").replace("== 49", "== 50");
    let (_, report) = check(dir.path(), &last);
    let said = report["error"].as_str().unwrap();
    assert!(said.contains("Drill One, step 50: "), "{said}");
}

#[test]
fn a_loop_that_cannot_go_says_what_to_write() {
    let dir = tempfile::tempdir().unwrap();
    let add = "human add(Place.Roof, 1, now(), \"Ana\")";
    for (line, why) in [
        (
            "for one in readings:",
            "Go over their IDs, as in `for one in 1 to 4:`.",
        ),
        (
            "for n in 3:",
            "Say where it ends, as in `for n in 0 to 23:`",
        ),
        ("for n in 3 to 2:", "Put the lowest first, as in `0 to 23`."),
        (
            "for n in 0 to 2000:",
            "make 1,000 steps at most. For more rows, let one action",
        ),
        (
            "for n in 0 to 600:\n~human undo",
            "make 1,000 steps at most.",
        ),
        (
            "for n in 0 to 10 by 2:",
            "Work out the rest from it, as in `i * 2`",
        ),
        (
            "for n in today() to today() + 3:",
            "so it can't ask for the day",
        ),
        (
            "for n in 0 to 3:\n~let more = n",
            "begins with human, agent, call, approve, reject, me, today, now, given, for or expect.",
        ),
        (
            "for n in 0 to 3:\n~for n in 0 to 3:\n~~human undo",
            "There is a `n` here already.",
        ),
        ("for n in 0 to 3:\n~expect \"Roof {m}\"", "Unknown value m"),
        (
            "for n in 0 to 3:\n~for m in 5 to n:\n~~human undo",
            "There is nothing to go over here.",
        ),
        ("for n, m in [1, 2]:", "A `for` takes one name."),
        (
            "for n in 0 to 3:\n~now 2026-07-04T00:00 + m",
            "Unknown value m",
        ),
        (
            "for n in 0 to 3:\n~expect \"Last\" == 2026-07-04 + n",
            "Write it the way the page shows it",
        ),
        (
            "for n in 0 to 3:\n~if n > 1:\n~~human undo",
            "so write a drill for each case.",
        ),
        ("repeat 4:", "Write `for n in 1 to 5:`."),
    ] {
        let (ok, report) = check(
            dir.path(),
            &format!("{line}\n~{add}\nexpect \"Readings\" == 3"),
        );
        let said = report["error"].as_str().unwrap_or_default();
        assert!(!ok && said.contains(why), "{line}\n{report}");
    }
    // Around a loop its name means nothing, and braces are only braces.
    let (_, report) = check(
        dir.path(),
        &format!("for n in 1 to 3:\n~{add}\nexpect \"Readings\" == n"),
    );
    let said = report["error"].as_str().unwrap();
    assert!(said.ends_with("as in `== 3` or `== \"Paid\"`"), "{said}");
    let (_, report) = check(dir.path(), &format!("{add}\nexpect not \"Roof {{m}}\""));
    assert!(report.get("error").is_none(), "{report}");
}

/// What is wrong is where somebody can repair it, and not below the drill.
#[test]
fn a_mistake_in_a_loop_is_at_its_own_line() {
    let dir = tempfile::tempdir().unwrap();
    let add = "human add(Place.Roof, 1, now(), \"Ana\")";
    let long = "expect \"{repeat(\"a\", 1000000)}\"";
    for (drill, line, why) in [
        (
            format!("for n in 0 to 40:\n~for m in 0 to 40:\n~~{add}"),
            32,
            "make 1,000 steps at most",
        ),
        (
            format!("for n in 0 to 2:\n~{add}\n~expect \"Readings\" == 6 / n"),
            33,
            "`6`: Division by zero",
        ),
        (
            format!("for n in 0 to 2:\n~{add}\n~expect \"{{n}} on {{today()}}\""),
            33,
            "Write the day itself, as in `2026-07-31`",
        ),
        // A thousand of these would be a gigabyte.
        (
            format!("{add}\nfor n in 0 to 900:\n~{long}"),
            33,
            "more than 16 MB of text",
        ),
        (
            format!(
                "{add}\nfor text in [repeat(\"a\", 1000000)]:\n~for n in 1 to 90:\n~~expect \"{{text}}\""
            ),
            34,
            "more than 16 MB of text",
        ),
    ] {
        let (ok, report) = check(dir.path(), &format!("{drill}\nexpect \"Readings\" == 3"));
        let said = report["error"].as_str().unwrap_or_default();
        assert!(!ok && said.contains(why), "{drill}\n{report}");
        assert_eq!(report["location"]["line"], line, "{drill}\n{report}");
    }
}

/// A round with a long value still has a message that somebody can read.
#[test]
fn a_long_value_is_cut_where_a_step_fails() {
    let dir = tempfile::tempdir().unwrap();
    let drill = "for who in [repeat(\"é\", 5000)]:\n~human add(Place.Roof, 6000, now(), \"Ana\")\nexpect \"Readings\" == 1";
    let (_, report) = check(dir.path(), drill);
    let said = report["error"].as_str().unwrap();
    let round = said.split("who = ").nth(1).unwrap();
    assert!(round.ends_with("éé…: 6000 is too much."), "{said}");
    assert!(round.chars().count() < 120, "{said}");
}

/// `repeat` makes a whole file in one line, and nobody wants to read that back.
#[test]
fn a_long_text_in_a_drill_is_cut_in_what_went_wrong() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("notes.shr");
    let source = r#"app Notes

table notes { id: Int, text: Text }

pub(web) spark add(text: Text):
    needs notes.write
    notes.insert(text: text)
    say "{text}"

page "Notes":
    metric "Notes" notes.count()
    form "Add" -> add:
        field text "Text"
    save "Notes" as "notes.csv":
        table "Text":
            for note in notes:
                row note.text
    for note in notes:
        fact "Last" note.text

drill "Long":
    human add(LONG)
"#;
    let source = source.replace("LONG", "repeat(\"é \", 15000)");
    for (step, why) in [
        (
            "for n in 1 to 1:\n        expect \"b{repeat(\"é \", 15000)}\"",
            "The page doesn't say \"bé é",
        ),
        (
            "expect \"Last\" == \"a\"",
            "Expected Last == \"a\", got \"é é",
        ),
        (
            "for n in 1 to 1:\n        expect \"Last\" == \"{repeat(\"é \", 14000)}a\"",
            " é é a\", got \"…é é",
        ),
        (
            "expect saves \"notes.csv\" with \"a\"",
            "Closest are \"Text\" and \"\\\"é é",
        ),
        (
            "expect says \"a\"",
            "The last decision doesn't say \"a\". It said \"é é",
        ),
    ] {
        fs::write(&file, format!("{source}    {step}\n")).unwrap();
        let (_, report) = frag(&["--app", text(&file), "check", "--json"]);
        let said = report["error"].as_str().unwrap_or_default();
        assert!(said.contains(why) && said.contains('…'), "{step}\n{said}");
        assert!(said.chars().count() < 1000, "{step}\n{said}");
    }
    let gone = source.replace(
        "page \"Notes\":\n",
        "page \"Notes\":\n    if notes.count() > 0:\n        button \"One\" -> add(\"1\")\n",
    );
    let gone = gone.replace(
        "    form \"Add\" -> add:\n        field text \"Text\"\n",
        "",
    );
    fs::write(&file, format!("{gone}    expect \"Notes\" == 1\n")).unwrap();
    let (_, report) = frag(&["--app", text(&file), "check", "--json"]);
    let said = report["error"].as_str().unwrap_or_default();
    assert!(
        said.contains("doesn't offer add(text: \"é é") && said.chars().count() < 1000,
        "{said}"
    );
}

#[test]
fn a_reason_in_a_loop_can_have_its_value() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("notes.shr");
    let source = "app Notes\n\ntable notes { id: Int, text: Text }\n\npub(agent) draft note(text: Text):\n    needs notes.write\n    notes.insert(text: text)\n\npage \"Notes\":\n    metric \"Notes\" notes.count()\n    form \"Note\" -> note:\n        field text \"Text\"\n\ndrill \"No\":\n    for n in 1 to 2:\n        agent note(\"{n}\")\n        reject \"Not {n}.\"\n    expect \"Notes\" == 0\n";
    fs::write(&file, source).unwrap();
    let db = dir.path().join("no.sqlite");
    let (ok, report) = frag(&["record", "No", "--app", text(&file), "--out", text(&db)]);
    assert!(ok, "{report}");
    let (_, history) = frag(&["history", "--json", text(&db)]);
    let history = history.to_string();
    assert!(
        history.contains("Not 1.") && history.contains("Not 2."),
        "{history}"
    );
}

#[test]
fn a_place_in_a_loop_is_one_place() {
    let dir = tempfile::tempdir().unwrap();
    let drill =
        "for n in 1 to 30:\n~human add(Place.Roof, 1, now(), \"Ana\")\nexpect \"Readings\" == 30";
    check(dir.path(), drill);
    let app = dir.path().join("valves.shr");
    let (ok, found) = frag(&["query", "--kind", "drill", "--json", text(&app)]);
    assert!(ok, "{found}");
    let places = found["results"][0]["references"].as_array().unwrap();
    assert_eq!(places.len(), 1, "{found}");
}

#[test]
fn a_step_that_is_too_large_says_how_much_there_can_be() {
    let dir = tempfile::tempdir().unwrap();
    let add = |letters: usize| {
        let by = format!("repeat(\"a\", {letters})");
        format!("human add(Place.Roof, 1, now(), {by})\nexpect \"Readings\" == 1")
    };
    let (ok, report) = check(dir.path(), &add(60_000));
    assert!(ok, "{report}");
    let (ok, report) = check(dir.path(), &add(70_000));
    let said = report["error"].as_str().unwrap();
    assert!(
        !ok && said.contains("step 1: ") && said.contains("So send up to 60 KB at once, or"),
        "{said}"
    );
}

const VISITS: &str = r#"app Door

table visits { id: Int, badge: Text, by: Text, on: Date? }

pub(web, http) spark enter(badge: Text):
    needs visits.write
    visits.insert(badge: badge, by: me())

pub(web, http) spark remove(id: Int):
    needs visits.write
    visits.delete(id)

page "Door":
    metric "Visits" visits.count()
    for visit in visits where visit.by == me():
        button "Remove {visit.badge}" -> remove(visit.id)
"#;

fn door(source: &str) -> (bool, String) {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("door.shr");
    std::fs::write(&app, source).unwrap();
    let seed =
        r#"{"visits":[{"id":1,"badge":"red","by":"Eva"},{"id":4,"badge":"blue","by":"Eva"}]}"#;
    std::fs::write(app.with_extension("seed.json"), seed).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_frag"))
        .args(["check", app.to_str().unwrap()])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    (output.status.success(), text.into_owned())
}

#[test]
fn a_drill_can_begin_with_its_own_rows() {
    let drill = |steps: &str| {
        let lines: String = steps.lines().map(|line| format!("    {line}\n")).collect();
        door(&format!("{VISITS}\ndrill \"Rows\":\n{lines}"))
    };
    for good in [
        // The rows of the seed are gone, and IDs go on from the last one.
        "given visits(id: 7, badge: \"a\", by: \"Ana\")\ngiven visits(badge: \"b\", by: \"Ana\")\nexpect \"Visits\" == 2\nme \"Ana\"\nhuman remove(8)\nexpect \"Visits\" == 1",
        "given no visits\nexpect \"Visits\" == 0\ncall enter(\"a\")\nexpect \"Visits\" == 1",
        "today 2026-03-01\nme \"Ana\"\nfor n in 1 to 30:\n    given visits(badge: \"{n}\", by: \"Ana\", on: 2026-03-01)\nexpect remove(30)\nexpect not remove(31)",
        "expect \"Visits\" == 2",
    ] {
        let (ok, text) = drill(good);
        assert!(ok, "{good}\n{text}");
    }
    for (bad, why) in [
        (
            "given visit(badge: \"a\", by: \"b\")\nexpect clear",
            "There is no table `visit`. Did you mean `visits`?",
        ),
        (
            "given visits(bagde: \"a\", by: \"b\")\nexpect clear",
            "visits has no column `bagde`. Did you mean `badge`?",
        ),
        (
            "given visits(badge: \"a\")\nexpect clear",
            "This row of visits has no by",
        ),
        (
            "given visits(\"a\", \"b\")\nexpect clear",
            "Name each column, as in `given visits(badge: …)`",
        ),
        ("given visits(badge: 1, by: \"b\")\nexpect clear", "1"),
        (
            "given visits(badge: \"a\", badge: \"a\", by: \"b\")\nexpect clear",
            "badge is there twice",
        ),
        (
            "given visits(badge: \"a\", by: \"b\", on: today())\nexpect clear",
            "it can't ask for the day",
        ),
        (
            "given visits(id: 1, badge: \"a\", by: \"b\")\ngiven visits(id: 1, badge: \"a\", by: \"b\")\nexpect clear",
            "Duplicate visits ID 1",
        ),
        (
            "call enter(\"a\")\ngiven no visits\nexpect clear",
            "A drill begins with its rows",
        ),
        (
            "insert visits(badge: \"a\")\nexpect clear",
            "write `given visits(badge: …)`",
        ),
        (
            "visits(badge: \"a\")\nexpect clear",
            "write `given visits(…)`",
        ),
    ] {
        let (ok, text) = drill(bad);
        assert!(!ok && text.contains(why), "{bad}\n{text}");
    }
    // A rule that always holds does here too.
    let (ok, text) = door(&format!(
        "{VISITS}\nalways \"A badge says something\":\n    visits.count(badge: \"\") == 0\n\ndrill \"Rows\":\n    given visits(badge: \"\", by: \"Ana\")\n    expect clear\n"
    ));
    assert!(!ok && text.contains("A badge says something"), "{text}");
}

#[test]
fn a_button_for_one_person_is_no_rule_for_a_call() {
    let said = "remove(1) is on Eva's page and not on everybody's";
    let (ok, text) = door(VISITS);
    assert!(ok && text.contains(said), "{text}");
    let rule = "require visits.get(id).by == me() else \"This isn't yours.\"";
    assert!(text.contains(rule), "{text}");

    // What it says to write is enough.
    let fixed = VISITS.replace(
        "    visits.delete",
        &format!("    {rule}\n    visits.delete"),
    );
    let shared = VISITS.replace(" where visit.by == me()", "");
    let closed = VISITS.replace("pub(web, http) spark remove", "pub(web) spark remove");
    let meant = format!(
        "{VISITS}\ndrill \"A guard clears up\":\n    me \"Somebody else\"\n    call remove(1)\n    expect \"Visits\" == 1\n"
    );
    for quiet in [fixed, shared, closed, meant] {
        let (ok, text) = door(&quiet);
        assert!(ok && !text.contains("anybody with a key"), "{text}");
    }
    // A call of a device in a drill was maybe only convenient.
    let device =
        format!("{VISITS}\ndrill \"Gone\":\n    call remove(1)\n    expect \"Visits\" == 1\n");
    assert!(door(&device).1.contains(said));
}
