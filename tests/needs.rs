//! What a program reads is known without anybody writing it down.
use serde_json::{Value, json};
use shrapnel::language::compile;

const LOANS: &str = r#"app Loans

table friends { id: Int, name: Text }
table loans { id: Int, item: Text, friend: Int, back: Bool = false }
table log { id: Int, words: Text }

effect Mail.send(to: Text)

fn name(id: Int) -> Text:
    needs friends.read
    let friend = friends.get(id)
    return friend.name

fn note(words: Text):
    needs log.write
    log.insert(words: words)

component Loan(loan: loans):
    needs friends.read, loans.read
    text "{loan.item} is with {name(loan.friend)}"

pub(web) spark lend(item: Text, friend: Int):
    needs friends.read, loans.write, log.write, Mail.send
    require loans.count(back: false) < 9 else "That is enough."
    loans.insert(item: item, friend: friend)
    note("{item} to {name(friend)}, {log.count()}")
    emit Mail.send(name(friend))

page "Loans":
    needs friends.read, loans.read, log.read
    for loan in loans where not loan.back:
        Loan(loan)
    metric "Written down" log.max(id) ?? 0

drill "Lend one":
    expect "Written down" == 0
"#;

/// The same program without the tables that something only reads.
fn bare() -> String {
    let lines = LOANS.lines().filter_map(|line| {
        let Some(needs) = line.strip_prefix("    needs ") else {
            return Some(line.to_owned());
        };
        let kept: Vec<_> = needs
            .split(", ")
            .filter(|need| !need.ends_with(".read"))
            .collect();
        (!kept.is_empty()).then(|| format!("    needs {}", kept.join(", ")))
    });
    lines.map(|line| line + "\n").collect()
}

fn stored(source: &str) -> Value {
    json!(compile(source).unwrap_or_else(|error| panic!("{error:#}")))
}

fn refused(source: &str) -> String {
    match compile(source) {
        Ok(_) => panic!("This compiles:\n{source}"),
        Err(error) => format!("{error:#}"),
    }
}

#[test]
fn a_program_is_stored_the_same_with_and_without_what_it_reads() {
    let bare = bare();
    assert!(!bare.contains(".read"), "{bare}");
    let program = stored(&bare);
    assert_eq!(program, stored(LOANS));
    // Also through a function in a component, and once for a table that it
    // changes.
    let needs = |of: &Value| of["needs"].clone();
    assert_eq!(
        needs(&program["screen"]),
        json!(["friends.read", "loans.read", "log.read"])
    );
    assert_eq!(
        needs(&program["components"]["Loan"]),
        json!(["friends.read", "loans.read"])
    );
    assert_eq!(
        needs(&program["functions"]["name"]),
        json!(["friends.read"])
    );
    assert_eq!(
        needs(&program["actions"]["lend"]),
        json!(["Mail.send", "friends.read", "loans.write", "log.write"])
    );
}

#[test]
fn somebody_can_write_down_more_than_it_reads() {
    let more = LOANS.replace(
        "    needs log.write\n",
        "    needs log.write, friends.read\n",
    );
    let program = stored(&more);
    assert_eq!(
        program["functions"]["note"]["needs"],
        json!(["friends.read", "log.write"])
    );
}

#[test]
fn what_changes_something_still_says_so() {
    let bare = bare();
    for (old, new, reason) in [
        (
            "needs loans.write, log.write, Mail.send",
            "needs log.write, Mail.send",
            "Must declare loans.write. The first line under its name says what it can change: `needs Mail.send, log.write, loans.write`.",
        ),
        (
            "needs loans.write, log.write, Mail.send",
            "needs loans.write, Mail.send",
            "Must declare log.write for note. The first line under its name says what it can change: `needs Mail.send, loans.write, log.write`.",
        ),
        (
            "needs loans.write, log.write, Mail.send",
            "needs loans.write, log.write",
            "Must declare Mail.send. The first line under its name says what it can change: `needs loans.write, log.write, Mail.send`.",
        ),
        (
            "    needs log.write\n",
            "",
            "In function note: Must declare log.write.",
        ),
    ] {
        assert!(bare.contains(old), "{old}");
        let error = refused(&bare.replacen(old, new, 1));
        assert!(error.contains(reason), "{error}");
    }
}

/// A function can say more than it does. It is no use to say that on a page.
#[test]
fn a_page_cannot_use_what_says_that_it_writes() {
    let source = LOANS
        .replace(
            "    needs friends.read\n    let friend",
            "    needs friends.write\n    let friend",
        )
        .replace(
            "loans.write, log.write",
            "friends.write, loans.write, log.write",
        );
    let error = refused(&source);
    assert!(
        error.contains("In Loan: ") && error.ends_with("name says that it needs friends.write, and a page only reads. Leave that out in name, or call it in an action."),
        "{error}"
    );
}

/// An effect can have the name of what reads a table elsewhere.
#[test]
fn an_effect_called_read_is_not_a_table() {
    let source = LOANS
        .replace("Mail.send", "Mail.read")
        .replace("    needs log.write\n", "    needs log.write, Mail.read\n");
    assert_eq!(
        stored(&source)["actions"]["lend"]["needs"],
        json!(["Mail.read", "friends.read", "loans.write", "log.write"])
    );
    let less = source.replace(
        "log.write, Mail.read\n    require",
        "log.write\n    require",
    );
    let error = refused(&less);
    assert!(
        error.contains("Must declare Mail.read for note."),
        "{error}"
    );
}

#[test]
fn what_a_drill_gives_and_a_default_are_fixed() {
    let bare = bare();
    for (old, new, reason) in [
        (
            "    expect \"Written",
            "    human lend(\"Drill\", friends.count())\n    expect \"Written",
            "Only an action, a function, a component and the page read friends. Write the value itself here.",
        ),
        (
            "    expect \"Written",
            "    human lend(name(1), 1)\n    expect \"Written",
            "Only an action, a function, a component and the page read friends.",
        ),
        (
            "table log { id: Int, words: Text }",
            "table log { id: Int, words: Text, of: Int = loans.count() }",
            "Only an action, a function, a component and the page read loans.",
        ),
    ] {
        let error = refused(&bare.replacen(old, new, 1));
        assert!(error.contains(reason), "{error}");
    }
}

/// A page for a recording and what answers a fuse read nothing. That is known
/// also when nobody wrote it down.
#[test]
fn what_has_to_be_pure_still_is() {
    let source = r#"app Ask

table facts { id: Int, text: Text }

struct Answer { text: Text }

effect Desk.ask(about: Text) -> Answer

fn known(about: Text) -> Answer:
    return Answer { text: "{facts.count()} {about}" }

provide {
    Desk.ask: known
}

pub(cli) fuse ask(about: Text):
    needs Desk.ask
    let found <- Desk.ask(about)
    require found.text != "" else "Nothing."
"#;
    let source = source.replace("let found <-", "found <-");
    let error = refused(&source);
    assert!(
        error.contains("Provider known must be pure and match Desk.ask"),
        "{error}"
    );
    stored(&source.replace("{facts.count()} ", ""));
}
