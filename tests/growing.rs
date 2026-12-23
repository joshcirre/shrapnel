//! A list and a text that get longer in a loop. Nothing copies what is there.
mod support;

use serde_json::Value;
use std::{fs, path::Path};
use support::{frag, text};

/// The steps of a page that shows what `made(count)` gives.
fn drawn(dir: &Path, body: &str, count: i64) -> Result<u64, String> {
    let source = format!(
        "app Long\n\ntable notes {{ id: Int }}\n\nfn made(count: Int) -> Int:\n{body}\n    return len(all)\n\npage \"Long\":\n    text \"{{made({count})}}\"\n"
    );
    let app = dir.join("long.shr");
    fs::write(&app, source).unwrap();
    let (ok, report) = frag(&["--app", text(&app), "check", "--json"]);
    match ok {
        true => Ok(report["page"]["steps"].as_u64().unwrap()),
        false => Err(report["error"].as_str().unwrap().to_owned()),
    }
}

const LIST: &str = "    var all: Vec<Text> = []\n    for n in 1 to count:\n        all += [\"item number {n} of them\"]";
const TEXT: &str =
    "    var all = \"\"\n    for n in 1 to count:\n        all += \"item number {n} of them\\n\"";

#[test]
fn ten_times_as_many_rounds_take_ten_times_the_steps() {
    let dir = tempfile::tempdir().unwrap();
    for body in [
        LIST.to_owned(),
        TEXT.to_owned(),
        TEXT.replace("all += \"item", "all = \"{all}item"),
        LIST.replace("all += [", "all = all + ["),
        // Asking how long it is doesn't look at what is in it.
        format!("{LIST}\n        if len(all) > 100000:\n            break"),
    ] {
        let few = drawn(dir.path(), &body, 1_000).unwrap();
        let many = drawn(dir.path(), &body, 10_000).unwrap();
        assert!((few * 9..=few * 10).contains(&many), "{few} {many}\n{body}");
        assert!(drawn(dir.path(), &body, 20_000).is_ok(), "{body}");
    }
}

/// How much one value can hold is what it was.
#[test]
fn a_value_still_has_an_end() {
    let dir = tempfile::tempdir().unwrap();
    let error = drawn(dir.path(), TEXT, 60_000).unwrap_err();
    assert!(error.contains("Text limit exceeded"), "{error}");
    let long = "x".repeat(1_000);
    let body = LIST.replace("item number", &long);
    assert!(drawn(dir.path(), &body, 7_900).is_ok());
    let error = drawn(dir.path(), &body, 8_300).unwrap_err();
    assert!(
        error.contains("Too much text, or too many items"),
        "{error}"
    );
    // Every item is new here, so this is a copy like any other.
    let body = LIST.replace("all += [", "all = [\"first\"] + all + [");
    let error = drawn(dir.path(), &body, 5_000).unwrap_err();
    assert!(error.contains("budget exhausted"), "{error}");
}

/// Each `var` next to one that takes the long way, over another name.
#[test]
fn what_got_longer_is_what_a_copy_would_be() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("same.shr");
    let mut source = String::from(
        "app Same\n\ntable notes { id: Int, tag: Text }\n\nfn twice(words: Vec<Text>) -> Vec<Text>:\n    return words + words\n\npage \"Same\":\n",
    );
    let cases = [
        ("[\"a\"]", "all + [\"b{n}\"]"),
        ("[\"a\"]", "all + [\"b\"] + [\"c{n}\", \"d\"]"),
        ("[\"a\"]", "all + all"),
        ("[\"a\"]", "all + twice(all)"),
        ("[\"a\"]", "[\"b{n}\"] + all"),
        ("\"a\"", "all + \"b{n}\""),
        ("\"a\"", "all + \"b\" + all + \"{n}\""),
        ("\"é\"", "\"{all}{n}, {len(all)} {n > 1}\""),
        ("\"a\"", "\"{all}{all}\""),
        ("\"a\"", "\"{n}{all}\""),
        ("\"a\"", "\"{all}\""),
        ("1", "all + n + all"),
        ("2026-01-31", "all + n"),
    ];
    for (at, (first, next)) in cases.iter().enumerate() {
        let slow = next.replace("all", "old");
        source += &format!(
            "    var all{at} = {first}\n    var old{at} = {first}\n    for n in 1 to 4:\n        all{at} = {}\n        let next = {}\n        old{at} = next\n    if all{at} == old{at}:\n        text \"same {at}\"\n",
            next.replace("all", &format!("all{at}")),
            slow.replace("old", &format!("old{at}")),
        );
    }
    source += "    let kept = all1\n    all1 += [\"more\"]\n    text \"{len(kept)} {len(all1)}\"\n";
    fs::write(&app, &source).unwrap();
    let (ok, report) = frag(&["--app", text(&app), "play"]);
    assert!(ok, "{report}\n{source}");
    let elements = report["elements"].as_array().unwrap();
    let said: Vec<_> = elements
        .iter()
        .filter_map(|it| it["text"].as_str())
        .collect();
    let mut wanted: Vec<_> = (0..cases.len()).map(|at| format!("same {at}")).collect();
    wanted.push("13 14".into());
    assert_eq!(said, wanted, "{}", Value::from(source));
}

/// One step for each item, however many different ones there are.
#[test]
fn a_long_list_can_be_sorted_and_counted() {
    let dir = tempfile::tempdir().unwrap();
    for made in ["sorted(all)", "tally(all)"] {
        let body = format!("{LIST}\n    all += split(repeat(\"a b c \", 2000), \" \")");
        let plain = drawn(dir.path(), &body, 5_000).unwrap();
        let more = drawn(
            dir.path(),
            &format!("{body}\n    let made = {made}\n    if len(made) > 6000:\n        return 1"),
            5_000,
        );
        let steps = more.unwrap() - plain;
        assert!((11_000..12_000).contains(&steps), "{made} {steps}");
    }
    // Long texts are more work to compare, and that counts too.
    let long = "    var all: Vec<Text> = []\n    for n in 1 to count:\n        all += [repeat(\"é\", 500000)]\n    all = sorted(all)";
    assert!(drawn(dir.path(), long, 5).is_ok());
    let error = drawn(
        dir.path(),
        &long.replace("all = sorted", "for n in 1 to 100:\n        all = sorted"),
        8,
    )
    .unwrap_err();
    assert!(error.contains("Too much text"), "{error}");
}
