//! Projects ship with runnable examples. No package registry is required.
use anyhow::{Context, Result, ensure};
use clap::ValueEnum;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
};

/// The program in this folder: `app.shr`, or the only one that is there.
pub fn local_app() -> Option<PathBuf> {
    let file = PathBuf::from("app.shr");
    if file.is_file() {
        return Some(file);
    }
    <[_; 1]>::try_from(programs()).ok().map(|[file]| file)
}

/// The programs in this folder itself. A file that only holds functions for
/// the others isn't one.
fn programs() -> Vec<PathBuf> {
    let files = fs::read_dir(".").into_iter().flatten().flatten();
    let files = files.map(|file| PathBuf::from(file.file_name()));
    let program = |file: &PathBuf| {
        file.extension().is_some_and(|ext| ext == "shr")
            && file.is_file()
            && !is_module(file).unwrap_or(false)
    };
    let mut files: Vec<_> = files.filter(program).collect();
    files.sort();
    files
}

/// What to say where no command can tell which program it is about.
pub fn missing() -> String {
    let files: Vec<_> = programs()
        .iter()
        .map(|file| file.display().to_string())
        .collect();
    let [first, .., last] = files.as_slice() else {
        return NO_PROJECT.into();
    };
    let others = files[..files.len() - 1].join(", ");
    format!(
        "There are several programs here: {others} and {last}. Say which one, as in `frag check {first}`, or with `--app {first}`."
    )
}

pub fn roots(mut paths: Vec<PathBuf>, app: Option<PathBuf>) -> Result<BTreeSet<PathBuf>> {
    paths.extend(app);
    if paths.is_empty() {
        paths = local_app().map_or_else(programs, |file| vec![file]);
    }
    if paths.is_empty() {
        let path = PathBuf::from("apps");
        ensure!(path.try_exists()?, "{NO_PROJECT}");
        paths.push(path);
    }
    Ok(paths.into_iter().collect())
}

pub fn workspaces(roots: &BTreeSet<PathBuf>) -> Result<BTreeSet<PathBuf>> {
    let mut files = BTreeSet::new();
    for path in roots {
        discover(path, &mut files).with_context(|| path.display().to_string())?;
    }
    ensure!(!files.is_empty(), "No Shrapnel workspaces found.");
    Ok(files)
}

fn discover(path: &Path, files: &mut BTreeSet<PathBuf>) -> Result<()> {
    if !path.is_dir() {
        ensure!(
            path == Path::new("@embedded") || path.extension().is_some_and(|v| v == "shr"),
            "Expected a .shr file or a directory"
        );
        files.insert(path.into());
        return Ok(());
    }
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        if ty.is_symlink() {
            continue;
        }
        let file = entry.path();
        if ty.is_dir() {
            let name = entry.file_name();
            if !name.to_string_lossy().starts_with('.')
                && name != "target"
                && name != "node_modules"
            {
                discover(&file, files)?;
            }
        } else if ty.is_file() && file.extension().is_some_and(|v| v == "shr") {
            // Include an unreadable entry so the per-workspace diagnostic
            // does not hide successful results from other workspaces.
            if !is_module(&file).unwrap_or(false) {
                files.insert(file);
            }
        }
    }
    Ok(())
}

// Stop at the first declaration. The compiler reads the complete file once.
fn is_module(path: &Path) -> std::io::Result<bool> {
    for line in BufReader::new(fs::File::open(path)?).lines() {
        let line = line?;
        if let Some(word) = line.split("//").next().unwrap().split_whitespace().next() {
            return Ok(matches!(word, "struct" | "enum" | "fn" | "component"));
        }
    }
    Ok(false)
}

fn write(path: &Path, contents: &str) -> Result<()> {
    fs::File::create_new(path)?.write_all(contents.as_bytes())?;
    Ok(())
}

pub const NO_PROJECT: &str = "No app.shr here. Write one, `frag docs` says how. Or run frag new inbox, enter the new directory, or use --app PATH. Try frag boom for a saved investigation.";

#[derive(Clone, Copy, ValueEnum)]
pub enum Template {
    /// A local review screen with typed forms and three tests
    Inbox,
    /// Junior's failed-check workflow with a recorded, offline test
    Agent,
}

pub fn new(dir: &Path, template: Template) -> Result<Value> {
    let folder = dir
        .file_name()
        .and_then(|s| s.to_str())
        .context("Choose a project directory.")?;
    let mut name = String::new();
    for word in folder
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        name.push_str(&word[..1].to_ascii_uppercase());
        name.push_str(&word[1..]);
    }
    if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
        name.insert_str(0, "App");
    }
    let (source, seed, guide, steps, tip) = match template {
        Template::Inbox => (
            include_str!("templates/inbox.shr")
                .replacen("app Triage", &format!("app {name}"), 1)
                .replacen("page \"Triage\"", &format!("page \"{name}\""), 1),
            include_str!("templates/inbox.seed.json"),
            include_str!("templates/inbox.md"),
            ["frag test", "frag dev"],
            "Switch to the demo agent, choose a team and propose a ticket assignment.",
        ),
        Template::Agent => (
            include_str!("templates/agent.shr").replacen(
                "app JuniorCheck",
                &format!("app {name}"),
                1,
            ),
            "{}\n",
            include_str!("templates/agent.md"),
            ["frag test", "frag playback app.test.json"],
            "Run the recorded check. Edit propose in app.shr, then run frag test to see if the plan changed.",
        ),
    };
    let app = dir.join("app.shr");
    let input = dir.join("app.seed.json");
    ensure!(
        !dir.try_exists()?,
        "{} already exists. Choose a new project directory.",
        dir.display()
    );
    fs::create_dir(dir).with_context(|| format!("Creating {}", dir.display()))?;
    write(
        &dir.join(".gitignore"),
        "/.shrapnel/\n/target/\n/.wrangler/\n*.sqlite*\n*.shrun\nmembers*.json\n*.links.txt\n.env\n.env.*\n.dev.vars\n.dev.vars.*\n",
    )?;
    write(
        &dir.join(".shrapnel-version"),
        &format!("{}\n", crate::distribution::VERSION),
    )?;
    write(&dir.join("README.md"), guide)?;
    // What is so for a project, and then the page for every app.
    let agents = include_str!("templates/agents.md").to_owned() + crate::docs::start();
    write(&dir.join("AGENTS.md"), &agents)?;
    if matches!(template, Template::Agent) {
        write(&dir.join("app.test.json"), &crate::demo::test_recording()?)?;
    }
    write(&app, &source)?;
    write(&input, seed)?;
    Ok(
        json!({"workspace":name,"directory":dir,"program":app,"seed":input,
        "run_in_project":steps, "try":tip}),
    )
}
