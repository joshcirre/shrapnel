//! A session goes on for as long as people use it. A host keeps the latest
//! steps in memory and finds the rest in the file.
use serde_json::{Value, json};
use shrapnel::{
    language::compile,
    room::{
        Actor, Image, Journal, Reply, Request, Role, parse_request, storage::Database,
        upgrade::Plan,
    },
};
use std::{path::Path, time::Instant};

const COUNTER: &str = r#"app Counter

table counts { id: Int, n: Int }

pub(web) spark add(id: Int, by: Int):
    needs counts.write
    require by > 0 else "Add one or more"
    let c = counts.get(id)
    counts.update(id, n: c.n + by)

page "Counter":
    needs counts.read
    metric "Total" counts.sum(n)
    form "Add" -> add { field id "Counter" field by "How many" }
"#;
const SEED: &str = r#"{"counts":[{"id":1,"n":0}]}"#;

fn image(source: &str) -> Image {
    Image {
        source: source.into(),
        seed: SEED.into(),
        grants: compile(source).unwrap().grants(),
        tenant: None,
        drill_seed: None,
    }
}
fn open(path: &Path) -> Database {
    Database::open(
        path,
        Database::read_image(path).unwrap_or_else(|_| image(COUNTER)),
    )
    .unwrap()
}
fn lead() -> Actor {
    Actor {
        id: "Lead".into(),
        role: Role::Reviewer,
    }
}
fn send(db: &mut Database, body: Value, expected: u16) -> Value {
    let input = parse_request(&serde_json::to_vec(&body).unwrap()).unwrap();
    let Reply { status, body } = db.dispatch(&lead(), input).unwrap();
    assert_eq!(status, expected, "{body}");
    body
}
fn turn(room: &str, at: usize, by: i64) -> Value {
    json!({"op":"change","room":room,"at":at,"id":format!("{room}-{at}"),"action":
        {"kind":"choose","choice":"add","fields":{"id":1,"by":by}}})
}
fn add(db: &mut Database, room: &str, from: usize, through: usize) {
    for at in from..through {
        let reply = send(db, turn(room, at, 1), 200);
        assert_eq!(reply["revision"], at + 1);
    }
}
fn total(db: &mut Database, room: &str, at: Option<usize>) -> Value {
    let view = send(db, json!({"op":"view","room":room,"at":at}), 200);
    view["metrics"]["Total"].clone()
}
/// What an earlier version would have saved after the first 1,000 decisions.
fn saved_before(path: &Path, change: impl Fn(&mut serde_json::Map<String, Value>)) {
    use sha2::{Digest, Sha256};
    let edit = rusqlite::Connection::open(path).unwrap();
    let query = "SELECT after,data FROM standings";
    let (after, data): (usize, Vec<u8>) = edit
        .query_row(query, [], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap();
    assert_eq!(after, 1000);
    let text = miniz_oxide::inflate::decompress_to_vec(&data).unwrap();
    let mut saved: Value = serde_json::from_slice(&text).unwrap();
    change(saved["rooms"]["main"].as_object_mut().unwrap());
    let data = miniz_oxide::deflate::compress_to_vec(saved.to_string().as_bytes(), 6);
    let hash = Sha256::digest(&data);
    let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    edit.execute("UPDATE standings SET data=?1,hash=?2", (data, hash))
        .unwrap();
}
fn sql(path: &Path, query: &str) -> i64 {
    let db = rusqlite::Connection::open(path).unwrap();
    db.query_row(query, [], |row| row.get(0)).unwrap()
}

#[test]
fn a_session_goes_past_what_a_host_holds() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.sqlite");
    let mut db = open(&path);
    add(&mut db, "main", 0, 1500);
    // An attempt, and a copy made from far back.
    send(&mut db, turn("main", 1500, 0), 422);
    let fork = json!({"op":"change","room":"main","at":40,"id":"copy","action":{"kind":"fork","name":"copy"}});
    send(&mut db, fork.clone(), 200);
    add(&mut db, "main", 1500, 4600);
    add(&mut db, "copy", 41, 1301);
    // Another host was open all along, and needs steps it never had.
    let mut other = open(&path);
    let far = |room: &str, at: usize, name: &str| json!({"op":"change","room":room,"at":at,"id":name,"action":{"kind":"fork","name":name}});
    send(&mut db, far("copy", 20, "early"), 200);
    send(&mut db, far("main", 3000, "late"), 200);
    assert_eq!(total(&mut other, "early", None), 20);
    assert_eq!(total(&mut other, "late", None), 3000);
    assert_eq!(total(&mut other, "late", Some(700)), 700);
    for db in [&mut db, &mut other] {
        assert_eq!(total(db, "main", None), 4600);
        assert_eq!(total(db, "copy", None), 1300);
        // Any earlier step, in any order, in a room or the one it came from.
        for at in [4599, 0, 3, 999, 1000, 1001, 2750, 4100, 1] {
            assert_eq!(total(db, "main", Some(at)), at);
        }
        for at in [39, 40, 41, 42, 0, 1300, 700] {
            // Making the copy was its step 41.
            assert_eq!(total(db, "copy", Some(at)), at - usize::from(at > 40));
        }
        send(db, json!({"op":"view","at":4601}), 404);
        // A reply that was lost can be asked for again, however old it is.
        let again = send(db, turn("main", 2, 1), 200);
        assert_eq!(
            (&again["reused"], &again["revision"]),
            (&json!(true), &json!(3)),
            "{again}"
        );
        assert_eq!(send(db, fork.clone(), 200)["reused"], true);
        // But its ID cannot be used for something else.
        send(db, turn("main", 2, 7), 409);
    }
    assert_eq!(sql(&path, "SELECT COUNT(*) FROM turns"), 4600 + 1260 + 3);
    let report = Database::verify(&path).unwrap();
    assert_eq!(report["events"], 5863, "{report}");

    // The saved standings are only a faster way to the same place.
    assert!(sql(&path, "SELECT COUNT(*) FROM standings") >= 3);
    let edit = rusqlite::Connection::open(&path).unwrap();
    edit.execute(
        "UPDATE standings SET data=zeroblob(90) WHERE after>3000",
        [],
    )
    .unwrap();
    assert_eq!(total(&mut open(&path), "main", Some(4400)), 4400);
    edit.execute("DELETE FROM standings", []).unwrap();
    let mut db = open(&path);
    assert_eq!(total(&mut db, "copy", Some(700)), 699);
    assert_eq!(Database::verify(&path).unwrap(), report);
}

