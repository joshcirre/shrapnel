//! The clock in every host: what somebody decides at one moment has to read
//! the same for whoever opens, checks, copies or changes it at another.
mod support;

use serde_json::{Value, json};
use sha2::Digest;
use shrapnel::room::{Role, storage::Database};
use std::{
    fs,
    path::{Path, PathBuf},
};
use support::{Desk, Host, frag, frag_at, image, says, text};

const CARE: &str = r#"app Care

table plants { id: Int, name: Text, due: Date, last: DateTime?, luck: Int }

pub(web) spark add(name: Text, due: Date):
    needs plants.write
    plants.insert(name: name, due: due, luck: random(1, 1000000))

pub(web) spark water(id: Int):
    needs plants.write
    let plant = plants.get(id)
    require plant.due <= today() else "{plant.name} has time until {format(plant.due, "D MMM")}."
    plants.update(id, due: today() + 7, last: now())

pub(web) spark give(id: Int):
    needs plants.write
    plants.delete(id)

pub(web, agent) draft skip(id: Int, until: Date):
    needs plants.write
    let plant = plants.get(id)
    require until > today() else "That day is over."
    plants.update(id, due: until, last: now(), luck: random(1, 1000000))

page "Care":
    needs plants.read
    fact "Day" "{today()}"
    metric "Due" plants.count(due <= today())
    for plant in plants by due, name:
        text "{plant.name} {plant.due} {plant.luck}"
        if plant.last != none:
            text "{plant.name} had water on {format(plant.last, "ddd H:mm")}"
        if plant.due <= today():
            button "Water" detail plant.name -> water(plant.id)
        button "Give away" detail plant.name -> give(plant.id)
        form "Skip {plant.name}" -> skip:
            bind id = plant.id
            field until "Until" default today() + 3
    form "Add" -> add:
        field name "Name"
        field due "Due" default today()
"#;

fn write(dir: &Path, name: &str, source: &str) -> PathBuf {
    let file = dir.join(format!("{name}.shr"));
    fs::write(&file, source).unwrap();
    file
}

/// A fern that is due on the 3rd and a palm for the 5th.
fn garden(dir: &Path) -> (PathBuf, Desk) {
    let file = dir.join("care.sqlite");
    let mut desk = Desk::new(&file, &write(dir, "care", CARE), "2026-03-01T09:00:00");
    desk.does("Add", json!({"name":"Fern","due":"2026-03-03"}));
    desk.does("Add", json!({"name":"Palm","due":"2026-03-05"}));
    (file, desk)
}

#[test]
fn a_session_decided_on_one_day_verifies_on_another() {
    let dir = tempfile::tempdir().unwrap();
    let (file, mut desk) = garden(dir.path());
    let first = desk.view();
    assert_eq!(first["now"], "2026-03-01T09:00:00");
    assert_eq!(first["lasts"], 15 * 3600);
    assert_eq!(first["metrics"]["Due"], 0);
    let lucky: Vec<_> = says(&first);

    desk.now = "2026-03-04T23:59:59".into();
    let later = desk.view();
    assert_eq!(
        (&later["metrics"]["Due"], &later["lasts"]),
        (&json!(1), &json!(1))
    );
    desk.does("Water/Fern", json!({}));
    desk.now = "2026-03-05T00:00:00".into();
    assert_eq!(desk.view()["metrics"]["Due"], 1);
    assert_eq!(desk.view()["lasts"], 86_400);
    desk.does("Water/Palm", json!({}));
    let proof = desk.verify();
    let last = desk.view();
    drop(desk);

    // A year later, in another process and in another time zone.
    let mut desk = Desk::again(&file, "2027-03-01T00:00:00");
    assert_eq!(desk.verify(), proof);
    assert_eq!(Database::verify(&file).unwrap(), proof);
    let now = desk.view();
    assert_eq!(now["metrics"]["Due"], 2);
    assert_eq!(says(&now)[2..], says(&last)[2..], "the rows didn't move");

    // Earlier pages look as they did for whoever decided there.
    for (at, day, due) in [
        (2, "2026-03-01", 0),
        (3, "2026-03-04", 0),
        (4, "2026-03-05", 0),
    ] {
        let reply = desk.ask("Ben", Role::Reviewer, &json!({"op":"view","at":at}));
        let wanted = if at == 4 { "2027-03-01" } else { day };
        assert_eq!(says(&reply.body)[0], format!("Day: {wanted}"), "step {at}");
        assert_eq!(reply.body.get("lasts").is_some(), at == 4, "step {at}");
        if at != 4 {
            assert_eq!(reply.body["metrics"]["Due"], due, "step {at}");
        }
    }
    let reply = desk.ask("Ben", Role::Reviewer, &json!({"op":"view","at":2}));
    assert_eq!(says(&reply.body), lucky);
}

#[test]
fn a_draft_keeps_the_moment_it_was_written_at() {
    let dir = tempfile::tempdir().unwrap();
    let (file, mut desk) = garden(dir.path());
    desk.now = "2026-03-02T20:15:00".into();
    desk.does("Skip Fern", json!({"until":"2026-03-03"}));
    let foreseen = desk.view()["reviews"][0].clone();
    assert_eq!(foreseen["status"], "ready", "{foreseen}");

    // The day it was put off to is over by now, and it still can be agreed to.
    drop(desk);
    let mut desk = Desk::again(&file, "2026-03-09T08:00:00");
    assert_eq!(desk.view()["reviews"][0]["status"], "ready");
    let reply = desk.review("Ben", "approve", 3);
    assert_eq!(reply.status, 200, "{}", reply.body);
    let page = says(&desk.view());
    assert!(
        page.contains(&"Fern had water on Mon 20:15".into()),
        "{page:?}"
    );
    let proof = desk.verify();
    drop(desk);
    assert_eq!(Database::verify(&file).unwrap(), proof);
}

#[test]
fn a_draft_waits_in_vain_once_its_row_changed() {
    let dir = tempfile::tempdir().unwrap();
    for (change, reason) in [("Water/Fern", "changed"), ("Give away/Fern", "")] {
        let dir = dir.path().join(reason.len().to_string());
        fs::create_dir(&dir).unwrap();
        let (file, mut desk) = garden(&dir);
        desk.does("Skip Fern", json!({"until":"2026-03-20"}));
        desk.now = "2026-03-04T08:00:00".into();
        desk.does(change, json!({}));
        let review = desk.view()["reviews"][0].clone();
        assert_eq!(review["status"], "stale", "{review}");
        let reply = desk.review("Ben", "approve", 3);
        assert_eq!(reply.status, 409, "{}", reply.body);
        let text = reply.body["error"].as_str().unwrap();
        assert!(text.contains(reason), "{text}");
        assert_eq!(desk.review("Ben", "reject", 3).status, 200);
        let proof = desk.verify();
        drop(desk);
        assert_eq!(Database::verify(&file).unwrap(), proof);
    }
}

