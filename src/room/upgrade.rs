//! Change the program of a live session without rewriting its history.
//! Every past event stays bound to the program that produced it. An upgrade
//! is a link in the digest chain. It moves the current rows of each room to
//! the new program and withdraws pending drafts, since nobody reviewed them
//! against the new code.
use super::*;
use crate::{
    language::{Defaults, Definition, Fields, Kind, Program},
    runtime::{Cells, Record, calendar, written},
};
#[cfg(feature = "native")]
use std::sync::{Mutex, MutexGuard, PoisonError};

/// How to give existing rows a value for a new column.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fill {
    Value(Value),
    Copy(String),
    /// The first of these that is not none, for somebody who skipped releases.
    First(Vec<Fill>),
}

impl Fill {
    /// Every column it copies from.
    fn sources(&self) -> Vec<&String> {
        match self {
            Self::Value(_) => vec![],
            Self::Copy(source) => vec![source],
            Self::First(all) => all.iter().flat_map(Self::sources).collect(),
        }
    }

    fn values(&self) -> Vec<&Value> {
        match self {
            Self::Value(value) => vec![value],
            Self::Copy(_) => vec![],
            Self::First(all) => all.iter().flat_map(Self::values).collect(),
        }
    }

    /// What one row gets.
    fn pick(&self, table: &str, row: &Cells) -> Result<Value> {
        match self {
            Self::Value(value) => Ok(value.clone()),
            Self::Copy(source) => row
                .get(source)
                .cloned()
                .with_context(|| format!("{table} has no column {source} to copy.")),
            Self::First(all) => {
                for fill in all {
                    let value = fill.pick(table, row)?;
                    if !value.is_null() {
                        return Ok(value);
                    }
                }
                Ok(Value::Null)
            }
        }
    }

    /// The same, without anything that never gets its turn.
    #[cfg(feature = "native")]
    fn first(from: &Program, table: &str, all: Vec<Self>) -> Self {
        let mut found: Vec<Self> = vec![];
        for fill in all {
            if fill == Self::Value(Value::Null) || found.contains(&fill) {
                continue;
            }
            let last = match &fill {
                Self::Value(_) => true,
                Self::Copy(name) => !column(from, table, name).is_some_and(Kind::optional),
                Self::First(_) => false,
            };
            found.push(fill);
            if last {
                break;
            }
        }
        match found.len() {
            0 => Self::Value(Value::Null),
            1 => found.remove(0),
            _ => Self::First(found),
        }
    }
    /// What somebody typed: `@other_column`, `2026-07-31`, `14:05`, `none`, or
    /// a value as JSON.
    pub fn read(typed: &str) -> Result<Self> {
        if let Some(source) = typed.strip_prefix('@') {
            return Ok(Self::Copy(source.into()));
        }
        let moment = format!("{typed}:00");
        let value = if typed == "none" {
            Value::Null
        } else if calendar::read_moment(&moment).is_some() {
            moment.into()
        } else if calendar::typed(typed).is_some() {
            typed.into()
        } else {
            serde_json::from_str(typed).context(
                "Write a value such as 0, true, \"text\", 2026-01-31, 14:05 or none. Text needs its quotes",
            )?
        };
        Ok(Self::Value(value))
    }
}

/// Keyed by `table.column`.
pub type Fills = BTreeMap<String, Fill>;

/// One release of an app, and what rows from the release before it needed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    program: String,
    tables: BTreeMap<String, Fields>,
    types: BTreeMap<String, Definition>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    defaults: BTreeMap<String, Defaults>,
    #[serde(default, skip_serializing_if = "Fills::is_empty")]
    fills: Fills,
    #[serde(default, skip_serializing_if = "Names::is_empty")]
    drops: Names,
}

impl Release {
    pub fn new(app: &App, plan: &Plan) -> Result<Self> {
        Ok(Self {
            program: digest(&app.program)?,
            tables: app.program.tables.clone(),
            types: app.program.types.clone(),
            defaults: app.program.defaults.clone(),
            fills: plan.fills.clone(),
            drops: plan.drops.clone(),
        })
    }

    /// Only its tables. Nothing here can run.
    #[cfg(feature = "native")]
    fn tables(&self) -> Program {
        Program {
            tables: self.tables.clone(),
            types: self.types.clone(),
            defaults: self.defaults.clone(),
            ..Program::default()
        }
    }

    #[cfg(feature = "native")]
    fn plan(&self) -> Plan {
        Plan {
            fills: self.fills.clone(),
            drops: self.drops.clone(),
            ..Plan::default()
        }
    }
}

/// Everything a person decided about rows that differ between the programs.
/// The approval code covers all of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub fills: Fills,
    /// Tables and columns to leave behind. Earlier checkpoints still show them.
    pub drops: Names,
    /// Give up this customer's version. Named, so it never happens by accident.
    pub leave: Option<String>,
    /// Someone listed the capabilities, or chose a version that had them.
    pub grants_chosen: bool,
    /// The earlier version someone asked to go back to.
    pub returns: Option<usize>,
    /// The releases before this program, oldest first. The decisions above are
    /// for rows of the last one. People can come from any of them.
    pub earlier: Vec<Release>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Upgrade {
    /// The number of events decided before this program took over.
    pub after: usize,
    pub by: String,
    pub fills: Fills,
    #[serde(default, skip_serializing_if = "Names::is_empty")]
    pub drops: Names,
    /// Covers both programs as stored. Two customers can run equal programs,
    /// so a fingerprint does not show which file or rows a session had.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub images: Option<String>,
    /// The earlier version this goes back to. The first version is 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub returns: Option<usize>,
    pub digest: String,
    /// When it was, for a program that asks. The new page opened at this time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<Clock>,
    /// How many releases the package has had, if it says so. A session can
    /// skip some. It is stored beside this, where older versions of Frag
    /// aren't surprised by it.
    #[serde(skip)]
    pub number: Option<usize>,
}

