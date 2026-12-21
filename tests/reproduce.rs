//! Deciding whether a report is fixed, from the command line.
mod support;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use support::*;

const TAB: &str = include_str!("../examples/tab/tab.shr");
const COUNT: &str = "    let home = people.count(home: true)\n";

/// Nobody is home, and somebody splits a bill. Then they enter one of $0.
fn reports(dir: &Path) -> (PathBuf, PathBuf) {
    let app = save(dir, "tab", TAB);
    let mut session = Session::new(&dir.join("tab.sqlite"), &app);
    let mut choose = |choice: &str, fields: Value| {
        let action = json!({"kind":"choose","choice":choice,"fields":fields});
        session.act("Ana", &action)
    };
    choose("join", json!({"name":"Ana"})).unwrap();
    choose("add", json!({"what":"Rent","dollars":900})).unwrap();
    choose("leave", json!({})).unwrap();
    assert_eq!(choose("split", json!({})).unwrap_err()["code"], "app_fault");
    choose("add", json!({"what":"Tea","dollars":0})).unwrap_err();
    let report = |number: &str, name: &str| {
        let (from, out) = (dir.join("tab.sqlite"), dir.join(name));
        let (ok, made) = frag(&["report", text(&from), number, "--out", text(&out)]);
        assert!(ok, "{made}");
        out
    };
    (report("1", "mistake.json"), report("2", "rule.json"))
}

fn save(dir: &Path, name: &str, source: &str) -> PathBuf {
    let app = dir.join(format!("{name}.shr"));
    fs::write(&app, source).unwrap();
    let seed = r#"{"people":[],"bills":[]}"#;
    fs::write(app.with_extension("seed.json"), seed).unwrap();
    app
}

fn edit(from: &str, to: &str) -> String {
    assert!(TAB.contains(from), "{from}");
    TAB.replace(from, to)
}

/// What it prints, as another program gets it.
fn printed(args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_frag")).args(args).output();
    String::from_utf8(output.unwrap().stdout).unwrap()
}

#[test]
fn only_a_fix_that_works_passes_unless_its_owner_accepts_the_result() {
    let dir = tempfile::tempdir().unwrap();
    let (mistake, _) = reports(dir.path());
    let split = "            button \"Split {b.what}\" -> split(b.id)\n";
    for (result, source) in [
        (
            "refused",
            edit(
                COUNT,
                &format!("{COUNT}    require home > 0 else \"Nobody is home.\"\n"),
            ),
        ),
        (
            "nothing",
            edit(
                "    return dollars / people",
                "    if people == 0:\n        return 0\n    return dollars / people",
            ),
        ),
        (
            "withdrawn",
            edit(
                split,
                &format!("            if people.count(home: true) > 0:\n    {split}"),
            ),
        ),
    ] {
        let app = save(dir.path(), result, &source);
        let args = ["--app", text(&app), "reproduce", text(&mistake)];
        let (ok, report) = frag(&args);
        let item = &report["reports"][0];
        assert_eq!(item["now"]["result"], result, "{report}");
        assert!(!ok && report["ok"] == false && item["passes"] == false);
        assert!(
            item["now"]["check"]
                .as_str()
                .unwrap()
                .contains("Check that")
        );

        let accept = format!("{}={result}", text(&mistake));
        let (ok, report) = frag(&[&args[..], &["--accept", &accept]].concat());
        let item = &report["reports"][0];
        assert!(ok && item["passes"] == true, "{report}");
        assert!(item["now"].get("check").is_none());

        // That was about one result. Another one is another decision.
        let other = if result == "nothing" {
            "refused"
        } else {
            "nothing"
        };
        let accept = format!("{}={other}", text(&mistake));
        assert!(!frag(&[&args[..], &["--accept", &accept]].concat()).0);
    }
    let fixed = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/tab/v2/tab.shr");
    let (ok, report) = frag(&["--app", text(&fixed), "reproduce", text(&mistake)]);
    assert!(ok && report["reports"][0]["passes"] == true, "{report}");
    assert_eq!(report["reports"][0]["now"]["changes"][0]["new"], 900);
}

