//! Change the program of saved sessions. Every command previews first, prints
//! what past decisions would do differently, and needs a code to go ahead.
use crate::{desktop, live, project, reading, terminal};
use anyhow::{Context, Result, ensure};
use clap::Args;
use serde_json::{Value, json};
use shrapnel::{
    language::{Bundle, Names, compile, read_seed, starter},
    room::{
        Image,
        hunt::{Limits, Start},
        storage::Database,
        upgrade::{Fill, Fills, Plan},
    },
    runtime::{decimal, written},
};
use std::{
    fs,
    io::IsTerminal,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Args)]
pub struct Rows {
    /// Give existing rows a value for a new column, such as loans.due=2026-01-31 or loans.due=none.
    /// Text needs its quotes. Use TABLE.COLUMN=@OTHER_COLUMN to copy a column
    #[arg(long, value_name = "TABLE.COLUMN=VALUE")]
    fill: Vec<String>,
    /// Leave a table or column behind. Earlier checkpoints still show it
    #[arg(long, value_name = "TABLE[.COLUMN]")]
    drop: Vec<String>,
}

#[derive(Args)]
pub struct Show {
    /// Print the full report as JSON
    #[arg(long, conflicts_with = "text")]
    pub json: bool,
    /// Print the report for a person, even when output is redirected
    #[arg(long)]
    pub text: bool,
}

#[derive(Args)]
pub struct Upgrade {
    /// The shared session .sqlite, or an app's data folder. Stop its host first
    session: Option<PathBuf>,
    #[command(flatten)]
    rows: Rows,
    /// The packaged release before this one. It knows what older rows need
    #[arg(long, value_name = "APP")]
    after: Option<PathBuf>,
    /// Give up this customer's version and return to the standard app
    #[arg(long, value_name = "CUSTOMER")]
    leave: Option<String>,
    /// Make the switch right away if every past decision stays as it was, and
    /// otherwise show the report
    #[arg(long, conflicts_with = "approve")]
    if_safe: bool,
    /// Name recorded with the upgrade
    #[arg(long, default_value = "Operator")]
    by: String,
    /// Make the switch, using the code printed by the preview
    #[arg(long, value_name = "CODE")]
    approve: Option<String>,
    #[command(flatten)]
    show: Show,
}

#[derive(Args)]
pub struct Revert {
    /// The shared session .sqlite, or an app's data folder. Stop its host first
    session: Option<PathBuf>,
    /// A version from `frag versions`. Defaults to the one before this
    #[arg(long, value_name = "VERSION")]
    to: Option<usize>,
    #[command(flatten)]
    rows: Rows,
    /// Name recorded with the change
    #[arg(long, default_value = "Operator")]
    by: String,
    /// Make the switch, using the code printed by the preview
    #[arg(long, value_name = "CODE")]
    approve: Option<String>,
    #[command(flatten)]
    show: Show,
}

#[derive(Args)]
pub struct Versions {
    /// A shared session .sqlite, or an app's data folder
    session: Option<PathBuf>,
    /// Print the source of one version
    #[arg(long, value_name = "VERSION")]
    source: Option<usize>,
    #[command(flatten)]
    show: Show,
}

#[derive(Args)]
pub struct Rollout {
    /// Session files, or folders that contain them. Stop their hosts first
    #[arg(required = true)]
    sessions: Vec<PathBuf>,
    #[command(flatten)]
    rows: Rows,
    /// Also move a held session whose report you have read. Use its file name
    #[arg(long, value_name = "SESSION", value_delimiter = ',')]
    accept: Vec<String>,
    /// Also move sessions held only because they never tried the new code
    #[arg(long)]
    accept_untried: bool,
    /// Name recorded with each upgrade
    #[arg(long, default_value = "Operator")]
    by: String,
    /// Move the sessions, using the code printed by the preview
    #[arg(long, value_name = "CODE")]
    approve: Option<String>,
    #[command(flatten)]
    show: Show,
}

#[derive(Args)]
pub struct Customize {
    /// The customer's name, such as Northwind
    name: String,
    /// Defaults to the lowercase name beside the app
    #[arg(long)]
    out: Option<PathBuf>,
}

#[derive(Args)]
pub struct Hunt {
    /// What to look for mistakes in: a .shr program, or a session .sqlite or an app's data folder
    /// to start from its rows. With --app, the older version to compare that one with
    from: Option<PathBuf>,
    #[command(flatten)]
    rows: Rows,
    /// The packaged release before this one. It knows what older rows need
    #[arg(long, value_name = "APP")]
    after: Option<PathBuf>,
    /// Decisions to try before giving up
    #[arg(long, default_value_t = 40_000, value_name = "COUNT")]
    tries: usize,
    /// Give up after this long
    #[arg(long, default_value_t = 30, value_name = "COUNT")]
    seconds: u64,
    /// Longest path of decisions to follow
    #[arg(long, default_value_t = 6, value_name = "COUNT")]
    steps: usize,
    #[command(flatten)]
    show: Show,
}

pub fn plan(rows: Rows, leave: Option<String>, grants_chosen: bool) -> Result<Plan> {
    let mut fills = Fills::new();
    for item in rows.fill {
        let (column, value) = item
            .split_once('=')
            .context("Use --fill TABLE.COLUMN=VALUE or --fill TABLE.COLUMN=@OTHER_COLUMN")?;
        let value = Fill::read(value).with_context(|| format!("--fill {column}"))?;
        ensure!(
            fills.insert(column.into(), value).is_none(),
            "{column} is filled twice"
        );
    }
    Ok(Plan {
        fills,
        drops: rows.drop.into_iter().collect(),
        leave,
        grants_chosen,
        returns: None,
        earlier: vec![],
    })
}

fn source(app: Option<PathBuf>, usage: &str) -> Result<PathBuf> {
    let app = app
        .filter(|path| path.extension().is_none_or(|ext| ext != "sqlite"))
        .with_context(|| format!("Use {usage}"))?;
    reading::found(&app)?;
    Ok(app)
}

pub fn upgrade(
    options: Upgrade,
    app: Option<PathBuf>,
    db: Option<PathBuf>,
    allow: Option<Vec<String>>,
) -> Result<bool> {
    ensure!(db.is_none(), "Name the session after `upgrade`. Omit --db.");
    const USAGE: &str = "--app NEW.shr upgrade SESSION.sqlite";
    // Either of the two can stand in --app. Only one is a program.
    let named = options.session.as_ref().map(|path| path.extension());
    let (app, session) = match app.clone().map(reading::inside) {
        Some(file) if file.extension().is_some_and(|ext| ext == "sqlite") => {
            ensure!(
                named != Some(Some("sqlite".as_ref())),
                "Use {USAGE}. Both of these are sessions."
            );
            (options.session.or_else(project::local_app), Some(file))
        }
        _ => (app, options.session),
    };
    let app = source(app, USAGE)?;
    let session = reading::session(None, session, "--app NEW.shr upgrade")?;
    let listed = allow.is_some();
    let mut image = live::image(&app, allow)?;
    // The session holds this customer's file. Put it on the new base app.
    let old = Database::read_image(&session)?;
    if image.tenant.is_none() && old.tenant.is_some() && options.leave.is_none() {
        let own = tailored(&old, &Bundle::read(&app)?, &image.seed)?;
        let grants = if listed { image.grants } else { own.grants };
        image = Image { grants, ..own };
    }
    let plan = Plan {
        earlier: desktop::releases(options.after.as_deref())?,
        ..plan(options.rows, options.leave, listed)?
    };
    if options.if_safe {
        let (report, why) = go_ahead(&session, image, plan, &options.by)?;
        let Some(report) = report else {
            let file = session.display();
            if terminal::readable(options.show.json, options.show.text) {
                println!("{file} already runs this program.");
            } else {
                terminal::Output::Json.print(&json!({"file":session,"applied":false}))?;
            }
            return Ok(true);
        };
        finish(&report, &options.show)?;
        if !why.is_empty() {
            eprintln!("Look at this first: {}.", why.join(", "));
        }
        return Ok(why.is_empty());
    }
    let report = Database::upgrade(
        &session,
        image,
        plan,
        &options.by,
        options.approve.as_deref(),
    )?;
    finish(&report, &options.show)
}

