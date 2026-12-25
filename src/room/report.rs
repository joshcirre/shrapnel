//! An attempt that failed, small enough to send and complete enough to run.
//!
//! An app's actions read nothing but its rows and what somebody entered. So
//! the program, those rows and that attempt fail the same way on any machine.
//! Rows that make no difference are left out and people's text is replaced.
//! Both only count if the result still fails at the same statement.
use super::{
    refusals::Refusal,
    rehearse::{Act, Rerun, WITHDRAWN, row_changes},
    upgrade::{Plan, migrate},
    *,
};
use crate::{
    language::{Definition, Kind},
    runtime::{Field, HEAVY, Halt, Table, calendar, lifted, state::LAST, too_much},
};
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

mod drill;
mod file;

const FORMAT: &str = "shrapnel.report/1";
pub const MAX_REPORT: usize = 4 * 1024 * 1024;
/// The place of a name that only `me()` gives, next to those such as
/// `tasks.title`.
const ME: &str = "me()";
/// How long to look for rows to leave out.
const PATIENCE: Duration = Duration::from_secs(2);
/// This many of the rows it read stay in each table. Fewer could also fail,
/// but then a fix could pass without covering what really happened. The lower
/// numbers are for rows that are too big to send.
const FAITHFUL: [usize; 3] = [200, 20, 0];
/// What is left of a report for everything besides rows and the program.
const MARGIN: usize = 64 * 1024;
/// The letters of a value next to the error, and of one in an earlier step.
const SHOWN: usize = 300;
pub const LONG: usize = 1_000;
/// How much a report can weigh in memory, where a short row takes hundreds of
/// times its size in the file. This many are 100,000 rows or 400,000 lists.
const MAX_WEIGHT: usize = 400_000;

/// Why something that failed in an earlier version of Frag doesn't in this one.
/// A newer runtime needs fewer steps for the same thing, or allows it.
fn outgrown(error: &str) -> Option<&'static str> {
    if too_much(error) {
        return Some(
            "This had too much to do in an earlier version of Frag. This version gets further with it.",
        );
    }
    lifted(error).then_some("This stopped an earlier version of Frag, and works in this one.")
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attempt {
    pub role: Role,
    /// Present when the draft was fine and approving it was not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drafted_by: Option<Role>,
    /// The moment of that draft, if the program asks for one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drafted_at: Option<Clock>,
    /// Who wrote it, under another name, if the program asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drafted_me: Option<String>,
    /// Where it was called by its name, without a page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub through: Option<Through>,
    pub action: String,
    pub args: Row,
}

/// What somebody did earlier.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Earlier {
    pub action: String,
    #[serde(default, skip_serializing_if = "Row::is_empty")]
    pub args: Row,
}

impl Earlier {
    fn of(event: &Event) -> Self {
        let decision = event.decided();
        let (action, args) = match (&event.request.action, &decision) {
            (_, Some(decision)) => (decision.action.as_str(), decision.args.clone()),
            (Operation::Approve { .. }, _) => ("approve", Row::new()),
            (Operation::Reject { .. }, _) => ("reject", Row::new()),
            (Operation::Undo { .. }, _) => ("undo", Row::new()),
            _ => ("fork", Row::new()),
        };
        Self {
            action: action.into(),
            args,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    format: String,
    /// The same mistake has the same ID, whoever ran into it.
    pub id: String,
    pub app: String,
    /// The program it happened in.
    pub version: String,
    pub error: String,
    /// A rule said no. Otherwise it is a mistake in the app.
    pub rule: bool,
    /// The statement that failed, then the calls that led to it.
    pub place: Vec<Value>,
    /// What each name held there.
    pub values: Row,
    /// Absent when the page itself could not open.
    pub attempt: Option<Attempt>,
    /// The actions just before, oldest first.
    pub before: Vec<Earlier>,
    pub rows: BTreeMap<String, Vec<Row>>,
    /// The revision of each row that was written more than once.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub revisions: BTreeMap<String, BTreeMap<i64, i64>>,
    /// Where a table goes on counting after its last rows were deleted.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub last_ids: BTreeMap<String, i64>,
    /// When it happened, for a program that asks for the date or rolls dice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<Clock>,
    /// Who it happened to, under another name, for a program that asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub me: Option<String>,
    /// How many rows of a table made no difference and stayed behind.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub left_out: BTreeMap<String, usize>,
    /// Columns and fields where it only fails with what people really wrote.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs_text: Vec<String>,
    /// Whether that text is included.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_text: bool,
    /// Something somebody wrote has a stand-in.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub replaced: bool,
    pub image: Image,
}

/// The step these rows could be from. What is written next gets a later
/// revision than anything there.
fn latest(rows: &State) -> usize {
    let versions = rows.values().flat_map(|table| table.values());
    let last = versions.map(|row| row.version).max().unwrap_or(1);
    usize::try_from(last - 1).unwrap_or(0)
}

/// What an action had yet to look at when it stopped. A fix goes on to it.
#[derive(Default)]
struct Ahead {
    /// Tables it had not come to at all.
    tables: Names,
    /// Numbers that came with the attempt can name rows, in any table it uses.
    named: HashSet<(String, i64)>,
}

impl Ahead {
    /// Once the page opens, the action itself is done.
    fn of(app: &App, halt: &Halt, place: &[Value], attempt: Option<&Attempt>) -> Self {
        let outside = place.last().and_then(|at| at["in"].as_str());
        let attempt = attempt.filter(|_| outside.is_some_and(|at| !at.starts_with("page ")));
        let Some((attempt, action)) =
            attempt.and_then(|it| Some((it, app.program.actions.get(&it.action)?)))
        else {
            return Self::default();
        };
        let mut ahead = Self::default();
        for (table, _) in action.needs.iter().filter_map(|need| need.rsplit_once('.')) {
            if app.program.tables.contains_key(table) && !halt.reads.contains_key(table) {
                ahead.tables.insert(table.into());
            }
            let ids = attempt.args.values().filter_map(Value::as_i64);
            ahead.named.extend(ids.map(|id| (table.to_owned(), id)));
        }
        ahead
    }
}

/// The part of these tables that a program reads to open its page.
fn page_tables(app: &App) -> impl Iterator<Item = &str> {
    let needs = app.program.screen.iter().flat_map(|page| &page.needs);
    needs.filter_map(|need| need.strip_suffix(".read"))
}

impl App {
    /// Make an attempt on the rows of one step, and open what it leads to.
    fn run(&self, rows: &State, at: usize, attempt: Option<&Attempt>) -> Result<Option<Rerun>> {
        let here = attempt.map(|attempt| attempt.role);
        let open = |rows: &State| -> Result<()> {
            for role in EVERYONE {
                self.open(rows, role, here)?;
            }
            Ok(())
        };
        let Some(attempt) = attempt else {
            open(rows)?;
            return Ok(None);
        };
        let person = |id: Option<&str>, other: &str, role| Actor {
            id: id.unwrap_or(other).into(),
            role,
        };
        let decision = Decision {
            action: attempt.action.clone(),
            args: attempt.args.clone(),
        };
        let act = match (attempt.drafted_by, attempt.through) {
            (_, Some(through)) => Act::Call(through, decision),
            (None, _) => Act::Direct(decision),
            (Some(role), _) => Act::Approve {
                author: person(attempt.drafted_me.as_deref(), "Author", role),
                id: 1,
                drafted: match &attempt.drafted_at {
                    Some(clock) => rows.at(Some(clock.clone())),
                    None => rows.clone(),
                },
                decision,
            },
        };
        let me = person(rows.me.as_deref(), "Person", attempt.role);
        let (next, entry) = self.attempt(&me, at, rows, &act)?;
        if !next.waits {
            let all = open(&next.state).and_then(|()| self.spares(rows, &next.state));
            all.map_err(|error| Halt::after(error, &entry))?;
        }
        Ok(Some(next))
    }

    fn halt(&self, rows: &State, at: usize, attempt: Option<&Attempt>) -> Option<Halt> {
        Halt::of(self.run(rows, at, attempt).err()?)
    }

    /// Open the page for everybody in this role. If somebody in the role `here`
    /// does something, the others are people that the rows don't know.
    fn open(&self, rows: &State, role: Role, here: Option<Role>) -> Result<()> {
        let rows = match here {
            Some(here) if here != role => self.seen_by(rows, SOMEBODY),
            _ => Cow::Borrowed(rows),
        };
        self.screen(&rows, role, false).map(|_| ())
    }

    /// The same attempt with the same program, whatever the buttons were called.
    fn attempted_by(&self, base: &Snapshot, refusal: &Refusal) -> Result<Attempt> {
        let role = refusal.actor.role;
        let (mut drafted_at, mut drafted_me, mut through) = (None, None, None);
        let (decision, drafted_by) = match &refusal.request.action {
            Operation::Choose { choice, fields } => {
                let view = self.screen(&base.state, role, false)?;
                (self.choose(&view, choice, fields)?.1, None)
            }
            Operation::Approve { proposal } => {
                let mut pending = base.pending.iter();
                let draft = pending.find(|draft| draft.id == *proposal);
                let draft = draft.context("That draft is gone.")?;
                drafted_at.clone_from(&draft.entry.clock);
                drafted_me = self.program.uses_me.then(|| draft.author.id.clone());
                (draft.decision(), Some(draft.author.role))
            }
            Operation::Call {
                through: from,
                action,
                args,
            } => {
                through = Some(*from);
                let (action, args) = (action.clone(), args.clone());
                (Decision { action, args }, None)
            }
            _ => anyhow::bail!("Only a choice, a call or an approval can be reported."),
        };
        Ok(Attempt {
            role,
            drafted_by,
            drafted_at,
            drafted_me,
            through,
            action: decision.action,
            args: decision.args,
        })
    }
}

/// Whether two failures are the same one. One `require` can give several
/// answers, so what a rule said counts too. `names` has the stand-in of each
/// text in the second one. Capitals, spaces and numbers can differ. In a `file`
/// it has to be the same line, because a stand-in can also stop an earlier one.
fn same(was: &Halt, now: &Halt, names: &BTreeMap<String, String>, file: bool) -> bool {
    let words = |text: &str| -> String {
        let kept = text.chars().filter(|c| !c.is_whitespace());
        kept.filter(|c| !c.is_ascii_digit()).collect()
    };
    let said = || {
        let mut said = now.message.to_lowercase();
        let mut names: Vec<_> = names.iter().collect();
        // One of them can begin with another.
        names.sort_by_key(|(_, mask)| std::cmp::Reverse(mask.len()));
        for (text, mask) in names {
            said = said.replace(&mask.to_lowercase(), &text.to_lowercase());
        }
        said
    };
    (was.rule, &was.plain) == (now.rule, &now.plain)
        && (was.exhausted() || was.steps == now.steps)
        && (was.exhausted() || !file || was.rounds == now.rounds)
        && (!was.rule || words(&was.message.to_lowercase()) == words(&said()))
}

/// Tables where a new row gets the next ID, whatever rows are left.
fn counted(app: &App) -> Result<Names> {
    fn walk(code: &Value, found: &mut Names) {
        let parts = match code {
            Value::Array(items) => items.iter().collect(),
            Value::Object(map) => {
                let (table, values) = match (&code["Insert"], &code["Added"]) {
                    (Value::Null, added) => (&added[1], &added[2]),
                    (insert, _) => (&insert[0], &insert[1]),
                };
                let mut values = values.as_array().into_iter().flatten();
                if let Some(table) = table.as_str()
                    && !values.any(|value| value[0] == "id")
                {
                    found.insert(table.into());
                }
                map.values().collect()
            }
            _ => vec![],
        };
        parts.into_iter().for_each(|part| walk(part, found));
    }
    let mut found = Names::new();
    walk(&Value::Array(rules::every_statement(app)?), &mut found);
    Ok(found)
}

struct Shrink<'a> {
    app: &'a App,
    counted: Names,
    halt: Halt,
    ahead: Ahead,
    at: usize,
    /// Somebody gave it a file.
    file: bool,
    /// Who could open the page before it. They still have to, or no fix could
    /// ever pass.
    opens: Vec<Role>,
}

impl Shrink<'_> {
    fn fails(
        &self,
        rows: &State,
        attempt: Option<&Attempt>,
        names: &BTreeMap<String, String>,
    ) -> bool {
        let now = self.app.halt(rows, self.at, attempt);
        now.is_some_and(|now| same(&self.halt, &now, names, self.file))
            && self.opens.iter().all(|role| {
                let here = attempt.map(|attempt| attempt.role);
                self.app.open(rows, *role, here).is_ok()
            })
    }

