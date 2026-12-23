//! Looking for a case where two versions of an app disagree.
mod support;
use serde_json::{Value, json};
use std::{fs, process::Command};
use support::*;

#[test]
fn a_hunt_finds_a_case_and_writes_a_drill_that_proves_it() {
    let (base, v2) = (example("refunds.shr"), example("v2/refunds.shr"));
    let report = hunt(&v2, &base);
    let case = &report["case"];
    assert_eq!(case["class"], "outcome");
    assert_eq!(case["steps"].as_array().unwrap().len(), 1);
    assert_eq!(case["new"]["reason"], "That is more than Mina paid.");
    let drill = case["drill"].as_str().unwrap();
    assert!(drill.contains("expect blocked \"That is more than Mina paid.\""));
    for (app, passes) in [(&v2, true), (&base, false)] {
        let mut image = image(app);
        image.source = format!("{}\n{drill}", image.source);
        assert_eq!(image.compile().is_ok(), passes, "{drill}");
    }
    let ok = hunt(&example("northwind.shr"), &base);
    assert_eq!(ok["tenant"], "Northwind");
    assert_eq!(ok["case"]["new"]["reason"], SECOND);
}

const SHARES: &str = r#"app Shares

table people { id: Int, home: Bool }
table bills { id: Int, dollars: Int, each: Int }

fn share(dollars: Int, people: Int) -> Int:
    return dollars / people

pub(web) spark leave(person: Int):
    needs people.write
    people.update(person, home: false)

pub(web) spark split(bill: Int):
    needs bills.write, people.read
    let b = bills.get(bill)
    bills.update(bill, each: share(b.dollars, people.count(home: true)))

pub(web) spark edit(bill: Int, dollars: Int):
    needs bills.write, people.read
    require dollars > 0 else "Enter at least one dollar."
    bills.update(bill, dollars: dollars, each: share(dollars, people.count(home: true)))

page "Shares":
    needs people.read, bills.read
    metric "Split so far" bills.sum(each)
    for p in people:
        if p.home:
            button "{p.id} is away" -> leave(p.id)
    for b in bills:
        button "Split {b.id}" -> split(b.id)
        form "Change {b.id}" -> edit:
            bind bill = b.id
            field dollars "Dollars"
"#;
const HOME: &str = r#"{"people":[{"id":1,"home":true}],"bills":[{"id":1,"dollars":90,"each":0}]}"#;

const SPLIT: &str = "each: share(b.dollars, people.count(home: true))";

/// The actions that a mistake takes, in order.
fn steps(mistake: &Value) -> Vec<&str> {
    let steps = mistake["steps"].as_array().unwrap().iter();
    steps.map(|step| step["action"].as_str().unwrap()).collect()
}

#[test]
fn a_hunt_in_one_version_finds_each_mistake_and_the_shortest_way_to_it() {
    let dir = tempfile::tempdir().unwrap();
    let half = SHARES.replace(SPLIT, "each: b.dollars");
    let (old, new) = pair(dir.path(), SHARES, &half, HOME);

    let (ok, report) = frag(&["--app", text(&old), "hunt"]);
    assert!(!ok && report["alone"] == true, "{report}");
    let mistakes = report["mistakes"].as_array().unwrap();
    let mut found: Vec<_> = mistakes.iter().map(steps).collect();
    found.sort_unstable();
    assert_eq!(found, [["leave", "edit"], ["leave", "split"]]);
    assert_eq!(mistakes[0]["error"], "Division by zero");
    assert_eq!(mistakes[0]["place"][0]["in"], "fn share");

    // The first difference is one that goes through now, so comparing stops.
    let (ok, report) = frag(&["--app", text(&new), "hunt", text(&old)]);
    assert!(ok && report["case"]["old"]["result"] == "fails", "{report}");
    assert!(report["case"]["drill"].is_string());
    let (ok, report) = frag(&["--app", text(&new), "hunt"]);
    assert!(!ok, "{report}");
    assert_eq!(report["mistakes"].as_array().unwrap().len(), 1);
    assert_eq!(steps(&report["mistakes"][0]), ["leave", "edit"]);

    // Nobody left that can leave, so the mistake is one step away in a session.
    let file = dir.path().join("live.sqlite");
    let mut session = Session::new(&file, &old);
    let leave = json!({"kind":"choose","choice":"leave"});
    session.act("Ana", &leave).unwrap();
    for args in [
        vec!["--app", text(&file), "hunt"],
        vec!["--app", text(&old), "hunt", text(&file)],
    ] {
        let (ok, report) = frag(&args);
        assert!(!ok && report["start"] == "session", "{report}");
        let mut found = report["mistakes"].as_array().unwrap().iter();
        assert!(found.all(|mistake| steps(mistake).len() == 1), "{report}");
    }

    let (ok, report) = frag(&["--app", text(&example("v2/refunds.shr")), "hunt"]);
    assert!(ok && report["mistakes"] == json!([]), "{report}");
    let still = pair(
        dir.path(),
        "app Still\n\npage \"Still\":\n    text \"Hi\"\n",
        "",
        "{}",
    )
    .0;
    let (ok, report) = frag(&["--app", text(&still), "hunt"]);
    assert!(!ok && report["tried"] == 0, "{report}");
}