/// Move a session if nobody has to decide anything first, and otherwise say
/// what they have to look at. No report means that it runs this already.
fn go_ahead(
    session: &Path,
    image: Image,
    plan: Plan,
    by: &str,
) -> Result<(Option<Value>, Vec<String>)> {
    let old = Database::read_image(session)?;
    // The first rows are only for whoever begins.
    let known = (&old.source, &old.grants, &old.tenant);
    if known == (&image.source, &image.grants, &image.tenant)
        || old.tenant == image.tenant && old.compile()?.fingerprint == image.compile()?.fingerprint
    {
        return Ok((None, vec![]));
    }
    let report = Database::upgrade(session, image.clone(), plan.clone(), by, None)?;
    let why = dangers(&report);
    if !why.is_empty() {
        return Ok((Some(report), why));
    }
    let report = Database::upgrade(session, image, plan, by, report["approve"].as_str())?;
    Ok((Some(report), vec![]))
}

/// The same for a host that is about to open the session.
pub fn catch_up(session: &Path, image: Image, app: &Path) -> Result<()> {
    let (report, why) = go_ahead(session, image, Plan::default(), "Operator")?;
    let at = session.display();
    ensure!(
        why.is_empty(),
        "{at} stays on the version it has, because {}. Look at it with `frag --app {} upgrade {at}`, which prints the code to go ahead.",
        why.join(" and "),
        app.display()
    );
    if let Some(report) = report {
        eprintln!(
            "{at} moved to version {}. Its rows and history are kept, and `frag revert {at}` goes back.",
            report["version"]
        );
    }
    Ok(())
}

pub fn revert(
    options: Revert,
    app: Option<PathBuf>,
    db: Option<PathBuf>,
    allow: Option<Vec<String>>,
) -> Result<bool> {
    ensure!(
        db.is_none() && allow.is_none(),
        "Use `frag revert SESSION.sqlite`. The session holds its earlier programs."
    );
    let session = reading::session(app, options.session, "revert")?;
    let mut versions = Database::versions(&session)?;
    let last = versions.len();
    ensure!(
        last > 1,
        "This session has only run one program. There is nothing to return to."
    );
    let to = options.to.unwrap_or(last - 1);
    ensure!(
        (1..last).contains(&to),
        "Choose a version from 1 to {}. Version {last} is running now.",
        last - 1
    );
    let leave = versions[last - 1].tenant.take().map(|tenant| tenant.name);
    let image = versions.swap_remove(to - 1);
    let plan = Plan {
        returns: Some(to),
        ..plan(options.rows, leave, true)?
    };
    let report = Database::upgrade(
        &session,
        image,
        plan,
        &options.by,
        options.approve.as_deref(),
    )?;
    finish(&report, &options.show)
}

pub fn versions(
    options: Versions,
    app: Option<PathBuf>,
    db: Option<PathBuf>,
    allow: Option<Vec<String>>,
) -> Result<bool> {
    ensure!(
        db.is_none() && allow.is_none(),
        "Use `frag versions SESSION.sqlite`."
    );
    let session = reading::session(app, options.session, "versions")?;
    let images = Database::versions(&session)?;
    if let Some(number) = options.source {
        let image = number
            .checked_sub(1)
            .and_then(|index| images.get(index))
            .with_context(|| format!("Choose a version from 1 to {}", images.len()))?;
        let text = image
            .tenant
            .as_ref()
            .map_or(&image.source, |tenant| &tenant.source);
        print!("{text}");
        return Ok(true);
    }
    let mut list = vec![];
    for (index, image) in images.iter().enumerate() {
        let app = image.compile()?;
        let mut item = json!({"version":index + 1,"fingerprint":app.fingerprint,
            "current":index + 1 == images.len()});
        if let Some(tenant) = &image.tenant {
            item["tenant"] = tenant.summary();
        }
        list.push(item);
    }
    if !terminal::readable(options.show.json, options.show.text) {
        terminal::Output::Json.print(&json!({"file":session,"versions":list}))?;
        return Ok(true);
    }
    for item in &list {
        let who = item["tenant"]["name"]
            .as_str()
            .map_or_else(|| "standard app".into(), |name| format!("{name}'s version"));
        let now = if item["current"] == true {
            "  (running now)"
        } else {
            ""
        };
        println!(
            "  {:>2}  {}  {who}{now}",
            item["version"],
            &item["fingerprint"].as_str().unwrap_or_default()[..8]
        );
    }
    Ok(true)
}

pub fn customize(
    options: Customize,
    app: Option<PathBuf>,
    db: Option<PathBuf>,
    allow: Option<Vec<String>>,
) -> Result<bool> {
    ensure!(db.is_none() && allow.is_none(), "Omit --db and --allow.");
    let app = source(app, "--app BASE.shr customize NAME")?;
    let module = app
        .file_stem()
        .and_then(|stem| stem.to_str())
        .context("Expected a .shr file")?;
    let text = starter(&Bundle::read(&app)?, &options.name, module)?;
    let out = options.out.unwrap_or_else(|| {
        app.with_file_name(format!("{}.shr", options.name.to_ascii_lowercase()))
    });
    let folder = |path: &Path| path.parent().map(|dir| dir.join(".").canonicalize());
    ensure!(
        matches!((folder(&out), folder(&app)), (Some(Ok(a)), Some(Ok(b))) if a == b),
        "Keep a customer's file beside the app it customizes."
    );
    let mut file =
        fs::File::create_new(&out).with_context(|| format!("{} already exists", out.display()))?;
    std::io::Write::write_all(&mut file, text.as_bytes())?;
    println!("{}Created {}", terminal::mark("🧨"), out.display());
    println!(
        "Uncomment what is different, then run `frag test {}`.",
        out.display()
    );
    Ok(true)
}

