//! `frag look`: the page of an app as text, after some steps.
mod support;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use support::{frag, text};

const NOW: &str = "2026-07-04T09:00";

const LENT: &str = r#"
app Lent

enum Kind { Book, HandTool "Hand tool" }

table tools { id: Int, name: Text, kind: Kind, cents: Int, note: Text }
table loans { id: Int, tool: Int, who: Text, due: Date?, back: Date? }

pub(web, agent) spark add(name: Text, kind: Kind, cents: Int, note: Text):
    needs tools.write
    require tools.count(name: name) == 0 else "You have a {name} already."
    tools.insert(name: name, kind: kind, cents: cents, note: note)

pub(web) spark add_list(content: Text):
    needs tools.write
    var count = 0
    for cells in read_csv(content):
        tools.insert(name: cells[0], kind: Kind.Book, cents: read_decimal(cells[1], 2) ?? 0, note: "")
        count += 1
    say "Added {count}."

pub(web) spark lend(tool: Int, who: Text, due: Date?):
    needs tools.read, loans.write
    let found = tools.get(tool)
    require due == none or due >= today() else "That day has passed."
    loans.insert(tool: tool, who: who, due: due, back: none)
    say "{who} has the {found.name}."

pub(web) spark give_back(loan: Int):
    needs loans.write
    loans.update(loan, back: today())

pub(web) spark postpone(loan: Int, due: Date):
    needs loans.write
    loans.update(loan, due: due)

pub(web) spark remove(tool: Int):
    needs tools.write, loans.read
    require loans.count(tool: tool, back: none) == 0 else "Somebody has it."
    tools.delete(tool)

page "Lent":
    needs tools.read, loans.read
    let out = loans.count(back: none)
    let late = loans.count(back: none, due < today())
    title "Lent tools"
    metric "Lent out" out
    metric "Late" late tone danger if late > 0
    metric "Worth" tools.sum(cents) decimals 2
    tabs:
        tab "Lent out":
            if out == 0:
                text "Nobody has a tool of yours."
            table "Tool", "Who", "Back on":
                for loan in loans where loan.back == none by due, id:
                    let tool = tools.get(loan.tool)
                    row tool.name, loan.who, format(loan.due ?? today(), "D MMM") tone danger if loan.due != none and loan.due < today():
                        button "It's back" detail tool.name -> give_back(loan.id)
                        details "Change":
                            form "Save" detail tool.name -> postpone:
                                bind loan = loan.id
                                field due "Back on" default loan.due
            form "Lend it" -> lend:
                field tool "Which tool" from tools show name
                field who "Who gets it"
                field due "Back on" default today() + 14
        tab "All tools ({tools.count()})":
            search "Find a tool":
                for tool in tools by name:
                    panel:
                        heading tool.name
                        fact "Kind" "{tool.kind}"
                        fact "Paid" decimal(tool.cents, 2)
                        if tool.note != "":
                            text tool.note
                        details "More":
                            copy "Copy it" "{tool.name}, {decimal(tool.cents, 2)}"
                            button "Delete" detail tool.name confirm "Delete the {tool.name}?" tone danger -> remove(tool.id)
            print "Print it":
                save "Save it" as "tools.csv":
                    table "Tool", "Paid":
                        for tool in tools by name:
                            row tool.name, decimal(tool.cents, 2)
        tab "Add":
            form "Add a tool" -> add:
                field name "Name"
                field kind "Kind"
                field cents "Paid" decimals 2 default 0
                field note "Note" optional lines 3
            form "Add a list" -> add_list:
                field content "The list" file csv

drill "A tool comes back late":
    today 2026-03-01
    human add("Hammer", Kind.HandTool, 3000, "")
    human lend(4, "Ana", 2026-03-15)
    today 2026-03-17
    expect "Late" == 1
    human give_back(2)
    expect "Late" == 0
"#;

const FAILS: &str = r#"
drill "A saw stays":
    human add("Saw", Kind.HandTool, 1000, "")
    expect "Late" == 1
"#;

/// The app with three tools, one of which somebody has too long.
fn lent(dir: &Path) -> PathBuf {
    let app = dir.join("lent.shr");
    fs::write(&app, LENT).unwrap();
    let rows = json!({"tools":[
        {"id":1,"name":"Drill","kind":"HandTool","cents":8950,"note":"Bits are in the box."},
        {"id":2,"name":"Dune","kind":"Book","cents":1250,"note":""},
        {"id":3,"name":"Drill bits","kind":"HandTool","cents":2000,"note":""}],
        "loans":[{"id":1,"tool":2,"who":"Ben","due":"2026-06-30","back":null}]});
    fs::write(dir.join("lent.seed.json"), rows.to_string()).unwrap();
    app
}

/// Everything that `frag look` prints about this file, and how it ends. What it
/// says about a mistake comes last.
fn look(file: &Path, args: &[&str]) -> (bool, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_frag"));
    command.env("SHRAPNEL_NOW", NOW).arg("look").arg(file);
    let output = command.args(args).output().unwrap();
    let said = [output.stdout, output.stderr].concat();
    (output.status.success(), String::from_utf8(said).unwrap())
}

