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
        (json!({"at":99}), 409, "This room moved"),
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
