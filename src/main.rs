mod web;
use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use serde_json::{Value, json};
use shrapnel::{
    language::{Names, compile, compile_file},
    runtime::{Call, Row},
    store::Store,
};
use std::{fs, path::PathBuf};

#[derive(Parser)]
#[command(
    version,
    about = "Run a Shrapnel workspace. All effects are recorded locally."
)]
struct Cli {
    /// A .shr program or an existing .sqlite workspace
    #[arg(long, global = true, default_value = "apps/desk.shr")]
    app: PathBuf,
    /// SQLite history file. Defaults to .shrapnel/<workspace>.sqlite
    #[arg(long, global = true)]
    db: Option<PathBuf>,
    /// Limit host capabilities to a comma-separated subset for this invocation
    #[arg(long, global = true, value_delimiter = ',')]
    allow: Option<Vec<String>>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Compile without opening a database
    Check,
    /// Print the JSON schemas available to a proposing agent
    Tools,
    /// Launch the local web app
    Dev {
        #[arg(long, default_value_t = 7310)]
        port: u16,
        /// Listen on container interfaces. Publish only to loopback.
        #[arg(long)]
        container: bool,
    },
    /// Print the retained checkpoint at the tip of a branch
    Checkpoint {
        #[arg(default_value = "main")]
        branch: String,
    },
    /// Show rows, actions, history and review status
    State {
        #[arg(default_value = "main")]
        branch: String,
    },
    /// List the events and recorded effects of a branch
    History {
        #[arg(default_value = "main")]
        branch: String,
    },
    /// Create an isolated branch at a main checkpoint
    Fork {
        name: String,
        #[arg(long)]
        at: Option<i64>,
    },
    /// Call a CLI action with a JSON object of arguments
    Call {
        action: String,
        #[arg(default_value = "{}")]
        args: String,
        #[arg(long, default_value = "main")]
        branch: String,
        #[arg(long)]
        at: Option<i64>,
    },
    /// Propose an agent action on an existing fork
    Agent {
        branch: String,
        action: String,
        #[arg(default_value = "{}")]
        args: String,
        #[arg(long)]
        at: Option<i64>,
    },
    /// Rehearse each pending proposal against current main
    Diff { branch: String },
    /// Explain the row dependencies and effects of a branch or selected proposals
    Plan {
        #[arg(default_value = "main")]
        branch: String,
        proposals: Vec<i64>,
        /// Dry-run a CLI action against the branch. Stops at the first missing reply.
        #[arg(long, conflicts_with = "proposals")]
        action: Option<String>,
        #[arg(long, requires = "action")]
        args: Option<String>,
    },
    /// Explain a proposal, its prerequisites and any blockers
    #[command(visible_alias = "explain")]
    Why { id: i64 },
    /// List workflow journals or inspect a single run
    Runs { id: Option<i64> },
    /// Answer one pending workflow step with a JSON value
    Resume {
        id: i64,
        #[arg(long)]
        step: usize,
        reply: String,
    },
    /// Verify a run from its original checkpoint without publishing anything
    Replay { id: i64 },
    /// Fork a workflow from a prefix of its recorded answers
    ForkRun {
        id: i64,
        name: String,
        #[arg(long)]
        after: Option<usize>,
        #[arg(long)]
        args: Option<String>,
    },
    /// Apply the exact proposal IDs as one transaction
    Apply {
        branch: String,
        #[arg(required = true)]
        proposals: Vec<i64>,
    },
}

fn call_args(channel: &str, action: String, input: String) -> Result<Call> {
    let args: Row = serde_json::from_str(&input).context("Expected a JSON object of arguments")?;
    Ok(Call {
        action,
        args,
        channel: channel.into(),
    })
}