#[test]
fn a_full_check_reads_what_opening_skips() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.sqlite");
    let mut db = open(&path);
    add(&mut db, "main", 0, 10);
    send(&mut db, turn("main", 10, 0), 422);
    add(&mut db, "main", 10, 2100);
    drop(db);
    Database::verify(&path).unwrap();
    let edit = rusqlite::Connection::open(&path).unwrap();
    let edited = |set: &str, back: &str| {
        assert_eq!(edit.execute(set, []).unwrap(), 1);
        assert_eq!(total(&mut open(&path), "main", None), 2100);
        let error = format!("{:#}", Database::verify(&path).unwrap_err());
        assert_eq!(edit.execute(back, []).unwrap(), 1);
        Database::verify(&path).unwrap();
        error
    };
    let by = |from, to| {
        format!("UPDATE turns SET event=replace(event,'\"by\":{from}','\"by\":{to}') WHERE seq=5")
    };
    let error = edited(&by(1, 2), &by(2, 1));
    assert!(error.contains("Replay diverged"), "{error}");
    let error = edited(
        "UPDATE refusals SET refusal=replace(refusal,'\"by\":0','\"by\":3')",
        "UPDATE refusals SET refusal=replace(refusal,'\"by\":3','\"by\":0')",
    );
    assert!(error.contains("Refused attempt 1"), "{error}");
}

#[test]
fn a_copy_to_take_along_has_everything_and_ends_where_the_app_does() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.sqlite");
    let mut db = open(&path);
    // Nobody has done anything yet.
    Database::whole(&path).unwrap();
    add(&mut db, "main", 0, 1200);
    drop(db);
    Database::whole(&path).unwrap();
    let copies = std::cell::Cell::new(0);
    let wrong = |edit: &str| {
        copies.set(copies.get() + 1);
        let copy = dir.path().join(format!("{}.sqlite", copies.get()));
        Database::copy(&path, &copy).unwrap();
        let db = rusqlite::Connection::open(&copy).unwrap();
        // The lookup would notice some of these on its own.
        db.execute_batch("DROP INDEX turns_request").unwrap();
        db.execute_batch(edit).unwrap();
        drop(db);
        let found = Database::whole(&copy).err();
        assert!(Database::verify(&copy).is_err(), "{edit}");
        found.map(|error| format!("{error:#}")).unwrap_or_default()
    };
    let swap = |seq: usize, from: &str, to: &str| {
        format!("UPDATE turns SET event=replace(event,'{from}','{to}') WHERE seq={seq}")
    };
    let lost = "Session journal is incomplete.";
    for (edit, says) in [
        // A decision from long ago is gone, or somebody can't read it.
        ("DELETE FROM turns WHERE seq=5".into(), lost),
        (
            "UPDATE turns SET event='{' WHERE seq=5".into(),
            "Invalid session event 5",
        ),
        (
            swap(5, "\"seq\":5", "\"seq\":6"),
            "Event sequence mismatch at 5",
        ),
        (swap(5, "main-4", "main-3"), lost),
        // The latest ones are made again, so they have to come out the same.
        (
            swap(1190, "\"by\":1", "\"by\":2"),
            "Replay diverged at event 1190",
        ),
        ("DELETE FROM turns WHERE seq=1200".into(), lost),
        ("UPDATE session SET head=1199".into(), "length mismatch"),
        (
            "DELETE FROM turns WHERE seq>1190; UPDATE session SET head=1190".into(),
            lost,
        ),
    ] {
        let found = wrong(&edit);
        assert!(found.contains(says), "{edit}: {found}");
    }
    // That an old one says something else now takes the whole check to see.
    assert_eq!(wrong(&swap(5, "\"by\":1", "\"by\":2")), "");
    // A page of the file that the disk lost.
    let torn = dir.path().join("torn.sqlite");
    let mut bytes = std::fs::read(&path).unwrap();
    let place = bytes.windows(9).position(|at| at == b"\"main-600").unwrap();
    bytes[place & !4095..][..4096].fill(7);
    std::fs::write(&torn, bytes).unwrap();
    assert!(Database::whole(&torn).is_err());

    // An estimate of its size is close to what it is.
    let pack = |text: &[u8]| miniz_oxide::deflate::compress_to_vec(text, 6).len();
    let edit = rusqlite::Connection::open(&path).unwrap();
    for left in ["after>0", "after<0"] {
        edit.execute(&format!("DELETE FROM standings WHERE NOT {left}"), [])
            .unwrap();
        let copy = dir
            .path()
            .join(format!("{}.sqlite", left.len() + copies.get()));
        edit.execute("DROP INDEX IF EXISTS turns_request", [])
            .unwrap();
        Database::copy(&path, &copy).unwrap();
        let real = pack(&std::fs::read(&copy).unwrap());
        let guess = Database::packed(&path, pack).unwrap();
        assert!(
            guess < real * 3 / 2 && real < guess * 3 / 2,
            "{guess} for {real}"
        );
        copies.set(copies.get() + 1);
    }
}