    fn read(&self, table: &str, id: i64) -> bool {
        let reads = self.halt.reads.get(table);
        self.ahead.tables.contains(table)
            || self.ahead.named.contains(&(table.to_owned(), id))
            || reads.is_some_and(|ids| ids.as_ref().is_none_or(|ids| ids.contains(&id)))
    }

    /// Rows to try it without. Of the ones it read, `floor` stay in each table.
    fn spare(&self, rows: &State, floor: usize) -> Vec<(String, i64)> {
        let mut found = vec![];
        for (name, table) in rows {
            let (mut read, others): (Vec<_>, Vec<_>) =
                table.keys().partition(|id| self.read(name, **id));
            read.sort_by_key(|id: &&i64| self.ahead.named.contains(&(name.clone(), **id)));
            let extra = read.len().saturating_sub(floor);
            let ids = others.into_iter().chain(read.into_iter().take(extra));
            found.extend(ids.map(|id: &i64| (name.clone(), *id)));
        }
        found
    }

    /// Leave out every spare row it fails without, big groups first.
    fn rows(&self, mut rows: State, attempt: Option<&Attempt>, floor: usize) -> State {
        let until = Instant::now() + PATIENCE;
        let mut size = self.spare(&rows, floor).len();
        while size > 0 {
            let all = self.spare(&rows, floor);
            let mut fewer = false;
            for part in all.chunks(size) {
                if Instant::now() > until {
                    return rows;
                }
                let mut less = rows.clone();
                for (name, id) in part {
                    let table = less.get_mut(name).expect("own table");
                    if self.counted.contains(name) {
                        table.delete(*id);
                    } else {
                        table.remove_mut(id);
                    }
                }
                if self.fails(&less, attempt, &BTreeMap::new()) {
                    rows = less;
                    fewer = true;
                }
            }
            if size > 1 {
                size = size.div_ceil(2);
            } else if !fewer {
                break;
            }
        }
        rows
    }
}

/// Replaces what people wrote. Equal text stays equal, and text that the app
/// itself contains stays as it is, since the app compares against it.
struct Mask<'a> {
    app: &'a App,
    own: &'a Own,
    /// Columns and fields to leave alone.
    real: &'a Names,
    names: BTreeMap<String, String>,
    /// The names of people. The app can have one of them too, and then it still
    /// says who that was.
    people: Names,
    /// How many of them are called `text 1` or the like.
    count: usize,
    /// The first of each group that only differs by capitals or spaces.
    alike: BTreeMap<String, String>,
    /// The other digits of each number in a file.
    numbers: BTreeMap<String, String>,
    given: HashSet<String>,
    drawn: usize,
}

impl<'a> Mask<'a> {
    fn new(app: &'a App, own: &'a Own, real: &'a Names) -> Self {
        Self {
            app,
            own,
            real,
            names: BTreeMap::new(),
            people: Names::new(),
            count: 0,
            alike: BTreeMap::new(),
            numbers: BTreeMap::new(),
            given: HashSet::new(),
            drawn: 0,
        }
    }

    fn next(&mut self) -> String {
        self.count += 1;
        format!("text {}", self.count)
    }