#[test]
fn a_hunt_also_looks_in_the_files_of_a_page() {
    let dir = tempfile::tempdir().unwrap();
    let file = |value: &str| {
        format!(
            "{SHARES}    save \"All\" as \"all.csv\":\n        table \"Each\":\n            row {value}\n"
        )
    };
    let each = "90 / people.count(home: true)";
    let (safe, share) = (file("90 / max(people.count(home: true), 1)"), file(each));
    let (old, new) = pair(dir.path(), &safe, &share, HOME);
    let (ok, report) = frag(&["--app", text(&new), "hunt"]);
    let mistakes = report["mistakes"].as_array().unwrap();
    let mut inside = mistakes.iter().map(|mistake| &mistake["place"][0]["in"]);
    assert!(!ok && inside.any(|name| name == "page Shares"), "{report}");

    let (_, wrong) = pair(dir.path(), &safe, &file("people.count(home: true)"), HOME);
    let (_, report) = frag(&["--app", text(&wrong), "hunt", text(&old)]);
    let case = &report["case"];
    assert_eq!(
        (&case["class"], &case["in"]),
        (&json!("page"), &json!("All"))
    );
    assert_eq!(case["old"]["value"], "90", "{case}");
}

/// Without its new line, a text on that path doesn't make the mistake.
#[test]
fn a_path_has_the_lines_of_a_file_in_it() {
    let source = r#"app T

table guests { id: Int, name: Text, seats: Int }

pub(web) spark add(content: Text):
    needs guests.write
    for cells in read_csv(content):
        if cells[0] != "Name":
            guests.insert(name: cells[0], seats: number(cells[1]) ?? 0)

page "T":
    needs guests.read
    metric "Guests" guests.count()
    form "Add" -> add:
        field content "The list" file csv

drill "Two guests":
    human add("Name,Seats\nMaya,2\n")
    expect "Guests" == 1
"#;
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("guests.shr");
    fs::write(&app, source).unwrap();
    let run = Command::new(env!("CARGO_BIN_EXE_frag"))
        .args(["hunt", text(&app), "--tries", "200", "--text"])
        .output()
        .unwrap();
    let said = String::from_utf8([run.stdout, run.stderr].concat()).unwrap();
    assert!(said.contains("Name,Seats\\nM"), "{said}");
}

#[test]
fn a_hunt_takes_one_program_by_itself_like_check_and_test() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    fs::write(path("shares.shr"), SHARES).unwrap();
    fs::write(path("shares.seed.json"), HOME).unwrap();
    let here = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_frag"));
        let run = command.current_dir(dir.path()).args(args).output().unwrap();
        let said = [run.stdout, run.stderr].concat();
        let report: Value = serde_json::from_slice(&said).unwrap();
        (run.status.success(), report)
    };
    // It says that it found something, and so does the exit code.
    let (ok, report) = here(&["hunt", "shares.shr"]);
    assert!(
        !ok && report["alone"] == true && report["found"] == true,
        "{report}"
    );
    assert_eq!(report, here(&["--app", "shares.shr", "hunt"]).1);
    // It is the only one here, so it needs no name.
    assert_eq!(report, here(&["hunt"]).1);
    Session::new(&path("live.sqlite"), &path("shares.shr"));
    let (ok, report) = here(&["hunt", "live.sqlite"]);
    assert!(
        !ok && report["start"] == "session" && report["alone"] == true,
        "{report}"
    );

    // Where there is an app.shr, any other program is the older version of it.
    fs::write(path("app.shr"), SHARES.replace(SPLIT, "each: b.dollars")).unwrap();
    fs::write(path("app.seed.json"), HOME).unwrap();
    for (args, alone) in [
        (&["hunt", "app.shr"][..], true),
        (&["hunt", "shares.shr"], false),
    ] {
        let (_, report) = here(args);
        assert_eq!(report["files"]["new"], "app.shr", "{report}");
        assert_eq!(report["alone"], alone, "{report}");
    }
}

