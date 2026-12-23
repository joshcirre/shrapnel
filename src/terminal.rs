//! Presentation only. Protocol and JSON output never call `mark`.
use crate::Command;
use serde_json::Value;
use std::{
    fmt,
    io::{self, IsTerminal, Write},
    sync::OnceLock,
};

/// The ones of the standard library panic as soon as nobody reads on.
macro_rules! print {
    ($($text:tt)*) => { $crate::terminal::print(format_args!($($text)*)) };
}
macro_rules! println {
    () => { print!("\n") };
    ($($text:tt)*) => { print!("{}\n", format_args!($($text)*)) };
}

pub fn print(text: fmt::Arguments) {
    write(text.to_string().as_bytes()).expect("Cannot print");
}

/// Write a report or a part of one. A consumer like grep -q or head may
/// already have its answer. Only tolerate this for a report, never a protocol
/// exchange.
pub fn write(report: &[u8]) -> io::Result<()> {
    match io::stdout().lock().write_all(report) {
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        done => done,
    }
}

static EMOJI: OnceLock<bool> = OnceLock::new();

pub fn configure(force: bool, disable: bool) {
    let enabled = !disable
        && std::env::var_os("NO_EMOJI").is_none()
        && (force || std::io::stdout().is_terminal());
    let _ = EMOJI.set(enabled);
}

pub fn mark(icon: &str) -> String {
    if EMOJI.get() == Some(&true) {
        format!("{icon}  ")
    } else {
        String::new()
    }
}

// The installed compatibility name and the primary name can refer to the
// same executable. Existing scripts keep their original version banner.
pub fn binary() -> &'static str {
    if std::env::args_os().next().is_some_and(|path| {
        std::path::Path::new(&path)
            .file_stem()
            .is_some_and(|s| s == "shrapnel")
    }) {
        "shrapnel"
    } else {
        "frag"
    }
}

// Source spellings for human-readable queries. Stable protocol names remain
// identical for equivalent declarations in either syntax.
pub fn spelling(kind: &str) -> &str {
    match kind {
        "workflow" => "fuse",
        "action" => "spark",
        "proposal" => "draft",
        "screen" => "page",
        "scenario" => "drill",
        name => name,
    }
}

/// Reports meant for a person, unless another program is reading.
pub fn readable(json: bool, text: bool) -> bool {
    text || (!json && (std::io::stdout().is_terminal() || EMOJI.get() == Some(&true)))
}

pub enum Output {
    Json,
    JsonLine,
    Created,
    Checked,
    Recovered,
}

impl Output {
    pub fn for_command(command: &Command) -> Self {
        if matches!(command, Command::Drive { .. }) {
            return Self::JsonLine;
        }
        // The first name of this program always answered in JSON.
        if binary() == "shrapnel" {
            return Self::Json;
        }
        // An agent reads this in a pipe, and needs no more of it than a person.
        if let Command::Check { json: false, .. } = command {
            return Self::Checked;
        }
        // Preserve the original machine protocol when the output is captured.
        if !(std::io::stdout().is_terminal() || EMOJI.get() == Some(&true)) {
            return Self::Json;
        }
        match command {
            Command::New { json: false, .. } => Self::Created,
            Command::Recover(opts) if opts.summary() => Self::Recovered,
            _ => Self::Json,
        }
    }

    pub fn is_summary(&self) -> bool {
        !matches!(self, Self::Json | Self::JsonLine)
    }

    pub fn print(&self, value: &Value) -> anyhow::Result<()> {
        let workspace = value["workspace"].as_str().unwrap_or_default();
        match self {
            Self::Json | Self::JsonLine => {
                let mut report = if matches!(self, Self::Json) {
                    serde_json::to_vec_pretty(value)?
                } else {
                    serde_json::to_vec(value)?
                };
                report.push(b'\n');
                write(&report)?;
            }
            Self::Created => {
                println!("{}Created {workspace} · {}", mark("🧨"), value["program"]);
                println!("Run these commands in {}", value["directory"]);
                for step in value["run_in_project"].as_array().into_iter().flatten() {
                    println!("  {}", step.as_str().unwrap_or_default());
                }
                println!("\n{}", value["try"].as_str().unwrap_or_default());
            }
            Self::Checked => {
                println!("{}{workspace} is fine.{}", mark("💥"), passed(value));
                if value["page"].is_object() {
                    let size = crate::reading::size_of(&value["page"]);
                    let rows = value["page"]["rows"].as_str().unwrap_or("the seed");
                    let who = value["page"]["seen_by"].as_str();
                    let who = who.map(|who| format!(", for {who}")).unwrap_or_default();
                    println!("The page takes {size} with {rows}{who}.");
                }
                // A program without a page has it on its own.
                let actions = [&value["page"]["action"], &value["action"]];
                for most in actions.into_iter().filter_map(crate::reading::exertion) {
                    println!("The heaviest action is {most}.");
                }
                for warning in value["warnings"].as_array().into_iter().flatten() {
                    println!("{}", warning.as_str().unwrap_or_default());
                }
                crate::reading::parts(&value["page"])
                    .iter()
                    .for_each(|part| println!("{part}"));
            }
            Self::Recovered => {
                let action = value["action"].as_str().unwrap_or_default();
                println!(
                    "{}Verified {workspace}.{action} · {} data shards",
                    mark("🧩"),
                    value["blocks"]
                );
                if let Some(index) = value["repaired_block"].as_u64() {
                    println!("  Rebuilt shard #{index}");
                }
                println!(
                    "  SHA-256  {}",
                    value["digest"].as_str().unwrap_or_default()
                );
                println!(
                    "  Reused {} of {} replies",
                    value["reused"], value["available"]
                );
                println!(
                    "{}Waiting for {} · no changes committed",
                    mark("⏸️"),
                    value["wait"]["effect"].as_str().unwrap_or_default()
                );
            }
        }
        Ok(())
    }
}

/// ` 8 drills and 1 example passed.` Without either, what people press and call
/// could still do anything.
fn passed(report: &Value) -> String {
    let counted = |key: &str, one: &str| {
        let count = report[key].as_array().map_or(0, Vec::len);
        let more = if count == 1 { "" } else { "s" };
        (count > 0).then(|| format!("{count} {one}{more}"))
    };
    let drills = counted("verified_scenarios", "drill");
    let examples = counted("verified_examples", "example");
    let both: Vec<_> = drills.into_iter().chain(examples).collect();
    let acts = report["actions"]
        .as_array()
        .is_some_and(|all| !all.is_empty());
    match both.is_empty() {
        false => format!(" {} passed.", both.join(" and ")),
        true if acts || report["page"].is_object() => " It has no drills yet.".into(),
        true => String::new(),
    }
}