#[test]
fn a_rule_that_still_says_no_is_not_a_fix() {
    let dir = tempfile::tempdir().unwrap();
    let (mistake, rule) = reports(dir.path());
    let tab = dir.path().join("tab.shr");
    let (ok, report) = frag(&["--app", text(&tab), "reproduce", text(&rule)]);
    let now = &report["reports"][0]["now"];
    assert_eq!(now["result"], "fails", "{report}");
    assert_eq!(now["error"], "Enter at least one dollar.");
    assert!(!ok);

    // Without the rule it goes through. Somebody has to say that this is right.
    let require = "    require dollars > 0 else \"Enter at least one dollar.\"\n";
    let open = save(dir.path(), "open", &edit(require, ""));
    let (ok, report) = frag(&["--app", text(&open), "reproduce", text(&rule)]);
    let item = &report["reports"][0];
    assert!(ok && item["now"]["result"] == "works", "{report}");
    let check = item["now"]["check"].as_str().unwrap();
    assert!(check.contains("A rule stopped this before"), "{check}");

    // One bad result is enough, and each report is accepted by itself.
    let both = [
        "--app",
        text(&tab),
        "reproduce",
        text(&mistake),
        text(&rule),
    ];
    assert!(!frag(&both).0);
    let accept = |what: &str| format!("{}={what}", text(&rule));
    for (value, reason) in [
        (accept("fails"), "refused, nothing or withdrawn"),
        ("other.json=refused".into(), "not one of the reports"),
        (text(&rule).into(), "--accept REPORT=RESULT"),
    ] {
        fails(&[&both[..], &["--accept", &value]].concat(), reason);
    }
    let alone = ["reproduce", text(&rule), "--accept", &accept("refused")];
    fails(&alone, "with the --app");
}

#[test]
fn a_draft_that_would_change_nothing_is_not_a_fix() {
    let dir = tempfile::tempdir().unwrap();
    let (mistake, _) = reports(dir.path());
    let share = "    return dollars / people";
    let quiet = format!("    if people == 0:\n        return 0\n{share}");
    let good = format!("    if people == 0:\n        return dollars\n{share}");
    for (fix, result) in [(quiet, "nothing"), (good, "works")] {
        let source = edit(share, &fix).replace("spark split", "draft split");
        let (drill, page) = (
            source.find("drill ").unwrap(),
            source.find("page ").unwrap(),
        );
        let app = save(
            dir.path(),
            result,
            &format!("{}{}", &source[..drill], &source[page..]),
        );
        let (ok, report) = frag(&["--app", text(&app), "reproduce", text(&mistake)]);
        let item = &report["reports"][0];
        assert_eq!(item["now"]["result"], result, "{report}");
        assert_eq!(item["now"]["waits"], true);
        assert_eq!((ok, &item["passes"]), (result == "works", &json!(ok)));
    }
}

const SHOP: &str = r#"app Shop

table items { id: Int, stock: Int }

fn must(ok: Bool, why: Text) -> Bool:
    require ok else why
    return ok

pub(web) spark buy(item: Int, count: Int):
    needs items.write
    let i = items.get(item)
    let few = must(count <= 5, "At most 5 at a time.")
    let held = must(count <= i.stock, "Not enough in stock.")
    items.update(item, stock: i.stock - count)

page "Shop":
    needs items.read
    for i in items:
        form "Buy {i.id}" -> buy:
            bind item = i.id
            field count "Count"
"#;