/// Number 2 was `Give away` for the fern yesterday, and is `Skip` today.
#[test]
fn a_page_from_yesterday_does_not_press_another_button_today() {
    let dir = tempfile::tempdir().unwrap();
    let (_, mut desk) = garden(dir.path());
    let give = desk.offer("Give away/Fern", json!({}));
    let add = desk.offer("Add", json!({"name":"Ivy","due":"2026-03-30"}));
    desk.now = "2026-03-03T00:00:01".into();
    let reply = desk.ask("Ana", Role::Reviewer, &give);
    assert_eq!(
        (reply.status, &reply.body["code"]),
        (409, &json!("stale_checkpoint"))
    );
    let reply = desk.ask("Ana", Role::Reviewer, &add);
    assert_eq!(
        reply.status, 409,
        "its number moved as well: {}",
        reply.body
    );
    let page = says(&desk.view());
    assert!(page.iter().any(|line| line.starts_with("Fern")), "{page:?}");

    // On the same day it does what it says, and once however often it is sent.
    let give = desk.offer("Give away/Fern", json!({}));
    let reply = desk.ask("Ana", Role::Reviewer, &give);
    assert_eq!(reply.status, 200, "{}", reply.body);
    desk.now = "2026-03-09T00:00:00".into();
    let again = desk.ask("Ana", Role::Reviewer, &give);
    assert_eq!(again.status, 200, "{}", again.body);
    assert_eq!(again.body["reused"], true, "{}", again.body);
    assert_eq!(desk.verify()["events"], 3);
    let mut other = give.clone();
    other["offer"] = json!("something else");
    assert_eq!(desk.ask("Ana", Role::Reviewer, &other).status, 409);
}

/// The day is nowhere in what these pass along. Only their words have it.
const PILLS: &str = r#"app Pills

table taken { id: Int, day: Date, at: DateTime, note: Text }

pub(web) spark take(note: Text):
    needs taken.write
    taken.insert(day: today(), at: now(), note: note)

pub(web) spark stop(note: Text):
    needs taken.write
    taken.insert(day: today(), at: now(), note: note)

page "Pills":
    needs taken.read
    let day = format(today(), "dddd")
    metric "Taken" taken.count()
    button "Took it on {day}" -> take("label")
    button "Took it" detail "On {day}" -> take("detail")
    button "Took one" confirm "Was it on {day}?" -> take("confirm")
    form "Write about {day}" -> stop:
        field note "Note"
    button "Just took it" -> take("plain")
    button "Finish" detail "{minute(now())} minutes so far" -> take("minutes")
"#;

#[test]
fn a_button_that_names_the_day_means_that_day() {
    let dir = tempfile::tempdir().unwrap();
    let app = write(dir.path(), "pills", PILLS);
    let friday = "2026-12-18T23:58:00";
    let mut desk = Desk::new(&dir.path().join("pills.sqlite"), &app, friday);
    let view = desk.view();
    for (number, label, tomorrow) in [
        (1, "Took it on Friday", 409),
        (2, "Took it", 409),
        (3, "Took one", 409),
        (4, "Write about Friday", 409),
        (5, "Just took it", 200),
        (6, "Finish", 409),
    ] {
        let choice = &view["choices"][number - 1];
        assert_eq!(choice["label"], label);
        let fields = match number {
            4 => json!({"note":"Fine"}),
            _ => json!({}),
        };
        let press = |offer: &Value, at: &Value| {
            json!({"op":"change","room":"main","at":at,"id":format!("{number}-{at}"),"offer":offer,
                "action":{"kind":"choose","choice":number,"fields":fields}})
        };
        desk.now = "2026-12-19T00:00:10".into();
        let at = desk.view()["at"].clone();
        let reply = desk.ask("Ana", Role::Reviewer, &press(&choice["offer"], &at));
        assert_eq!(reply.status, tomorrow, "{label}: {}", reply.body);
        // Another minute of the same day is no reason to ask again.
        desk.now = "2026-12-18T23:59:30".into();
        let at = desk.view()["at"].clone();
        let reply = desk.ask("Ana", Role::Reviewer, &press(&choice["offer"], &at));
        assert_eq!(reply.status, 200, "{label}: {}", reply.body);
        // Clients from before send the name of the choice. It goes by what the
        // button passes along, as it always did.
        desk.now = "2026-12-19T00:00:20".into();
        let at = desk.view()["at"].clone();
        let reply = desk.ask("Ana", Role::Reviewer, &press(&choice["form_id"], &at));
        assert_eq!(reply.status, 200, "{label}: {}", reply.body);
    }
    // An offer of another button is none of this one.
    let other = json!({"op":"change","room":"main","at":desk.view()["at"],"id":"other",
        "offer":view["choices"][0]["offer"],"action":{"kind":"choose","choice":5}});
    assert_eq!(desk.ask("Ana", Role::Reviewer, &other).status, 409);
    desk.verify();
}

/// It is tomorrow for Ben while it is still today for Ana.
#[test]
fn two_people_have_their_own_day() {
    let dir = tempfile::tempdir().unwrap();
    let (file, mut desk) = garden(dir.path());
    desk.now = "2026-03-03T02:00:00".into();
    desk.does("Water/Fern", json!({}));
    desk.now = "2026-03-02T13:00:00".into();
    let view = desk.view();
    assert_eq!(view["metrics"]["Due"], 0);
    desk.does("Add", json!({"name":"Ivy","due":"2026-03-02"}));
    let page = says(&desk.view());
    assert_eq!(page[0], "Day: 2026-03-02");
    assert!(
        page.contains(&"Fern had water on Tue 2:00".into()),
        "{page:?}"
    );
    // An earlier page is at the moment of whoever made it.
    let old = desk
        .ask("Ana", Role::Reviewer, &json!({"op":"view","at":3}))
        .body;
    assert_eq!(old["now"], "2026-03-03T02:00:00");
    let proof = desk.verify();
    drop(desk);
    assert_eq!(Database::verify(&file).unwrap(), proof);
}

