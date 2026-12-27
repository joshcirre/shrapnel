//! What agents ran into when they built apps and repaired them.
use shrapnel::language::compile;

const ASKS: &str = r#"
app Desk

table tickets { id: Int, title: Text, owner: Text = "" }
struct Pick { name: Text }

signal Ask.suggest(title: Text) -> Pick

wire Ask.suggest = model "Pick a teammate. "
    + "Never pick somebody who is away. "
    + "Give only the name."

pub(web) spark add(title: Text) needs tickets.write:
    tickets.insert(title: title)

pub(web) final fuse assign(ticket: Int) needs tickets.write, Ask.suggest:
    let title = tickets.get(ticket).title
    pick <- Ask.suggest(title)
    tickets.update(ticket, owner: pick.name)

pub(web) spark forget(id: Int) needs assign.suggest.write:
    assign.suggest.delete(id)

page "Desk":
    for one in assign.suggest:
        button "Never mind" detail one.title -> forget(one.id)
    for ticket in tickets where ticket.owner == "":
        button "Find" detail ticket.title
            -> assign(ticket.id)
    form "Add" -> add:
        field title "Title"

fn owner(id: Int) -> Text:
    return tickets.get(id).owner

drill "Maya gets it":
    human add("Fix login")
    expect undo
    human assign(1)
    expect not undo
    call assign.suggest(1, "Maya")
    expect owner(1)
        == "Maya"
"#;

fn wrong(source: &str) -> String {
    format!("{:#}", compile(source).expect_err("a mistake"))
}

#[test]
fn a_long_instruction_goes_over_several_lines() {
    let program = compile(ASKS).unwrap();
    assert_eq!(
        program.model_prompts["Ask.suggest"],
        "Pick a teammate. Never pick somebody who is away. Give only the name."
    );
    // The same words on one line are the same program.
    let one = ASKS
        .replace("\"\n    + \"", "")
        .replace("\n            ->", " ->");
    assert_eq!(compile(&one).unwrap().model_prompts, program.model_prompts);
    // It has to stand further in than what it belongs to.
    let error = wrong(&ASKS.replace("\n    + \"Never", "\n+ \"Never"));
    assert!(!error.is_empty());
}

#[test]
fn the_name_of_an_app_and_its_title_are_told_apart() {
    let error = wrong(&ASKS.replace("app Desk", "app HomeDesk \"Home Desk\""));
    assert!(
        error.contains("Leave out `\"Home Desk\"` here, so this is `app HomeDesk`."),
        "{error}"
    );
    assert!(error.contains("`page \"Home Desk\":`"), "{error}");
    let error = wrong(&ASKS.replace("app Desk", "app Home Desk"));
    assert!(error.contains("as in `app HomeDesk`"), "{error}");
}

#[test]
fn a_need_for_what_a_fuse_waits_for_says_what_to_write() {
    let needs = "needs assign.suggest.write";
    let error = wrong(&ASKS.replace(needs, "needs assign.suggest"));
    assert!(error.contains("Write `assign.suggest.write`"), "{error}");
    assert!(!error.contains("Did you mean"), "{error}");
    let (before, after) = ASKS.split_once("pub(web) final fuse").unwrap();
    let (fuse, rest) = after.split_once("pub(web) spark forget").unwrap();
    let (forget, rest) = rest.split_once("page \"Desk\"").unwrap();
    let moved = format!(
        "{before}pub(web) spark forget{forget}pub(web) final fuse{fuse}page \"Desk\"{rest}"
    );
    let error = wrong(&moved);
    assert!(
        error.contains("`assign.suggest` comes from the fuse assign, so put this below that one."),
        "{error}"
    );
}
