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
        // Preserve the original machine protocol when the output is captured.
        if binary() == "shrapnel"
            || !(std::io::stdout().is_terminal() || EMOJI.get() == Some(&true))
        {
            return Self::Json;
        }
        match command {
            Command::New { json: false, .. } => Self::Created,
            Command::Check { json: false, .. } => Self::Checked,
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
                println!("{}Checked {workspace}", mark("💥"));
                for (key, label) in [
                    ("tables", "Tables"),
                    ("actions", "Operations"),
                    ("effects", "Signals"),
                    ("grants", "Grants"),
                ] {
                    let names = match &value[key] {
                        Value::Object(map) => map.keys().map(String::as_str).collect::<Vec<_>>(),
                        Value::Array(list) => list.iter().filter_map(Value::as_str).collect(),
                        _ => continue,
                    };
                    if !names.is_empty() {
                        println!("  {label:<12}{}", names.join(", "));
                    }
                }
                if value["page"].is_object() {
                    let size = crate::reading::size_of(&value["page"]);
                    let rows = value["page"]["rows"].as_str().unwrap_or("the seed");
                    println!("  {:<12}{size} with {rows}", "Page");
                }
                for warning in value["warnings"].as_array().into_iter().flatten() {
                    println!("{}", warning.as_str().unwrap_or_default());
                }
                crate::reading::parts(&value["page"])
                    .iter()
                    .for_each(|part| println!("{part}"));
                println!("Use frag check --json for the full report.");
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
