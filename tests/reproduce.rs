//! Deciding whether a report is fixed, from the command line.
mod support;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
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
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_frag"))
        .args([&args[..], &["--text"]].concat())
        .output()
        .unwrap();
    let said = String::from_utf8(output.stdout).unwrap();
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