// Only .sqlite files with a session inside. A folder may hold other things.
fn files(paths: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut found = vec![];
    for path in paths {
        if path.is_dir() {
            for entry in fs::read_dir(path)? {
                let file = entry?.path();
                if file.extension().is_some_and(|ext| ext == "sqlite") {
                    found.push(file);
                }
            }
        } else {
            ensure!(path.is_file(), "Cannot find {}", path.display());
            found.push(path.clone());
        }
    }
    found.sort();
    found.dedup();
    ensure!(!found.is_empty(), "No .sqlite sessions here.");
    Ok(found)
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// The release as this session should run it. A customer keeps their version.
pub fn tailored(old: &Image, base: &Bundle, seed: &str) -> Result<Image> {
    let (source, tenant) = match &old.tenant {
        Some(tenant) => {
            let bundle = tenant
                .onto(base)
                .with_context(|| format!("{}'s version does not fit this release", tenant.name))?;
            (bundle.source().to_owned(), bundle.tenant)
        }
        None => (base.source().to_owned(), None),
    };
    // A capability withheld from this session stays withheld.
    let (before, after) = (compile(&old.source)?, compile(&source)?);
    let known = before.grants();
    let grants: Names = after
        .grants()
        .into_iter()
        .filter(|name| old.grants.contains(name) || !known.contains(name))
        .collect();
    // Starting rows only matter to a new table. An equal program has none, so
    // a session that began with its own rows is already where it should be.
    let settled = old.seed != seed && json!(before) == json!(after);
    let rows = if settled { &old.seed } else { seed };
    Ok(Image {
        source,
        seed: rows.to_owned(),
        grants,
        tenant,
        drill_seed: settled.then(|| seed.to_owned()),
    })
}

fn filled(value: &Value) -> bool {
    match value {
        Value::Array(list) => !list.is_empty(),
        Value::Object(map) => !map.is_empty(),
        Value::Number(number) => number.as_u64() != Some(0),
        _ => false,
    }
}

const UNTRIED: &str = "untried changes";
const NUMBERS: &str = "numbers on the page would change";
const TOGETHER: &str = "the same decisions together would end differently";

/// Past decisions that come out differently only because of an earlier one.
/// Judged alone, each of them looks the same.
fn knock_on(report: &Value) -> Vec<&Value> {
    let alone: Vec<_> = items(report, "differences")
        .iter()
        .chain(items(report, "restored"))
        .map(|item| &item["seq"])
        .collect();
    items(report, "if_it_had_always_run")
        .iter()
        .flat_map(|room| items(room, "decisions"))
        .filter(|item| !alone.contains(&&item["seq"]))
        .collect()
}

/// Whether the session would end somewhere else for a reason that no single
/// decision shows. New columns and numbers are expected to fill up.
fn drifts(report: &Value) -> bool {
    let quiet = ["differences", "restored"]
        .iter()
        .all(|key| !filled(&report[*key]));
    let moved = |room: &Value| {
        let mut changes = items(room, "rows").iter().chain(items(room, "metrics"));
        changes.any(|item| item["is_new"] != true)
    };
    !knock_on(report).is_empty() || quiet && items(report, "if_it_had_always_run").iter().any(moved)
}

/// Why a person should look before this session moves. Nothing means ready.
fn concerns(report: &Value) -> Vec<String> {
    let overtaken = names(&report["tenant"]["overtaken"]);
    [
        ("differences", "decisions would change"),
        ("restored", "outcomes would change back"),
        ("numbers_today", NUMBERS),
        ("untested", UNTRIED),
        ("authority", "who decides would change"),
        ("new_capabilities", "new capabilities"),
        ("dropped", "data left behind"),
        ("drafts_withdrawn", "waiting drafts"),
        ("questions_gone", "questions that nobody can answer"),
    ]
    .into_iter()
    .filter(|(key, _)| filled(&report[*key]))
    .map(|(_, reason)| reason.to_owned())
    .chain(drifts(report).then(|| TOGETHER.to_owned()))
    .chain((!overtaken.is_empty()).then(|| {
        format!(
            "the base changed {}, which this customer replaced",
            overtaken.join(" and ")
        )
    }))
    .collect()
}

/// Why a person should look before one session moves on its own. What somebody
/// tried in vain and can do now is mostly what the new version is for, and so
/// is another number on the page. The report still has both.
fn dangers(report: &Value) -> Vec<String> {
    let mut report = report.clone();
    if let Some(list) = report["differences"].as_array_mut() {
        list.retain(|item| item["kind"] != "refused");
    }
    let mut found = concerns(&report);
    found.retain(|reason| ![NUMBERS, UNTRIED].contains(&reason.as_str()));
    if filled(&report["broken_invariants"]) {
        found.push("a rule that always has to hold would be broken".into());
    }
    found
}

fn names(list: &Value) -> Vec<String> {
    let list = list.as_array().into_iter().flatten();
    list.filter_map(|name| name.as_str().map(clean)).collect()
}

pub fn rollout(
    options: Rollout,
    app: Option<PathBuf>,
    db: Option<PathBuf>,
    allow: Option<Vec<String>>,
) -> Result<bool> {
    ensure!(
        db.is_none() && allow.is_none(),
        "Each session keeps its own grants. Omit --db and --allow."
    );
    let app = source(app, "--app RELEASE.shr rollout SESSIONS...")?;
    let base = Bundle::read(&app).with_context(|| app.display().to_string())?;
    ensure!(
        base.tenant.is_none(),
        "Roll out the base app. Use `upgrade` for one customer's file."
    );
    let release = live::image(&app, None)?.checked()?;
    let seed = read_seed(&app)?;
    let plan = plan(options.rows, None, false)?;
    let files = files(&options.sessions)?;
    // A folder per customer can give every file the same name. Use the path.
    let stems: Vec<_> = files.iter().map(|file| stem(file)).collect();
    let names: Vec<_> = files
        .iter()
        .zip(&stems)
        .map(
            |(file, stem)| match stems.iter().filter(|s| *s == stem).count() {
                1 => stem.clone(),
                _ => file.with_extension("").display().to_string(),
            },
        )
        .collect();
    for name in &options.accept {
        ensure!(names.contains(name), "There is no session called {name}.");
    }
    let mut rows = vec![];
    let mut images = vec![];
    for (file, name) in files.iter().zip(&names) {
        let images_of = Database::read_image(file)
            .and_then(|old| tailored(&old, &base, &seed).map(|image| (old, image)));
        let preview = images_of.and_then(|(old, image)| {
            // A fix inside something the customer replaced changes nothing
            // they run, so an equal program is not the whole answer.
            let missed = old.tenant.as_ref().zip(image.tenant.as_ref());
            let missed = missed.is_some_and(|(was, now)| !was.overtaken(now).is_empty());
            if !missed && old.compile()?.fingerprint == image.checked()?.fingerprint {
                Database::verify(file)?;
                return Ok((image, None));
            }
            let report = Database::upgrade(file, image.clone(), plan.clone(), &options.by, None)?;
            Ok((image, Some(report)))
        });
        let mut row = json!({"session":name,"file":file});
        match preview {
            Err(error) => {
                row["status"] = json!("failed");
                row["reasons"] = json!([format!("{error:#}")]);
                images.push(None);
            }
            Ok((_, None)) => {
                row["status"] = json!("current");
                images.push(None);
            }
            Ok((image, Some(report))) => {
                let reasons = concerns(&report);
                let untried = options.accept_untried && reasons == [UNTRIED];
                let status = if reasons.is_empty() || untried {
                    "ready"
                } else if options.accept.contains(name) {
                    "accepted"
                } else {
                    "held"
                };
                row["status"] = json!(status);
                row["reasons"] = json!(reasons);
                row["report"] = report;
                images.push(Some(image));
            }
        }
        rows.push(row);
    }
    // The code covers each file that would move and the report it moves on.
    // Two customers can have the same history, so the file is part of it.
    let moving = rows
        .iter()
        .zip(&files)
        .filter(|(row, _)| matches!(row["status"].as_str(), Some("ready" | "accepted")))
        .map(|(row, file)| {
            Ok((
                file.canonicalize()?,
                &row["status"],
                &row["report"]["approve"],
            ))
        })
        .collect::<Result<Vec<_>>>()?;
    let code = shrapnel::room::code(&(
        "shrapnel.rollout/1",
        &release.fingerprint,
        &options.by,
        &plan.fills,
        &plan.drops,
        &options.accept,
        options.accept_untried,
        moving,
    ))?;
    let mut moved = 0;
    if let Some(approved) = &options.approve {
        ensure!(
            *approved == code || (approved.len() >= 12 && code.starts_with(approved.as_str())),
            "The release, the options, a session or the day changed since that preview. Preview the rollout again."
        );
        for ((row, image), file) in rows.iter_mut().zip(images).zip(&files) {
            if !matches!(row["status"].as_str(), Some("ready" | "accepted")) {
                continue;
            }
            let Some(image) = image else { continue };
            let step = row["report"]["approve"].as_str().map(str::to_owned);
            match Database::upgrade(file, image, plan.clone(), &options.by, step.as_deref()) {
                Ok(report) => {
                    row["status"] = json!("moved");
                    row["report"] = report;
                    moved += 1;
                }
                // Someone decided something in the meantime. Leave it for the next run.
                Err(error) => {
                    row["status"] = json!("held");
                    row["reasons"] = json!([format!("{error:#}")]);
                }
            }
        }
    }
    let count = |status: &str| rows.iter().filter(|row| row["status"] == status).count();
    let (held, failed) = (count("held"), count("failed"));
    let mut report = json!({"release":app,"fingerprint":release.fingerprint,
        "sessions":rows,"moved":moved,"held":held,"failed":failed});
    if options.approve.is_none() {
        report["approve"] = json!(code);
    }
    if terminal::readable(options.show.json, options.show.text) {
        print_rollout(&report);
    } else {
        terminal::Output::Json.print(&report)?;
    }
    Ok(held + failed == 0)
}

fn same_file(one: &Path, other: Option<&Path>) -> bool {
    other.is_some_and(|other| one.canonicalize().ok() == other.canonicalize().ok())
}

const FURTHER: &str = "There was no more to try from these rows. To begin with more of them, keep what a drill did, as in `frag look app.shr --after \"DRILL\" --keep rows.sqlite`, and then `frag hunt rows.sqlite`.";

pub fn hunt(
    options: Hunt,
    app: Option<PathBuf>,
    db: Option<PathBuf>,
    allow: Option<Vec<String>>,
) -> Result<bool> {
    ensure!(
        db.is_none(),
        "Name the older version after `hunt`. Omit --db."
    );
    ensure!(
        options.tries > 0 && options.steps > 0 && options.seconds > 0,
        "Use --tries, --steps and --seconds of at least 1."
    );
    // One program by itself is the app to look at, like for `check` and `test`.
    let local = project::local_app().filter(|local| !same_file(local, options.from.as_deref()));
    let (app, older) = match app.or(local) {
        Some(app) => (Some(app), options.from),
        None => (options.from, None),
    };
    // Without an older version, a session can also be the app to look at.
    let app = match &older {
        Some(_) => source(app, "--app NEW.shr hunt OLD.shr")?,
        None => app.context("Name the program, as in `frag hunt app.shr`.")?,
    };
    let app = reading::inside(app);
    reading::found(&app)?;
    let older = older.map(reading::inside);
    let from = older.as_ref().unwrap_or(&app);
    let session = from.extension().is_some_and(|s| s == "sqlite");
    let mut image = live::image(&app, allow)?;
    let old = match &older {
        Some(from) => live::image(from, None)?,
        None => image.clone(),
    };
    // A customer keeps their version when the base app moves underneath it.
    if image.tenant.is_none() && old.tenant.is_some() {
        image = tailored(&old, &Bundle::read(&app)?, &image.seed)?;
        let name = image.tenant.as_ref().map_or("", |tenant| &tenant.name);
        let theirs = if session {
            PathBuf::from("THEIRS.shr")
        } else {
            from.clone()
        };
        ensure!(
            old.grants != image.grants
                || json!(compile(&old.source)?) != json!(compile(&image.source)?),
            "{name}'s version is the same on both. To see how it differs from the standard app, start with their file: frag --app {} hunt {}",
            theirs.display(),
            app.display()
        );
    }
    let start = if session {
        Start::Session(from)
    } else {
        Start::Seed(&old)
    };
    let quiet = |_| {};
    let limits = Limits {
        tries: options.tries,
        steps: options.steps,
        time: Duration::from_secs(options.seconds),
        tell: if std::io::stderr().is_terminal() {
            |tried| eprint!("\rTried {tried} decisions …")
        } else {
            quiet
        },
    };
    let plan = Plan {
        earlier: desktop::releases(options.after.as_deref())?,
        ..plan(options.rows, None, false)?
    };
    let found = Database::hunt(&start, &image, &plan, limits);
    if std::io::stderr().is_terminal() {
        eprint!("\r\x1b[K");
    }
    let mut report = found?;
    report["files"] = json!({"old":older,"new":app});
    if let Some(tenant) = &image.tenant {
        report["tenant"] = json!(tenant.name);
    }
    // Each path ended early, so most of the app was never there to try.
    let short = report["longest_path"].as_u64() < Some(options.steps as u64);
    let alone = report["alone"] == true && items(&report, "mistakes").is_empty();
    if alone && short && report["start"] == "seed" && report["ran_out"] == false {
        report["tip"] = json!(FURTHER);
    }
    if terminal::readable(options.show.json, options.show.text) {
        print_hunt(&report);
    } else {
        terminal::Output::Json.print(&report)?;
    }
    let tried = report["tried"].as_u64().unwrap_or(0) > 0;
    // Also one on a row that it supposed. The old version has none there.
    let fails = report["case"]["new"]["result"] == "fails";
    let clear = items(&report, "mistakes").is_empty() && !fails;
    Ok(clear && (tried || report["alone"] != true))
}

fn finish(report: &Value, show: &Show) -> Result<bool> {
    if terminal::readable(show.json, show.text) {
        print_upgrade(report);
    } else {
        terminal::Output::Json.print(report)?;
    }
    Ok(true)
}

fn items<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().map_or(&[], Vec::as_slice)
}

