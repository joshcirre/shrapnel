//! One prompt and one response per line. No process spawning, credentials,
//! network, model SDK or access to an existing session.
use anyhow::{Context, Result, ensure};
use clap::Args;
use serde_json::json;
use shrapnel::room::{MAX_REQUEST, storage::Database, trial::Answer};
use std::{
    io::{self, BufRead, Read, Write},
    path::PathBuf,
};

#[derive(Args)]
pub struct Options {
    /// Print eligible scenario names and exit
    #[arg(long,conflicts_with_all=["scenario","save","retries"])]
    list: bool,
    /// Select an eligible scenario by name. Defaults to the first name in --list.
    #[arg(long)]
    scenario: Option<String>,
    /// Additional attempts after a rejected answer, per turn
    #[arg(long, default_value_t=0, value_parser=clap::value_parser!(u8).range(0..=5))]
    retries: u8,
    /// Save the verified, committed prefix to a new .sqlite for review
    #[arg(long)]
    save: Option<PathBuf>,
}

fn answer(input: &mut impl BufRead) -> Result<Answer> {
    let mut data = vec![];
    let read = input
        .take((MAX_REQUEST + 2) as u64)
        .read_until(b'\n', &mut data)?;
    ensure!(read > 0, "Expected one JSON answer on stdin.");
    if data.last() == Some(&b'\n') {
        data.pop();
        if data.last() == Some(&b'\r') {
            data.pop();
        }
    } else if read > MAX_REQUEST {
        input.skip_until(b'\n')?;
    }
    ensure!(
        data.len() <= MAX_REQUEST,
        "An answer can use at most 16 KiB."
    );
    serde_json::from_slice(&data).context("Reply with at, choice and any editable fields")
}

pub fn run(
    options: Options,
    app: Option<PathBuf>,
    db: Option<PathBuf>,
    allow: Option<Vec<String>>,
) -> Result<bool> {
    let path = app.context("Select a program with --app to run a trial.")?;
    ensure!(
        db.is_none()
            && (path.extension().is_some_and(|ext| ext == "shr")
                || path.as_os_str() == "@embedded"),
        "Trials always start from a .shr program and its seed. Omit --db."
    );
    let image = crate::live::image(&path, allow)?;
    let app = image.compile()?;
    let choices = app.challenges();
    if options.list {
        crate::terminal::Output::JsonLine.print(&json!({"scenarios":choices}))?;
        return Ok(true);
    }
    let name = options
        .scenario
        .or_else(|| choices.into_iter().next().map(|c| c.name))
        .context("This program has no eligible agent scenarios.")?;
    if let Some(save) = &options.save {
        ensure!(
            save.extension().is_some_and(|ext| ext == "sqlite") && !save.try_exists()?,
            "Choose a new .sqlite file. Existing sessions are never overwritten."
        );
    }
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let result = app.trial(&name, options.retries, |prompt| {
        writeln!(output, "{prompt}")?;
        output.flush()?;
        answer(&mut input)
    })?;
    if let Some(save) = options.save {
        let persisted = Database::snapshot(&save, image, &result.journal)?;
        ensure!(
            persisted == result.report["journal"],
            "Saved trial did not match its verified journal."
        );
    }
    writeln!(output, "{}", result.report)?;
    Ok(result.report["passed"] == true)
}