fn run(cli: Cli) -> Result<Value> {
    let embedded = cli.app.extension().is_some_and(|ext| ext == "sqlite");
    ensure!(
        !embedded || cli.db.is_none(),
        "A .sqlite workspace already contains its database. Omit --db."
    );
    let p = if embedded {
        compile(&Store::source(&cli.app)?)
    } else {
        compile_file(&cli.app)
    }
    .with_context(|| cli.app.display().to_string())?;
    let file = cli.app.with_extension("seed.json");
    let seed = if !embedded && file.try_exists()? {
        fs::read_to_string(&file)?
    } else {
        "{}".into()
    };
    let seed = p.seed(&seed).with_context(|| file.display().to_string())?;
    let mut grants = p.grants();
    if let Some(allow) = cli.allow {
        let subset: Names = allow.into_iter().collect();
        ensure!(
            subset.is_subset(&grants),
            "Unknown grant. Run check to list declared capabilities."
        );
        grants = subset;
    }
    if matches!(cli.command, Command::Check) {
        return Ok(
            json!({"workspace":p.workspace,"tables":p.tables,"actions":p.actions.keys().collect::<Vec<_>>(),
            "view":p.view,"grants":grants,"effects":p.effects,"types":p.types,"functions":p.functions.keys().collect::<Vec<_>>(),
            "workflows":p.actions.iter().filter(|(_,a)|a.workflow).map(|(n,_)|n).collect::<Vec<_>>(),
            "layers":p.layers,"providers":p.providers,"responses":p.outputs}),
        );
    }
    if matches!(cli.command, Command::Tools) {
        return Ok(json!({"tools":p.tools(&grants)}));
    }
    if matches!(cli.command, Command::Dev { .. }) {
        ensure!(p.view.is_some(), "Add a view to use the web host");
    }
    let path = if embedded { Some(cli.app) } else { cli.db }
        .unwrap_or_else(|| PathBuf::from(".shrapnel").join(format!("{}.sqlite", p.workspace)));
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut store = Store::open(&path, p, seed, grants)?;
    match cli.command {
        Command::Check | Command::Tools => unreachable!(),
        Command::Dev { port, container } => web::serve(store, port, container),
        Command::Checkpoint { branch } => store.checkpoint(&branch),
        Command::History { branch } => store.history(&branch),
        Command::State { branch } => store.state(&branch),
        Command::Fork { name, at } => store.fork(&name, at),
        Command::Call {
            action,
            args,
            branch,
            at,
        } => store.call(&branch, call_args("cli", action, args)?, at),
        Command::Agent {
            action,
            args,
            branch,
            at,
        } => store.call(&branch, call_args("agent", action, args)?, at),
        Command::Plan {
            branch,
            proposals,
            action,
            args,
        } => match action {
            Some(name) => store.plan_call(
                &branch,
                call_args("cli", name, args.unwrap_or_else(|| "{}".into()))?,
            ),
            None => store.plan_branch(&branch, &proposals),
        },
        Command::Why { id } => store.why(id),
        Command::Runs { id } => store.runs(id),
        Command::Resume { id, step, reply } => store.resume(
            id,
            step,
            serde_json::from_str(&reply).context("Expected a JSON reply")?,
        ),
        Command::Replay { id } => store.replay_run(id),
        Command::ForkRun {
            id,
            name,
            after,
            args,
        } => store.fork_run(
            id,
            &name,
            after,
            args.as_deref().map(serde_json::from_str).transpose()?,
        ),
        Command::Diff { branch } => store.diff(&branch),
        Command::Apply { branch, proposals } => store.apply(&branch, &proposals),
    }
}

fn main() -> std::process::ExitCode {
    match run(Cli::parse()) {
        Ok(value) => {
            println!("{}", serde_json::to_string_pretty(&value).unwrap());
            std::process::ExitCode::SUCCESS
        }
        Err(e) => {
            let mut error = json!({"error":format!("{e:#}")});
            if let Some(code) = e.downcast_ref::<shrapnel::runtime::Failure>() {
                error["failure"] = json!(code.0);
            }
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}
