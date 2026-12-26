//! Read what failed on somebody else's machine, and try a fix on it.
use crate::{change, desktop, live, reading, terminal, transfer};
use anyhow::{Context, Result, ensure};
use clap::Args;
use serde_json::{Map, Value, json};
use shrapnel::{
    language::Bundle,
    room::{
        Image,
        report::{MAX_REPORT, Report},
        storage::Database,
        upgrade::Plan,
    },
    runtime::{Field, written},
};
use std::{
    collections::BTreeMap,
    io::{self, Write},
    path::{Path, PathBuf},
};

/// Enough rows of a table to see what they look like. `--json` has all of them.
const SHOWN: usize = 5;
/// As many letters of one value. It can be a whole file.
const LETTERS: usize = 300;
/// And as many items of a list in one value that is longer than that.
const ITEMS: usize = 20;
/// Another program gets all of a report that has no more bytes than this.
/// Whoever reads a longer one would only see its beginning.
const WHOLE: usize = 20_000;

#[derive(Args)]
pub struct Make {
    /// The shared session .sqlite it happened in, or an app's data folder
    session: Option<PathBuf>,
    /// Which attempt. Without it, list what was tried and turned away
    number: Option<usize>,
    /// Write the report to this new file
    #[arg(long)]
    out: Option<PathBuf>,
    /// Include what people wrote, where it only fails with their exact text
    #[arg(long)]
    with_text: bool,
}

#[derive(Args)]
pub struct Reproduce {
    /// Reports saved by an app, or downloaded from Sentry
    #[arg(required = true)]
    reports: Vec<PathBuf>,
    #[command(flatten)]
    rows: change::Rows,
    /// The packaged release before this fix. It knows what older rows need
    #[arg(long, value_name = "APP")]
    after: Option<PathBuf>,
    /// Start a session one step before it failed, with the program from --app
    #[arg(long, value_name = "SESSION.sqlite")]
    out: Option<PathBuf>,
    /// Count this report as fixed although the attempt still doesn't go through.
    /// RESULT is refused, nothing or withdrawn
    #[arg(long, value_name = "REPORT=RESULT")]
    accept: Vec<String>,
    #[command(flatten)]
    show: change::Show,
}

/// What can be right for the person, although the attempt didn't go through.
/// Only somebody who knows what they came for can tell.
const ACCEPTABLE: [(&str, &str); 3] = [
    (
        "refused",
        "They still can't do this. Check that the rule is right.",
    ),
    (
        "nothing",
        "Nothing changes. Check that they get what they came for.",
    ),
    (
        "withdrawn",
        "The page no longer offers this. Check that they can still do what they came for.",
    ),
];

/// Results that the owner accepted, each for one report.
fn accepted(options: &Reproduce) -> Result<Vec<(PathBuf, String)>> {
    let read = |text: &String| {
        let (file, result) = text
            .rsplit_once('=')
            .context("Use --accept REPORT=RESULT, such as --accept report.json=refused.")?;
        let file = PathBuf::from(file);
        ensure!(
            options.reports.contains(&file),
            "--accept names {}, which is not one of the reports.",
            file.display()
        );
        ensure!(
            ACCEPTABLE.iter().any(|(name, _)| *name == result),
            "--accept takes refused, nothing or withdrawn, not {result}."
        );
        Ok((file, result.to_owned()))
    };
    options.accept.iter().map(read).collect()
}

/// Whether the person gets what they tried to do, or the owner accepted that
/// they don't. Adds what to check, for whoever reads this.
fn judge(item: &mut Value, file: &Path, accepted: &[(PathBuf, String)]) {
    let now = &item["now"];
    if now.is_null() {
        return;
    }
    let result = now["result"].as_str().unwrap_or_default();
    let known = accepted
        .iter()
        .any(|(of, what)| of == file && what == result);
    let mut check = ACCEPTABLE.iter().find(|(name, _)| *name == result);
    if result == "works" && item["rule"] == true {
        check = Some(&(
            "works",
            "A rule stopped this before. Check that it should go through.",
        ));
    }
    let passes = result == "works" || known;
    if let Some((_, text)) = check.filter(|_| !known) {
        item["now"]["check"] = json!(text);
    }
    item["passes"] = json!(passes);
}