#[test]
fn a_mistake_is_never_taken_for_a_rule() {
    let dir = tempfile::tempdir().unwrap();
    let guard = "    require people.count(home: true) > 0 else \"Nobody is home.\"\n";
    let guarded = SHARES
        .replace(
            "    let b = bills.get(bill)\n",
            &format!("{guard}    let b = bills.get(bill)\n"),
        )
        .replace(
            "    require dollars > 0",
            &format!("{guard}    require dollars > 0"),
        );
    // The rule is gone in the new version, and what it prevented happens.
    let (old, new) = pair(dir.path(), &guarded, SHARES, HOME);
    let (ok, report) = frag(&["--app", text(&new), "hunt", text(&old)]);
    let case = &report["case"];
    assert!(!ok && case["class"] == "outcome", "{report}");
    assert_eq!(case["old"]["result"], "refused");
    assert_eq!(case["new"]["result"], "fails");
    assert!(case["drill"].is_null());
    assert_eq!(report["mistakes"][0]["both"], false);

    // Both make it, and only the title differs.
    let (old, new) = pair(
        dir.path(),
        SHARES,
        &SHARES.replace("\"Split so far\"", "\"Split\""),
        HOME,
    );
    let (ok, report) = frag(&["--app", text(&new), "hunt", text(&old)]);
    assert!(!ok && report["case"]["class"] != "outcome", "{report}");
    assert_eq!(report["mistakes"][0]["both"], true);

    // A drill that counts on it fails as a test. The app still opens, since a
    // session that was saved with such a drill has to.
    let drill = "\ndrill \"Nobody is home\":\n    human leave(1)\n    human split(1) expect blocked \"Division by zero\"\n";
    let blessed = pair(dir.path(), &format!("{SHARES}{drill}"), "", HOME).0;
    let (ok, report) = frag(&["test", text(&blessed), "--json"]);
    assert!(!ok, "{report}");
    let said = report.to_string();
    assert!(said.contains("a mistake in the app, not a rule"), "{said}");
    drop(Session::new(&dir.path().join("blessed.sqlite"), &blessed));
}

