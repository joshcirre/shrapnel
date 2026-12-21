//! Junior's repository investigation runs the same portable workflow as any
//! other host. The CLI authorizes two fixed read bindings and never approves.
mod process;
mod readers;
mod snapshot;

use anyhow::{Result, ensure};
use clap::Args;
use readers::Matches;
use serde::Deserialize;
use serde_json::{Value, json};
use shrapnel::{
    recovery::{Checkpoint, host::Request},
    runtime::Wait,
};
use snapshot::Snapshot;
use std::path::PathBuf;

#[derive(Args)]
pub struct Options {
    /// One line of literal text. With --blaze, use a Rust name like `run` or `run(`.
    literal: String,
    /// Repository-relative files or directories. Defaults to all visible text files.
    paths: Vec<String>,
    /// Local Git repository root
    #[arg(long, default_value = ".")]
    root: PathBuf,
    /// HEAD or a full Git commit ID. Uncommitted changes are excluded.
    #[arg(long, default_value = "HEAD")]
    rev: String,
    /// Restrict to a file extension without a leading dot, such as shr or rs
    #[arg(long)]
    ext: Option<String>,
    /// Maximum locations recorded per reader
    #[arg(long, default_value_t = 32, value_parser = clap::value_parser!(u32).range(1..=128))]
    limit: u32,
    /// Use a trusted local bgrep 0.1.7 executable for literal matching
    #[arg(long, value_name = "PATH")]
    bgrep: Option<PathBuf>,
    /// Also collect Rust caller candidates using a trusted local Blaze v0.20261203.1. Implies --ext rs.
    #[arg(long, value_name = "PATH")]
    blaze: Option<PathBuf>,
    /// Write a new private checkpoint for offline recovery
    #[arg(long, visible_alias = "out", value_name = "FILE.shrun")]
    save: Option<PathBuf>,
    /// Print a verified recovery report including the pending review
    #[arg(long)]
    json: bool,
}

#[derive(Deserialize)]
struct Pending {
    checkpoint: Box<Checkpoint>,
    wait: Wait,
}

impl Pending {
    fn read<'a>(
        self,
        binding: &str,
        effect: &str,
        args: Value,
        reader: impl FnOnce() -> Result<Matches<'a>>,
    ) -> Result<(Self, Matches<'a>)> {
        ensure!(
            self.wait.provider == "read"
                && self.wait.binding.as_deref() == Some(binding)
                && self.wait.effect == effect
                && json!(self.wait.args) == args,
            "Unexpected request for {binding}"
        );
        let evidence = reader()?;
        let next = Request::Resume {
            digest: self.checkpoint.digest.clone(),
            checkpoint: self.checkpoint,
            through: None,
            request: self.wait,
            value: serde_json::to_value(&evidence)?,
        };
        Ok((serde_json::from_value(next.execute()?)?, evidence))
    }
}

pub fn run(mut options: Options) -> Result<bool> {
    let literal = &options.literal;
    ensure!(
        (1..=256).contains(&literal.len()) && !literal.chars().any(char::is_control),
        "Choose 1–256 bytes of text on a single line"
    );
    let symbol = if options.blaze.is_some() {
        let symbol = literal.strip_suffix('(').unwrap_or(literal);
        ensure!(
            symbol.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                && symbol
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_'),
            "Use a simple Rust identifier for --blaze"
        );
        ensure!(
            options.ext.as_deref().is_none_or(|s| s == "rs"),
            "Blaze requires Rust files"
        );
        options.ext = Some("rs".to_owned());
        symbol
    } else {
        ""
    };
    if let Some(ext) = &options.ext {
        ensure!(
            (1..=32).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_alphanumeric()),
            "Use an extension like rs or shr"
        );
    }
    if let Some(out) = &options.save {
        ensure!(!out.try_exists()?, "Use a new file for {}", out.display());
    }
    snapshot::normalize(&mut options.paths)?;
    let snapshot = Snapshot::read(&options, tempfile::tempdir()?.path())?;
    let limit = options.limit as usize;
    let target = json!({"revision":snapshot.revision,"paths":options.paths,
        "extension":options.ext.as_deref().unwrap_or(""),"limit":limit});
    let start = Request::Start {
        source: include_str!("../apps/junior-search.shr").into(),
        action: "investigate".into(),
        args: serde_json::from_value(json!({"target":target,"literal":literal,"symbol":symbol}))?,
        seed: None,
        clock: None,
    };
    let pending: Pending = serde_json::from_value(start.execute()?)?;
    let (pending, text) = pending.read(
        "repo.search/v1",
        "Repo.search",
        json!({"target":target, "literal":literal}),
        || match &options.bgrep {
            Some(exe) => snapshot.bgrep(exe, literal, limit),
            None => Ok(snapshot.literal(literal, limit)),
        },
    )?;
    let (review, references) = if let Some(exe) = &options.blaze {
        let (next, candidates) = pending.read(
            "rust.references/v1",
            "Rust.references",
            json!({"target":target, "symbol":symbol}),
            || snapshot.references(exe, symbol, limit),
        )?;
        (next, Some(candidates))
    } else {
        (pending, None)
    };
    ensure!(
        review.wait.provider == "approval" && review.wait.effect == "Review.inspect",
        "Missing review"
    );
    let mut report = review
        .checkpoint
        .recover(Some(&review.checkpoint.digest), None)?
        .report;
    if let Some(path) = &options.save {
        report["saved"] = crate::transfer::write_checkpoint(&review.checkpoint, path)?;
    }
    if options.json {
        crate::terminal::Output::Json.print(&report)?;
    } else {
        println!("{}  {literal:?}", snapshot.revision);
        text.print("Matching lines");
        if let Some(candidates) = references {
            candidates.print("Rust candidates");
        }
        println!("{}Waiting for Review.inspect", crate::terminal::mark("⏸️"));
        if let Some(path) = &options.save {
            println!(
                "Saved {}\nSHA-256  {}",
                path.display(),
                review.checkpoint.digest
            );
        }
    }
    Ok(true)
}