/// Who brings a session to the release of a packaged app.
pub(super) const PACKAGE: &str = "Update";

impl Upgrade {
    pub fn plan(&self) -> Plan {
        Plan {
            fills: self.fills.clone(),
            drops: self.drops.clone(),
            ..Plan::default()
        }
    }
}

// An enum or struct can keep its name and still mean something else.
fn same(from: &Program, to: &Program, old: &Kind, new: &Kind) -> bool {
    old == new
        && match old {
            Kind::Vector(item) | Kind::Optional(item) => same(from, to, item, item),
            Kind::Named(name) => match (from.types.get(name), to.types.get(name)) {
                (Some(Definition::Struct(old)), Some(Definition::Struct(new))) => {
                    old == new && old.iter().all(|(_, kind)| same(from, to, kind, kind))
                }
                (old, new) => old == new,
            },
            _ => true,
        }
}

/// The values a column may hold, when there are only a few.
fn allowed(program: &Program, kind: &Kind) -> Option<Vec<String>> {
    match kind.inner() {
        Kind::Named(name) => match program.types.get(name) {
            Some(Definition::Enum(values)) => Some(values.iter().cloned().collect()),
            _ => None,
        },
        _ => None,
    }
}

/// What a column has in a new row, if the program says so.
fn default<'a>(program: &'a Program, key: &str) -> Option<&'a Value> {
    let (table, name) = key.split_once('.')?;
    program.defaults.get(table)?.get(name)
}

/// A value to suggest for a column when somebody has to choose one.
fn blank(program: &Program, key: &str, kind: &Kind) -> String {
    match default(program, key) {
        Some(value @ (Value::Null | Value::String(_))) => return written(value),
        Some(value) => return value.to_string(),
        None => {}
    }
    match kind {
        Kind::Text => "\"\"".into(),
        Kind::Bool => "false".into(),
        Kind::Vector(_) => "[]".into(),
        Kind::Revision => "1".into(),
        Kind::Named(_) => {
            allowed(program, kind).map_or("{}".into(), |values| json!(values.first()).to_string())
        }
        Kind::Int => "0".into(),
        Kind::Date => "2026-01-31".into(),
        Kind::Time => "09:00".into(),
        Kind::DateTime => "2026-01-31T09:00".into(),
        Kind::Optional(_) | Kind::Row(_) | Kind::Tally(_) | Kind::Nothing => "none".into(),
    }
}

/// Whether any value of one type could be one of another. Some may still not
/// fit, and only the rows show that.
#[cfg(feature = "native")]
fn could(from: &Program, to: &Program, old: &Kind, new: &Kind) -> bool {
    let text = |program: &Program, kind: &Kind| {
        matches!(kind, Kind::Text) || allowed(program, kind).is_some()
    };
    match (old, new) {
        // A column full of nothing fits, and one that can be empty can be full.
        (Kind::Optional(old), new) => could(from, to, old, new.inner()),
        (old, Kind::Optional(new)) => could(from, to, old, new),
        // What people wrote as text can be a date all along.
        (Kind::Text, new) if new.dated() => true,
        (old, Kind::Text) if old.dated() => true,
        (old, new) if old.dated() || new.dated() => old == new,
        (Kind::Bool, Kind::Bool)
        | (Kind::Int | Kind::Revision, Kind::Int | Kind::Revision)
        | (Kind::Vector(_), Kind::Vector(_)) => true,
        (Kind::Named(was), Kind::Named(now)) if !text(from, old) && !text(to, new) => {
            let (Some(Definition::Struct(was)), Some(Definition::Struct(now))) =
                (from.types.get(was), to.types.get(now))
            else {
                return false;
            };
            was.len() == now.len()
                && now.iter().all(|(name, new)| {
                    let old = was.iter().find(|(key, _)| key == name);
                    old.is_some_and(|(_, old)| could(from, to, old, new))
                })
        }
        _ => text(from, old) && text(to, new),
    }
}

fn column<'a>(program: &'a Program, table: &str, name: &str) -> Option<&'a Kind> {
    let fields = program.tables.get(table)?;
    fields
        .iter()
        .find_map(|(key, kind)| (key == name).then_some(kind))
}

/// Whether a column could be empty and can't be any more. What somebody says
/// about it is for the rows that have nothing there.
fn narrows(from: &Program, to: &Program, table: &str, name: &str) -> bool {
    let kinds = (column(from, table, name), column(to, table, name));
    matches!(kinds, (Some(old), Some(new)) if old.optional() && !new.optional())
}