#[test]
fn a_rule_in_place_of_a_mistake_does_not_hide_another_change() {
    let dir = tempfile::tempdir().unwrap();
    let guard = "    require people.count(home: true) > 0 else \"Nobody is home.\"\n";
    let read = "    let b = bills.get(bill)\n";
    let guarded = SHARES.replace(read, &format!("{guard}{read}")).replace(
        "    require dollars > 0",
        &format!("{guard}    require dollars > 0"),
    );
    // Nothing else changed, so the fix is the news, and a drill keeps it.
    let (old, new) = pair(dir.path(), SHARES, &guarded, HOME);
    let (ok, report) = frag(&["--app", text(&new), "hunt", text(&old)]);
    let case = &report["case"];
    assert!(ok && case["class"] == "repaired", "{report}");
    assert_eq!(case["old"]["result"], "fails");
    assert_eq!(case["new"]["reason"], "Nobody is home.");
    let drill = case["drill"].as_str().unwrap();
    assert!(
        drill.contains("expect blocked \"Nobody is home.\""),
        "{drill}"
    );

    // One that also lets a person enter nothing has to say that instead.
    let empty = guarded.replace("require dollars > 0", "require dollars >= 0");
    let home = HOME.replace("true", "false");
    let start = r#"{"id":1,"home":false},{"id":2,"home":true}"#;
    let home = home.replace(r#"{"id":1,"home":false}"#, start);
    let (old, new) = pair(dir.path(), SHARES, &empty, &home);
    let (ok, report) = frag(&["--app", text(&new), "hunt", text(&old)]);
    let case = &report["case"];
    assert!(ok && case["class"] == "outcome", "{report}");
    assert_eq!(case["old"]["reason"], "Enter at least one dollar.");
    assert_eq!(case["new"]["result"], "goes_through");
}

const ORDERS: &str = r#"app Orders

table customers { id: Int, name: Text }
table orders { id: Int, customer: Int, sent: Bool }

pub(web) spark send(order: Int):
    needs customers.read, orders.write
    let o = orders.get(order)
    let c = customers.get(o.customer)
    require c.name != "" else "No name."
    orders.update(order, sent: true)

page "Orders":
    needs orders.read
    for o in orders:
        if not o.sent:
            button "Send {o.id}" -> send(o.id)
"#;

#[test]
fn a_mistake_is_listed_once_and_only_called_old_if_it_is() {
    let dir = tempfile::tempdir().unwrap();
    // Each of these orders is for another customer who is not there.
    let orders: Vec<_> = (1..=30)
        .map(|id| json!({"id":id,"customer":7000 + id,"sent":false}))
        .collect();
    let seed = json!({"customers":[],"orders":orders}).to_string();
    let other = ORDERS.replace("customers.get(o.customer)", "customers.get(order / 0)");
    let (old, new) = pair(dir.path(), ORDERS, &other, &seed);
    let (ok, report) = frag(&["--app", text(&old), "hunt"]);
    let mistakes = report["mistakes"].as_array().unwrap();
    assert!(!ok && mistakes.len() == 1, "{report}");
    assert_eq!(mistakes[0]["error"], "Missing customers #7001");

    // It fails at the same button for another reason, and that is new.
    let (ok, report) = frag(&["--app", text(&new), "hunt", text(&old)]);
    let mistakes = report["mistakes"].as_array().unwrap();
    assert!(!ok && mistakes.len() == 1, "{report}");
    assert_eq!(mistakes[0]["error"], "Division by zero");
    assert_eq!(mistakes[0]["both"], false);

    // An edit that does not fix it, in the same statement.
    let edited = ORDERS.replace("customers.get(o.customer)", "customers.get(o.customer + 0)");
    let (old, new) = pair(dir.path(), ORDERS, &edited, &seed);
    let (ok, report) = frag(&["--app", text(&new), "hunt", text(&old)]);
    assert!(!ok && report["mistakes"][0]["both"] == true, "{report}");

    // A helper that fails in both, now also in an action that is new.
    let spark = "pub(web) spark tip(bill: Int):\n    needs bills.write\n    bills.update(bill, each: share(1, 0))\n\npage";
    let button = "        button \"Split {b.id}\" -> split(b.id)\n";
    let tip = format!("        button \"Tip {{b.id}}\" -> tip(b.id)\n{button}");
    let tipped = SHARES.replace("page", spark).replace(button, &tip);
    let (old, new) = pair(dir.path(), SHARES, &tipped, HOME);
    let (_, report) = frag(&["--app", text(&new), "hunt", text(&old)]);
    let mut mistakes = report["mistakes"].as_array().unwrap().iter();
    let tip = mistakes.find(|mistake| steps(mistake) == ["tip"]).unwrap();
    assert_eq!(tip["both"], false, "{report}");
}

#[test]
fn a_mistake_on_a_supposed_row_counts_too() {
    let dir = tempfile::tempdir().unwrap();
    let body = "    bills.update(bill, each: share(b.dollars, people.count(home: true)))\n";
    let rare = format!("    let rest = share(1, b.dollars - 4321)\n{body}");
    // Nobody can enter another amount.
    let fixed = &SHARES[..SHARES.find("        form \"Change").unwrap()];
    let (old, new) = pair(dir.path(), fixed, &fixed.replace(body, &rare), HOME);
    let (ok, report) = frag(&["--app", text(&new), "hunt", text(&old)]);
    let case = &report["case"];
    assert!(case["supposing"]["value"] == 4321, "{report}");
    assert_eq!(case["new"]["result"], "fails");
    assert!(!ok);
}

const COUPONS: &str = r#"app Coupons

table coupons { id: Int, uses: Int }
table carts { id: Int, coupon: Int, total: Int }

pub(web) spark redeem(cart: Int, coupon: Int):
    needs coupons.write, carts.write
    let c = coupons.get(coupon)
    let k = carts.get(cart)
    require k.coupon == 0 else "This cart already has a coupon."
    require c.uses < 3 else "Used up."
    coupons.update(coupon, uses: c.uses + 1)
    carts.update(cart, coupon: coupon)

page "Coupons":
    needs coupons.read, carts.read
    metric "Discounted" coupons.sum(uses)
    for k in carts:
        text "Cart {k.id}"
        if k.total < 500:
            button "Use it on cart {k.id}" -> redeem(k.id, 1)
"#;

#[test]
fn a_hunt_goes_several_steps_deep_and_explains_what_it_had_to_suppose() {
    let dir = tempfile::tempdir().unwrap();
    let carts: Vec<_> = (1..=5)
        .map(|id| json!({"id":id,"coupon":0,"total":100}))
        .collect();
    let seed = json!({"coupons":[{"id":1,"uses":0}],"carts":carts}).to_string();
    let case = |old: &str, new: &str, seed: &str| {
        let (old, new) = pair(dir.path(), old, new, seed);
        hunt(&new, &old)
    };

    let looser = COUPONS.replace("c.uses < 3", "c.uses < 4");
    let deep = case(COUPONS, &looser, &seed);
    assert_eq!(deep["case"]["steps"].as_array().unwrap().len(), 4, "{deep}");
    assert_eq!(deep["case"]["old"]["reason"], "Used up.");
    assert!(deep["case"]["drill"].as_str().unwrap().contains("== 4"));

    // One cart cannot use a coupon three times, but another row could.
    let one = json!({"coupons":[{"id":1,"uses":0}],"carts":[carts[0]]}).to_string();
    let supposed = case(COUPONS, &looser, &one);
    assert_eq!(
        supposed["case"]["supposing"],
        json!({"table":"coupons","id":1,"column":"uses","was":0,"value":3})
    );
    assert!(supposed["case"]["drill"].is_null());

    let hidden = case(COUPONS, &COUPONS.replace("< 500", "< 50"), &seed);
    assert_eq!(hidden["case"]["class"], "shown");
    assert_eq!(hidden["case"]["new"]["result"], "not_offered");
    let worded = case(
        COUPONS,
        &COUPONS.replace("Cart {k.id}\"", "#{k.id}\""),
        &seed,
    );
    assert_eq!(worded["case"]["class"], "page");
    // A drill can check any text of the page since `expect "…"`.
    let reason = worded["case"]["no_drill"].as_str().unwrap();
    assert!(
        reason.ends_with("with `expect \"…\"` in your own."),
        "{reason}"
    );
    assert_eq!(worded["case"]["old"]["value"], "Cart 1");
}

#[test]
fn a_hunt_that_finds_nothing_names_what_it_never_reached() {
    let dir = tempfile::tempdir().unwrap();
    // The page never offers a cart that the new rule would refuse.
    let guarded = COUPONS.replace(
        "    require c.uses",
        "    require k.total < 500 else \"Too large.\"\n    require c.uses",
    );
    let seed = r#"{"coupons":[{"id":1,"uses":0}],"carts":[{"id":1,"coupon":0,"total":100}]}"#;
    let (old, new) = pair(dir.path(), COUPONS, &guarded, seed);
    let report = hunt(&new, &old);
    assert_eq!(report["found"], false, "{report}");
    assert_eq!(report["ran_out"], false);
    assert_eq!(report["never_reached"][0]["seen"], "never refused anyone");
    let (_, short) = frag(&["--app", text(&new), "hunt", text(&old), "--tries", "1"]);
    assert_eq!(short["ran_out"], true, "{short}");
}

#[test]
fn a_hunt_that_finds_nothing_says_how_deep_it_looked() {
    let dir = tempfile::tempdir().unwrap();
    let source = "app Jars\n\ntable jars { id: Int, name: Text }\n\npub(web) spark fill(name: Text):\n    needs jars.write\n    jars.insert(name: name)\n\npage \"Jars\":\n    needs jars.read\n    metric \"Jars\" jars.count()\n    form \"Fill\" -> fill:\n        field name \"Name\"\n";
    let app = dir.path().join("jars.shr");
    fs::write(&app, source).unwrap();
    let read = |args: &[&str]| {
        let (_, said) = frag(&[&["--app", text(&app), "hunt", "--text"], args].concat());
        said.as_str().unwrap_or_else(|| panic!("{said}")).to_owned()
    };
    let further = "shows sooner on rows that people have";
    let said = read(&["--tries", "1"]);
    assert!(
        said.contains("No mistake found in up to 1 decision in a row."),
        "{said}"
    );
    assert!(said.contains(further), "{said}");
    // With all the time it wanted, there is nothing to advise.
    let said = read(&["--steps", "2"]);
    assert!(
        said.contains("No mistake found in up to 2 decisions in a row."),
        "{said}"
    );
    assert!(!said.contains(further), "{said}");
}

/// The form wants five names, and it can't guess that. A drill can.
#[test]
fn a_hunt_that_stays_at_the_first_form_says_how_to_get_past_it() {
    let dir = tempfile::tempdir().unwrap();
    let source = "app Games\n\ntable games { id: Int, one: Text, points: Int = 0 }\n\npub(web) spark begin(names: Text):\n    needs games.write\n    require len(split(names, \"-\")) == 5 else \"Write five names.\"\n    games.insert(one: names)\n\npub(web) spark score(game: Int):\n    needs games.write\n    let found = games.get(game)\n    games.update(game, points: found.points + 1 + 0 / (2 - found.points))\n\npage \"Games\":\n    needs games.read\n    if games.count() == 0:\n        form \"Begin\" -> begin:\n            field names \"Who\"\n    for game in games:\n        button \"Score\" -> score(game.id)\n\ndrill \"Five begin\":\n    human begin(\"Ana-Ben-Cas-Dee-Eva\")\n    expect score(1)\n";
    let app = dir.path().join("games.shr");
    let kept = dir.path().join("rows.sqlite");
    fs::write(&app, source).unwrap();
    let (fine, report) = frag(&["hunt", text(&app)]);
    assert!(fine, "{report}");
    let tip = report["tip"].as_str().unwrap();
    assert!(
        tip.contains("--after \"DRILL\" --keep rows.sqlite"),
        "{tip}"
    );
    let (_, said) = frag(&["hunt", text(&app), "--text"]);
    assert!(said.as_str().unwrap().contains(tip), "{said}");
    // What it says to do finds more.
    let (fine, said) = frag(&["look", text(&app), "--after", "Five", "--keep", text(&kept)]);
    assert!(fine, "{said}");
    let (_, report) = frag(&["hunt", text(&kept)]);
    assert_eq!(
        report["mistakes"][0]["error"], "Division by zero",
        "{report}"
    );
    assert!(report["tip"].is_null());
}

#[test]
fn a_hunt_can_begin_with_a_sessions_own_rows() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("live.sqlite");
    let mut session = Session::new(&file, &example("northwind.shr"));
    session.refund("Lee", 1, 20).unwrap();
    let before = fs::read(&file).unwrap();
    let report = hunt(&example("v2/refunds.shr"), &file);
    assert_eq!(report["start"], "session");
    assert_eq!(report["tenant"], "Northwind", "their rule comes along");
    assert_eq!(
        report["case"]["new"]["reason"],
        "That is more than Mina paid."
    );
    assert!(report["case"]["drill"].is_null());
    assert_eq!(fs::read(&file).unwrap(), before);
}