// A session can hold text from an agent. Never let it move the cursor.
pub fn clean(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// A value the way somebody would type it: a date, `none` or text in quotes.
pub fn show(value: &Value) -> String {
    let written = written(value);
    match value {
        // This writes a control letter as `\n` or `\u{…}`, so it moves nothing.
        Value::String(text) if written.starts_with('"') => format!("{text:?}"),
        _ => clean(&written),
    }
}

/// The same, but only the beginning of something long.
pub fn brief(value: &Value) -> String {
    let mut text = show(value);
    if let Some((end, _)) = text.char_indices().nth(60) {
        text.replace_range(end.., "…");
    }
    text
}

/// A number in a report. Some are amounts that people read as 12.50.
fn number(item: &Value, value: &Value) -> String {
    let digits = item["decimals"].as_u64().map(|digits| digits as u32);
    match value.as_i64().zip(digits) {
        Some((n, digits)) => decimal(n, digits),
        None => show(value),
    }
}

pub fn call(action: &Value, args: &Value) -> String {
    let args: Vec<_> = args
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, value)| format!("{name}: {}", show(value)))
        .collect();
    format!("{}({})", action.as_str().unwrap_or("?"), args.join(", "))
}

/// A packaged app calls its person You.
pub fn whose(name: &str) -> String {
    match name {
        "You" => "Your".into(),
        _ => format!("{}'s", clean(name)),
    }
}

pub fn who(item: &Value) -> String {
    let call = call(&item["action"], &item["args"]);
    let actor = item["actor"].as_str().unwrap_or("Someone");
    match item["drafted_by"].as_str() {
        Some(author) => format!("{} on {} {call}", clean(actor), whose(author)),
        None => format!("{} {call}", whose(actor)),
    }
}

/// Numbered as the room history shows it. A refused attempt took no step, so
/// it goes by the step before it.
fn step(item: &Value) -> String {
    let at = item["at"].as_u64().unwrap_or(0);
    if item["kind"] == "refused" {
        format!("after {at}")
    } else {
        format!("step {}", at + 1)
    }
}

fn metric(item: &Value) -> String {
    clean(item["metric"].as_str().unwrap_or_default())
}

/// Numbers on the page, with what they were and what they become.
fn numbers(list: &[Value]) -> Vec<String> {
    let line = |item: &Value| {
        let was = number(item, &item["recorded"]);
        if item["gone"] == true {
            return format!("{} {was} is gone", metric(item));
        }
        format!("{} {was} → {}", metric(item), number(item, &item["new"]))
    };
    list.iter().map(line).collect()
}

fn row(item: &Value) -> String {
    let table = item["table"].as_str().unwrap_or_default();
    format!("{table} #{}", item["id"])
}

pub fn cell(item: &Value) -> String {
    let column = item["column"].as_str().unwrap_or_default();
    format!("{} {column}", row(item))
}

