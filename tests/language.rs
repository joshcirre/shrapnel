//! Every operator and function with ordinary, extreme and wrong input, what a
//! value that can be missing may be used for, and what the messages say.
mod support;

use serde_json::{Value, json};
use shrapnel::{
    language::compile,
    play::{Player, Request},
    room::App,
    runtime::Clock,
};
use std::{collections::BTreeSet, fs};
use support::{Desk, says};

const APP: &str = r#"app Lab

enum Kind { Zed, Apple, Mid }
struct Trip { on: Date?, note: Text? }
struct Outer { trip: Trip?, sure: Trip }
table t { id: Int, n: Int, s: Text, d: Date?, k: Kind, o: Kind? }
table u { id: Int, d: Date, n: Int }

fn wrap(text: Text) -> Text:
    return "<{text}>"
fn plain(d: Date) -> Int:
    return day(d)
fn may(d: Date?) -> Date?:
    return d
"#;

const NOW: &str = "2026-12-24T09:00:00";

fn rows() -> Value {
    json!({"t":[
        {"id":1,"n":5,"s":"b","d":"2026-03-01","k":"Mid","o":null},
        {"id":2,"n":3,"s":"B","d":null,"k":"Zed","o":"Apple"},
        {"id":3,"n":5,"s":"a","d":"2026-01-01","k":"Apple","o":"Zed"},
        {"id":4,"n":-1,"s":"É","d":null,"k":"Apple","o":null},
        {"id":5,"n":3,"s":"é","d":"2026-03-01","k":"Zed","o":"Mid"},
    ]})
}

fn indent(body: &str) -> String {
    let lines = body.trim_matches('\n').lines();
    lines.map(|line| format!("    {line}\n")).collect()
}

/// What a page with these lines shows, or why it doesn't.
fn page(body: &str) -> Result<Vec<String>, String> {
    let source = format!("{APP}\npage \"T\":\n    needs t.read\n{}", indent(body));
    let program = compile(&source).map_err(|error| format!("{error:#}"))?;
    let seed = program.seed(&rows().to_string()).unwrap();
    let grants = program.grants();
    let clock = Some(Clock {
        now: NOW.into(),
        seed: 1,
    });
    let request = Request {
        clock,
        ..Default::default()
    };
    Player::new(program, seed, grants)
        .and_then(|player| player.play(request, "web"))
        .map(|frame| frame.projection.evidence())
        .map_err(|error| format!("{error:#}"))
}

fn value(expression: &str) -> Result<String, String> {
    page(&format!("let v = {expression}\ntext \"{{v}}\"")).map(|lines| lines.join("\n"))
}

