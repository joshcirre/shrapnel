//! Projects ship with runnable examples. No package registry is required.
use anyhow::{Context, Result, ensure};
use clap::ValueEnum;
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

pub const NO_PROJECT: &str = "No app.shr here. Run shrapnel new inbox, enter the new directory, or use --app PATH. Try shrapnel demo for a saved investigation.";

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
            include_str!("../apps/triage.shr")
                .replacen("workspace Triage", &format!("workspace {name}"), 1)
                .replacen("screen \"Triage\"", &format!("screen \"{name}\""), 1),
            include_str!("../apps/triage.seed.json"),
            include_str!("templates/inbox.md"),
            ["shrapnel test", "shrapnel dev"],
            "Switch to the demo agent, choose a team and propose a ticket assignment.",
        ),
        Template::Agent => (
            include_str!("../apps/junior-check.shr").replacen(
                "workspace JuniorCheck",
                &format!("workspace {name}"),
                1,
            ),
            "{}\n",
            include_str!("templates/agent.md"),
            ["shrapnel test", "shrapnel playback app.test.json"],
            "Run the recorded check. Edit propose in app.shr, then run shrapnel test to see if the plan changed.",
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
        "/.shrapnel/\n/target/\n/.wrangler/\n*.sqlite*\n*.shrun\n.env\n.env.*\n.dev.vars\n.dev.vars.*\n",
    )?;
    write(
        &dir.join(".shrapnel-version"),
        &format!("{}\n", crate::distribution::VERSION),
    )?;
    write(&dir.join("README.md"), guide)?;
    write(&dir.join("AGENTS.md"), include_str!("templates/agents.md"))?;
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