/// Follow one column back through the releases it came from. `line` has each
/// program, `said` what each release after the first one answered, and `plans`
/// the part of it that rows of the one before needed. Where a row has none, the
/// next one counts, as releases on the way gave those rows something else.
/// Nothing if its table was new in one of them, as then there were no rows.
#[cfg(feature = "native")]
fn origin(
    line: &[&Program],
    said: &[Plan],
    plans: &[Plan],
    table: &str,
    name: &str,
) -> Option<Vec<Fill>> {
    // What a fill of one step means for the rows at the start.
    let before = |fill: &Fill, at: usize| match fill {
        Fill::Copy(source) => origin(line, &said[..at], &plans[..at], table, source),
        fill => Some(vec![fill.clone()]),
    };
    let mut name = name.to_owned();
    let mut rest: Vec<Fill> = vec![];
    // An answer for rows that are older than the release before it.
    let mut late: Option<(usize, &Fill, &Kind)> = None;
    for at in (0..plans.len()).rev() {
        let key = format!("{table}.{name}");
        let partly = narrows(line[at], line[at + 1], table, &name);
        match plans[at].fills.get(&key) {
            // Only rows that had nothing there got it.
            Some(fill) if partly && !plans[at].drops.contains(&key) => {
                rest.splice(0..0, before(fill, at)?);
            }
            Some(Fill::Copy(source)) => name.clone_from(source),
            Some(value) => {
                rest.insert(0, value.clone());
                return Some(rest);
            }
            None if late.is_none() && said[at].drops.contains(&key) => {
                let kind = column(line[at + 1], table, &name)?;
                late = said[at].fills.get(&key).map(|fill| (at, fill, kind));
            }
            None => {}
        }
        let old = column(line[at], table, &name)?;
        if let Some((step, fill, kind)) = late
            && !same(line[at], line[step + 1], old, kind)
        {
            let mut found = before(fill, step)?;
            found.append(&mut rest);
            return Some(found);
        }
    }
    rest.insert(0, Fill::Copy(name));
    Some(rest)
}

/// What rows have to lose and to get between two programs.
struct Gap<'a> {
    lost: Names,
    added: BTreeMap<String, &'a Kind>,
}

impl Gap<'_> {
    /// Lost columns that can be this new one under an old name. One that could
    /// not be empty before counts too.
    fn twins(&self, plan: &Plan, from: &Program, to: &Program, key: &str) -> Vec<String> {
        let (Some((table, _)), Some(kind)) = (key.split_once('.'), self.added.get(key)) else {
            return vec![];
        };
        let within = format!("{table}.");
        let copied = |name: &str| {
            plan.fills.iter().any(|(other, fill)| {
                other.starts_with(&within) && fill.sources().iter().any(|source| *source == name)
            })
        };
        let names = self.lost.iter().filter_map(|old| old.strip_prefix(&within));
        names
            .filter(|name| {
                let old = column(from, table, name);
                old.is_some_and(|old| {
                    same(from, to, old, kind) || same(from, to, old, kind.inner())
                })
            })
            .filter(|name| !copied(name))
            .map(str::to_owned)
            .collect()
    }

    /// Whether a new column has something to start with, next to so many old
    /// ones that went away that it hardly is one of them under a new name.
    fn starts(&self, to: &Program, key: &str) -> bool {
        let table = key.split_once('.').map_or("", |(table, _)| table);
        let gone = self.lost.iter().filter_map(|old| old.split_once('.'));
        let optional = self.added.get(key).is_some_and(|kind| kind.optional());
        (optional || default(to, key).is_some())
            && gone.filter(|(own, _)| *own == table).count() > 1
    }
}

impl Plan {
    /// A new column starts with its default, or with nothing if it can be
    /// empty, so nobody has to say so. It asks when that could lose a column
    /// that only has a new name.
    #[cfg(feature = "native")]
    pub(super) fn settled(&self, from: &Program, to: &Program) -> Self {
        let gap = self.gap(from, to);
        let mut plan = self.clone();
        for (key, kind) in &gap.added {
            let start = default(to, key).cloned();
            let start = start.or_else(|| kind.optional().then_some(Value::Null));
            if let Some(start) = start.filter(|_| gap.twins(self, from, to, key).is_empty()) {
                let fill = || Fill::Value(start);
                plan.fills.entry(key.clone()).or_insert_with(fill);
            }
        }
        plan
    }

    /// What rows of one earlier program need to become this one's. Whoever
    /// skipped releases needs what those decided too.
    #[cfg(feature = "native")]
    pub(super) fn needed(&self, from: &App, to: &App) -> Result<Self> {
        let own = digest(&from.program)?;
        let (from, to) = (&from.program, &to.program);
        if let Some(at) = self.earlier.iter().rposition(|step| step.program == own) {
            return self.through(at + 1, from, to);
        }
        // Somebody's own version has the tables of the release it is made for.
        let alike = |it: &Program| from.tables == it.tables && from.types == it.types;
        if alike(to) {
            return Ok(self.part(from, to, false));
        }
        let mut steps = self.earlier.iter();
        if let Some(at) = steps.rposition(|step| alike(&step.tables())) {
            return self.through(at + 1, from, to);
        }
        // It is older than the first release named here, or somebody's own.
        if let Some(first) = self.earlier.first() {
            let next = first.tables();
            let plan = first.plan().part(from, &next, false);
            if plan.check(from, &next).is_ok() && plan.typed(from, &next).is_ok() {
                return self.through(0, from, to);
            }
        }
        Ok(self.part(from, to, false))
    }

    /// What it comes to for rows of the release before this one, and which
    /// columns only get something where a row had nothing there.
    #[cfg(feature = "native")]
    pub fn next(&self, from: &App, to: &App) -> Result<(Self, Names)> {
        let plan = self.needed(from, to)?;
        let partial = plan.partial(&from.program, &to.program);
        Ok((plan, partial))
    }