/// One case on each line, with what it gives after `=>`.
fn cases(text: &str, read: impl Fn(&str) -> Result<String, String>) {
    let mut wrong = vec![];
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let (given, expected) = line.split_once("=>").unwrap();
        let (given, expected) = (given.trim(), expected.trim());
        let got = read(given);
        let right = match (&got, expected.strip_prefix("no:")) {
            (Err(error), Some(reason)) => error.contains(reason.trim()),
            (Ok(value), None) => value == expected,
            _ => false,
        };
        if !right {
            wrong.push(format!(
                "{given}\n  expected {expected}\n  got      {got:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn whole_numbers_stay_exact_or_stop() {
    cases(
        r#"
        7 / 2 => 3
        -7 / 2 => -3
        7 / -2 => -3
        7 % 3 => 1
        -7 % 3 => -1
        7 % -3 => 1
        -7 % -3 => -1
        6 % 3 => 0
        2 + 3 * 4 % 5 => 4
        10 - 4 - 3 => 3
        100 / 10 / 5 => 2
        (2 + 3) * 4 => 20
        7 % 0 => no: Division by zero
        7 / 0 => no: Division by zero
        9007199254740991 => 9007199254740991
        9007199254740992 => no: Line 18, column 13: Near `9007199254740992`: In T: Integer out of range
        -9007199254740991 => -9007199254740991
        9007199254740991 + 1 => no: Integer out of range
        -9007199254740991 - 1 => no: Integer out of range
        9007199254740991 * 9007199254740991 => no: Integer out of range
        99999999999999999999999 => no: is not a number
        abs(-9007199254740991) => 9007199254740991
        abs(0) => 0
        min(2, 1) => 1
        max(2, 2) => 2
        max(-1, -2) => -1
        min(1, 2026-01-02) => no: two numbers, dates or times
        min("a", "b") => no: two numbers, dates or times
        7 % "a" => no: Cannot combine Int and Text
        "a" % 2 => no: Cannot combine Text and Int
        "#,
        value,
    );
}

#[test]
fn numbers_read_from_text_are_whole_and_exact() {
    let read = |text: &str| {
        page(&format!(
            "let v = number({text})\nif v == none:\n    text \"none\"\nif v != none:\n    text \"{{v}}\""
        ))
        .map(|lines| lines.join(" "))
    };
    cases(
        r#"
        "12" => 12
        " 12 " => 12
        "\t12\n" => 12
        "-12" => -12
        "+12" => none
        "- 12" => none
        "--12" => none
        "-" => none
        "" => none
        " " => none
        "007" => 7
        "-0" => 0
        "1 2" => none
        "1,200" => none
        "1.0" => none
        "1e3" => none
        "0x10" => none
        "١٢" => none
        "１２" => none
        "9007199254740991" => 9007199254740991
        "-9007199254740991" => -9007199254740991
        "9007199254740992" => none
        "-9007199254740992" => none
        "9223372036854775808" => none
        "-9223372036854775808" => none
        "99999999999999999999999999999999999999999999" => none
        12 => no: number(text)
        "#,
        read,
    );
}

#[test]
fn numbers_written_as_text_keep_their_digits() {
    cases(
        r#"
        decimal(1250, 2) => 12.50
        decimal(5, 2) => 0.05
        decimal(-5, 2) => -0.05
        decimal(0, 2) => 0.00
        decimal(-100, 2) => -1.00
        decimal(99999, 2) => 999.99
        decimal(100000, 2) => 1,000.00
        decimal(-125012345, 2) => -1,250,123.45
        decimal(9007199254740991, 6) => 9,007,199,254.740991
        decimal(5, 1) => 0.5
        decimal(5, 0) => no: from 1 to 6
        decimal(5, 7) => no: from 1 to 6
        decimal(5, -1) => no: from 1 to 6
        decimal("5", 2) => no: Use decimal(cents, 2). This gives it Text, Int. `read_decimal(text, 2)` reads an amount from a text.
        pad(7, 2) => 07
        pad(-7, 2) => -07
        pad(0, 3) => 000
        pad(123, 2) => 123
        pad(-123, 2) => -123
        pad(7, 18) => 000000000000000007
        pad(7, 0) => no: from 1 to 18
        pad(7, 19) => no: from 1 to 18
        "#,
        value,
    );
}

#[test]
fn days_follow_the_calendar() {
    cases(
        r#"
        2024-02-29 + 365 => 2025-02-28
        2024-02-29 + 366 => 2025-03-01
        2024-02-28 + 1 => 2024-02-29
        2023-02-28 + 1 => 2023-03-01
        2000-02-28 + 1 => 2000-02-29
        1900-02-28 + 1 => 1900-03-01
        1 + 2026-12-31 => no: Cannot combine Int and Date
        2026-01-01 - 1 => 2025-12-31
        2024-02-29 - 2023-02-28 => 366
        2026-01-01 - 2026-07-31 => -211
        2026-01-01 - 2026-01-01 => 0
        2023-02-29 => no: There is no 2023-02-29
        2100-02-29 => no: There is no 2100-02-29
        2026-13-01 => no: There is no 2026-13-01
        2026-00-10 => no: There is no 2026-00-10
        0000-01-01 => no: There is no 0000-01-01
        0001-01-01 - 1 => no: from the year 1 to the year 9999
        9999-12-31 + 1 => no: from the year 1 to the year 9999
        9999-12-31 - 0001-01-01 => 3652058
        0001-01-01 - 9999-12-31 => -3652058
        0001-01-01 + 3652058 => 9999-12-31
        9999-12-31 - 3652058 => 0001-01-01
        2026-07-31 + 9007199254740991 => no: from the year 1 to the year 9999
        2026-07-31 - 9007199254740991 => no: from the year 1 to the year 9999
        2026-07-31 + 2026-07-31 => no: column 24: Near `+`: In T: Put a number after `+`, not another Date
        2026-07-31 * 2 => no: Cannot combine Date and Int
        5 - 2026-07-31 => no: Cannot combine Int and Date
        -2026-07-31 => no: Only a number can have a `-` before it, and this is Date
        -> 3 => no: Near `->`: In T: Something is missing before the arrow
        2026-07-31 < 2026-08-01 => true
        0999-12-31 < 1000-01-01 => true
        2026-07-31 == 2026-07-31 => true
        2026-07-31 < 2026-07-31T00:00 => no: Cannot combine Date and DateTime
        today() => 2026-12-24
        today() - 2026-12-24 => 0
        "#,
        value,
    );
}

#[test]
fn minutes_stay_within_a_day_and_moments_do_not() {
    cases(
        r#"
        14:05 + 60 => 15:05
        14:05 - 15 => 13:50
        23:58 + 1 => 23:59
        23:59 + 1 => no: past midnight
        00:00 - 1 => no: past midnight
        00:00 + 9007199254740991 => no: past midnight
        14:05 - 15:06 => -61
        24:00 => no: There is no 24:00
        09:60 => no: There is no 09:60
        9:00 => no: as in 09:00
        2026-07-31T14:05 + 1440 => 2026-08-01 14:05
        2026-12-31T23:59 + 1 => 2027-01-01 00:00
        2024-02-28T23:59 + 1 => 2024-02-29 00:00
        2026-07-31T14:05 - 2026-07-30T14:06 => 1439
        2026-07-30T14:06 - 2026-07-31T14:05 => -1439
        0001-01-01T00:00 - 1 => no: from the year 1 to the year 9999
        9999-12-31T23:59 + 1 => no: from the year 1 to the year 9999
        2026-07-31T14:05 + 9007199254740991 => no: from the year 1 to the year 9999
        2026-07-31T24:00 => no: There is no 2026-07-31T24:00
        2026-07-31T14:05:09 => 2026-07-31 14:05
        2026-07-31T14:05:00 == 2026-07-31T14:05 => true
        2026-07-31T14:05:09 > 2026-07-31T14:05 => true
        format(2026-07-31T14:05:59 + 1, "H:mm:ss") => 14:06:59
        2026-07-31T14:05:60 => no: There is no 2026-07-31T14:05:60
        now() => 2026-12-24 09:00
        now() - 2026-12-23T09:00 => 1440
        seconds(2026-07-31T14:05:09, 2026-07-31T14:07) => 111
        seconds(2026-07-31T14:07, 2026-07-31T14:05:09) => -111
        seconds(0001-01-01T00:00, 9999-12-31T23:59:59) => 315537897599
        seconds(now(), now() + 1) => 60
        seconds(14:05, 14:07) => no: seconds(from, to) for how many there are from one DateTime to another
        seconds(now() - 2026-07-31T14:05) => no: seconds(from, to)
        second(now()) => no: Write `seconds(started, now())` for how many went by
        add_seconds(now(), 30) => no: check `seconds(started, now()) < 30`
        read_datetime("2026-07-31T14:05") => no: Write `datetime(read_date(day) ?? today(), read_time(hour) ?? 00:00)`
        read_time("14:05:09") ?? 00:00 => 00:00
        "#,
        value,
    );
}

#[test]
fn parts_of_a_date_and_back() {
    cases(
        r#"
        year(0001-01-01) => 1
        month(2026-07-31) => 7
        day(2026-07-31T10:00) => 31
        weekday(2026-12-21) => 1
        weekday(2026-12-27) => 7
        weekday(1969-12-31) => 3
        weekday(0001-01-01) => 1
        weekday(2000-02-29) => 2
        hour(now()) => 9
        hour(00:30) => 0
        minute(14:05) => 5
        hour(2026-01-01) => no: hour(
        day(14:05) => no: day(
        date(2024, 2, 29) => 2024-02-29
        date(2026, 2, 29) => no: no such date
        date(0, 1, 1) => no: no such date
        date(2026, -1, 1) => no: no such date
        date(2026, 1, 9007199254740991) => no: no such date
        date(9007199254740991, 1, 1) => no: no such date
        date(-9007199254740991, 12, 31) => no: no such date
        date(now()) => 2026-12-24
        time(now()) => 09:00
        time(23, 59) => 23:59
        time(24, 0) => no: no such time
        time(1, -1) => no: no such time
        time(9007199254740991, 9007199254740991) => no: no such time
        datetime(2026-07-31, 14:05) => 2026-07-31 14:05
        datetime(14:05, 2026-07-31) => no: datetime(
        max(2026-01-01, 2026-01-02) => 2026-01-02
        max(14:00, 13:59) => 14:00
        min(now(), 2026-01-01T00:00) => 2026-01-01 00:00
        add_months(2026-01-31, 1) => 2026-02-28
        add_months(2024-01-31, 1) => 2024-02-29
        add_months(2024-02-29, 12) => 2025-02-28
        add_months(2024-02-29, 48) => 2028-02-29
        add_months(2026-01-31, -11) => 2025-02-28
        add_months(2026-12-15, 1) => 2027-01-15
        add_months(2026-01-15, -1) => 2025-12-15
        add_months(2026-01-31T10:00, 1) => 2026-02-28 10:00
        add_months(9999-12-01, 1) => no: from the year 1 to the year 9999
        add_months(0001-01-01, -1) => no: from the year 1 to the year 9999
        add_months(2026-01-31, 9007199254740991) => no: from the year 1 to the year 9999
        add_months(2026-01-31, -9007199254740991) => no: from the year 1 to the year 9999
        "#,
        value,
    );
}

#[test]
fn a_pattern_says_how_a_date_reads() {
    cases(
        r#"
        format(2026-07-05, "dddd, D MMMM YYYY") => Sunday, 5 July 2026
        format(2026-07-05, "ddd DD MMM YY") => Sun 05 Jul 26
        format(2026-07-05, "YYYY-MM-DD") => 2026-07-05
        format(2026-07-05, "M/D") => 7/5
        format(0001-01-01, "YYYY YY") => 0001 01
        format(2026-07-05, "D. MMM. 'YY") => 5. Jul. '26
        format(2026-07-05, "日 D") => no: Unknown `日` in a pattern
        format(14:05, "h:mm a") => 2:05 pm
        format(00:05, "h:mm A") => 12:05 AM
        format(12:00, "hh:mm a") => 12:00 pm
        format(09:30, "HH.mm H") => 09.30 9
        format(now(), "D MMM HH:mm:ss") => 24 Dec 09:00:00
        format(2026-07-05, "Due D MMM") => no: Unknown `u` in a pattern
        format(2026-07-05, "DDD") => Sun
        format(2026-07-05, "YYY") => no: pattern
        format(2026-07-05, "H") => no: A date has no `H`
        format(14:05, "D") => no: A time has no `D`
        format(5, "D") => no: format(
        "{wrap("Due ")}{format(2026-07-05, "D MMM")}" => <Due >5 Jul
        "#,
        value,
    );
}

#[test]
fn text_functions_know_more_than_ascii() {
    cases(
        r#"
        lower("ÀÉ ΑΣ SS") => àé ας ss
        upper("straße é") => STRASSE É
        trim("  a b \t\n") => a b
        trim("\u00a0a\u2003") => a
        contains("Straße", "ß") => true
        contains("Straße", "SS") => false
        contains("a", "") => true
        contains("", "a") => false
        contains([1, 2], 2) => true
        contains(["a"], "b") => false
        contains([1], "a") => no: contains(
        starts_with("éa", "é") => true
        starts_with("e\u0301a", "é") => false
        ends_with("aé", "é") => true
        ends_with("é", "aé") => false
        replace("aaa", "aa", "b") => ba
        replace("aXbX", "X", "") => ab
        replace("abc", "", "-") => no: needs a text to look for
        replace("a", lower(""), "b") => no: needs a text to look for
        split("a,b,,c", ",") => ["a","b","","c"]
        split("", ",") => [""]
        split(",", ",") => ["",""]
        split("aXXb", "X") => ["a","","b"]
        split("é-ü", "-") => ["é","ü"]
        split("a\r\nb\n", "\n") => ["a","b",""]
        split("aé日", "") => ["a","é","日"]
        split("ab", lower("")) => ["a","b"]
        split("", "") => []
        len(split("日本é", "")) => 3
        join(split("a b c", " "), "-") => a-b-c
        len("日本é") => 3
        slice("Maya", 1) => aya
        slice("Maya", 1, 3) => ay
        slice("Maya", 0, 9) => Maya
        slice("Maya", -2) => ya
        slice("Maya", -9, -2) => Ma
        slice("Maya", 0, -1) => May
        slice("Maya", 3, 1) =>
        slice("Maya", 9) =>
        slice("", 0, 1) =>
        slice("日本é", 1, 2) => 本
        slice("Maya", -9007199254740991, 9007199254740991) => Maya
        upper(slice("maya", 0, 1)) + slice("maya", 1) => Maya
        slice("Maya") => no: Use slice(text or list, start, end). This gives it Text
        slice("Maya", "a") => no: This gives it Text, Text
        slice("Maya", number("1")) => no: Say what to use then with `??`
        "a" < "b" => no: `<` compares two numbers, dates or times, and this is Text
        "#,
        value,
    );
}

#[test]
fn a_list_gives_the_items_it_has() {
    cases(
        r#"
        [1, 2][0] => 1
        [[1], [2, 3]][1][1] => 3
        split("a b", " ")[1] => b
        [1, 2][2] => no: There is no item 2 in a list of 2. The first is 0.
        [1, 2][-1] => no: Items count from 0. `last(list)` gives the last one
        [1, 2][1 - 2] => no: There is no item -1 in a list of 2
        split("", ",")[1] => no: There is no item 1 in a list of 1
        [1, 2]["a"] => no: An item has a number and no name, as in `cells[0]` for the first one.
        [1, 2][lower("a")] => no: Expected Int, got Text
        [1, 2][0:1] => no: Write `slice(list, 0, 3)`
        [1, 2][:1] => no: Write `slice(list, 0, 3)`
        slice([1, 2, 3], 1) => [2,3]
        slice([1, 2, 3], 0, 2) => [1,2]
        slice([1, 2, 3], -1) => [3]
        slice([1, 2, 3], 5) => []
        slice(split("a,b", ","), 0, 1) + ["c"] => ["a","c"]
        first([1, 2]) ?? 0 => 1
        last([1, 2]) ?? 0 => 2
        first(slice([1], 1)) ?? 7 => 7
        last(split("a b", " ")) ?? "" => b
        first(slice([1], 1)) == none => true
        first([1]) => no: v can be none
        [1, 2][1 - 1 : 1] => no: Write `slice(list, 0, 3)`
        first("abc") => no: Use first(list). For a text, write slice(text, 0, 1). This gives it Text
        last("abc") => no: For a text, write slice(text, -1)
        "abc"[0] => no: Only a list has items. For a part of a text, write `slice(text, 0, 3)`. It counts from 0 and leaves the end out.
        5[0] => no: Only a list has items
        [] => no: Say what an empty list holds
        "#,
        value,
    );
}

#[test]
fn lists_that_are_sorted_and_counted() {
    cases(
        r#"
        sorted([3, -1, 2]) => [-1,2,3]
        sorted([3, -1, 2], desc) => [3,2,-1]
        sorted(split("b B a É e Z", " ")) => ["a","B","b","e","É","Z"]
        sorted(split("b B a É e Z", " "), desc) => ["Z","É","e","b","B","a"]
        sorted([2026-03-01, 2026-01-01]) => ["2026-01-01","2026-03-01"]
        sorted([true, false, true]) => [false,true,true]
        sorted([Kind.Mid, Kind.Zed, Kind.Apple]) => ["Zed","Apple","Mid"]
        sorted([Kind.Mid, Kind.Zed, Kind.Apple], desc) => ["Mid","Apple","Zed"]
        first(sorted([3, 1])) ?? 0 => 1
        slice(sorted([3, 1, 2]), 0, 2) => [1,2]
        sorted("abc") => no: Use sorted(list) for a list of numbers, texts, dates or values of an enum.
        sorted([[1]]) => no: This gives it Vec<Vec<Int>>
        sorted(tally([1])) => no: This gives it Vec<Tally<Int>>
        sorted([Trip { on: none, note: none }]) => no: has no order
        sorted([3], asc) => no: sorted(list, desc) begins with the highest
        sorted([3] desc) => no: sorted(list, desc) begins with the highest
        sorted([3], reverse: true) => no: sorted(list, desc) begins with the highest
        sorted([1], 2) => no: sorted(list, desc) begins with the highest
        len(tally(split("a b a c b a", " "))) => 3
        tally(split("a b a c b a", " "))[0].item => a
        tally(split("a b a c b a", " "))[0].count => 3
        tally(split("c b a", " "))[0].item => c
        tally([2, 1, 2])[1].item + 1 => 2
        tally([Kind.Mid, Kind.Mid])[0].item => Mid
        len(slice(tally([1, 2, 3]), 0, 2)) => 2
        tally([1])[0].name => no: Tally<Int> has no `name`. It has item, count.
        tally("a") => no: as in `for one in tally(words):` with `one.item` and `one.count`. This gives it Text
        repeat("ab", 3) => ababab
        "[{repeat("-", 0)}{repeat("-", -5)}]" => []
        repeat("ab", 1000000) => no: Text limit exceeded
        repeat("ab", 9007199254740991) => no: Text limit exceeded
        repeat(3, "a") => no: Use repeat(text, count). This gives it Int, Text
        "=" * 10 => no: Cannot combine Text and Int. Write `repeat(text, 3)` for the same text three times.
        "[{pad_left("é7", 4)}]" => [  é7]
        "[{pad_left(7, 4)}]" => [   7]
        "[{pad_right("7", 4)}]" => [7   ]
        "[{pad_right("12345", 4)}]" => [12345]
        "[{pad_left("7", -4)}]" => [7]
        pad_left("a", 1048577) => no: Text limit exceeded
        pad_left("a", 9007199254740991) => no: Text limit exceeded
        ljust("a", 3) => no: Write `pad_left(text, 10)` or `pad_right(text, 10)` for spaces, and `pad(number, 2)` for 07.
        most_common([1]) => no: Write `for one in tally(names):`.
        set([1]) => no: Write `for one in tally(names):`.
        sort([1]) => no: Write `sorted(names)` or `sorted(names, desc)` for a list.
        [1].sorted() => no: sorted is a function. Write sorted([1])
        "#,
        value,
    );
    let shown = |body: &str| page(body).map(|lines| lines.join(" "));
    cases(
        r#"
        for one in tally(split(lower("a B b"), " ")): | ~text "{one.item} {one.count}" => b 2 a 1
        var all = "" | for r in t: | ~all += "{r.n} " | for one in slice(tally(split(trim(all), " ")), 0, 2): | ~text "{one.item} x{one.count}" => 5 x2 3 x2
        let one = first(tally([1, 1])) | if one != none: | ~text "{one.item} {one.count}" => 1 2
        for name in sorted(split("b a", " ")): | ~text name => a b
        for name in split("b a", " ") by name: | ~text name => no: Sort a list first, as in `for name in sorted(names)`
        "#,
        |text: &str| shown(&text.replace(" | ", "\n").replace('~', "    ")),
    );
}

#[test]
fn rows_come_in_the_order_that_was_asked_for() {
    let read = |loop_: &str| {
        page(&format!("for r in t {loop_}:\n    text \"{{r.id}}\"")).map(|lines| lines.join(" "))
    };
    cases(
        r#"
        by n => 4 2 5 1 3
        by n desc => 3 1 5 2 4
        by d => 3 1 5 2 4
        by d desc => 5 1 3 4 2
        by s => 3 2 1 4 5
        by s desc => 5 4 1 2 3
        by k => 2 5 3 4 1
        by k desc => 1 4 3 5 2
        by o => 3 2 5 1 4
        by o desc => 5 2 3 4 1
        by n, s => 4 2 5 3 1
        by n, s desc => 4 5 2 1 3
        by n desc, s desc => 1 3 5 2 4
        by k, n desc => 5 2 3 4 1
        by id desc => 5 4 3 2 1
        where r.n > 3 => 1 3
        where r.n > 3 by s => 3 1
        where r.d != none by r.d desc, r.n => 5 1 3
        where not (r.d == none) => 1 3 5
        where r.k == Kind.Zed => 2 5
        where r.o == none => 1 4
        where false =>
        where r.n => no: Expected Bool
        where n > 3 => no: Unknown value n
        by d where r.n > 3 => no: Place `where` before `by`
        by n, n => no: n is already part of the order
        by missing => no: t has no column `missing`. It has id, n, s, d, k, o.
        by n asc => no: Write `desc` for the other way round
        order by n => no: where … by …
        by n > 3 desc => no: Write `r.n` in what is worked out for each row, as in `by r.n > …`
        by d ?? today(), n => no: as in `by r.d ?? …`
        by r.n > 3 desc => 3 1 5 4 2
        by 0 - r.n => 1 3 2 5 4
        by -r.n => 1 3 2 5 4
        by (r.n % 2), r.n desc => 4 3 1 5 2
        by r.n % 2, s => 4 3 2 1 5
        by len(r.s) desc, n => 4 2 5 1 3
        by upper(r.s) => 3 1 2 4 5
        by wrap(r.s) desc => 5 4 1 2 3
        by r.d ?? today() => 3 1 5 2 4
        by may(r.d) => 3 1 5 2 4
        by may(r.d) desc => 5 1 3 4 2
        where r.d != none by plain(r.d) desc => 5 3 1
        where r.d != none by plain(r.d) limit 2 => 1 3
        by r.k == Kind.Zed desc, k => 2 5 3 4 1
        by u.count(n: r.n) desc, s => 3 2 1 4 5
        by today() - (r.d ?? today()) => 2 4 1 5 3
        by not (r.d == none), r.id desc => 4 2 5 3 1
        by r => no: t has no column `r`. It has id, n, s, d, k, o.
        by len(r) => no: r is a row. Name one of its columns, as in `r.id`.
        by plain(r.d) => no: r.d can be none
        by split(r.s, "") => no: Vec<Text> has no order
        by later(r.s) => no: Unknown value later
        by r.missing => no: t has no column `missing`. It has id, n, s, d, k, o.
        by desc r.n => no: Write `desc` after it, as in `by due desc`
        by r.n descending => no: Write `desc` for the other way round
        where r.d > 2026-02-01 => no: r.d can be none
        "#,
        read,
    );
}

#[test]
fn counting_and_adding_take_conditions() {
    cases(
        r#"
        t.count() => 5
        t.count(n: 5) => 2
        t.count(n > 3) => 2
        t.count(n > 3, s: "a") => 1
        t.count(d: none) => 2
        t.count(d == none) => 2
        t.count(d != none) => 3
        t.count(d < 2026-02-01) => 1
        t.count(d >= 2026-01-01) => 3
        t.count(o: Kind.Zed) => 1
        t.count(o != Kind.Zed) => 4
        t.count(n == 5 + 1 - 1) => 2
        t.sum(n) => 15
        t.sum(n, n > 0) => 16
        t.sum(n, k: Kind.Zed, d: none) => 3
        t.sum(n, s: "zz") => 0
        t.sum(s) => no: Expected an Int field
        t.sum(d) => no: Expected an Int field
        t.count(n > 3 and s: "a") => no: Put a comma between conditions
        t.count(s < "b") => no: `<` compares two numbers, dates or times, and this is Text
        t.count(k < Kind.Mid) => no: `<` compares two numbers
        t.count(d < none) => no: Expected Date, got none
        t.count(n > id) => no: id is a column of t, and this looks at one value. Go through them, as in `for one in t where one.n > one.id:`.
        t.sum(n, s: s) => no: as in `for one in t where one.s == one.s:`
        t.count(id: n + 1) => no: n is a column of t
        t.count(missing: 1) => no: In T: t has no column `missing`. It has id, n, s, d, k, o.
        "#,
        value,
    );
    // A row can have the name of a column.
    let rows = page("for n in t where n.n > 3:\n    text \"{t.count(n: n.n, id < n.id)}\"");
    assert_eq!(rows.unwrap(), ["0", "1"]);
}

#[test]
fn a_var_changes_and_a_let_does_not() {
    let read = |body: &str| {
        let body = body.replace(" | ", "\n").replace("~", "    ");
        page(&body).map(|lines| lines.join(" "))
    };
    cases(
        r#"
        var x = 1 | x = x + 1 | text "{x}" => 2
        var x = 1 | for r in t: | ~x += r.n | text "{x}" => 16
        var x = 1 | if x == 1: | ~x = 5 | else: | ~x = 6 | text "{x}" => 5
        var x = 1 | if x == 1: | ~if x == 1: | ~~x -= 5 | text "{x}" => -4
        var x = "a" | x += "b" | text x => ab
        var x = [1] | x += [2] | text "{x}" => [1,2]
        var x: Vec<Int> = [] | for i in [1, 2, 3]: | ~x += [i * i] | text "{x}" => [1,4,9]
        var d = 2026-01-01 | d += 1 | d -= 3 | text "{d}" => 2025-12-30
        var a = 1 | let b = a | a = 5 | text "{a} {b}" => 5 1
        var last = 0 | for r in t where r.n > 0 by n: | ~last = r.n | text "{last}" => 5
        let x: Text? = "a" | if x != none: | ~text x => a
        let x = 1 | x = 2 | text "a" => no: x keeps its first value. Declare it with `var`
        y = 2 | text "a" => no: Unknown value y. Declare it first with `var y = …`
        y += 2 | text "a" => no: Unknown value y. Declare it first
        for i in [1]: | ~i = 3 | text "a" => no: i keeps its first value
        var x = 1 | x = "a" | text "a" => no: Expected Int, got Text
        var x = 1 | x += "a" | text "a" => no: Cannot combine Int and Text
        var x = "a" | x -= "b" | text "a" => no: `-` calculates with numbers, and this is Text
        var d = 2026-01-01 | d -= 2026-01-01 | text "a" => no: Put a number after `-=`, not another Date
        if true: | ~var x = 1 | x = 2 | text "a" => no: Unknown value x
        var x = 1 | var x = 2 | text "a" => no: There is a `x` here already. Choose another name, or write `x = …`
        var x = 1 | let x = 2 | text "a" => no: There is a `x` here already. Choose another name, or write `x = …`
        var r = t.get(1) | text r.s => no: Use `let` for r
        var x = none | text "a" => no: Say what x can be, as in `x: Date? = none`
        var x = [] | text "a" => no: Say what an empty list holds
        var x: Int = "a" | text "a" => no: Expected Int, got Text
        "#,
        read,
    );
}

#[test]
fn a_value_without_a_name_has_its_fields() {
    let trip = |on: &str| format!("Outer {{ trip: none, sure: Trip {{ on: {on}, note: \"a\" }} }}");
    let show = |line: &str| {
        let all = format!("[{}, {}]", trip("none"), trip("2026-03-01"));
        let some = format!("let all = {all} | let k = 1 | ");
        let line = line.replace("ONE", &trip("2026-01-01"));
        let line = line.strip_prefix("value ").map_or(line.clone(), |value| {
            format!("let v = {value} | text \"{{v}}\"")
        });
        lines(&(some + &line))
    };
    cases(
        r#"
        value all[1].sure.on ?? today() => 2026-03-01
        value all[k * 2 - 2].sure.on ?? today() => 2026-12-24
        value all[k].sure.on == 2026-03-01 and not (all[0].sure.on != none) => true
        value [k, 2][0] + [3][0] * 2 => 7
        value (ONE).sure.note ?? "" => a
        value (ONE).sure.on == none => false
        value (first(all) ?? ONE).sure.on == none => true
        value (all[0].trip ?? all[1].sure).on ?? today() => 2026-03-01
        value slice(all, 1)[0].sure.on == all[1].sure.on => true
        text "{all[1].sure.on ?? today()} {split("a,b", ",")[k]}" => 2026-03-01 b
        for one in all: | ~text "{[one][0].sure.on ?? today()}" => 2026-12-24 2026-03-01
        for part in split([["a b"]][0][0], " "): | ~text part => a b
        for r in t where r.d == all[1].sure.on by id: | ~text "{r.id}" => 1 5
        text "{t.count(d: all[1].sure.on)} {t.count(d < all[1].sure.on ?? today())}" => 2 1
        var day = today() | day = all[1].sure.on ?? day | text "{day}" => 2026-03-01
        value all[2].sure.on => no: can be none
        text "{all[2].sure.on == none}" => no: There is no item 2 in a list of 2
        "#,
        show,
    );
    cases(
        r#"
        value all[1].sure.when => no: Trip has no `when`. It has on, note.
        value all[1].shure => no: Outer has no `shure`. Did you mean `sure`?
        value all[1].trip.on => no: trip can be none. Say what to use then with `??` and put brackets around both, or give it a name with `let`
        value first(all).sure => no: This can be none. Say what to use then with `??` and put brackets around both
        value all[1].sure.on + 1 => no: This can be none. Say what to use then with `??`
        value all[1].length => no: Outer has no `length`. It has trip, sure.
        value wrap("a").length => no: Give this a name with `let` first. Write `len(name)`.
        value [1].length => no: Write `len(name)`
        value [k][0].lower() => no: lower is a function. Write lower([k][0])
        value [k][0].sure => no: Give this a name with `let` first
        "#,
        show,
    );
    keeps(
        "spark",
        r#"
        var n2 = 1 | n2 += [n ?? 1, 2][n2] * 3 | n2 -= [n2][0] => fine
        let all = [Trip { on: x, note: none }] | KEEP(all[0].on ?? today()) => fine
        let all = [Trip { on: x, note: none }] | KEEP(all[0].on) => no: This can be none
        let all = [Trip { on: x, note: none }] | if all[0].on != none: | ~KEEP(all[0].on) => no: This can be none
        let all = [Trip { on: x, note: none }] | all[0].on = y => no: Unknown statement or table `all`. An item of a list can't change by itself.
        var s = Trip { on: x, note: none } | s.on = y => no: One part of s can't change by itself. Write all of it, as in `s = Trip { … }` for a `var`.
        let s = Outer { trip: none, sure: Trip { on: x, note: none } } | KEEP(s.trip.on ?? today()) => no: s.trip can be none. Check it first, as in `if s.trip != none`.
        let s = Outer { trip: none, sure: Trip { on: x, note: none } } | KEEP(s.sure.off) => no: Unknown value s.sure.off. Trip has no `off`. It has on, note.
        "#,
    );
}

/// Compile these lines as the body of a spark, a function or a page.
fn checks(place: &str, body: &str) -> Result<String, String> {
    let body = indent(&body.replace(" | ", "\n").replace('~', "    "));
    let page = "\npage \"T\":\n    needs t.read\n";
    let source = match place {
        "spark" => format!(
            "{APP}\npub(web) spark go(x: Date?, y: Date?, ok: Bool, list: Vec<Date>, n: Int?):\n    needs t.write, u.write\n{body}{page}    text \"a\"\n"
        ),
        "fn" => format!(
            "{APP}\nfn go(x: Date?, y: Date?, ok: Bool) -> Date:\n{body}{page}    text \"a\"\n"
        ),
        _ => format!("{APP}{page}{body}"),
    };
    compile(&source)
        .map(|_| "fine".into())
        .map_err(|error| format!("{error:#}"))
}

/// `KEEP(x)` stores x in a column that can't be none.
fn keeps(place: &str, text: &str) {
    cases(text, |body| {
        let body = body
            .replace("KEEP(", "u.insert(n: 1, d: ")
            .replace("NOTHING", "u.delete(1)");
        checks(place, &body)
    });
}

#[test]
fn a_missing_value_is_checked_before_it_is_used() {
    keeps(
        "spark",
        r#"
        KEEP(x) => no: x can be none. Check it first, as in `if x != none`.
        if x != none: | ~KEEP(x) => fine
        if none != x: | ~KEEP(x) => fine
        if x == none: | ~KEEP(x) => no: x can be none
        if x == none: | ~NOTHING | else: | ~KEEP(x) => fine
        if x != none: | ~NOTHING | else: | ~KEEP(x) => no: x can be none
        if x != none: | ~NOTHING | KEEP(x) => no: x can be none
        if not (x == none): | ~KEEP(x) => fine
        if not (x != none): | ~KEEP(x) => no: x can be none
        if not (not (x != none)): | ~KEEP(x) => fine
        if ok and x != none: | ~KEEP(x) => fine
        if ok or x != none: | ~KEEP(x) => no: x can be none
        if x == none or y == none: | ~NOTHING | else: | ~KEEP(x) | ~KEEP(y) => fine
        if x == none or ok: | ~NOTHING | else: | ~KEEP(x) => fine
        if x == none and y == none: | ~NOTHING | else: | ~KEEP(x) => no: x can be none
        if not (x == none or ok): | ~KEEP(x) => fine
        if not (x == none and ok): | ~KEEP(x) => no: x can be none
        if (ok and x != none) or (y != none and x != none): | ~KEEP(x) => no: x can be none
        if x != none and y != none or ok: | ~KEEP(x) => no: x can be none
        if x == none: | ~NOTHING | else if y == none: | ~KEEP(x) | else: | ~KEEP(y) => fine
        if x == none: | ~NOTHING | else if y == none: | ~KEEP(y) => no: y can be none
        if x == 2026-01-01: | ~KEEP(x) => no: x can be none
        let known = x != none | if known: | ~KEEP(x) => no: x can be none
        if x != none: | ~let z = x | KEEP(x) => no: x can be none
        for r in t: | ~if x == none: | ~~NOTHING | KEEP(x) => no: x can be none
        require x != none else "No" | KEEP(x) => fine
        require x != none and ok else "No" | KEEP(x) => fine
        require x != none or ok else "No" | KEEP(x) => no: x can be none
        require x != none else "No {x}" => no: x can be none
        require x == none else "Already {x}" => fine
        require x != none and x > 2026-01-01 else "No" => fine
        require x == none or x > 2026-01-01 else "No" => fine
        require x != none or x > 2026-01-01 else "No" => no: x can be none
        require x == none and x > 2026-01-01 else "No" => no: x can be none
        require x > 2026-01-01 and x != none else "No" => no: x can be none
        if x: | ~NOTHING => no: Expected Bool, got Date?
        if t.count(id != n) > 0: | ~NOTHING => no: n can be none
        if t.count(id == n) > 0: | ~NOTHING => no: n can be none
        if t.count(id: n) > 0: | ~NOTHING => no: n can be none
        if t.count(id > n) > 0: | ~NOTHING => no: n can be none
        if t.count(d != x, d == x, d: x) > 0: | ~NOTHING => fine
        if t.count(d < x) > 0: | ~NOTHING => no: x can be none
        let b: Bool? = ok | if not b: | ~NOTHING => no: b can be none
        let b: Bool? = ok | if ok and b: | ~NOTHING => no: b can be none
        let b: Bool? = ok | if b or ok: | ~NOTHING => no: b can be none
        let b: Bool? = ok | if b != none and b: | ~NOTHING => fine
        let s: Text? = "a" | if len(s) > 0: | ~NOTHING => no: s can be none
        "#,
    );
}

#[test]
fn a_missing_value_finds_no_way_around_the_check() {
    keeps(
        "spark",
        r#"
        u.update(1, d: none) => no: Expected Date, got none
        u.update(1, d: x) => no: x can be none
        u.delete(n) => no: n can be none
        let a = u.get(n) => no: n can be none
        let a = plain(x) => no: x can be none
        let a = plain(none) => no: Expected Date, got none
        let a = plain(d: x) => no: x can be none
        let a = may(none) => fine
        KEEP(may(x)) => no: give it a name with `let`
        if may(x) != none: | ~KEEP(may(x)) => no: give it a name with `let`
        let z = may(x) | if z != none: | ~KEEP(z) => fine
        let a: Date = x => no: x can be none
        let a: Date? = 2026-01-01 | KEEP(a) => no: a can be none
        let a = [x] => no: x can be none
        let a = [2026-01-01, x] => no: x can be none
        let a = [none] => no: A list can't hold none
        let a = list + [x] => no: x can be none
        let a: Vec<Date?> = list => no: Expected
        let a: Vec<Date?> = [] | KEEP(a[0]) => no: This can be none
        let a: Vec<Date?> = [] | for q in a: | ~KEEP(q) => no: q can be none
        let a = contains(list, x) => no: x can be none
        let a = min(x, 2026-01-01) => no: x can be none
        let a = x + 1 => no: x can be none
        let a = 1 + n => no: n can be none
        let a = -n => no: n can be none
        let a = list[n] => no: n can be none
        let a = x < y => no: x can be none
        let a = x == y => fine
        let a = "{x}" => no: x can be none
        let a = "{x + 1}" => no: x can be none
        let a = "{none}" => no: There is nothing to show for none
        let a = none => no: Say what a can be
        let a = none == none => no: never none
        let a = ok == none => no: That is always there
        let a = u.count(d: x) => no: x can be none
        let a = t.count(d: x) => fine
        let a = t.count(d < x) => no: x can be none
        let a: Date?? = none => no: 
        let s = Outer { trip: none, sure: none } => no: Expected Trip, got none
        let s = Outer { trip: none, sure: Trip { on: none, note: none } } | KEEP(s.sure.on) => no: s.sure.on can be none
        let s = Trip { on: x, note: none } | if s.on != none: | ~KEEP(s.on) => fine
        "#,
    );
}

/// A few lines on one, with `|` between them and `~` for a step further in.
fn lines(body: &str) -> Result<String, String> {
    page(&body.replace(" | ", "\n").replace('~', "    ")).map(|lines| lines.join(" "))
}

#[test]
fn another_value_stands_in_for_none() {
    cases(
        r#"
        let d = may(none) | text "{d ?? 2026-01-01}" => 2026-01-01
        let d = may(2026-02-02) | text "{d ?? 2026-01-01}" => 2026-02-02
        text "{may(none) ?? may(2026-03-03) ?? 2026-01-01}" => 2026-03-03
        text "{may(none) ?? may(none) ?? 2026-01-01}" => 2026-01-01
        text "{(may(none) ?? may(none)) ?? 2026-01-01}" => 2026-01-01
        let d = may(none) ?? may(none) | text "{d == none}" => true
        let d = may(none) ?? may(none) | text "{d}" => no: d can be none. Check it first, as in `if d != none`. Or say what to use then, as in `d ?? today()`.
        text "{(number("x") ?? 2) + 3}" => 5
        text "{number("x") ?? 2 + 3}" => 5
        text "{number("1") ?? 2 + 3}" => 1
        text "{number("1") ?? 2 + 3 < 4}" => true
        text "{4 < number("x") ?? 2 * 3}" => true
        text "{number("x") ?? 7 == 7 and not (number("x") ?? 7 == 8)}" => true
        text "{may(none) ?? today() + 14 > today() + 13}" => true
        text "{t.count(d < may(none) ?? 2026-02-01)} {t.count(d: may(none) ?? may(2026-01-01))}" => 1 1
        for r in t where (r.o ?? Kind.Mid) == Kind.Mid by id: | ~text "{r.id}{r.o ?? Kind.Mid}" => 1Mid 4Mid 5Mid
        for r in t where r.d ?? 2026-02-01 < 2026-03-01: | ~text "{r.id}" => 2 3 4
        var n = number("x") | n = n ?? 5 | text "{n ?? 6}" => 5
        var n = number("x") | for r in t: | ~n = (n ?? 0) + r.n | text "{n ?? 0}" => 15
        let s: Text? = none | text s ?? "nobody" => nobody
        let b: Bool? = none | if b ?? true: | ~text "yes" => yes
        let s: Trip? = none | text "{(s ?? Trip { on: none, note: "x" }) == Trip { on: none, note: "x" }}" => true
        text "{number("1") ?? 1 / 0}" => 1
        text "{number("x") ?? 1 / 0}" => no: Division by zero
        text "{min(number("x") ?? 4, 9)} {[number("x") ?? 4][0]} {wrap(text: may(none) ?? 2026-01-01 == 2026-01-01)}" => no: Expected Text, got Bool
        let n = number("x") ?? | ~4 | text "{n}" => 4
        "#,
        lines,
    );
    cases(
        r#"
        text "{5 ?? 6} {1 + (2 ?? 1 / 0)}" => 5 3
        text "{none ?? 6}" => no: This is always none. Write only what comes after `??`.
        let d = may(none) ?? none | text "a" => no: `?? none` changes nothing
        let d = may(none) ?? "2026-01-01" | text "a" => no: Both sides of `??` have one type. Expected Date, got Text. Write a date as 2026-07-31, without quotes.
        text "{may(none) ?? "never"}" => no: Both sides of `??` have one type, not Date and Text. To show other words for none, write `if … != none:` with an `else:`.
        let d = may(2026-01-05) | if d != none: | ~text "{d ?? today()}" => 2026-01-05
        let n = number("x") | text "{1 + n ?? 0}" => no: `??` takes everything on its left. Put brackets around the part it is for, as in `total + (cents ?? 0)`.
        let n = number("x") | text "{-n ?? 0}" => no: Put brackets around the part it is for
        let b: Bool? = none | if not b ?? true: | ~text "a" => no: Put brackets around the part it is for
        let b: Bool? = none | if b or true: | ~text "a" => no: b can be none. Check it first, as in `if b != none`. Or say what to use then, as in `b ?? false`.
        let k: Kind? = none | text "{k}" => no: as in `k ?? Kind.Zed`.
        var d = may(none) | text "{d}" => no: check that for none. Or say what to use then, as in `d ?? today()`.
        text "{may(none)}" => no: This can be none. Say what to use then with `??`, or give it a name with `let`
        let d = may(none) ? 1 : 2 | text "a" => no: Unknown operator `?`
        "#,
        lines,
    );
}

#[test]
fn letters_with_an_accent_stay_with_their_letter() {
    // Each list is in order, and the rows start the other way round.
    for list in [
        &["Anna", "Émile", "Emma", "Zoë"][..],
        // Accents decide between the same letters, and then capitals do.
        &["Emile", "emile", "Émile", "émile", "Emiles"],
        &["cote", "coté", "côte", "côté"],
        // An accent of its own character is the same one.
        &["Emil", "E\u{301}mile", "Émile", "Emilie"],
        &["Łódź", "Lodz 2", "Lublin"],
        &[
            "Æsop", "Afra", "Øre", "Oscar", "Straße", "Strasze", "Þor", "Tiger",
        ],
        &["Istanbul", "İstanbul", "Izmir"],
        &["Nguyễn", "Nha"],
        &["", " ", "1", "2", "a", "z", "Ω", "я", "日本"],
    ] {
        let source = "app Names\n\ntable t { id: Int, s: Text }\n\npage \"Names\":\n    needs t.read\n    for r in t by s:\n        text \"[{r.s}]\"\n    for r in t by s desc:\n        text \"[{r.s}]\"\n";
        let program = compile(source).unwrap();
        let rows = list.iter().rev().enumerate();
        let rows: Vec<_> = rows.map(|(id, s)| json!({"id": id, "s": s})).collect();
        let seed = program.seed(&json!({ "t": rows }).to_string()).unwrap();
        let grants = program.grants();
        let player = Player::new(program, seed, grants).unwrap();
        let frame = player.play(Request::default(), "web").unwrap();
        let sorted = list.iter().chain(list.iter().rev());
        let sorted: Vec<_> = sorted.map(|name| format!("[{name}]")).collect();
        assert_eq!(frame.projection.evidence(), sorted);
    }
}

#[test]
fn a_table_knows_its_lowest_and_highest_value() {
    cases(
        r#"
        text "{t.min(n) ?? 0} {t.max(n) ?? 0} {t.max(id) ?? 0}" => -1 5 5
        text "{t.min(d) ?? today()} {t.max(d) ?? today()}" => 2026-01-01 2026-03-01
        text "{t.max(n, k: Kind.Zed) ?? 0} {t.min(n, n > 0, id != 2) ?? 0}" => 3 3
        text "{t.max(d, d < 2026-02-01) ?? today()}" => 2026-01-01
        text "{t.max(n, n > 100) == none} {t.min(d, d: none) == none} {t.max(d, d > 2027-01-01) == none}" => true true true
        text "{(t.max(id, n: 5) ?? 0) + 1}" => 4
        let newest = t.max(d) | if newest != none: | ~text "{today() - newest}" => 298
        for r in t where r.n == (t.max(n) ?? 0): | ~text "{r.id}" => 1 3
        text "{t.max(n)}" => no: This can be none. Say what to use then with `??`
        text "{t.max(n) + 1}" => no: This can be none
        text "{t.max(s) ?? ""}" => no: s is Text. To get one row in order, write `for found in t by s desc limit 1`
        text "{t.min(o)}" => no: `for found in t by o limit 1`
        text "{t.min(x)}" => no: t has no column `x`. It has id
        text "{t.min()}" => no: Name a column, as in `t.min(cents)`
        text "{t.sum()}" => no: Name a column, as in `t.sum(cents)`
        text "{t.min(n: 5)}" => no: Name a column, as in `t.min(cents)`
        text "{t.sum(n == 5)}" => no: Name a column, as in `t.sum(cents)`
        text "{t.min(n, 5)}" => no: Begin a condition with a column
        text "{t.avg(n)}" => no: `get`, `find`, `count`, `sum`, `min` and `max`
        "#,
        lines,
    );
}

#[test]
fn a_table_finds_the_first_row_that_fits() {
    cases(
        r#"
        text "{t.find(n: 5) ?? 0} {t.find(n: 3) ?? 0} {t.find(n > 3, id > 1) ?? 0}" => 1 2 3
        text "{t.find(n: 100) == none} {t.find(d: none) ?? 0} {t.find(k: Kind.Zed) ?? 0}" => true 2 2
        let id = t.find(n: 5) | if id != none: | ~let r = t.get(id) | ~text r.s => b
        for r in t where r.id == (t.find(n: 5) ?? 0): | ~text "{r.id}" => 1
        text "{t.find(n: 5)}" => no: This can be none. Say what to use then with `??`
        let r = t.get(t.find(n: 5)) => no: can be none
        text "{t.find() ?? 0}" => no: Say which row, as in `t.find(n: …)`. The first one of all is `t.min(id)`.
        text "{t.find(1) ?? 0}" => no: `find` looks for a row by what is in its columns, as in `t.find(n: …)`. The row with an ID is `t.get(id)`.
        let r = t.findOne(1) => no: `t.get(id)` is the row with this ID. `t.find(name: …)` gives the ID of the first row that fits, or none.
        let r = t.by_id(1) => no: Write `let found = t.get(id)`.
        "#,
        lines,
    );
}

#[test]
fn a_loop_takes_only_so_many_rows() {
    cases(
        r#"
        for r in t limit 2: | ~text "{r.id}" => 1 2
        for r in t limit 9: | ~text "{r.id}" => 1 2 3 4 5
        for r in t limit 0: | ~text "{r.id}" =>
        for r in t by id desc limit 2: | ~text "{r.id}" => 5 4
        for r in t by id, n limit 2: | ~text "{r.id}" => 1 2
        for r in t where r.n > 1 limit 1 + 1: | ~text "{r.id}" => 1 2
        for r in t where r.n > 1 by n, id desc limit 3: | ~text "{r.id}" => 5 2 3
        for r in t by s limit 3: | ~text "{r.id}" => 3 2 1
        for r in t by d desc limit 1: | ~text "{r.id}" => 5
        for r in t where r.n > 100 limit 1: | ~text "{r.id}" =>
        for r in t limit 1: | ~for q in t by id desc limit r.id + 1: | ~~text "{q.id}" => 5 4
        var n = 2 | for r in t limit n: | ~n += 1 | ~text "{r.id}" => 1 2
        for r in t where r.id != 2 limit t.count(n: 5): | ~text "{r.id}" => 1 3
        for r in t limit 9007199254740991: | ~text "{r.id}" => 1 2 3 4 5
        for r in t limit number("x") ?? 1: | ~text "{r.id}" => 1
        for r in t where 6 / (r.id - 3) < 9 limit 2: | ~text "{r.id}" => 1 2
        for r in t where 6 / (r.id - 3) < 9 limit 3: | ~text "{r.id}" => no: Division by zero
        for r in t where 6 / (r.id - 3) < 9 by n limit 2: | ~text "{r.id}" => no: Division by zero
        for r in t where 6 / (r.id - 1) < 9 limit 0: | ~text "{r.id}" =>
        for r in t limit 1 - 2: | ~text "{r.id}" => no: `limit` is how many rows to take at most, so it can't be -1
        for r in t where r.n > 100 limit -1: | ~text "{r.id}" => no: so it can't be -1
        for r in t limit r.n: | ~text "{r.id}" => no: `limit` is worked out once, before the first row, so it can't use r
        for r in t limit: | ~text "{r.id}" => no: Expected
        for r in t limit "2": | ~text "{r.id}" => no: Expected Int, got Text
        for r in t limit number("2"): | ~text "{r.id}" => no: Say what to use then with `??`
        for r in t limit 2 by n: | ~text "{r.id}" => no: Place `limit` last
        for r in t limit 2 where r.b: | ~text "{r.id}" => no: Place `limit` last
        "#,
        lines,
    );
}

#[test]
fn a_loop_goes_from_one_end_to_the_other() {
    cases(
        r#"
        for i in 0 to 6: | ~text "{i}" => 0 1 2 3 4 5 6
        for i in -1 to 1: | ~text "{i}" => -1 0 1
        for i in 3 to 3: | ~text "{i}" => 3
        for i in 3 to 2: | ~text "{i}" =>
        for d in 2026-02-27 to 2026-03-02: | ~text "{d}" => 2026-02-27 2026-02-28 2026-03-01 2026-03-02
        for d in today() to today() + 2: | ~text format(d, "ddd") => Thu Fri Sat
        for d in 9999-12-30 to 9999-12-31: | ~text "{d}" => 9999-12-30 9999-12-31
        for d in 2026-03-02 to 2026-03-01: | ~text "{d}" =>
        for i in 1 to t.count(): | ~text "{i}" => 1 2 3 4 5
        for i in t.count() to 6: | ~text "{i}" => 5 6
        for i in t.min(n) ?? 0 to 1: | ~text "{i}" => -1 0 1
        for i in number("x") ?? 1 to number("3") ?? 1: | ~text "{i}" => 1 2 3
        var n = 2 | for i in n - 1 to n + 1: | ~n += 10 | ~text "{i}" => 1 2 3
        for i in 1 to 2: | ~for j in i to 2: | ~~text "{i}{j}" => 11 12 22
        for i in 9007199254740990 to 9007199254740991: | ~text "{i}" => 9007199254740990 9007199254740991
        let to = 2 | for i in to to to + 1: | ~text "{i}" => 2 3
        for to in 1 to 2: | ~text "{to}" => 1 2
        for i in 1 to 0: | ~text "{1 / 0}" =>
        for i in 1 to 1 / 0: | ~text "{i}" => no: Division by zero
        for i in 0 to 9007199254740991: | ~text "" => no: Instruction budget exhausted
        var n = 0 | for i in -9007199254740991 to 9007199254740991: | ~n = 1 => no: Instruction budget exhausted
        for i in 09:00 to 10:00: | ~text "{i}" => no: `to` goes from one Int to another, or from one Date to another. This is Time to Time
        for i in 1 to today(): | ~text "{i}" => no: This is Int to Date
        for i in number("1") to 3: | ~text "{i}" => no: Say what to use then with `??`
        for i in 1 to number("1"): | ~text "{i}" => no: Say what to use then with `??`
        for i in [1] to 3: | ~text "{i}" => no: This is Vec<Int> to Int
        for i in 3: | ~text "{i}" => no: Say where it ends, as in `for i in 0 to 6`
        for i in today(): | ~text "{i}" => no: Say where it ends
        let days = 1 to 5 | text "a" => no: `to` only goes in a loop
        "#,
        lines,
    );
}

/// A `var` holds something else after the next loop or line, so a check says
/// nothing about it, nor about a part of it.
/// Programs that use one word, written as `@`, for everything that has a name.
const NAMES: [&str; 5] = [
    r#"enum Kind { @, Other }
struct Size { @: Int, other: Int }
table @ { id: Int, @: Int?, kind: Kind }

fn size(n: Int) -> Size:
    return Size { @: n, other: 2 }

pub(web) spark add(n: Int):
    needs @.write
    @.insert(@: n, kind: Kind.@)
    for r in @ where (r.@ ?? 0) > 1 by @ desc limit 1:
        @.update(r.id, @: r.@ ?? @.count(@ == 2, kind: Kind.@))
    let own = @.get(1)
    @.update(own.id, @: 1 + (own.@ ?? 0))

page "Names":
    needs @.read
    button "Four" -> add(4)
    button "Seven" -> add(7)
    for r in @ where r.@ != none by @ desc limit 2:
        metric "Row {r.id}" r.@
    for r in @ by @ limit @.count(@ > 6):
        metric "Low {r.id}" r.@ ?? 0
    metric "Lowest" @.min(@) ?? 0
    metric "Highest" @.max(@, @ < 7, kind == Kind.@) ?? 0
    metric "Sum" @.sum(id, @ > 5)
    let one = size(4)
    metric "Field" one.@ - 1

drill "Names":
    human add(4)
    expect "Row 1" == 5
    human add(7)
    expect "Row 2" == 7
    expect "Low 1" == 6
    expect "Lowest" == 6
    expect "Highest" == 6
    expect "Sum" == 3
"#,
    r#"table t { id: Int, s: Text, n: Int }

pub(web) spark add(s: Text, n: Int):
    needs t.write
    t.insert(s: s, n: n)
    for @ in t where @.n > 1 by n desc limit 1:
        t.update(@.id, n: @.n + 1)
    let @ = t.get(1)
    t.update(@.id, n: @.n * 2)

page "Names":
    needs t.read
    button "a" -> add("a", 1)
    button "b" -> add("b", 4)
    for @ in t where @.n > 1 by n limit 1:
        metric @.s @.n
        metric "{@.id} too" @.n + 1
    for @ in t by n desc limit 1:
        text "{@.s}"
    var total = 0
    for @ in 1 to 3:
        total += @
        total = total * @
    metric "Total" total
    for @ in ["x", "y"]:
        if @ == "y" or @ == "z":
            metric @ 3

drill "Names":
    human add("a", 1)
    expect "a" == 2
    expect "1 too" == 3
    human add("b", 4)
    expect "a" == 4
    expect "Total" == 27
    expect "y" == 3
"#,
    r#"table t { id: Int, s: Text, n: Int }

fn twice(@: Int, more: Int?) -> Int:
    var total = 0
    for i in @ to @ + 1:
        total += @ * (more ?? @)
    return total

component Row(@: Int, label: Text):
    metric label @
    metric "{label} and one" 1 + @

pub(web) spark add(@: Int):
    needs t.write
    require @ > 0 else "No"
    var all = @
    for r in t where r.n < @ by n limit @:
        all += r.n
    t.insert(s: "a", n: all)

pub(web) spark change(n: Int):
    needs t.write
    var @ = n
    @ = @ + 1
    @ += 2
    for r in t by n limit @:
        @ -= 1
        t.update(r.id, n: @)

page "Names":
    needs t.read
    let @ = t.count()
    button "Change" -> change(n: 1)
    form "More" -> add:
        field @ "How many"
    Row(@, "Rows")
    Row(@: twice(@, none), label: "Twice")
    text "{@}"
    for r in t by n limit @:
        metric "n {r.id}" r.n
    metric "Choice" number("x") ?? @
    for i in @ to 2:
        metric "i {i}" @

drill "Names":
    human add(3)
    human add(3)
    expect "Rows" == 2
    expect "Rows and one" == 3
    expect "Twice" == 8
    expect "n 1" == 3
    expect "Choice" == 2
    expect "i 2" == 2
"#,
    r#"table t { id: Int, s: Text, n: Int }

fn @(a: Int, b: Int) -> Int:
    return a * 10 + b

pub(web) spark add(n: Int):
    needs t.write
    let x = @(n, 1)
    t.insert(s: "a", n: x + @(x, 2))

page "Names":
    needs t.read
    button "Add" -> add(@(0, 3))
    metric "One" @(1, 2)
    metric "Sum" 1 + @(1, 2) * 2 + @(0, 1)
    for r in t where r.n > @(0, 1) by n limit @(0, 1):
        metric r.s @(r.n, 1)
    for i in @(0, 1) to @(0, 2):
        metric "i {i}" @(i, i)
    metric "Choice" number("x") ?? @(1, 1)
    text "{@(1, 2)}"

drill "Names":
    human add(3)
    expect "One" == 12
    expect "Sum" == 26
    expect "a" == 3431
    expect "i 2" == 22
    expect "Choice" == 11
"#,
    r#"table t { id: Int, n: Int }

pub(web) spark @(n: Int):
    needs t.write
    t.insert(n: n)

page "Names":
    needs t.read
    button "Add" -> @(3)
    metric "Rows" t.count()

drill "Names":
    human @(3)
    expect "Rows" == 1
"#,
];

#[test]
fn the_words_of_the_language_are_names_too() {
    let words = "plain mod in is to limit min max first last slice split by where desc sum count read_csv read_decimal read_date tally seconds";
    for word in words.split(' ') {
        for body in NAMES {
            let source = format!("app Names\n\n{}", body.replace('@', word));
            let tried = compile(&source).and_then(|program| {
                let (seed, grants) = (program.seed("{}")?, program.grants());
                App::new(program, seed, grants)?.scenarios()
            });
            if let Err(error) = tried {
                panic!("{word}: {error:#}\n{source}");
            }
        }
    }
}

#[test]
fn a_check_does_not_last_for_a_var() {
    keeps(
        "spark",
        r#"
        var v = x | if v != none: | ~KEEP(v) => no: v can be none, also after a check, because it is a `var`
        var v = x | if v != none: | ~for r in t: | ~~v = r.d | ~KEEP(v) => no: because it is a `var`
        var v = x | let w = v | v = none | if w != none: | ~KEEP(w) => fine
        var v = 2026-01-01 | v = x => no: x can be none
        var v = 2026-01-01 | v = none => no: Expected Date, got none
        var v = x | if v != none: | ~v += 1 => no: because it is a `var`
        var v = x | v = none | v = 2026-01-01 => fine
        var s = Trip { on: x, note: none } | if s.on != none: | ~s = Trip { on: none, note: none } | ~KEEP(s.on) => no: s.on can be none, also after a check
        var s = Trip { on: x, note: none } | require s.on != none else "No" | KEEP(s.on) => no: s.on can be none, also after a check
        var s = Outer { trip: none, sure: Trip { on: x, note: none } } | if s.sure.on != none: | ~KEEP(s.sure.on) => no: s.sure.on can be none, also after a check
        var s = Trip { on: x, note: none } | let on = s.on | s = Trip { on: none, note: none } | if on != none: | ~KEEP(on) => fine
        "#,
    );
}

#[test]
fn a_checked_column_belongs_to_one_row() {
    keeps(
        "spark",
        r#"
        for r in t: | ~KEEP(r.d) => no: r.d can be none
        for r in t: | ~if r.d != none: | ~~KEEP(r.d) => fine
        for r in t where r.d != none: | ~KEEP(r.d) => fine
        for r in t where r.d != none and r.n > 1 by d: | ~KEEP(r.d) => fine
        for r in t where r.d != none or ok: | ~KEEP(r.d) => no: r.d can be none
        for r in t where r.d == none: | ~KEEP(r.d) => no: r.d can be none
        for r in t where r.d != none: | ~for q in t: | ~~KEEP(q.d) => no: q.d can be none
        for r in t where r.d != none: | ~NOTHING | for r in t: | ~KEEP(r.d) => no: r.d can be none
        let r = t.get(1) | KEEP(r.d) => no: r.d can be none
        let r = t.get(1) | require r.d != none else "No" | t.update(1, d: none) | KEEP(r.d) => fine
        let r = t.get(1) | if r.d != none: | ~let q = t.get(2) | ~KEEP(q.d) => no: q.d can be none
        "#,
    );
}

#[test]
fn a_function_returns_a_checked_value() {
    keeps(
        "fn",
        r#"
        return x => no: x can be none
        return none => no: Expected Date, got none
        if x == none: | ~return 2026-01-01 | return x => fine
        if x != none: | ~return 2026-01-01 | return x => no: x can be none
        if x != none: | ~return x | return 2026-01-01 => fine
        if x == none: | ~if ok: | ~~return 2026-01-01 | return x => no: x can be none
        if x == none: | ~if ok: | ~~return 2026-01-01 | ~else: | ~~return 2026-01-02 | return x => fine
        if x != none: | ~let z = 1 | else: | ~return 2026-01-01 | return x => fine
        for r in [1]: | ~if x == none: | ~~return 2026-01-01 | return x => no: x can be none
        if x == none or y == none: | ~return 2026-01-01 | return max(x, y) => fine
        if x == none and y == none: | ~return 2026-01-01 | return max(x, y) => no: x can be none
        if x == none: | ~if y == none: | ~~return 2026-01-01 | ~return y | return x => fine
        if x == none: | ~return 2026-01-01 | for r in [1]: | ~return x | return x => fine
        "#,
    );
}

#[test]
fn a_page_shows_only_what_is_there() {
    keeps(
        "page",
        r#"
        for r in t: | ~text "{r.d}" => no: r.d can be none
        for r in t: | ~fact "Due" r.d => no: 
        for r in t where r.d != none: | ~text "{r.d} {r.o}" => no: r.o can be none
        for r in t where r.d != none and r.o != none: | ~text "{r.d} {r.o}" => fine
        for r in t: | ~if r.d == none: | ~~text "None" | ~else: | ~~text "{format(r.d, "D MMM")}" => fine
        "#,
    );
}

#[test]
fn text_holds_any_value_between_its_braces() {
    let read = |line: &str| {
        let body = format!(
            "let name = \"Ana\"\nlet n = 3\nlet list = [\"x\", \"y\"]\nlet when = 2026-07-31T14:05\ntext {line}"
        );
        page(&body).map(|lines| lines.join(" "))
    };
    cases(
        r#"
        "{wrap("a")}" => <a>
        "{wrap("a{name}c")}" => <aAnac>
        "{wrap("a{wrap("{name}")}c")}" => <a<Ana>c>
        "{"{"{"b"}"}"}" => b
        "{wrap("}")}" => <}>
        "{wrap(raw "{")}" => <{>
        "{wrap("\\")}" => <\>
        "{wrap("\"")}" => <">
        "{wrap("a\"b")} and {wrap("\\")}" => <a"b> and <\>
        "{wrap("\u00e9")}" => <é>
        "{wrap("(")}{wrap(")")}{wrap("[")}{wrap("]")}" => <(><)><[><]>
        "{wrap(",")}" tone good => <,>
        "{wrap("//")}" tone good => <//>
        "{wrap("a: b")}" => <a: b>
        "{join(list, ", ")}" => x, y
        "{replace(name, "A", "a")} {name} {n + 1}" => ana Ana 4
        "a" + "{wrap("b")}" + "c{n}" => a<b>c3
        "{ n }" => 3
        "n}" => n}
        "{n}}" => 3}
        "\u007bn}" => 3
        "{n} \" {n + 1}" => 3 " 4
        "é{wrap("ü")}ö" => é<ü>ö
        "{n > 2 and name == "Ana"}" => true
        "{Kind.Mid} {true} {false}" => Mid true false
        "{Kind.Mid}" => Mid
        "{Kind.None}" => no: Near `None`: In T: Kind has no `None`. It has Zed, Apple, Mid.
        "{Kind}" => no: Unknown value Kind
        "{-n} {- n} {not true}" => -3 -3 false
        "{when} {when + 1} {when - 2026-07-31T14:00}" => 2026-07-31 14:05 2026-07-31 14:06 5
        "{format(when, "D MMM 'YY, h:mm a")}" => 31 Jul '26, 2:05 pm
        "{}" => no: Put a value between the braces
        "{ }" => no: Put a value between the braces
        "{n" => no: Unclosed `{` in text
        "{{n}}" => no: Expected an identifier
        "{n +}" => no: Near `}`: In T: Expected an identifier
        "{n n}" => no: Expected `}`
        "{if}" => no: Unknown value if
        "{wrap(\"a\")}" => no: Write quotes between braces without a backslash
        "{n // 2}" => no: `//` starts a comment
        "{none}" => no: There is nothing to show for none
        "{wrap("a"}" => no: Expected `)`
        "{wrap("a)}" => no: Unterminated string
        "#,
        read,
    );
}