/// Changes of one row stand together. Its ID is one of them when the row is
/// only there on one side.
fn by_row(list: &[Value]) -> impl Iterator<Item = (&Value, &[Value])> {
    let same = |a: &Value, b: &Value| (&a["table"], &a["id"]) == (&b["table"], &b["id"]);
    list.chunk_by(same).map(|row| {
        let id = row.iter().find(|item| item["column"] == "id");
        (id.unwrap_or(&Value::Null), row)
    })
}

fn arrow(item: &Value) -> String {
    let (was, now) = (show(&item["recorded"]), show(&item["new"]));
    format!("{} {was} → {now}", cell(item))
}

/// What a new row has in it, without the columns that are empty.
fn contents(row: &[Value], side: &str) -> String {
    let filled = row
        .iter()
        .filter(|item| !item[side].is_null() && item["column"] != "id");
    let parts = filled.map(|item| {
        let column = item["column"].as_str().unwrap_or_default();
        format!("{column} {}", show(&item[side]))
    });
    some(parts.collect(), 4)
}

/// Rows that end up different. `new` is the word for a row that was not there,
/// and `change` says it for one value.
pub fn rows(list: &[Value], new: &str, change: impl Fn(&Value) -> String) -> Vec<String> {
    let mut lines = vec![];
    for (id, changes) in by_row(list) {
        if id.is_null() {
            lines.extend(changes.iter().map(&change));
        } else if id["new"].is_null() {
            lines.push(format!("{} is gone", row(id)));
        } else {
            lines.push(format!("{} {new} {}", row(id), contents(changes, "new")));
        }
    }
    lines
}

/// Rows that two versions leave behind. One that only the new version has is
/// new there, or it was deleted before.
fn left(list: &[Value]) -> Vec<String> {
    rows(list, "is there, with", arrow)
}

fn effects(list: &Value) -> Vec<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .map(|effect| call(&effect["effect"], &effect["args"]))
        .collect()
}

pub fn some(mut list: Vec<String>, most: usize) -> String {
    let more = list.len().saturating_sub(most);
    list.truncate(most);
    let mut text = list.join(", ");
    if more > 0 {
        text.push_str(&format!(" and {more} more"));
    }
    text
}

/// The fields that an action takes now and did not take then, or the other way
/// around. Nobody can say how such a decision would have turned out.
fn other_fields(item: &Value) -> Option<&str> {
    let fields = item["blocked"].as_str()?;
    fields.strip_prefix("This takes other fields now: ")
}

/// Where the same decisions would have led one room.
fn print_ending(end: &Value) {
    let mut parts = numbers(items(end, "metrics"));
    parts.extend(left(items(end, "rows")));
    let refused = end["refused"].as_u64().unwrap_or(0);
    if refused > 0 {
        parts.push(format!("{refused} {} refused", plural(refused, "decision")));
    }
    let waiting = end["waiting"].as_u64().unwrap_or(0);
    if waiting > 0 {
        parts.push(format!(
            "{waiting} {} never approved",
            plural(waiting, "decision")
        ));
    }
    let who = end["seen_by"]
        .as_str()
        .filter(|_| !items(end, "metrics").is_empty());
    let who = who.map(|who| format!(", for {}", clean(who)));
    println!(
        "  {}{}: {}",
        end["room"].as_str().unwrap_or_default(),
        who.unwrap_or_default(),
        some(parts, 8)
    );
}

/// Once for each action, and not for every time that somebody did it.
fn print_other_fields(list: &[&Value]) {
    let mut actions: Vec<(&Value, &str, Vec<&Value>)> = vec![];
    for &item in list {
        let Some(fields) = other_fields(item) else {
            continue;
        };
        let action = &item["action"];
        match actions
            .iter_mut()
            .find(|known| (known.0, known.1) == (action, fields))
        {
            Some((.., items)) => items.push(item),
            None => actions.push((action, fields, vec![item])),
        }
    }
    if actions.is_empty() {
        return;
    }
    println!("\nNot compared, because the action takes other fields now");
    for (action, fields, items) in actions {
        let count = items.len() as u64;
        println!(
            "  {}: {} · {count} {}, such as {}",
            clean(action.as_str().unwrap_or_default()),
            clean(fields.trim_end_matches('.')),
            plural(count, "decision"),
            step(items[0])
        );
    }
}

/// One past decision and how it would turn out now.
pub fn outcome(item: &Value) -> String {
    if let Some(fields) = other_fields(item) {
        return format!("takes other fields now: {}", clean(fields));
    }
    if let Some(reason) = item["blocked"].as_str() {
        return format!("would be refused: {}", clean(reason));
    }
    if item["allowed"] == true {
        let reason = clean(item["reason"].as_str().unwrap_or_default());
        return if item["waits"] == true {
            format!("was refused ({reason}) and would wait for a second person")
        } else {
            format!("was refused ({reason}) and would go through")
        };
    }
    match item["waits"].as_bool() {
        Some(true) => return "would wait for a second person".into(),
        Some(false) => return "would go through without a second person".into(),
        None => {}
    }
    let mut parts = numbers(items(item, "metrics"));
    if parts.is_empty() {
        parts = left(items(item, "rows"));
    }
    if let Some(gives) = item["gives"].as_object() {
        let (now, was) = (brief(&gives["new"]), brief(&gives["recorded"]));
        parts.insert(0, format!("gives {now} instead of {was}"));
    }
    let was = effects(&item["effects"]["recorded"]);
    let now = effects(&item["effects"]["new"]);
    if was != now {
        parts.push(match (was.is_empty(), now.is_empty()) {
            (_, true) => format!("no longer sends {}", some(was, 2)),
            (true, _) => format!("now sends {}", some(now, 2)),
            _ => format!("sends {} instead of {}", some(now, 2), some(was, 2)),
        });
    }
    some(parts, 4)
}

fn decisions(title: &str, list: &[Value], limit: usize) {
    if list.is_empty() {
        return;
    }
    println!("\n{title}");
    for item in list.iter().take(limit) {
        let room = match item["room"].as_str() {
            Some("main") | None => String::new(),
            Some(name) => format!("{name} "),
        };
        println!("  {room}{:<9} {}", step(item), who(item));
        println!("           {}", outcome(item));
    }
    if list.len() > limit {
        println!("  … and {} more. Use --json for all.", list.len() - limit);
    }
}

/// Numbers on one room's page that change as soon as it moves.
fn moves(room: &Value) -> String {
    let place = match room["room"].as_str() {
        Some("main") | None => String::new(),
        Some(name) => format!("{name}: "),
    };
    let place = match room["seen_by"].as_str() {
        Some(who) => format!("{place}for {}, ", clean(who)),
        None => place,
    };
    let parts = numbers(items(room, "metrics"));
    format!("{place}{}", some(parts, 6))
}

pub fn gaps(list: &[Value]) {
    for item in list {
        println!(
            "  {}, {}line {}: {}",
            item["in"].as_str().unwrap_or_default(),
            item["file"]
                .as_str()
                .map(|file| format!("{} ", clean(file)))
                .unwrap_or_default(),
            item["line"],
            clean(item["code"].as_str().unwrap_or_default())
        );
        let seen = item["seen"].as_str().unwrap_or_default();
        match item["calls"].as_u64() {
            Some(1) => println!("           {seen} (1 call)"),
            Some(calls) => println!("           {seen} ({calls} calls)"),
            None => println!("           {seen}"),
        }
    }
}

fn decides(change: &Value) -> String {
    let name = change["name"].as_str().unwrap_or_default();
    let list = |value: &Value| {
        let names = value.as_array().into_iter().flatten();
        let names = names.filter_map(Value::as_str).map(|name| match name {
            "web" => "people",
            "agent" => "agents",
            "cli" => "a terminal",
            "http" => "requests",
            other => other,
        });
        let names: Vec<_> = names.collect();
        match names.is_empty() {
            true => "nobody".into(),
            false => names.join(" and "),
        }
    };
    match (change["change"].as_str(), change["now"].as_bool()) {
        (Some("offered"), _) => format!("{name} is gone"),
        (Some("review"), Some(true)) => format!("{name} now needs a second person"),
        (Some("review"), _) => format!("{name} no longer needs a second person"),
        (Some("open_to"), _) => format!(
            "{name} was open to {}, now to {}",
            list(&change["was"]),
            list(&change["now"])
        ),
        _ => format!(
            "{name} was answered by {}, now by {}",
            show(&change["was"]),
            show(&change["now"])
        ),
    }
}