    /// The releases from `start` on as one move. Their programs don't run, so
    /// a mistake in a page that somebody never had can't hold them back.
    #[cfg(feature = "native")]
    fn through(&self, start: usize, from: &Program, to: &Program) -> Result<Self> {
        let skipped = &self.earlier[start..];
        let tables: Vec<_> = skipped.iter().map(Release::tables).collect();
        let line: Vec<_> = [from].into_iter().chain(&tables).chain([to]).collect();
        let said = skipped.iter().map(Release::plan).chain([self.clone()]);
        let said: Vec<_> = said.collect();
        let steps = said.iter().zip(line.windows(2)).enumerate();
        let plans: Vec<_> = steps
            .map(|(at, (step, pair))| step.part(pair[0], pair[1], start + at > 0))
            .collect();
        plans[skipped.len()].check(line[skipped.len()], to)?;
        let mut plan = Self {
            fills: Fills::new(),
            drops: Names::new(),
            ..self.clone()
        };
        for (table, old) in from.tables.iter().filter(|it| !asks(it.0)) {
            let Some(new) = to.tables.get(table) else {
                plan.drops.insert(table.clone());
                continue;
            };
            // A release in between left its rows behind.
            if tables.iter().any(|step| !step.tables.contains_key(table)) {
                plan.drops.insert(format!("{table}.*"));
                continue;
            }
            for (name, _) in old {
                if column(to, table, name).is_none() {
                    plan.drops.insert(format!("{table}.{name}"));
                }
            }
            for (name, _) in new {
                let key = format!("{table}.{name}");
                let found = origin(&line, &said, &plans, table, name);
                let fill = found.map(|all| Fill::first(from, table, all));
                match fill.or_else(|| self.fills.get(&key).cloned()) {
                    Some(Fill::Copy(source)) if source == *name => {}
                    // The others keep what they have.
                    Some(Fill::First(mut all))
                        if all[0] == Fill::Copy(name.clone()) && narrows(from, to, table, name) =>
                    {
                        all.remove(0);
                        plan.fills.insert(key, Fill::first(from, table, all));
                    }
                    Some(fill) => {
                        // The old column of that name held something else.
                        if column(from, table, name).is_some() {
                            plan.drops.insert(key.clone());
                        }
                        plan.fills.insert(key, fill);
                    }
                    None => {}
                }
            }
        }
        Ok(plan)
    }

    /// Whether the rows of every earlier release have an answer for each
    /// column. Better to hear it now than from somebody who stayed behind.
    #[cfg(feature = "native")]
    pub fn covers(&self, to: &App) -> Result<()> {
        for at in (0..self.earlier.len()).rev() {
            let from = self.earlier[at].tables();
            let plan = self.through(at + 1, &from, &to.program)?;
            let skips = self.earlier.len() - 1 - at;
            let fits = plan.check(&from, &to.program);
            let fits = fits.and_then(|()| plan.typed(&from, &to.program));
            let fits = fits.and_then(|()| plan.filled(&from, &to.program));
            match skips {
                0 => fits?,
                1 => fits.context("Somebody who skipped one release cannot move to this one")?,
                _ => fits.with_context(|| {
                    format!("Somebody who skipped {skips} releases cannot move to this one")
                })?,
            }
        }
        Ok(())
    }

    /// The part that rows of one program need. People skip releases, so an
    /// update can bring an answer they have already used. If these are the
    /// rows it was written for, `meant` says so.
    #[cfg(feature = "native")]
    fn part(&self, from: &Program, to: &Program, meant: bool) -> Self {
        // An old name can go to another column of the same type. That one goes
        // away, or gets something else itself.
        let passed = |table: &str, key: &str| {
            let sources = self.fills.get(key).map(Fill::sources).unwrap_or_default();
            sources.into_iter().any(|source| {
                let other = format!("{table}.{source}");
                let moves = self.drops.contains(&other) && self.fills.contains_key(&other);
                other != key
                    && column(from, table, source).is_some()
                    && (column(to, table, source).is_none() || meant && moves)
            })
        };
        let mut plan = self.clone();
        plan.drops.retain(|key| {
            let Some((table, name)) = key.split_once('.') else {
                return [from, to].iter().any(|it| it.tables.contains_key(key));
            };
            match (column(from, table, name), column(to, table, name)) {
                (None, None) => false,
                // `check` refuses to leave behind what the new program has.
                (_, Some(_)) if !self.fills.contains_key(key) => true,
                (Some(old), Some(new)) => !same(from, to, old, new) || passed(table, key),
                (old, _) => old.is_some(),
            }
        });
        let drops = &plan.drops;
        plan.fills.retain(|key, _| {
            let Some((table, name)) = key.split_once('.') else {
                return true;
            };
            // `check` refuses one that the new program doesn't know.
            column(to, table, name).is_none()
                || from.tables.contains_key(table)
                    && (column(from, table, name).is_none()
                        || drops.contains(key)
                        || narrows(from, to, table, name))
        });
        plan.settled(from, to)
    }

    /// Refuse a misspelled column before anybody has the new program.
    pub fn fits(&self, image: &Image) -> Result<()> {
        let app = image.still()?;
        for key in self
            .drops
            .iter()
            .filter(|key| !self.fills.contains_key(*key))
        {
            let kept = match key.split_once('.') {
                Some((table, name)) => column(&app.program, table, name).is_some(),
                None => app.program.tables.contains_key(key),
            };
            ensure!(
                !kept,
                "{key} is not missing from the new program. Remove --drop {key}."
            );
        }
        for key in self.fills.keys() {
            let known = key.split_once('.');
            let known = known.and_then(|(table, name)| column(&app.program, table, name));
            known.with_context(|| format!("This program has no column {key} to fill."))?;
        }
        self.values(&app.program)
    }

    /// Refuse a value of another type before it goes into every row.
    pub(super) fn values(&self, to: &Program) -> Result<()> {
        for (key, fill) in &self.fills {
            let known = key.split_once('.');
            let known = known.and_then(|(table, name)| column(to, table, name));
            let Some(kind) = known else {
                continue;
            };
            let mut values = fill.values().into_iter();
            let Some(value) = values.find(|value| !kind.accepts(to, value)) else {
                continue;
            };
            let write = match kind.inner() {
                Kind::Text => format!("Text needs quotes, as in --fill '{key}=\"none\"'."),
                _ => format!("Write it as in --fill '{key}={}'.", blank(to, key, kind)),
            };
            bail!("{key} can't be {}. {write}", written(value));
        }
        Ok(())
    }