pub fn make(options: Make, app: Option<PathBuf>) -> Result<Value> {
    let (mut session, mut number) = (options.session, options.number);
    // With the session in --app, what follows `report` is the number.
    let word = session
        .as_ref()
        .and_then(|word| word.to_str()?.parse().ok());
    if app.is_some() && number.is_none() && word.is_some() {
        (session, number) = (None, word);
    }
    let session = reading::session(app, session, "report")?;
    let Some(number) = number else {
        ensure!(
            options.out.is_none() && !options.with_text,
            "Say which attempt, as in `frag report {} 1`.",
            session.display()
        );
        return Database::attempts(&session);
    };
    let report = Database::report(&session, number, options.with_text)?;
    let Some(out) = options.out else {
        return Ok(json!(report));
    };
    let mut data = serde_json::to_vec_pretty(&report)?;
    // `reproduce` has to take it.
    if data.len() > MAX_REPORT {
        data = serde_json::to_vec(&report)?;
    }
    transfer::create(&out, &data)?;
    Ok(json!({"file":out,"id":report.id,"error":report.error,
        "runs":report.runs(),"needs_text":report.needs_text}))
}

/// The program to try, as the person who ran into this would have it.
fn candidate(app: &Path, image: &Image, report: &Report) -> Result<Image> {
    if image.tenant.is_none() && report.image.tenant.is_some() {
        return change::tailored(&report.image, &Bundle::read(app)?, &image.seed);
    }
    Ok(image.clone())
}

/// A program from somebody else can nest its calls deeply. Give it a stack
/// that its instruction budget cannot use up.
fn apart<T: Send>(work: impl FnOnce() -> Result<T> + Send) -> Result<T> {
    std::thread::scope(|scope| {
        let big = std::thread::Builder::new().stack_size(1 << 30);
        big.spawn_scoped(scope, work)?
            .join()
            .map_err(|_| anyhow::anyhow!("This report stopped Frag."))?
    })
}

fn one(path: &Path, app: Option<(&Path, &Image)>, plan: &Plan, drill: bool) -> Result<Value> {
    let report = Report::read(&transfer::read(path, MAX_REPORT)?)?;
    let was = report.repeat()?;
    let own = app.map(|(app, image)| candidate(app, image, &report));
    let own = own.transpose()?;
    let now = own.as_ref().map(|image| report.with(image, plan));
    let now = now.transpose()?;
    let drill = drill.then(|| report.drill(own.as_ref().zip(now.as_ref())));
    Ok(
        json!({"file":path,"id":report.id,"app":report.app,"version":report.version,
        "error":was["error"],"rule":report.rule,"place":was["place"],"values":was["values"],
        "attempt":report.attempt,"before":report.before,"rows":report.rows,"now":now}),
    )
    .map(|mut item| {
        if let Some((when, _)) = report.moment() {
            item["when"] = json!(when);
        }
        match drill {
            Some(Ok(drill)) => item["drill"] = json!(drill),
            Some(Err(error)) => item["no_drill"] = json!(format!("{error:#}")),
            None => {}
        }
        item
    })
}

/// How to open a saved session. What the program says about the date only
/// comes out the same on the day it failed.
fn opens(out: &Path, report: &Report) -> String {
    let chosen = report
        .moment()
        .map(|(_, typed)| format!("SHRAPNEL_NOW={typed} "));
    let chosen = chosen.unwrap_or_default();
    let out = pasted(&out.display().to_string());
    format!("{chosen}frag --app {out} serve --demo")
}