/// A history of ten times `Water` says nothing.
#[test]
fn the_history_says_which_row_it_was_and_when() {
    let dir = tempfile::tempdir().unwrap();
    let (file, mut desk) = watered(dir.path());
    let told = |view: &Value| -> Vec<String> {
        let lines = view["history"].as_array().unwrap().iter();
        lines
            .map(|line| {
                let words = ["kind", "label", "detail", "when"].map(|key| &line[key]);
                let words = words.into_iter().filter_map(Value::as_str);
                words.collect::<Vec<_>>().join(", ")
            })
            .collect()
    };
    let before = told(&desk.view());
    assert_eq!(
        before[2..],
        [
            "proposed, Skip Palm, 2026-03-04T10:00:00",
            "applied, Water, Fern, 2026-03-04T10:00:00",
            "approved, Skip Palm, 2026-03-05T11:00:00",
            "applied, Give away, Fern, 2026-03-05T11:00:00",
        ]
    );
    desk.does("Skip Palm", json!({"until":"2026-03-28"}));
    desk.now = "2026-03-06T08:00:00".into();
    desk.refuses("Skip Palm", json!({"until":"2026-03-01"}), "That day");
    let view = desk.view();
    assert_eq!(view["refused"][0]["when"], "2026-03-06T08:00:00");
    // An agent reads the short version, which stays as it was.
    let body = json!({"op":"view","brief":true});
    let brief = desk.ask("Bot", Role::Agent, &body).body;
    assert!(brief["history"][0]["label"].is_string(), "{brief}");
    for word in ["\"detail\":\"Fern\"", "\"when\""] {
        assert!(!brief["history"].to_string().contains(word), "{brief}");
    }
    let proof = desk.verify();
    drop(desk);
    assert_eq!(Database::verify(&file).unwrap(), proof);
    let mut desk = Desk::again(&file, "2026-03-09T08:00:00");
    assert_eq!(told(&desk.view())[..6], before);
}

fn watered(dir: &Path) -> (PathBuf, Desk) {
    let (file, mut desk) = garden(dir);
    desk.now = "2026-03-04T10:00:00".into();
    desk.does("Skip Palm", json!({"until":"2026-03-08"}));
    desk.does("Water/Fern", json!({}));
    desk.refuses(
        "Add",
        json!({"name":"Ivy","due":"2026-02-30"}),
        "Enter a date",
    );
    desk.now = "2026-03-05T11:00:00".into();
    assert_eq!(desk.review("Ben", "approve", 3).status, 200);
    desk.does("Give away/Fern", json!({}));
    (file, desk)
}

#[test]
fn a_recording_restores_to_the_same_session() {
    let dir = tempfile::tempdir().unwrap();
    let (file, mut desk) = watered(dir.path());
    let (proof, recording) = (desk.verify(), desk.recording());
    let page = says(&desk.view());
    let (saved, out) = (dir.path().join("r.json"), dir.path().join("out.sqlite"));
    fs::write(&saved, recording.to_string()).unwrap();
    let app = dir.path().join("care.shr");
    let digest = proof["digest"].as_str().unwrap();
    let (ok, report) = frag_at(
        "2031-01-01",
        &[
            "--app",
            text(&app),
            "restore",
            "--from",
            text(&saved),
            "--out",
            text(&out),
            "--expect-digest",
            digest,
        ],
    );
    assert!(ok, "{report}");
    let mut copy = Desk::again(&out, &desk.now);
    assert_eq!(copy.verify(), proof);
    assert_eq!(says(&copy.view()), page);
    // What is added to each next is the same decision in both.
    let add = desk.offer("Add", json!({"name":"Ivy","due":"2026-04-01"}));
    copy.seed = desk.seed;
    for desk in [&mut desk, &mut copy] {
        assert_eq!(desk.ask("Ana", Role::Reviewer, &add).status, 200);
    }
    assert!(copy.recording() == desk.recording());
    drop((copy, desk));
    for file in [&file, &out] {
        let (ok, report) = frag_at("1999-01-01", &["--app", text(file), "verify-session"]);
        assert!(ok, "{report}");
    }

    // Somebody who changes a date in the file can't pass it off as this one.
    let spoiled = dir.path().join("spoiled.sqlite");
    for (path, value, reason) in [
        ("/steps/1/clock/now", json!("2026-03-02T09:00:00"), ""),
        ("/steps/1/clock/seed", json!(1), ""),
        (
            "/steps/1/clock/now",
            json!("2026-03-02T09"),
            "2026-12-24T09:00:00",
        ),
        ("/steps/1/clock/now", json!("T"), "2026-12-24T09:00:00"),
        (
            "/steps/1/clock/now",
            json!("2026-02-30T09:00:00"),
            "2026-12-24T09:00:00",
        ),
        ("/steps/1/clock/seed", json!(-1), ""),
        ("/steps/1/clock/zone", json!("UTC"), ""),
        ("/steps/1/clock", Value::Null, ""),
    ] {
        let mut changed = recording.clone();
        match changed.pointer_mut(path) {
            Some(place) => *place = value.clone(),
            None => {
                let (parent, key) = path.rsplit_once('/').unwrap();
                changed.pointer_mut(parent).unwrap()[key] = value.clone();
            }
        }
        fs::write(&saved, changed.to_string()).unwrap();
        let refused = Database::restore_recording(&saved, &spoiled, image(&app), None);
        let error = format!("{:#}", refused.unwrap_err());
        assert!(error.contains(reason), "{path} {value}: {error}");
        assert!(!spoiled.exists());
    }
}

/// What `compare` finds first, for a version with this change.
fn compared(dir: &Path, file: &Path, old: &str, new: &str) -> Value {
    assert!(CARE.contains(old) || old.is_empty());
    let app = write(dir, "candidate", &CARE.replacen(old, new, 1));
    let args = [
        "--app",
        text(&app),
        "compare",
        "--from",
        text(file),
        "--values",
    ];
    let (same, report) = frag_at("2026-12-01", &args);
    assert_eq!(report["matches"], same, "{report}");
    let (_, later) = frag_at("2031-12-01T23:59", &args);
    assert_eq!(report, later, "the answer is the same on another day");
    report["first_difference"].clone()
}

#[test]
fn compare_gives_each_version_the_moment_of_the_decision() {
    let dir = tempfile::tempdir().unwrap();
    let (file, desk) = watered(dir.path());
    drop(desk);
    let compared = |old: &str, new: &str| compared(dir.path(), &file, old, new);
    assert_eq!(compared("", ""), Value::Null);
    let diff = compared("\"{today()}\"", "format(today(), \"D MMM\")");
    assert_eq!(
        (&diff["seq"], &diff["candidate"]),
        (&json!(0), &json!("Day · 1 Mar")),
        "{diff}"
    );
    let diff = compared("due: today() + 7", "due: today() + 8");
    assert_eq!(
        (&diff["seq"], &diff["kind"]),
        (&json!(4), &json!("record")),
        "{diff}"
    );
    assert_eq!(
        (&diff["recorded"], &diff["candidate"]),
        (&json!("2026-03-11"), &json!("2026-03-12"))
    );
    let diff = compared("random(1, 1000000)", "random(1, 1000)");
    assert_eq!(
        (&diff["seq"], &diff["kind"]),
        (&json!(1), &json!("record")),
        "{diff}"
    );
    let diff = compared("plant.due <= today() else", "plant.due < today() else");
    assert_eq!(
        diff,
        Value::Null,
        "nobody watered one on the day it was due"
    );
}

/// A program that never asks what day it is, and the next version of it.
const JOBS: &str = r#"app Jobs

table jobs { id: Int, name: Text, done: Bool }