    /// The ones that only go into rows with nothing there.
    #[cfg(feature = "native")]
    pub(super) fn partial(&self, from: &Program, to: &Program) -> Names {
        let keys = self.fills.keys().filter(|key| !self.drops.contains(*key));
        let partial = keys.filter(|key| {
            let known = key.split_once('.');
            known.is_some_and(|(table, name)| narrows(from, to, table, name))
        });
        partial.cloned().collect()
    }

    /// Everything it has an answer for.
    pub fn keys(&self) -> Names {
        self.fills.keys().chain(&self.drops).cloned().collect()
    }

    /// Refuse a column where no old value can ever fit. Without this, everybody
    /// with a row would stay behind. A session on disk goes by its rows.
    #[cfg(feature = "native")]
    fn typed(&self, from: &Program, to: &Program) -> Result<()> {
        let (mut problem, mut hints) = (vec![], vec![]);
        for (table, fields) in to.tables.iter().filter(|it| !asks(it.0)) {
            if self.drops.contains(&format!("{table}.*")) {
                continue;
            }
            for (name, kind) in fields {
                let key = format!("{table}.{name}");
                let partly = narrows(from, to, table, name) && !self.drops.contains(&key);
                let fill = self.fills.get(&key);
                let own = (partly || fill.is_none()).then_some(name);
                let sources = fill.map(Fill::sources).unwrap_or_default();
                let mut sources = own.into_iter().chain(sources);
                let Some(source) = sources.find(|source| {
                    column(from, table, source).is_some_and(|old| !could(from, to, old, kind))
                }) else {
                    continue;
                };
                let drop = match column(from, table, name) {
                    Some(_) => format!("--drop {key} "),
                    None => String::new(),
                };
                problem.push(if source == name {
                    format!("{key} has another type now, so no old value fits.")
                } else {
                    format!("No value of {table}.{source} fits {key}.")
                });
                hints.push(format!("{drop}--fill '{key}={}'", blank(to, &key, kind)));
            }
        }
        ensure!(
            hints.is_empty(),
            "{} Say what existing rows get with {}.",
            problem.join(" "),
            hints.join(" ")
        );
        Ok(())
    }

    /// Somebody can have a row with nothing in a column that now needs a value.
    #[cfg(feature = "native")]
    fn filled(&self, from: &Program, to: &Program) -> Result<()> {
        let (mut empty, mut hints) = (vec![], vec![]);
        for (table, fields) in to.tables.iter().filter(|it| !asks(it.0)) {
            if self.drops.contains(&format!("{table}.*")) {
                continue;
            }
            for (name, kind) in fields.iter().filter(|(_, kind)| !kind.optional()) {
                let key = format!("{table}.{name}");
                let can = |name: &str| column(from, table, name).is_some_and(Kind::optional);
                match self.fills.get(&key) {
                    None if !narrows(from, to, table, name) => continue,
                    None => {}
                    // One of them always has something.
                    Some(fill) => {
                        let sources = fill.sources();
                        if !fill.values().is_empty() || sources.iter().any(|name| !can(name)) {
                            continue;
                        }
                        if let Some(source) = sources.first().filter(|_| !can(name)) {
                            bail!(
                                "Somebody can have none in {table}.{source}, and {key} needs a value. Let {key} be a {kind:?}? in this release. The next one can need it, with --fill '{key}={}'.",
                                blank(to, &key, kind)
                            );
                        }
                    }
                }
                hints.push(format!("--fill '{key}={}'", blank(to, &key, kind)));
                empty.push(key);
            }
        }
        ensure!(
            hints.is_empty(),
            "Somebody can have none in {}, and the new program needs a value. Say what those rows get with {}. The others keep what they have.",
            empty.join(" or "),
            hints.join(" ")
        );
        Ok(())
    }