pub fn reproduce(
    options: Reproduce,
    app: Option<PathBuf>,
    db: Option<PathBuf>,
    allow: Option<Vec<String>>,
) -> Result<bool> {
    ensure!(db.is_none(), "Use --out to save a session. Omit --db.");
    ensure!(
        app.is_some() || allow.is_none(),
        "Use --allow with the --app to try."
    );
    ensure!(
        app.is_some() || options.accept.is_empty(),
        "Use --accept with the --app to try."
    );
    let accepted = accepted(&options)?;
    let plan = Plan {
        earlier: desktop::releases(options.after.as_deref())?,
        ..change::plan(options.rows, None, allow.is_some())?
    };
    let image = match &app {
        Some(app) => {
            let image = live::image(app, allow).with_context(|| app.display().to_string())?;
            image.checked()?;
            plan.fits(&image)?;
            Some(image)
        }
        None => {
            ensure!(
                plan == Plan::default(),
                "Use --fill, --drop and --after with the --app to try."
            );
            None
        }
    };
    let tried = app.as_deref().zip(image.as_ref());
    let mut saved = None;
    if let Some(out) = &options.out {
        let [path] = options.reports.as_slice() else {
            anyhow::bail!("Choose one report to open as a session.");
        };
        ensure!(!out.exists(), "{} already exists.", out.display());
        let (image, command, rolls, files) = apart(|| {
            let report = Report::read(&transfer::read(path, MAX_REPORT)?)?;
            report.repeat()?;
            let own = tried.map(|(app, image)| candidate(app, image, &report));
            let image = report.session(own.transpose()?, &plan)?;
            Ok((image, opens(out, &report), report.rolls(), report.files()?))
        })
        .with_context(|| path.display().to_string())?;
        let beside = |(field, text): (Field, String)| {
            let name = format!("{}.{}", field.name, field.file[0]);
            (out.with_extension(name), field, text)
        };
        let files: Vec<_> = files.into_iter().map(beside).collect();
        for (file, ..) in &files {
            ensure!(!file.exists(), "{} already exists.", file.display());
        }
        image.checked()?;
        Database::open(out, image)?;
        for (file, _, text) in &files {
            transfer::create(file, text.as_bytes())?;
        }
        saved = Some((command, rolls, files));
    }
    let mut found: Vec<Value> = options
        .reports
        .iter()
        .map(|path| {
            // One bad file says nothing about the others.
            let mut item = apart(|| one(path, tried, &plan, options.reports.len() == 1))
                .unwrap_or_else(|error| json!({"file":path,"problem":format!("{error:#}")}));
            judge(&mut item, path, &accepted);
            item
        })
        .collect();
    let read = found.iter().all(|item| item["problem"].is_null());
    let passes = |item: &&Value| item["passes"] == true;
    let good = read && (app.is_none() || found.iter().all(|item| passes(&item)));
    let readable = terminal::readable(options.show.json, options.show.text);
    if !options.show.json {
        for item in found.iter_mut().filter(|item| item["problem"].is_null()) {
            if readable || serde_json::to_vec_pretty(item)?.len() > WHOLE {
                shorten(item);
            }
        }
    }
    if readable {
        let mut to = io::stdout().lock();
        let mut show = || -> io::Result<()> {
            for item in &found {
                match item["problem"].as_str() {
                    Some(problem) => {
                        let file = item["file"].as_str().unwrap_or_default();
                        writeln!(to, "\n{}{file}: {}", terminal::mark("💣"), clean(problem))?;
                    }
                    None => {
                        print(&mut to, item, app.as_deref())?;
                        paste(&mut to, item)?;
                    }
                }
            }
            if found.len() > 1 && app.is_some() {
                let count = found.iter().filter(passes).count();
                writeln!(to, "\n{count} of {} pass.", found.len())?;
            }
            if app.is_none() {
                writeln!(to, "\nNo program was tried. Use --app to try one.")?;
            }
            if let Some((command, rolls, files)) = &saved {
                writeln!(to, "\nSaved one step before it failed. To try it yourself:")?;
                writeln!(to, "  {command}")?;
                for (file, field, _) in files {
                    let (file, label) = (file.display(), clean(&field.label));
                    writeln!(to, "  Then choose {file} for “{label}”.")?;
                }
                if *rolls {
                    writeln!(to, "  Random numbers come out differently there.")?;
                }
            }
            Ok(())
        };
        match show() {
            // Somebody read enough, such as with `| head`.
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => {}
            shown => shown?,
        }
    } else {
        // Without a program to try, nothing here says that anything is fixed.
        let ok = (app.is_some() || !read).then_some(good);
        let mut report = json!({"reports":found,"tried":app,"ok":ok,"session":options.out});
        if let Some((command, _, files)) = saved {
            if command.contains("SHRAPNEL_NOW") {
                report["open"] = json!(command);
            }
            for (file, field, _) in files {
                report["files"][field.name] = json!(file);
            }
        }
        terminal::Output::Json.print(&report)?;
    }
    Ok(good)
}