fn sees(file: &Path, args: &[&str]) -> String {
    let (fine, page) = look(file, args);
    assert!(fine, "{args:?}\n{page}");
    page
}

fn data(file: &Path, args: &[&str]) -> Value {
    serde_json::from_str(&sees(file, &[args, &["--json"]].concat())).unwrap()
}

/// The last line, of steps that stop there.
fn stops(file: &Path, args: &[&str]) -> String {
    let (fine, page) = look(file, args);
    assert!(!fine, "{args:?}\n{page}");
    page[page.rfind("Stopped at").expect(&page)..]
        .trim_end()
        .into()
}

fn has(page: &str, lines: &[&str]) {
    for line in lines {
        assert!(page.contains(line), "{line}\n--- isn't in\n{page}");
    }
}

fn lacks(page: &str, lines: &[&str]) {
    for line in lines {
        assert!(!page.contains(line), "{line}\n--- is in\n{page}");
    }
}

#[test]
fn a_page_is_text_with_everything_that_somebody_can_do() {
    let dir = tempfile::tempdir().unwrap();
    let app = lent(dir.path());
    assert_eq!(
        sees(&app, &[]),
        r#"Page "Lent", Saturday 2026-07-04 09:00
# Lent tools
Lent out: 1 · Late: 1 (danger) · Worth: 122.00

Tabs: Lent out (open) | All tools (3) | Add
  Tool  Who  Back on
  Dune  Ben  30 Jun   (danger)  [It's back: Dune]  Closed: Change
  Form [Lend it]
    Which tool: (empty) · one of Drill, Drill bits, Dune
    Who gets it: (empty) · text
    Back on: 2026-07-18 · date, optional
"#
    );
    assert_eq!(
        sees(&app, &["open All tools", "open Drill > More"]),
        r#"Page "Lent", Saturday 2026-07-04 09:00
# Lent tools
Lent out: 1 · Late: 1 (danger) · Worth: 122.00

Tabs: Lent out | All tools (3) (open) | Add
  Search "Find a tool": (empty)
  - Drill
    Kind: Hand tool · Paid: 89.50
    Bits are in the box.
    Open: More
      [Copy it] copies "Drill, 89.50"  [Delete: Drill] (danger) asks "Delete the Drill?"
  - Drill bits
    Kind: Hand tool · Paid: 20.00
    Closed: More
  - Dune
    Kind: Book · Paid: 12.50
    Closed: More
  [Save it] saves tools.csv
  [Print it] puts this on paper
"#
    );
    has(
        &sees(&app, &["open add"]),
        &[r#"Tabs: Lent out | All tools (3) | Add (open)
  Form [Add a tool]
    Name: (empty) · text
    Kind: (empty) · one of Book, Hand tool
    Paid: 0.00 · amount
    Note: (empty) · text of some lines, optional
  Form [Add a list]
    The list: (empty) · @FILE.csv
"#],
    );
}

#[test]
fn steps_do_what_somebody_would_do() {
    let dir = tempfile::tempdir().unwrap();
    let app = lent(dir.path());
    let steps = [
        "fill \"which tool\": drill bits",
        "fill Who: Ana",
        "press Lend it",
        "press It’s back: dune",
    ];
    assert_eq!(
        sees(&app, &steps),
        r#"Pressed [Lend it] with Which tool: Drill bits · Who gets it: Ana
  It says "Ana has the Drill bits."
Pressed [It's back: Dune]

Page "Lent", Saturday 2026-07-04 09:00
# Lent tools
Lent out: 1 · Late: 0 · Worth: 122.00

Tabs: Lent out (open) | All tools (3) | Add
  Tool        Who  Back on
  Drill bits  Ana  18 Jul   [It's back: Drill bits]  Closed: Change
  Form [Lend it]
    Which tool: (empty) · one of Drill, Drill bits, Dune
    Who gets it: (empty) · text
    Back on: 2026-07-18 · date, optional

Undo: It's back · Dune
"#
    );
    // The same steps give the same page, and the file is as it was.
    assert_eq!(sees(&app, &steps), sees(&app, &steps));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);

    let page = sees(
        &app,
        &[
            "press It's back",
            "undo",
            "look",
            "redo",
            "now 2026-07-05 10:00",
        ],
    );
    has(
        &page,
        &[
            "Undid: It's back · Dune\n",
            "Redo: It's back · Dune\n",
            "Redid: It's back · Dune\n",
            "Sunday 2026-07-05 10:00",
        ],
    );
    assert_eq!(page.matches("Page \"Lent\"").count(), 2);
    // Nothing happened after that `look`.
    let page = sees(&app, &["open Add", "look"]);
    assert_eq!(page.matches("Page \"Lent\"").count(), 1);
}

#[test]
fn a_form_keeps_what_is_filled_in_until_it_goes_through() {
    let dir = tempfile::tempdir().unwrap();
    let app = lent(dir.path());
    let list = dir.path().join("more.csv");
    fs::write(&list, "Emma,12.50\r\nIlium,9\r\n").unwrap();
    let file = format!("fill The list: @{}", list.display());
    // A field in another tab opens it.
    let page = sees(&app, &["fill Name: Dune", "fill Paid: 12,50"]);
    has(
        &page,
        &[
            "Add (open)",
            "Name: Dune · text, filled in\n",
            "Kind: (empty) · one of Book, Hand tool\n",
            "Paid: 12.50 · amount, filled in\n",
        ],
    );
    let page = sees(
        &app,
        &[
            "fill Name: Dune",
            "press Add a tool",
            "fill Paid: 12.345",
            "press Add a tool",
            "fill Paid: 1,250",
            "fill Kind: hand",
            "press Add a tool",
            "fill Name: Spade: the red one",
            "fill Note: @@home",
            "press Add a tool",
            &file,
            "press Add a list",
            "open All",
        ],
    );
    assert_eq!(
        page.split("\n\n").next().unwrap(),
        r#"Not sent [Add a tool]:
  Kind: Choose a listed option for “Kind”.
Not sent [Add a tool]:
  Kind: Choose a listed option for “Kind”.
  Paid: It isn’t clear which amount this is. Write it as 1234.50 or 1,234.50.
Refused [Add a tool]: You have a Dune already.
Pressed [Add a tool] with Name: Spade: the red one · Kind: Hand tool · Paid: 1,250.00 · Note: @home
Pressed [Add a list] with The list: 2 lines
  It says "Added 2.""#
    );
    has(
        &page,
        &[
            "All tools (6) (open)",
            "- Emma\n    Kind: Book · Paid: 12.50",
            "- Spade: the red one\n    Kind: Hand tool · Paid: 1,250.00\n    @home",
        ],
    );
}

#[test]
fn a_page_that_moves_on_takes_a_form_along_with_what_was_in_it() {
    let dir = tempfile::tempdir().unwrap();
    let app = lent(dir.path());
    let page = sees(
        &app,
        &["fill Change > Back on: 2026-08-01", "press It's back: Dune"],
    );
    has(
        &page,
        &["Gone with its form, and not sent: Back on: 2026-08-01\n"],
    );
}

#[test]
fn a_name_that_fits_several_or_nothing_stops_with_what_there_is() {
    let dir = tempfile::tempdir().unwrap();
    let app = lent(dir.path());
    assert_eq!(
        stops(&app, &["press Delete", "press It's back"]),
        "Stopped at `press Delete`. 3 fit \"Delete\". Write which one you mean:\n  \
         press Delete: Drill\n  press Delete: Drill bits\n  press Delete: Dune"
    );
    // Each of those is only about one, also where one name begins like another.
    has(
        &sees(&app, &["press Delete: Drill"]),
        &["[Delete: Drill] asks \"Delete the Drill?\" Answered yes.\nPressed [Delete: Drill]\n"],
    );
    assert_eq!(
        stops(&app, &["press Lend out"]),
        "Stopped at `press Lend out`. There is no button \"Lend out\". Closest is \"Lend it\"."
    );
    assert_eq!(
        stops(&app, &["press Who gets it"]),
        "Stopped at `press Who gets it`. There is no button \"Who gets it\". \
         \"Who gets it\" is a field. Write `fill Who gets it: VALUE`."
    );
    assert_eq!(
        stops(&app, &["fill Kind: Bike"]),
        "Stopped at `fill Kind: Bike`. \"Kind\" has no \"Bike\" to choose. \
         There are \"Book\" and \"Hand tool\"."
    );
    assert_eq!(
        stops(&app, &["fill Which tool: Dr"]),
        "Stopped at `fill Which tool: Dr`. \"Which tool\" has 2 that begin with \"Dr\": \
         \"Drill\" (#1) and \"Drill bits\" (#3). Write more of it, or its number, as in \
         `fill Which tool: #1`."
    );
    has(
        &sees(&app, &["fill Which tool: #3"]),
        &["Which tool: Drill bits · "],
    );
    has(
        &stops(
            &app,
            &["fill Who gets it: Ana", "fill Lend it > Back on: tomorrow"],
        ),
        &["\"Back on\" takes a date, such as 2026-07-31."],
    );
    has(&stops(&app, &["undo"]), &["There is nothing to undo now."]);
    // The page is still there, with what was done before.
    let (_, page) = look(&app, &["press It's back", "press Nope"]);
    has(
        &page,
        &["Pressed [It's back: Dune]", "Nobody has a tool of yours."],
    );
}

#[test]
fn a_step_that_is_no_step_stops_before_any_is_done() {
    let dir = tempfile::tempdir().unwrap();
    let app = lent(dir.path());
    let keep = dir.path().join("kept.sqlite");
    for (args, why) in [
        (
            &["pres Lend it"][..],
            "`pres Lend it` is no step. Steps are `open TAB`,",
        ),
        (
            &["undo", "fill Who"],
            "Write `fill FIELD: VALUE`, with a colon, in place of `fill Who`.",
        ),
        (
            &["now yesterday"],
            "Write a moment as `now 2026-07-04T14:05`.",
        ),
        (
            &["picture late.jpg"],
            "A picture is a .png file, as in `late.png`.",
        ),
        (
            &["--width", "phone"],
            "--print and --width are for a picture. Add --picture FILE.png.",
        ),
        (
            &["--now", "soon"],
            "Write a moment as --now 2026-07-04T09:00",
        ),
        (&["--after", "A bike"], "There is no drill \"A bike\". "),
        (
            &["--after", "A tool:9"],
            "The drill \"A tool comes back late\" has 7 steps, so there is no step 9.",
        ),
    ] {
        let keep = ["--keep", text(&keep)];
        let (fine, said) = look(&app, &[args, &keep].concat());
        assert!(!fine && said.starts_with(why), "{args:?}\n{said}");
    }
    assert!(!keep.exists());
    let (fine, report) = look(&app, &["pres It", "--json"]);
    let report: Value = serde_json::from_str(&report).unwrap();
    assert!(!fine && report["error"].as_str().unwrap().contains("no step"));
    let (fine, said) = look(&dir.path().join("gone.shr"), &[]);
    assert!(!fine && said.contains("Cannot find"), "{said}");
    // A folder with one program in it will do.
    has(&sees(dir.path(), &[]), &["# Lent tools\n"]);
    fs::copy(&app, dir.path().join("other.shr")).unwrap();
    let (fine, said) = look(dir.path(), &[]);
    assert!(
        !fine && said.contains("has 2 .shr programs. Name the one"),
        "{said}"
    );
    fs::remove_file(&app).unwrap();
    fs::remove_file(dir.path().join("other.shr")).unwrap();
    let (fine, said) = look(dir.path(), &[]);
    assert!(
        !fine && said.contains("no .shr program. Name the file"),
        "{said}"
    );
}

#[test]
fn it_goes_on_after_a_drill_or_in_the_middle_of_one() {
    let dir = tempfile::tempdir().unwrap();
    let app = lent(dir.path());
    fs::write(&app, [LENT, FAILS].concat()).unwrap();
    // The drill ended on this day, unless somebody says otherwise.
    let after = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_frag"));
        command.env_remove("SHRAPNEL_NOW").arg("look").arg(&app);
        let output = command.arg("--after").args(args).output().unwrap();
        let said = String::from_utf8(output.stdout).unwrap();
        (output.status.success(), said)
    };
    let (fine, page) = after(&["a tool comes"]);
    assert!(fine);
    has(&page, &["Tuesday 2026-03-17", "Undo: It's back · Hammer\n"]);
    lacks(&page, &["  Hammer  Ana"]);
    let (_, page) = after(&["A tool comes back late:4"]);
    has(
        &page,
        &["  Hammer  Ana  15 Mar   (danger)  [It's back: Hammer]"],
    );
    let (_, page) = after(&["A tool: 3", "press It's back: Hammer"]);
    has(
        &page,
        &["Sunday 2026-03-01", "Pressed [It's back: Hammer]\n"],
    );
    let (_, page) = after(&["A tool:3", "--now", "2026-05-01"]);
    has(&page, &["Friday 2026-05-01 09:00"]);
    let (fine, said) = look(&app, &["--after", "A"]);
    assert!(!fine);
    has(
        &said,
        &["Several drills begin with \"A\": \"A saw stays\" and \"A tool comes back late\"."],
    );
    // One that fails shows the page there.
    let (fine, page) = after(&["A saw", "press Nope"]);
    assert!(!fine);
    has(
        &page,
        &[
            "All tools (4)",
            "Stopped. This is the page before the step that fails:\n",
            "Drill A saw stays, step 2: Expected Late == 1, got 0",
        ],
    );
    lacks(&page, &["Nope"]);
}

#[test]
fn a_session_goes_on_in_a_new_file_and_stays_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let app = lent(dir.path());
    let kept = dir.path().join("after.sqlite");
    let page = sees(
        &app,
        &[
            "press It's back",
            "fill Name: Rake",
            "fill Kind: Hand",
            "press Add a tool",
            "--keep",
            text(&kept),
        ],
    );
    let last = format!("Kept the session in {}\n", kept.display());
    assert!(page.ends_with(&last), "{page}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&kept).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let (fine, report) = frag(&["verify-session", text(&kept)]);
    assert!(fine && report["events"] == 2, "{report}");
    let (_, rows) = frag(&["--app", text(&kept), "state", "--json"]);
    has(&rows.to_string(), &["\"Rake\""]);

    // An app's data folder works as well, and stays the same.
    let folder = dir.path().join("data");
    fs::create_dir(&folder).unwrap();
    let file = folder.join("app.sqlite");
    fs::rename(&kept, &file).unwrap();
    let before = fs::read(&file).unwrap();
    for file in [&file, &folder] {
        let page = sees(file, &["undo", "undo", "press Lend it"]);
        has(
            &page,
            &[
                "Undid: Add a tool · Name: Rake · Kind: Hand tool\n",
                "Undid: It's back · Dune\n",
                "Not sent [Lend it]:",
                "  Dune  Ben  30 Jun",
            ],
        );
    }
    assert_eq!(fs::read(&file).unwrap(), before);
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);

    let (fine, said) = look(&folder, &["--after", "A saw"]);
    assert!(!fine && said.contains("--after and --seed are for a .shr program"));
    let (fine, said) = look(&app, &["--keep", text(&file)]);
    assert!(
        !fine && said.contains("--keep writes a new file."),
        "{said}"
    );
    // The rows of a session go with the program too.
    let page = sees(&app, &["--seed", text(&file), "open All"]);
    has(&page, &["- Rake\n"]);
}

/// Somebody who goes on with a session throws other dice than before.
#[test]
fn a_session_that_goes_on_has_other_random_numbers() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("dice.shr");
    fs::write(&app, "app Dice\n\ntable rolls { id: Int, n: Int }\n\npub(web) spark roll():\n    needs rolls.write\n    rolls.insert(n: random(1, 1000000))\n\npage \"Dice\":\n    needs rolls.read\n    button \"Roll\" -> roll()\n    for roll in rolls:\n        text \"Threw {roll.n}\"\n").unwrap();
    let mut file = app.clone();
    let mut page = String::new();
    for turn in 1..=3 {
        let kept = dir.path().join(format!("{turn}.sqlite"));
        let keep = ["press Roll", "--keep", text(&kept)];
        page = sees(&file, &keep);
        // From the same page it is the same one.
        let again = sees(&file, &["press Roll"]);
        assert!(page.starts_with(&again), "{again}\n{page}");
        file = kept;
    }
    let threw: std::collections::BTreeSet<_> =
        page.lines().filter(|line| line.contains("Threw")).collect();
    assert_eq!(threw.len(), 3, "{page}");
}