pub(web) spark add(name: Text):
    needs jobs.write
    jobs.insert(name: name, done: false)

pub(web) spark finish(id: Int):
    needs jobs.write
    jobs.update(id, done: true)

pub(web) spark drop(id: Int):
    needs jobs.write
    jobs.delete(id)

pub(web) draft rename(id: Int, name: Text):
    needs jobs.write
    jobs.update(id, name: name)

page "Jobs":
    needs jobs.read
    metric "Open" jobs.count(done: false)
    for job in jobs:
        text "{job.id} {job.name} {job.done}"
        button "Finish" detail job.name -> finish(job.id)
        button "Drop" detail job.name -> drop(job.id)
        form "Rename {job.name}" -> rename:
            bind id = job.id
            field name "Name" default job.name
    form "Add" -> add:
        field name "Name"
"#;

fn dated_jobs() -> String {
    JOBS.replace("done: Bool }", "done: Bool, since: Date, on: DateTime? }")
        .replace("done: false)\n\n", "done: false, since: today())\n\n")
        .replace("done: true)", "done: true, on: now())")
        .replace("{job.done}\"", "{job.done} {job.since}\"")
        .replace("    metric", "    fact \"Day\" \"{today()}\"\n    metric")
}

#[test]
fn compare_takes_a_version_that_begins_or_stops_to_ask_for_the_day() {
    let dir = tempfile::tempdir().unwrap();
    let plain = write(dir.path(), "plain", JOBS);
    let more = JOBS.replace(
        "jobs.count(done: false)",
        "jobs.count(done: false) + day(today()) - day(today())",
    );
    let dated = write(dir.path(), "dated", &more);
    for (from, to) in [(&plain, &dated), (&dated, &plain)] {
        let file = from.with_extension("sqlite");
        let mut desk = Desk::new(&file, from, "2026-03-01T09:00:00");
        desk.does("Add", json!({"name":"Sweep"}));
        desk.does("Finish", json!({}));
        drop(desk);
        let args = [
            "--app",
            text(to),
            "compare",
            "--from",
            text(&file),
            "--values",
        ];
        let (same, report) = frag_at("2026-12-01", &args);
        assert!(same, "{report}");
    }
}

#[test]
fn an_upgrade_can_bring_a_clock_and_a_revert_takes_it_away() {
    let dir = tempfile::tempdir().unwrap();
    let old = write(dir.path(), "old", JOBS);
    let new = write(dir.path(), "new", &dated_jobs());
    let file = dir.path().join("jobs.sqlite");
    let mut desk = Desk::new(&file, &old, "2026-03-01T09:00:00");
    for name in ["Sweep", "Paint", "Mow"] {
        desk.does("Add", json!({"name":name}));
    }
    desk.does("Drop/Mow", json!({}));
    desk.does("Rename Paint", json!({"name":"Paint the door"}));
    assert!(desk.view().get("now").is_none());
    drop(desk);

    let args = [
        "--app",
        text(&new),
        "upgrade",
        text(&file),
        "--fill",
        "jobs.since=\"2026-01-01\"",
        "--fill",
        "jobs.on=null",
    ];
    let report = approve_at("2026-03-02T23:30", "2026-03-02T23:50", &args);
    assert_eq!(report["applied"], true, "{report}");
    let mut desk = Desk::again(&file, "2026-03-03T07:00:00");
    let page = says(&desk.view());
    assert_eq!(
        page[..3],
        ["Day: 2026-03-03", "Open: 2", "1 Sweep false 2026-01-01"]
    );
    // Nobody reviewed the draft on the new code.
    assert_eq!(desk.review("Ben", "approve", 5).status, 409);
    desk.does("Finish/Sweep", json!({}));
    desk.does("Add", json!({"name":"Weed"}));
    let page = says(&desk.view());
    assert_eq!(
        page[2..],
        [
            "1 Sweep true 2026-01-01",
            "2 Paint false 2026-01-01",
            "4 Weed false 2026-03-03"
        ]
    );
    let proof = desk.verify();
    for at in 0..=8 {
        let reply = desk.ask("Ana", Role::Reviewer, &json!({"op":"view","at":at}));
        assert_eq!(reply.status, 200, "{at}: {}", reply.body);
    }
    drop(desk);
    let (ok, report) = frag_at("2029-01-01", &["--app", text(&file), "verify-session"]);
    assert!(ok, "{report}");
    assert_eq!(report["digest"], proof["digest"]);

    let args = [
        "revert",
        text(&file),
        "--drop",
        "jobs.since",
        "--drop",
        "jobs.on",
    ];
    let report = approve_at("2026-03-04", "2026-03-04T18:00", &args);
    assert_eq!(report["applied"], true, "{report}");
    let mut desk = Desk::again(&file, "2026-03-05T07:00:00");
    let view = desk.view();
    assert!(view.get("now").is_none(), "{view}");
    assert_eq!(
        says(&view)[1..],
        ["1 Sweep true", "2 Paint false", "4 Weed false"]
    );
    desk.does("Drop/Weed", json!({}));
    desk.does("Add", json!({"name":"Rake"}));
    assert_eq!(says(&desk.view())[3], "5 Rake false");
    desk.verify();
    drop(desk);
    let (ok, report) = frag_at("2029-01-01", &["--app", text(&file), "verify-session"]);
    assert!(ok, "{report}");
}

/// Look at what a change would do at one moment, and agree to it at another.
fn approve_at(first: &str, then: &str, args: &[&str]) -> Value {
    let (_, preview) = frag_at(first, args);
    let code = preview["approve"]
        .as_str()
        .unwrap_or_else(|| panic!("{preview}"));
    let (_, report) = frag_at(then, &[args, &["--approve", &code[..12]]].concat());
    report
}

/// Whoever saves the same amount each day divides by no days on the last one.
const SAVINGS: &str = r#"app Savings

table goals { id: Int, name: Text, due: Date, cents: Int, daily: Int }

pub(web) spark add(name: Text, due: Date, cents: Int):
    needs goals.write
    goals.insert(name: name, due: due, cents: cents, daily: 0)

pub(web) spark plan(id: Int):
    needs goals.write
    let goal = goals.get(id)
    goals.update(id, daily: goal.cents / (goal.due - today()))

pub(web) spark drop(id: Int):
    needs goals.write
    goals.delete(id)

pub(web) spark lucky():
    needs goals.write
    goals.insert(name: "Lucky", due: today() + random(1, 30), cents: random(1, 100), daily: 0)

drill "Two goals":
    today 2026-03-01
    human add("Bike", 2026-03-11, 1000)
    human plan(1)
    expect "A day" == 100
    expect "Day" == "2026-03-01"
    human lucky()
    now 2026-03-11T23:59
    expect "Day" == "2026-03-11"
    human drop(2)
    expect "Goals" == 1