fn print_upgrade(report: &Value) {
    let file = report["file"].as_str().unwrap_or_default();
    let version = report["version"].as_u64().unwrap_or(2);
    let applied = report["applied"] == true;
    let target = match (
        report["returns_to"].as_u64(),
        report["tenant"]["name"].as_str(),
    ) {
        (Some(to), _) => format!("back to version {to}"),
        (None, Some(name)) => format!("to {name}'s version"),
        _ if !report["leaves"].is_null() => "to the standard app".into(),
        _ => format!("to version {version}"),
    };
    println!(
        "{}{} · {file} · {target}",
        terminal::mark(if applied { "🧨" } else { "🔎" }),
        report["workspace"].as_str().unwrap_or_default()
    );
    let decisions_made = report["decisions_checked"].as_u64().unwrap_or(0);
    let refusals = report["refusals_checked"].as_u64().unwrap_or(0);
    println!(
        "Replayed {decisions_made} {} and {refusals} refused {}.",
        plural(decisions_made, "decision"),
        plural(refusals, "attempt")
    );
    if let Some(name) = report["leaves"]["name"].as_str() {
        println!(
            "Leaves {name}'s version, which replaced {}.",
            some(
                items(&report["leaves"], "replaces")
                    .iter()
                    .filter_map(|name| name.as_str().map(str::to_owned))
                    .collect(),
                6
            )
        );
    }
    let differences = items(report, "differences");
    let restored = items(report, "restored");
    let asks = |item: &&Value| other_fields(item).is_some();
    let compared =
        |list: &[Value]| -> Vec<_> { list.iter().filter(|item| !asks(item)).cloned().collect() };
    let other: Vec<_> = differences.iter().chain(restored).filter(asks).collect();
    decisions("Would turn out differently", &compared(differences), 20);
    decisions(
        "Would go back to what was first recorded",
        &compared(restored),
        20,
    );
    print_other_fields(&other);
    let today = items(report, "numbers_today");
    if !today.is_empty() {
        println!("\nChanges on the page as soon as it moves");
        for room in today {
            println!("  {}", moves(room));
        }
    }
    let endings = items(report, "if_it_had_always_run");
    if !endings.is_empty() {
        let mut later = knock_on(report);
        if other.is_empty() {
            println!("\nThe same decisions from the start, on the new program");
            for end in endings {
                print_ending(end);
            }
        } else {
            // What those decisions did is missing at the end, so the rows and
            // numbers there would only look lost.
            let known = later.len();
            later.retain(|item| item["blocked"] != "This action is no longer offered.");
            if !later.is_empty() {
                let count = (other.len() + known - later.len()) as u64;
                println!(
                    "\nThe same decisions from the start, without {count} {} that can't be compared",
                    plural(count, "decision")
                );
            }
        }
        for item in later.iter().take(10) {
            println!("  {:<9} {}", step(item), who(item));
            println!("           {}", outcome(item));
        }
        if later.len() > 10 {
            println!("  … and {} more. Use --json for all.", later.len() - 10);
        }
    }
    let writes = report["new_writes"].as_object();
    if let Some(writes) = writes.filter(|writes| !writes.is_empty()) {
        println!("\nNew, with nothing in the past to compare");
        for (name, count) in writes {
            let count = count.as_u64().unwrap_or(0);
            println!("  {name} written by {count} {}", plural(count, "decision"));
        }
    }
    let mut rows = vec![];
    for (column, fill) in report["filled"].as_object().into_iter().flatten() {
        let partly = items(report, "filled_where_none").contains(&json!(column));
        rows.push(match fill["copy"].as_str() {
            Some(from) if partly => {
                format!("{column} gets a copy of {} where it was none", clean(from))
            }
            None if partly => format!(
                "{column} becomes {} where it was none",
                show(&fill["value"])
            ),
            Some(from) => format!("{column} starts as a copy of {}", clean(from)),
            None => format!("{column} starts as {} in every row", show(&fill["value"])),
        });
    }
    for (table, count) in report["new_tables"].as_object().into_iter().flatten() {
        let count = count.as_u64().unwrap_or(0);
        rows.push(format!(
            "{table} is new and starts with {count} {} from the app",
            plural(count, "row")
        ));
    }
    if !rows.is_empty() {
        println!("\nRows");
        rows.iter().for_each(|line| println!("  {line}"));
    }
    let untested = items(report, "untested");
    if !untested.is_empty() {
        println!("\nChanged, but this history never tried it");
        gaps(untested);
        if !applied {
            println!("  To look for a case, use `hunt {file}` with the same --app.");
        }
    }
    let overtaken = names(&report["tenant"]["overtaken"]);
    if !overtaken.is_empty() {
        println!(
            "\nThe base app changed something this customer replaced, so they keep the old one"
        );
        overtaken.iter().for_each(|name| println!("  {name}"));
    }
    let removed = items(report, "removed_rules");
    if !removed.is_empty() {
        println!("\nRules that are gone");
        for rule in removed {
            println!(
                "  {}: {}",
                rule["in"].as_str().unwrap_or_default(),
                clean(rule["code"].as_str().unwrap_or_default())
            );
            let refused = rule["refused"].as_u64().unwrap_or(0);
            println!(
                "           refused {refused} {} here",
                plural(refused, "attempt")
            );
        }
    }
    let authority = items(report, "authority");
    if !authority.is_empty() {
        println!("\nWho decides");
        for change in authority {
            println!("  {}", decides(change));
        }
    }
    if filled(&report["new_capabilities"]) {
        println!("\nNew capabilities: {}", report["new_capabilities"]);
    }
    for (name, rooms) in report["dropped"].as_object().into_iter().flatten() {
        let rows: u64 = rooms["main"].as_u64().unwrap_or(0);
        println!(
            "\nLeaves {name} behind ({rows} {}). Earlier checkpoints still show it.",
            plural(rows, "row")
        );
    }
    let drafts = report["drafts_withdrawn"].as_u64().unwrap_or(0);
    if drafts > 0 {
        println!(
            "\nWithdraws {drafts} waiting {}. Nobody reviewed it on the new program.",
            plural(drafts, "draft")
        );
    }
    for (name, rows) in report["questions_gone"].as_object().into_iter().flatten() {
        let rows = rows.as_u64().unwrap_or(0);
        println!(
            "\nTakes back {rows} {} for {name}. The fuse behind it can't go on in the new program.",
            plural(rows, "question")
        );
    }
    if drifts(report) && differences.is_empty() {
        println!(
            "\nOn its own, each past decision would turn out the same. Made one after another, they end differently."
        );
    } else if differences.is_empty() && !filled(&report["restored"]) {
        println!("\nNo past decision would turn out differently.");
    }
    if applied {
        let kept = if filled(&report["dropped"]) {
            "History is kept, and earlier checkpoints still show what was left behind."
        } else {
            "Rows and history are kept."
        };
        println!("\nDone. {kept} Start the host again with --app {file}.");
    } else if let Some(code) = report["approve"].as_str() {
        println!(
            "\nNothing has changed yet. To go ahead, add --approve {}",
            &code[..12]
        );
    }
}

pub fn plural(count: u64, word: &str) -> String {
    if count == 1 {
        word.to_owned()
    } else {
        format!("{word}s")
    }
}

fn named(row: &Value) -> String {
    let name = clean(row["session"].as_str().unwrap_or_default());
    match row["report"]["tenant"]["name"].as_str() {
        Some(customer) => format!("{name} ({customer}'s version)"),
        None => name,
    }
}