#[test]
fn an_agent_sees_its_own_buttons_and_a_person_approves_what_it_sends() {
    let dir = tempfile::tempdir().unwrap();
    let app = lent(dir.path());
    let kept = dir.path().join("draft.sqlite");
    let page = sees(
        &app,
        &[
            "--as",
            "agent",
            "fill Name: Rake",
            "fill Kind: Hand tool",
            "press Add a tool",
            "--keep",
            text(&kept),
        ],
    );
    has(
        &page,
        &[
            "Sent a draft of [Add a tool] with Name: Rake · Kind: Hand tool",
            "Page \"Lent\" for an agent,",
            "Draft of Agent, waits for approval: Add a tool · Name: Rake · Kind: Hand tool",
        ],
    );
    lacks(&page, &["[It's back", "[Approve"]);
    has(&sees(&kept, &[]), &["All tools (3)", "[Approve: draft 1]"]);
    let page = sees(&kept, &["press Approve", "open All"]);
    has(&page, &["- Rake\n"]);
    lacks(&page, &["waits for approval"]);
}

#[test]
fn a_search_leaves_what_the_page_leaves() {
    let dir = tempfile::tempdir().unwrap();
    let app = lent(dir.path());
    let page = sees(&app, &["open All", "find 89.5"]);
    has(
        &page,
        &[
            "Search \"Find a tool\": \"89.5\", 1 of 3 shown",
            "- Drill\n",
        ],
    );
    lacks(&page, &["Drill bits", "Dune"]);
    has(
        &sees(&app, &["open All", "find bike"]),
        &["Search \"Find a tool\": \"bike\", which nothing matches"],
    );
    // It stays while there is a text in it, also over an empty list.
    let all = ["Drill bits", "Drill", "Dune"].map(|name| format!("press Delete: {name}"));
    let mut steps = vec!["press It's back", "open All", "find d"];
    steps.extend(all.iter().map(String::as_str));
    has(
        &sees(&app, &steps),
        &["Search \"Find a tool\": \"d\", which nothing matches"],
    );
    steps.remove(2);
    lacks(&sees(&app, &steps), &["Search"]);
    has(
        &stops(&app, &["open All", "find dune", "press Delete: Drill bits"]),
        &[
            "The search for \"dune\" hides \"Delete: Drill bits\". `find` without a text shows everything again.",
        ],
    );
    has(
        &sees(
            &app,
            &["open All", "find dune", "find", "press Delete: Drill bits"],
        ),
        &["Pressed [Delete: Drill bits]"],
    );
}