#[test]
fn a_new_version_keeps_a_long_history() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.sqlite");
    let mut db = open(&path);
    add(&mut db, "main", 0, 2300);
    drop(db);
    for (from, by) in [(2300, "c.n + by + 1"), (4700, "c.n + by")] {
        let next = || image(&COUNTER.replace("c.n + by", by));
        let preview = Database::upgrade(&path, next(), Plan::default(), "Maya", None).unwrap();
        let code = preview["approve"].as_str();
        Database::upgrade(&path, next(), Plan::default(), "Maya", code).unwrap();
        add(&mut open(&path), "main", from + 1, from + 2400);
    }
    let mut db = open(&path);
    // Two for each of 2,399 turns under the second version.
    for (at, n) in [
        (5, 5),
        (2300, 2300),
        (2301, 2300),
        (2302, 2302),
        (4700, 7098),
        (4701, 7098),
        (7100, 9497),
    ] {
        assert_eq!(total(&mut db, "main", Some(at)), n, "step {at}");
    }
    assert_eq!(Database::verify(&path).unwrap()["events"], 7098);
}

#[test]
fn power_lost_in_the_middle_of_a_write_undoes_only_that_write() {
    let dir = tempfile::tempdir().unwrap();
    let (live, cut) = (
        dir.path().join("live.sqlite"),
        dir.path().join("cut.sqlite"),
    );
    let mut db = open(&live);
    add(&mut db, "main", 0, 3);
    drop(db);
    let before = Database::verify(&live).unwrap();
    // Force an unfinished write out to the file, and keep both files as they are.
    let writer = rusqlite::Connection::open(&live).unwrap();
    writer
        .execute_batch(
            "PRAGMA cache_size=1; BEGIN IMMEDIATE; UPDATE turns SET event='{}';
             CREATE TABLE junk(x);
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<200)
             INSERT INTO junk SELECT randomblob(4000) FROM n;",
        )
        .unwrap();
    let journal = |path: &Path| path.with_extension("sqlite-journal");
    std::fs::copy(&live, &cut).unwrap();
    std::fs::copy(journal(&live), journal(&cut)).unwrap();
    assert_ne!(std::fs::read(&cut).unwrap().len(), 0);
    drop(writer);
    assert_eq!(Database::verify(&cut).unwrap(), before);
    assert!(!journal(&cut).exists());
    let mut db = open(&cut);
    add(&mut db, "main", 3, 5);
}

/// An app with a button that does not work before its second version.
fn wiping(works: bool) -> Image {
    let n = if works { "0" } else { "1 / (c.n - c.n)" };
    let wipe = format!(
        "\npub(web) spark wipe(id: Int):\n    needs counts.write\n    \
         let c = counts.get(id)\n    counts.update(id, n: {n})\n\npage "
    );
    let button = "    for c in counts:\n        button \"Wipe\" -> wipe(c.id)\n";
    image(&(COUNTER.replace("\npage ", &wipe) + button))
}