const PROMOS: &str = r#"app Promos

enum Kind { Cash, Card }
table orders { id: Int, code: Text, off: Int, left: Int }

pub(web, agent) spark discount(order: Int):
    needs orders.write
    let o = orders.get(order)
    orders.update(order, off: o.off + 10)

pub(web) spark apply(order: Int, code: Text):
    needs orders.write
    let o = orders.get(order)
    orders.update(order, left: o.left - 5)

pub(web) spark take(order: Int):
    needs orders.write
    let o = orders.get(order)
    orders.update(order, left: o.left - 1)

page "Promos":
    needs orders.read
    metric "Off" orders.sum(off)
    metric "Left" orders.sum(left)
    for o in orders:
        button "Discount {o.id}" -> discount(o.id)
        button "Take {o.id}" -> take(o.id)
        form "Code {o.id}" -> apply:
            bind order = o.id
            field code "Code"
"#;

fn promos(change: &[(&str, &str)], count: i64) -> Value {
    let dir = tempfile::tempdir().unwrap();
    let mut new = PROMOS.to_owned();
    for (from, to) in change {
        assert!(new.contains(from), "{from}");
        new = new.replace(from, to);
    }
    let orders: Vec<_> = (1..=count)
        .map(|id| json!({"id":id,"code":if id == 2 {"SPRING"} else {""},"off":0,"left":9}))
        .collect();
    let seed = json!({"orders":orders}).to_string();
    let (old, new) = pair(dir.path(), PROMOS, &new, &seed);
    hunt(&new, &old)
}