/// Leave out what is too long to read, and count it. A file has thousands of
/// payments, and what matters more would stand behind them.
fn shorten(item: &mut Value) {
    let mut left = Map::new();
    let mut note = |what: &str, more: Value| {
        if more != json!({}) && more != json!(0) {
            left.insert(what.into(), more);
        }
    };
    let mut more = BTreeMap::new();
    for (table, rows) in item["rows"].as_object_mut().into_iter().flatten() {
        if let Some(rows) = rows.as_array_mut().filter(|rows| rows.len() > SHOWN) {
            more.insert(table.clone(), rows.len() - SHOWN);
            rows.truncate(SHOWN);
        }
    }
    note("rows", json!(more));
    let now = &mut item["now"];
    if let Some(changes) = now.get_mut("changes").and_then(Value::as_array_mut) {
        // Each column has a change of its own. Those of one row stand together.
        let mut seen: BTreeMap<String, (usize, Value)> = BTreeMap::new();
        changes.retain(|change| {
            let (rows, last) = seen.entry(text(&change["table"])).or_default();
            if *last != change["id"] {
                *rows += 1;
                last.clone_from(&change["id"]);
            }
            *rows <= SHOWN
        });
        let more = seen.into_iter().map(|(table, (rows, _))| (table, rows));
        let more = more.filter(|(_, rows)| *rows > SHOWN);
        let more: BTreeMap<_, _> = more.map(|(table, rows)| (table, rows - SHOWN)).collect();
        note("changes", json!(more));
    }
    if let Some(effects) = now.get_mut("effects").and_then(Value::as_array_mut) {
        note("effects", json!(effects.len().saturating_sub(SHOWN)));
        effects.truncate(SHOWN);
    }
    let (mut letters, mut items) = (0, 0);
    let mut cut = |value: &mut Value| cut(value, &mut letters, &mut items);
    for key in ["error", "values", "attempt", "before", "rows"] {
        cut(&mut item[key]);
    }
    for (key, value) in item["now"].as_object_mut().into_iter().flatten() {
        match value {
            // Their rows are counted already.
            Value::Array(changes) if key == "changes" => changes.iter_mut().for_each(&mut cut),
            _ => cut(value),
        }
    }
    note("letters", json!(letters));
    note("items", json!(items));
    if !left.is_empty() {
        left.insert("all".into(), json!("Use --json for all of it."));
        item["not_shown"] = Value::Object(left);
    }
}

/// Every value in this, as far as it is worth reading.
fn cut(value: &mut Value, letters: &mut usize, items: &mut usize) {
    match value {
        Value::String(text) => {
            // The report itself can end like this too.
            let end = text.char_indices().nth(LETTERS).map(|(end, _)| end);
            if let Some(end) = end.filter(|end| &text[*end..] != "…") {
                *letters += text[end..].chars().count();
                text.replace_range(end.., "…");
            }
        }
        Value::Array(list) => {
            if list.len() > ITEMS && json!(list).to_string().len() > LETTERS {
                *items += list.len() - ITEMS;
                list.truncate(ITEMS);
                list.push(json!("…"));
            }
            for item in list {
                cut(item, letters, items);
            }
        }
        Value::Object(map) => map
            .values_mut()
            .for_each(|value| cut(value, letters, items)),
        _ => {}
    }
}