#[test]
fn what_failed_is_offered_until_they_made_fifty_decisions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.sqlite");
    let mut db = Database::open(&path, wiping(false)).unwrap();
    let wipe = |at: usize, id: &str| {
        json!({"op":"change","room":"main","at":at,"id":id,"action":
            {"kind":"choose","choice":"wipe","fields":{}}})
    };
    let number = |db: &mut Database| {
        let view = send(db, json!({"op":"view"}), 200);
        let choices = view["choices"].as_array().unwrap();
        let found = choices.iter().find(|choice| choice["label"] == "Wipe");
        found.unwrap()["number"].clone()
    };
    let press = |db: &mut Database, at: usize, id: &str, expected: u16| {
        let mut body = wipe(at, id);
        body["action"]["choice"] = number(db);
        send(db, body, expected)
    };
    let offers = |db: &mut Database| {
        let view = send(db, json!({"op":"view"}), 200);
        let found = view["unfinished"].as_array().cloned().unwrap_or_default();
        found
            .iter()
            .map(|item| item["label"].clone())
            .collect::<Vec<_>>()
    };
    let add = |db: &mut Database, from: usize, through: usize| {
        for at in from..through {
            let mut body = turn("main", at, 1);
            body["action"]["choice"] = json!(1);
            send(db, body, 200);
        }
    };
    add(&mut db, 0, 990);
    let failed = press(&mut db, 990, "first", 422);
    assert_eq!(failed["code"], "app_fault", "{failed}");
    assert!(db.kept());
    send(&mut db, json!({"op":"view"}), 200);
    assert!(!db.kept());
    // The session has this one already.
    press(&mut db, 990, "once-more", 422);
    assert!(db.kept());
    let report = |name: &str| {
        let report = json!(Database::report(&path, 1, false).unwrap());
        assert_eq!(report["before"].as_array().unwrap().len(), 10, "{name}");
        report
    };
    let fresh = report("at once");
    // A standing is saved in between, so the step it failed on is gone.
    add(&mut db, 990, 1020);
    drop(db);
    assert_eq!(report("later"), fresh);
    drop(Database::open(&path, wiping(false)).unwrap());
    assert_eq!(Database::attempts(&path).unwrap()[0]["label"], "Wipe");
    let tries = Database::attempts(&path).unwrap();
    // As an earlier version wrote it.
    let edit = rusqlite::Connection::open(&path).unwrap();
    let blank = "UPDATE refusals SET refusal=
        json_set(json_remove(refusal,'$.label'),'$.code','invalid_choice')";
    assert_eq!(edit.execute(blank, []).unwrap(), 1);
    drop(edit);
    assert_eq!(Database::attempts(&path).unwrap(), tries);
    let mut db = Database::open(&path, wiping(false)).unwrap();
    // A step after it can come from a standing that was saved since.
    for at in [1005, 990] {
        let then = send(&mut db, json!({"op":"view","at":at}), 200);
        let shown = &then["refused"][0];
        assert_eq!(
            (&shown["label"], &shown["fault"]),
            (&json!("Wipe"), &json!(true)),
            "{at}"
        );
    }
    // What a rule stops later doesn't push it out.
    for by in 0..12 {
        let mut body = turn("main", 1020, -by);
        body["action"]["choice"] = json!(1);
        send(&mut db, body, 422);
    }
    drop(db);
    let code = Database::upgrade(&path, wiping(true), Plan::default(), "Maya", None).unwrap();
    let code = code["approve"].as_str();
    Database::upgrade(&path, wiping(true), Plan::default(), "Maya", code).unwrap();
    let open = || Database::open(&path, wiping(true)).unwrap();
    // The first thing somebody asks for can be an earlier step.
    send(&mut open(), json!({"op":"view","at":3}), 200);
    let mut db = open();
    assert_eq!(offers(&mut db), ["Wipe"]);
    // Looking at other steps in between makes no difference.
    send(&mut db, json!({"op":"view","at":3}), 200);
    assert_eq!(offers(&mut db), ["Wipe"]);
    // They made thirty of them before the update.
    add(&mut db, 1021, 1041);
    let mut other = open();
    assert_eq!(offers(&mut other), ["Wipe"]);
    // The file still has it as an earlier version wrote it, and the program
    // that failed is long gone.
    assert_eq!(Database::attempts(&path).unwrap()[0], tries[0]);
    // A lookup that the disk damaged doesn't hide it.
    let size = sql(&path, "PRAGMA page_size") as usize;
    let find = "SELECT rootpage FROM sqlite_schema WHERE name='turns_request'";
    let root = sql(&path, find) as usize;
    let torn = dir.path().join("torn.sqlite");
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[(root - 1) * size..root * size].fill(0);
    std::fs::write(&torn, bytes).unwrap();
    let mut found = Database::open(&torn, wiping(true)).unwrap();
    assert_eq!(offers(&mut found), ["Wipe"]);
    press(&mut db, 1041, "again", 200);
    for db in [&mut db, &mut other, &mut open()] {
        assert!(offers(db).is_empty());
    }
    // One more, and it is too long ago to do without doing it.
    add(&mut found, 1041, 1042);
    drop(found);
    let mut again = Database::open(&torn, wiping(true)).unwrap();
    assert!(offers(&mut again).is_empty());
}

#[test]
fn a_session_that_opens_from_a_standing_still_says_which_row_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.sqlite");
    let source = COUNTER.replace(
        "form \"Add\" -> add { field id \"Counter\" field by \"How many\" }",
        "button \"One more\" detail \"Now {counts.sum(n)}\" -> add(1, 1)",
    );
    let mut db = Database::open(&path, image(&source)).unwrap();
    for at in 0..2005 {
        let body = json!({"op":"change","room":"main","at":at,"id":format!("{at}"),
            "action":{"kind":"choose","choice":1}});
        send(&mut db, body, 200);
    }
    drop(db);
    let edit = rusqlite::Connection::open(&path).unwrap();
    assert!(sql(&path, "SELECT COUNT(*) FROM standings") > 0);
    for from_the_first in [false, true] {
        if from_the_first {
            edit.execute("DELETE FROM standings", []).unwrap();
        }
        let mut db = Database::reopen(&path).unwrap();
        let view = send(&mut db, json!({"op":"view"}), 200);
        let history = view["history"].as_array().unwrap();
        assert_eq!(history.len(), 20);
        for line in history {
            let before = line["at"].as_u64().unwrap() - 1;
            assert_eq!(line["detail"], format!("Now {before}"), "{line}");
        }
    }
}

/// A page doesn't wait for words that take long to find. On a computer with a
/// lot to do they can be there only when somebody opens the app again.
fn in_the_end<T: PartialEq + std::fmt::Debug>(expected: &T, look: impl Fn() -> T) {
    let found = (0..40).map(|_| look()).find(|found| found == expected);
    assert_eq!(found.unwrap_or_else(look), *expected);
}

