//! Static inspection only. No seed, provider, grant or database is opened.
use anyhow::{Result, ensure};
use clap::Args;
use serde::Serialize;
use serde_json::json;
use shrapnel::language::{
    Bundle, Names, Program,
    index::{Declaration, Operation},
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Args, Default)]
pub struct Options {
    /// Workspaces or directories. Defaults to app.shr, the programs in this folder, or apps/.
    paths: Vec<PathBuf>,
    /// Only declarations of this kind
    #[arg(long, value_parser = ["fuse","spark","draft","page","drill","fn","component","view","example","workflow","action","proposal","screen","scenario"])]
    kind: Option<String>,
    /// Exact declaration name, including a module prefix if present
    #[arg(long)]
    name: Option<String>,
    /// Declares this capability in needs, including expanded layers
    #[arg(long)]
    capability: Option<String>,
    /// Awaits or emits the named effect
    #[arg(long)]
    effect: Option<String>,
    /// Uses this host read binding, e.g. repo.search/v1
    #[arg(long)]
    binding: Option<String>,
    /// Reads a table directly or through functions or components
    #[arg(long)]
    reads: Option<String>,
    /// Inserts, updates or deletes rows in a table, itself or through functions
    #[arg(long)]
    writes: Option<String>,
    /// Direct callers, including handlers, UI choices and test steps
    #[arg(long, visible_alias = "callers")]
    calls: Option<String>,
    /// Include all reference locations and structured diagnostics
    #[arg(long)]
    json: bool,
}

#[derive(Serialize)]
struct Provider {
    provider: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    binding: Option<String>,
}

#[derive(Serialize)]
struct Finding {
    path: PathBuf,
    workspace: String,
    #[serde(skip)]
    uses_layout: bool,
    #[serde(flatten)]
    item: Declaration,
    needs: Names,
    channels: Names,
    reads: Names,
    writes: Names,
    calls: Names,
    effects: BTreeMap<String, Provider>,
}

impl Options {
    fn matches(&self, row: &Finding) -> bool {
        self.kind
            .as_deref()
            .is_none_or(|s| s == row.item.kind || s == crate::terminal::spelling(row.item.kind))
            && self.name.as_ref().is_none_or(|s| s == &row.item.name)
            && self
                .capability
                .as_ref()
                .is_none_or(|s| row.needs.contains(s))
            && self
                .effect
                .as_ref()
                .is_none_or(|s| row.effects.contains_key(s))
            && self
                .binding
                .as_ref()
                .is_none_or(|s| row.effects.values().any(|p| p.binding.as_ref() == Some(s)))
            && self.reads.as_ref().is_none_or(|s| row.reads.contains(s))
            && self.writes.as_ref().is_none_or(|s| row.writes.contains(s))
            && self.calls.as_ref().is_none_or(|s| row.calls.contains(s))
    }
}

fn inspect(path: &Path, options: &Options, results: &mut Vec<Finding>) -> Result<()> {
    let (program, items) = Bundle::read(path)?.index()?;
    // All helpers are declared before use. Propagate what they do once, in
    // source order. Offering a button does not execute the action behind it.
    let mut helpers = BTreeMap::<(&str, String), (Names, Names)>::new();
    for item in items {
        let mut row = Finding::new(path, &program, item);
        for site in &row.item.references {
            use Operation::*;
            let target = &site.target;
            match site.op {
                Get | Find | Count | Sum | Min | Max | Scan => {
                    row.reads.insert(target.clone());
                }
                Update | Insert | Delete => {
                    row.writes.insert(target.clone());
                }
                Await | Emit => {
                    row.calls.insert(target.clone());
                    let provider = program.provider(target);
                    let binding = program.read_bindings.get(target).cloned();
                    if matches!(site.op, Await)
                        && !matches!(provider, "manual" | "approval" | "disabled")
                        && binding.is_none()
                        && !program.model_prompts.contains_key(target)
                    {
                        row.calls.insert(provider.to_owned());
                    }
                    row.effects.insert(
                        target.clone(),
                        Provider {
                            provider: provider.to_owned(),
                            binding,
                        },
                    );
                }
                Call | Render => {
                    let kind = if matches!(site.op, Call) {
                        "fn"
                    } else {
                        "component"
                    };
                    let (reads, writes) = &helpers[&(kind, target.clone())];
                    row.reads.extend(reads.iter().cloned());
                    row.writes.extend(writes.iter().cloned());
                    row.calls.insert(target.clone());
                }
                Offer | Choose => {
                    row.calls.insert(target.clone());
                }
            }
        }
        if matches!(row.item.kind, "fn" | "component") {
            let does = (row.reads.clone(), row.writes.clone());
            helpers.insert((row.item.kind, row.item.name.clone()), does);
        }
        if options.matches(&row) {
            results.push(row);
        }
    }
    Ok(())
}

