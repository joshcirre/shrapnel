//! What somebody sends isn't always what the page asked for. Every kind of
//! field refuses what it can't hold, in words, and nothing is written.
mod support;

use serde_json::{Value, json};
use shrapnel::room::{Reply, Role};
use std::{fs, path::Path};
use support::Desk;

const FORM: &str = r#"app Form

enum Kind { Tool, Book }
table clients { id: Int, name: Text, archived: Bool }
table things { id: Int, n: Int, price: Int, t: Text, note: Text?, blank: Text, ok: Bool, kind: Kind, maybe: Kind?, sure: Bool?, on: Date, due: Date?, at: Time, until: Time?, moment: DateTime, ended: DateTime?, client: Int, other: Int?, count: Int? }

pub(web, agent) spark add(n: Int, price: Int, t: Text, note: Text?, blank: Text, ok: Bool, kind: Kind, maybe: Kind?, sure: Bool?, on: Date, due: Date?, at: Time, until: Time?, moment: DateTime, ended: DateTime?, client: Int, other: Int?, count: Int?):
    needs things.write
    things.insert(n: n, price: price, t: t, note: note, blank: blank, ok: ok, kind: kind, maybe: maybe, sure: sure, on: on, due: due, at: at, until: until, moment: moment, ended: ended, client: client, other: other, count: count)

page "Form":
    needs things.read, clients.read
    for thing in things:
        text "{thing.id} {thing.n} {thing.t}"
        if thing.due != none:
            text "Due {thing.due}"
    form "Add" -> add:
        field n "Number"
        field price "Price" decimals 2
        field t "Text"
        field note "Note"
        field blank "Blank" optional lines 3
        field ok "Agreed"
        field kind "Kind"
        field maybe "Maybe"
        field sure "Sure"
        field on "On"
        field due "Due"
        field at "At"
        field until "Until"
        field moment "Moment"
        field ended "Ended"
        field client "Client" from clients(archived: false) show name
        field other "Other client" from clients(archived: false) show name
        field count "Count"
"#;

const CLIENTS: &str = r#"{"clients":[{"id":1,"name":"Ada","archived":false},{"id":2,"name":"Bo","archived":true},{"id":7,"name":"Cy","archived":false}]}"#;

fn desk(dir: &Path) -> Desk {
    let app = dir.join("form.shr");
    fs::write(&app, FORM).unwrap();
    fs::write(dir.join("form.seed.json"), CLIENTS).unwrap();
    Desk::new(&dir.join("form.sqlite"), &app, "2026-07-31T14:05:09")
}

fn filled() -> Value {
    json!({"n":1,"price":1250,"t":"a","note":null,"blank":"","ok":true,"kind":"Tool","maybe":null,
        "sure":null,"on":"2026-07-31","due":null,"at":"14:05","until":null,
        "moment":"2026-07-31T14:05:00","ended":null,"client":1,"other":null,"count":null})
}

/// Press `Add` with one value changed, or left out when there is none.
fn add(desk: &mut Desk, field: &str, value: Option<Value>) -> Reply {
    let mut fields = filled();
    match value {
        Some(value) => fields[field] = value,
        None => drop(fields.as_object_mut().unwrap().remove(field)),
    }
    desk.press("Add", fields)
}

