//! Show what is in a saved session: its rows, and everything that happened.
use crate::{Command, change, report::pasted, terminal};
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde_json::{Map, Value, json};
use shrapnel::{
    language::{Kind, Program},
    room::{
        storage::{Database, holds_session},
        weigh::{heaviest, told},
    },
    runtime::{decimal, measured},
    store,
};
use std::path::{Path, PathBuf};

/// Rows of a table, and steps, for a person. `--json` has all of them.
const ROWS: usize = 20;
const STEPS: usize = 40;

/// A packaged app keeps its session in a folder, so the folder will do.
pub fn inside(path: PathBuf) -> PathBuf {
    let file = path.join("app.sqlite");
    if path.is_dir() && file.is_file() && !path.join("app.shr").exists() {
        return file;
    }
    path
}

pub fn found(path: &Path) -> Result<()> {
    let built_in = path == Path::new("@embedded");
    ensure!(built_in || path.exists(), "Cannot find {}.", path.display());
    Ok(())
}

/// The session a command is about. It can stand after the command or in --app.
pub fn session(app: Option<PathBuf>, named: Option<PathBuf>, command: &str) -> Result<PathBuf> {
    let path = match (app.map(inside), named.map(inside)) {
        (Some(path), None) | (None, Some(path)) => path,
        (Some(one), Some(other)) if one == other => one,
        (Some(_), Some(_)) => bail!("Name one session, as in `frag {command} SESSION.sqlite`."),
        (None, None) => bail!("Name a session, as in `frag {command} SESSION.sqlite`."),
    };
    ensure!(
        path.extension().is_none_or(|ext| ext != "shr"),
        "{} is a program. Name a session, as in `frag {command} SESSION.sqlite`.",
        path.display()
    );
    found(&path)?;
    ensure!(
        path.is_file(),
        "{} has no app.sqlite. Name the session itself, as in `frag {command} SESSION.sqlite`.",
        path.display()
    );
    Ok(path)
}

/// Rows to try a page with: a seed, or what somebody has in a session now.
/// `own` is the seed of the app.
pub fn rows(path: &Path, app: &Path, program: &Program, own: &str) -> Result<String> {
    found(path)?;
    let file = inside(path.to_owned());
    if file.extension().is_none_or(|ext| ext != "sqlite") {
        return std::fs::read_to_string(&file).with_context(|| file.display().to_string());
    }
    let tables = Database::rows(&file, "main", None)?["tables"].take();
    updated(tables, program, own).map_err(|error| {
        anyhow!(
            "{error:#}. These rows are from another version of the app. To open this one on a copy of them, use `frag --app {} desktop --after OLD.app --try {} --out NEW.app`, where OLD.app is the one they were made in. It also says which --fill and --drop that takes.",
            pasted(&app.display().to_string()),
            pasted(&path.display().to_string())
        )
    })
}

/// The rows of a session as an update would have them, if nobody has to decide
/// anything: a new column that can be none starts with none, unless it has a
/// default, and a new table with the rows of the app's own seed.
fn updated(mut tables: Value, program: &Program, own: &str) -> Result<String> {
    let mut own: Map<String, Value> = serde_json::from_str(own)?;
    for (table, fields) in &program.tables {
        let Some(rows) = tables.get_mut(table).and_then(Value::as_array_mut) else {
            if let Some(rows) = own.remove(table) {
                tables[table] = rows;
            }
            continue;
        };
        let defaults = program.defaults.get(table);
        let empty = |(name, kind): &&(String, Kind)| {
            kind.optional() && !defaults.is_some_and(|some| some.contains_key(name))
        };
        for row in rows.iter_mut().filter_map(Value::as_object_mut) {
            for (name, _) in fields.iter().filter(empty) {
                row.entry(name.as_str()).or_insert(Value::Null);
            }
        }
    }
    let rows = tables.to_string();
    program.seed(&rows)?;
    Ok(rows)
}

fn count(page: &Value, key: &str) -> i64 {
    page[key].as_i64().unwrap_or_default()
}

/// 12345 as 12,345.
fn grouped(number: i64) -> String {
    decimal(number * 100, 2).replace(".00", "")
}

/// `1,234 of 1,000,000 steps, 5 KB`
pub fn size_of(page: &Value) -> String {
    let [steps, limit] = ["steps", "limit"].map(|key| grouped(count(page, key)));
    let size = match page["bytes"].as_i64() {
        // It never got to the end.
        None => String::new(),
        Some(bytes @ ..1000) => format!(", {bytes} bytes"),
        Some(bytes) => format!(", {} KB", grouped((bytes + 500) / 1000)),
    };
    format!("{steps} of {limit} steps{size}")
}