/// An earlier version saved where a session stood without what stood with the
/// buttons, and nothing kept that for an attempt that a rule turned away.
#[test]
fn old_steps_and_attempts_say_which_row_it_was_too() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.sqlite");
    let source = COUNTER.replace(
        "form \"Add\" -> add { field id \"Counter\" field by \"How many\" }",
        "button \"One more\" detail \"Now {counts.sum(n)}\" -> add(1, 1)
    button \"One less\" detail \"Then {counts.sum(n) - 1}\" -> add(1, 0 - 1)",
    );
    let press = |db: &mut Database, at: usize, choice: u8, expected: u16| {
        let body = json!({"op":"change","room":"main","at":at,"id":format!("{at}-{choice}"),
            "action":{"kind":"choose","choice":choice}});
        send(db, body, expected);
    };
    let mut db = Database::open(&path, image(&source)).unwrap();
    for at in 0..1030 {
        if [3, 990, 1025].contains(&at) {
            press(&mut db, at, 2, 422);
        }
        press(&mut db, at, 1, 200);
    }
    // How many steps don't say it, and what each attempt says.
    let told = |db: &mut Database, at: Option<usize>| {
        let view = send(db, json!({"op":"view","at":at}), 200);
        let steps = view["history"].as_array().unwrap().iter();
        let silent = steps.filter(|line| {
            let before = line["at"].as_u64().unwrap() - 1;
            line["detail"] != format!("Now {before}")
        });
        let refused = view["refused"].as_array().cloned().unwrap_or_default();
        let shown = refused.iter().map(|item| {
            assert_eq!(item["label"], "One less");
            item["detail"].as_str().unwrap_or_default().to_owned()
        });
        (silent.count(), shown.collect::<Vec<_>>())
    };
    let expected = [
        (None, "Then 1024"),
        (Some(1005), "Then 989"),
        (Some(1000), "Then 989"),
        (Some(12), "Then 2"),
    ]
    .map(|(at, refused)| (at, (0, vec![refused.to_owned()])));
    let brief = send(&mut db, json!({"op":"view","brief":true}), 200);
    let db = std::cell::RefCell::new(db);
    for (at, all) in &expected {
        in_the_end(all, || told(&mut db.borrow_mut(), *at));
    }
    // The short version for an agent stays short.
    assert_eq!(brief["refused"][0].get("detail"), None);
    drop(db);

    saved_before(&path, |room| {
        assert_eq!(room.remove("notes").unwrap().as_array().unwrap().len(), 20);
        room.remove("untold").unwrap();
    });

    for (at, all) in &expected {
        in_the_end(all, || told(&mut Database::reopen(&path).unwrap(), *at));
    }
}

/// An earlier version didn't say what was filled in either.
#[test]
fn old_steps_say_what_was_filled_in_too() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.sqlite");
    add(&mut open(&path), "main", 0, 1010);
    let told = || {
        let view = send(&mut open(&path), json!({"op":"view"}), 200);
        let lines = view["history"].as_array().unwrap().iter();
        assert_eq!(view["undo"]["filled"], "Counter: 1 · How many: 1");
        lines
            .filter(|line| line["filled"] == "Counter: 1 · How many: 1")
            .count()
    };
    in_the_end(&20, told);
    saved_before(&path, |room| {
        assert_eq!(room.remove("filled"), Some(json!(true)));
        for note in room["notes"].as_array_mut().unwrap() {
            assert!(note.as_object_mut().unwrap().remove("filled").is_some());
        }
    });
    in_the_end(&20, told);
}

#[test]
fn a_damaged_standing_keeps_nobody_out() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.sqlite");
    let mut db = open(&path);
    add(&mut db, "main", 0, 2010);
    drop(db);
    let whole = Database::verify(&path).unwrap();
    for damage in [
        "SET data='nope' WHERE after=2000",
        "SET steps=x'00'",
        "SET hash=x'00', steps='{'",
        "SET after='later'",
    ] {
        let cut = dir.path().join("cut.sqlite");
        std::fs::copy(&path, &cut).unwrap();
        let edit = rusqlite::Connection::open(&cut).unwrap();
        // A column that takes only numbers refuses one of these.
        let _ = edit.execute(&format!("UPDATE standings {damage}"), []);
        drop(edit);
        let mut db = open(&cut);
        assert_eq!(total(&mut db, "main", Some(1500)), 1500, "{damage}");
        add(&mut db, "main", 2010, 2012);
    }
    // A part of the disk that came back empty.
    let page = sql(&path, "PRAGMA page_size") as usize;
    let root = sql(
        &path,
        "SELECT rootpage FROM sqlite_schema WHERE name='standings'",
    ) as usize;
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[(root - 1) * page..root * page].fill(0);
    std::fs::write(&path, bytes).unwrap();
    let mut db = open(&path);
    assert_eq!(total(&mut db, "main", Some(1500)), 1500);
    add(&mut db, "main", 2010, 2012);
    assert_ne!(Database::verify(&path).unwrap(), whole);
}

/// What the disk lost here can be worked out again.
#[test]
fn a_copy_has_every_decision_without_the_standings_and_the_lookup() {
    let dir = tempfile::tempdir().unwrap();
    let (path, copy) = (dir.path().join("long.sqlite"), dir.path().join("copy"));
    let mut db = open(&path);
    add(&mut db, "main", 0, 1200);
    drop(db);
    let proof = Database::verify(&path).unwrap();
    let size = sql(&path, "PRAGMA page_size") as usize;
    let bytes = std::fs::read(&path).unwrap();
    for lost in ["standings", "turns_request"] {
        let find = format!("SELECT rootpage FROM sqlite_schema WHERE name='{lost}'");
        let root = sql(&path, &find) as usize;
        let mut torn = bytes.clone();
        torn[(root - 1) * size..root * size].fill(0);
        std::fs::write(&path, torn).unwrap();
        Database::rescue(&path, &copy).unwrap();
        Database::whole(&copy).unwrap();
        assert_eq!(Database::verify(&copy).unwrap(), proof, "{lost}");
        assert_eq!(total(&mut open(&copy), "main", None), 1200);
        std::fs::remove_file(&copy).unwrap();
        std::fs::write(&path, &bytes).unwrap();
    }
    // A decision that isn't even text anymore comes along, and doesn't pass.
    let edit = rusqlite::Connection::open(&path).unwrap();
    let torn = "UPDATE turns SET event=CAST(x'7bff' AS TEXT) WHERE seq=5";
    edit.execute_batch(&format!("DROP INDEX turns_request; {torn}"))
        .unwrap();
    Database::rescue(&path, &copy).unwrap();
    assert!(Database::whole(&copy).is_err());
}