/// Text from somebody else's machine can hold codes that move the cursor.
fn clean(text: &str) -> String {
    text.replace(char::is_control, "\u{fffd}")
}

/// Something to paste in a shell. A second download is often `report (1).json`.
pub fn pasted(word: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "=/._-+:,@%".contains(c);
    if word.chars().all(plain) {
        return word.to_owned();
    }
    format!("'{}'", word.replace('\'', r"'\''"))
}

fn text(value: &Value) -> String {
    clean(value.as_str().unwrap_or_default())
}

fn pairs(row: &Value) -> String {
    let fields = row.as_object().into_iter().flatten();
    let shown: Vec<_> = fields
        .map(|(name, value)| {
            let mut text = written(value);
            if let Some((end, _)) = text.char_indices().nth(LETTERS) {
                text.replace_range(end.., "…");
            }
            format!("{name} {text}")
        })
        .collect();
    clean(&shown.join(", "))
}

pub fn place(at: &Value) -> String {
    let file = at["file"].as_str().map(|file| format!(" of {file}"));
    let file = clean(&file.unwrap_or_default());
    format!("{}, line {}{file}", text(&at["in"]), at["line"])
}

/// Where it stopped, and the calls that led there.
pub fn places(item: &Value) -> Vec<String> {
    let mut lines = vec![];
    for (index, at) in item["place"].as_array().into_iter().flatten().enumerate() {
        let word = if index == 0 { "in" } else { "from" };
        lines.push(format!("  {word} {}", place(at)));
        lines.push(format!("    {}", text(&at["code"])));
        if index == 0 && item["values"].as_object().is_some_and(|v| !v.is_empty()) {
            lines.push(format!("    with {}", pairs(&item["values"])));
        }
    }
    lines
}

/// The same as a test. It stays in the app, where the report doesn't.
fn paste(to: &mut impl Write, item: &Value) -> io::Result<()> {
    if let Some(why) = item["no_drill"].as_str() {
        return writeln!(to, "\nNo drill for this. {}", clean(why));
    }
    let Some(drill) = item["drill"].as_str() else {
        return Ok(());
    };
    let about = match item["now"]["result"].as_str() {
        None | Some("fails" | "missing") => {
            "This drill fails for as long as this does. Paste it into the app"
        }
        Some(_) => "This drill fails without the fix and passes with it. Paste it into the app",
    };
    writeln!(to, "\n{about}\n")?;
    for line in drill.lines() {
        writeln!(to, "  {}", clean(line))?;
    }
    Ok(())
}