#[test]
fn another_rule_in_the_same_helper_is_another_rule() {
    let dir = tempfile::tempdir().unwrap();
    let save = |name: &str, source: &str| {
        let app = dir.path().join(format!("{name}.shr"));
        fs::write(&app, source).unwrap();
        let seed = r#"{"items":[{"id":1,"stock":8}]}"#;
        fs::write(app.with_extension("seed.json"), seed).unwrap();
        app
    };
    let file = dir.path().join("shop.sqlite");
    let old = save("old", SHOP);
    let buy = json!({"kind":"choose","choice":"buy","fields":{"count":9}});
    let refused = Session::new(&file, &old).act("Ana", &buy).unwrap_err();
    assert!(refused.to_string().contains("At most 5"), "{refused}");
    // The name that a second download gets.
    let report = dir.path().join("report (1).json");
    let args = ["report", text(&file), "1", "--out", text(&report)];
    assert!(frag(&args).0);

    let new = save("new", &SHOP.replace("count <= 5", "count <= 20"));
    let args = ["--app", text(&new), "reproduce", text(&report)];
    let (ok, found) = frag(&args);
    let now = &found["reports"][0]["now"];
    assert!(!ok && now["result"] == "refused", "{found}");
    assert_eq!(now["error"], "Not enough in stock.");
    let accept = format!("{}=refused", text(&report));
    assert!(frag(&[&args[..], &["--accept", &accept]].concat()).0);
    let said = printed(&[&args[..], &["--text"]].concat());
    assert!(said.contains(&format!("--accept '{accept}'")), "{said}");

    // The first rule still stops them, even if the app changed elsewhere.
    let same = save(
        "same",
        &SHOP.replace("i.stock - count", "i.stock - count - 0"),
    );
    let (ok, found) = frag(&["--app", text(&same), "reproduce", text(&report)]);
    assert!(
        !ok && found["reports"][0]["now"]["result"] == "fails",
        "{found}"
    );
}

/// Reads a file from a bank and stops at a payment of nothing. The page and the
/// repair look at payments that a report has no room for.
const BANK: &str = r#"app Bank

table payments { id: Int, day: Date, name: Text, cents: Int, share: Int }
table files { id: Int, content: Text, lines: Int }

pub(web) spark add_file(content: Text):
    needs payments.read, payments.write, files.write
    let known = payments.count()
    var added = 0
    for cells in read_csv(content):
        if cells[0] == "Day":
            continue
        let cents = read_decimal(cells[2], 2) ?? 0
        payments.insert(day: read_date(cells[0], "D-M-YYYY") ?? 2026-01-01, name: cells[1], cents: cents, share: 100000 / cents)
        added += 1
    files.insert(content: content, lines: added + known)

page "Bank":
    needs payments.read, files.read
    metric "Payments" payments.count()
    form "Add the payments" -> add_file:
        field content "The file from your bank" file csv, txt
"#;
const FILE: &str = "The file from your bank";

fn write(dir: &Path, name: &str, source: &str) -> PathBuf {
    let app = dir.join(name);
    fs::write(&app, source).unwrap();
    app
}

/// The report of the first thing in a session that didn't work.
fn first_report(session: &Path) -> PathBuf {
    let report = session.with_extension("json");
    let args = ["report", text(session), "1", "--out", text(&report)];
    let (ok, made) = frag(&args);
    assert!(ok, "{made}");
    report
}

/// 300 payments that went through, and then 400 with one of nothing in them.
/// With each comes a repair that works.
fn long_report(dir: &Path) -> (PathBuf, PathBuf) {
    let old = write(dir, "bank.shr", BANK);
    let share = "share: 100000 / cents)";
    let repair = "share: 100000 / max(cents, 1) + payments.count(cents: cents))";
    let new = write(dir, "fixed.shr", &BANK.replace(share, repair));
    let line = |n: usize| {
        let cents = if n == 650 { 0 } else { n % 90 + 10 };
        format!("{}-{}-2026;Shop {n};3,{cents:02}\n", n % 28 + 1, n % 12 + 1)
    };
    let file = |lines: std::ops::Range<usize>| -> String {
        let lines: String = lines.map(line).collect();
        format!("Day;Name;Amount\n{}", lines.replace("3,00", "0,00"))
    };
    let session = dir.join("bank.sqlite");
    let mut desk = Desk::new(&session, &old, "2026-12-20T09:00:00");
    desk.does("Add the payments", json!({"content":file(0..300)}));
    let content = json!({"content":file(300..700)});
    desk.refuses("Add the payments", content, "Division by zero");
    (first_report(&session), new)
}