#[test]
fn a_field_refuses_what_it_cannot_hold() {
    let dir = tempfile::tempdir().unwrap();
    let mut desk = desk(dir.path());
    let whole = "Enter a whole number for “Number”.";
    let date = "Enter a date for “On”, such as 2026-07-31.";
    let time = "Enter a time for “At”, such as 14:05.";
    let moment = "Enter a date and a time for “Moment”, such as 2026-07-31T14:05:00.";
    let cases = [
        (
            "n",
            whole,
            json!([
                null,
                "1",
                "",
                1.5,
                1.0,
                9007199254740992i64,
                -9007199254740992i64,
                1e300,
                true,
                [],
                {},
                "2026-07-31"
            ]),
        ),
        (
            "price",
            "Enter an amount for “Price”.",
            json!([null, "12.50", 12.5, ""]),
        ),
        (
            "t",
            "Enter text for “Text”.",
            json!([null, 1, true, [], {"a":1}, "", "   ", "\n"]),
        ),
        ("note", "Enter text for “Note”.", json!([1, true, []])),
        ("blank", "Enter text for “Blank”.", json!([1, true])),
        (
            "ok",
            "Choose yes or no for “Agreed”.",
            json!([null, 0, 1, "true", ""]),
        ),
        (
            "kind",
            "Choose a listed option for “Kind”.",
            json!([null, "tool", "Kind.Tool", "", 0, ["Tool"]]),
        ),
        (
            "maybe",
            "Choose a listed option for “Maybe”.",
            json!(["", "None", 0, "book"]),
        ),
        (
            "sure",
            "Choose yes or no for “Sure”.",
            json!(["", 0, "none"]),
        ),
        (
            "on",
            date,
            json!([
                null,
                "",
                "2026-02-29",
                "2026-7-31",
                "31-07-2026",
                "2026-07-31T00:00:00",
                "0000-01-01",
                "10000-01-01",
                "+026-07-31",
                "-026-07-31",
                "2026-07-31 ",
                "２０２６-07-31",
                "2026-07-3é",
                20260731,
                ["2026-07-31"],
                "today"
            ]),
        ),
        (
            "due",
            "Enter a date for “Due”",
            json!(["", "2026-13-01", false, 0]),
        ),
        (
            "at",
            time,
            json!([
                null,
                "",
                "24:00",
                "9:00",
                "14:60",
                "14:05:00",
                1405,
                "2026-07-31",
                "é:05",
                "-1:05"
            ]),
        ),
        ("until", "Enter a time for “Until”", json!(["", "25:00", 0])),
        (
            "moment",
            moment,
            json!([
                null,
                "",
                "2026-07-31",
                "2026-07-31T24:00:00",
                "2026-07-31T14:05",
                "2026-07-31 14:05:00",
                "2026-07-31T14:05:60",
                "2026-07-31T14:05:00Z",
                "2026-07-31T14:05:00+02:00",
                "2026-07-31T14:05:00.5",
                0
            ]),
        ),
        (
            "ended",
            "Enter a date and a time for “Ended”",
            json!(["", "2026-07-31", 0]),
        ),
        (
            "client",
            "Choose one of the list for “Client”.",
            json!([null, 0, 2, 3, -1, "1", 1.5, "Ada"]),
        ),
        (
            "other",
            "Choose one of the list for “Other client”.",
            json!([2, 99, "", "1"]),
        ),
        (
            "count",
            "Enter a whole number for “Count”.",
            json!(["", "1", 1.5, 9007199254740993i64]),
        ),
    ];
    for (field, reason, values) in cases {
        for value in values.as_array().unwrap() {
            let reply = add(&mut desk, field, Some(value.clone()));
            let said = reply.body["error"].as_str().unwrap_or_default();
            assert_eq!(reply.status, 422, "{field} {value}: {}", reply.body);
            assert!(said.contains(reason), "{field} {value}: {said}");
        }
    }
    assert_eq!(desk.view()["at"], 0);
}

#[test]
fn a_field_takes_everything_it_can_hold() {
    let dir = tempfile::tempdir().unwrap();
    let mut desk = desk(dir.path());
    let cases = [
        (
            "n",
            json!([0, -1, 9007199254740991i64, -9007199254740991i64]),
        ),
        ("price", json!([0, -1250])),
        (
            "t",
            json!(["{n}", "<b>\u{0}\u{202e}é", "a\r\nb", "\u{feff}"]),
        ),
        ("note", json!([null, "a"])),
        ("blank", json!([null, "", " "])),
        ("kind", json!(["Book"])),
        ("maybe", json!([null, "Book"])),
        ("sure", json!([null, true, false])),
        ("on", json!(["0001-01-01", "9999-12-31", "2024-02-29"])),
        ("due", json!([null, "0001-01-01", "9999-12-31"])),
        ("at", json!(["00:00", "23:59"])),
        ("until", json!([null, "00:00"])),
        (
            "moment",
            json!(["0001-01-01T00:00:00", "9999-12-31T23:59:59"]),
        ),
        ("client", json!([1, 7])),
        ("other", json!([null, 7])),
    ];
    for (field, values) in cases {
        for value in values.as_array().unwrap() {
            let reply = add(&mut desk, field, Some(value.clone()));
            assert_eq!(reply.status, 200, "{field} {value}: {}", reply.body);
        }
    }
    desk.verify();
}

