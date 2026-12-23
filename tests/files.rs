//! A form that takes a file. What is in it is longer than anything people type,
//! so it has room of its own, and nobody has to read it in a history.
mod support;

use serde_json::{Value, json};
use shrapnel::{
    language::compile,
    room::{
        Access, Actor, Role,
        report::Report,
        storage::{Database, Moved},
        upgrade::Plan,
    },
};
use std::{
    fs,
    path::{Path, PathBuf},
};
use support::{Desk, frag, image, pair, text};

const NOW: &str = "2026-12-20T09:00:00";
const FORM: &str = "Add the payments";
const FILE: &str = " file csv, txt";

fn source() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pages/bank.shr");
    fs::read_to_string(path).unwrap()
}

/// The app with the file field, and the same one where people type it.
fn apps(dir: &Path) -> (PathBuf, PathBuf) {
    let typed = source().replace(FILE, "").replace("file txt ", "");
    pair(dir, &source(), &typed, "{}")
}

/// A bank's file of about so many bytes, with a line for each payment.
fn payments(size: usize) -> String {
    let about = "NL00BANK0123456789;Müller & Zonen;".repeat(5);
    let line = format!("2026-12-01;{about}\"Thank you\";12.50\n");
    line.repeat(size / line.len())
}

#[test]
fn a_file_field_says_which_files_it_takes() {
    let app = source();
    let program = compile(&app).unwrap();
    let inputs: Vec<_> = program.files.iter().map(String::as_str).collect();
    assert_eq!(inputs, ["add_file.content", "add_letter.text"]);
    // Nothing else about a program changes because this can be said.
    let typed = compile(&app.replace(FILE, "").replace("file txt ", "")).unwrap();
    assert!(typed.files.is_empty());
    assert!(!serde_json::to_string(&typed).unwrap().contains("\"file\""));

    let spreadsheet = "Write `file csv`, and ask people to save it as CSV first.";
    let ending =
        "Write how the name of the file ends, without a dot or quotes, as in `file csv, txt`";
    for (field, place, message) in [
        ("file .csv", ".", ending),
        ("file \"csv\"", "\"csv\"", ending),
        ("file CSV", "CSV", ending),
        ("file csv, csv", "csv", "Repeated csv"),
        ("file csv, optional", "optional", ending),
        ("file csv,\n        field who \"From\"", "field", ending),
        ("file csv file txt", "file", "Repeated file"),
        ("file xlsx", "xlsx", spreadsheet),
        ("file csv, numbers", "numbers", spreadsheet),
        ("file csv, xlsm", "xlsm", spreadsheet),
        ("file pdf", "pdf", "There is no text in a pdf file"),
        (
            "file csv default \"a\"",
            "default",
            "so it has no `default`",
        ),
        ("default \"a\" file csv", "file", "so it has no `default`"),
        (
            "file csv decimals 2",
            "decimals",
            "Only an Int has `decimals`",
        ),
        (
            "file csv from payments",
            "from",
            "A row is picked by its ID",
        ),
        (
            "upload csv",
            "upload",
            "`decimals`, `lines`, `from`, `suggest` or `file`",
        ),
    ] {
        let error = compile(&app.replace("file csv, txt", field)).unwrap_err();
        let error = format!("{error:#}");
        let place = format!("Near `{place}`: ");
        assert!(
            error.contains(&place) && error.contains(message),
            "{field}: {error}"
        );
    }
    let count =
        "app A\n\ntable t { id: Int, n: Int }\n\npub(web) spark add(n: Int):\n    needs t.write
    t.insert(n: n)\n\npage \"A\":\n    form \"Add\" -> add:\n        field n \"N\" file csv\n";
    let error = format!("{:#}", compile(count).unwrap_err());
    assert!(error.contains("A file is a Text. n is Int"), "{error}");
}