#[test]
fn a_damaged_lookup_stops_nobody() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.sqlite");
    let mut db = open(&path);
    add(&mut db, "main", 0, 2010);
    drop(db);
    let size = sql(&path, "PRAGMA page_size") as usize;
    let find = "SELECT rootpage FROM sqlite_schema WHERE name='turns_request'";
    let root = sql(&path, find) as usize;
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[(root - 1) * size..root * size].fill(0);
    let both = [turn("main", 2010, 1), turn("main", 2, 1)];
    // Whether the first one adds something or asks for a lost reply.
    for (first, second) in [(0, 1), (1, 0)] {
        std::fs::write(&path, &bytes).unwrap();
        let mut db = open(&path);
        for n in [first, second] {
            assert_eq!(send(&mut db, both[n].clone(), 200)["reused"], n == 1);
        }
        add(&mut db, "main", 2011, 2020);
        assert_eq!(sql(&path, &find.replace("rootpage", "COUNT(*)")), 1);
        assert_eq!(Database::verify(&path).unwrap()["events"], 2020);
        drop(db);
        assert_eq!(total(&mut open(&path), "main", None), 2020);
    }
}

/// Pages of the lookup and of the decisions lie next to each other.
#[test]
fn a_damaged_lookup_next_to_damaged_decisions_stops_nobody() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.sqlite");
    let mut db = open(&path);
    add(&mut db, "main", 0, 2010);
    drop(db);
    let size = sql(&path, "PRAGMA page_size") as usize;
    let find = "SELECT rootpage FROM sqlite_schema WHERE name='turns_request'";
    let root = sql(&path, find) as usize;
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[(root - 1) * size..root * size].fill(0);
    let text = b"main-1500\"";
    let old = bytes.windows(text.len()).position(|part| part == text);
    let old = old.unwrap() / size;
    bytes[old * size..(old + 1) * size].fill(0);
    std::fs::write(&path, &bytes).unwrap();
    let mut db = open(&path);
    let mut other = open(&path);
    add(&mut db, "main", 2010, 2015);
    add(&mut other, "main", 2015, 2020);
    let copy = json!({"op":"change","room":"main","at":2012,"id":"copy","action":{"kind":"fork","name":"copy"}});
    for (db, reused) in [(&mut db, false), (&mut other, true)] {
        assert_eq!(send(db, copy.clone(), 200)["reused"], reused);
        // Found before the damage, and in what came since.
        assert_eq!(send(db, turn("main", 2, 1), 200)["reused"], true);
        assert_eq!(send(db, turn("main", 2012, 1), 200)["reused"], true);
        send(db, turn("main", 2, 7), 409);
    }
    // A repeat that can't be found is not a new decision.
    let input = parse_request(&serde_json::to_vec(&turn("main", 1500, 1)).unwrap()).unwrap();
    assert!(db.dispatch(&lead(), input).is_err());
    add(&mut db, "main", 2020, 3100);
    assert!(sql(&path, "SELECT MAX(after) FROM standings") >= 3000);
    assert_eq!(total(&mut open(&path), "main", None), 3100);
}

#[test]
fn a_download_is_refused_when_nothing_could_open_it() {
    let dir = tempfile::tempdir().unwrap();
    let note = r#"app Notes
table notes { id: Int, text: Text }
pub(web) spark write(id: Int, text: Text):
    needs notes.write
    notes.update(id, text: text)
page "Notes":
    needs notes.read
    form "Write" -> write { field id "Note" field text "Text" }
"#;
    let image = Image {
        source: note.into(),
        seed: r#"{"notes":[{"id":1,"text":""}]}"#.into(),
        grants: compile(note).unwrap().grants(),
        ..image(COUNTER)
    };
    let app = image.compile().unwrap();
    let path = dir.path().join("wide.sqlite");
    let mut db = Database::open(&path, image).unwrap();
    let write = |db: &mut Database, from: usize, through: usize| {
        for at in from..through {
            let text = format!("{at} {}", "wide ".repeat(2800));
            let body = json!({"op":"change","room":"main","at":at,"id":format!("{at}"),"action":
                {"kind":"choose","choice":"write","fields":{"id":1,"text":text}}});
            send(db, body, 200);
        }
    };
    let digest = |path: &Path| -> String {
        let db = rusqlite::Connection::open(path).unwrap();
        let last = "SELECT digest FROM session";
        db.query_row(last, [], |row| row.get(0)).unwrap()
    };
    let ask = |db: &mut Database, after: usize, through: usize, expected: u16| {
        let body = json!({"op":"recording","after":after,"through":through,
            "digest":digest(&path)});
        download(db, body, expected)
    };
    // The session takes twice the room, as it holds what each decision did.
    write(&mut db, 0, 580);
    assert!(sql(&path, "SELECT SUM(length(event)) FROM turns") > 15 << 20);
    let mut whole = ask(&mut db, 0, 580, 200);
    while whole["steps"].as_array().unwrap().len() < 580 {
        let after = whole["steps"].as_array().unwrap().len();
        let mut part = ask(&mut db, after, 580, 200);
        let steps = part["steps"].as_array_mut().unwrap();
        whole["steps"].as_array_mut().unwrap().append(steps);
    }
    let whole = serde_json::to_vec(&whole).unwrap();
    assert!(whole.len() > 8_200_000, "{}", whole.len());
    Journal::from_recording(&app, &whole, None).unwrap();
    write(&mut db, 580, 600);
    assert_eq!(ask(&mut db, 0, 600, 409)["code"], "recording_long");
}