fn heading(title: &str, rows: &[&Value]) {
    println!("\n{title} ({})", rows.len());
}

// One session a person has to read, with the first few things to look at.
fn print_held(row: &Value) {
    let details = &row["report"];
    println!("  {}", named(row));
    let changed: Vec<_> = items(details, "differences")
        .iter()
        .chain(items(details, "restored"))
        .collect();
    for item in changed.iter().take(3) {
        println!("    {} {}", step(item), who(item));
        println!("      {}", outcome(item));
    }
    if changed.len() > 3 {
        println!("    … and {} more like these", changed.len() - 3);
    }
    let later = knock_on(details);
    if changed.is_empty() && drifts(details) {
        println!("    {TOGETHER}");
        for room in items(details, "if_it_had_always_run") {
            let mut parts = numbers(items(room, "metrics"));
            parts.extend(left(items(room, "rows")));
            if !parts.is_empty() {
                println!("      {}", some(parts, 3));
            }
        }
    }
    for item in later.iter().take(3) {
        println!("    {} {}", step(item), who(item));
        println!("      {}", outcome(item));
    }
    if later.len() > 3 {
        println!("    … and {} more like these", later.len() - 3);
    }
    for room in items(details, "numbers_today") {
        println!("    on the page: {}", moves(room));
    }
    let untested = items(details, "untested");
    for gap in untested.iter().take(3) {
        println!("    {}", untried(gap));
    }
    if untested.len() > 3 {
        println!("    … and {} more untried lines", untested.len() - 3);
    }
    let shown = [
        "decisions would change",
        UNTRIED,
        "outcomes would change back",
        NUMBERS,
        TOGETHER,
    ];
    for reason in items(row, "reasons") {
        let reason = reason.as_str().unwrap_or_default();
        if !shown.contains(&reason) || details.is_null() {
            println!("    {}", clean(reason));
        }
    }
}

fn untried(gap: &Value) -> String {
    format!(
        "{}: {} · {}",
        gap["in"].as_str().unwrap_or_default(),
        clean(gap["code"].as_str().unwrap_or_default()),
        gap["seen"].as_str().unwrap_or_default()
    )
}