#[test]
fn a_file_has_room_that_other_text_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let (app, typed) = apps(dir.path());
    let mut desk = Desk::new(&dir.path().join("file.sqlite"), &app, NOW);
    let view = desk.view();
    assert_eq!(view["max_request"], 640 * 1024);
    let field = &view["choices"][1]["fields"][0];
    assert_eq!(field["file"], json!(["csv", "txt"]));
    assert_eq!(field["kind"], "Text");
    let content = payments(500_000);
    let done = desk.does(FORM, json!({"content":content}));
    let said = format!("{} payments added.", content.lines().count());
    assert_eq!(done["said"][0], said);
    let long = desk.press(FORM, json!({"content":payments(650_000)}));
    assert_eq!(long.status, 413);
    let reason = "This is too long. A request can have at most 640 KiB. Send it in parts.";
    assert_eq!(long.body["error"], reason);
    desk.verify();

    // Without a file it is what it always was.
    let mut desk = Desk::new(&dir.path().join("typed.sqlite"), &typed, NOW);
    assert!(desk.view().get("max_request").is_none());
    let long = desk.press(FORM, json!({"content":payments(62_000)}));
    assert_eq!(long.status, 413);
    assert!(long.body["error"].as_str().unwrap().contains("60 KiB"));
}

#[test]
fn a_decision_has_the_room_of_the_program_that_made_it() {
    let dir = tempfile::tempdir().unwrap();
    let (app, typed) = apps(dir.path());
    let file = dir.path().join("bank.sqlite");
    let mut desk = Desk::new(&file, &app, NOW);
    let content = payments(300_000);
    let count = content.lines().count();
    desk.does(FORM, json!({"content":content}));
    drop(desk);

    // The next version takes no file any more.
    let plan = Plan::default;
    let preview = Database::upgrade(&file, image(&typed), plan(), "Ana", None).unwrap();
    let code = preview["approve"].as_str();
    Database::upgrade(&file, image(&typed), plan(), "Ana", code).unwrap();
    let mut desk = Desk::again(&file, NOW);
    assert_eq!(desk.view()["metrics"]["Payments"], count);
    assert!(desk.view().get("max_request").is_none());
    assert_eq!(desk.verify()["events"], 1);
    let long = desk.press(FORM, json!({"content":payments(62_000)}));
    assert_eq!(long.status, 413);
    desk.does(FORM, json!({"content":"One more"}));
    drop(desk);
    assert_eq!(Database::verify(&file).unwrap()["events"], 2);
}

#[test]
fn nobody_reads_a_whole_file_in_what_happened() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = apps(dir.path());
    let file = dir.path().join("bank.sqlite");
    let mut desk = Desk::new(&file, &app, NOW);
    let content = "Date;Amount\n2026-12-01;12.50\n2026-12-02;7.25\n";
    desk.does(FORM, json!({"content":content}));
    let view = desk.view();
    assert_eq!(
        view["history"][0]["filled"],
        "The file from your bank: 3 lines"
    );
    assert_eq!(view["undo"]["filled"], "The file from your bank: 3 lines");
    desk.does("Keep the letter", json!({"name":"Anna","text":"Dear Anna"}));
    let filled = "Name: Anna · Letter: 1 line";
    assert_eq!(desk.view()["history"][1]["filled"], filled);

    // A draft waits on every page until somebody looks at it.
    let mut draft = desk.offer(FORM, json!({"content":"One\nTwo"}));
    let draft = draft.as_object_mut().unwrap();
    draft.insert("op".into(), json!("propose"));
    draft.remove("id");
    let action = draft.remove("action").unwrap();
    draft.insert("choice".into(), json!("add_file"));
    draft.insert("fields".into(), action["fields"].clone());
    let reply = desk.ask("Bot", Role::Agent, &json!(draft));
    assert_eq!(reply.status, 200, "{}", reply.body);
    let view = desk.view();
    let field =
        json!({"label":"The file from your bank","name":"content","value":null,"text":"2 lines"});
    assert_eq!(view["reviews"][0]["fields"][0], field);
    assert!(!view.to_string().contains("One\\nTwo"));
    let (_, rows) = frag(&["state", text(&file)]);
    assert_eq!(rows["waiting"][0]["args"]["content"], "2 lines");
    assert_eq!(desk.review("Ana", "approve", 3).status, 200);
    assert_eq!(desk.view()["metrics"]["Payments"], 4);

    desk.refuses(FORM, json!({"content":"Date\n"}), "There are no payments");
    let (_, told) = frag(&["history", text(&file)]);
    let steps = told["history"].as_array().unwrap().iter();
    let args: Vec<_> = steps.map(|step| step["args"]["content"].clone()).collect();
    assert_eq!(
        args,
        [
            json!("3 lines"),
            Value::Null,
            json!("2 lines"),
            json!("2 lines"),
            json!("1 line")
        ]
    );
    desk.verify();
}