#[test]
fn a_hunt_also_plays_the_agents_side() {
    // A person can still do it, so only an agent would notice.
    let report = promos(
        &[("pub(web, agent) spark discount", "pub(web) spark discount")],
        2,
    );
    let case = &report["case"];
    assert_eq!(case["steps"][0]["actor"], "Agent", "{report}");
    assert_eq!(case["old"]["result"], "waits");
    assert_eq!(case["new"]["result"], "not_offered");

    // The new read makes an agent's draft go stale when another order changes.
    let scan = "    orders.update(order, off: o.off + 10)";
    let read = "    require orders.sum(off) < 900 else \"No more.\"\n    orders.update(order, off: o.off + 10)";
    let report = promos(&[(scan, read)], 2);
    let case = &report["case"];
    assert_eq!(case["new"]["result"], "stale", "{report}");
    let last = case["steps"].as_array().unwrap().last().unwrap();
    assert_eq!(
        (&last["actor"], &last["drafted_by"], &last["action"]),
        (&json!("Reviewer"), &json!("Agent"), &json!("discount"))
    );
    let drill = case["drill"].as_str().unwrap();
    assert!(
        drill.contains("\"approving discount(1) is refused\""),
        "{drill}"
    );
}

#[test]
fn a_hunt_fills_in_a_form_the_way_its_page_shows_it() {
    let report = promos(
        &[
            ("take(order: Int)", "take(order: Int, count: Int)"),
            ("o.left - 1)", "o.left - count)"),
            (
                "button \"Take {o.id}\" -> take(o.id)",
                "form \"Take {o.id}\" -> take:\n            bind order = o.id\n            field count \"How many\" default 1",
            ),
        ],
        2,
    );
    // One at a time works as before. The difference is taking two.
    let case = &report["case"];
    assert_eq!(case["steps"][0]["args"], json!({"count":2,"order":1}));
    assert_eq!(case["new"]["result"], "goes_through", "{report}");
}