fn print_rollout(report: &Value) {
    let sessions = items(report, "sessions");
    println!(
        "{}{} on {} {}",
        terminal::mark("🧨"),
        report["release"].as_str().unwrap_or_default(),
        sessions.len(),
        plural(sessions.len() as u64, "session")
    );
    let only_untried = |row: &Value| row["reasons"] == json!([UNTRIED]);
    let with = |wanted: &[&str]| -> Vec<&Value> {
        let status = |row: &Value| wanted.contains(&row["status"].as_str().unwrap_or_default());
        sessions.iter().filter(|row| status(row)).collect()
    };
    let failed = with(&["failed"]);
    if !failed.is_empty() {
        heading("Cannot move", &failed);
        for row in &failed {
            println!("  {}", named(row));
            for reason in items(row, "reasons") {
                println!("    {}", clean(reason.as_str().unwrap_or_default()));
            }
        }
    }
    let (quiet, read): (Vec<_>, Vec<_>) = with(&["held"])
        .into_iter()
        .partition(|row| only_untried(row));
    if !read.is_empty() {
        heading("Held", &read);
        read.iter().for_each(|row| print_held(row));
    }
    if !quiet.is_empty() {
        heading("Held only because nobody there tried the new code", &quiet);
        // Sessions with the same gaps share one list.
        let mut groups: Vec<(Vec<String>, Vec<String>)> = vec![];
        for row in &quiet {
            let gaps: Vec<_> = items(&row["report"], "untested")
                .iter()
                .map(untried)
                .collect();
            match groups.iter_mut().find(|(known, _)| *known == gaps) {
                Some((_, names)) => names.push(named(row)),
                None => groups.push((gaps, vec![named(row)])),
            }
        }
        for (gaps, names) in groups {
            println!("  {}", names.join(", "));
            for gap in gaps {
                println!("    {gap}");
            }
        }
    }
    for (title, status) in [
        ("Accepted", "accepted"),
        ("Ready", "ready"),
        ("Moved", "moved"),
    ] {
        let rows = with(&[status]);
        if rows.is_empty() {
            continue;
        }
        heading(title, &rows);
        println!(
            "  {}",
            rows.iter()
                .map(|row| named(row))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let writes: Names = rows
            .iter()
            .filter_map(|row| row["report"]["new_writes"].as_object())
            .flat_map(|writes| writes.keys().cloned())
            .collect();
        if !writes.is_empty() {
            println!(
                "    starts writing {}",
                some(writes.into_iter().collect(), 4)
            );
        }
    }
    let current = with(&["current"]).len();
    if current > 0 {
        println!("\nAlready on this release ({current})");
    }
    println!();
    if let Some(code) = report["approve"].as_str() {
        let ready = with(&["ready", "accepted"]).len() as u64;
        if ready > 0 {
            println!(
                "Nothing has changed yet. To move {ready} {}, add --approve {}",
                plural(ready, "session"),
                &code[..12]
            );
        } else {
            println!("Nothing has changed yet.");
        }
    } else {
        let moved = report["moved"].as_u64().unwrap_or(0);
        println!("Moved {moved} {}.", plural(moved, "session"));
        if moved > 0 {
            println!("Start each host again with `--app SESSION.sqlite serve`.");
        }
    }
    let held = read.len() + quiet.len();
    if held > 0 {
        println!(
            "{held} held. Run `upgrade SESSION.sqlite` with the same --app to read a full report, then add --accept NAME."
        );
    }
    if !quiet.is_empty() {
        println!(
            "Add --accept-untried for the {} that nobody tried.",
            quiet.len()
        );
    }
    if !failed.is_empty() {
        println!("--accept cannot move the {} that failed.", failed.len());
    }
}

/// What differs on a page. A whole part of it goes by its words.
fn part(item: &Value, value: &Value) -> String {
    match value["text"].as_str() {
        Some(text) if value["value"].is_i64() => {
            format!("{} {}", clean(text), number(value, &value["value"]))
        }
        Some(_) => show(&value["text"]),
        None if value.is_null() => "nothing".into(),
        None => number(item, value),
    }
}

fn turn(side: &Value, item: &Value, key: &str) -> String {
    let reason = || clean(side["reason"].as_str().unwrap_or_default());
    let mut parts = vec![match side["result"].as_str() {
        Some("not_offered") => "no such button".into(),
        Some("shows") => {
            let last = items(item, "steps").last();
            let asked = last.is_some_and(|step| !step["action"].is_null());
            return format!(
                "{} {}{}",
                if asked { "gives" } else { "shows" },
                part(item, &side["value"]),
                item["in"]
                    .as_str()
                    .map(|label| format!(" in {:?}", clean(label)))
                    .unwrap_or_default()
            );
        }
        Some("refused") => return format!("refused: {}", reason()),
        Some("fails") => return format!("fails: {}", reason()),
        Some("stale") => return format!("cannot be approved: {}", reason()),
        Some("waits") => "waits for a second person".into(),
        _ => "goes through".to_owned(),
    }];
    if item["old"]["gives"] != item["new"]["gives"] && !side["gives"].is_null() {
        parts.push(format!("gives {}", show(&side["gives"])));
    }
    let mut values: Vec<_> = items(item, "metrics")
        .iter()
        .map(|change| format!("{} {}", metric(change), number(change, &change[key])))
        .collect();
    if values.is_empty() {
        for (id, changes) in by_row(items(item, "rows")) {
            if id.is_null() {
                let cells = changes.iter();
                values.extend(cells.map(|it| format!("{} {}", cell(it), show(&it[key]))));
            } else if id[key].is_null() {
                values.push(format!("no {}", row(id)));
            } else {
                values.push(format!("{} with {}", row(id), contents(changes, key)));
            }
        }
    }
    if !values.is_empty() && side["result"] != "not_offered" {
        parts.push(some(values, 3));
    }
    if item["old"]["effects"] != item["new"]["effects"] {
        let sent = effects(&side["effects"]);
        if !sent.is_empty() {
            parts.push(format!("sends {}", some(sent, 2)));
        }
    }
    parts.join(", ")
}

fn print_steps(item: &Value) {
    for (index, step) in items(item, "steps").iter().enumerate() {
        if step["action"].is_null() {
            continue;
        }
        let line = match step["drafted_by"].as_str() {
            Some(_) => format!("{} approves {}", clean_name(&step["actor"]), {
                let mut draft = step.clone();
                draft["actor"] = step["drafted_by"].clone();
                draft["drafted_by"] = Value::Null;
                who(&draft)
            }),
            None => format!(
                "{} {}",
                clean_name(&step["actor"]),
                call(&step["action"], &step["args"])
            ),
        };
        println!("  {:<2} {line}", index + 1);
        if !step["was"].is_null() {
            println!(
                "     In the old version this button was {}.",
                call(&step["was"]["action"], &step["was"]["args"])
            );
        }
    }
}

fn print_mistakes(report: &Value, from: &str) {
    for mistake in items(report, "mistakes") {
        let whose = match (report["alone"] == true, mistake["both"] == true) {
            (true, _) => "A mistake in the app",
            (false, true) => "Both versions make this mistake",
            (false, false) => "The new version makes a mistake",
        };
        let error = clean(mistake["error"].as_str().unwrap_or_default());
        println!("\n{}{whose}: {error}", terminal::mark("💥"));
        for (index, at) in items(mistake, "place").iter().enumerate() {
            let word = if index == 0 { "in" } else { "from" };
            println!("  {word} {}", crate::report::place(at));
            println!("    {}", clean(at["code"].as_str().unwrap_or_default()));
        }
        // A fuse isn't on a page, so it has no steps there.
        if let Some(drill) = mistake["drill"].as_str() {
            println!("\nThis drill shows it\n");
            drill.lines().for_each(|line| println!("  {}", clean(line)));
            continue;
        }
        let pressed = |step: &Value| !step["action"].is_null();
        let case = &report["case"];
        if mistake["steps"] == case["steps"] && case["supposing"].is_null() {
            // Those are above.
        } else if items(mistake, "steps").iter().any(pressed) {
            println!("  Beginning with {from}");
            print_steps(mistake);
        } else {
            println!("  The page can't open on {from}.");
        }
    }
}

fn print_hunt(report: &Value) {
    let tried = report["tried"].as_u64().unwrap_or(0);
    let situations = report["situations"].as_u64().unwrap_or(0);
    let steps = report["longest_path"].as_u64().unwrap_or(0);
    let deep = format!("in up to {steps} {} in a row", plural(steps, "decision"));
    let name = |key: &str| clean(report["files"][key].as_str().unwrap_or_default());
    let alone = report["alone"] == true;
    let against = match &report["files"]["old"] {
        Value::Null => String::new(),
        _ => format!(" against {}", name("old")),
    };
    println!(
        "{}{} · {}{against}",
        terminal::mark("🔎"),
        report["workspace"].as_str().unwrap_or_default(),
        name("new"),
    );
    if alone && !against.is_empty() {
        println!("Both are the same program, so this looks for mistakes in it.");
    }
    if let Some(tenant) = report["tenant"].as_str() {
        println!("With {tenant}'s version of it.");
    }
    let row = match steps {
        0 => String::new(),
        _ => format!(", up to {steps} in a row"),
    };
    println!(
        "Tried {tried} {} in {situations} {}{row}.",
        plural(tried, "decision"),
        plural(situations, "situation"),
    );
    let from = if report["start"] == "session" {
        "the session as it is now"
    } else {
        "the starting rows"
    };
    let from = match report["now"].as_str().and_then(|now| now.split_once('T')) {
        Some((day, time)) => format!("{from}, on {day} at {}", &time[..5]),
        None => from.into(),
    };
    let case = &report["case"];
    if tried == 0 && report["out_of_time"] == true {
        println!("\nThere was no time to try anything.");
    } else if tried == 0 {
        println!("\nThe page offers no button or form on these rows, so there was nothing to try.");
    } else if alone {
        if items(report, "mistakes").is_empty() {
            println!("\nNo mistake found {deep}. That is not proof that there is none.");
        }
    } else if case.is_null() {
        println!("\nNo difference found {deep}. That is not proof that there is none.");
    } else {
        let gone = |side: &str| case[side]["result"] == "not_offered";
        let called = |step: &Value| !step["action"].is_null();
        let first = match case["class"].as_str() {
            Some("outcome") => "They differ here",
            Some("repaired") => "A rule now stops what was a mistake",
            _ if gone("old") || gone("new") => "Only one of them offers this",
            Some("shown" | "page") if case["to_agent"] == true => {
                "Only what the page offers an agent differs"
            }
            Some("page") if items(case, "steps").last().is_some_and(called) => {
                "Only what a function gives differs"
            }
            Some("shown" | "page") if case["to"].is_string() => &format!(
                "Only what the page shows {} differs",
                clean_name(&case["to"])
            ),
            Some("shown" | "page") => "Only what the page shows differs",
            _ => "Only the words of a refusal differ",
        };
        println!("\n{first}, beginning with {from}");
        let row = &case["supposing"];
        if !row.is_null() {
            println!(
                "  if {} were {} instead of {}. Check that this can happen.",
                cell(row),
                show(&row["value"]),
                show(&row["was"])
            );
        }
        print_steps(case);
        println!("     old  {}", turn(&case["old"], case, "old"));
        println!("     new  {}", turn(&case["new"], case, "new"));
        if let Some(title) = case["covered_by"].as_str() {
            println!(
                "\nThe new version already has a drill for this, {}.",
                show(&json!(title))
            );
        }
        if let Some(drill) = case["drill"].as_str() {
            println!("\nThis drill passes on the new version and fails on the old one\n");
            for line in drill.lines() {
                println!("  {line}");
            }
            if let Some(tenant) = report["tenant"].as_str() {
                println!(
                    "\nPaste it into {tenant}'s file. The standard app may answer differently."
                );
            }
        }
        if let Some(reason) = case["no_drill"].as_str() {
            println!("\nNo drill for this. {reason}");
        }
    }
    print_mistakes(report, &from);
    let missed = items(report, "never_reached");
    if !missed.is_empty() {
        let what = match alone {
            true => "No path here tried these rules both ways",
            false => "Changed, but no path here tried it",
        };
        println!("\n{what}");
        gaps(missed);
    }
    if case["class"] != "outcome" && report["out_of_time"] == true {
        println!("\nStopped at the time limit. Use --seconds to look further.");
    } else if case["class"] != "outcome" && report["ran_out"] == true {
        println!("\nStopped at the limit. Use --tries to look further.");
    }
    let stopped = report["out_of_time"] == true || report["ran_out"] == true;
    let nothing = case.is_null() && items(report, "mistakes").is_empty();
    if stopped && nothing && tried > 0 && report["start"] == "seed" {
        println!(
            "A mistake that takes more decisions shows sooner on rows that people have, as in `frag --app {} hunt live.sqlite`.",
            name("new")
        );
    }
    if let Some(tip) = report["tip"].as_str() {
        println!("{tip}");
    }
    if case["class"] != "outcome" && report["out_of_room"] == true {
        println!("\nSome paths were left out, because they write too many rows to remember.");
    }
    if report["sampled"] == true {
        println!("\nLong lists of buttons were sampled.");
    }
}

fn clean_name(value: &Value) -> String {
    clean(value.as_str().unwrap_or("Someone"))
}