impl Finding {
    fn new(path: &Path, program: &Program, item: Declaration) -> Self {
        let name = &item.name;
        let mut channels = Names::new();
        let needs = match item.kind {
            "workflow" | "proposal" | "action" => {
                let action = &program.actions[name];
                channels = action.channels.clone();
                action.needs.clone()
            }
            "fn" => program.functions[name].needs.clone(),
            "component" => program.components[name].needs.clone(),
            "screen" => program.screen.as_ref().unwrap().needs.clone(),
            _ => Names::new(),
        };
        Self {
            path: path.to_owned(),
            workspace: program.workspace.clone(),
            uses_layout: program.uses_layout,
            item,
            needs,
            channels,
            reads: Names::new(),
            writes: Names::new(),
            calls: Names::new(),
            effects: BTreeMap::new(),
        }
    }

    fn print(&self) {
        let kind = if self.uses_layout {
            crate::terminal::spelling(self.item.kind)
        } else {
            self.item.kind
        };
        println!(
            "{}  {} {}  ({})",
            self.item.location, kind, self.item.name, self.workspace
        );
        for (label, set) in [
            ("needs", &self.needs),
            ("reads", &self.reads),
            ("writes", &self.writes),
            ("calls", &self.calls),
        ] {
            if !set.is_empty() {
                println!(
                    "  {label}  {}",
                    set.iter()
                        .map(String::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            }
        }
        for (effect, provider) in &self.effects {
            let binding = provider
                .binding
                .as_ref()
                .map(|key| format!(" {key}"))
                .unwrap_or_default();
            println!("  {effect} -> {}{binding}", provider.provider);
        }
    }
}

pub fn blast(
    table: String,
    paths: Vec<PathBuf>,
    json: bool,
    app: Option<PathBuf>,
    db: Option<PathBuf>,
    allow: Option<Vec<String>>,
) -> Result<bool> {
    ensure!(
        table.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && table
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_'),
        "Choose a table name, e.g. frag blast issues"
    );
    let options = Options {
        paths,
        writes: Some(table.clone()),
        json,
        ..Default::default()
    };
    report(options, app, db, allow, Some(&table))
}

pub fn run(
    options: Options,
    app: Option<PathBuf>,
    db: Option<PathBuf>,
    allow: Option<Vec<String>>,
) -> Result<bool> {
    report(options, app, db, allow, None)
}

fn report(
    mut options: Options,
    app: Option<PathBuf>,
    db: Option<PathBuf>,
    allow: Option<Vec<String>>,
    blast: Option<&str>,
) -> Result<bool> {
    ensure!(
        db.is_none() && allow.is_none(),
        "Query inspects source. Omit --db and --allow."
    );
    let roots = crate::project::roots(std::mem::take(&mut options.paths), app)?;
    let files = crate::project::workspaces(&roots)?;
    let mut results = vec![];
    let mut errors = vec![];
    for path in &files {
        if let Err(error) = inspect(path, &options, &mut results) {
            if !options.json {
                eprintln!("{}  {error:#}", path.display());
            }
            errors.push(json!({"path":path, "diagnostic":crate::diagnostic(&error)}));
        }
    }
    if options.json {
        let report =
            json!({"files":files.len(), "count":results.len(), "results":results,"errors":errors});
        crate::terminal::Output::Json.print(&report)?;
    } else if let Some(table) = blast {
        let count = results.len();
        let noun = if count == 1 { "writer" } else { "writers" };
        println!(
            "{}Blast radius · {count} possible {noun} of {table}",
            crate::terminal::mark("💥")
        );
        for row in &results {
            println!(
                "    {}.{}   {}:{}",
                row.workspace,
                row.item.name,
                row.path.display(),
                row.item.location.line
            );
        }
        if !errors.is_empty() {
            println!(
                "Incomplete results · {} workspaces failed to compile",
                errors.len()
            );
        }
    } else {
        for row in &results {
            row.print();
        }
        println!(
            "{}Matches  {}    Workspaces  {}    Errors  {}",
            crate::terminal::mark(if errors.is_empty() { "🔎" } else { "💣" }),
            results.len(),
            files.len(),
            errors.len()
        );
    }
    Ok(errors.is_empty())
}