/// `add_file with 12,345 of 1,000,000 steps, in "Import a file"`, for the action
/// of the drills that takes most.
pub fn exertion(action: &Value) -> Option<String> {
    let [steps, limit] = ["steps", "limit"].map(|key| grouped(count(action, key)));
    let name = action["action"].as_str()?;
    Some(format!(
        "{name} with {steps} of {limit} steps, in {}",
        action["drill"]
    ))
}

/// A person has more rows, or a longer file, than somebody who writes a drill.
pub fn strained(action: &Value) -> Option<String> {
    let [steps, limit] = ["steps", "limit"].map(|key| count(action, key));
    let name = action["action"].as_str().filter(|_| steps > limit / 10)?;
    let line = heaviest(action).map(|line| format!(" Most steps go to {}.", change::clean(&line)));
    Some(format!(
        "{name} takes {} steps in the drill {}, and {} is the limit. With {} times as much to do it stops, and nothing is changed.{}",
        grouped(steps),
        action["drill"],
        grouped(limit),
        limit / steps + 1,
        line.unwrap_or_default()
    ))
}

/// People add rows, so a page that is at a tenth of the limit gets there.
pub fn crowded(page: &Value) -> Option<String> {
    let [steps, limit] = ["steps", "limit"].map(|key| count(page, key));
    (steps > limit / 10).then(|| {
        let whose = page["seen_by"].as_str().map(|who| format!(" of {who}"));
        format!(
            "The page{} takes {} of the {} steps it can take. It takes more with every row, and then it doesn't open anymore. Show only the first rows with `limit`, or only the ones that matter with `where`. `count`, `sum`, `min` and `max` take far fewer steps than a `for` with the same conditions.",
            whose.unwrap_or_default(),
            grouped(steps),
            grouped(limit)
        )
    })
}

/// The heaviest parts of a page that comes near its limit, or of one that
/// somebody tries with other rows.
pub fn parts(page: &Value) -> Vec<String> {
    if crowded(page).is_none() && page["rows"].is_null() {
        return vec![];
    }
    let mut lines: Vec<_> = told(page).iter().map(|line| change::clean(line)).collect();
    if !lines.is_empty() {
        lines.insert(0, "What takes the most steps:".into());
    }
    lines
}

/// The session and the room that `state` and `history` should show. None is a
/// workspace, which has branches of its own.
fn find(app: Option<&Path>, word: &str, command: &str) -> Result<Option<(PathBuf, String)>> {
    let named = inside(word.into());
    if named.extension().is_some_and(|ext| ext == "sqlite") {
        let file = session(app.map(Path::to_owned), Some(named), command)?;
        return Ok(Some((file, "main".into())));
    }
    let Some(file) = app.map(|app| inside(app.to_owned())) else {
        return Ok(None);
    };
    Ok(holds_session(&file).then(|| (file, word.to_owned())))
}

/// Whoever only wants to look shouldn't get a new workspace out of it.
pub fn before(workspace: &Path, branch: &str) -> Result<()> {
    if workspace.exists() {
        return Ok(());
    }
    ensure!(branch == "main", store::absent(branch));
    let demo = workspace.with_extension("demo.sqlite");
    ensure!(
        !demo.exists(),
        "Name the session of `serve --demo`, which is {}.",
        demo.display()
    );
    Ok(())
}

pub const WORKSPACE: &str =
    "This is a workspace, which only prints JSON. `--text` and `--at` are for a saved session.";

/// `state` and `history` of a session. None is for a workspace to answer.
pub fn run(command: &Command, app: Option<&Path>, db: bool) -> Option<Result<bool>> {
    let (branch, name) = match command {
        Command::State { branch, .. } => (branch, "state"),
        Command::History { branch, .. } => (branch, "history"),
        _ => return None,
    };
    if db {
        return None;
    }
    let (file, room) = match find(app, branch, name) {
        Ok(found) => found?,
        Err(error) => return Some(Err(error)),
    };
    match command {
        Command::State { at, show, .. } => Some(
            Database::rows(&file, &room, *at).and_then(|report| print(&report, show, print_rows)),
        ),
        Command::History { show, .. } => Some(
            Database::told(&file, &room).and_then(|report| print(&report, show, print_history)),
        ),
        _ => None,
    }
}

/// What happened in a session, for the person whose app it is.
pub fn history(file: &Path, json: bool) -> Result<()> {
    let show = change::Show { json, text: !json };
    print(&Database::told(file, "main")?, &show, print_history).map(drop)
}