#[test]
fn what_leaves_the_page_is_printed() {
    let dir = tempfile::tempdir().unwrap();
    let app = lent(dir.path());
    let page = sees(
        &app,
        &["press Dune > Copy it", "press Save it", "press Print it"],
    );
    has(
        &page,
        &[
            "Copied:\n  Dune, 12.50\n",
            "Saved tools.csv, 4 lines:\n  Tool,Paid\n  Drill,89.50\n  Drill bits,20.00\n  Dune,12.50\n",
            "[Print it] puts its part of the page on paper. `--picture FILE.png --print` shows that.",
        ],
    );
    let report = data(&app, &["press Save it"]);
    assert_eq!(report["steps"][0]["file"], "tools.csv");
}

#[test]
fn a_long_list_is_cut_unless_somebody_wants_all_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let app = lent(dir.path());
    let tools = (1..=30).map(
        |id| json!({"id":id,"name":format!("Tool {id:02}"),"kind":"Book","cents":100,"note":""}),
    );
    let loans = (1..=30).map(|id| json!({"id":id,"tool":id,"who":"Ben","due":null,"back":null}));
    let rows = json!({"tools":tools.collect::<Vec<_>>(),"loans":loans.collect::<Vec<_>>()});
    let seed = dir.path().join("many.json");
    fs::write(&seed, rows.to_string()).unwrap();
    let with = ["--seed", text(&seed)];
    let page = sees(&app, &[&with[..], &["look", "open All"]].concat());
    has(
        &page,
        &[
            "  Tool 20  Ben",
            "  … and 10 more rows. Use --all for all.\n",
            "one of Tool 01, Tool 02, Tool 03, Tool 04, Tool 05, Tool 06, Tool 07, Tool 08, Tool 09, Tool 10 and 20 more\n",
            "- Tool 20\n",
            "  … and 10 more panels. Use --all for all.\n",
        ],
    );
    lacks(&page, &["Tool 21"]);
    let page = sees(&app, &[&with[..], &["--all"]].concat());
    has(&page, &["  Tool 30  Ben"]);
    lacks(&page, &["--all"]);
    // Nobody has to see a row to press something in it.
    has(
        &sees(&app, &[&with[..], &["press It's back: Tool 30"]].concat()),
        &["Pressed [It's back: Tool 30]"],
    );
}

