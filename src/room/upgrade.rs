//! Change the program of a live session without rewriting its history.
//! Every past event stays bound to the program that produced it. An upgrade
//! is a link in the digest chain. It moves the current rows of each room to
//! the new program and withdraws pending drafts, since nobody reviewed them
//! against the new code.
use super::*;
use crate::language::{Definition, Fields, Kind, Program};

/// How to give existing rows a value for a new column.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fill {
    Value(Value),
    Copy(String),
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
}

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
            Kind::Vector(item) => same(from, to, item, item),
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
    match kind {
        Kind::Named(name) => match program.types.get(name) {
            Some(Definition::Enum(values)) => Some(values.iter().cloned().collect()),
            _ => None,
        },
        _ => None,
    }
}

/// A value to suggest when somebody has to choose one.
fn blank(program: &Program, kind: &Kind) -> String {
    match kind {
        Kind::Text => "\"\"".into(),
        Kind::Bool => "false".into(),
        Kind::Vector(_) => "[]".into(),
        Kind::Revision => "1".into(),
        Kind::Named(_) => {
            allowed(program, kind).map_or("{}".into(), |values| json!(values.first()).to_string())
        }
        Kind::Int => "0".into(),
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

/// Follow one column back through the releases it came from. `line` has each
/// program, `said` what each release after the first one answered, and `plans`
/// the part of it that rows of the one before needed. Nothing if its table was
/// new in one of them, as then there were no rows to fill.
#[cfg(feature = "native")]
fn origin(
    line: &[&Program],
    said: &[Plan],
    plans: &[Plan],
    table: &str,
    name: &str,
) -> Option<Fill> {
    let mut name = name.to_owned();
    // An answer for rows that are older than the release before it.
    let mut late: Option<(usize, &Fill, &Kind)> = None;
    for at in (0..plans.len()).rev() {
        let key = format!("{table}.{name}");
        match plans[at].fills.get(&key) {
            Some(Fill::Copy(source)) => name.clone_from(source),
            Some(value) => return Some(value.clone()),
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
            return match fill {
                Fill::Copy(source) => origin(line, &said[..step], &plans[..step], table, source),
                value => Some(value.clone()),
            };
        }
    }
    Some(Fill::Copy(name))
}

impl Plan {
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
            return Ok(self.part(from, to));
        }
        let mut steps = self.earlier.iter();
        if let Some(at) = steps.rposition(|step| alike(&step.tables())) {
            return self.through(at + 1, from, to);
        }
        // It is older than the first release named here, or somebody's own.
        if let Some(first) = self.earlier.first() {
            let next = first.tables();
            let plan = first.plan().part(from, &next);
            if plan.check(from, &next).is_ok() && plan.typed(from, &next).is_ok() {
                return self.through(0, from, to);
            }
        }
        Ok(self.part(from, to))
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
        let steps = said.iter().zip(line.windows(2));
        let plans: Vec<_> = steps
            .map(|(step, pair)| step.part(pair[0], pair[1]))
            .collect();
        plans[skipped.len()].check(line[skipped.len()], to)?;
        let mut plan = Self {
            fills: Fills::new(),
            drops: Names::new(),
            ..self.clone()
        };
        for (table, old) in &from.tables {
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
                let fill = origin(&line, &said, &plans, table, name);
                match fill.or_else(|| self.fills.get(&key).cloned()) {
                    Some(Fill::Copy(source)) if source == *name => {}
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
    /// update can bring an answer they have already used.
    #[cfg(feature = "native")]
    fn part(&self, from: &Program, to: &Program) -> Self {
        let mut plan = self.clone();
        plan.drops.retain(|key| {
            let Some((table, name)) = key.split_once('.') else {
                return [from, to].iter().any(|it| it.tables.contains_key(key));
            };
            match (column(from, table, name), column(to, table, name)) {
                (None, None) => false,
                // `check` refuses to leave behind what the new program has.
                (_, Some(_)) if !self.fills.contains_key(key) => true,
                (Some(old), Some(new)) => !same(from, to, old, new),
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
                    && (column(from, table, name).is_none() || drops.contains(key))
        });
        plan
    }

    /// Refuse a misspelled column before anybody has the new program.
    pub fn fits(&self, image: &Image) -> Result<()> {
        let app = image.compile()?;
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
        for (key, fill) in &self.fills {
            let known = key
                .split_once('.')
                .and_then(|(table, name)| column(&app.program, table, name));
            let kind =
                known.with_context(|| format!("This program has no column {key} to fill."))?;
            if let Fill::Value(value) = fill {
                ensure!(
                    kind.accepts(&app.program, value),
                    "{key} can't be {value}. Text needs quotes, as in --fill '{key}=\"none\"'."
                );
            }
        }
        Ok(())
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
        for (table, fields) in &to.tables {
            if self.drops.contains(&format!("{table}.*")) {
                continue;
            }
            for (name, kind) in fields {
                let key = format!("{table}.{name}");
                let source = match self.fills.get(&key) {
                    Some(Fill::Value(_)) => continue,
                    Some(Fill::Copy(source)) => source,
                    None => name,
                };
                if column(from, table, source).is_none_or(|old| could(from, to, old, kind)) {
                    continue;
                }
                let drop = match column(from, table, name) {
                    Some(_) => format!("--drop {key} "),
                    None => String::new(),
                };
                problem.push(if source == name {
                    format!("{key} has another type now, so no old value fits.")
                } else {
                    format!("No value of {table}.{source} fits {key}.")
                });
                hints.push(format!("{drop}--fill '{key}={}'", blank(to, kind)));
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

    /// Name every table and column that needs a decision, in one message.
    pub(super) fn check(&self, from: &Program, to: &Program) -> Result<()> {
        let mut lost = Names::new();
        let mut added = BTreeMap::new();
        let again = |table: &str| self.drops.contains(&format!("{table}.*"));
        for (table, fields) in &from.tables {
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
        for (table, fields) in &to.tables {
            if from.tables.contains_key(table) && !again(table) {
                for (name, kind) in fields {
                    if column(from, table, name).is_none() {
                        added.insert(format!("{table}.{name}"), kind);
                    }
                }
            }
        }
        for key in &self.drops {
            ensure!(
                lost.contains(key),
                "{key} is not missing from the new program. Remove --drop {key}."
            );
        }
        for (key, fill) in &self.fills {
            ensure!(
                added.contains_key(key),
                "{key} is not a new column on an existing table."
            );
            if let (Some((table, _)), Fill::Copy(source)) = (key.split_once('.'), fill) {
                ensure!(
                    column(from, table, source).is_some(),
                    "{table} has no column {source} to copy."
                );
            }
        }
        // A lost column of the same type is often the new one's old name.
        let twins = |key: &str, kind: &Kind| -> Vec<&str> {
            let Some((table, _)) = key.split_once('.') else {
                return vec![];
            };
            lost.iter()
                .filter_map(|old| old.strip_prefix(table)?.strip_prefix('.'))
                .filter(|name| {
                    column(from, table, name).is_some_and(|old| same(from, to, old, kind))
                })
                .filter(|name| {
                    !self.fills.iter().any(|(other, fill)| {
                        other.starts_with(&format!("{table}."))
                            && matches!(fill, Fill::Copy(source) if source == name)
                    })
                })
                .collect()
        };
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
            problem.push(
                "The new program adds columns. Say what existing rows get. Use --fill TABLE.COLUMN=@OTHER to copy a column."
                    .into(),
            );
        }
        for (key, kind) in &empty {
            if let Some(values) = allowed(to, kind) {
                problem.push(format!("{key} can be {}.", values.join(", ")));
            }
            let blank = blank(to, kind);
            let rivals = empty
                .iter()
                .filter(|(other, also)| also == kind && !twins(other, also).is_empty())
                .count();
            match twins(key, kind)[..] {
                [old] if rivals == 1 => {
                    problem.push(format!(
                        "{key} may be {old} under a new name, so this copies its values. Use {key}={blank} to start without them."
                    ));
                    hints.push(format!("--fill {key}=@{old}"));
                }
                [] => hints.push(format!("--fill '{key}={blank}'")),
                ref several => {
                    let copies: Vec<_> = several.iter().map(|old| format!("@{old}")).collect();
                    problem.push(format!(
                        "If {key} is an old column under a new name, use {} to keep its values.",
                        copies.join(" or ")
                    ));
                    hints.push(format!("--fill '{key}={blank}'"));
                }
            }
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
    for (name, fields) in &to.program.tables {
        let again = plan.drops.contains(&format!("{name}.*"));
        let Some(table) = state.get(name).filter(|_| !again) else {
            // A new table begins with the rows in the new program's seed.
            next.insert(name.clone(), to.seed[name].clone());
            continue;
        };
        let mut rows = table.clone();
        let old = &from.program.tables[name];
        for (id, before) in table {
            let mut record = before.clone();
            for (column, _) in old {
                let key = format!("{name}.{column}");
                if plan.drops.contains(&key) {
                    record.fields_mut().remove(column);
                }
            }
            for (column, _) in fields {
                let value = match plan.fills.get(&format!("{name}.{column}")) {
                    Some(Fill::Value(value)) => value.clone(),
                    Some(Fill::Copy(source)) => before
                        .fields
                        .get(source)
                        .with_context(|| format!("{name} has no column {source} to copy."))?
                        .clone(),
                    None => continue,
                };
                record.fields_mut().insert(column.clone(), value);
            }
            if let Some(version) = version
                && record.fields != before.fields
            {
                record.version = version;
            }
            for field in fields {
                misfit(from, to, plan, (name, *id), field, &record.fields)?;
            }
            to.program
                .validate(fields, &record.fields)
                .with_context(|| format!("{name} #{id} does not fit the new program"))?;
            rows.insert_mut(*id, record);
        }
        next.insert(name.clone(), rows);
    }
    Ok(next)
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
    row: &Row,
) -> Result<()> {
    let Some(value) = row
        .get(name)
        .filter(|value| !kind.accepts(&to.program, value))
    else {
        return Ok(());
    };
    let key = format!("{table}.{name}");
    let source = match plan.fills.get(&key) {
        Some(Fill::Copy(source)) => source,
        _ => name,
    };
    // Only the old program's own words may leave this computer.
    let word = column(&from.program, table, source)
        .is_some_and(|kind| allowed(&from.program, kind).is_some());
    let (text, plain) = match allowed(&to.program, kind) {
        Some(values) => {
            let known = values.join(", ");
            (
                format!(
                    "{table} #{id} has {name} {value}, and the new program only knows {known}. Keep the old value in the new program, or give every row the same one with --drop {key} --fill '{key}={}'.",
                    json!(values.first())
                ),
                if word {
                    format!("{key} can be {value}, and the new program only knows {known}.")
                } else {
                    format!("{key} has a value that is none of {known}.")
                },
            )
        }
        None => (
            format!(
                "{table} #{id} has {name} {value}, which no longer fits. Replace it in every row with --drop {key} --fill {key}=VALUE."
            ),
            format!("{key} has a value that no longer fits."),
        ),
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
        match &link.images {
            Some(images) => digest(&(base, &link.drops, images, link.returns)),
            None if link.drops.is_empty() => digest(&base),
            None => digest(&(base, &link.drops)),
        }
    }

    /// Append an upgrade. Nothing changes unless every room can move.
    pub(super) fn upgrade(&mut self, from: Arc<App>, to: &App, link: &Upgrade) -> Result<()> {
        let (by, plan) = (link.by.as_str(), &link.plan());
        ensure!(valid_name(by), "Invalid name for the person upgrading.");
        ensure!(
            from.program.workspace == to.program.workspace,
            "The new program is a different workspace."
        );
        plan.check(&from.program, &to.program)?;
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
            None => format!("Upgraded the app to {}", &to.fingerprint[..8]),
        };
        let mut frames = Vec::new();
        for (name, room) in &self.rooms {
            let at = room.revision() + 1;
            let head = room.snapshot(at - 1)?;
            let state = migrate(&from, to, plan, &head.state, Some(at as i64 + 1))
                .with_context(|| format!("Room {name} cannot be upgraded"))?;
            for role in [Role::Reviewer, Role::Agent, Role::Observer] {
                to.screen(&state, role, false).with_context(|| {
                    format!("The new screen cannot open room {name} for the {role:?} role")
                })?;
            }
            frames.push(Arc::new(Snapshot {
                state,
                pending: vec![],
                era: self.past.len() + 1,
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