/// Print all of it at once.
fn print(report: &Value, show: &change::Show, readable: fn(&mut String, &Value)) -> Result<bool> {
    if !terminal::readable(show.json, show.text) {
        terminal::Output::Json.print(report)?;
        return Ok(true);
    }
    let mut text = String::new();
    readable(&mut text, report);
    terminal::write(text.as_bytes())?;
    Ok(true)
}

macro_rules! line {
    ($out:expr, $($text:tt)*) => {
        $out.push_str(&(format!($($text)*) + "\n"))
    };
}

fn word<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

/// `2026-03-01T09:12:00` as `2026-03-01 09:12`.
fn moment(value: &Value) -> String {
    let text = value.as_str().unwrap_or_default();
    text.get(..16).unwrap_or(text).replace('T', " ")
}

fn title(report: &Value) -> String {
    let mut text = format!("{} · {}", word(report, "workspace"), word(report, "file"));
    if report["room"] != "main" {
        text.push_str(&format!(" · {}", word(report, "room")));
    }
    text
}

fn print_rows(out: &mut String, report: &Value) {
    let (at, steps) = (&report["step"], &report["steps"]);
    line!(out, "{}", title(report));
    let mut about = format!("Step {at} of {steps}");
    if report["versions"] != 1 {
        about += &format!(", version {} of {}", report["version"], report["versions"]);
    }
    if !report["now"].is_null() {
        about += &format!(", seen at {}", moment(&report["now"]));
    }
    line!(out, "{about}");
    let metrics = report["metrics"].as_object().into_iter().flatten();
    let metrics: Vec<_> = metrics
        .map(|(name, value)| {
            let digits = report["decimals"][name]
                .as_u64()
                .map(|digits| digits as u32);
            let number = measured(value.as_i64().unwrap_or_default(), digits, "");
            format!("{} {number}", change::clean(name))
        })
        .collect();
    if !metrics.is_empty() {
        let whose = match report["seen_by"].as_str() {
            Some(who) => format!(" for {}", change::clean(who)),
            None => String::new(),
        };
        line!(out, "On the page{whose}: {}", metrics.join(", "));
    }
    if report["page"].is_object() {
        line!(out, "The page takes {}", size_of(&report["page"]));
        if let Some(warning) = crowded(&report["page"]) {
            line!(out, "{warning}");
        }
        for part in parts(&report["page"]) {
            line!(out, "{part}");
        }
    }
    if let Some(error) = report["page_error"].as_str() {
        line!(
            out,
            "The page does not open on these rows: {}",
            change::clean(error)
        );
    }
    for draft in report["waiting"].as_array().into_iter().flatten() {
        let call = change::call(&draft["action"], &draft["args"]);
        line!(
            out,
            "Waits for approval: {} {call}",
            change::whose(word(draft, "author"))
        );
    }
    for (name, rows) in report["tables"].as_object().into_iter().flatten() {
        let rows = rows.as_array().map_or(&[][..], Vec::as_slice);
        let count = rows.len();
        line!(
            out,
            "\n{name} · {count} {}",
            if count == 1 { "row" } else { "rows" }
        );
        if rows.is_empty() {
            continue;
        }
        grid(out, &columns(report, name), &rows[..count.min(ROWS)]);
        if count > ROWS {
            line!(out, "  … and {} more. Use --json for all.", count - ROWS);
        }
    }
    if report["rooms"].is_array() {
        line!(out, "\nRooms: {}", listed(&report["rooms"]));
    }
}

fn listed(names: &Value) -> String {
    let names = names.as_array().into_iter().flatten();
    names
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(", ")
}

/// A value in a cell. Text needs no quotes there.
fn cell(value: &Value) -> String {
    const WIDE: usize = 40;
    let text = match value {
        Value::String(text) => change::clean(text),
        _ => change::show(value),
    };
    if text.chars().count() <= WIDE {
        return text;
    }
    text.chars().take(WIDE - 1).chain(['…']).collect()
}

fn grid(out: &mut String, columns: &[&str], rows: &[Value]) {
    let mut lines = vec![
        columns
            .iter()
            .map(|name| (*name).to_owned())
            .collect::<Vec<_>>(),
    ];
    let cells = |row: &Value| columns.iter().map(|name| cell(&row[*name])).collect();
    lines.extend(rows.iter().map(cells));
    let width = |column: usize| {
        let cells = lines.iter().map(|line| line[column].chars().count());
        cells.max().unwrap_or_default()
    };
    let widths: Vec<_> = (0..columns.len()).map(width).collect();
    for line in &lines {
        let mut text = String::from(" ");
        for (index, cell) in line.iter().enumerate() {
            let gap = widths[index] - cell.chars().count();
            // Numbers stand under each other from the right.
            let number = rows.iter().all(|row| row[columns[index]].is_number());
            let (before, after) = if number { (gap, 0) } else { (0, gap) };
            text += &format!(" {}{cell}{} ", " ".repeat(before), " ".repeat(after));
        }
        line!(out, "{}", text.trim_end());
    }
}