#[test]
fn the_same_comes_as_data() {
    let dir = tempfile::tempdir().unwrap();
    let app = lent(dir.path());
    let report = data(
        &app,
        &["press It's back", "fill Who: Ana", "press Lend it", "look"],
    );
    assert_eq!(report["title"], "Lent");
    assert_eq!(report["now"], "2026-07-04T09:00:00");
    assert_eq!(report["undo"], "It's back · Dune");
    let steps = report["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 2, "{report}");
    assert_eq!(
        steps[0],
        json!({"step":"press It's back","pressed":"It's back: Dune"})
    );
    assert_eq!(steps[1]["missing"][0]["field"], "Which tool");
    let tabs = &report["page"][4]["tabs"];
    assert_eq!(tabs[0]["name"], "Lent out");
    assert_eq!(tabs[1]["open"], false);
    let form = &tabs[0]["parts"][1];
    assert_eq!(form["press"], "Lend it");
    assert_eq!(
        form["fields"][1],
        json!({"label":"Who gets it","kind":"Text","value":"Ana","filled":true})
    );
    let (fine, report) = look(&app, &["press Nope", "--json"]);
    let report: Value = serde_json::from_str(&report).unwrap();
    assert!(!fine);
    assert_eq!(report["steps"][0]["step"], "press Nope");
    assert!(report["steps"][0]["stuck"].is_string() && report["page"].is_array());
}

#[test]
fn without_a_browser_the_text_still_comes() {
    let dir = tempfile::tempdir().unwrap();
    let app = lent(dir.path());
    let picture = dir.path().join("page.png");
    let own = dir.path().join("own");
    fs::create_dir(&own).unwrap();
    let take = |browser: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_frag"));
        command.env("SHRAPNEL_BROWSER", browser).env("TMPDIR", &own);
        command.env("SHRAPNEL_NOW", NOW).arg("look").arg(&app);
        let output = command
            .args(["--picture", text(&picture)])
            .output()
            .unwrap();
        assert!(!output.status.success() && !picture.exists());
        let page = String::from_utf8(output.stdout).unwrap();
        has(
            &page,
            &["# Lent tools\n", "Form [Lend it]\n", "\nNo picture "],
        );
        page
    };
    has(
        &take("/nowhere/chrome"),
        &["SHRAPNEL_BROWSER names /nowhere/chrome, which isn't a program."],
    );
    // This is a program, and no browser.
    #[cfg(unix)]
    has(&take("/bin/ls"), &["The browser stopped at once, with "]);
    assert_eq!(fs::read_dir(&own).unwrap().count(), 0);
}