#[test]
fn a_download_reads_what_it_gives_and_only_for_who_may_have_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.sqlite");
    let mut db = open(&path);
    add(&mut db, "main", 0, 2010);
    let digest = send(&mut db, json!({"op":"verify"}), 200)["digest"].clone();
    let body =
        |after: usize| json!({"op":"recording","after":after,"through":2010,"digest":digest});
    // Nobody can read this one, so whoever tries hears of it.
    let query = "UPDATE turns SET event=json_set(event,'$.seq','gone') WHERE seq=100";
    let other = rusqlite::Connection::open(&path).unwrap();
    other.execute(query, []).unwrap();
    assert_eq!(send(&mut db, body(0), 403)["code"], "export_disabled");
    let first = download(&mut db, body(100), 200);
    assert_eq!(first["steps"].as_array().unwrap().len(), 128);
    // Long ones fill a part sooner, and then the rest can wait.
    let long = "UPDATE turns SET event=json_set(event,'$.request.id',?1) WHERE seq<4";
    other.execute(long, ["x".repeat(100_000)]).unwrap();
    let part = download(&mut db, body(0), 200);
    assert_eq!(part["steps"].as_array().unwrap().len(), 1);
}

/// As somebody whom the host lets take a copy.
fn download(db: &mut Database, body: Value, expected: u16) -> Value {
    let mut input = parse_request(&serde_json::to_vec(&body).unwrap()).unwrap();
    if let Request::Recording { authorized, .. } = &mut input {
        *authorized = true;
    }
    let Reply { status, body } = db.dispatch(&lead(), input).unwrap();
    assert_eq!(status, expected, "{body}");
    body
}

#[test]
fn a_long_session_can_be_downloaded_as_far_as_one_opens() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.sqlite");
    let mut db = open(&path);
    add(&mut db, "main", 0, 2500);
    let digest = send(&mut db, json!({"op":"verify"}), 200)["digest"].clone();
    let mut again = open(&path);
    for db in [&mut db, &mut again] {
        let (mut after, mut steps) = (0, vec![]);
        while after < 2500 {
            let body =
                json!({"op":"recording","after":after,"through":2500,"digest":digest.clone()});
            let part = download(db, body, 200);
            steps.extend(part["steps"].as_array().unwrap().clone());
            after = steps.last().unwrap()["seq"].as_u64().unwrap();
        }
        let found: Vec<_> = steps
            .iter()
            .map(|step| step["seq"].as_u64().unwrap())
            .collect();
        assert_eq!(found, (1..=2500).collect::<Vec<u64>>());
        let wrong = json!({"op":"recording","after":0,"through":2499,"digest":digest.clone()});
        assert_eq!(download(db, wrong, 409)["code"], "recording_mismatch");
    }
    assert_eq!(Database::export(&path).unwrap().1.len(), 2500);
    add(&mut db, "main", 2500, 4100);
    let digest = Database::verify(&path).unwrap()["digest"].clone();
    let body = json!({"op":"recording","after":0,"through":4100,"digest":digest});
    assert_eq!(download(&mut db, body, 409)["code"], "recording_long");
    let error = Database::export(&path).err().unwrap().to_string();
    assert!(error.contains("4100 decisions"), "{error}");
}

#[test]
fn slow_decisions_are_not_repeated_at_each_start() {
    let each = "for a in counts:\n        for b in counts:\n            for c in counts:";
    let work = format!("    var work = 0\n    {each}\n                work += a.n\n");
    let source = COUNTER.replacen("    let c =", &(work + "    let c ="), 1);
    let rows: Vec<Value> = (1..=30).map(|id| json!({"id":id,"n":0})).collect();
    let mut image = image(&source);
    image.seed = json!({ "counts": rows }).to_string();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.sqlite");
    let mut db = Database::open(&path, image).unwrap();
    // As many as take this computer a while. The rows of a session with only a
    // few decisions would take more space than those do, so nothing saves them.
    let (began, mut many) = (Instant::now(), 0);
    while many < 12 || began.elapsed().as_millis() < 1500 {
        send(&mut db, turn("main", many, 2), 200);
        many += 1;
    }
    let digest = Database::verify(&path).unwrap()["digest"].clone();
    let start = || {
        let before = Instant::now();
        let mut db = open(&path);
        let took = before.elapsed();
        assert_eq!(total(&mut db, "main", None), many * 2);
        let tables = "SELECT COUNT(*) FROM sqlite_schema WHERE name='standings'";
        assert_eq!(sql(&path, tables), 1, "{took:?}");
        let saved = "SELECT MAX(after) FROM standings";
        assert_eq!(sql(&path, saved), many as i64, "{took:?}");
        took
    };
    let (slow, quick) = (start(), start());
    assert!(quick * 3 < slow, "{slow:?}, then {quick:?}");
    assert_eq!(total(&mut open(&path), "main", Some(1)), 2);
    assert_eq!(Database::verify(&path).unwrap()["digest"], digest);

    // Quick decisions don't need it.
    let path = dir.path().join("quick.sqlite");
    add(&mut open(&path), "main", 0, 12);
    open(&path);
    let tables = "SELECT COUNT(*) FROM sqlite_schema WHERE name='standings'";
    assert_eq!(sql(&path, tables), 0);
}

#[test]
fn saved_standings_take_no_more_space_than_the_decisions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.sqlite");
    let rows: Vec<Value> = (1..=2000)
        .map(|id| json!({"id":id,"n":id * 7919}))
        .collect();
    let mut many = image(COUNTER);
    many.seed = json!({ "counts": rows }).to_string();
    let mut db = Database::open(&path, many.clone()).unwrap();
    for n in 0..120 {
        let name = format!("copy{n}");
        let fork = json!({"op":"change","room":"main","at":0,"id":name,"action":{"kind":"fork","name":name}});
        send(&mut db, fork, 200);
    }
    add(&mut db, "copy7", 1, 951);
    // Written out, 121 rooms of 2,000 rows take more than that.
    let tables = "SELECT COUNT(*) FROM sqlite_schema WHERE name='standings'";
    assert_eq!(sql(&path, tables), 0);
    let mut db = Database::open(&path, many).unwrap();
    assert_eq!(
        send(&mut db, json!({"op":"view","room":"copy7","at":400}), 200)["at"],
        400
    );
}