/// The names of a table's columns, in the order of the program.
fn columns<'a>(report: &'a Value, table: &str) -> Vec<&'a str> {
    let columns = report["columns"][table].as_array().into_iter().flatten();
    columns
        .filter_map(|column| column.as_str()?.split(": ").next())
        .collect()
}

/// What a step did to one row.
fn changed(report: &Value, item: &Value) -> String {
    let table = word(item, "table");
    let row = format!("{table} #{}", item["id"]);
    let order = columns(report, table);
    let cells = |side: &Value, show: &dyn Fn(&str, &Value) -> String| {
        let cells = side.as_object().into_iter().flatten();
        let mut cells: Vec<_> = cells.filter(|(name, _)| *name != "id").collect();
        // A column that an update left behind comes last.
        cells.sort_by_key(|(name, _)| order.iter().position(|it| it == name).unwrap_or(99));
        let cells = cells.into_iter().map(|(name, value)| show(name, value));
        change::some(cells.filter(|text| !text.is_empty()).collect(), 6)
    };
    let filled = |name: &str, value: &Value| match value {
        Value::Null => String::new(),
        _ => format!("{name} {}", change::show(value)),
    };
    let (was, now) = (&item["was"], &item["now"]);
    if was.is_null() {
        return format!("{row} is new: {}", cells(now, &filled));
    }
    if now.is_null() {
        return format!("{row} is gone. It had {}", cells(was, &filled));
    }
    let moved = |name: &str, value: &Value| {
        format!(
            "{name} {} → {}",
            change::show(&was[name]),
            change::show(value)
        )
    };
    format!("{row} {}", cells(now, &moved))
}

fn print_history(out: &mut String, report: &Value) {
    const CHANGES: usize = 5;
    line!(out, "{}", title(report));
    let list = report["history"].as_array().map_or(&[][..], Vec::as_slice);
    if list.is_empty() {
        line!(out, "Nobody has decided anything yet.");
    }
    let skipped = list.len().saturating_sub(STEPS);
    if skipped > 0 {
        line!(out, "… {skipped} before this. Use --json for all.");
    }
    let empty = json!(Map::new());
    for item in &list[skipped..] {
        let kind = word(item, "kind");
        let place = match item["step"].as_u64() {
            Some(step) => format!("step {step}"),
            None => format!("after {}", item["after"]),
        };
        let when = match moment(&item["when"]) {
            when if when.is_empty() => when,
            when => format!("{when}  "),
        };
        let mut actor = change::clean(word(item, "actor"));
        if item["from"] == "cli" {
            actor += " in a terminal";
        }
        let mut label = change::clean(word(item, "label"));
        if let Some(detail) = item["detail"].as_str() {
            label += &format!(" · {}", change::clean(detail));
        }
        line!(
            out,
            "{place:<9} {when}{actor} · {}",
            match kind {
                "applied" | "forked" | "upgraded" => label,
                "undone" => format!("Undid: {label}"),
                "redone" => format!("Redid: {label}"),
                "refused" if item["fault"] == true => format!("{label} · failed"),
                _ => format!("{label} · {kind}"),
            }
        );
        let filled = item["filled"].as_str();
        if let Some(filled) = filled {
            line!(out, "          {}", change::clean(filled));
        }
        // Of a call that is the same, and a text in it can be very long.
        let called = filled.is_some() && item["label"] == item["action"];
        if item["action"].is_string() && !called {
            let args = if item["args"].is_null() {
                &empty
            } else {
                &item["args"]
            };
            line!(out, "          {}", change::call(&item["action"], args));
        }
        if let Some(said) = item["said"].as_str() {
            line!(out, "          “{}”", change::clean(said));
        }
        for text in [&item["error"], &item["reason"]] {
            if let Some(text) = text.as_str() {
                line!(out, "          {}", change::clean(text));
            }
        }
        let rows = item["rows"].as_array().map_or(&[][..], Vec::as_slice);
        for row in rows.iter().take(CHANGES) {
            line!(out, "          {}", changed(report, row));
        }
        if rows.len() > CHANGES {
            line!(out, "          … and {} more rows", rows.len() - CHANGES);
        }
    }
}