/// The first block of this kind in a guide.
fn block(guide: &str, kind: &str) -> String {
    let guide = fs::read_to_string(guide).unwrap();
    let block = guide.split(&format!("```{kind}\n")).nth(1).unwrap();
    block.split("```").next().unwrap().to_owned()
}

#[test]
fn the_guide_shows_what_it_prints() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app.shr");
    fs::write(&app, block("docs/first-app.md", "shrapnel")).unwrap();
    let commands = block("docs/look.md", "sh");
    let second = commands.lines().nth(1).unwrap();
    let steps: Vec<_> = second.split('\'').skip(1).step_by(2).collect();
    assert_eq!(steps.len(), 4, "{second}");
    let page = sees(&app, &[&steps[..], &["--now", "2026-07-04"]].concat());
    assert_eq!(page, block("docs/look.md", "text"));
    let third = commands.lines().nth(2).unwrap();
    let drill = third.split('"').nth(1).unwrap();
    has(&sees(&app, &["--after", drill]), &["Thirsty: 1\n"]);
}

const POTS: &str = r#"
app Pots

table rooms { id: Int, name: Text }
table plants { id: Int, name: Text, room: Int, every: Int }

pub(web) spark add(name: Text, room: Int, every: Int):
    needs plants.write
    plants.insert(name: name, room: room, every: every)

pub(web) spark add_room(name: Text):
    needs rooms.write
    rooms.insert(name: name)

page "Pots":
    needs plants.read, rooms.read
    tabs:
        tab "Plants":
            for plant in plants:
                let room = rooms.get(plant.room)
                text "{plant.name} in {room.name}"
        tab "Add":
            form "Add" -> add:
                field name "Name"
                field room "Room" from rooms show name
                field every "Days between" default 7
            form "Add a room" -> add_room:
                field name "Name"