#[test]
fn a_hunt_leaves_no_field_blank_that_has_to_be_filled_in() {
    let app = r#"app Work

table work { id: Int, who: Text, what: Text, minutes: Int }

pub(web) spark add(who: Text, what: Text, minutes: Int, day: Date):
    needs work.write
    require minutes > 0 else "That is no work."
    require trim(who) != "" and what != " " else "Say who did what."
    work.insert(who: who, what: what, minutes: minutes)

page "Work":
    needs work.read
    metric "Entries" work.count()
    form "Add" -> add:
        field who "Who"
        field what "What"
        field minutes "Minutes" default 30
        field day "Day" default today()
"#;
    let dir = tempfile::tempdir().unwrap();
    let new = app.replace("minutes > 0", "minutes >= 0");
    let (old, new) = pair(dir.path(), app, &new, r#"{"work":[]}"#);
    let (_, report) = frag(&["--app", text(&new), "hunt", text(&old), "--tries", "200"]);
    let args = &report["case"]["steps"][0]["args"];
    assert_eq!(args["minutes"], 0, "{report}");
}

#[test]
fn a_hunt_tries_what_the_rows_hold_and_reaches_a_long_list() {
    let expired = "    for other in orders:\n        if other.code == code and other.id != order:\n            fail Promo.Expired\n    orders.update(order, left: o.left - 5)";
    let report = promos(
        &[
            ("enum Kind { Cash, Card }", "enum Promo { Expired }"),
            ("    orders.update(order, left: o.left - 5)", expired),
            (
                "apply(order: Int, code: Text):\n    needs orders.write",
                "apply(order: Int, code: Text):\n    needs orders.write\n    fails {Promo}",
            ),
        ],
        2,
    );
    assert_eq!(
        report["case"]["steps"][0]["args"]["code"], "SPRING",
        "{report}"
    );

    // No number in the code points at this one row among two hundred.
    let one = "    require o.left != 9 or o.code != \"SPRING\" else \"Expired.\"\n    orders.update(order, off: o.off + 10)";
    let report = promos(&[("    orders.update(order, off: o.off + 10)", one)], 200);
    assert_eq!(report["case"]["new"]["reason"], "Expired.", "{report}");
    assert!(report["case"]["supposing"].is_null());
}

#[test]
fn a_hunt_says_when_a_drill_already_covers_what_it_found() {
    let (base, v2) = (example("refunds.shr"), example("v2/refunds.shr"));
    let drill = hunt(&v2, &base)["case"]["drill"]
        .as_str()
        .unwrap()
        .to_owned();
    let dir = tempfile::tempdir().unwrap();
    let pasted = variant(dir.path(), "pasted", |_| {
        format!("{}\n{drill}", fs::read_to_string(&v2).unwrap())
    });
    let case = &hunt(&pasted, &base)["case"];
    assert!(case["drill"].is_null());
    let title = case["covered_by"].as_str().unwrap();
    assert!(drill.contains(title), "{title}");
}

#[test]
fn a_drill_covers_a_case_only_if_the_old_version_fails_it() {
    let dir = tempfile::tempdir().unwrap();
    let seed = r#"{"coupons":[{"id":1,"uses":2}],"carts":[
        {"id":1,"coupon":0,"total":100},{"id":2,"coupon":0,"total":100}]}"#;
    let limit = r#"