#[test]
fn a_date_and_a_time_come_out_of_a_text_in_one_form() {
    cases(
        r#"
        read_date("2026-07-31") ?? 2000-01-01 => 2026-07-31
        read_date(" 2026-07-31 ") ?? 2000-01-01 => 2026-07-31
        read_date("2024-02-29") ?? 2000-01-01 => 2024-02-29
        read_date("2026-02-29") == none => true
        read_date("2026-7-31") == none => true
        read_date("31-07-2026") == none => true
        read_date("07/31/2026") == none => true
        read_date("2026-07-31T10:00") == none => true
        read_date("31 July 2026") == none => true
        read_date("٢٠٢٦-07-31") == none => true
        read_date("") == none => true
        read_time("09:30") ?? 00:00 => 09:30
        read_time(" 23:59\n") ?? 00:00 => 23:59
        read_time("9:30") == none => true
        read_time("24:00") == none => true
        read_time("09:30:00") == none => true
        read_time("2:30 pm") == none => true
        read_date("2026-07-31") => no: v can be none
        read_date(today()) => no: Use read_date(text), or read_date(text, "D-M-YYYY") for a day in another form. This gives it Date
        date("2026-07-31") => no: Expected Date, got Text. Write a date as 2026-07-31, without quotes.
        date(lower("2026-07-31")) => no: `read_date(text)` reads one that somebody typed.
        time("09:30") => no: Write a time as 09:30, without quotes.
        time(lower("09:30")) => no: `read_time(text)` reads one that somebody typed.
        parse_date("2026-07-31") => no: Write `read_date(text)` for 2026-07-31, or `read_date(text, "D-M-YYYY")` for 31-07-2026. It is none for any other text.
        datetime.strptime("09:30") => no: Write `read_date(text)`
        float("12.50") => no: Write `read_decimal(text, 2)`, which reads 12.50 and 12,50 as 1250.
        csv.reader("a;b") => no: Write `read_csv(text)`. It gives a list of lines, and each is a list of its cells.
        csv("a;b") => no: Write `read_csv(text)` for the lines of a file and their cells.
        open("a.csv") => no: A program can't reach the disk.
        fs.readFileSync("a.csv") => no: A program can't reach the disk.
        JSON.parse("a") => no: Nothing reads or writes JSON.
        read_csv("a;b")[0][1] ?? "" => no: An item that isn't there stops the action. Check first, as in `len(cells) > 3` before `cells[3]`.
        splitlines("a") => no: Write `split(text, "\n")`, or `read_csv(text)` for lines with cells.
        "#,
        value,
    );
    // Without any other date the sign is a minus, as it was before dates.
    let alone = |value: &str| {
        let source = format!("app T\n\npage \"T\":\n    text \"{{{value}}}\"\n");
        compile(&source).map_err(|error| format!("{error:#}"))
    };
    for value in [
        r#"read_date("x") ?? 2026-07-31"#,
        r#"read_date("x") == 2026-07-31"#,
    ] {
        let error = alone(value).unwrap_err();
        assert!(error.contains("Write `date(2026, 7, 31)`."), "{error}");
    }
    alone(r#"read_date("x") ?? date(2026, 7, 31)"#).unwrap();
}

#[test]
fn a_day_in_another_form_comes_out_by_its_pattern() {
    let read = |given: &str| value(&format!("read_date({given}) ?? 2000-01-01"));
    cases(
        r#"
        "31-07-2026", "D-M-YYYY" => 2026-07-31
        "1-7-2026", "D-M-YYYY" => 2026-07-01
        " 01-7-2026\t", "D-M-YYYY" => 2026-07-01
        "07/31/2026", "M/D/YYYY" => 2026-07-31
        "31.07.26", "DD.MM.YY" => 2026-07-31
        "31.12.99", "D.M.YY" => 2099-12-31
        "20260731", "YYYYMMDD" => 2026-07-31
        "2026-07-31", "YYYY-MM-DD" => 2026-07-31
        "31. 7. 2026", "D. M. YYYY" => 2026-07-31
        "1/072026", "D/MMYYYY" => 2026-07-01
        "31-07-2026 14:05", "D-M-YYYY" => 2000-01-01
        slice("31-07-2026 14:05", 0, 10), "D-M-YYYY" => 2026-07-31
        "31/07/2026", "D-M-YYYY" => 2000-01-01
        "31-07/2026", "D-M-YYYY" => 2000-01-01
        "07-31-2026", "D-M-YYYY" => 2000-01-01
        "29-02-2026", "D-M-YYYY" => 2000-01-01
        "0-7-2026", "D-M-YYYY" => 2000-01-01
        "001-7-2026", "D-M-YYYY" => 2000-01-01
        "-1-7-2026", "D-M-YYYY" => 2000-01-01
        "1-7-2026", "DD-MM-YYYY" => 2000-01-01
        "31-07-26", "D-M-YYYY" => 2000-01-01
        "31-07-2026", "D-M-YY" => 2000-01-01
        "31-07-02026", "D-M-YYYY" => 2000-01-01
        "31-07-", "D-M-YYYY" => 2000-01-01
        "31-Jul-2026", "D-M-YYYY" => 2000-01-01
        "٣١-07-2026", "D-M-YYYY" => 2000-01-01
        "3é-07-2026", "DD-MM-YYYY" => 2000-01-01
        "2026é731", "YYYYMMDD" => 2000-01-01
        "", "D-M-YYYY" => 2000-01-01
        "31 Jul 2026", "D MMM YYYY" => no: `read_date` reads no names of months
        split("1-7-2026 14:05", " ")[0], "D-M-YYYY" => 2026-07-01
        "31-07-2026 14:05", "D-M-YYYY HH:mm" => no: `read_date` reads no time. Cut the day out first, as in `read_date(split(text, " ")[0], "D-M-YYYY")`.
        "31-07-2026", "dd-mm-yyyy" => no: Unknown `dd` in a pattern to read a day. Use D or DD
        "31-07-2026", "D-mm-YYYY" => no: Unknown `mm` in a pattern
        "2026年7月31日", "YYYY年M月D日" => no: Unknown `年` in a pattern
        "2026", "20YY" => no: Unknown `2` in a pattern
        "31-07", "D-M" => no: has the day, the month and the year once, as in `D-M-YYYY`
        "31-07-2026 31", "D-M-YYYY DD" => no: has the day, the month and the year once
        "", "" => no: has the day, the month and the year once
        "2026731", "YYYYMD" => no: With nothing between them, write `DD` and `MM`, as in `YYYYMMDD`
        "7312026", "MDDYYYY" => no: With nothing between them
        "31-07-2026", lower("D-M-YYYY") => no: Write the pattern between quotes right here
        "31-07-2026", 2026 => no: This gives it Text, Int
        2026-07-31, "D-M-YYYY" => no: This gives it Date, Text
        "#,
        read,
    );
}

#[test]
fn an_amount_comes_out_only_when_it_is_clear() {
    let read = |given: &str| {
        page(&format!(
            "let v = read_decimal({given})\nif v == none:\n    text \"none\"\nif v != none:\n    text \"{{v}}\""
        ))
        .map(|lines| lines.join(" "))
    };
    // What a field reads as well is in tests/player.mjs.
    cases(
        r#"
        "-7,21", 2 => -721
        "1.247,41", 2 => 124741
        "1,247.41", 2 => 124741
        "5", 2 => 500
        "0,05", 2 => 5
        "1.234", 2 => none
        "1.234", 3 => 1234
        "0,005", 2 => none
        "-012,345.50", 2 => none
        "", 2 => none
        " ", 2 => none
        "-", 2 => none
        "Paid", 2 => none
        "12,50-", 2 => -1250
        "12,50+", 2 => 1250
        "1.247,41−", 2 => -124741
        "-12,50-", 2 => none
        "+12,50-", 2 => none
        "12,50--", 2 => none
        "12,50 -", 2 => none
        "- 12,50", 2 => none
        "12,-", 2 => none
        "€ 12,50", 2 => 1250
        "€12,50", 2 => 1250
        "12,50 €", 2 => 1250
        "12,50\u00a0€", 2 => 1250
        "-€ 1,247.41", 2 => -124741
        "€ -12,50", 2 => -1250
        "€ 12,50-", 2 => -1250
        "12,50- EUR", 2 => -1250
        "EUR -1.247,41", 2 => -124741
        "US$12.50", 2 => 1250
        "$.50", 2 => 50
        "INR.50", 2 => none
        "-INR.50", 2 => none
        "INR 50", 2 => 5000
        "＄１２．５０", 2 => 1250
        "12.50 CHF", 2 => 1250
        "-€-12,50", 2 => none
        "€ 12,50 EUR", 2 => none
        "E 12,50 UR", 2 => none
        "€€ 12,50", 2 => none
        "12,50 eur", 2 => none
        "12,50 EURO", 2 => none
        "12,50 kg", 2 => none
        "12,50 %", 2 => none
        "(12,50)", 2 => none
        "12 EUR 50", 2 => none
        "€ 1.234", 2 => none
        "12-50", 2 => none
        "31-07-2026", 2 => none
        "1'234.50", 2 => none
        "90071992547409.91", 2 => 9007199254740991
        "90071992547409.92", 2 => none
        "99999999999999999999999999", 2 => none
        "12,50" => no: Use read_decimal(text, 2). This gives it Text
        12, 2 => no: Use read_decimal(text, 2). This gives it Int, Int
        "12,50", 0 => no: Write how many digits, from 1 to 6, as in read_decimal(text, 2)
        "12,50", len("ab") => no: Write how many digits, from 1 to 6
        "#,
        read,
    );
}

#[test]
fn a_file_comes_out_as_lines_of_cells() {
    let read = |given: &str| value(&format!("read_csv({given})"));
    cases(
        r#"
        "a,b\nc,d" => [["a","b"],["c","d"]]
        "a;b,c\nd" => [["a","b,c"],["d"]]
        "a,b;c\td" => [["a,b;c","d"]]
        "a\nb,c\nd;e" => [["a"],["b","c"],["d;e"]]
        "\"a;b\",c\nd,e;f" => [["a;b","c"],["d","e;f"]]
        "\"a;b\"\nc,d" => [["a;b"],["c","d"]]
        "a, \"b\tc\"" => [["a","b\tc"]]
        "a" => [["a"]]
        "a;b;" => [["a","b",""]]
        ";a" => [["","a"]]
        "" => []
        "\n\n" => []
        ";;;\n \t \na;\n\n" => [["a",""]]
        "a;b\r\nc;d\re;f\n" => [["a","b"],["c","d"],["e","f"]]
        "\ufeffa;b" => [["a","b"]]
        "\ufeff\"a\";b" => [["a","b"]]
        "  a b ; c\u00a0;d" => [["a b","c","d"]]
        " \" a \" ;b" => [[" a ","b"]]
        "\"\";\" \"" => [[""," "]]
        "\"a \"\"b\"\"\";c" => [["a \"b\"","c"]]
        "\"\"\"\";c" => [["\"","c"]]
        "\"a\r\nb\rc\nd\";e\nf;g" => [["a\nb\nc\nd","e"],["f","g"]]
        "CAFE \"DE KROON\"\tx" => [["CAFE \"DE KROON\"","x"]]
        "26\" fiets;b" => [["26\" fiets","b"]]
        "\"a;b\nc;d" => [["\"a","b"],["c","d"]]
        "a;\"\nb;c" => [["a","\""],["b","c"]]
        "\"Kees;1\nJo;2\n\"Ana;3" => [["\"Kees","1"],["Jo","2"],["\"Ana","3"]]
        "\"CAFE \"DE KROON\"\";-1" => [["\"CAFE \"DE KROON\"\"","-1"]]
        "\"a\" b;c" => [["\"a\" b","c"]]
        "a;b", ";" => no: Use read_csv(text). It finds the mark between the cells by itself. This gives it Text, Text
        "#,
        read,
    );
}

#[test]
fn a_date_where_the_sign_is_still_a_minus_says_how_to_write_it() {
    for (value, usage) in [
        ("add_months(2026-12-01, 1)", "add_months(date, count)"),
        (
            "format(2026-12-01, \"D MMM\")",
            "format(date, \"D MMM YYYY\")",
        ),
        ("weekday(2026-12-01)", "weekday(date)"),
    ] {
        let source = format!("app T\n\npage \"T\":\n    let day = {value}\n    text \"a\"\n");
        let error = format!("{:#}", compile(&source).unwrap_err());
        let minus = "This program has no `Date` or `today()`, so `2026-12-01` is a subtraction here. Write `date(2026, 12, 1)`.";
        assert!(error.contains(usage), "{error}");
        assert!(error.contains(minus), "{error}");
    }
    cases(
        r#"
        add_months(1, 1) => no: This gives it Int, Int
        "#,
        value,
    );
    // One with dates has another reason for it.
    let error = value("add_months(2026-7-1, 1)").unwrap_err();
    assert!(error.ends_with("This gives it Int, Int"), "{error}");
}

/// The days between two dates, with something before them.
#[test]
fn a_difference_after_a_plus_says_where_its_brackets_go() {
    cases(
        r#"
        3 + 2026-07-31 - 2026-07-01 => no: Near `+`: In T: Cannot combine Int and Date. Put brackets around the difference, as in `3 + (2026-07-31 - 2026-07-01)`.
        len("a b") * 2 + plain(today())  +  today() - add_months(today(), -1) => no: as in `len("a b") * 2 + plain(today())  +  (today() - add_months(today(), -1))`.
        today() + 2026-07-31 - 2026-07-01 => no: Put a number after `+`, not another Date. Put brackets around the difference, as in `today() + (2026-07-31 - 2026-07-01)`.
        1 + 09:30 - 09:00 => no: as in `1 + (09:30 - 09:00)`.
        3 + (2026-07-31 - 2026-07-01) => 33
        "#,
        value,
    );
    // Brackets don't help here.
    for wrong in [
        "3 + 2026-07-31",
        "3 + 2026-07-31 - 1",
        "3 - 2026-07-31 - 2026-07-01",
        "3 + 2026-07-31 + 2026-07-01",
        "3 + 2026-07-31 - 09:30",
        "now() + 2026-07-31 - 2026-07-01",
    ] {
        let error = page(&format!("text \"{{{wrong}}}\"")).unwrap_err();
        assert!(!error.contains("brackets"), "{wrong}: {error}");
    }
}

/// Somebody puts quotes around a value, whatever is on the other side.
#[test]
fn a_text_where_another_type_belongs_gets_advice() {
    cases(
        r#"
        for r in t where r.d == "2026-07-31": | ~text "a" => no: Cannot combine Date? and Text. Write a date as 2026-07-31, without quotes.
        for r in t where "2026-07-31" != r.d: | ~text "a" => no: Cannot combine Text and Date?. Write a date as 2026-07-31, without quotes.
        for r in t where r.d == "": | ~text "a" => no: Cannot combine Date? and Text. Write `none` for what isn't there.
        text "{t.count(d == "2026-07-31")}" => no: Expected Date?, got Text. Write a date as 2026-07-31, without quotes.
        text "{t.count(d < "2026-07-31")}" => no: Expected Date, got Text. Write a date as 2026-07-31, without quotes.
        text "{t.count(d > 2026)}" => no: Expected Date, got Int. Write a date as 2026-07-31
        text "{"2026-07-31" < today()}" => no: Cannot combine Text and Date. Write a date as 2026-07-31
        text "{now() > "10:00"}" => no: Write a moment as 2026-07-31T09:30, without quotes.
        text "{"10:00" < time(now())}" => no: Write a time as 09:30, without quotes.
        for r in t where r.k == "apple": | ~text "a" => no: Cannot combine Kind and Text. Write `Kind.Apple`.
        for r in t where r.o == "Pear": | ~text "a" => no: Cannot combine Kind? and Text. Write `Kind.Zed`.
        text "{t.count(o == "Mid")}" => no: Expected Kind?, got Text. Write `Kind.Mid`.
        for r in t where r.n == "3": | ~text "a" => no: Cannot combine Int and Text. Write a number without quotes.
        for r in t where r.n > r.s: | ~text "a" => no: Cannot combine Int and Text. `number(text)` reads a whole number that somebody typed, and `read_decimal(text, 2)` an amount such as 12.50, in cents.
        for r in t where r.s == 3: | ~text "a" => no: `number(text)` reads a whole number that somebody typed
        text "{"a" + 3}" => no: Put it between braces
        for r in t: | ~text "{r.k.name}" => no: Write `"{r.k}"` for its words. The enum can say what those are, as in `enum Kind { DvdBox "DVD box" }`.
        for k in Kind: | ~text "{k}" => no: Unknown value Kind. Write `Kind.Zed`, or go through a list, as in `for one in [Kind.Zed, Kind.Apple, Kind.Mid]:`.
        "#,
        lines,
    );
}

/// Somebody looks for a mistake where the message says it is.
#[test]
fn a_message_points_at_the_mistake() {
    let place = |line: &str| {
        let line = line.replace(" | ", "\n").replace('~', "    ");
        let message = page(&format!("let n = 3\n{line}\ntext \"{{n}}\"")).unwrap_err();
        let (place, _) = message.split_once(": Near").unwrap_or((&message, ""));
        // The line is the 19th, and what is under test begins in column 5.
        Ok(place.replace("Line 19, column ", ""))
    };
    cases(
        r#"
        text "{n}{zz}" => 10
        text "{n + zz}" => 16
        text "é{wrap("ü")}ö{n + zz}" => 29
        text "{n}" + "{wrap(zz)}" => 25
        text "{wrap("{n + zz}")}" => 23
        text "{n + "a"}" => 14
        let x = n + "a" => 15
        let x = 1 + 2 + n + "a" => 23
        let x = n == "a" => 15
        let x = 99999999999999999999 => 13
        let x = -"a" => 13
        let x = none => 13
        let x = number("1") + 1 => 13
        let x = 1 + number("1") => 17
        for r in t by zz: | ~text "a" => 19
        for r in t by n, n: | ~text "a" => 22
        "#,
        place,
    );
}

/// The text between braces reads dates as the rest of a program does, also
/// when there is no other sign of them.
#[test]
fn a_date_between_braces_is_a_date() {
    let show = |line: &str| {
        let source = format!("app T\n\npage \"T\":\n    {line}\n    text \"{{v}}\"\n");
        let program = compile(&source).map_err(|error| format!("{error:#}"))?;
        let (seed, grants) = (program.seed("{}").unwrap(), program.grants());
        let request = Request {
            clock: Some(Clock {
                now: NOW.into(),
                seed: 1,
            }),
            ..Default::default()
        };
        let frame = Player::new(program, seed, grants)
            .unwrap()
            .play(request, "web");
        Ok(frame.unwrap().projection.evidence().join(" "))
    };
    cases(
        r#"
        let v = "{today() - 2026-07-31}" => 146
        let v = "{now() - 2026-12-24T08:00}" => 60
        let v = 09:30 + 5 => 09:35
        let v = "{09:30 + 5}" => 09:35
        let v = 2026-07-31T10:00 + 5 => 2026-07-31 10:05
        let v = 2026-07-31 => 1988
        "#,
        show,
    );
}

/// Each of these stops with a reason, and soon.
#[test]
fn a_program_runs_out_before_the_computer_does() {
    let read = |expression: &str| {
        let twenty = vec!["1"; 20].join(", ");
        let body = format!(
            "var a = \"a\"\nvar greek = \"ΐ\"\nvar dotted = \"İ\"\nfor i in [{twenty}]:\n    a += a\n    if len(greek) < 500000:\n        greek += greek\n        dotted += dotted\ntext \"{{len({expression})}}\""
        );
        page(&body).map(|lines| lines.join(" "))
    };
    cases(
        r#"
        a => 1048576
        a + "a" => no: Text limit exceeded
        "{a}a" => no: Text limit exceeded
        upper(greek) => no: Text limit exceeded
        lower(dotted) => no: Text limit exceeded
        replace(a, "a", a) => no: Text limit exceeded
        replace(a, "a", "bc") => no: Text limit exceeded
        replace(a, "a", "b") => 1048576
        replace(a, "aa", "b") => 524288
        replace(a, a, "") => 0
        join([a, a], "") => no: Text limit exceeded
        join(split(a, "a"), "") => no: Instruction budget exhausted
        trim(a) => 1048576
        read_csv(a) => 1
        read_csv(replace(a, "a", ";")) => no: Instruction budget exhausted
        "#,
        read,
    );
    let endless = "for a in t:\n    for b in t:\n        for c in t:\n            for d in t:\n                for e in t:\n                    for f in t:\n                        for g in t:\n                            for h in t where h.n > 100:\n                                for i in t where i.n > 100:\n                                    text \"a\"";
    let error = page(endless).unwrap_err();
    assert!(error.contains("Instruction budget exhausted"), "{error}");
}

const DICE: &str = r#"app Dice

table rolls { id: Int, n: Int }

fn die(low: Int, high: Int) -> Int:
    return random(low, high)

pub(web) spark roll(low: Int, high: Int):
    needs rolls.write
    for old in rolls:
        rolls.delete(old.id)
    for i in [MANY]:
        rolls.insert(n: die(low, high))

pub(web) spark two():
    needs rolls.write
    for old in rolls:
        rolls.delete(old.id)
    let first = random(1, 1000000)
    if first == first and (first < 0 or random(1, 1000000) > 0):
        rolls.insert(n: first)
    rolls.insert(n: random(1, 1000000))

page "Dice":
    needs rolls.read
    for roll in rolls:
        text "{roll.n}"
    button "Two" -> two()
    form "Roll" -> roll:
        field low "Low"
        field high "High"
"#;

#[test]
fn random_is_fair_and_never_outside_its_bounds() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("dice.shr");
    let many = vec!["1"; 100].join(", ");
    fs::write(&app, DICE.replace("MANY", &many)).unwrap();
    let file = dir.path().join("dice.sqlite");
    let mut desk = Desk::new(&file, &app, NOW);
    let mut roll = |low: i64, high: i64| -> Vec<i64> {
        desk.does("Roll", json!({"low":low,"high":high}));
        let lines = says(&desk.view());
        lines.iter().map(|line| line.parse().unwrap()).collect()
    };
    let mut faces = [0; 6];
    for _ in 0..20 {
        for n in roll(1, 6) {
            faces[n as usize - 1] += 1;
        }
    }
    // Once in a thousand times, a fair die is further off than this.
    let off: i64 = faces.iter().map(|n| (n * 6 - 2000i64).pow(2)).sum();
    assert!(off < 20 * 6 * 2000, "{faces:?}");
    assert_eq!(roll(3, 3), [3; 100]);
    assert_eq!(roll(-4, -4), [-4; 100]);
    let around: BTreeSet<_> = roll(-1, 1).into_iter().collect();
    assert_eq!(around, BTreeSet::from([-1, 0, 1]));
    let most = 9007199254740991;
    let wide = roll(-most, most);
    assert!(wide.iter().all(|n| n.abs() <= most));
    assert!(wide.iter().any(|n| *n < -most / 2) && wide.iter().any(|n| *n > most / 2));
    assert_eq!(wide.iter().collect::<BTreeSet<_>>().len(), 100);
    assert_ne!(roll(-most, most), wide);
    assert_eq!(roll(most, most), [most; 100]);
    desk.refuses("Roll", json!({"low":2,"high":1}), "nothing between 2 and 1");
    let mut seen = BTreeSet::new();
    for _ in 0..20 {
        desk.does("Two", json!({}));
        seen.extend(says(&desk.view()));
    }
    assert_eq!(seen.len(), 40);
    let (page, proof) = (says(&desk.view()), desk.verify());
    drop(desk);
    let mut desk = Desk::again(&file, "2030-01-01T00:00:00");
    assert_eq!((says(&desk.view()), desk.verify()), (page, proof));
}