#[test]
fn whoever_sees_a_file_gets_it_and_nothing_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pages/payments.shr");
    let mut desk = Desk::new(&dir.path().join("a.sqlite"), &app, "2026-07-31T14:05:09");
    let before = desk.verify();
    let ask = |at: usize, number: usize, file: &str| json!({"op":"file","at":at,"number":number,"file":file});
    let all = ask(0, 1, "payments-2026.csv");
    let lines = "\u{feff}Day,Name,Amount\r\n2026-01-03,BAKKER JANSEN,-4.39\r\n2026-02-14,\"Flowers; \"\"red\"\", 12\",98.00\r\n,Together,93.61\r\n";
    for (who, role) in [
        ("Ana", Role::Reviewer),
        ("Bot", Role::Agent),
        ("Screen", Role::Observer),
    ] {
        let reply = desk.ask(who, role, &all);
        assert_eq!(reply.status, 200, "{}", reply.body);
        assert_eq!(reply.body, json!({"file":"payments-2026.csv","text":lines}));
    }
    // An agent reads which there are, and what each is called.
    let seen = desk.ask("Bot", Role::Agent, &json!({"op":"observe"})).body;
    assert_eq!(
        seen["files"][1],
        json!({"number":2,"label":"All for Excel","file":"payments 3.csv"})
    );
    let evidence = seen["evidence"].as_array().unwrap();
    assert!(evidence.contains(&json!("All for Excel \u{b7} payments 3.csv")));
    assert_eq!(desk.verify(), before);
    assert_eq!(desk.view()["at"], 0);

    let second = ask(0, 2, "payments 3.csv");
    let first = desk.ask("Ana", Role::Reviewer, &second).body;
    desk.does("Add", json!({"day":"2026-07-31","name":"Free","cents":0}));
    // Who still looks at the page of before gets what stood there.
    assert_eq!(desk.ask("Ana", Role::Reviewer, &second).body, first);
    for body in [
        ask(1, 2, "payments 3.csv"),
        ask(1, 9, "payments-2026.csv"),
        ask(1, 0, "payments-2026.csv"),
        // Another one stands there now, which can't even be made.
        ask(1, 6, "payments-2026.csv"),
    ] {
        let reply = desk.ask("Ana", Role::Reviewer, &body);
        assert_eq!(reply.status, 409, "{body}: {}", reply.body);
        assert_eq!(reply.body["code"], "stale_checkpoint");
        let said = "This page changed in the meantime, so there is no file yet. Look at it again.";
        assert_eq!(reply.body["error"], said);
    }
    // A mistake in one file leaves the page and the other files alone.
    let reply = desk.ask("Ana", Role::Reviewer, &ask(1, 6, "Free.csv"));
    assert_eq!(
        (reply.status, &reply.body["code"]),
        (422, &json!("app_fault"))
    );
    assert!(
        reply.body["error"]
            .as_str()
            .unwrap()
            .contains("Division by zero")
    );
    let reply = desk.ask("Ana", Role::Reviewer, &ask(1, 1, "payments-2026.csv"));
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(desk.verify()["events"], 1);
}