page "Savings":
    needs goals.read
    fact "Day" "{today()}"
    metric "Goals" goals.count()
    metric "A day" goals.sum(daily)
    for goal in goals by due:
        text "{goal.name} {goal.due} {goal.daily}"
        button "Plan" detail goal.name -> plan(goal.id)
        button "Drop" detail goal.name -> drop(goal.id)
    button "Feeling lucky" -> lucky()
    form "Add" -> add:
        field name "Name"
        field due "Due" default today() + 30
        field cents "Amount" decimals 2
"#;

fn careful() -> String {
    SAVINGS.replace("(goal.due - today())", "max(1, goal.due - today())")
}

/// A tent that is due today, with a plan that failed.
fn saved(dir: &Path) -> PathBuf {
    let file = dir.join("savings.sqlite");
    let mut desk = Desk::new(
        &file,
        &write(dir, "savings", SAVINGS),
        "2026-03-01T09:00:00",
    );
    desk.does(
        "Add",
        json!({"name":"Bike","due":"2026-03-11","cents":1000}),
    );
    desk.does(
        "Add",
        json!({"name":"Tent","due":"2026-03-05","cents":4000}),
    );
    desk.does("Plan/Bike", json!({}));
    desk.does("Feeling lucky", json!({}));
    desk.now = "2026-03-05T21:30:00".into();
    desk.refuses("Plan/Tent", json!({}), "Division by zero");
    desk.does("Drop/Lucky", json!({}));
    desk.does("Feeling lucky", json!({}));
    file
}

#[test]
fn a_drill_records_the_same_session_on_any_day() {
    let dir = tempfile::tempdir().unwrap();
    let app = write(dir.path(), "savings", SAVINGS);
    let record = |now: &str, name: &str| {
        let out = dir.path().join(name);
        let args = [
            "--app",
            text(&app),
            "record",
            "Two goals",
            "--out",
            text(&out),
        ];
        let (ok, report) = frag_at(now, &args);
        assert!(ok, "{report}");
        let (ok, proof) = frag_at("2040-01-01", &["--app", text(&out), "verify-session"]);
        assert!(ok, "{proof}");
        assert_eq!(report["journal"], proof);
        (out, proof)
    };
    let (out, first) = record("2026-03-01", "a.sqlite");
    let (_, second) = record("2031-12-31T23:59", "b.sqlite");
    assert_eq!(first, second);
    let mut desk = Desk::again(&out, "2026-03-12T00:00:00");
    let old = desk
        .ask("Ana", Role::Reviewer, &json!({"op":"view","at":3}))
        .body;
    assert_eq!(says(&old)[0], "Day: 2026-03-01");
}

#[test]
fn a_report_fails_again_on_another_day() {
    let dir = tempfile::tempdir().unwrap();
    let file = saved(dir.path());
    let report = dir.path().join("report.json");
    let args = ["report", text(&file), "1", "--out", text(&report)];
    let (ok, made) = frag_at("2030-01-01", &args);
    assert!(ok && made["runs"] == true, "{made}");
    let kept = fs::read_to_string(&report).unwrap();
    assert!(
        kept.contains("2026-03-05T21:30:00") && !kept.contains("Tent"),
        "{kept}"
    );

    let again = |source: &str| {
        let app = write(dir.path(), "tried", source);
        let args = ["--app", text(&app), "reproduce", text(&report)];
        frag_at("2030-01-01", &args)
    };
    let (ok, same) = again(SAVINGS);
    assert!(!ok, "{same}");
    assert_eq!(same["reports"][0]["now"]["result"], "fails", "{same}");
    let (ok, fixed) = again(&careful());
    assert!(ok, "{fixed}");
    assert_eq!(fixed["reports"][0]["now"]["result"], "works", "{fixed}");

    // Somebody can send any file.
    for (from, to) in [
        ("21:30:00", "21:30"),
        ("2026-03-05T", "2026-03-32T"),
        ("2026-03-05T21:30:00", ""),
    ] {
        fs::write(&report, kept.replace(from, to)).unwrap();
        let (ok, refused) = again(SAVINGS);
        assert!(
            !ok && refused["reports"][0]["problem"].is_string(),
            "{refused}"
        );
    }
}

#[test]
fn a_hunt_says_which_day_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let file = saved(dir.path());
    let old = dir.path().join("savings.shr");
    let new = write(dir.path(), "new", &careful());
    let hunt = |app: &Path, from: &Path| {
        let args = ["--app", text(app), "hunt", text(from), "--tries", "3000"];
        let (_, report) = frag(&args);
        let (_, again) = frag(&args);
        assert_eq!(
            (&report["case"], &report["mistakes"]),
            (&again["case"], &again["mistakes"])
        );
        report
    };
    let report = hunt(&new, &file);
    assert_eq!(report["now"], "2026-03-05T21:30:00", "{report}");
    assert_eq!(
        report["case"]["steps"][0]["args"],
        json!({"id":2}),
        "{report}"
    );
    assert_eq!(report["case"]["old"]["reason"], "Division by zero");
    let report = hunt(&old, &file);
    assert_eq!(
        report["mistakes"][0]["error"], "Division by zero",
        "{report}"
    );

    // Without a session it is the day of a drill, so a drill can show it.
    let report = hunt(&new, &old);
    assert_eq!(report["now"], "2026-01-01T09:00:00");
    let drill = report["case"]["drill"].as_str().unwrap();
    let fixed = careful().replace("page \"Savings\"", &format!("{drill}\npage \"Savings\""));
    let fixed = write(dir.path(), "fixed", &fixed);
    let (ok, report) = frag_at("2030-01-01", &["--app", text(&fixed), "check", "--json"]);
    assert!(ok, "{report}");
    let broken = SAVINGS.replace("page \"Savings\"", &format!("{drill}\npage \"Savings\""));
    let broken = write(dir.path(), "broken", &broken);
    assert!(!frag_at("2030-01-01", &["--app", text(&broken), "check", "--json"]).0);
}