#[test]
fn a_session_can_be_checked_while_people_use_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.sqlite");
    let mut db = open(&path);
    add(&mut db, "main", 0, 600);
    let check = db.check().unwrap();
    let (done, wait) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let reply = check.run().unwrap();
        done.send(()).unwrap();
        reply
    });
    let mut at = 600;
    while wait.try_recv().is_err() {
        add(&mut db, "main", at, at + 1);
        at += 1;
    }
    let events = worker.join().unwrap().body["events"].as_u64().unwrap() as usize;
    assert!((600..=at).contains(&events), "{events} of {at}");
    assert_eq!(Database::versions(&path).unwrap().len(), 1);
}

#[test]
fn the_step_before_an_undo_comes_back_from_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.sqlite");
    let undo = |at: usize, to: usize| json!({"op":"change","room":"main","at":at,"id":format!("undo-{at}"),"action":{"kind":"undo","to":to}});
    let mut db = open(&path);
    add(&mut db, "main", 0, 1000);
    drop(db);
    assert_eq!(sql(&path, "SELECT MAX(after) FROM standings"), 1000);

    // Whoever opens it now holds one step, and goes back to the one before.
    let mut db = open(&path);
    let mut other = open(&path);
    let view = send(&mut db, json!({"op":"view"}), 200);
    assert_eq!(view["undo"]["to"], 999, "{view}");
    send(&mut db, undo(1000, 999), 200);
    assert_eq!(total(&mut db, "main", None), 999);
    // The saved standing is older than the undo, so the next one who opens it
    // needs that step too. So does who was here all along.
    for db in [&mut other, &mut open(&path)] {
        assert_eq!(total(db, "main", None), 999);
        assert_eq!(total(db, "main", Some(1000)), 1000);
        assert_eq!(send(db, undo(1000, 999), 200)["reused"], true);
    }
    send(&mut db, undo(1001, 1000), 200);
    assert_eq!(total(&mut db, "main", None), 1000);

    // Far behind, in the middle of what a host lets go of.
    add(&mut db, "main", 1002, 2500);
    send(&mut db, undo(2500, 2499), 200);
    add(&mut db, "main", 2501, 5200);
    assert_eq!(total(&mut db, "main", None), 5200 - 4);
    for db in [&mut db, &mut open(&path)] {
        assert_eq!(total(db, "main", Some(2501)), 2497);
        assert_eq!(send(db, undo(2500, 2499), 200)["reused"], true);
        let fork = json!({"op":"change","room":"main","at":2500,"id":"fork","action":{"kind":"fork","name":"fork"}});
        send(db, fork, 200);
        assert_eq!(total(db, "fork", None), 2498);
    }
    // All the way back, with hosts that come and go, and forward again.
    let mut walk = |way: &str, from: usize, presses: usize| {
        for at in from..from + presses {
            if at % 30 == 0 {
                db = open(&path);
            }
            let to = send(&mut db, json!({"op":"view"}), 200)[way]["to"]
                .as_u64()
                .unwrap();
            send(&mut db, undo(at, to as usize), 200);
        }
        let view = send(&mut db, json!({"op":"view"}), 200);
        (view[way].clone(), view["metrics"]["Total"].clone())
    };
    assert_eq!(walk("undo", 5200, 100), (Value::Null, json!(5096)));
    assert_eq!(walk("redo", 5300, 100), (Value::Null, json!(5196)));
    let edit = rusqlite::Connection::open(&path).unwrap();
    edit.execute("DELETE FROM standings", []).unwrap();
    assert_eq!(total(&mut open(&path), "main", None), 5196);
    assert_eq!(Database::verify(&path).unwrap()["events"], 5401);
}

/// What an earlier version saved doesn't say what can be taken back. Then it
/// starts with the decisions after that, and a check from the first step agrees.
#[test]
fn an_older_standing_knows_nothing_to_undo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.sqlite");
    let mut db = open(&path);
    add(&mut db, "main", 0, 1000);
    drop(db);
    saved_before(&path, |room| {
        let last = room["last"].as_object_mut().unwrap();
        let way = last.remove("way").unwrap();
        assert_eq!(way["done"].as_array().unwrap().len(), 100);
    });
    let mut db = open(&path);
    let ways = |db: &mut Database| {
        let view = send(db, json!({"op":"view"}), 200);
        ["undo", "redo"].map(|way| view[way]["to"].as_u64())
    };
    let go = |db: &mut Database, at: usize, to: usize, expected: u16| {
        let action = json!({"kind":"undo","to":to});
        let id = format!("go-{at}-{to}");
        let body = json!({"op":"change","room":"main","at":at,"id":id,"action":action});
        send(db, body, expected);
    };
    assert_eq!(ways(&mut db), [None, None]);
    go(&mut db, 1000, 999, 409);
    add(&mut db, "main", 1000, 1002);
    assert_eq!(ways(&mut db), [Some(1001), None]);
    go(&mut db, 1002, 1001, 200);
    go(&mut db, 1003, 1000, 200);
    assert_eq!(ways(&mut db), [None, Some(1001)]);
    go(&mut db, 1004, 999, 409);
    go(&mut db, 1004, 1001, 200);
    assert_eq!(total(&mut db, "main", None), 1001);
    drop(db);
    assert_eq!(Database::verify(&path).unwrap()["events"], 1005);
}
