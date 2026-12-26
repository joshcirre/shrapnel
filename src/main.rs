// The others print with what this one has, so it comes first.
#[macro_use]
mod terminal;
mod assets;
mod change;
mod command;
mod demo;
mod desktop;
mod distribution;
mod docs;
mod drive;
mod flak;
mod help;
mod keys;
mod live;
mod look;
mod pack;
mod page;
mod project;
mod query;
mod reading;
mod report;
mod search;
mod sentry;
mod site;
mod tester;
mod transfer;
mod trial;
mod web;
mod window;
mod worker;
use anyhow::{Context, Result, ensure};
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use serde_json::{Value, json};
use shrapnel::{
    language::{Bundle, Names, Several, compile, compile_file},
    play::{MAX_RUN_BYTES, Player, Request, Run, TOO_LARGE},
    room::App,
    runtime::{Call, Decision, Row},
    store::Store,
};
use std::{fs, path::PathBuf};

#[derive(Parser)]
#[command(
    name = terminal::binary(),
    version = env!("SHRAPNEL_BUILD_LABEL"),
    about = "Frag · The Shrapnel CLI. Run an agent, recover its work and try another decision.",
)]
struct Cli {
    /// Show emoji even when human-readable output is redirected
    #[arg(long, global = true)]
    emoji: bool,
    /// Hide emoji (also available through NO_EMOJI)
    #[arg(long, global = true)]
    no_emoji: bool,
    /// A .shr file, a saved .sqlite, an app's data folder or @embedded. Defaults to app.shr, or to the only program in this folder.
    #[arg(long, global = true)]
    app: Option<PathBuf>,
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
    /// Simulate a crash and rebuild a missing shard of a saved run offline
    Boom {
        /// Print the same verified report as recover --demo
        #[arg(long)]
        json: bool,
    },
    /// The page that most apps need, or the part of the docs about a word
    #[command(visible_alias = "guide")]
    Docs(docs::Options),
    /// Find every possible writer of a table, with source locations
    Blast {
        table: String,
        /// Workspaces or directories. Defaults to app.shr, the programs in this folder, or apps/.
        paths: Vec<PathBuf>,
        /// Return the full query report with references
        #[arg(long)]
        json: bool,
    },
    /// Reopen Junior's investigation and compare plans offline
    Demo(demo::Options),
    /// Show the build, target and supported recording formats
    Version {
        #[arg(long)]
        json: bool,
    },
    /// Check this executable and the local project's version pin
    Doctor {
        #[arg(long)]
        json: bool,
    },
    /// Create a runnable project with typed forms, an agent trial and tests
    New {
        directory: PathBuf,
        #[arg(long, value_enum, default_value_t = project::Template::Inbox)]
        template: project::Template,
        /// Print the project paths and next steps as JSON
        #[arg(long)]
        json: bool,
    },
    /// Test examples, drills and saved replies without a database
    Test {
        /// Program files or directories. Defaults to app.shr, the programs in this folder, or apps/
        paths: Vec<PathBuf>,
        /// Rerun new, changed and previously failing workspaces. Saves local fingerprints.
        #[arg(long)]
        affected: bool,
        /// List which workspaces would run or be skipped without executing them
        #[arg(long)]
        list: bool,
        /// Explain why each workspace runs or is skipped
        #[arg(long)]
        explain: bool,
        /// Rerun only workspaces that failed on the previous cached run
        #[arg(long)]
        failed: bool,
        /// Show the N slowest workspaces after running
        #[arg(long, value_name = "N")]
        slowest: Option<usize>,
        /// Test shuffled, missing and damaged shards of a bundled run in memory
        #[arg(long, conflicts_with_all = ["affected", "paths", "list", "explain", "failed", "slowest"])]
        flak: bool,
        /// Return structured results, including every failure
        #[arg(long)]
        json: bool,
    },
    /// Find declarations, callers, effects and table access in Shrapnel source
    Query(query::Options),
    /// Search a local Git commit and save the evidence for offline review
    Search(search::Options),
    /// Substitute a real agent for the scripted decisions in a scenario over JSON Lines
    Trial(trial::Options),
    /// Show the page of an app as text or as a picture, after some steps
    Look(look::Options),
    /// Let several people use an app together, or try it alone with --demo
    Serve(live::Options),
    /// Package a program as an app or a command that keeps one person's data
    Desktop(desktop::Options),
    /// Do what has `pub(cli)` in a program, as its packaged app does in a terminal
    ///
    /// `frag run app.shr start acme` gives `acme` to `pub(cli) spark start(project: Text)`.
    /// `frag run app.shr --help` lists what the program has. It uses the rows of `frag serve`,
    /// unless --data names a folder.
    #[command(disable_help_flag = true)]
    Run(command::Options),
    /// Build a Cloudflare Worker with WebSockets and a SQLite-backed Durable Object
    Worker(worker::Options),
    /// Publish a small screen and its finite button paths as static HTML
    Page(page::Options),
    /// Compile a browser declaration into a static site and a single offline file
    Site(site::Options),
    /// Start a private workspace with explicit text files in its files table
    Capture {
        #[arg(long)]
        root: PathBuf,
        #[arg(long)]
        out: PathBuf,
        /// Relative paths in ID order, beginning at 1
        #[arg(required = true)]
        files: Vec<String>,
    },
    /// Export a suspended run or an earlier point before approval
    SaveRun {
        id: i64,
        /// Stop after these initial model replies and reads, even for a finished run
        #[arg(long)]
        through: Option<usize>,
        #[arg(long)]
        out: PathBuf,
    },
    /// Verify a portable checkpoint offline. Optionally resume in a fresh SQLite file.
    Recover(transfer::Recover),
    /// Write a snapshot of the files table to a new directory without executing it
    ExportFiles {
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        at: Option<i64>,
        #[arg(long, default_value = "main")]
        branch: String,
    },
    /// Inspect a recorded workflow from its seed, without opening a database
    Playback {
        recording: PathBuf,
        /// Reuse this many answers (all by default)
        #[arg(long)]
        through: Option<usize>,
        /// Supply one replacement JSON value for the next model request
        #[arg(long, requires = "through")]
        answer: Option<String>,
        /// Run another program on the original seed and compare its draft before approval
        #[arg(long, conflicts_with_all = ["through", "answer"])]
        compare: Option<PathBuf>,
    },
    /// Make a key or a personal link for each person who uses a shared app
    Keys(keys::Options),
    /// Recheck every event in a saved shared .sqlite session
    VerifySession {
        /// The session, if it isn't in --app
        session: Option<PathBuf>,
    },
    /// Move a saved session to a changed program and keep its history
    Upgrade(change::Upgrade),
    /// Return a saved session to a program it ran before
    Revert(change::Revert),
    /// List the programs a saved session has run
    Versions(change::Versions),
    /// Try a new release on every saved session, then move the unaffected ones
    Rollout(change::Rollout),
    /// Start a customer's version of an app
    Customize(change::Customize),
    /// Look for mistakes in an app, or for a case where two versions differ
    Hunt(change::Hunt),
    /// Save what one failed attempt needs to fail again, without people's text
    Report(report::Make),
    /// Repeat a failure from its report, and try a fixed program on it
    Reproduce(report::Reproduce),
    /// Rebuild a downloaded recording as a new, verified SQLite session
    Restore {
        /// Input-only JSON recording downloaded from Verify replay
        #[arg(long)]
        from: PathBuf,
        /// Fresh .sqlite file
        #[arg(long)]
        out: PathBuf,
        /// Require this independently obtained final event digest
        #[arg(long)]
        expect_digest: Option<String>,
    },
    /// Run a named scenario and save its verified decisions as a new shared session
    Record {
        scenario: String,
        #[arg(long)]
        out: PathBuf,
    },
    /// Check a candidate program against a verified session, without saving changes
    Compare {
        /// A shared .sqlite recording, including its original seed and grants
        #[arg(long)]
        from: PathBuf,
        /// Include the first differing values or error text in the private report
        #[arg(long)]
        values: bool,
    },
    /// Save an independently verified SQLite copy of the Postgres session
    #[cfg(feature = "cloud")]
    Snapshot {
        #[arg(long)]
        out: PathBuf,
    },
    /// Compile a program, run its drills and count the steps of its page
    Check {
        /// The program, if it isn't in --app
        file: Option<PathBuf>,
        /// Count the steps of the page with these rows, and list its heaviest
        /// parts: a seed, a session .sqlite or an app's data folder
        #[arg(long, value_name = "ROWS")]
        seed: Option<PathBuf>,
        /// Print the full schema, providers and grants as JSON
        #[arg(long)]
        json: bool,
    },
    /// Print the JSON schemas available to a proposing agent
    Tools,
    /// Build a self-contained HTML player from a .shr screen and its seed
    Pack(pack::Options),
    /// Play a screen on an isolated copy of its seed. Returns visible choices and a replayable run.
    Play {
        /// Choices in order, by number or action. Append ={"field":1} for a form.
        choices: Vec<String>,
        /// Import a run exported by a browser or a prior invocation
        #[arg(long)]
        from: Option<PathBuf>,
        /// Branch from this many recorded decisions (0 means start over)
        #[arg(long, requires = "from")]
        at: Option<usize>,
        /// Write only the replayable decisions to a new file
        #[arg(long)]
        save: Option<PathBuf>,
        /// Restrict decisions to actions exposed to agents
        #[arg(long)]
        agent: bool,
        /// Return visible evidence and numbered choices without layout details
        #[arg(long)]
        brief: bool,
    },
    /// Launch the local web app
    Dev {
        #[arg(long, default_value_t = 7310)]
        port: u16,
        /// Listen on container interfaces. Publish only to loopback.
        #[arg(long)]
        container: bool,
        /// Enable the model button using a trusted JSON-lines host on stdin/stdout.
        #[arg(long, conflicts_with = "container")]
        model_stdio: bool,
    },
    /// Print the retained checkpoint at the tip of a branch
    Checkpoint {
        #[arg(default_value = "main")]
        branch: String,
    },
    /// Show the rows in a saved session, an app's data folder or a workspace
    State {
        /// A session, or a room or branch of the one in --app
        #[arg(default_value = "main")]
        branch: String,
        /// Show a session as it was after this step
        #[arg(long, value_name = "STEP")]
        at: Option<usize>,
        #[command(flatten)]
        show: change::Show,
    },
    /// List what happened in a saved session, an app's data folder or a workspace
    History {
        /// A session, or a room or branch of the one in --app
        #[arg(default_value = "main")]
        branch: String,
        #[command(flatten)]
        show: change::Show,
    },
    /// Create an isolated branch at a main checkpoint
    Fork {
        name: String,
        #[arg(long)]
        at: Option<i64>,
    },
    /// Call an action of a workspace with a JSON object of arguments. For an app, see `run`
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
    #[command(visible_alias = "explain", after_help = "`frag explain` is the same.")]
    Why { id: i64 },
    /// List workflow journals or inspect a single run
    Runs { id: Option<i64> },
    /// Send only model waits to a JSON-lines host. Stop at reads, approval, manual input or the turn limit.
    Drive {
        id: i64,
        /// Save each model request and the next pending step
        #[arg(long)]
        checkpoints: Option<PathBuf>,
        #[arg(long, default_value_t=8, value_parser=clap::value_parser!(u8).range(1..=32))]
        limit: u8,
    },
    /// Answer one pending workflow step with a JSON value
    Resume {
        id: i64,
        #[arg(long)]
        step: usize,
        /// Host binding required for a read, e.g. github.check/v1
        #[arg(long)]
        read: Option<String>,
        /// JSON value, or - to read JSON from standard input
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

fn run(mut cli: Cli) -> Result<Value> {
    let (file, usage) = match &mut cli.command {
        Command::Check { file, .. } => (
            file.take(),
            "frag check app.shr`. `frag test FOLDER` goes through all of them.",
        ),
        Command::Desktop(options) => (options.file.take(), "frag desktop app.shr --out Tab.app`."),
        _ => (None, ""),
    };
    if let Some(file) = file.map(reading::inside) {
        ensure!(
            cli.app.is_none() && !file.is_dir(),
            "Name one program, as in `{usage}"
        );
        cli.app = Some(file);
    }
    if let Command::Recover(options) = cli.command {
        ensure!(
            cli.app.is_none() && cli.db.is_none() && cli.allow.is_none(),
            "Use recover CHECKPOINT with no app, database or grant overrides"
        );
        return transfer::recover(options);
    }
    if let Command::New {
        directory,
        template,
        ..
    } = cli.command
    {
        ensure!(
            cli.app.is_none() && cli.db.is_none() && cli.allow.is_none(),
            "Use new with just the destination directory."
        );
        return project::new(&directory, template);
    }
    let implicit = cli.app.is_none();
    let app_path = cli
        .app
        .or_else(project::local_app)
        .or_else(|| {
            (cfg!(feature = "embed") && matches!(cli.command, Command::Restore { .. }))
                .then(|| PathBuf::from("@embedded"))
        })
        .unwrap_or_else(|| PathBuf::from("apps/desk.shr"));
    #[cfg(feature = "cloud")]
    if let Command::Snapshot { out } = cli.command {
        ensure!(
            out.extension().is_some_and(|s| s == "sqlite"),
            "Use a new .sqlite file"
        );
        return shrapnel::room::postgres::Postgres::snapshot(&out);
    }
    if let Command::Keys(options) = cli.command {
        return keys::run(options);
    }
    if let Command::Report(options) = cli.command {
        ensure!(
            cli.db.is_none() && cli.allow.is_none(),
            "Use `frag report SESSION.sqlite NUMBER`. The session holds its program."
        );
        return report::make(options, (!implicit).then_some(app_path));
    }
    let named = matches!(cli.command, Command::VerifySession { session: Some(_) });
    if implicit
        && !named
        && app_path == std::path::Path::new("apps/desk.shr")
        && !app_path.try_exists()?
    {
        anyhow::bail!(project::missing());
    }
    if !implicit {
        reading::found(&app_path)?;
    }
    if let Command::Desktop(options) = cli.command {
        ensure!(cli.db.is_none(), "The app keeps its own data. Omit --db.");
        return desktop::build(&app_path, cli.allow, options);
    }
    if let Command::Worker(options) = cli.command {
        ensure!(
            cli.db.is_none(),
            "Use --app file.sqlite to package a saved session"
        );
        return worker::build(app_path, cli.allow, options);
    }
    if let Command::Serve(options) = cli.command {
        return live::serve(app_path, cli.db, cli.allow, options);
    }
    if let Command::VerifySession { session } = cli.command {
        ensure!(
            cli.db.is_none() && cli.allow.is_none(),
            "Use --app path/to/session.sqlite verify-session"
        );
        let app = (!implicit || session.is_none()).then_some(app_path);
        let file = reading::session(app, session, "verify-session")?;
        return shrapnel::room::storage::Database::verify(&file);
    }
    if let Command::Restore {
        from,
        out,
        expect_digest,
    } = cli.command
    {
        ensure!(
            cli.db.is_none() && out.extension().is_some_and(|s| s == "sqlite"),
            "Restore into --out NEW.sqlite. Omit --db."
        );
        let image = live::image(&app_path, cli.allow)?;
        let report = shrapnel::room::storage::Database::restore_recording(
            &from,
            &out,
            image,
            expect_digest.as_deref(),
        )?;
        return Ok(json!({"file":out, "journal":report}));
    }
    if let Command::Compare { from, values } = cli.command {
        ensure!(
            cli.db.is_none()
                && cli.allow.is_none()
                && (app_path.extension().is_some_and(|s| s == "shr")
                    || app_path.as_os_str() == "@embedded"),
            "Use --app candidate.shr compare --from recorded.sqlite. The recording supplies its seed and grants."
        );
        let candidate = compile_file(&app_path).with_context(|| app_path.display().to_string())?;
        return shrapnel::room::storage::Database::compare(&from, candidate, values);
    }
    if let Command::Record { scenario, out } = cli.command {
        ensure!(
            cli.db.is_none()
                && !app_path.extension().is_some_and(|s| s == "sqlite")
                && out.extension().is_some_and(|s| s == "sqlite"),
            "Record a scenario from source with --out NEW.sqlite. Omit --db."
        );
        let image = live::image(&app_path, cli.allow)?;
        let journal = image.checked()?.record(&scenario)?;
        // A drill begins with the rows it was written for, or with its own.
        let image = image.begun(&scenario)?;
        let report = shrapnel::room::storage::Database::snapshot(&out, image, &journal)?;
        return Ok(json!({"scenario":scenario, "file":out, "journal":report}));
    }
    if let Command::Site(options) = cli.command {
        ensure!(
            cli.db.is_none() && cli.allow.is_none(),
            "Sites use public sources. Omit --db and --allow."
        );
        return site::build(app_path, options);
    }
    if let Command::Page(options) = cli.command {
        ensure!(
            cli.db.is_none() && cli.allow.is_none(),
            "Pages use a source program and seed. Omit --db and --allow."
        );
        return page::build(app_path, options);
    }
    if let Command::Pack(options) = cli.command {
        ensure!(
            cli.allow.is_none() && cli.db.is_none(),
            "Pack uses the source, declared capabilities and seed only. Omit --allow and --db."
        );
        return pack::build(app_path, options);
    }
    let embedded = app_path.extension().is_some_and(|ext| ext == "sqlite");
    if matches!(cli.command, Command::Playback { .. }) {
        ensure!(
            app_path.extension().is_some_and(|ext| ext == "shr") && cli.db.is_none(),
            "Use a .shr file and its seed without --db."
        );
    }
    ensure!(
        !embedded || cli.db.is_none(),
        "A .sqlite workspace already contains its database. Omit --db."
    );
    let checks = matches!(cli.command, Command::Check { .. });
    let p = if embedded {
        compile(&Store::source(&app_path)?)
    } else if checks {
        Bundle::read(&app_path).and_then(|bundle| bundle.check())
    } else {
        compile_file(&app_path)
    }
    .with_context(|| app_path.display().to_string())?;
    let file = app_path.with_extension("seed.json");
    let seed = if embedded {
        "{}".into()
    } else {
        shrapnel::language::read_seed(&app_path)?
    };
    if let Command::Capture { root, out, files } = cli.command {
        ensure!(
            !embedded && cli.db.is_none() && cli.allow.is_none(),
            "Use --app PROGRAM.shr capture --root DIR --out NEW.sqlite FILE..."
        );
        return transfer::capture(p, &seed, &root, &out, files);
    }
    let rows = seed;
    let seed = p.seed(&rows).with_context(|| file.display().to_string())?;
    let mut grants = p.grants();
    if let Some(allow) = cli.allow {
        let subset: Names = allow.into_iter().collect();
        ensure!(
            subset.is_subset(&grants),
            "Unknown grant. Run check to list declared capabilities."
        );
        grants = subset;
    }
    if let Command::Playback {
        recording,
        through,
        answer,
        compare,
    } = cli.command
    {
        use shrapnel::playback::{Playback, Request};
        let file = fs::File::open(&recording).with_context(|| recording.display().to_string())?;
        let recording = serde_json::from_reader(std::io::BufReader::new(file))
            .with_context(|| recording.display().to_string())?;
        let playback = Playback::new(p, seed, grants, recording)?;
        if let Some(path) = compare {
            return playback
                .compare_review(&compile_file(&path).with_context(|| path.display().to_string())?);
        }
        let answer = answer.map(|v| serde_json::from_str(&v)).transpose()?;
        return playback.run(Request {
            through,
            answer,
            approval: None,
        });
    }
    if let Command::Check { seed, .. } = &cli.command {
        let others = seed.as_deref();
        let others = others.map(|path| reading::rows(path, &app_path, &p, &rows));
        let others = others.transpose()?;
        ensure!(
            others.is_none() || (p.screen.is_some() && !embedded),
            "--seed counts the steps of a page. Name a .shr file that has one."
        );
        let mut warnings = p.notes();
        let mut summary = json!({"workspace":p.workspace,"tables":p.tables,"actions":p.actions.keys().collect::<Vec<_>>(),
            "view":p.view,"grants":grants,"effects":p.effects,"types":p.types,"functions":p.functions.keys().collect::<Vec<_>>(),
            "workflows":p.actions.iter().filter(|(_,a)|a.workflow).map(|(n,_)|n).collect::<Vec<_>>(),
            "layers":p.layers,"providers":p.providers,"responses":p.outputs,
            "screen":p.screen.as_ref().map(|s|&s.title),"components":p.components.keys().collect::<Vec<_>>()});
        if !p.read_bindings.is_empty() {
            summary["read_bindings"] = json!(p.read_bindings);
        }
        if !p.names.is_empty() {
            summary["names"] = json!(p.names);
        }
        if !p.defaults.is_empty() {
            summary["defaults"] = json!(p.defaults);
        }
        if let Some(spec) = &p.browser
            && !embedded
        {
            summary["browser"] = site::check(&app_path, &p, spec)?;
        }
        let drilled = !p.scenarios.is_empty();
        if (p.screen.is_some() || drilled) && !embedded {
            let paged = p.screen.is_some();
            let shared = p.actions.values().any(|a| a.proposal);
            let own = shrapnel::language::read_drill_seed(&app_path)?;
            let today = || shrapnel::runtime::Clock::local(None);
            let now = p.uses_clock.then(today).transpose()?;
            let begin = own.as_deref().unwrap_or(&rows);
            let failing = || App::failing(compile_file(&app_path)?, grants.clone(), begin);
            let (app, drills) = App::tested(p, grants.clone(), &rows, own.as_deref(), None)
                .map_err(|error| match failing() {
                    Ok(all) if all.len() > 1 => Several(all).into(),
                    _ => error,
                })
                .map_err(|error| noting(error, &warnings))?;
            let action = app.heaviest();
            warnings.extend(action.iter().flat_map(reading::strained));
            if paged {
                let mut page = app.page_size(others.as_deref(), now)?;
                warnings.extend(reading::crowded(&page));
                warnings.extend(app.unguarded());
                // Next to the page, because it is about the same limit.
                if let Some(action) = action {
                    page["action"] = action;
                }
                let empty = app.opens_empty();
                warnings.extend(empty.unwrap_or_else(|error| Some(format!("{error:#}"))));
                if let Some(rows) = seed {
                    page["rows"] = json!(rows);
                }
                summary["page"] = page;
            } else if let Some(action) = action {
                summary["action"] = action;
            }
            summary["verified_scenarios"] = json!(drills);
            summary["requires_session"] = json!(shared);
            if paged && !shared && own.is_none() {
                let player = app.into_player()?;
                player.play(Request::default(), "web")?;
                summary["verified_examples"] =
                    json!(player.examples()?.into_keys().collect::<Vec<_>>());
            }
        }
        if !warnings.is_empty() {
            summary["warnings"] = json!(warnings);
        }
        return Ok(summary);
    }
    if matches!(cli.command, Command::Tools) {
        return Ok(json!({"tools":p.tools(&grants)}));
    }
    if let Command::Play {
        choices,
        from,
        at,
        save,
        agent,
        brief,
    } = cli.command
    {
        ensure!(
            !embedded && cli.db.is_none(),
            "Play a .shr file with its seed. Use --from to continue a run."
        );
        let run = from
            .map(|path| -> Result<Run> {
                let named = || path.display().to_string();
                let size = fs::metadata(&path).with_context(named)?.len();
                ensure!(size <= MAX_RUN_BYTES as u64, TOO_LARGE);
                Ok(serde_json::from_slice(
                    &fs::read(&path).with_context(named)?,
                )?)
            })
            .transpose()?;
        let mut request = Request {
            run,
            at,
            ..Default::default()
        };
        for choice in choices {
            let (action, args) = choice.split_once('=').unzip();
            let action = action.unwrap_or(&choice);
            if let Ok(number) = action.parse::<usize>() {
                request.picks.push(number);
                let fields = args
                    .map(serde_json::from_str)
                    .transpose()
                    .context("Supply form values as NUMBER={...}")?
                    .unwrap_or_default();
                request.submissions.push(fields);
            } else {
                request.choose.push(Decision {
                    action: action.into(),
                    args: serde_json::from_str(args.unwrap_or("{}"))
                        .context("Expected ACTION or ACTION={...}")?,
                });
            }
        }
        if p.uses_clock {
            request.clock = Some(shrapnel::runtime::Clock::local(None)?);
        }
        let result =
            Player::new(p, seed, grants)?.play(request, if agent { "agent" } else { "cli" })?;
        if let Some(path) = save {
            let file = fs::File::create_new(&path)
                .with_context(|| format!("Choose a new path to save {}", path.display()))?;
            serde_json::to_writer(file, &result.run)?;
        }
        return Ok(if brief { result.brief() } else { json!(result) });
    }
    if let Command::Dev {
        port,
        container,
        model_stdio,
    } = &cli.command
    {
        if p.view.is_none()
            && p.screen.is_some()
            && !embedded
            && !container
            && !model_stdio
            && cli.db.is_none()
        {
            return live::local_demo(&app_path, grants, *port);
        }
        ensure!(
            p.view.is_some(),
            "Use dev with a view or local screen. For a workflow, run frag test or frag playback app.test.json."
        );
    }
    let path = if embedded { Some(app_path) } else { cli.db }
        .unwrap_or_else(|| PathBuf::from(".shrapnel").join(format!("{}.sqlite", p.workspace)));
    if let Command::State { branch, .. } | Command::History { branch, .. } = &cli.command {
        reading::before(&path, branch)?;
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut store = Store::open(&path, p, seed, grants)?;
    match cli.command {
        Command::Boom { .. }
        | Command::Blast { .. }
        | Command::Demo(_)
        | Command::Version { .. }
        | Command::Doctor { .. }
        | Command::New { .. }
        | Command::Test { .. }
        | Command::Query(_)
        | Command::Search(_)
        | Command::Run(_)
        | Command::Trial(_)
        | Command::Docs(_) => unreachable!(),
        #[cfg(feature = "cloud")]
        Command::Snapshot { .. } => unreachable!(),
        Command::Serve(_)
        | Command::Capture { .. }
        | Command::Recover(_)
        | Command::Page(_)
        | Command::Site(_)
        | Command::Playback { .. }
        | Command::Keys(_)
        | Command::Worker(_)
        | Command::Look(_)
        | Command::Desktop(_)
        | Command::VerifySession { .. }
        | Command::Upgrade(_)
        | Command::Revert(_)
        | Command::Versions(_)
        | Command::Rollout(_)
        | Command::Customize(_)
        | Command::Hunt(_)
        | Command::Report(_)
        | Command::Reproduce(_)
        | Command::Restore { .. }
        | Command::Record { .. }
        | Command::Compare { .. }
        | Command::Check { .. }
        | Command::Tools
        | Command::Play { .. }
        | Command::Pack(_) => unreachable!(),
        Command::Dev {
            port,
            container,
            model_stdio,
        } => web::serve(store, port, container, model_stdio),
        Command::Checkpoint { branch } => store.checkpoint(&branch),
        Command::SaveRun { id, out, through } => transfer::save(&store, id, through, &out),
        Command::ExportFiles { out, branch, at } => transfer::export(&store, &branch, at, &out),
        Command::History { branch, show } => {
            ensure!(!show.text, reading::WORKSPACE);
            store.history(&branch)
        }
        Command::State { branch, at, show } => {
            ensure!(!show.text && at.is_none(), reading::WORKSPACE);
            store.state(&branch)
        }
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
        Command::Drive {
            id,
            limit,
            checkpoints,
        } => drive::run(&mut store, id, limit, None, checkpoints.as_deref()),
        Command::Resume {
            id,
            step,
            read,
            reply,
        } => {
            let value = if reply == "-" {
                use std::io::Read;
                let mut bytes = Vec::new();
                let limit = shrapnel::recovery::MAX_INPUT;
                std::io::stdin()
                    .take(limit as u64 + 1)
                    .read_to_end(&mut bytes)?;
                ensure!(bytes.len() <= limit, "Reply exceeds 4 MiB");
                serde_json::from_slice(&bytes)
            } else {
                serde_json::from_str(&reply)
            }
            .context("Expected a JSON reply")?;
            store.resume_bound(id, step, read.as_deref(), value)
        }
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

/// A drill that fails with what may be the reason. The error keeps its place.
fn noting(error: anyhow::Error, notes: &[String]) -> anyhow::Error {
    if notes.is_empty() {
        return error;
    }
    let error = match error.downcast::<Several>() {
        Ok(Several(mut all)) => {
            let last = all.pop().map(|last| noting(last, notes));
            all.extend(last);
            return Several(all).into();
        }
        Err(error) => error,
    };
    let place = error
        .downcast_ref::<shrapnel::language::Location>()
        .cloned();
    let said = format!("{error:#}\n{}", notes.join("\n"));
    match place {
        Some(place) => {
            let rest = said.strip_prefix(&format!("{place}: ")).unwrap_or(&said);
            anyhow::anyhow!(rest.to_owned()).context(place)
        }
        None => anyhow::anyhow!(said),
    }
}

/// Each mistake that an error is about.
fn mistakes(e: &anyhow::Error) -> &[anyhow::Error] {
    e.downcast_ref::<Several>()
        .map_or(std::slice::from_ref(e), |all| &all.0)
}

/// The words of an error. `app.shr: app.shr:8:16` would say the same thing twice.
fn said(e: &anyhow::Error) -> String {
    let said = format!("{e:#}");
    let place = e.downcast_ref::<shrapnel::language::Location>();
    let file = place.and_then(|place| said.strip_prefix(place.file.as_deref()?));
    match (place, file.and_then(|rest| rest.strip_prefix(": "))) {
        (Some(place), Some(rest)) if rest.starts_with(&place.to_string()) => rest.into(),
        _ => said,
    }
}

/// The first mistake, and then all of them if there are more.
fn diagnostic(e: &anyhow::Error) -> Value {
    let all = mistakes(e);
    let mut first = one(&all[0]);
    if all.len() > 1 {
        first["errors"] = all.iter().map(one).collect();
    }
    first
}

fn one(e: &anyhow::Error) -> Value {
    let mut error = json!({"error":said(e)});
    let mut code_override: Option<&'static str> = None;
    if let Some(invalid) = e.downcast_ref::<shrapnel::play::FieldError>() {
        error["field"] = json!(invalid.field);
        code_override = Some("field_error");
    }
    if let Some(location) = e.downcast_ref::<shrapnel::language::Location>() {
        error["location"] = json!(location);
    }
    if let Some(failure) = e.downcast_ref::<shrapnel::runtime::Failure>() {
        error["failure"] = json!(failure.0);
        code_override = Some("workflow_failure");
    }
    let text = error["error"].as_str().unwrap_or_default().to_owned();
    let (classified, suggestion) = shrapnel::language::codes::classify(&text);
    error["code"] = json!(code_override.unwrap_or(classified));
    if let Some(suggestion) = suggestion {
        error["suggestion"] = json!(suggestion);
    }
    let said = error["error"].as_str().unwrap_or_default();
    if let Some(more) = docs::more(said) {
        error["error"] = json!(said.to_owned() + &more);
    }
    error
}

fn main() -> std::process::ExitCode {
    if let Some(app) = desktop::packaged() {
        return match app.and_then(desktop::run) {
            Ok(code) => code,
            Err(error) => {
                eprintln!("{error:#}");
                std::process::ExitCode::FAILURE
            }
        };
    }
    let frag = Cli::command();
    let help = help::template(&frag);
    let given = frag.help_template(help).get_matches();
    let mut cli = Cli::from_arg_matches(&given).unwrap_or_else(|error| error.exit());
    terminal::configure(cli.emoji, cli.no_emoji);
    if let Command::Run(options) = cli.command {
        return match command::start(options, cli.app, cli.db, cli.allow) {
            Ok(code) => code,
            Err(error) => {
                eprintln!("{error:#}");
                std::process::ExitCode::FAILURE
            }
        };
    }
    cli.app = cli.app.map(reading::inside);
    let comparing = matches!(cli.command, Command::Compare { .. });
    let output = terminal::Output::for_command(&cli.command);
    let result = if matches!(
        cli.command,
        Command::Boom { .. }
            | Command::Test { flak: true, .. }
            | Command::Demo(_)
            | Command::Docs(_)
            | Command::Search(_)
            | Command::Version { .. }
            | Command::Doctor { .. }
    ) {
        if cli.app.is_some() || cli.db.is_some() || cli.allow.is_some() {
            Err(anyhow::anyhow!(
                "Omit --app, --db and --allow for this command."
            ))
        } else {
            match cli.command {
                Command::Boom { json } => flak::boom(json),
                Command::Test { json, .. } => flak::run(json),
                Command::Demo(options) => demo::run(options),
                Command::Docs(options) => docs::run(&options, &Cli::command()),
                Command::Search(options) => search::run(options),
                Command::Version { json } => distribution::version(json),
                Command::Doctor { json } => distribution::doctor(json),
                _ => unreachable!(),
            }
        }
    } else if let Command::Test {
        paths,
        json,
        affected,
        list,
        explain,
        failed,
        slowest,
        flak: false,
    } = cli.command
    {
        tester::run(
            paths,
            cli.app,
            cli.db,
            cli.allow,
            tester::Options {
                as_json: json,
                affected,
                list,
                explain,
                failed_only: failed,
                slowest,
            },
        )
    } else if let Command::Blast { table, paths, json } = cli.command {
        query::blast(table, paths, json, cli.app, cli.db, cli.allow)
    } else if let Command::Query(options) = cli.command {
        query::run(options, cli.app, cli.db, cli.allow)
    } else if let Command::Look(options) = cli.command {
        look::run(options, cli.app, cli.db, cli.allow)
    } else if let Command::Upgrade(options) = cli.command {
        change::upgrade(
            options,
            cli.app.or_else(project::local_app),
            cli.db,
            cli.allow,
        )
    } else if let Command::Revert(options) = cli.command {
        change::revert(options, cli.app, cli.db, cli.allow)
    } else if let Command::Versions(options) = cli.command {
        change::versions(options, cli.app, cli.db, cli.allow)
    } else if let Command::Rollout(options) = cli.command {
        change::rollout(
            options,
            cli.app.or_else(project::local_app),
            cli.db,
            cli.allow,
        )
    } else if let Command::Customize(options) = cli.command {
        change::customize(
            options,
            cli.app.or_else(project::local_app),
            cli.db,
            cli.allow,
        )
    } else if let Command::Hunt(options) = cli.command {
        change::hunt(options, cli.app, cli.db, cli.allow)
    } else if let Command::Reproduce(options) = cli.command {
        report::reproduce(
            options,
            cli.app.or_else(project::local_app),
            cli.db,
            cli.allow,
        )
    } else if let Command::State { .. } | Command::History { .. } = &cli.command
        && let Some(shown) = reading::run(&cli.command, cli.app.as_deref(), cli.db.is_some())
    {
        shown
    } else if let Command::Trial(options) = cli.command {
        trial::run(
            options,
            cli.app.or_else(project::local_app),
            cli.db,
            cli.allow,
        )
    } else {
        run(cli).and_then(|value| {
            output.print(&value)?;
            Ok(!comparing || value["matches"] == true)
        })
    };
    match result {
        Ok(true) => std::process::ExitCode::SUCCESS,
        Ok(false) => std::process::ExitCode::FAILURE,
        Err(e) => {
            if output.is_summary() {
                let all = mistakes(&e);
                eprint!("{}", terminal::mark("💣"));
                all.iter().for_each(|error| eprintln!("{}", said(error)));
                if all.len() > 1 {
                    eprintln!("{} mistakes.", all.len());
                }
            } else {
                eprintln!("{}", diagnostic(&e));
            }
            std::process::ExitCode::FAILURE
        }
    }
}