#[test]
fn a_hunt_can_look_on_another_day() {
    let dir = tempfile::tempdir().unwrap();
    let file = saved(dir.path());
    let old = dir.path().join("savings.shr");
    let new = write(dir.path(), "new", &careful());
    let hunt = |now: &str, app: &Path, from: &Path| {
        let args = ["--app", text(app), "hunt", text(from), "--tries", "3000"];
        frag_at(now, &args)
    };
    // The bike is due on the 11th, and that only fails on that day.
    let (_, report) = hunt("2026-03-11T08:15", &old, &file);
    assert_eq!(report["now"], "2026-03-11T08:15:00");
    let fails = |report: &Value| report["mistakes"].to_string().contains(r#""id":1"#);
    assert!(fails(&report), "{report}");
    assert!(!fails(&hunt("2026-03-05", &old, &file).1));

    // The drill begins on the same day.
    for (now, line) in [
        ("2026-12-22", "\n    today 2026-12-22\n"),
        ("2026-12-22T20:10", "\n    now 2026-12-22T20:10\n"),
        ("2026-12-22T20:10:31", "\n    now 2026-12-22T20:10:31\n"),
    ] {
        let (_, report) = hunt(now, &new, &old);
        let drill = report["case"]["drill"].as_str().unwrap();
        assert!(drill.contains(line), "{drill}");
        for (name, source, passes) in [
            ("fixed", careful(), true),
            ("broken", SAVINGS.into(), false),
        ] {
            let source = source.replace("page \"Savings\"", &format!("{drill}\npage \"Savings\""));
            let app = write(dir.path(), name, &source);
            assert_eq!(frag(&["check", text(&app), "--json"]).0, passes, "{drill}");
        }
    }
    let (ok, report) = hunt("soon", &new, &old);
    assert!(!ok && report["error"].to_string().contains("SHRAPNEL_NOW"));
}

#[test]
fn a_release_tries_each_decision_at_its_own_moment() {
    let dir = tempfile::tempdir().unwrap();
    let file = saved(dir.path());
    let same = write(
        dir.path(),
        "same",
        &SAVINGS.replace("\"Feeling lucky\"", "\"Try my luck\""),
    );
    let new = write(dir.path(), "new", &careful());
    let (ok, report) = frag_at("2030-01-01", &["--app", text(&new), "upgrade", text(&file)]);
    assert!(ok, "{report}");
    assert_eq!(report["decisions_checked"], 6, "{report}");
    let found = report["differences"].as_array().unwrap();
    assert_eq!(found.len(), 1, "{report}");
    assert_eq!(found[0]["reason"], "Division by zero");
    let (ok, report) = frag_at("2030-01-01", &["--app", text(&new), "rollout", text(&file)]);
    assert!(!ok && report["held"] == 1, "{report}");

    let report = approve_at(
        "2030-01-01",
        "2030-01-01T23:59",
        &["--app", text(&same), "rollout", text(&file)],
    );
    assert_eq!(report["moved"], 1, "{report}");
    let mut desk = Desk::again(&file, "2030-02-01T00:00:00");
    assert!(desk.view()["metrics"]["Goals"] == 3);
    desk.does("Try my luck", json!({}));
    desk.verify();
    drop(desk);

    // Agreeing after midnight is agreeing to something else.
    let args = ["--app", text(&new), "upgrade", text(&file)];
    let late = approve_at("2030-02-01T23:59", "2030-02-02T00:00", &args);
    let reason = late["error"].as_str().unwrap_or_default();
    assert!(reason.contains("the day changed"), "{late}");
    let report = approve_at("2030-02-02T00:00", "2030-02-02T23:59", &args);
    assert_eq!(report["applied"], true, "{report}");
}

#[test]
fn a_browser_says_how_far_it_is_from_utc() {
    let dir = tempfile::tempdir().unwrap();
    let app = write(dir.path(), "care", CARE);
    let file = dir.path().join("care.sqlite");
    let host = Host::start(&app, &file, None).unwrap();
    let now = |headers: &str| {
        let (status, view) = host.post(headers, &json!({"op":"view"}));
        assert_eq!(status, 200, "{headers}: {view}");
        let now = view["now"].as_str().unwrap().to_owned();
        assert!(says(&view)[0].contains(&now[..10]), "{now}: {view}");
        now
    };
    // Kiritimati and Baker Island are never on the same day.
    let (east, west) = (
        now("x-shrapnel-offset: 840\r\n"),
        now("x-shrapnel-offset: -720\r\n"),
    );
    assert!(east[..10] > west[..10], "{east} {west}");
    let here = now("");
    for lost in [
        "841",
        "-841",
        "9223372036854775807",
        "-9223372036854775808",
        "99999999999999999999",
        "",
        "east",
        "1.5",
        "+ 60",
        "60 minutes",
        "\u{e9}",
    ] {
        let same = now(&format!("x-shrapnel-offset: {lost}\r\n"));
        assert!(
            same >= here && same[..10] <= *now("x-shrapnel-offset: 840\r\n"),
            "{lost}: {same}"
        );
    }

    // The decision keeps the day of whoever made it.
    let body = json!({"op":"change","room":"main","at":0,"id":"one",
        "action":{"kind":"choose","choice":1,"fields":{"name":"Fern","due":"2020-01-01"}}});
    assert_eq!(host.post("x-shrapnel-offset: 840\r\n", &body).0, 200);
    let body = json!({"op":"change","room":"main","at":1,"id":"two",
        "action":{"kind":"choose","choice":1,"fields":{}}});
    assert_eq!(host.post("x-shrapnel-offset: -720\r\n", &body).0, 200);
    let (_, old) = host.post("", &json!({"op":"view","at":1}));
    assert!(old["now"].as_str().unwrap()[..10] >= east[..10]);
    let (_, last) = host.post("x-shrapnel-offset: -720\r\n", &json!({"op":"view"}));
    assert!(last["now"].as_str().unwrap()[..10] >= west[..10]);
    let (status, proof) = host.post("", &json!({"op":"verify"}));
    assert_eq!((status, &proof["events"]), (200, &json!(2)));
    drop(host);
    assert_eq!(Database::verify(&file).unwrap(), proof);
}

#[test]
fn a_moment_that_is_none_stops_the_command() {
    let dir = tempfile::tempdir().unwrap();
    let app = write(dir.path(), "savings", SAVINGS);
    let jobs = write(dir.path(), "jobs", &JOBS.replace("draft", "spark"));
    for wrong in [
        "",
        "soon",
        "2026-02-30",
        "2026-13-01",
        "2026-12-24T24:00",
        "2026-12-24T09",
        "2026-12-24T09:00:60",
        "2026-12-24 09:00",
        "2026-12-24T09:00Z",
        "é026-12-24",
        "0000-01-01",
    ] {
        let reason = "Write SHRAPNEL_NOW as 2026-12-24T09:00";
        let (ok, report) = frag_at(wrong, &["--app", text(&app), "play"]);
        assert!(!ok && report["error"] == reason, "{wrong}: {report}");
        let said = Host::start(&app, &dir.path().join("a.sqlite"), Some(wrong));
        let said = said.err().unwrap_or_else(|| panic!("{wrong}: it serves"));
        assert!(said.contains(reason), "{wrong}: {said}");
    }
    for right in ["2026-12-24", "2026-12-24T09:00", "2026-12-24T09:00:00"] {
        let (ok, frame) = frag_at(right, &["--app", text(&app), "play"]);
        assert!(ok, "{frame}");
        assert_eq!(frame["run"]["clock"]["now"], "2026-12-24T09:00:00");
    }
    // Who never asks for the time is not asked for one either.
    assert!(frag_at("soon", &["--app", text(&jobs), "play"]).0);
}

const NIGHTS: &str = r#"app Nights

table notes { id: Int, at: DateTime, day: Date, n: Int, text: Text }
struct Reply { text: Text, until: Date? }

signal Desk.ask(question: Text) -> Reply
wire Desk.ask = model "Answer."

pub(cli, agent) fuse collect(note: Text):
    needs notes.write, Desk.ask
    first <- Desk.ask("{note} at {now()}")
    let id = notes.insert(at: now(), day: today(), n: random(1, 1000000), text: first.text)
    second <- Desk.ask("Again at {now()} with {random(1, 1000000)}")
    if first.until != none:
        notes.delete(id)
    notes.insert(at: now(), day: today() + 1, n: random(1, 1000000), text: second.text)

pub(cli) spark tidy():
    needs notes.write
    for note in notes where note.day < today():
        notes.delete(note.id)
"#;

/// All of a run happens when it began, however long somebody takes to answer.
#[test]
fn a_workflow_ends_on_the_night_it_began() {
    let dir = tempfile::tempdir().unwrap();
    let app = write(dir.path(), "nights", NIGHTS);
    let file = dir.path().join("nights.sqlite");
    let at = |file: &Path, now: &str, args: &[&str]| {
        let all = [&["--app", text(&app), "--db", text(file)], args].concat();
        let (ok, value) = frag_at(now, &all);
        assert!(ok, "{args:?}: {value}");
        value
    };
    let asked = |run: &Value| run["wait"]["args"]["question"].as_str().unwrap().to_owned();
    let run = at(
        &file,
        "2026-12-31T23:59",
        &["call", "collect", r#"{"note":"Hi"}"#],
    );
    assert_eq!(asked(&run), "Hi at 2026-12-31 23:59");
    let one = r#"{"text":"one","until":"2027-01-05"}"#;
    let run = at(
        &file,
        "2027-01-01T00:01",
        &["resume", "1", "--step", "1", one],
    );
    let question = asked(&run);
    assert!(
        question.starts_with("Again at 2026-12-31 23:59 with "),
        "{question}"
    );
    // Each wrong kind of date is refused, and the run still waits.
    for wrong in [
        r#"{"text":"two"}"#,
        r#"{"text":"two","until":"tomorrow"}"#,
        r#"{"text":"two","until":"2027-02-29"}"#,
        r#"{"text":"two","until":20270101}"#,
        r#"{"text":"two","until":"2027-01-01T00:00:00"}"#,
    ] {
        let all = [
            "--app",
            text(&app),
            "--db",
            text(&file),
            "resume",
            "1",
            "--step",
            "2",
            wrong,
        ];
        assert!(!frag_at("2027-01-02", &all).0, "{wrong}");
    }

    // Take the waiting run to another computer, where it is another year.
    let saved = dir.path().join("run.json");
    at(
        &file,
        "2027-01-01T00:02",
        &["save-run", "1", "--out", text(&saved)],
    );
    let copy = dir.path().join("copy.sqlite");
    let (ok, report) = frag_at(
        "2031-01-01",
        &["recover", text(&saved), "--out", text(&copy), "--json"],
    );
    assert!(ok, "{report}");
    assert_eq!(asked(&report), question);
    assert!(
        report["runtime"]["requires"]
            .to_string()
            .contains("clock/v1")
    );
    let two = r#"{"text":"two","until":null}"#;
    let states = [(&file, "2027-01-02"), (&copy, "2031-01-02")].map(|(file, now)| {
        let done = at(file, now, &["resume", "1", "--step", "2", two]);
        assert_eq!(done["status"], "completed", "{done}");
        at(file, "2040-01-01", &["replay", "1"]);
        at(file, "2040-01-01", &["state"])["state"]["notes"].clone()
    });
    assert_eq!(states[0], states[1]);
    let row = &states[0]["2"]["fields"];
    assert_eq!(
        (&row["at"], &row["day"]),
        (&json!("2026-12-31T23:59:00"), &json!("2027-01-01")),
        "{}",
        states[0]
    );

    // Another answer on a branch still asks on the same night.
    let fork = at(
        &file,
        "2028-01-01",
        &["fork-run", "1", "other", "--after", "0"],
    );
    assert_eq!(asked(&fork), "Hi at 2026-12-31 23:59");
    at(&file, "2027-01-01", &["call", "tidy"]);
    let state = at(&file, "2027-01-01", &["state"]);
    assert!(!state["state"]["notes"]["2"].is_null(), "{state}");
    at(&file, "2027-01-02", &["call", "tidy"]);
    assert!(at(&file, "2027-01-02", &["state"])["state"]["notes"]["2"].is_null());
}

#[test]
fn a_saved_run_shows_the_moment_it_was_played_at() {
    let dir = tempfile::tempdir().unwrap();
    let app = write(
        dir.path(),
        "savings",
        &SAVINGS.replace("pub(web)", "pub(web, cli)"),
    );
    let saved = dir.path().join("run.json");
    let add = r#"2={"name":"Bike","due":"2026-03-11","cents":1000}"#;
    let play =
        |now: &str, args: &[&str]| frag_at(now, &[&["--app", text(&app), "play"], args].concat());
    let (ok, frame) = play("2026-03-01", &[add, "1", "3", "--save", text(&saved)]);
    assert!(ok, "{frame}");
    let (ok, later) = play("2031-01-01", &["--from", text(&saved)]);
    assert!(ok, "{later}");
    assert_eq!(says(&later), says(&frame));
    assert_eq!(says(&later)[0], "Day: 2026-03-01");
    assert_eq!(later["metrics"]["A day"], 100);
    let (_, rolled) = play("2031-01-01", &["--from", text(&saved), "5", "7"]);
    let (_, again) = play("2032-01-01", &["--from", text(&saved), "5", "7"]);
    let (_, longer) = play("2032-01-01", &["--from", text(&saved), "5"]);
    assert_eq!(rolled["elements"], again["elements"]);
    assert!(rolled["elements"] != longer["elements"]);

    let run: Value = serde_json::from_slice(&fs::read(&saved).unwrap()).unwrap();
    for (clock, reason) in [
        (json!({"now":"2026-03-01"}), "2026-12-24T09:00:00"),
        (json!({"now":"2026-03-01T09:00:00","seed":-1}), ""),
        (json!({"now":"2026-03-01T09:00:00","seed":1.5}), ""),
        (json!({"now":1}), ""),
        (json!("2026-03-01T09:00:00"), ""),
    ] {
        let mut wrong = run.clone();
        wrong["clock"] = clock.clone();
        fs::write(&saved, wrong.to_string()).unwrap();
        let (ok, report) = play("2031-01-01", &["--from", text(&saved)]);
        let error = report["error"].as_str().unwrap_or_default();
        assert!(
            !ok && !error.is_empty() && error.contains(reason),
            "{clock}: {report}"
        );
    }
    // The largest seed there is doesn't stop the next roll.
    let mut last = run;
    last["clock"]["seed"] = json!(u64::MAX);
    fs::write(&saved, last.to_string()).unwrap();
    let (ok, report) = play("2031-01-01", &["--from", text(&saved), "5"]);
    assert!(ok, "{report}");
}

const SHIFTS: &str = r#"app Shifts

table shifts { id: Int, at: DateTime, noted: DateTime }

pub(web) spark start(at: DateTime):
    needs shifts.write
    shifts.insert(at: at, noted: now())

pub(web) spark begin(at: DateTime):
    needs shifts.write
    shifts.insert(at: at, noted: now())

page "Shifts":
    needs shifts.read
    text "{format(now(), "HH:mm:ss")}"
    for shift in shifts:
        text "{shift.id}: {shift.at}, {format(shift.noted, "HH:mm:ss")}, {now() - shift.noted}"
    button "Start" -> start(now())
    button "Start at {format(now(), "HH:mm")}" -> begin(now())
"#;

/// A page goes by the minute, so what it shows is right until it is made again.
/// A button that passes the moment along is still there when somebody gets
/// around to pressing it, unless it said which moment.
#[test]
fn a_button_can_pass_the_moment_along() {
    let dir = tempfile::tempdir().unwrap();
    let app = write(dir.path(), "shifts", SHIFTS);
    let file = dir.path().join("shifts.sqlite");
    let mut desk = Desk::new(&file, &app, "2026-07-31T14:21:05");
    let body = desk.offer("Start", json!({}));
    let named = desk.offer("Start at 14:21", json!({}));
    let view = desk.view();
    assert_eq!(
        (&view["now"], &view["lasts"]),
        (&json!("2026-07-31T14:21:05"), &json!(55))
    );
    assert_eq!(says(&view), ["14:21:00"]);
    desk.now = "2026-07-31T14:22:30".into();
    let late = desk.ask("Ana", Role::Reviewer, &named);
    assert_eq!(
        (late.status, &late.body["code"]),
        (409, &json!("stale_checkpoint"))
    );
    let reply = desk.ask("Ana", Role::Reviewer, &body);
    assert_eq!(reply.status, 200, "{}", reply.body);
    for (now, minutes) in [
        ("14:22:30", 0),
        ("14:23:59", 0),
        ("14:24:00", 1),
        ("14:24:59", 1),
    ] {
        desk.now = format!("2026-07-31T{now}");
        let line = format!("1: 2026-07-31 14:22, 14:22:30, {minutes}");
        assert_eq!(
            says(&desk.view()),
            [format!("{}:00", &now[..5]), line],
            "{now}"
        );
    }
    // The first clients named a choice with its time in it. It stays in what
    // they decided, so it still has to be the same one when that is repeated.
    for (now, status) in [("14:24", 200), ("14:25", 409)] {
        let decision = format!(r#"{{"action":"start","args":{{"at":"2026-07-31T{now}:00"}}}}"#);
        let name = sha2::Sha256::digest(decision.as_bytes());
        let name: String = name.iter().map(|b| format!("{b:02x}")).collect();
        let mut first = desk.offer("Start", json!({}));
        first["offer"] = json!(name);
        let reply = desk.ask("Ana", Role::Reviewer, &first);
        assert_eq!(reply.status, status, "{}", reply.body);
    }
    let proof = desk.verify();
    drop(desk);
    assert_eq!(Database::verify(&file).unwrap(), proof);
}

/// An agent sees the page of its own moment, and its draft waits with it.
#[test]
fn an_agent_drafts_on_one_day_what_is_approved_on_another() {
    let dir = tempfile::tempdir().unwrap();
    let (file, mut desk) = garden(dir.path());
    let mut ask = |now: &str, body: Value| {
        desk.now = now.into();
        desk.ask("Robin", Role::Agent, &body)
    };
    let page = ask("2026-03-02T09:00:00", json!({"op":"observe"})).body;
    assert_eq!(page["now"], "2026-03-02T09:00:00", "{page}");
    let skip = &page["choices"][0];
    assert_eq!(
        (&skip["label"], &skip["mode"]),
        (&json!("Skip Fern"), &json!("propose"))
    );
    assert_eq!(skip["fields"][0]["default"], "2026-03-05");
    let draft = |op: &str, until: &str| json!({"op":op,"at":2,"choice":skip["number"],"fields":{"until":until}});
    let late = ask("2026-03-04T09:00:00", draft("preview", "2026-03-04"));
    assert_eq!(
        (late.status, &late.body["error"]),
        (422, &json!("That day is over."))
    );
    let tried = ask("2026-03-03T09:00:00", draft("preview", "2026-03-04"));
    assert_eq!(tried.status, 200, "{}", tried.body);
    let reply = ask("2026-03-03T09:00:00", draft("propose", "2026-03-04"));
    assert_eq!(reply.status, 200, "{}", reply.body);

    desk.now = "2026-04-01T10:00:00".into();
    let reply = desk.review("Ana", "approve", 3);
    assert_eq!(reply.status, 200, "{}", reply.body);
    let lines = says(&desk.view());
    assert!(
        lines.contains(&"Fern had water on Tue 9:00".into()),
        "{lines:?}"
    );
    let proof = desk.verify();
    drop(desk);
    assert_eq!(Database::verify(&file).unwrap(), proof);
}

/// On a page the moment has no seconds, and in an action it has. A door that
/// opens in the middle of a minute is open before the page says so.
#[test]
fn a_drill_can_begin_in_the_middle_of_a_minute() {
    let dir = tempfile::tempdir().unwrap();
    let door = |rule: &str| {
        let source = format!(
            "app Door\n\ntable tries {{ id: Int, until: DateTime }}\n\npub(web) spark close():\n    needs tries.write\n    tries.insert(until: now() + 1)\n\npub(web) spark enter():\n    needs tries.write\n    for one in tries:\n        require one.until <= now() else \"Closed.\"\n        tries.delete(one.id)\n\npage \"Door\":\n    button \"Close\" -> close()\n    button \"Enter\" -> enter()\n    for one in tries:\n        if {rule}:\n            text \"Closed until {{format(one.until, \"H:mm:ss\")}}\"\n\ndrill \"Open to the second\":\n    now 2026-03-02T10:01:13\n    human close()\n    expect \"Closed until 10:02:13\"\n    now 2026-03-02T10:02:12\n    human enter()\n    expect blocked \"Closed.\"\n    now 2026-03-02T10:02:13\n    expect not \"Closed until\"\n    human enter()\n"
        );
        frag(&[
            "--app",
            text(&write(dir.path(), "door", &source)),
            "check",
            "--json",
        ])
    };
    let (ok, said) = door("one.until > now()");
    let why = "The page says \"Closed until 10:02:13\"";
    assert!(
        !ok && said["error"].as_str().unwrap().contains(why),
        "{said}"
    );
    let (ok, said) = door("one.until - now() > 0");
    assert!(ok, "{said}");
}