/// How many bytes the attempts in a session take, and how many have what was
/// sent with them.
fn attempts(file: &Path) -> (usize, usize, usize) {
    let db = rusqlite::Connection::open(file).unwrap();
    let query = "SELECT COUNT(*), SUM(length(refusal)),
        SUM(json_extract(refusal,'$.emptied') IS NULL) FROM refusals";
    db.query_row(query, [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
}

#[test]
fn attempts_with_a_file_keep_what_there_is_room_for() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = apps(dir.path());
    let file = dir.path().join("bank.sqlite");
    let mut desk = Desk::new(&file, &app, NOW);
    let other = Desk::again(&file, NOW);
    let mut head = "Date;Amount;".repeat(40_000);
    for n in 0..45 {
        head.push(char::from(b'0' + n % 10));
        head.push(char::from(b'0' + n / 10));
        desk.refuses(FORM, json!({"content":head}), "There are no payments");
    }
    let (count, size, whole) = attempts(&file);
    assert_eq!((count, whole), (45, 41));
    assert!(size < 21_000_000, "{size}");
    let refused = desk.view()["refused"].as_array().unwrap().clone();
    assert_eq!(refused.len(), 45);
    assert!(refused.iter().all(|item| item["label"] == FORM));
    desk.verify();
    // The other one read them after that.
    for mut desk in [other, Desk::again(&file, NOW)] {
        assert_eq!(desk.view()["refused"].as_array().unwrap().len(), 45);
        desk.verify();
    }
    let error = Database::report(&file, 1, false).err().unwrap();
    assert!(error.to_string().contains("isn't kept any more"));
    Database::report(&file, 45, false).unwrap();
}

/// How many letters of a reason are left, if it still says what is wrong.
fn told(reason: &Value) -> usize {
    let reason = reason.as_str().unwrap_or_default();
    let both = reason.starts_with("“Date;Café;") && reason.ends_with("Café;\n” has no payments.");
    assert!(both, "{}", reason.len());
    reason.chars().count()
}

#[test]
fn a_reason_does_not_hold_the_file_that_it_quotes() {
    let dir = tempfile::tempdir().unwrap();
    let rule = "“{content}” has no payments.";
    let app = source().replace("There are no payments in this file.", rule);
    let (app, _) = pair(dir.path(), &app, &app, "{}");
    let file = dir.path().join("bank.sqlite");
    let mut desk = Desk::new(&file, &app, NOW);
    let content = format!("Date;{}\n", "Café;".repeat(20)).repeat(4_000);
    let reply = desk.press(FORM, json!({"content":content}));
    assert_eq!(reply.status, 422);
    let who = Actor {
        id: "Ana".into(),
        role: Role::Reviewer,
    };
    let answer = Access::local_demo().present(&who, reply).body;
    assert!(told(&answer["error"]) <= 300);

    // Everybody who decides here gets it with each page.
    let query = "SELECT json_extract(refusal,'$.reason') FROM refusals";
    let kept = || {
        let db = rusqlite::Connection::open(&file).unwrap();
        let reason: String = db.query_row(query, [], |row| row.get(0)).unwrap();
        json!(reason)
    };
    assert_eq!(kept(), answer["error"]);
    let sees = |desk: &mut Desk| {
        let view = desk.ask("Ben", Role::Reviewer, &json!({"op":"view"})).body;
        assert!(view.to_string().len() < 10_000);
        assert_eq!(view["refused"][0]["reason"], answer["error"]);
        desk.verify();
    };
    sees(&mut desk);
    drop(desk);

    // Earlier versions kept all of it.
    let whole = rule.replace("{content}", &content);
    let db = rusqlite::Connection::open(&file).unwrap();
    let full = "UPDATE refusals SET refusal=json_set(refusal,'$.reason',?1)";
    db.execute(full, [&whole]).unwrap();
    sees(&mut Desk::again(&file, NOW));
    Database::verify(&file).unwrap();
    assert_eq!(kept(), whole);
    let (_, all) = frag(&["history", text(&file)]);
    assert_eq!(all["history"][0]["error"], answer["error"]);
    for text in [false, true] {
        let sent = json!(Database::report(&file, 1, text).unwrap()).to_string();
        let report = Report::read(sent.as_bytes()).unwrap();
        assert_eq!(report.repeat().unwrap()["result"], "refused", "{text}");
    }
}

/// Every payment has to have an amount after the day.
fn amounts(dir: &Path, name: &str, checks: &str) -> PathBuf {
    let cells = format!(
        "let cells = split(line, \";\")\n{checks}            payments.insert(line: cells[1])"
    );
    let app = source().replace(
        "payments.insert(line: line)\n            added",
        &format!("{cells}\n            added"),
    );
    let file = dir.join(name);
    fs::write(&file, app).unwrap();
    file
}

#[test]
fn a_file_that_did_not_work_can_be_sent_again_after_an_update() {
    let dir = tempfile::tempdir().unwrap();
    let old = amounts(dir.path(), "old.shr", "");
    let skip = "            if len(cells) < 2:\n                continue\n";
    let new = amounts(dir.path(), "new.shr", skip);
    let file = dir.path().join("bank.sqlite");
    let mut desk = Desk::new(&file, &old, NOW);
    let content = "2026-12-01;12.50\nthe end\n";
    desk.refuses(FORM, json!({"content":content}), "");
    drop(desk);
    let moved = Database::bring_up(&file, &image(&new), &Plan::default(), 2, None).unwrap();
    assert!(matches!(moved, Moved::Updated));
    let mut desk = Desk::again(&file, NOW);
    let view = desk.view();
    let offer = &view["unfinished"][0];
    assert_eq!(offer["fields"], json!({"content":"2 lines"}));
    // The page asks for the rest once somebody wants to do it now.
    let entered = json!({"op":"entered","number":offer["number"]});
    let whole = desk.ask("Ana", Role::Reviewer, &entered);
    assert_eq!(whole.body, json!({"fields":{"content":content}}));
    let other = desk.ask("Ben", Role::Reviewer, &entered);
    assert_eq!(other.status, 422, "{}", other.body);
    desk.does(FORM, whole.body["fields"].clone());
    assert!(desk.view().get("unfinished").is_none());

    // Hunt finds it by itself. It takes the file of the drill and cuts it short.
    let (_, report) = frag(&["hunt", text(&old), "--tries", "200"]);
    let step = &report["mistakes"][0]["steps"][0];
    let cut = "Date;Amount\n2026-12-01";
    assert_eq!(step["args"]["content"], cut, "{report}");
}

#[test]
fn an_update_without_the_file_offers_only_what_it_can_take() {
    let dir = tempfile::tempdir().unwrap();
    let old = amounts(dir.path(), "old.shr", "");
    let skip = "            if len(cells) < 2:\n                continue\n";
    let new = amounts(dir.path(), "new.shr", skip);
    let typed = fs::read_to_string(&new).unwrap().replace(FILE, " lines 8");
    let small = payments(30_000) + "the end\n";
    // Somewhere else on the page there can still be another one.
    for (name, app) in [
        ("other", typed.clone()),
        ("none", typed.replace("file txt ", "")),
    ] {
        fs::write(&new, app).unwrap();
        let file = dir.path().join(format!("{name}.sqlite"));
        let mut desk = Desk::new(&file, &old, NOW);
        for content in [&(payments(61_500) + "the end\n"), &small] {
            desk.refuses(FORM, json!({"content":content}), "");
        }
        drop(desk);
        let moved = Database::bring_up(&file, &image(&new), &Plan::default(), 2, None).unwrap();
        assert!(matches!(moved, Moved::Updated));
        let mut desk = Desk::again(&file, NOW);
        let offers = desk.view()["unfinished"].clone();
        assert_eq!(offers.as_array().unwrap().len(), 1, "{name}");
        assert_eq!(offers[0]["number"], 2);
        let entered = |number: usize| json!({"op":"entered","number":number});
        assert_eq!(desk.ask("Ana", Role::Reviewer, &entered(1)).status, 422);
        let whole = desk.ask("Ana", Role::Reviewer, &entered(2)).body;
        assert_eq!(whole["fields"]["content"], small);
        desk.does(FORM, whole["fields"].clone());
    }
}

/// An update takes the file away and a later one brings it back. What somebody
/// did since the attempt can be as long as a file, too.
#[test]
fn what_somebody_sent_since_stays_short_after_each_update() {
    let dir = tempfile::tempdir().unwrap();
    let old = amounts(dir.path(), "old.shr", "");
    let skip = "            if len(cells) < 2:\n                continue\n";
    let new = amounts(dir.path(), "new.shr", skip);
    let boxed = dir.path().join("boxed.shr");
    let typed = fs::read_to_string(&new).unwrap().replace(FILE, " lines 8");
    fs::write(&boxed, typed).unwrap();
    let more = skip.to_owned() + "            let more = 1\n";
    let back = amounts(dir.path(), "back.shr", &more);
    let file = dir.path().join("bank.sqlite");
    let mut desk = Desk::new(&file, &old, NOW);
    let long = payments(300_000);
    let lines = format!("{} lines", long.lines().count());
    for wrong in ["2026-12-01;12.50\nthe end\n", &(long.clone() + "the end\n")] {
        desk.refuses(FORM, json!({"content":wrong}), "");
    }
    drop(desk);
    let some = "2026-12-03;1.00\n2026-12-04;2.00";
    // What they send with each version, and what stands with each offer. The
    // long file keeps what looks most like it.
    for (update, version, sends, told) in [
        (&new, 2, Some(&*long), vec![&*lines, &*lines]),
        (&boxed, 3, None, vec![&*lines]),
        (&boxed, 3, Some(some), vec![some]),
        (&back, 4, None, vec![&*lines, "2 lines"]),
    ] {
        Database::bring_up(&file, &image(update), &Plan::default(), version, None).unwrap();
        let mut desk = Desk::again(&file, NOW);
        if let Some(content) = sends {
            desk.does(FORM, json!({"content":content}));
        }
        let view = desk.view();
        assert!(view.to_string().len() < 20_000, "{version}");
        let unfinished = view["unfinished"].as_array().unwrap();
        let since = |offer: &Value| offer["since"]["content"].clone();
        assert_eq!(
            unfinished.iter().map(since).collect::<Vec<_>>(),
            told,
            "{version}"
        );
        desk.verify();
    }
}

/// Two months have as many lines, and only one of them came in since.
#[test]
fn files_that_did_not_work_can_be_told_apart() {
    let dir = tempfile::tempdir().unwrap();
    let old = amounts(dir.path(), "old.shr", "");
    let skip = "            if len(cells) < 2:\n                continue\n";
    let new = amounts(dir.path(), "new.shr", skip);
    let file = dir.path().join("bank.sqlite");
    let mut desk = Desk::new(&file, &old, NOW);
    let days = |month: usize| -> String {
        let day = |day: usize| format!("2026-{month:02}-{day:02};12.50\n");
        "Date;Amount\n".to_owned() + &(1..31).map(day).collect::<String>()
    };
    let [september, november] = [9, 11].map(|month| days(month) + "the end\n");
    desk.refuses(FORM, json!({"content":september}), "");
    desk.now = "2026-12-20T09:05:00".into();
    desk.refuses(FORM, json!({"content":november}), "");
    drop(desk);
    Database::bring_up(&file, &image(&new), &Plan::default(), 2, None).unwrap();

    let mut desk = Desk::again(&file, NOW);
    let offers = |desk: &mut Desk| desk.view()["unfinished"].as_array().unwrap().clone();
    let content = |of: &Value| of["content"].clone();
    let shown = |offers: Vec<Value>| -> Vec<_> {
        let offers = offers.iter();
        offers
            .map(|it| [&it["fields"], &it["line"], &it["since"], &it["same"]].map(content))
            .collect()
    };
    let first = |month| json!(format!("2026-{month}-01;12.50"));
    let (long, none) = (json!("32 lines"), Value::Null);
    assert_eq!(
        shown(offers(&mut desk)),
        [
            [long.clone(), first("11"), none.clone(), none.clone()],
            [long.clone(), first("09"), none.clone(), none.clone()],
        ]
    );
    // They sent September without its bad line, and then another month. What
    // looks most like it says whether it was the same.
    desk.does(FORM, json!({"content":days(9)}));
    desk.does(FORM, json!({"content":days(10)}));
    let after = [
        [
            long.clone(),
            json!("2026-11-01;12.50"),
            json!("31 lines"),
            json!(1),
        ],
        [long.clone(), json!("the end"), json!("31 lines"), json!(31)],
    ];
    assert_eq!(shown(offers(&mut desk)), after);
    drop(desk);
    let mut desk = Desk::again(&file, NOW);
    assert_eq!(shown(offers(&mut desk)), after);
    // One that is alone needs none of that.
    let number = &offers(&mut desk)[1]["number"];
    assert_eq!(number, 1);
}

const WHOLE: &str = r#"app Money

table payments { id: Int, day: Date, name: Text, account: Text, cents: Int, share: Int }

pub(web) spark add_file(content: Text):
    needs payments.write
    var added = 0
    for cells in read_csv(content):
        if cells[0] == "Day":
            continue
        let cents = read_decimal(cells[3], 2) ?? 0
        payments.insert(day: read_date(cells[0], "D-M-YYYY") ?? today(), name: cells[1], account: cells[2], cents: cents, share: 100000000 / cents)
        added += 1
    say "{added} added."

page "Money":
    needs payments.read
    metric "Payments" payments.count()
    metric "Together" payments.sum(cents) decimals 2
    form "Add the payments" -> add_file:
        field content "The file from your bank" file csv, txt
    save "All of them" as "all.csv" with ";":
        table "Day", "Name", "Account", "Amount":
            for payment in payments by day, id:
                row payment.day, payment.name, payment.account, decimal(payment.cents, 2)
"#;

/// The bank's file fails, its report comes back as a repair, and then the same
/// file goes in and comes out again for an accountant.
#[test]
fn a_file_goes_the_whole_way() {
    let dir = tempfile::tempdir().unwrap();
    let fixed = WHOLE.replace(
        "        payments.insert",
        "        if cents == 0:\n            continue\n        payments.insert",
    );
    let (old, new) = pair(dir.path(), WHOLE, &fixed, "{}");
    let file = dir.path().join("money.sqlite");
    let mut desk = Desk::new(&file, &old, NOW);
    let mut content = "Day;Name;Account;Amount\r\n".to_owned();
    for n in 0..2_000 {
        let (day, cents) = (n % 28 + 1, n % 90 + 10);
        content += &format!(
            "{day}-11-2026;\"Quokka; {n}\";NL91ABNA04171{n:05};-1.{:03},{cents}\r\n",
            n % 1000
        );
    }
    content += "30-11-2026;Zebra;NL91ABNA0417164300;0,00\r\n";
    assert!(content.len() > 100_000);
    desk.refuses("Add the payments", json!({"content":content}), "");

    let report = Database::report(&file, 1, false).unwrap();
    let sent = json!(report).to_string();
    for word in ["Quokka", "Zebra", "NL91", "ABNA"] {
        assert!(!sent.contains(word), "{word}");
    }
    let report = Report::read(sent.as_bytes()).unwrap();
    assert_eq!(report.repeat().unwrap()["error"], "Division by zero");
    let now = report.with(&image(&new), &Plan::default()).unwrap();
    assert_eq!(now["result"], "works");
    assert!(now.get("took").is_none(), "{}", now["took"]);

    drop(desk);
    let moved = Database::bring_up(&file, &image(&new), &Plan::default(), 2, None).unwrap();
    assert!(matches!(moved, Moved::Updated));
    let mut desk = Desk::again(&file, NOW);
    let done = desk.does("Add the payments", json!({"content":content}));
    assert_eq!(done["said"][0], "2000 added.");
    let view = desk.view();
    let ask = json!({"op":"file","at":view["at"],"number":1,"file":"all.csv"});
    let saved = desk.ask("Ana", Role::Reviewer, &ask).body;
    let saved = saved["text"].as_str().unwrap();
    assert!(saved.contains("\r\n2026-11-01;\"Quokka; 0\";NL91ABNA0417100000;-1000,10\r\n"));

    // Its own file has the same payments in it, with the days another way round.
    let own = fixed.replace("D-M-YYYY", "YYYY-MM-DD");
    let (own, _) = pair(dir.path(), &own, &own, "{}");
    let mut other = Desk::new(&dir.path().join("own.sqlite"), &own, NOW);
    other.does("Add the payments", json!({"content":saved}));
    let again = other.view();
    let ask = json!({"op":"file","at":again["at"],"number":1,"file":"all.csv"});
    let again = other.ask("Ana", Role::Reviewer, &ask).body;
    assert_eq!(again["text"], saved);
    desk.verify();
}
