//! `frag docs`, and the page that it prints for whoever makes an app.
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const START: &str = include_str!("../docs/start.md");

/// In an empty folder, and with nothing around it that `frag` could use.
fn docs(words: &[&str]) -> Output {
    let dir = tempfile::tempdir().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_frag"));
    command
        .current_dir(&dir)
        .env_clear()
        .arg("docs")
        .args(words);
    let output = command.output().unwrap();
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    output
}

fn says(words: &[&str]) -> String {
    let output = docs(words);
    let said = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{said}");
    said
}

/// The first block of this kind on the page.
fn block(kind: &str) -> String {
    let (_, block) = START.split_once(&format!("```{kind}\n")).unwrap();
    block.split_once("```").unwrap().0.to_owned()
}

#[test]
fn docs_alone_prints_the_page_for_an_app() {
    assert_eq!(says(&[]), START);
}

#[test]
fn a_word_prints_the_part_about_it() {
    let said = says(&["optional"]);
    assert!(
        said.contains("From docs/syntax.md\n\n### A value that can be none\n"),
        "{said}"
    );
    assert!(said.contains("\nMore:\n  frag docs \""), "{said}");
    // A few words need no quotes, and capitals don't matter.
    assert_eq!(says(&["Group", "by"]), says(&["group by"]));
    // What isn't there comes first, with what to do.
    let said = says(&["chart"]);
    assert!(said.starts_with("There are no charts. "), "{said}");
    // A command also has its own help.
    let said = says(&["serve"]);
    assert!(
        said.contains("`frag serve --help` has its options."),
        "{said}"
    );
}

#[test]
fn an_error_leads_to_the_part_about_it() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app.shr");
    let source = "app Jobs\n\ntable jobs { id: Int, day: Date? }\n\npage \"Jobs\":\n    needs jobs.read\n    for job in jobs:\n        text format(job.day, \"D MMM\")\n";
    fs::write(&app, source).unwrap();
    let mut check = Command::new(env!("CARGO_BIN_EXE_frag"));
    let output = check.current_dir(&dir).args(["check"]).output().unwrap();
    assert!(!output.status.success());
    let error = String::from_utf8(output.stderr).unwrap();
    // The whole of it, with the place and whatever else is around it.
    let said = says(&[&error]);
    assert!(
        said.contains("\n### A value that can be none\n"),
        "{error}\n{said}"
    );
}

#[test]
fn a_word_that_nothing_is_about_gets_the_nearest_ones() {
    let output = docs(&["tabel"]);
    assert_eq!(output.status.code(), Some(1));
    let said = String::from_utf8(output.stdout).unwrap();
    assert!(
        said.starts_with("Nothing in the docs is about \"tabel\".\n"),
        "{said}"
    );
    assert!(said.contains("\n  frag docs \"table\"\n"), "{said}");
}

/// Agents typed an option too, and a word that is also a command.
#[test]
fn an_option_is_a_word_like_any_other() {
    let said = says(&["--no-window"]);
    assert!(said.contains("From docs/desktop.md"), "{said}");
    let said = says(&["search"]);
    assert!(
        said.starts_with("From docs/syntax.md\n\n## Pages"),
        "{said}"
    );
    let last = said.lines().last().unwrap();
    assert!(last.starts_with("`frag search`: "), "{said}");
    assert!(says(&["hunt"]).starts_with("`frag hunt`: "));
}

#[test]
fn the_name_of_a_page_prints_all_of_it() {
    let whole = include_str!("../docs/look.md");
    assert_eq!(says(&["look.md"]), whole);
    assert_eq!(says(&["docs/look.md"]), whole);
}

fn passes(dir: &Path, command: &mut Command) -> String {
    let bin = Path::new(env!("CARGO_BIN_EXE_frag")).parent().unwrap();
    let output = command.current_dir(dir).env("PATH", bin).output().unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{command:?}\n{said}{error}");
    said.into_owned()
}

/// Whoever copies the app and types the commands gets what the page says.
#[test]
fn the_app_on_the_page_works() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("app.shr"), block("shrapnel")).unwrap();
    let frag = env!("CARGO_BIN_EXE_frag");
    passes(dir.path(), Command::new(frag).arg("check"));
    passes(dir.path(), Command::new(frag).arg("test"));
    let commands = block("sh");
    let commands: Vec<_> = commands
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    assert_eq!(commands.len(), 2);
    let mut pages = vec![];
    for command in commands {
        // Not every computer that runs the tests has a browser for the picture.
        let command = command.split(" --picture").next().unwrap();
        let mut words = vec![];
        for (at, part) in command.split(['\'', '"']).enumerate() {
            match at % 2 {
                0 => words.extend(part.split_whitespace()),
                _ => words.push(part),
            }
        }
        assert_eq!(words[0], "frag");
        pages.push(passes(dir.path(), Command::new(frag).args(&words[1..])));
    }
    assert!(
        pages[0].contains("Pressed [Add a client] with Name: Ana"),
        "{}",
        pages[0]
    );
    assert!(pages[1].contains("Pressed [Paid: Hedge]"), "{}", pages[1]);
}

/// A new project has the same page, below what is so for a project.
#[test]
fn a_new_project_has_the_page_too() {
    let dir = tempfile::tempdir().unwrap();
    let frag = env!("CARGO_BIN_EXE_frag");
    passes(dir.path(), Command::new(frag).args(["new", "jobs"]));
    let guide = fs::read_to_string(dir.path().join("jobs/AGENTS.md")).unwrap();
    let above = guide.strip_suffix(START).unwrap();
    assert!(above.starts_with("# Working on this Shrapnel project\n"));
    assert!(above.ends_with("prints.\n\n"), "{above}");
}
