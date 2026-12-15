//! The starter is the same application that runs through the offline,
//! shared, browser and agent suites. No package manifest or install step.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub fn local_app() -> Option<PathBuf> {
    let file = PathBuf::from("app.shr");
    file.is_file().then_some(file)
}

fn write(path: &Path, contents: &str) -> Result<()> {
    fs::File::create_new(path)?.write_all(contents.as_bytes())?;
    Ok(())
}

pub fn new(dir: &Path) -> Result<Value> {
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
    let source = include_str!("../apps/triage.shr")
        .replacen("workspace Triage", &format!("workspace {name}"), 1)
        .replacen("screen \"Triage\"", &format!("screen \"{name}\""), 1);
    let seed = include_str!("../apps/triage.seed.json");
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
        "/.shrapnel/\n/target/\n/.wrangler/\n*.sqlite*\n.env\n.env.*\n.dev.vars\n.dev.vars.*\n",
    )?;
    write(&app, &source)?;
    write(&input, seed)?;
    Ok(
        json!({"workspace":name,"directory":dir,"program":app,"seed":input,
        "run_in_project":["shrapnel test","shrapnel serve --demo"],
        "try":"Switch to the demo agent, choose a team and propose a ticket assignment."}),
    )
}