    /// What a fuse waits for moves on its own, so nobody has to say how.
    fn gap<'a>(&self, from: &Program, to: &'a Program) -> Gap<'a> {
        let mut lost = Names::new();
        let mut added = BTreeMap::new();
        let again = |table: &str| self.drops.contains(&format!("{table}.*"));
        for (table, fields) in from.tables.iter().filter(|it| !asks(it.0)) {
            if !to.tables.contains_key(table) {
                lost.insert(table.clone());
                continue;
            }
            if again(table) {
                lost.insert(format!("{table}.*"));
                continue;
            }
            for (name, kind) in fields {
                let key = format!("{table}.{name}");
                match column(to, table, name) {
                    None => drop(lost.insert(key)),
                    // A column can change its type only by losing its values. One
                    // that was renamed can leave its old name to another.
                    Some(next)
                        if self.drops.contains(&key)
                            && (self.fills.contains_key(&key) || !same(from, to, kind, next)) =>
                    {
                        lost.insert(key.clone());
                        added.insert(key, next);
                    }
                    Some(_) => {}
                }
            }
        }
        for (table, fields) in to.tables.iter().filter(|it| !asks(it.0)) {
            if from.tables.contains_key(table) && !again(table) {
                for (name, kind) in fields {
                    if column(from, table, name).is_none() {
                        added.insert(format!("{table}.{name}"), kind);
                    }
                }
            }
        }
        Gap { lost, added }
    }

    /// Name every table and column that needs a decision, in one message.
    pub(super) fn check(&self, from: &Program, to: &Program) -> Result<()> {
        let gap = self.gap(from, to);
        let Gap { lost, added } = &gap;
        for key in &self.drops {
            ensure!(
                lost.contains(key),
                "{key} is not missing from the new program. Remove --drop {key}."
            );
        }
        for (key, fill) in &self.fills {
            let known = key.split_once('.');
            let partly = known.is_some_and(|(table, name)| narrows(from, to, table, name));
            ensure!(
                partly || added.contains_key(key),
                "{key} is not a new column on an existing table."
            );
            for source in fill.sources() {
                let table = known.map_or("", |(table, _)| table);
                ensure!(
                    column(from, table, source).is_some(),
                    "{table} has no column {source} to copy."
                );
            }
        }
        // A lost column of the same type is often the new one's old name.
        let twins = |key: &str| gap.twins(self, from, to, key);
        let mut hints = vec![];
        let mut problem = vec![];
        let undecided: Vec<_> = lost.difference(&self.drops).cloned().collect();
        if !undecided.is_empty() {
            problem.push(format!(
                "The new program has no {}. Earlier checkpoints keep the values.",
                undecided.join(" or ")
            ));
            hints.extend(undecided.iter().map(|key| format!("--drop {key}")));
        }
        let empty: Vec<_> = added
            .iter()
            .filter(|(key, _)| !self.fills.contains_key(*key))
            .collect();
        if !empty.is_empty() {
            problem.push("The new program adds columns. Say what existing rows get.".into());
        }
        if empty.iter().any(|(key, _)| twins(key).is_empty()) {
            problem.push("Use --fill TABLE.COLUMN=@OTHER to copy a column.".into());
        }
        for (key, kind) in &empty {
            if let Some(values) = allowed(to, kind) {
                problem.push(format!("{key} can be {}.", values.join(", ")));
            }
            let blank = format!("--fill '{key}={}'", blank(to, key, kind));
            let found = twins(key);
            let copies: Vec<_> = found
                .iter()
                .map(|it| format!("--fill {key}=@{it}"))
                .collect();
            if !found.is_empty() {
                let table = key.split_once('.').map_or("", |(table, _)| table);
                let names: Vec<_> = found.iter().map(|it| format!("{table}.{it}")).collect();
                problem.push(format!(
                    "{key} could be {} under a new name. Use {} to keep what is there, or {blank} to start without it.",
                    names.join(" or "),
                    copies.join(" or ")
                ));
            }
            let rival = |other: &str| twins(other).iter().any(|it| found.contains(it));
            let rivals = empty.iter().filter(|(other, _)| rival(other)).count();
            hints.push(match &copies[..] {
                [copy] if rivals == 1 && !gap.starts(to, key) => copy.clone(),
                _ => blank,
            });
        }
        ensure!(
            hints.is_empty(),
            "{} Add {}.",
            problem.join(" "),
            hints.join(" ")
        );
        Ok(())
    }
}

/// Move one state to the next program. Pure, so a fork of an old checkpoint
/// and a replay on another machine always reach the same rows. A rewritten
/// row gets `version`. A rehearsal passes none, to keep reads comparable.
pub(super) fn migrate(
    from: &App,
    to: &App,
    plan: &Plan,
    state: &State,
    version: Option<i64>,
) -> Result<State> {
    let mut next = State::new();
    for name in to.program.tables.keys() {
        let again = plan.drops.contains(&format!("{name}.*"));
        let Some(table) = state.get(name).filter(|_| !again) else {
            // A new table begins with the rows in the new program's seed.
            next.insert(name.clone(), to.seed[name].clone());
            continue;
        };
        let mut rows = table.clone();
        if asks(name) {
            for (id, before) in table {
                match go_on(to, name, before, version) {
                    Some(record) if Arc::ptr_eq(&record.fields, &before.fields) => {}
                    Some(record) => rows.insert_mut(*id, record),
                    None => drop(rows.delete(*id)),
                }
            }
            next.insert(name.clone(), rows);
            continue;
        }
        for (id, before) in table {
            let record = migrate_row(from, to, plan, (name, *id, before), version)?;
            // What stays as it is stays shared with all the steps before it.
            if !Arc::ptr_eq(&record.fields, &before.fields) {
                rows.insert_mut(*id, record);
            }
        }
        next.insert(name.clone(), rows);
    }
    next.clock.clone_from(&state.clock);
    next.me.clone_from(&state.me);
    Ok(next)
}

/// Whether this has what a fuse waits for, such as `assign.approve`. No other
/// table has a dot in its name.
pub(super) fn asks(table: &str) -> bool {
    table.contains('.')
}

/// The same question in another version. It is gone if its fuse can't go on.
fn go_on(to: &App, table: &str, before: &Record, version: Option<i64>) -> Option<Record> {
    let fields = to.program.moved_question(table, &before.fields)?;
    let mut record = before.clone();
    if fields != *before.fields {
        record.fields = Arc::new(fields);
        record.version = version.unwrap_or(record.version);
    }
    Some(record)
}

/// How many questions nobody can answer after this, by what they are.
#[cfg(feature = "native")]
pub(super) fn unanswered<'a>(
    to: &App,
    rooms: impl Iterator<Item = &'a State>,
) -> BTreeMap<String, usize> {
    let mut gone = BTreeMap::new();
    for state in rooms {
        for (table, rows) in state.iter().filter(|it| asks(it.0)) {
            let lost = rows
                .iter()
                .filter(|(_, row)| go_on(to, table, row, None).is_none());
            let lost = lost.count();
            if lost > 0 {
                *gone.entry(table.clone()).or_default() += lost;
            }
        }
    }
    gone
}

