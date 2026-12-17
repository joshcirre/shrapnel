//! The read bindings select data, never an executable. Each optional reader
//! sees its own copy of the selected files and a fresh, empty home.
use super::{process, snapshot::Snapshot};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fs, path::Path};

#[derive(Debug, Serialize, Deserialize, PartialOrd, Ord, PartialEq, Eq)]
struct Hit {
    path: String,
    line: usize,
    enclosing: String,
}

#[derive(Serialize)]
pub(super) struct Matches<'a> {
    revision: &'a str,
    reader: &'static str,
    hits: Vec<Hit>,
    limited: bool,
}

impl Matches<'_> {
    pub fn print(&self, label: &str) {
        let limited = if self.limited { " (limited)" } else { "" };
        println!("{}  {label}  {}{limited}", self.reader, self.hits.len());
        for hit in &self.hits {
            if hit.enclosing.is_empty() {
                println!("  {}:{}", hit.path, hit.line);
            } else {
                println!("  {}:{}  {}", hit.path, hit.line, hit.enclosing);
            }
        }
    }
}

impl Snapshot {
    pub fn literal(&self, literal: &str, limit: usize) -> Matches<'_> {
        let mut hits = vec![];
        let mut limited = false;
        'files: for (path, source) in &self.files {
            for (index, line) in source.lines().enumerate() {
                if line.contains(literal) {
                    if hits.len() == limit {
                        limited = true;
                        break 'files;
                    }
                    hits.push(Hit {
                        path: path.clone(),
                        line: index + 1,
                        enclosing: String::new(),
                    });
                }
            }
        }
        Matches {
            revision: &self.revision,
            reader: "shrapnel",
            hits,
            limited,
        }
    }

    // Both adapters sort by path and line first. Scan each matching file
    // once, including when a reader reports several hundred matching lines.
    fn validate(&self, hits: &[Hit], needle: &str) -> Result<()> {
        for group in hits.chunk_by(|a, b| a.path == b.path) {
            let source = self
                .files
                .get(&group[0].path)
                .context("Reader returned a path outside the snapshot")?;
            let mut lines = source.lines();
            let mut previous = 0;
            for same_line in group.chunk_by(|a, b| a.line == b.line) {
                let number = same_line[0].line;
                let text = number
                    .checked_sub(previous + 1)
                    .and_then(|skip| lines.nth(skip));
                ensure!(
                    text.is_some_and(|s| s.contains(needle)),
                    "Reader returned an invalid file location"
                );
                previous = number;
                for hit in same_line {
                    ensure!(
                        hit.enclosing.len() <= 240 && !hit.enclosing.chars().any(char::is_control),
                        "Invalid enclosing name"
                    );
                }
            }
        }
        Ok(())
    }

    pub fn bgrep(&self, program: &Path, literal: &str, limit: usize) -> Result<Matches<'_>> {
        let home = tempfile::tempdir()?;
        let tree = tempfile::tempdir()?;
        let exe = program
            .canonicalize()
            .context("Choose the path to a trusted bgrep executable")?;
        let cmd = || process::isolated(&exe, tree.path(), home.path());
        let (_, version) = process::output(cmd().arg("--version"), 4096, "bgrep version", false)?;
        ensure!(
            std::str::from_utf8(&version)?.trim() == "bgrep 0.1.7",
            "Expected bgrep 0.1.7"
        );
        self.materialize(tree.path())?;
        let (status, output) = process::output(
            cmd().args([
                "--no-config",
                "--no-ignore",
                "-F",
                "--sort",
                "path",
                "--json",
                "-e",
                literal,
                "--",
                ".",
            ]),
            8 * 1024 * 1024,
            "bgrep search",
            true,
        )?;
        let mut hits = vec![];
        let mut summary = None;
        for line in std::str::from_utf8(&output)?.lines() {
            ensure!(summary.is_none(), "Extra output after bgrep summary");
            let event: Value = serde_json::from_str(line).context("Invalid bgrep event")?;
            let data = &event["data"];
            match event["type"].as_str() {
                Some("begin" | "end") => (),
                Some("match") => {
                    let path = data["path"]["text"]
                        .as_str()
                        .context("Missing bgrep path")?;
                    let path = path.strip_prefix("./").unwrap_or(path);
                    let line = data["line_number"]
                        .as_u64()
                        .context("Missing bgrep line number")?;
                    hits.push(Hit {
                        path: path.to_owned(),
                        line: line.try_into()?,
                        enclosing: String::new(),
                    });
                }
                Some("summary") => {
                    summary = Some(
                        data["stats"]["matched_lines"]
                            .as_u64()
                            .context("Missing bgrep count")?,
                    )
                }
                _ => anyhow::bail!("Unexpected bgrep event"),
            }
        }
        ensure!(
            summary == Some(hits.len() as u64) && (status == 1) == hits.is_empty(),
            "Incomplete bgrep result"
        );
        hits.sort();
        hits.dedup();
        self.validate(&hits, literal)?;
        let limited = hits.len() > limit;
        hits.truncate(limit);
        Ok(Matches {
            revision: &self.revision,
            reader: "bgrep 0.1.7",
            hits,
            limited,
        })
    }

    pub fn references(&self, program: &Path, symbol: &str, limit: usize) -> Result<Matches<'_>> {
        #[derive(Deserialize)]
        struct Response {
            kind: String,
            total: usize,
            shown: usize,
            results: Vec<Hit>,
        }
        let home = tempfile::tempdir()?;
        let tree = tempfile::tempdir()?;
        let exe = program
            .canonicalize()
            .context("Choose the path to a trusted local Blaze executable")?;
        let cmd = || process::isolated(&exe, tree.path(), home.path());
        // Later versions use a remote query service. Check the known local
        // interface before copying any code or passing a symbol.
        let (_, version) = process::output(cmd().arg("--version"), 4096, "Blaze version", false)?;
        ensure!(
            std::str::from_utf8(&version)?.trim()
                == "blaze 0.2-dev (src-76d71ac1, nightly-2026-10-27)",
            "Expected the local workspace reader from Blaze v0.20261203.1"
        );
        let (_, help) = process::output(
            cmd().args(["query", "--help"]),
            16384,
            "Blaze query help",
            false,
        )?;
        let help = std::str::from_utf8(&help)?;
        ensure!(
            help.contains("composable workspace query")
                && help.contains("callers(F)")
                && help.contains("--limit <N>"),
            "Unsupported Blaze query interface. Use the local workspace reader."
        );
        // Only .rs blobs are selected for a Rust investigation. Never load
        // the repository's Cargo metadata, dependencies or configuration.
        self.materialize(tree.path())?;
        fs::write(
            tree.path().join("Cargo.toml"),
            "[package]\nname = \"inspection\"\nversion = \"0.0.0\"\nedition = \"2024\"\n",
        )?;
        let (_, output) = process::output(
            cmd().args([
                "query",
                &format!("callers({symbol})"),
                "--json",
                "--limit",
                &limit.to_string(),
            ]),
            1024 * 1024,
            "Blaze callers",
            false,
        )?;
        let response: Response = serde_json::from_slice(&output).context("Invalid Blaze result")?;
        ensure!(
            response.kind == "callers"
                && response.shown == response.results.len()
                && response.shown == response.total.min(limit),
            "Incomplete Blaze result"
        );
        let mut hits = response.results;
        hits.sort();
        hits.dedup();
        self.validate(&hits, symbol)?;
        Ok(Matches {
            revision: &self.revision,
            reader: "blaze v0.20261203.1",
            hits,
            limited: response.total > limit,
        })
    }
}