#[test]
fn random_stays_where_its_result_is_kept() {
    let app = |spark: &str, page: &str| {
        let source = format!(
            "app Luck\n\ntable t {{ id: Int, n: Int }}\n\nfn lucky(n: Int) -> Bool:\n    return random(1, n) == 1\nfn luckier(n: Int) -> Bool:\n    return lucky(n) or lucky(n)\ncomponent Row(n: Int):\n    text \"{{n}}\"\npub(web) spark go(n: Int):\n    needs t.write\n    {spark}\npage \"Luck\":\n    needs t.read\n    {}\n",
            page.replace(" | ", "\n    ").replace('~', "    ")
        );
        compile(&source)
            .map(|_| "fine".into())
            .map_err(|error| format!("{error:#}"))
    };
    cases(
        r#"
        text "a" => fine
        text "{random(1, 6)}" => no: A page can't use random
        let n = random(1, 6) | text "{n}" => no: A page can't use random
        if lucky(6): | ~text "a" => no: lucky uses random, so only a spark, a draft or a fuse can call it
        if luckier(6): | ~text "a" => no: luckier uses random
        Row(random(1, 6)) => no: A page can't use random
        for row in t where random(1, 2) == 1: | ~text "a" => no: A page can't use random
        metric "a" t.count(n == random(1, 2)) => no: A page can't use random
        button "Go" -> go(random(1, 6)) => no: A page can't use random
        form "Go" -> go: | ~field n "N" default random(1, 6) => no: A page can't use random
        "#,
        |page| app("t.insert(n: n)", page),
    );
    cases(
        r#"
        t.insert(n: random(1, n)) => fine
        require luckier(n) else "No luck." => fine
        t.insert(n: random(1)) => no: random(lowest, highest)
        t.insert(n: random("a", "b")) => no: random(lowest, highest)
        t.insert(n: random(1, 2, 3)) => no: random(lowest, highest)
        t.insert(n: random()) => no: random(lowest, highest)
        "#,
        |spark| app(spark, "text \"a\""),
    );
}