fn migrate_row(
    from: &App,
    to: &App,
    plan: &Plan,
    (name, id, before): (&str, i64, &Record),
    version: Option<i64>,
) -> Result<Record> {
    let fields = &to.program.tables[name];
    let mut record = before.clone();
    for (column, _) in &from.program.tables[name] {
        let key = format!("{name}.{column}");
        if plan.drops.contains(&key) {
            record.fields_mut().remove(column);
        }
    }
    for (column, _) in fields {
        let key = format!("{name}.{column}");
        let has = before.fields.get(column).is_some_and(|it| !it.is_null());
        if has && !plan.drops.contains(&key) {
            continue;
        }
        let Some(fill) = plan.fills.get(&key) else {
            continue;
        };
        let value = fill.pick(name, &before.fields)?;
        record.fields_mut().insert(column.clone(), value);
    }
    if let Some(version) = version
        && record.fields != before.fields
    {
        record.version = version;
    }
    for field in fields {
        misfit(from, to, plan, (name, id), field, &record.fields)?;
    }
    to.program
        .validate(fields, &*record.fields)
        .with_context(|| format!("{name} #{id} does not fit the new program"))?;
    Ok(record)
}

/// Moves one state after the other to the next program, as a rehearsal does.
/// Most rows are the same each time, and they end up as they did before.
#[cfg(feature = "native")]
pub(super) struct Mover<'a> {
    from: &'a App,
    to: &'a App,
    plan: Cow<'a, Plan>,
    last: Mutex<Moved>,
}

/// The last state that moved, before and after.
#[cfg(feature = "native")]
pub(super) type Moved = Option<(State, State)>;

#[cfg(feature = "native")]
impl<'a> Mover<'a> {
    pub fn new(from: &'a App, to: &'a App, plan: Cow<'a, Plan>) -> Self {
        Self {
            from,
            to,
            plan,
            last: Mutex::default(),
        }
    }

    fn last(&self) -> MutexGuard<'_, Moved> {
        self.last.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How far this one is, for another one to start from there.
    pub fn moved(&self) -> Moved {
        self.last().clone()
    }

    pub fn resume(&self, moved: Moved) {
        *self.last() = moved;
    }

    pub fn migrate(&self, state: &State) -> Result<State> {
        let (from, to, plan) = (self.from, self.to, &*self.plan);
        let mut last = self.last();
        let next = match last.take() {
            None => migrate(from, to, plan, state, None)?,
            Some((before, mut next)) => {
                for (name, rows) in next.iter_mut() {
                    let again = plan.drops.contains(&format!("{name}.*"));
                    let Some(table) = state.get(name).filter(|_| !again) else {
                        continue;
                    };
                    for id in table.apart(&before[name]) {
                        let row = table.get(&id);
                        if asks(name) {
                            rows.put(id, row.and_then(|row| go_on(to, name, row, None)));
                            continue;
                        }
                        let row = row.map(|row| migrate_row(from, to, plan, (name, id, row), None));
                        rows.put(id, row.transpose()?);
                    }
                    rows.resume(table.last());
                }
                next.clock.clone_from(&state.clock);
                next.me.clone_from(&state.me);
                next
            }
        };
        *last = Some((state.clone(), next.clone()));
        Ok(next)
    }
}

/// A value that the new program has no place for.
#[derive(Debug)]
pub(super) struct Misfit {
    text: String,
    /// The same without anything that somebody wrote.
    #[cfg_attr(not(feature = "native"), allow(dead_code))]
    pub plain: String,
}

impl std::fmt::Display for Misfit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}
impl std::error::Error for Misfit {}

/// Say which value no longer fits, and what can be done about it.
fn misfit(
    from: &App,
    to: &App,
    plan: &Plan,
    (table, id): (&str, i64),
    (name, kind): &(String, Kind),
    row: &Cells,
) -> Result<()> {
    let Some(value) = row
        .get(name)
        .filter(|value| !kind.accepts(&to.program, value))
    else {
        return Ok(());
    };
    let key = format!("{table}.{name}");
    let sources = plan.fills.get(&key).map(Fill::sources).unwrap_or_default();
    let source = sources.first().copied().unwrap_or(name);
    let drop = match column(&from.program, table, name) {
        Some(_) => format!("--drop {key} "),
        None => String::new(),
    };
    // Only the old program's own words may leave this computer. A fill can be
    // for a part of the rows, so this goes by the value and not by its column.
    let word = from.program.types.values().any(
        |kind| matches!(kind, Definition::Enum(words) if words.iter().any(|word| value == word.as_str())),
    );
    let (text, plain) = match allowed(&to.program, kind) {
        Some(values) if !value.is_null() => {
            let known = values.join(", ");
            (
                format!(
                    "{table} #{id} has {name} {value}, and the new program only knows {known}. Keep the old value in the new program, or give every row the same one with {drop}--fill '{key}={}'.",
                    json!(values.first())
                ),
                if word {
                    format!("{key} can be {value}, and the new program only knows {known}.")
                } else {
                    format!("{key} has a value that is none of {known}.")
                },
            )
        }
        _ => {
            let give = format!("--fill '{key}={}'", blank(&to.program, &key, kind));
            let (text, plain) = if value.is_null() {
                let which = if drop.is_empty() {
                    "every row the same one"
                } else {
                    "one to every row that has none"
                };
                (
                    format!(
                        "{table} #{id} has no {source}, and the new program needs one. Give it one in the app first, keep {key} optional, or give {which} with {give}."
                    ),
                    format!("{key} is empty in some rows, and the new program needs a value."),
                )
            } else {
                (
                    format!(
                        "{table} #{id} has {name} {}, which no longer fits. Give the new column another name to keep the old values, or replace it in every row with {drop}{give}.",
                        written(value)
                    ),
                    format!("{key} has a value that no longer fits."),
                )
            };
            (text, plain)
        }
    };
    Err(Misfit { text, plain }.into())
}