#[test]
fn a_request_holds_no_more_than_it_should() {
    let dir = tempfile::tempdir().unwrap();
    let mut desk = desk(dir.path());
    let mut check = |what: &str, body: &Value, status: u16, reason: &str| {
        let reply = desk.ask("Ana", Role::Reviewer, body);
        let said = reply.body["error"].as_str().unwrap_or_default();
        assert!(
            reply.status == status && said.contains(reason),
            "{what}: {} {said}",
            reply.status
        );
    };
    let body = |change: Value| {
        let mut body = json!({"op":"change","room":"main","at":0,"id":"a",
            "action":{"kind":"choose","choice":1,"fields":filled()}});
        for (key, value) in change.as_object().unwrap() {
            body[key] = value.clone();
        }
        body
    };
    for field in filled().as_object().unwrap().keys() {
        let mut body = body(json!({}));
        let fields = body["action"]["fields"].as_object_mut().unwrap();
        fields.remove(field);
        let empty = [
            "note", "blank", "maybe", "sure", "due", "until", "ended", "other", "count",
        ];
        let reason = match empty.contains(&field.as_str()) {
            true => "can stay empty. Send null for it.",
            false => " for “",
        };
        check(field, &body, 422, reason);
    }
    for field in ["id", "thing", "__proto__", ""] {
        let mut body = body(json!({}));
        body["action"]["fields"][field] = json!(1);
        check(field, &body, 422, "is not editable here.");
    }
    for size in [60 * 1024, 5_000_000] {
        let mut body = body(json!({}));
        body["action"]["fields"]["t"] = json!("é".repeat(size));
        check("size", &body, 413, "at most 60 KiB. Send it in parts.");
    }
    let mut deep = json!(1);
    for _ in 0..1000 {
        deep = json!([deep]);
    }
    let mut nested = body(json!({}));
    nested["action"]["fields"]["n"] = deep;
    check("deep", &nested, 400, "recursion limit");
    let stale = "The page changed with the time. Look at it again first.";
    let choose = |choice: Value| json!({"action":{"kind":"choose","choice":choice}});
    for (change, status, reason) in [
        (json!({"offer":1}), 400, "expected a string"),
        (json!({"offer":""}), 409, stale),
        (json!({"offer":"0".repeat(64)}), 409, stale),
        (
            json!({"now":"2030-01-01T00:00:00"}),
            400,
            "unknown field `now`",
        ),
        (
            json!({"clock":{"now":"2030-01-01T00:00:00","seed":1}}),
            400,
            "unknown field `clock`",
        ),
        (json!({"seed":1}), 400, "unknown field `seed`"),
        (json!({"at":-1}), 400, "invalid value"),
        (
            json!({"at":99}),
            409,
            "You looked at step 99, and this is at step 0.",
        ),
        (json!({"id":"a b"}), 422, "Use a unique request ID"),
        (json!({"room":"other"}), 404, "This room does not exist."),
        (choose(json!(0)), 422, "Choose an action offered"),
        (choose(json!(u64::MAX)), 422, "Choose an action offered"),
        (choose(json!(-1)), 400, "Invalid session request"),
        (choose(json!("nope")), 422, "Choose an action offered"),
        (
            json!({"offer":"0".repeat(64),"action":{"kind":"choose","choice":9}}),
            409,
            "There is no choice 9 on the page now. It has one choice. Look at it again first.",
        ),
        (
            json!({"offer":"0".repeat(64),"action":{"kind":"choose","choice":"nope"}}),
            409,
            "There is no choice nope on the page now.",
        ),
        (
            json!({"offer":"0".repeat(64),"action":{"kind":"choose","choice":"1"}}),
            409,
            "Send the number of a choice without quotes",
        ),
    ] {
        check(&change.to_string(), &body(change.clone()), status, reason);
    }
    assert_eq!(desk.view()["at"], 0);
}

/// A step can be from yesterday, while the page that they see is from today.
#[test]
fn a_file_is_of_the_day_that_somebody_looks_at() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("bills.shr");
    let source = r#"app Bills

table bills { id: Int, due: Date }

pub(web) spark add():
    needs bills.write
    bills.insert(due: today())

page "Bills":
    needs bills.read
    save "Late" as "late.csv":
        table "Late", "On":
            for bill in bills where bill.due < today():
                row today() - bill.due, today()
    save "All" as "all.csv":
        table "Bill":
            for bill in bills:
                row bill.id
    button "Add" -> add()
"#;
    fs::write(&app, source).unwrap();
    let mut desk = Desk::new(&dir.path().join("a.sqlite"), &app, "2026-07-30T10:00:00");
    desk.does("Add", json!({}));
    desk.now = "2026-07-31T10:00:00".into();
    let page = desk.view();
    let ask = |number: usize, file: &str, now: &Value| json!({"op":"file","at":1,"number":number,"file":file,"now":now});
    let late = ask(1, "late.csv", &page["now"]);
    let today = desk.ask("Ana", Role::Reviewer, &late);
    let lines = json!("\u{feff}Late,On\r\n1,2026-07-31\r\n");
    assert_eq!(today.body["text"], lines);

    let button = json!({"op":"change","id":"other","room":"main","at":1,"action":{"kind":"choose","choice":1}});
    assert_eq!(desk.ask("Bo", Role::Reviewer, &button).status, 200);
    let reply = desk.ask("Ana", Role::Reviewer, &late);
    assert_eq!(reply.body["text"], lines, "{}", reply.body);
    // One that has nothing to do with the day is still the same.
    let all = desk.ask("Ana", Role::Reviewer, &ask(2, "all.csv", &page["now"]));
    assert_eq!(all.body["text"], "\u{feff}Bill\r\n1\r\n", "{}", all.body);

    // Who goes back to that step sees the day before, and gets that.
    let old = json!({"op":"view","room":"main","at":1});
    let old = desk.ask("Ana", Role::Reviewer, &old).body;
    let reply = desk.ask("Ana", Role::Reviewer, &ask(1, "late.csv", &old["now"]));
    assert_eq!(reply.body["text"], "\u{feff}Late,On\r\n");

    // The newest page can be from before midnight, too.
    let page = desk.view();
    desk.now = "2026-08-01T00:01:00".into();
    let mut late = ask(1, "late.csv", &page["now"]);
    late["at"] = json!(2);
    let reply = desk.ask("Ana", Role::Reviewer, &late);
    assert_eq!(reply.body["code"], "stale_checkpoint", "{}", reply.body);
}