    /// Nothing in it can end a cell of a file.
    fn stand_in(&mut self, text: &str) -> String {
        if let Some(known) = self.names.get(text) {
            return known.clone();
        }
        let mask = self.next();
        let first = self.alike.entry(text.trim().to_lowercase());
        let first = first.or_insert_with(|| mask.clone());
        let mask = if *first == mask || text.len() > LONG {
            filled(&mask, text.len())
        } else {
            format!("{mask} ({first} with other capitals or spaces)")
        };
        self.names.insert(text.into(), mask.clone());
        mask
    }

    /// Somebody. Every row with the same name gets the same one.
    fn person(&mut self, name: &str) -> String {
        if self.real.contains(ME) {
            return name.into();
        }
        if self.people.insert(name.into()) {
            let mask = format!("person {}", self.people.len());
            self.alike.insert(name.to_lowercase(), mask.clone());
            self.names.insert(name.into(), mask);
        }
        self.names[name].clone()
    }

    /// Everybody else whose name the rows have, also from the app's own rows.
    fn members(&mut self, rows: &State) {
        let app = self.app;
        for (table, rows) in rows.iter() {
            let kinds = app.program.tables[table].iter();
            let texts = kinds.filter(|(_, kind)| matches!(kind.inner(), Kind::Text));
            for (column, _) in texts.filter(|(name, _)| app.signed.has(table, name)) {
                if self.real.contains(&format!("{table}.{column}")) {
                    continue;
                }
                for row in rows.values() {
                    let name = row.fields[column].as_str().unwrap_or_default();
                    if !name.is_empty() && !self.own.literals.contains(name) {
                        self.person(name);
                    }
                }
            }
        }
    }