impl Journal {
    /// The program that produced a checkpoint.
    pub(super) fn app_at<'a>(&'a self, current: &'a App, snapshot: &Snapshot) -> &'a App {
        self.past.get(snapshot.era).map_or(current, AsRef::as_ref)
    }

    /// Bring an older checkpoint up to the current program, to fork from it.
    pub(super) fn modernize(
        &self,
        current: &App,
        version: Option<i64>,
        base: &Snapshot,
    ) -> Result<Snapshot> {
        let mut next = base.clone();
        for era in base.era..self.past.len() {
            let to = self.past.get(era + 1).map_or(current, AsRef::as_ref);
            next.state = migrate(
                &self.past[era],
                to,
                &self.upgrades[era].plan(),
                &next.state,
                version,
            )?;
            next.pending.clear();
        }
        next.era = self.past.len();
        Ok(next)
    }

    /// Moves between hosts and program comparisons read a single version.
    #[cfg(feature = "native")]
    pub(super) fn single_version(&self) -> Result<()> {
        ensure!(
            self.upgrades.is_empty(),
            "This session has been upgraded. This command reads sessions with one version of the app."
        );
        Ok(())
    }

    pub(super) fn upgrade_digest(&self, from: &App, to: &App, link: &Upgrade) -> Result<String> {
        let base = (
            "shrapnel.upgrade/1",
            self.last_hash(from),
            self.len(),
            &to.fingerprint,
            &link.by,
            &link.fills,
        );
        let covered = match &link.images {
            Some(images) => digest(&(base, &link.drops, images, link.returns)),
            None if link.drops.is_empty() => digest(&base),
            None => digest(&(base, &link.drops)),
        }?;
        match &link.clock {
            Some(clock) => digest(&(covered, clock)),
            None => Ok(covered),
        }
    }

    /// Append an upgrade. Nothing changes unless every room can move.
    pub(super) fn upgrade(
        &mut self,
        from: Arc<App>,
        to: &App,
        link: &Upgrade,
        limited: bool,
    ) -> Result<()> {
        let (by, plan) = (link.by.as_str(), &link.plan());
        ensure!(is_person(by), "Invalid name for the person upgrading.");
        ensure!(
            from.program.workspace == to.program.workspace,
            "The new program is a different workspace."
        );
        plan.check(&from.program, &to.program)?;
        let clock = to.when(link.clock.as_ref())?;
        ensure!(clock == link.clock, "An upgrade has the wrong clock.");
        let digest = self.upgrade_digest(&from, to, link)?;
        ensure!(
            link.returns
                .is_none_or(|n| (1..=self.past.len()).contains(&n)),
            "This session has no such earlier version."
        );
        let returns = if link.images.is_some() {
            link.returns
        } else {
            // A link from before versions were named goes by the program alone.
            let mut past = self.past.iter();
            let found = past.position(|old| old.fingerprint == to.fingerprint);
            found.map(|index| index + 1)
        };
        let label = match returns {
            Some(1) => "Returned the app to its original version".to_owned(),
            Some(version) => format!("Returned the app to version {version}"),
            None if by == PACKAGE => match link.number {
                Some(number) => format!("The app was updated to version {number}"),
                None => "The app was updated".into(),
            },
            None => format!("Updated the app to version {}", self.past.len() + 2),
        };
        let mut frames = Vec::new();
        for (name, room) in &self.rooms {
            let at = room.revision() + 1;
            let head = room.snapshot(at - 1)?;
            let mut state = migrate(&from, to, plan, &head.state, Some(at as i64 + 1))
                .with_context(|| format!("Room {name} cannot be upgraded"))?;
            state.clock.clone_from(&clock);
            state.limited = limited;
            state.me = to.who(SOMEBODY);
            for role in EVERYONE {
                to.screen(&state, role, false).with_context(|| {
                    format!("The new screen cannot open room {name} for the {role:?} role")
                })?;
            }
            // A replay has nobody waiting for it to open.
            let known = room.stamps(0, at).into_iter().map(|stamp| &stamp.actor);
            let known = known.filter(|_| limited && to.program.uses_me);
            let known: BTreeMap<_, _> = known.map(|actor| (&actor.id, actor.role)).collect();
            for (id, role) in known {
                state.me = to.who(id);
                to.screen(&state, role, false)
                    .with_context(|| format!("The new screen cannot open room {name} for {id}"))?;
            }
            state.me = None;
            state.limited = false;
            frames.push(Arc::new(Snapshot {
                state,
                pending: vec![],
                era: self.past.len() + 1,
                way: way::Way::default(),
                stamp: Some(Stamp {
                    at,
                    actor: Actor {
                        id: by.into(),
                        role: Role::Reviewer,
                    },
                    kind: "upgraded".into(),
                    label: label.clone(),
                    proposal: None,
                    reason: None,
                    note: Note {
                        when: clock.as_ref().map(|clock| clock.now.clone()),
                        ..Note::default()
                    },
                }),
            }));
        }
        for (room, frame) in self.rooms.values_mut().zip(frames) {
            room.frames.push(frame);
        }
        self.upgrades.push(Upgrade {
            after: self.len(),
            digest: digest.clone(),
            ..link.clone()
        });
        self.past.push(from);
        self.tip = Some(digest);
        Ok(())
    }
}