#[test]
fn a_var_works_in_functions_and_components() {
    let read = |text: &str| {
        let (parts, page) = text.split_once(" ;; ").unwrap_or(("", text));
        let lines = |text: &str| text.replace(" | ", "\n").replace('~', "    ");
        let source = format!(
            "{APP}{}\npage \"T\":\n    needs t.read\n{}",
            lines(parts),
            indent(&lines(page))
        );
        let program = compile(&source).map_err(|error| format!("{error:#}"))?;
        let seed = program.seed(&rows().to_string()).unwrap();
        let grants = program.grants();
        Player::new(program, seed, grants)
            .and_then(|player| player.play(Request::default(), "web"))
            .map(|frame| frame.projection.evidence().join(" "))
            .map_err(|error| format!("{error:#}"))
    };
    cases(
        r#"
        fn add(list: Vec<Int>) -> Int: | ~var sum = 0 | ~for n in list: | ~~sum += n | ~return sum ;; text "{add([1, 2, 3])} {add([])}" => 6 0
        fn big(list: Vec<Int>) -> Int: | ~var most = list[0] | ~for n in list: | ~~most = max(n, most) | ~return most ;; text "{big([2, 9, 4])}" => 9
        fn first(list: Vec<Int>) -> Int: | ~var found = -1 | ~for n in list: | ~~if found == -1 and n > 2: | ~~~found = n | ~return found ;; text "{first([1, 3, 5])}" => 3
        fn twice(n: Int) -> Int: | ~n = n * 2 | ~return n ;; text "{twice(2)}" => no: n keeps its first value
        fn own(n: Int) -> Int: | ~var m = n | ~m += 1 | ~return m ;; let m = 5 | text "{own(1)} {m}" => 2 5
        component Sum(list: Vec<Int>): | ~var sum = 0 | ~for n in list: | ~~sum += n | ~text "{sum}" ;; Sum([1, 2]) | Sum([3]) => 3 3
        component Own(): | ~var sum = 0 | ~sum += 1 | ~text "{sum}" ;; var sum = 5 | Own() | text "{sum}" => 1 5
        component Use(): | ~text "{sum}" ;; var sum = 5 | Use() => no: Unknown value sum
        component Set(): | ~sum = 1 ;; var sum = 5 | Set() => no: Unknown value sum
        var n = 0 | section "A": | ~n += 1 | ~text "{n}" | text "{n}" => 1 1
        var n = 0 | tabs: | ~tab "A": | ~~n += 1 | ~~text "{n}" | ~tab "B": | ~~n += 1 | ~~text "{n}" => A 1 B 2
        var n = 1 | for r in t where r.n > n by id: | ~n = r.n | ~text "{r.id}" => 1 2 3 5
        "#,
        read,
    );
}

#[test]
fn every_tab_is_in_tabs_and_nothing_else_is() {
    let read = |body: &str| {
        page(&body.replace(" | ", "\n").replace('~', "    ")).map(|lines| lines.join(" "))
    };
    cases(
        r#"
        tabs: | ~tab "A": | ~~text "x" | ~if 1 == 1: | ~~tab "B": | ~~~text "y" => A x B y
        tabs: | ~tab "A": | ~~tabs: | ~~~tab "B": | ~~~~text "y" | ~tab "C": | ~~text "z" => A B y C z
        tab "A": | ~text "x" => no: Put everything in `tabs` under a `tab "Name"`
        panel: | ~tab "A": | ~~text "x" => no: every `tab` in `tabs`
        tabs: | ~text "x" => no: Put everything in `tabs`
        tabs: | ~if 1 == 1: | ~~text "x" => no: Put everything in `tabs`
        tabs: | ~panel: | ~~tab "A": | ~~~text "x" => no: Put everything in `tabs`
        tabs: | ~tab "A": | ~~panel: | ~~~tab "B": | ~~~~text "x" => no: every `tab` in `tabs`
        "#,
        read,
    );
}