    fn hide(&mut self, kind: &Kind, value: &mut Value) {
        match (kind, value) {
            (Kind::Optional(kind), value) => self.hide(kind, value),
            (Kind::Text, Value::String(text))
                if !text.is_empty()
                    && (!self.own.texts.contains(text) || self.people.contains(text)) =>
            {
                *text = self.stand_in(text);
            }
            (Kind::Vector(kind), Value::Array(items)) => {
                items.iter_mut().for_each(|item| self.hide(kind, item));
            }
            (Kind::Named(name), Value::Object(fields)) => {
                if let Some(Definition::Struct(kinds)) = self.app.program.types.get(name) {
                    for (key, kind) in kinds {
                        if let Some(value) = fields.get_mut(key) {
                            self.hide(kind, value);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// What a fuse has so far. The same text is the same everywhere in it, so
    /// it can still go on.
    fn run(&mut self, owner: &str, text: &mut Value) {
        let app = self.app;
        let saved = text
            .as_str()
            .and_then(|text| serde_json::from_str(text).ok());
        let Some(mut saved): Option<Value> = saved else {
            return self.hide(&Kind::Text, text);
        };
        let hidden =
            |mask: &mut Self, value: &mut Value, kinds: Option<&crate::language::Fields>| {
                let row = serde_json::from_value::<Row>(value.take());
                let mut row = row.unwrap_or_default();
                match kinds {
                    Some(kinds) => mask.fields(owner, kinds, &mut row),
                    None => row.values_mut().for_each(|value| mask.any(value)),
                }
                *value = json!(row);
            };
        let fuse = owner.split('.').next().unwrap_or_default();
        let action = app.program.actions.get(fuse);
        hidden(self, &mut saved["args"], action.map(|it| &it.params));
        let request = |mask: &mut Self, request: &mut Value| {
            let signal = request["effect"].as_str().unwrap_or_default().to_owned();
            hidden(mask, &mut request["args"], app.program.effects.get(&signal));
            signal
        };
        request(self, &mut saved["asked"]);
        for answer in saved["answers"].as_array_mut().into_iter().flatten() {
            let signal = request(self, &mut answer["request"]);
            match app.program.outputs.get(&signal) {
                Some(kind) => self.hide(kind, &mut answer["value"]),
                None => self.any(&mut answer["value"]),
            }
        }
        if let Some(by) = saved.get_mut("by") {
            *by = self.person(by.as_str().unwrap_or_default()).into();
        }
        *text = saved.to_string().into();
    }

    fn fields(&mut self, owner: &str, kinds: &crate::language::Fields, row: &mut Row) {
        for (name, kind) in kinds {
            if name == crate::language::RUN
                && !self.real.contains(&format!("{owner}.{name}"))
                && let Some(value) = row.get_mut(name)
            {
                self.run(owner, value);
            } else if !self.real.contains(&format!("{owner}.{name}"))
                && let Some(value) = row.get_mut(name)
            {
                self.hide(kind, value);
            }
        }
    }

    /// An earlier version may have had other actions, or other inputs.
    fn earlier(&mut self, step: &mut Earlier) {
        let app = self.app;
        self.files(&step.action, &step.args);
        let known = app.program.actions.get(&step.action);
        match known.filter(|action| app.program.validate(&action.params, &step.args).is_ok()) {
            Some(action) => self.fields(&step.action, &action.params, &mut step.args),
            None => step.args.values_mut().for_each(|value| self.any(value)),
        }
        // Nobody runs these. A file in each of them would leave no room.
        step.args = brief(&step.args, LONG);
    }

    fn any(&mut self, value: &mut Value) {
        match value {
            Value::String(_) => self.hide(&Kind::Text, value),
            Value::Array(items) => items.iter_mut().for_each(|item| self.any(item)),
            Value::Object(fields) => fields.values_mut().for_each(|item| self.any(item)),
            _ => {}
        }
    }

    fn all(&mut self, rows: &State, attempt: Option<&Attempt>) -> (State, Option<Attempt>) {
        let app = self.app;
        let me = rows.me.as_deref().map(|me| Me::from(self.person(me)));
        let author = attempt.and_then(|attempt| attempt.drafted_me.as_deref());
        let author = author.map(|author| self.person(author));
        self.members(rows);
        if let Some(attempt) = attempt {
            self.files(&attempt.action, &attempt.args);
        }
        let mut rows = rows.by(me);
        for (name, table) in rows.iter_mut() {
            let mut next = Table::new_sync();
            for (id, record) in &*table {
                let mut record = record.clone();
                let mut cells = Row::from(&*record.fields);
                self.fields(name, &app.program.tables[name], &mut cells);
                record.fields = Arc::new(cells.into());
                next.insert_mut(*id, record);
            }
            next.resume(table.last());
            *table = next;
        }
        let mut attempt = attempt.cloned();
        if let Some(attempt) = &mut attempt
            && let Some(action) = app.program.actions.get(&attempt.action)
        {
            self.fields(&attempt.action, &action.params, &mut attempt.args);
            attempt.drafted_me = author;
        }
        (rows, attempt)
    }
}

/// What the app itself says.
#[derive(Default)]
struct Own {
    /// Every string in its program and its seed, also the names of things.
    texts: HashSet<String>,
    /// The texts in its code. It can compare one with the small letters of a
    /// cell, as in `lower(cells[0]) == "date"`.
    literals: HashSet<String>,
}

fn literals(code: &Value, found: &mut HashSet<String>) {
    match code {
        Value::Array(items) => items.iter().for_each(|item| literals(item, found)),
        Value::Object(map) => {
            strings(&map.get("Value").cloned().unwrap_or_default(), found);
            map.values().for_each(|item| literals(item, found));
        }
        _ => {}
    }
}

/// Length can matter, but only when there is a lot of it.
fn filled(mask: &str, size: usize) -> String {
    if size <= LONG {
        return mask.into();
    }
    let mask = format!("{mask} ");
    mask.repeat(size / mask.len() + 1)[..size].trim_end().into()
}

/// Every string in a JSON value.
fn strings(value: &Value, found: &mut HashSet<String>) {
    match value {
        Value::String(text) => drop(found.insert(text.clone())),
        Value::Array(items) => items.iter().for_each(|item| strings(item, found)),
        Value::Object(fields) => fields.values().for_each(|item| strings(item, found)),
        _ => {}
    }
}

/// Every place with text that somebody could have written.
fn places(app: &App, attempt: Option<&Attempt>) -> Names {
    fn written(app: &App, kind: &Kind) -> bool {
        match kind {
            Kind::Text => true,
            Kind::Vector(item) | Kind::Optional(item) => written(app, item),
            Kind::Named(name) => match app.program.types.get(name) {
                Some(Definition::Struct(fields)) => fields.iter().any(|(_, k)| written(app, k)),
                _ => false,
            },
            Kind::Int
            | Kind::Bool
            | Kind::Revision
            | Kind::Date
            | Kind::Time
            | Kind::DateTime
            | Kind::Row(_)
            | Kind::Tally(_)
            | Kind::Nothing => false,
        }
    }
    let action = attempt.and_then(|attempt| {
        let action = app.program.actions.get(&attempt.action)?;
        Some((&attempt.action, &action.params))
    });
    let me = app.program.uses_me.then(|| ME.to_owned());
    let owners = app.program.tables.iter().chain(action);
    let owned = owners.flat_map(|(owner, fields)| {
        let text = fields.iter().filter(|(_, kind)| written(app, kind));
        text.map(move |(name, _)| format!("{owner}.{name}"))
    });
    owned.chain(me).collect()
}

/// Two rows can hit the same mistake, and its message can name the row.
pub(super) fn digitless(text: &str) -> String {
    let mut plain = String::new();
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        let minus = c == '-' && rest.peek().is_some_and(char::is_ascii_digit);
        if !minus && !c.is_ascii_digit() {
            plain.push(c);
        }
    }
    plain
}

/// A number in an error can be one that somebody typed as text.
fn numberless(text: &str) -> String {
    let mut plain = String::new();
    for c in text.chars() {
        if !c.is_ascii_digit() {
            plain.push(c);
        } else if !plain.ends_with('…') {
            plain.push('…');
        }
    }
    plain
}

fn weight(json: &[u8]) -> usize {
    let weights = json.iter().map(|byte| match byte {
        b'{' => 4,
        b'[' => 1,
        _ => 0,
    });
    weights.sum()
}

/// One mistake, however many people run into it with however many rows.
fn identity(app: &str, halt: &Halt, place: &[Value]) -> Result<String> {
    named(app, halt, place, digitless(&halt.plain))
}

fn named(app: &str, halt: &Halt, place: &[Value], error: String) -> Result<String> {
    let spot = if halt.exhausted() {
        place.last().map(|at| (&at["in"], &Value::Null))
    } else {
        place.first().map(|at| (&at["in"], &at["code"]))
    };
    Ok(digest(&(FORMAT, app, error, halt.rule, spot))?[..16].to_owned())
}

/// Long values say little and make a report hard to read.
pub fn brief(values: &Row, most: usize) -> Row {
    let short = values.iter().map(|(name, value)| {
        let text = value.as_str();
        let text = text.map_or_else(|| value.to_string(), str::to_owned);
        let value = if text.chars().count() > most {
            json!(text.chars().take(most).collect::<String>() + "…")
        } else {
            value.clone()
        };
        (name.clone(), value)
    });
    short.collect()
}

pub(super) fn listed(rows: &State) -> BTreeMap<String, Vec<Row>> {
    let full = rows.iter().filter(|(_, table)| table.size() > 0);
    full.map(|(name, table)| {
        let rows = table.values().map(|row| Row::from(&*row.fields));
        (name.clone(), rows.collect())
    })
    .collect()
}

/// The highest ID of every table whose last row is gone.
fn last_ids(rows: &State) -> BTreeMap<String, i64> {
    let tables = rows.iter();
    tables
        .filter_map(|(name, table)| Some((name.clone(), table.last()?)))
        .collect()
}

fn revisions(rows: &State) -> BTreeMap<String, BTreeMap<i64, i64>> {
    let tables = rows.iter().map(|(name, table)| {
        let later = table.iter().filter(|(_, row)| row.version > 1);
        (
            name.clone(),
            later.map(|(id, row)| (*id, row.version)).collect(),
        )
    });
    tables
        .filter(|(_, later): &(_, BTreeMap<_, _>)| !later.is_empty())
        .collect()
}

/// Rows as they were, as far as anything in a program can tell.
fn restored(
    app: &App,
    rows: &BTreeMap<String, Vec<Row>>,
    revisions: &BTreeMap<String, BTreeMap<i64, i64>>,
    last_ids: &BTreeMap<String, i64>,
    (clock, me): (Option<&Clock>, Option<&str>),
) -> Result<State> {
    let mut state = app.program.seed(&serde_json::to_string(rows)?)?;
    for (name, later) in revisions {
        for (id, version) in later {
            let table = state.get_mut(name);
            let row = table.and_then(|table| Some((table.get(id)?.clone(), table)));
            let (mut row, table) = row.context("A revision belongs to no row.")?;
            ensure!(
                Kind::Int.accepts(&app.program, &json!(version)) && *version > 0,
                "A revision is out of range."
            );
            row.version = *version;
            table.insert_mut(*id, row);
        }
    }
    for (name, last) in last_ids {
        ensure!(
            Kind::Int.accepts(&app.program, &json!(last)) && *last > 0,
            "The ID of a deleted row is out of range."
        );
        let table = state
            .get_mut(name)
            .context("A deleted row belongs to no table.")?;
        table.resume(Some(*last));
    }
    state.clock = app.when(clock)?;
    state.me = app.who(me.unwrap_or(SOMEBODY));
    Ok(state)
}

impl Report {
    /// Reduce a failure to what its maker needs. `text` allows people's own
    /// words in it, where it cannot be repeated without them.
    pub(super) fn new(
        app: &App,
        image: Image,
        rows: &State,
        attempt: Option<Attempt>,
        mut before: Vec<Earlier>,
        text: bool,
    ) -> Result<Self> {
        let (now, limited) = ((rows.clock.as_ref(), rows.me.as_deref()), rows.limited);
        let mut rows = restored(app, &listed(rows), &revisions(rows), &last_ids(rows), now)
            .context("These rows cannot be reported.")?;
        rows.limited = limited;
        let at = latest(&rows);
        let halt = app
            .halt(&rows, at, attempt.as_ref())
            .context("This does not fail with the same rows in another session.")?;
        let mut opens = match attempt {
            Some(_) => EVERYONE.to_vec(),
            None => vec![],
        };
        let here = attempt.as_ref().map(|attempt| attempt.role);
        opens.retain(|role| app.open(&rows, *role, here).is_ok());
        let place = app.place(&halt)?;
        let mut shrink = Shrink {
            app,
            counted: counted(app)?,
            ahead: Ahead::of(app, &halt, &place, attempt.as_ref()),
            halt,
            at,
            file: false,
            opens,
        };
        let sizes: Vec<_> = rows.iter().map(|(n, t)| (n.clone(), t.size())).collect();
        // The app's own rows are its maker's. A session's are not.
        let image = Image {
            seed: image.drill_seed.unwrap_or(image.seed),
            drill_seed: None,
            ..image
        };
        let code = serde_json::to_value(&app.program)?;
        let mut own = Own::default();
        strings(&code, &mut own.texts);
        strings(&serde_json::from_str(&image.seed)?, &mut own.texts);
        literals(&code, &mut own.literals);
        let none = Names::new();
        // On a page, another order of its rows can be another round.
        let page = place.last().and_then(|at| at["in"].as_str());
        let page = page.is_some_and(|at| at.starts_with("page "));
        if let Some(attempt) = attempt.as_ref().filter(|_| !page) {
            let mut mask = Mask::new(app, &own, &none);
            mask.files(&attempt.action, &attempt.args);
            shrink.file = !mask.names.is_empty();
        }
        // With fewer rows there is less to do, and then a fix that only helps
        // a little would do.
        let all = shrink.halt.exhausted().then_some(usize::MAX);
        let program = serde_json::to_vec(&image)?;
        let space = MAX_REPORT - MARGIN - program.len();
        let light = |rows: &[u8]| weight(rows) + weight(&program) + MARGIN <= MAX_WEIGHT;
        for floor in all.into_iter().chain(FAITHFUL) {
            rows = shrink.rows(rows, attempt.as_ref(), floor);
            // A stand-in can be longer than what it replaces.
            let masked = Mask::new(app, &own, &none).all(&rows, attempt.as_ref());
            let fits = |rows, attempt: &Option<Attempt>| {
                let data = serde_json::to_vec(&(listed(rows), attempt))?;
                Ok::<_, anyhow::Error>(data.len() <= space && light(&data))
            };
            if (!text || fits(&rows, &attempt)?) && fits(&masked.0, &masked.1)? {
                break;
            }
        }
        let left_out = sizes
            .into_iter()
            .map(|(name, size)| (size - rows[&name].size(), name))
            .filter_map(|(gone, name)| (gone > 0).then_some((name, gone)))
            .collect();
        let fails = |real: &Names| {
            let mut mask = Mask::new(app, &own, real);
            let (rows, attempt) = mask.all(&rows, attempt.as_ref());
            shrink.fails(&rows, attempt.as_ref(), &mask.names)
        };
        let mut real = Names::new();
        if !fails(&real) {
            real = places(app, attempt.as_ref());
            // Who is there fits the names in the rows, so those go together.
            let named = |place: &str| {
                let column = place.rsplit_once('.');
                place == ME || column.is_some_and(|(table, name)| app.signed.has(table, name))
            };
            let mut fewer = real.clone();
            fewer.retain(|place| !named(place));
            if fails(&fewer) {
                real = fewer;
            }
            for name in real.clone() {
                let mut fewer = real.clone();
                fewer.remove(&name);
                if fails(&fewer) {
                    real = fewer;
                }
            }
        }
        let runs = text || real.is_empty();
        let mut mask = Mask::new(app, &own, if text { &real } else { &none });
        let (rows, attempt) = mask.all(&rows, attempt.as_ref());
        let replaced = mask.names.iter().any(|(text, mask)| text != mask);
        before.iter_mut().for_each(|step| mask.earlier(step));
        let (error, values) = match app.halt(&rows, at, attempt.as_ref()).filter(|_| runs) {
            Some(halt) => (halt.message, brief(&halt.values, SHOWN)),
            None => (numberless(&shrink.halt.plain), Row::new()),
        };
        let workspace = &app.program.workspace;
        let report = Self {
            format: FORMAT.into(),
            id: identity(workspace, &shrink.halt, &place)?,
            app: workspace.clone(),
            version: app.fingerprint.clone(),
            error,
            rule: shrink.halt.rule,
            place,
            values,
            attempt,
            before,
            rows: listed(&rows),
            revisions: revisions(&rows),
            last_ids: last_ids(&rows),
            clock: rows.clock.clone(),
            me: rows.me.as_deref().map(str::to_owned),
            left_out,
            has_text: text && !real.is_empty(),
            needs_text: real.into_iter().collect(),
            replaced,
            image,
        };
        let made = serde_json::to_vec(&report)?;
        ensure!(
            made.len() <= MAX_REPORT && weight(&made) <= MAX_WEIGHT,
            "This needs more than 4 MiB of rows to fail the same way."
        );
        Ok(report)
    }

    pub fn read(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() <= MAX_REPORT, "A report has at most 4 MiB.");
        ensure!(
            weight(bytes) <= MAX_WEIGHT,
            "This report has more rows and lists than a report can have."
        );
        let report: Self = serde_json::from_slice(bytes).context("Expected a Shrapnel report.")?;
        ensure!(
            report.format == FORMAT,
            "This report is from another version of Shrapnel."
        );
        Ok(report)
    }

    /// When it happened, if the program asks for that: `24 December 2026 at
    /// 09:00`, and how to type it.
    pub fn moment(&self) -> Option<(String, &str)> {
        let now = &self.clock.as_ref()?.now;
        let [day, time] = ["D MMMM YYYY", "HH:mm"].map(|it| calendar::format(now, it));
        Some((
            format!("{} at {}", day.ok()?, time.ok()?),
            calendar::typed(now)?,
        ))
    }

    /// Whether its program rolls dice. Only the report has the same ones.
    pub fn rolls(&self) -> bool {
        let program = crate::language::compile(&self.image.source);
        let code = program
            .ok()
            .and_then(|program| serde_json::to_string(&program).ok());
        code.is_some_and(|code| code.contains(r#"{"Call":["random""#))
    }

    /// Whether it holds everything that made this fail.
    pub fn runs(&self) -> bool {
        self.has_text || self.needs_text.is_empty()
    }

    /// The program in it. A report comes from somebody else, so that part has
    /// the limits of a program nobody has read yet.
    fn program(&self) -> Result<App> {
        let why = "Frag cannot open the program in this report.";
        crate::language::compile_candidate(&self.image.source).context(why)?;
        if let Some(tenant) = &self.image.tenant {
            tenant.check_candidate().context(why)?;
        }
        self.image.still()
    }

    fn rows(&self, app: &App) -> Result<State> {
        let now = (self.clock.as_ref(), self.me.as_deref());
        let mut rows = restored(app, &self.rows, &self.revisions, &self.last_ids, now)
            .context("The rows in this report do not fit its own program.")?;
        rows.limited = true;
        Ok(rows)
    }

    /// Fail again, with the program it happened in.
    pub fn repeat(&self) -> Result<Value> {
        ensure!(
            self.runs(),
            "This only fails with what people wrote in {}. The report leaves that out.",
            self.needs_text.join(" and ")
        );
        let app = self.program()?;
        let (outcome, halt) = self.outcome(&app, &self.rows(&app)?)?;
        let same = match &halt {
            Some(halt) => {
                let place = app.place(halt)?;
                // A report from before kept the minus of a number.
                let signed = halt.plain.chars().filter(|c| !c.is_ascii_digit()).collect();
                halt.rule == self.rule
                    && (identity(&self.app, halt, &place)? == self.id
                        || named(&self.app, halt, &place, signed)? == self.id)
            }
            None => false,
        };
        if let Some(why) = outgrown(&self.error).filter(|_| !same) {
            bail!(why);
        }
        // From before there were limits. Nobody knows what else is in it.
        let heavy = halt.is_some_and(|halt| halt.message == HEAVY);
        ensure!(same || !heavy, "This report cannot be run again. {HEAVY}");
        ensure!(
            same,
            "This report does not fail the way it says. Its program, rows or attempt were edited."
        );
        Ok(outcome)
    }

    /// Its rows, as another version of the program has them.
    fn moved(&self, from: &App, to: &App, plan: &Plan) -> Result<(State, Plan)> {
        ensure!(
            from.program.workspace == to.program.workspace,
            "This report is about {}, not {}.",
            from.program.workspace,
            to.program.workspace
        );
        // Reports can come from several versions, and each lacks something else.
        let plan = plan.needed(from, to)?;
        plan.check(&from.program, &to.program)?;
        let mut rows = migrate(from, to, &plan, &self.rows(from)?, None)?;
        rows.limited = true;
        // The fix can ask who is there where the program before it didn't.
        rows.me = to.who(self.me.as_deref().unwrap_or(SOMEBODY));
        Ok((rows, plan))
    }

    /// Make the same attempt with another program. A customer's part of that one
    /// can come from the report too.
    pub fn with(&self, image: &Image, plan: &Plan) -> Result<Value> {
        let (mut from, mut to) = (self.program()?, image.still()?);
        // The fix can ask for the date where the program before it didn't.
        to.moment = self.clock.clone().or(Some(Clock::noon()?));
        let (rows, plan) = self.moved(&from, &to, plan)?;
        to.trace = self.replaced.then(Trace::comparing);
        let (mut outcome, halt) = self.outcome(&to, &rows)?;
        // The rule that stopped them still does. Another rule is an answer, and
        // two of them can share a helper, so the way to it has to be the same.
        if let Some(halt) = halt.filter(|halt| self.rule && halt.rule)
            && let (_, Some(was)) = self.outcome(&from, &self.rows(&from)?)?
            && digitless(&was.message) == digitless(&halt.message)
            && from.trail(&was)? == to.trail(&halt)?
        {
            outcome["result"] = json!("fails");
        }
        outcome["used"] = json!(plan.keys());
        if let Some(trace) = &to.trace {
            let mut known = HashSet::new();
            strings(&serde_json::to_value(&from.program)?, &mut known);
            strings(&serde_json::from_str(&self.image.seed)?, &mut known);
            let mut new = trace.met();
            new.retain(|text| !known.contains(text));
            outcome["compares"] = json!(new);
            // What it goes by now and did not when it failed.
            let taken = trace.taken();
            from.trace = Some(Trace::comparing());
            self.outcome(&from, &self.rows(&from)?)?;
            let before = from.trace.as_ref().map(Trace::taken).unwrap_or_default();
            let takes: Names = (taken.difference(&before).map(|it| it.0.into())).collect();
            outcome["takes"] = json!(takes);
        }
        if let Some(attempt) = self
            .attempt
            .as_ref()
            .filter(|_| outcome["result"] == "missing")
        {
            let name = &attempt.action;
            let action = |app: &App| app.program.actions.get(name).map(|it| it.params.clone());
            // Nobody can run into it again if the page stopped offering it.
            // That says nothing about an action that was renamed or asks for
            // something else.
            if action(&to).is_none() {
                outcome["error"] = json!(format!("It has no {name}."));
            } else if action(&from) != action(&to) {
                outcome["error"] = json!(format!(
                    "{name} has other inputs now. Use --out to open the step before it and try it yourself."
                ));
            } else if outcome["error"] == WITHDRAWN {
                outcome["result"] = json!("withdrawn");
            }
        }
        Ok(outcome)
    }

    fn outcome(&self, app: &App, rows: &State) -> Result<(Value, Option<Halt>)> {
        let page = || self.unseen(page_tables(app));
        let next = match app.run(rows, latest(rows), self.attempt.as_ref()) {
            Ok(next) => next,
            Err(error) => {
                let shown = format!("{error:#}");
                let Some(halt) = Halt::of(error) else {
                    return Ok((
                        json!({"result":"missing","error":shown,"unseen":page()}),
                        None,
                    ));
                };
                let scans = halt.reads.iter().filter(|(_, ids)| ids.is_none());
                let outcome = json!({
                    "result":if halt.rule { "refused" } else { "fails" },
                    "error":halt.message, "place":app.place(&halt)?, "values":brief(&halt.values, SHOWN),
                    "unseen":self.unseen(scans.map(|(name, _)| name.as_str()))});
                return Ok((outcome, Some(halt)));
            }
        };
        // The page opened, with fewer rows than it has for them.
        let mut outcome = json!({"result":"works","page_unseen":page()});
        if let Some(next) = next {
            let changes = row_changes(app, app, rows, &next.state, &Names::new());
            // A draft that would change nothing is no help once approved either.
            if changes.is_empty() && next.quiet() {
                outcome["result"] = json!("nothing");
            }
            outcome["changes"] = json!(changes);
            outcome["effects"] = next.effects;
            if let Some(gives) = next.gives {
                outcome["gives"] = gives;
            }
            outcome["waits"] = json!(next.waits);
            // A new row can have the ID of one that is not here.
            let grown = next.state.iter().filter(|(name, table)| {
                let old = &rows[*name];
                table.size() > old.size() || table.keys().any(|id| !old.contains_key(id))
            });
            let scans = next.scans.iter().map(String::as_str);
            let looked = scans.chain(grown.map(|(name, _)| name.as_str()));
            outcome["unseen"] = json!(self.unseen(looked));
        }
        Ok((outcome, None))
    }

    /// A program can go through a whole table that the report has a part of.
    /// Then what it does here is not certain to be what it does there.
    fn unseen<'a>(&self, scans: impl Iterator<Item = &'a str>) -> BTreeMap<&'a str, usize> {
        let part = scans.filter_map(|name| Some((name, *self.left_out.get(name)?)));
        part.collect()
    }

    /// Each file that they chose, with the field it was for. Nobody can type
    /// what is in it again.
    pub fn files(&self) -> Result<Vec<(Field, String)>> {
        let Some(attempt) = &self.attempt else {
            return Ok(vec![]);
        };
        let app = self.program()?;
        let role = attempt.drafted_by.unwrap_or(attempt.role);
        // Without a page there is no form to choose it in.
        let author = attempt.drafted_me.as_deref();
        let rows = self.rows(&app)?;
        let rows = author.map_or(Cow::Borrowed(&rows), |author| app.seen_by(&rows, author));
        let Ok(page) = app.screen(&rows, role, false) else {
            return Ok(vec![]);
        };
        let decision = Decision {
            action: attempt.action.clone(),
            args: attempt.args.clone(),
        };
        let mut forms = page.choices.iter();
        let form = forms.find(|form| form.matches(&decision));
        let fields = form.into_iter().flat_map(|form| &form.fields);
        let files = fields.filter_map(|field| {
            let text = attempt.args.get(&field.name)?.as_str()?;
            let chosen = !field.file.is_empty() && !text.is_empty();
            chosen.then(|| (field.clone(), text.to_owned()))
        });
        Ok(files.collect())
    }

    /// A session one step before it failed, to press the same button yourself.
    pub fn session(&self, image: Option<Image>, plan: &Plan) -> Result<Image> {
        let attempt = self
            .attempt
            .as_ref()
            .context("The page itself fails to open here, so there is no step before it.")?;
        let (image, mut rows, last) = match image {
            Some(image) => {
                let (rows, _) = self.moved(&self.program()?, &image.still()?, plan)?;
                (image, listed(&rows), last_ids(&rows))
            }
            None => (self.image.clone(), self.rows.clone(), self.last_ids.clone()),
        };
        // A new row gets the ID it got there, also after rows were deleted.
        for (name, last) in last {
            let table = rows.entry(name).or_default();
            table.push(Row::from([(LAST.to_owned(), last.into())]));
        }
        // Whoever opens it with --demo is somebody else, and has to find what
        // was about the one who ran into this.
        let me = (&self.me, attempt.role, false);
        let author = (
            &attempt.drafted_me,
            attempt.drafted_by.unwrap_or(attempt.role),
            true,
        );
        for (name, role, second) in [me, author] {
            let Some(name) = name else { continue };
            let demo = access::demo(role, second).id;
            let cells = rows.values_mut().flatten().flat_map(Row::values_mut);
            cells.for_each(|cell| rename(cell, name, &demo));
        }
        Ok(Image {
            seed: serde_json::to_string(&rows)?,
            drill_seed: Some(image.drill_seed.unwrap_or(image.seed)),
            ..image
        })
    }
}

fn rename(value: &mut Value, name: &str, other: &str) {
    match value {
        Value::String(text) if text == name => other.clone_into(text),
        Value::Array(items) => items.iter_mut().for_each(|item| rename(item, name, other)),
        Value::Object(fields) => {
            let fields = fields.values_mut();
            fields.for_each(|item| rename(item, name, other));
        }
        _ => {}
    }
}

/// Something that failed before an update, and goes through on the same rows
/// today. A change of rows alone does not count: the update is the reason.
pub(super) struct Offer {
    actor: String,
    room: String,
    pub decision: Decision,
    /// What the button said at the time, in the words of today's program.
    words: (String, Option<String>),
    /// The fields they filled in themselves.
    typed: Names,
    done: bool,
    /// How many decisions they made since.
    later: usize,
    /// What they entered when they did the same since, in other words, and which
    /// decision that was. Of several it is the one that has most in common with
    /// this.
    since: Option<(usize, Row)>,
}

/// Nobody remembers what they tried longer ago than this, in decisions of their
/// own and in days.
pub(super) const RECENT: usize = 50;
const RECENT_DAYS: i64 = 30;
/// Less than this stands around the fields in a request.
const AROUND: usize = 512;

impl Offer {
    /// Somebody can also do it without being asked. If they entered something
    /// else that time, only they know whether that was the same thing.
    pub fn settle(&mut self, event: &Event) {
        if event.actor.id != self.actor || event.request.room != self.room {
            return;
        }
        self.later += 1;
        let same = |decision: &&Decision| decision.action == self.decision.action;
        let decision = event.decided();
        let Some(decision) = decision.as_deref().filter(same) else {
            return;
        };
        self.done |= *decision == self.decision;
        let mut fixed = self.decision.args.iter();
        if fixed.all(|(name, value)| {
            self.typed.contains(name) || decision.args.get(name) == Some(value)
        }) {
            let mut typed = decision.args.clone();
            typed.retain(|name, _| self.typed.contains(name));
            let alike = self.since.as_ref().map(|(_, since)| self.alike(since));
            if alike.is_none_or(|alike| self.alike(&typed) >= alike) {
                self.since = Some((event.seq, typed));
            }
        }
    }

    /// The same file without its bad line has most of these lines. What they do
    /// after that is about something else.
    fn alike(&self, typed: &Row) -> usize {
        let shared = typed.iter().filter_map(|(name, value)| {
            let then = self.decision.args.get(name)?;
            Some(match (then.as_str(), value.as_str()) {
                (Some(then), Some(text)) => reading::shared(then, text),
                _ => usize::from(then == value),
            })
        });
        shared.sum()
    }
}

impl Journal {
    /// The last attempts of one person in a room from before an update that can
    /// still matter to them: what the app got wrong lately, and what a rule
    /// turned away if they tried nothing after it.
    fn earlier_tries(&self, actor: &Actor, name: &str) -> Vec<usize> {
        let Some(update) = self.upgrades.last() else {
            return vec![];
        };
        let mine = self.refusals.iter().enumerate().rev().filter(|(_, item)| {
            item.actor == *actor && item.request.room == name && item.after <= update.after
        });
        let mine: Vec<_> = mine.take(50).collect();
        let last = mine.first().map(|(index, _)| *index);
        // Earlier versions didn't say whose mistake it was.
        let tries = mine.into_iter().filter(|(index, item)| {
            self.lately(item)
                && (item.code == refusals::FAULT || item.label.is_empty() || Some(*index) == last)
        });
        tries.map(|(index, _)| index).collect()
    }

    /// Whether the person made this attempt in the last few weeks, if the app
    /// asks for the date.
    fn lately(&self, item: &Refusal) -> bool {
        let day = |clock: &Option<Clock>| calendar::read_date(clock.as_ref()?.day());
        match (day(&item.clock), day(&self.moment)) {
            (Some(then), Some(now)) => now - then <= RECENT_DAYS,
            _ => true,
        }
    }

    /// Whether a rule turned it away, and they went on with something else after
    /// that. `later` says if they decided anything before the update.
    pub(super) fn left_behind(
        &self,
        actor: &Actor,
        index: usize,
        later: impl Fn(usize, usize) -> bool,
    ) -> bool {
        let item = &self.refusals[index];
        let update = self.upgrades.last().map_or(0, |update| update.after);
        let more = || {
            self.refusals[index + 1..].iter().any(|next| {
                next.actor == *actor
                    && next.request.room == item.request.room
                    && next.after <= update
            })
        };
        item.code != refusals::FAULT
            && !item.label.is_empty()
            && (more() || later(item.after, update))
    }

    /// The ones nobody has looked at since the update, with the step each was
    /// made on and the decisions before it.
    pub(super) fn undecided(&self, actor: &Actor, name: &str) -> Vec<(usize, usize, usize)> {
        let mut tries = self.earlier_tries(actor, name);
        tries.retain(|index| !self.offers.contains_key(index));
        let found = tries.into_iter().map(|index| {
            let item = &self.refusals[index];
            (index, item.request.at, item.after)
        });
        found.collect()
    }

    /// Try one again with today's program. It needs the step it was made on.
    pub(super) fn offer(&self, app: &App, index: usize) -> Option<Offer> {
        let refusal = &self.refusals[index];
        if refusal.emptied {
            return None;
        }
        let name = &refusal.request.room;
        let base = self.holding(name, refusal.request.at).ok()?;
        let base = base.snapshot(refusal.request.at).ok()?;
        let era = self.app_at(app, base);
        // It can be about the day it was made on, so try it on that day.
        let then = refusal.clock.as_ref().or(self.moment.as_ref());
        let clock = app.when(then).ok()?.or(refusal.clock.clone());
        let base = refusal.on(era, base);
        let base = &*base.at(clock.as_ref(), None);
        let attempt = era.attempted_by(base, refusal).ok()?;
        if attempt.drafted_by.is_some() {
            return None;
        }
        let mut then = self.modernize(app, None, base).ok()?;
        then.state.limited = true;
        then.state.me = app.who(&refusal.actor.id);
        let at = refusal.request.at;
        let next = app.run(&then.state, at, Some(&attempt)).ok()??;
        // It can go through by doing nothing, and that finishes nothing.
        let none = Names::new();
        if next.idle(&row_changes(app, app, &then.state, &next.state, &none)) {
            return None;
        }
        let decision = Decision {
            action: attempt.action,
            args: attempt.args,
        };
        let view = app.screen(&then.state, attempt.role, false).ok()?;
        let choices = || view.choices.iter().filter(|it| it.matches(&decision));
        // Two buttons can do the same. They pressed the one with these words.
        let pressed = choices().find(|it| it.label == refusal.label);
        let choice = pressed.or_else(|| choices().next())?.clone();
        let typed: Names = choice.fields.into_iter().map(|it| it.name).collect();
        // An update can turn a file into a box to type in, which has less room.
        let mut fields = app.in_short(&decision.action, &decision.args);
        fields.retain(|name, _| typed.contains(name));
        if serde_json::to_vec(&fields).ok()?.len() + AROUND > MAX_REQUEST {
            return None;
        }
        Some(Offer {
            actor: refusal.actor.id.clone(),
            room: name.clone(),
            decision,
            words: (choice.label, choice.detail),
            typed,
            done: false,
            later: 0,
            since: None,
        })
    }

    /// What this person tried before an update, could not do, and can do now.
    /// `now` has the rows of the last step.
    pub(super) fn unfinished(
        &self,
        app: &App,
        actor: &Actor,
        name: &str,
        now: &State,
    ) -> Result<Vec<Value>> {
        let room = self.room(name)?;
        let mut view = None;
        let mut found: Vec<(&Offer, Value)> = vec![];
        for index in self.earlier_tries(actor, name) {
            let Some(Some(offer)) = self.offers.get(&index) else {
                continue;
            };
            let decision = &offer.decision;
            if offer.done
                || offer.later > RECENT
                || found.iter().any(|(known, _)| known.decision == *decision)
            {
                continue;
            }
            if view.is_none() {
                view = Some(app.screen(now, actor.role, false)?);
            }
            // Pressing it must still do what the button said at the time. The
            // words change with the rows: the same cart can hold other things.
            let same = |item: &Choice| {
                let words = (&offer.words.0, &offer.words.1) == (&item.label, &item.detail);
                words && item.matches(decision)
            };
            let mut choices = view.iter().flat_map(|view| &view.choices).enumerate();
            let Some((number, choice)) = choices.find(|(_, item)| same(item)) else {
                continue;
            };
            let attempt = Attempt {
                role: actor.role,
                drafted_by: None,
                drafted_at: None,
                drafted_me: None,
                through: None,
                action: decision.action.clone(),
                args: decision.args.clone(),
            };
            if app.run(now, room.revision(), Some(&attempt)).is_err() {
                continue;
            }
            let fields = choice.fields.iter();
            let fields: Row = fields
                .map(|field| (field.name.clone(), decision.args[&field.name].clone()))
                .collect();
            let short = |args: &Row| app.in_short(&decision.action, args);
            // What is a box to type in now can have been a file then.
            let since = offer.since.as_ref().map(|(seq, args)| {
                let era = self.upgrades.partition_point(|it| it.after < *seq);
                let then = self.past.get(era).map_or(app, AsRef::as_ref);
                let mut told = then.in_short(&decision.action, args);
                let shorter = |(name, it): &(String, Value)| args[name] != *it;
                told.extend(short(args).into_iter().filter(shorter));
                told
            });
            let refusal = &self.refusals[index];
            let mut item = json!({"number":index + 1,"label":choice.label,"choice":number + 1,
                "fields":short(&fields),"since":since,"reason":refusal.reason,
                "fault":refusal.code == refusals::FAULT});
            if let Some(clock) = &refusal.clock {
                item["when"] = json!(clock.now);
            }
            found.push((offer, item));
        }
        let made = found.iter();
        let made =
            made.map(|(offer, _)| (&offer.decision, offer.since.as_ref().map(|(_, row)| row)));
        let told = app.apart(&made.collect::<Vec<_>>());
        for ((_, item), (line, same)) in found.iter_mut().zip(told) {
            for (key, about) in [("line", line), ("same", same)] {
                if !about.is_empty() {
                    item[key] = json!(about);
                }
            }
        }
        Ok(found.into_iter().map(|(_, item)| item).collect())
    }

    /// What this person filled in for something they can do now.
    pub(super) fn entered(&self, actor: &Actor, number: usize) -> Result<Value> {
        let index = number.checked_sub(1);
        let offer = index.and_then(|index| self.offers.get(&index)?.as_ref());
        let offer = offer.filter(|offer| offer.actor == actor.id);
        let offer = offer.context("There is nothing left of that attempt.")?;
        let typed = offer.typed.iter();
        let fields: Row = typed
            .filter_map(|name| Some((name.clone(), offer.decision.args.get(name)?.clone())))
            .collect();
        Ok(json!({"fields":fields}))
    }

    /// Report one attempt that was turned away. The first is 1.
    pub(super) fn report_on(
        &self,
        app: &App,
        image: Image,
        number: usize,
        before: &[Event],
        text: bool,
    ) -> Result<Report> {
        let (app, base, attempt) = self.made_on(app, number)?;
        let before = before.iter().map(Earlier::of).collect();
        if let Some(why) = outgrown(&self.attempt(number)?.reason) {
            let halt = app.halt(&base.state, latest(&base.state), Some(&attempt));
            ensure!(halt.is_some(), why);
        }
        Report::new(app, image, &base.state, Some(attempt), before, text)
    }

    /// The program and the step of one attempt.
    fn made_on<'a>(
        &'a self,
        app: &'a App,
        number: usize,
    ) -> Result<(&'a App, Cow<'a, Snapshot>, Attempt)> {
        let refusal = self.attempt(number)?;
        ensure!(
            refusal.code != "stale_proposal",
            "That draft was out of date when somebody approved it. There is no mistake to repeat."
        );
        ensure!(
            !refusal.emptied,
            "What was sent with that attempt isn't kept any more. Attempts with a file came after it."
        );
        let input = &refusal.request;
        let base = self.holding(&input.room, input.at)?.snapshot(input.at)?;
        let app = self.app_at(app, base);
        let base = refusal.on(app, base);
        let attempt = app.attempted_by(&base, refusal)?;
        Ok((app, base, attempt))
    }

    /// Its error and its place, without anything that came from a row.
    pub(super) fn failure(&self, app: &App, number: usize) -> Result<Value> {
        let at = self.attempt(number)?.request.at;
        let (app, base, attempt) = self.made_on(app, number)?;
        let halt = app.halt(&base.state, at, Some(&attempt));
        let halt = halt.context("This no longer fails.")?;
        Ok(
            json!({"app":app.program.workspace,"version":app.fingerprint,
            "action":attempt.action,"error":numberless(&halt.plain),"place":app.place(&halt)?}),
        )
    }

    pub(super) fn attempt(&self, number: usize) -> Result<&Refusal> {
        let index = number.checked_sub(1);
        index
            .and_then(|index| self.refusals.get(index))
            .with_context(|| format!("There is no attempt {number} in this session."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTES: &str = r#"app Notes

table notes { id: Int, text: Text }

pub(web) spark double(count: Int):
    needs notes.write
    var text = "0123456789abcdef"
    for i in 1 to 16:
        text = text + text
    var list = [text]
    for i in 1 to count:
        list = list + list
    notes.insert(text: "{len(list)} texts")

page "Notes":
    needs notes.read
    form "Double" -> double:
        field count "Count"
"#;

    /// Sixteen million letters are nothing for a computer. Somebody who tries
    /// more could take all its memory, and an update looks at that by itself.
    #[test]
    fn an_update_does_not_try_what_takes_too_much() {
        let program = crate::language::compile(NOTES).unwrap();
        let grants = program.grants();
        let app = App::new(program, State::default(), grants).unwrap();
        let person = Actor {
            id: "Ada".into(),
            role: Role::Reviewer,
        };
        let mut journal = Journal::new(&app);
        let press = json!({"op":"change","room":"main","at":0,"id":"1",
            "action":{"kind":"choose","choice":1,"fields":{"count":4}}});
        let press = serde_json::from_value(press).unwrap();
        assert_eq!(
            journal.dispatch(&app, &person, press, |_| Ok(())).status,
            422
        );
        let refusal = journal.refused.take().unwrap();
        assert_eq!(refusal.reason, HEAVY);
        journal.keep(&app, refusal).unwrap();
        assert!(journal.offer(&app, 0).is_none());
    }

    const LIST: &str = r#"app List

table names { id: Int, name: Text }

pub(web) spark add(list: Text):
    needs names.write
    let lines = split(list, "\n")
    names.insert(id: len(lines) / names.count(), name: lines[0])

page "List":
    needs names.read
    metric "Names" names.count()
    form "Add" -> add { field list "Names" }
"#;

    /// A few hundred kilobytes, and the same in each of the steps before it.
    #[test]
    fn a_report_has_room_for_one_large_file() {
        let program = crate::language::compile(LIST).unwrap();
        let (rows, grants) = (program.seed("{}").unwrap(), program.grants());
        let app = App::new(program, rows.clone(), grants.clone()).unwrap();
        let image = Image {
            source: LIST.into(),
            seed: "{}".into(),
            grants,
            tenant: None,
            drill_seed: None,
        };
        let line = |n: usize| format!("01-07-2026;Name {n};{};1,00;a\r\n", 10_000_000 + n);
        let file: String = (0..18_000).map(line).collect();
        assert!(file.len() > 600_000, "{}", file.len());
        let args = Row::from([("list".into(), json!(file))]);
        let attempt = Attempt {
            role: Role::Reviewer,
            drafted_by: None,
            drafted_at: None,
            drafted_me: None,
            through: None,
            action: "add".into(),
            args: args.clone(),
        };
        let earlier = Earlier {
            action: "add".into(),
            args,
        };
        for text in [false, true] {
            let before = vec![earlier.clone(); 10];
            let report = Report::new(
                &app,
                image.clone(),
                &rows,
                Some(attempt.clone()),
                before,
                text,
            );
            let report = report.unwrap();
            assert!(report.runs() && !json!(report).to_string().contains("Name 17"));
            let list = report.attempt.unwrap().args["list"]
                .as_str()
                .unwrap()
                .to_owned();
            assert_eq!(list.lines().count(), 18_000);
            let known = report.before[9].args["list"].as_str().unwrap();
            assert!(known.len() < 1_100 && known.ends_with('…'), "{known}");
            assert!(list.starts_with(known.trim_end_matches('…')), "{known}");
        }
    }
}