/// The first button of a page can be about somebody else a minute later. While
/// a person types, their page stays as it is.
#[test]
fn a_file_is_of_the_minute_that_somebody_looks_at() {
    let dir = tempfile::tempdir().unwrap();
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pages/shifts.shr");
    let mut desk = Desk::new(&dir.path().join("a.sqlite"), &app, "2026-12-20T13:59:10");
    desk.does("Add", json!({"name":"Ann","ends":"14:01"}));
    desk.does("Add", json!({"name":"Bo","ends":"23:58"}));
    desk.now = "2026-12-20T14:00:40".into();
    let page = desk.view();
    let ask = |number: usize, now: &Value| json!({"op":"file","at":2,"number":number,"file":"hours.csv","now":now});
    let file = |line: &str| json!(format!("\u{feff}Name,Ends\r\n{line}\r\n"));
    let gets = |desk: &mut Desk, number: usize, now: &Value| {
        desk.ask("Ana", Role::Reviewer, &ask(number, now)).body
    };
    desk.now = "2026-12-20T14:01:05".into();
    assert_eq!(gets(&mut desk, 1, &page["now"])["text"], file("Ann,14:01"));
    assert_eq!(gets(&mut desk, 2, &page["now"])["text"], file("Bo,23:58"));
    // On the page of now there is only one.
    let next = desk.view();
    assert_eq!(gets(&mut desk, 1, &next["now"])["text"], file("Bo,23:58"));
    assert_eq!(gets(&mut desk, 2, &next["now"])["code"], "stale_checkpoint");
    // A clock can go back, and not everybody says when it was.
    for now in [
        "2026-12-20T14:02:00",
        "2026-12-19T14:00:40",
        "2026-12-20T14:00",
        "2026-12-20",
        "",
    ] {
        let reply = gets(&mut desk, 1, &json!(now));
        assert_eq!(reply["code"], "stale_checkpoint", "{now}: {reply}");
    }
    // The step that they look at isn't the last one anymore.
    let button = json!({"op":"change","id":"other","room":"main","at":2,
        "action":{"kind":"choose","choice":1,"fields":{"name":"Cy","ends":"23:59"}}});
    assert_eq!(desk.ask("Bo", Role::Reviewer, &button).status, 200);
    assert_eq!(gets(&mut desk, 1, &page["now"])["text"], file("Ann,14:01"));
    assert_eq!(gets(&mut desk, 1, &next["now"])["text"], file("Bo,23:58"));
    assert_eq!(desk.verify()["events"], 3);
}

/// Whoever can see a button can have its file. Nobody saw a page from before the
/// step that it shows.
#[test]
fn a_file_is_of_a_page_that_somebody_could_see() {
    let dir = tempfile::tempdir().unwrap();
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pages/shifts.shr");
    let mut desk = Desk::new(&dir.path().join("a.sqlite"), &app, "2026-12-20T15:00:30");
    desk.does("Add", json!({"name":"Ann","ends":"14:30"}));
    let gets = |desk: &mut Desk, at: usize, now: &Value| {
        let ask = json!({"op":"file","at":at,"number":1,"file":"hours.csv","now":now});
        desk.ask("Eve", Role::Observer, &ask).body
    };
    let reply = gets(&mut desk, 1, &json!("2026-12-20T14:00:00"));
    assert_eq!(reply["code"], "stale_checkpoint", "{reply}");

    // It is earlier for somebody in another time zone, and they did see it.
    desk.does("Add", json!({"name":"Bo","ends":"15:01"}));
    desk.now = "2026-12-20T09:00:10".into();
    let page = desk.view();
    desk.now = "2026-12-20T09:01:10".into();
    let reply = gets(&mut desk, 2, &page["now"]);
    assert_eq!(
        reply["text"], "\u{feff}Name,Ends\r\nAnn,14:30\r\n",
        "{reply}"
    );
}