/// An agent runs this right after somebody's report. What it has to know stood
/// behind thousands of payments, and only the beginning gets read.
#[test]
fn a_report_of_a_large_file_has_a_short_answer() {
    let dir = tempfile::tempdir().unwrap();
    let (report, fixed) = long_report(dir.path());
    let args = ["--app", text(&fixed), "reproduce", text(&report)];
    let read = |text: &str| -> Value { serde_json::from_str(text).unwrap() };

    let short = printed(&args);
    assert!(short.len() < 20_000, "{}", short.len());
    let short = read(&short);
    let whole = read(&printed(&[&args[..], &["--json"]].concat()));
    let [few, all] = [&short, &whole].map(|found| &found["reports"][0]);
    let rows = |item: &Value, table: &str| {
        let changes = item["now"]["changes"].as_array().unwrap().iter();
        let new = changes.filter(|it| it["table"] == table && it["column"] == "id");
        new.count()
    };
    assert_eq!((rows(all, "payments"), rows(all, "files")), (400, 1));
    assert_eq!((rows(few, "payments"), rows(few, "files")), (5, 1));
    let left = &few["not_shown"];
    assert_eq!(left["changes"], json!({"payments":395}), "{left}");
    let kept = all["rows"]["payments"].as_array().unwrap().len();
    assert_eq!(left["rows"], json!({"payments":kept - 5}));
    assert_eq!(few["rows"]["payments"].as_array().unwrap().len(), 5);
    assert_eq!(left["all"], "Use --json for all of it.");
    // Nothing else about it is different, and a text says that it goes on.
    let sent = |item: &Value| {
        item["attempt"]["args"]["content"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert!(sent(all).starts_with(sent(few).trim_end_matches('…')) && sent(few).ends_with('…'));
    assert!(left["letters"].as_u64().unwrap() > 8_000 && all.get("not_shown").is_none());
    for key in ["error", "values", "place", "passes", "id"] {
        assert_eq!(few[key], all[key], "{key}");
    }
    assert_eq!(few["now"]["unseen"], all["now"]["unseen"]);

    let said = printed(&[&args[..], &["--text"]].concat());
    let at = |line: &str| {
        said.find(line)
            .unwrap_or_else(|| panic!("No {line} in {said}"))
    };
    let [works, unseen, first, more] = [
        "it works.\n",
        "  It also looks at rows that are not in the report: ",
        "  payments #301 is new: ",
        "  … and more rows: 395 of payments. Use --json for all.\n",
    ]
    .map(at);
    assert!(works < unseen && unseen < first && first < more, "{said}");
    assert!(
        said.lines().count() < 40 && !said.contains("#306 is new"),
        "{said}"
    );
    assert!(
        said.lines().all(|line| line.chars().count() < 1_500),
        "{said}"
    );
}

#[test]
fn a_short_report_is_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let (mistake, _) = reports(dir.path());
    let fixed = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/tab/v2/tab.shr");
    let args = ["--app", text(&fixed), "reproduce", text(&mistake)];
    let short = printed(&args);
    assert_eq!(short, printed(&[&args[..], &["--json"]].concat()));
    assert!(!short.contains("not_shown") && !short.contains("files"));
}

/// Nobody can type a file again. The only one that fails is in the report.
#[test]
fn a_saved_session_has_the_file_that_failed_beside_it() {
    let dir = tempfile::tempdir().unwrap();
    let (report, _) = long_report(dir.path());
    let whole: Value = serde_json::from_slice(&fs::read(&report).unwrap()).unwrap();
    let out = dir.path().join("try.sqlite");
    let args = ["reproduce", text(&report), "--out", text(&out)];
    let (ok, found) = frag(&args);
    let file = dir.path().join("try.content.csv");
    assert!(ok && found["files"] == json!({"content":file}), "{found}");
    let content = fs::read_to_string(&file).unwrap();
    assert_eq!(whole["attempt"]["args"]["content"], content);
    assert!(!content.contains("Shop"), "{content}");
    // It fails there as it did for them.
    let mut desk = Desk::again(&out, "2026-12-20T09:00:00");
    let sent = json!({"content":content});
    desk.refuses("Add the payments", sent, "Division by zero");
    drop(desk);

    // Neither is ever written over.
    fs::remove_file(&out).unwrap();
    fails(&args, "try.content.csv already exists.");
    assert!(!out.exists());
    fs::remove_file(&file).unwrap();
    let said = printed(&[&args[..], &["--text"]].concat());
    let choose = format!("  Then choose {} for “{FILE}”.\n", file.display());
    assert!(said.contains(&choose), "{said}");
}

/// Two forms for the same action. The first one on the page isn't where they
/// chose it.
#[test]
fn a_file_is_for_the_form_that_they_chose_it_in() {
    let dir = tempfile::tempdir().unwrap();
    let form = |bank: usize| {
        format!(
            "    form \"Bank {bank}\" -> add_file:
        bind bank = {bank}
        field content \"The file from bank {bank}\" file csv, txt\n"
        )
    };
    let app = BANK.replace(
        "add_file(content: Text)",
        "add_file(bank: Int, content: Text)",
    );
    let (page, _) = app.split_once("    form").unwrap();
    let app = write(
        dir.path(),
        "bank.shr",
        &(page.to_owned() + &form(1) + &form(2)),
    );
    let session = dir.path().join("bank.sqlite");
    let content = json!({"content":"Day;Name;Amount\n1-12-2026;Shop;0,00\n"});
    Desk::new(&session, &app, "2026-12-20T09:00:00").refuses("Bank 2", content, "Division by zero");
    let (report, out) = (first_report(&session), dir.path().join("try.sqlite"));
    let said = printed(&["reproduce", text(&report), "--out", text(&out), "--text"]);
    assert!(
        said.contains("try.content.csv for “The file from bank 2”."),
        "{said}"
    );
}

/// A bank can have more columns than there is room for in a long list. The one
/// that matters is often the last.
const WIDE: &str = r#"app Wide

struct Line { name: Text, cents: Int }

table bills { id: Int, lines: Vec<Line> }

pub(web) spark add_file(content: Text):
    needs bills.write
    var lines: Vec<Line> = []
    for cells in read_csv(content):
        lines += [Line { name: cells[0], cents: read_decimal(cells[26], 2) ?? 0 }]
    bills.insert(lines: lines)

page "Wide":
    needs bills.read
    metric "Bills" bills.count()
    form "Add the payments" -> add_file:
        field content "The file from your bank" file csv
"#;

#[test]
fn a_list_is_whole_or_says_that_it_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let app = write(dir.path(), "wide.shr", WIDE);
    let fixed = write(
        dir.path(),
        "fixed.shr",
        &WIDE.replace("cells[26]", "cells[25]"),
    );
    let session = dir.path().join("wide.sqlite");
    let line = |n: usize| format!("Shop {n}{}3,10\n", ";".repeat(25));
    let content = json!({"content":(0..1000).map(line).collect::<String>()});
    let fault = "There is no item 26 in a list of 26.";
    Desk::new(&session, &app, "2026-12-20T09:00:00").refuses("Add the payments", content, fault);
    let report = first_report(&session);
    let args = ["--app", text(&fixed), "reproduce", text(&report)];

    let short = printed(&args);
    assert!(short.len() < 20_000, "{}", short.len());
    let short: Value = serde_json::from_str(&short).unwrap();
    let found = &short["reports"][0];
    let cells = found["values"]["cells"].as_array().unwrap();
    assert_eq!((cells.len(), &cells[25]), (26, &json!("3,10")));
    let mut changes = found["now"]["changes"].as_array().unwrap().iter();
    let lines = changes.find(|it| it["column"] == "lines").unwrap();
    let lines = lines["new"].as_array().unwrap();
    assert_eq!((lines.len(), &lines[20]), (21, &json!("…")));
    assert_eq!(found["not_shown"]["items"], 980);

    let said = printed(&[&args[..], &["--text"]].concat());
    assert!(said.contains(r#""", "3,10"], content"#), "{said}");
    assert!(
        said.lines().all(|line| line.chars().count() < 1_500),
        "{said}"
    );
}