drill "redeem(1, 1) is refused":
    human redeem(2, 1)
    human redeem(1, 1) expect blocked "Used up."
"#;
    let lock = r#"
pub(web) spark lock(cart: Int):
    needs carts.write
    carts.update(cart, total: 0)
"#;
    let old = format!(
        "{}{limit}",
        COUPONS.replace("\npage", &format!("{lock}\npage")).replace(
            "    metric",
            "    for k in carts:\n        button \"Lock {k.id}\" -> lock(k.id)\n    metric",
        )
    );
    let closed = "require k.total > 0 else \"Locked.\"\n    require c.uses";
    let new = old.replace("require c.uses", closed);
    let (old, new) = pair(dir.path(), &old, &new, seed);
    // That drill is about the limit, so it keeps its title.
    let case = &hunt(&new, &old)["case"];
    assert!(case["covered_by"].is_null(), "{case}");
    let drill = case["drill"].as_str().unwrap();
    assert!(drill.contains("is refused after lock("), "{drill}");
}

#[test]
fn a_button_that_kept_its_label_is_pressed_on_both_sides() {
    let dir = tempfile::tempdir().unwrap();
    let app = r#"app Shop

table orders { id: Int, buyer: Text, total: Int }

pub(web) spark discount(order: Int, dollars: Int):
    needs orders.write
    let o = orders.get(order)
    orders.update(order, total: o.total - dollars)

page "Shop":
    needs orders.read
    metric "Total" orders.sum(total)
    for o in orders:
        button "Give a discount" -> discount(o.id, 5)
"#;
    let seed =
        r#"{"orders":[{"id":1,"buyer":"Mina","total":60},{"id":2,"buyer":"Lee","total":95}]}"#;
    let (old, new) = pair(dir.path(), app, &app.replace("o.id, 5", "o.id, 50"), seed);
    let case = &hunt(&new, &old)["case"];
    assert_eq!(case["class"], "outcome", "{case}");
    let step = &case["steps"][0];
    assert_eq!(step["args"]["dollars"], 50);
    // Each row has the same label, so the order says which one it was.
    assert_eq!(step["was"]["args"]["dollars"], 5);
    assert_eq!(step["was"]["args"]["order"], step["args"]["order"]);
    assert!(case["drill"].as_str().unwrap().contains("== 105"), "{case}");

    // A button that is gone is still gone.
    let gone = app.replace(
        "\"Give a discount\" -> discount(o.id, 5)",
        "\"Free\" -> discount(o.id, 60)",
    );
    let (old, new) = pair(dir.path(), app, &gone, seed);
    assert_eq!(hunt(&new, &old)["case"]["class"], "shown");
}

#[test]
fn a_hunt_says_why_there_is_no_drill_and_which_file_one_belongs_in() {
    let (base, northwind) = (example("refunds.shr"), example("northwind.shr"));
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("desk.sqlite");
    drop(Session::new(&file, &base));
    let report = hunt(&example("v2/refunds.shr"), &file);
    let reason = report["case"]["no_drill"].as_str().unwrap();
    assert!(reason.contains("the app's rows"), "{reason}");

    // Their version of the base is what they run already.
    let same = ["--app", text(&base), "hunt", text(&northwind)];
    fails(&same, "Northwind's version is the same on both");
    let quick = ["--app", text(&northwind), "hunt", text(&base)];
    fails(&[&quick[..], &["--seconds", "0"]].concat(), "at least 1");
}