"#;

#[test]
fn the_form_of_a_field_comes_before_the_tab_that_it_is_in() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app.shr");
    fs::write(&app, POTS).unwrap();
    // There is a form "Add" and a form "Add a room", both in the tab "Add".
    assert_eq!(
        stops(&app, &["fill Name: Fern"]),
        "Stopped at `fill Name: Fern`. 2 fit \"Name\". Write which one you mean:\n  \
         fill Add > Name: Fern\n  fill Add a room > Name: Fern"
    );
    let page = sees(&app, &["fill Add > Name: Fern", "fill Days between: 3"]);
    has(&page, &["Form [Add]\n    Name: Fern · text, filled in\n"]);
    // After that, the other fields are of the same form.
    let page = sees(
        &app,
        &[
            "fill Add a room > Name: Kitchen",
            "press Add a room",
            "fill Add > Name: Fern",
            "fill Name: Moss",
            "fill Room: Kitchen",
            "press Add",
            "open Plants",
        ],
    );
    has(
        &page,
        &[
            "Pressed [Add] with Name: Moss · Room: Kitchen\n",
            "Moss in Kitchen\n",
        ],
    );
}

const YARD: &str = r#"
app Yard

table beds { id: Int, name: Text, water: Int }
table jobs { id: Int, bed: Int, name: Text, day: Date? }

pub(web) spark plan(bed: Int, name: Text, day: Date?):
    needs jobs.write
    require name != "Weeds" else "No {name}."
    jobs.insert(bed: bed, name: name, day: day)

pub(web) spark plan_moss(name: Text, day: Date?):
    needs jobs.write
    jobs.insert(bed: 2, name: name, day: day)

pub(web) spark dig():
    needs jobs.write
    jobs.insert(bed: 1, name: "Dig", day: none)

pub(web) spark drop(job: Int):
    needs jobs.write
    jobs.delete(job)

page "Yard":
    needs beds.read, jobs.read
    let most = 1500
    button "Dig \"deep\"" detail "Größe 🏖️" -> dig()
    tabs:
        tab "Jobs":
            for bed in beds by id:
                panel:
                    heading bed.name
                    bar "Water" from 0 to bed.water of most unit "of {most}"
                    bar "Sun" from 0 to bed.water of most
                    for job in jobs where job.bed == bed.id by id:
                        text job.name
                        button "Drop" detail "" -> drop(job.id)
                    form "Plan" -> plan:
                        bind bed = bed.id
                        field name "Job"
                        field day "Day" optional
        tab "Ferns":
            details "More":
                form "Plan more" detail "Moss" -> plan_moss:
                    field name "Job"
                    field day "First day" optional
    details "Ferns":
        text "They like shade."
    if jobs.count() > 0:
        tabs:
            if jobs.count(bed: 2) == 0:
                tab "Moss is done":
                    text "Well done."
            tab "Short":
                text "{jobs.count()} to do"
            tab "Long ({jobs.count()})":
                details "Which":
                    for job in jobs by id:
                        text "To do: {job.name}"
                tabs:
                    tab "By name":
                        text "Rake"
                    tab "By day":
                        text "No day"
            if jobs.count() > 1:
                tab "Several":
                    text "That is a lot."
"#;

fn yard(dir: &Path) -> PathBuf {
    let app = dir.join("yard.shr");
    fs::write(&app, YARD).unwrap();
    let rows = json!({"beds":[{"id":1,"name":"Ferns","water":1200},{"id":2,"name":"Moss","water":300}],
        "jobs":[{"id":1,"bed":1,"name":"Rake","day":null},{"id":2,"bed":2,"name":"Rake","day":null}]});
    fs::write(dir.join("yard.seed.json"), rows.to_string()).unwrap();
    app
}

#[test]
fn a_name_is_written_as_it_is_on_the_page() {
    let dir = tempfile::tempdir().unwrap();
    let app = yard(dir.path());
    assert_eq!(
        stops(&app, &["press dig \"deep\": Größer"]),
        "Stopped at `press dig \"deep\": Größer`. There is no button \"dig \"deep\": Größer\". \
         Closest is \"Dig \"deep\": Größe 🏖️\"."
    );
    let page = sees(&app, &["press dig “deep”: Größe 🏖️"]);
    has(&page, &["Pressed [Dig \"deep\": Größe 🏖️]\n"]);
    // Nothing that somebody typed moves the cursor.
    let page = sees(
        &app,
        &["fill Ferns > Job: a\u{1b}[2Jb", "press Plan: Ferns"],
    );
    has(&page, &["with Job: a [2Jb\n"]);
    lacks(&page, &["\u{1b}"]);
}