fn print(to: &mut impl Write, item: &Value, app: Option<&Path>) -> io::Result<()> {
    let boom = terminal::mark("💥");
    writeln!(
        to,
        "\n{boom}{} · {}",
        text(&item["app"]),
        text(&item["error"])
    )?;
    for line in places(item) {
        writeln!(to, "{line}")?;
    }
    if item["when"].is_string() {
        writeln!(to, "  It happened on {}.", text(&item["when"]))?;
    }
    let attempt = &item["attempt"];
    if attempt.is_null() {
        writeln!(to, "  The page could not open.")?;
    } else {
        let action = text(&attempt["action"]);
        writeln!(to, "  They chose {action}({})", pairs(&attempt["args"]))?;
    }
    for (index, step) in item["before"].as_array().into_iter().flatten().enumerate() {
        let word = if index == 0 { "After" } else { "     " };
        let action = text(&step["action"]);
        writeln!(to, "  {word} {action}({})", pairs(&step["args"]))?;
    }
    for (table, rows) in item["rows"].as_object().into_iter().flatten() {
        let (table, rows) = (clean(table), rows.as_array().map_or(&[][..], Vec::as_slice));
        for row in rows {
            writeln!(to, "  {table} has {}", pairs(row))?;
        }
        if let Some(more) = item["not_shown"]["rows"].get(&table) {
            writeln!(to, "  {table} has {more} more")?;
        }
    }
    let Some(app) = app else {
        return writeln!(to, "  It fails the same way here.");
    };
    let (now, app) = (&item["now"], app.display());
    let (good, bad) = (terminal::mark("🧩"), terminal::mark("💣"));
    let wait = terminal::mark("⏸️");
    let open = if item["passes"] == true { &good } else { &wait };
    let error = text(&now["error"]);
    match now["result"].as_str() {
        Some("works") => {
            writeln!(to, "{good}With {app} it works.")?;
            if now["waits"] == true {
                writeln!(to, "  It waits for a second person.")?;
            }
        }
        Some("nothing") => writeln!(to, "{open}With {app} it no longer fails.")?,
        Some("refused") => writeln!(to, "{open}With {app} a rule says: {error}")?,
        Some("withdrawn") => writeln!(to, "{open}With {app} it can't fail this way.")?,
        Some("fails") => {
            let at = now["place"].get(0).map(place);
            let at = at.map(|at| format!(" in {at}")).unwrap_or_default();
            writeln!(to, "{bad}With {app} it still fails: {error}{at}")?;
        }
        _ => writeln!(to, "{bad}With {app} nobody can try this: {error}")?,
    }
    if now["check"].is_string() {
        writeln!(to, "  {}", text(&now["check"]))?;
        if item["passes"] != true {
            let accept = format!("{}={}", text(&item["file"]), text(&now["result"]));
            writeln!(to, "  If that is right, add --accept {}", pasted(&accept))?;
        }
    } else if item["passes"] == true && now["result"] != "works" {
        writeln!(to, "  You accepted that for this report.")?;
    }
    let tables = |counts: &Value| {
        let tables = counts.as_object().into_iter().flatten();
        let tables: Vec<_> = tables.map(|(table, n)| format!("{n} of {table}")).collect();
        clean(&tables.join(", "))
    };
    let (unseen, page) = (tables(&now["unseen"]), tables(&now["page_unseen"]));
    if !unseen.is_empty() {
        writeln!(
            to,
            "  It also looks at rows that are not in the report: {unseen}."
        )?;
    }
    if !page.is_empty() && page != unseen {
        writeln!(to, "  The page was only tried without {page}.")?;
    }
    let compares: Vec<_> = now["compares"].as_array().into_iter().flatten().collect();
    if !compares.is_empty() {
        let compares: Vec<_> = compares
            .iter()
            .map(|text| clean(&text.to_string()))
            .collect();
        writeln!(
            to,
            "  It compares text with {}. The report has stand-ins for what they wrote, so this can't tell whether that matches.",
            compares.join(" and ")
        )?;
    }
    let takes: Vec<_> = now["takes"].as_array().into_iter().flatten().collect();
    if !takes.is_empty() {
        let takes: Vec<_> = takes
            .iter()
            .map(|it| match it.as_str() {
                Some("length") => "how long a text is",
                Some("number") => "the number in a text",
                Some("date") => "the date in a text",
                Some("time") => "the time in a text",
                Some("cells") => "the cells in a text",
                _ => "the order of texts",
            })
            .collect();
        writeln!(
            to,
            "  It goes by {}. The report has stand-ins for what they wrote, so it can turn out differently there.",
            takes.join(" and ")
        )?;
    }
    if now["result"] != "works" {
        return Ok(());
    }
    let change = |item: &Value| {
        let was_empty = item["recorded"].is_null();
        let word = if was_empty { "becomes" } else { "goes to" };
        format!(
            "{} {word} {}",
            change::cell(item),
            change::show(&item["new"])
        )
    };
    if let Some(gives) = now.get("gives") {
        writeln!(to, "  It gives {}", change::brief(gives))?;
    }
    let changes = now["changes"].as_array();
    let changes = changes.map_or(&[][..], Vec::as_slice);
    for line in change::rows(changes, "is new:", change) {
        writeln!(to, "  {}", clean(&line))?;
    }
    let more = tables(&item["not_shown"]["changes"]);
    if !more.is_empty() {
        writeln!(to, "  … and more rows: {more}. Use --json for all.")?;
    }
    Ok(())
}