#[test]
fn it_says_which_of_some_that_look_the_same() {
    let dir = tempfile::tempdir().unwrap();
    let app = yard(dir.path());
    let page = sees(&app, &["press Moss > Drop", "undo", "press Moss > Plan"]);
    has(
        &page,
        &[
            "Pressed [Drop: Moss]\nUndid: Drop\nNot sent [Plan: Moss]:\n",
            "- Moss\n",
        ],
    );
    // One that is alone needs no more than its name.
    has(
        &sees(&app, &["press Moss > Drop", "press Drop"]),
        &["Pressed [Drop: Moss]\nPressed [Drop]\n"],
    );
    assert_eq!(
        stops(&app, &["open Ferns"]),
        "Stopped at `open Ferns`. 2 fit \"Ferns\". Write which one you mean:\n  \
         open Ferns #1  (the tab)\n  open Ferns #2  (folded)"
    );
}

#[test]
fn what_is_in_sight_comes_before_what_is_folded() {
    let dir = tempfile::tempdir().unwrap();
    let app = yard(dir.path());
    let page = sees(&app, &["fill Moss > Job: Mow"]);
    has(&page, &["Jobs (open)", "Job: Mow (filled in)"]);
}

#[test]
fn of_two_with_one_name_the_closed_one_opens() {
    let dir = tempfile::tempdir().unwrap();
    let app = yard(dir.path());
    let page = sees(&app, &["open Ferns #1", "open Ferns"]);
    has(
        &page,
        &["Ferns (open)\n", "Open: Ferns\n  They like shade.\n"],
    );
}

#[test]
fn a_bar_says_its_numbers_as_the_page_does() {
    let dir = tempfile::tempdir().unwrap();
    let app = yard(dir.path());
    has(
        &sees(&app, &[]),
        &["Water: 1,200 of 1500\n", "Sun: 1,200 of 1,500\n"],
    );
}

#[test]
fn an_optional_field_says_how_to_leave_it_empty() {
    let dir = tempfile::tempdir().unwrap();
    let app = yard(dir.path());
    has(
        &stops(&app, &["fill Ferns > Day: none"]),
        &["\"Day\" takes a date, such as 2026-07-31. To leave it empty, write `fill Day:`."],
    );
    has(
        &sees(&app, &["fill Ferns > Day: 2026-08-01", "fill Day:"]),
        &["Day: (empty) · date such as 2026-07-31, optional, filled in\n"],
    );
}

#[test]
fn what_went_off_the_page_starts_over_when_it_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let app = yard(dir.path());
    let gone = [
        "open Long",
        "open Which",
        "press Ferns > Drop",
        "press Drop",
    ];
    let page = sees(&app, &[&gone[..], &["look", "undo"]].concat());
    lacks(page.split("\n\n").nth(1).unwrap(), &["Tabs: Short"]);
    has(&page, &["Tabs: Short (open) | Long (1)\n"]);
    let page = sees(&app, &[&gone[..], &["undo", "open Long"]].concat());
    has(&page, &["Closed: Which\n"]);
    // The page stands on another tab by then.
    let page = sees(&app, &["open Several", "press Ferns > Drop", "undo"]);
    has(&page, &["Tabs: Short (open) | Long (2) | Several\n"]);
    // A tab that comes before it opens for nobody.
    let page = sees(&app, &["press Moss > Drop"]);
    has(&page, &["Tabs: Moss is done | Short (open) | Long (1)\n"]);
    // What stays is as it was.
    let page = sees(&app, &gone[..3]);
    has(&page, &["Long (1) (open)\n", "Open: Which\n"]);
}

#[test]
fn a_number_in_a_name_can_change() {
    let dir = tempfile::tempdir().unwrap();
    let steps = ["open Long", "open By day", "press Ferns > Drop"];
    let page = sees(&yard(dir.path()), &steps);
    has(&page, &["Long (1) (open)\n", "By day (open)\n"]);
    let steps = ["open All", "find d", "press Delete: Drill"];
    let page = sees(&lent(dir.path()), &steps);
    has(&page, &["All tools (2) (open)", "\"d\", 2 of 2 shown\n"]);
}

#[test]
fn a_session_that_cannot_be_kept_costs_nobody_the_page() {
    let dir = tempfile::tempdir().unwrap();
    let app = yard(dir.path());
    let kept = dir.path().join("nowhere").join("after.sqlite");
    let (fine, page) = look(&app, &["press Moss > Drop", "--keep", text(&kept)]);
    assert!(!fine);
    has(
        &page,
        &["Pressed [Drop: Moss]\n", "Tabs: ", "\nKept nothing. "],
    );
}

#[test]
fn a_picture_on_paper_needs_something_to_print() {
    let dir = tempfile::tempdir().unwrap();
    let picture = dir.path().join("paper.png");
    let paper = |app: &Path| {
        let (fine, page) = look(app, &["--print", "--picture", text(&picture)]);
        assert!(!fine && !picture.exists());
        page
    };
    has(
        &paper(&lent(dir.path())),
        &[
            "What this page prints is in another tab or folded. Press it first, as in `press Print it`.\n",
        ],
    );
    has(
        &paper(&yard(dir.path())),
        &["This page has no `print`. Leave out --print.\n"],
    );
}

#[test]
fn a_program_without_a_page_says_how_to_add_one() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("rows.shr");
    fs::write(&app, YARD.split("\npage ").next().unwrap()).unwrap();
    let (fine, said) = look(&app, &[]);
    assert!(!fine);
    has(
        &said,
        &["This program has no page to show. Add one, as in `page \"Plants\":`."],
    );
}
