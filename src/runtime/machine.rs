use super::*;
use crate::language::{Assignments, Each, Filter, Function, Name, Source};
use anyhow::bail;
use std::fmt::Write as _;
use std::{
    borrow::Cow,
    collections::{BTreeSet, HashMap},
};
mod builtins;
mod columns;
mod file;
pub use file::File;
use file::Sheet;
mod fuse;
pub(crate) use file::{Files, fits_a_name};
mod limits;
mod locals;
pub(crate) use limits::weight;
use limits::{FAR_LARGEST, Limits, ROW};
use locals::Local;
mod lookup;
pub(super) use locals::Locals;
use lookup::{Found, Index};
pub(super) mod screen;
pub(crate) use builtins::{NO_CLOCK, NOBODY};
pub use builtins::{before, decimal, measured};

#[derive(Default)]
struct Reads {
    all: bool,
    ids: BTreeSet<i64>,
}

impl Reads {
    fn point(&mut self, id: i64) {
        if !self.all {
            self.ids.insert(id);
        }
    }

    // Observation order is part of the durable journal format. After a scan
    // it covers every original row and every insert, in the order of their
    // IDs, and says which of them are gone.
    fn collect(
        seen: BTreeMap<String, Self>,
        base: &State,
        state: &State,
        version: i64,
    ) -> (Vec<Observation>, BTreeMap<String, usize>) {
        let mut records = Vec::new();
        let mut sizes = BTreeMap::new();
        for (table, reads) in seen {
            let before = &base[&table];
            let after = &state[&table];
            let observe = |id, old: Option<&Record>, new: Option<&Record>| Observation {
                table: table.clone(),
                id,
                version: old.map(|r| r.version),
                before: old.map(|r| r.fields.clone()),
                after: new
                    .filter(|r| r.version == version)
                    .map(|r| r.fields.clone()),
                deleted: old.is_some() && new.is_none(),
            };
            if reads.all {
                sizes.insert(table.clone(), before.size());
                let unchanged = before.ptr_eq(after);
                records.reserve(after.size());
                let mut gone = match unchanged {
                    true => vec![],
                    false => before.keys().filter(|id| !after.contains_key(id)).collect(),
                }
                .into_iter()
                .peekable();
                for (id, new) in after {
                    while let Some(lost) = gone.next_if(|lost| *lost < id) {
                        records.push(observe(*lost, before.get(lost), None));
                    }
                    let old = if unchanged { Some(new) } else { before.get(id) };
                    records.push(observe(*id, old, Some(new)));
                }
                records.extend(gone.map(|lost| observe(*lost, before.get(lost), None)));
            } else {
                let ids = reads.ids.into_iter();
                records.extend(ids.map(|id| observe(id, before.get(&id), after.get(&id))));
            }
        }
        (records, sizes)
    }
}

/// Outputs needed by the caller. All modes evaluate the same program,
/// including provider checks, instruction limits and every await.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Capture {
    Decisions,
    #[cfg(any(feature = "native", feature = "playback"))]
    Preview,
    Journal,
}

/// Enough for one loop over 100,000 rows. A page or an action that needs all
/// of it takes a few hundredths of a second.
pub(crate) const BUDGET: usize = 1_000_000;
/// The same for a call from a terminal, where a text of 20 MB can come from a
/// file. It takes some seconds to use all of it.
pub(super) const FAR_BUDGET: usize = 200_000_000;

/// How many steps something can take on this channel in a session.
pub(crate) fn room_on(channel: &str) -> usize {
    match channel {
        TERMINAL => FAR_BUDGET,
        _ => BUDGET,
    }
}

/// The channel of a terminal. A decision in a session has it on record, so a
/// replay gets the same room.
pub(crate) const TERMINAL: &str = "cli";

/// The bytes of one text that a program puts together.
const LONGEST: usize = 1_048_576;

/// How many sentences somebody gets to see after a decision, and how many
/// letters of each.
const SENTENCES: usize = 10;
const LETTERS: usize = 500;
/// The same in a terminal, which has no page to look at.
const FAR_SENTENCES: usize = 1_000;
const FAR_LETTERS: usize = 10_000;

struct Machine<'a> {
    app: &'a Program,
    state: Cow<'a, State>,
    version: i64,
    capture: Capture,
    seen: BTreeMap<String, Reads>,
    effects: Vec<Effect>,
    answers: &'a [Answer],
    cursor: usize,
    /// Whether this is a call from a terminal, which has more room.
    far: bool,
    /// How many random numbers this decision has used.
    draws: u64,
    budget: usize,
    /// None for something that was saved.
    limits: Option<Limits>,
    grants: &'a Names,
    channel: &'a str,
    projection: Projection,
    paint: bool,
    offline: bool,
    trace: Option<&'a Trace>,
    meter: Option<Meter>,
    /// The steps left for what a trace notes about rows that were left out.
    notes: usize,
    /// How to find rows by what they hold, for columns that are looked at again.
    indexes: Vec<Index>,
    /// Totals that took a look at every row, until a row changes. A list can
    /// show the same one next to each of its rows.
    totals: HashMap<(usize, Vec<Value>), Value>,
    /// What is the same for every row in the condition of a loop that is
    /// looking for its rows, once the first of them asked for it.
    once: Vec<(usize, Option<Value>)>,
    /// The rows that forms on this page offer, by where they come from.
    lists: Vec<Offer<'a, screen::Listed>>,
    /// The same for the texts that they suggest.
    texts: Vec<Offer<'a, String>>,
    said: Vec<String>,
    /// Which files somebody asked for, and the one that is being written.
    files: Files,
    sheet: Option<Sheet>,
    /// The replies of a fuse that begins again.
    going: Option<fuse::Going>,
}

/// Where each list of rows comes from, what its conditions compare with, and
/// what a form has of those rows.
type Offer<'a, T> = (&'a Source, Vec<Value>, Arc<Vec<T>>);

/// What somebody wants to know about the rows that fit.
#[derive(Clone, Copy)]
enum Total<'e> {
    Count,
    Sum(&'e str),
    /// The highest value of a column, or the lowest.
    Extreme(&'e str, bool),
}

enum Flow {
    Next,
    Break,
    Continue,
    Return(Value),
    Wait(Box<Wait>),
}

impl Flow {
    /// What comes after a loop whose body went like this, if it has no more
    /// rounds.
    fn ends(self) -> Option<Self> {
        match self {
            Self::Next | Self::Continue => None,
            Self::Break => Some(Self::Next),
            flow => Some(flow),
        }
    }
}

/// A part of a value. Nobody copies it if the whole stays where it is.
fn part<'v>(
    whole: Cow<'v, Value>,
    find: impl Fn(&Value) -> Result<&Value>,
) -> Result<Cow<'v, Value>> {
    Ok(match whole {
        Cow::Borrowed(whole) => Cow::Borrowed(find(whole)?),
        Cow::Owned(whole) => Cow::Owned(find(&whole)?.clone()),
    })
}

impl<'a> Machine<'a> {
    fn new(
        app: &'a Program,
        state: Cow<'a, State>,
        version: i64,
        answers: &'a [Answer],
        grants: &'a Names,
        channel: &'a str,
    ) -> Self {
        Self {
            app,
            limits: state.limited.then(|| Limits::new(false)),
            far: false,
            state,
            version,
            capture: Capture::Decisions,
            answers,
            grants,
            channel,
            seen: BTreeMap::new(),
            effects: vec![],
            cursor: 0,
            draws: 0,
            budget: BUDGET,
            projection: Projection::default(),
            paint: true,
            offline: false,
            trace: None,
            meter: None,
            notes: BUDGET,
            indexes: vec![],
            totals: HashMap::new(),
            once: vec![],
            lists: vec![],
            texts: vec![],
            said: vec![],
            files: Files::None,
            sheet: None,
            going: None,
        }
    }

    /// In a session, a call from a terminal has more room than a page. A
    /// workspace and a run keep what they had.
    fn roomy(&mut self) {
        if self.channel == TERMINAL {
            self.far = true;
            self.budget = room_on(self.channel);
            self.limits = self.limits.take().map(|_| Limits::new(true));
        }
    }

    fn tick(&mut self) -> Result<()> {
        self.spend(1)
    }

    fn longest(&self) -> usize {
        match self.far {
            true => FAR_LARGEST as usize,
            false => LONGEST,
        }
    }

    fn spend(&mut self, steps: usize) -> Result<()> {
        self.budget = self.budget.checked_sub(steps).context(halt::EXHAUSTED)?;
        Ok(())
    }

    fn handle(&mut self, size: impl FnOnce() -> u64) -> Result<()> {
        self.limits.as_mut().map_or(Ok(()), |it| it.handle(size()))
    }

    /// For what stays after a statement: in a row, in an effect or on the page.
    fn keep(&mut self, size: impl FnOnce() -> u64) -> Result<()> {
        self.limits.as_mut().map_or(Ok(()), |it| it.keep(size()))
    }

    fn weigh(&mut self, value: &Value) -> Result<()> {
        self.limits.as_mut().map_or(Ok(()), |it| it.made(value))
    }

    /// A page only shows it. What an action does can depend on it.
    fn took(&self, what: &'static str, text: &Value) {
        if let Some(trace) = self.trace.filter(|_| self.capture == Capture::Journal) {
            trace.took(what, text);
        }
    }

    fn values(&mut self, args: &Assignments, vars: &Locals<'_, '_>) -> Result<Row> {
        let mut row = Row::new();
        for (key, expr) in args {
            row.insert(key.clone(), self.eval(expr, vars)?.into_owned());
        }
        Ok(row)
    }

    /// A projection never becomes a proposal. For a persistent action,
    /// record all dependencies, including rows excluded by a filter.
    fn reads_all(&mut self, table: &str) -> &Table {
        if self.capture == Capture::Journal {
            self.seen.entry(table.to_owned()).or_default().all = true;
        }
        &self.state[table]
    }

    /// The same for a function or a component. The arguments are in the order
    /// of what it takes. A row stays what it is, so nobody copies it.
    fn inputs(
        &mut self,
        params: &'a Fields,
        args: &Assignments,
        vars: &Locals<'_, '_>,
    ) -> Result<Locals<'a, 'a>> {
        let mut inputs = Locals::with_room(params.len());
        for ((name, _), (_, expr)) in params.iter().zip(args) {
            let row = match expr {
                Expr::Ref(row) => vars.row(row),
                _ => None,
            };
            let input = if let Some(row) = row {
                self.tick()?;
                Local::Record(row.clone())
            } else if let Expr::Got(table, id, None) = expr {
                self.tick()?;
                Local::Record(self.got(table, id, vars)?)
            } else {
                Local::Value(self.eval(expr, vars)?.into_owned())
            };
            inputs.bind(name, input);
        }
        Ok(inputs)
    }

    fn invoke(
        &mut self,
        (name, f): (&str, &'a Function),
        mut inputs: Locals<'a, '_>,
    ) -> Result<Value> {
        if let Some(trace) = self.trace {
            trace.called(name, || inputs.passed(), &self.state);
        }
        match self.block(&f.body, &mut inputs)? {
            Flow::Return(v) => Ok(v),
            Flow::Next if f.output.is_none() => Ok(Value::Null),
            _ => bail!("Missing return in {name}"),
        }
    }

    /// One function can call the next a thousand times over, so this and what
    /// comes before it take as little of the stack as they can.
    #[inline(never)]
    fn ask(&mut self, name: &str, args: &Assignments, vars: &Locals<'_, '_>) -> Result<Value> {
        let function = &self.app.functions[name];
        let inputs = self.inputs(&function.params, args, vars)?;
        self.invoke((name, function), inputs)
    }

    /// Nobody copies what a name stands for, or a text in the program. Only
    /// who keeps it does.
    fn eval<'v>(&mut self, e: &'v Expr, vars: &'v Locals<'_, '_>) -> Result<Cow<'v, Value>> {
        self.tick()?;
        let key = Trace::key(e);
        let Some(place) = self.once.iter().position(|(known, _)| *known == key) else {
            return self.work_out(e, vars);
        };
        if let Some(value) = self.once[place].1.clone() {
            self.aside(|machine| machine.eval(e, vars));
            self.weigh(&value)?;
            return Ok(Cow::Owned(value));
        }
        let value = self.work_out(e, vars)?;
        self.once[place].1 = Some(value.clone().into_owned());
        Ok(value)
    }

    /// What an expression holds that only a part of is needed. Where it has a
    /// name, all of it doesn't count as read.
    fn holding<'v>(&mut self, e: &'v Expr, vars: &'v Locals<'_, '_>) -> Result<Cow<'v, Value>> {
        let Expr::Ref(key) = e else {
            return self.eval(e, vars);
        };
        self.tick()?;
        vars.borrow(key)
    }

    fn work_out<'v>(&mut self, e: &'v Expr, vars: &'v Locals<'_, '_>) -> Result<Cow<'v, Value>> {
        let value = match e {
            Expr::Value(value) => Cow::Borrowed(value),
            Expr::Ref(name) => vars.borrow(name)?,
            Expr::Logic(left, and, right) => {
                let value = self.eval(left, vars)?;
                if let Some(trace) = self.trace {
                    trace.operand(left, *value == true);
                }
                if *value == *and {
                    let value = self.eval(right, vars)?;
                    if let Some(trace) = self.trace {
                        trace.operand(right, *value == true);
                    }
                    value
                } else {
                    value
                }
            }
            Expr::Otherwise(left, right) => {
                let value = self.eval(left, vars)?;
                if value.is_null() {
                    self.eval(right, vars)?
                } else {
                    value
                }
            }
            Expr::Item(list, at) => {
                let (list, at) = (self.holding(list, vars)?, self.eval(at, vars)?);
                part(list, |list| {
                    let items = list.as_array().context("Expected a Vec")?;
                    let at = at.as_i64().context("Expected an integer")?;
                    let item = usize::try_from(at).ok().and_then(|at| items.get(at));
                    item.with_context(|| {
                        format!(
                            "There is no item {at} in a list of {}. The first is 0.",
                            items.len()
                        )
                    })
                })?
            }
            Expr::Part(value, path) => part(self.holding(value, vars)?, |whole| {
                let mut names = path.split('.');
                let part = names.try_fold(whole, |part, name| part.get(name));
                part.context("Missing field")
            })?,
            Expr::Named(value, kind) => {
                let word = self.eval(value, vars)?;
                match self.app.called(kind, &word) {
                    Some(name) => Cow::Owned(name.into()),
                    None => word,
                }
            }
            Expr::Template(parts) if matches!(parts[..], [Expr::Value(Value::String(_))]) => {
                self.tick()?;
                let [Expr::Value(text)] = &parts[..] else {
                    bail!("Expected text")
                };
                let size = text.as_str().map_or(0, str::len);
                ensure!(size <= self.longest(), "Text limit exceeded");
                return Ok(Cow::Borrowed(text));
            }
            Expr::Invoke(name, args) => Cow::Owned(self.ask(name, args, vars)?),
            _ => Cow::Owned(self.make(e, vars)?),
        };
        self.weigh(&value)?;
        Ok(value)
    }

    /// What is there only once an expression is worked out.
    #[inline(never)]
    fn got(&mut self, table: &str, id: &Expr, vars: &Locals<'_, '_>) -> Result<Record> {
        let id = self.eval(id, vars)?.as_i64().context("Invalid row ID")?;
        let record = self.state[table].get(&id);
        if self.capture == Capture::Journal {
            let reads = self.seen.entry(table.to_owned()).or_default();
            match record {
                Some(_) => reads.point(id),
                // No single row explains why this one is missing.
                None => reads.all = true,
            }
        }
        let record = record.with_context(|| format!("Missing {table} #{id}"))?;
        Ok(record.clone())
    }

    fn make(&mut self, e: &Expr, vars: &Locals<'_, '_>) -> Result<Value> {
        Ok(match e {
            Expr::Compare(a, equal, b) => {
                let (left, right) = (self.eval(a, vars)?, self.eval(b, vars)?);
                if let Some(trace) = self.trace {
                    trace.compared(&left, &right);
                }
                ((left == right) == *equal).into()
            }
            Expr::Not(value) => (*self.eval(value, vars)? == false).into(),
            Expr::Binary(a, op, b) => {
                let left = self.eval(a, vars)?;
                let right = self.eval(b, vars)?;
                if let (Some(a), Some(b)) = (left.as_str(), right.as_str()) {
                    ensure!(a.len() + b.len() <= self.longest(), "Text limit exceeded");
                    let mut text = String::with_capacity(a.len() + b.len());
                    text.push_str(a);
                    text.push_str(b);
                    text.into()
                } else if let (Value::Array(a), Value::Array(b)) = (&*left, &*right) {
                    self.spend((a.len() + b.len()) / 4)?;
                    let (mut all, rest) = (left.into_owned(), right.into_owned());
                    if let (Value::Array(all), Value::Array(mut rest)) = (&mut all, rest) {
                        all.append(&mut rest);
                    }
                    all
                } else {
                    let a = left.as_i64().context("Expected an integer")?;
                    let b = right.as_i64().context("Expected an integer")?;
                    match op.as_bytes() {
                        b"<" => (a < b).into(),
                        b">" => (a > b).into(),
                        b"<=" => (a <= b).into(),
                        b">=" => (a >= b).into(),
                        op => {
                            let result = match op {
                                b"+" => a.checked_add(b),
                                b"-" => a.checked_sub(b),
                                b"*" => a.checked_mul(b),
                                b"/" | b"%" if b == 0 => bail!("Division by zero"),
                                b"/" => a.checked_div(b),
                                b"%" => a.checked_rem(b),
                                _ => bail!("Unknown integer operator"),
                            };
                            let n: Value = result.context("Integer out of range")?.into();
                            ensure!(Kind::Int.accepts(self.app, &n), "Integer out of range");
                            n
                        }
                    }
                }
            }
            Expr::Template(parts) => {
                let mut text = String::with_capacity(32);
                for part in parts {
                    self.fill(&mut text, part, vars)?;
                    ensure!(text.len() <= self.longest(), "Text limit exceeded");
                }
                text.into()
            }
            Expr::Record(args) => {
                let mut fields = serde_json::Map::new();
                for (key, expr) in args {
                    fields.insert(key.clone(), self.eval(expr, vars)?.into_owned());
                }
                Value::Object(fields)
            }
            Expr::List(items) => Value::Array(
                items
                    .iter()
                    .map(|i| self.eval(i, vars).map(Cow::into_owned))
                    .collect::<Result<_>>()?,
            ),
            Expr::Grouped(value) => {
                let number = self
                    .eval(value, vars)?
                    .as_i64()
                    .context("Expected an integer")?;
                let sign = if number < 0 { "-" } else { "" };
                let text = format!("{sign}{}", builtins::grouped(number.unsigned_abs()));
                self.figure(text).into()
            }
            Expr::Dated(a, op, b) => {
                let (a, b) = (self.eval(a, vars)?, self.eval(b, vars)?);
                self.dated(op, &a, &b)?
            }
            Expr::Call(function, args) => {
                // None of them takes more than three.
                let mut own = [const { Cow::Borrowed(&Value::Null) }; 3];
                for (place, arg) in own.iter_mut().zip(args) {
                    *place = self.eval(arg, vars)?;
                }
                let count = args.len().min(own.len());
                self.call(*function, &own.each_ref().map(Cow::as_ref)[..count])?
            }
            Expr::Range(..) => bail!("Only a loop goes from one value to another"),
            Expr::ReplaceOnce(source, before, after) => {
                let source = self.eval(source, vars)?;
                let before = self.eval(before, vars)?;
                let after = self.eval(after, vars)?;
                if let Some(trace) = self.trace {
                    trace.compared(&source, &before);
                }
                let text = source.as_str().context("Expected Text")?;
                let from = before.as_str().context("Expected Text")?;
                let to = after.as_str().context("Expected Text")?;
                ensure!(
                    !from.is_empty(),
                    "replace_once needs nonempty text to match"
                );
                let at = text.find(from).context("replace_once found no match")?;
                // rfind also catches overlapping matches, e.g. "aa" in "aaa".
                ensure!(
                    text.rfind(from) == Some(at),
                    "replace_once found multiple matches"
                );
                ensure!(
                    text.len() - from.len() + to.len() <= self.longest(),
                    "Text limit exceeded"
                );
                text.replacen(from, to, 1).into()
            }
            Expr::Join(list, separator) => {
                let items = self.eval(list, vars)?;
                let separator = self.eval(separator, vars)?;
                let mut result = String::new();
                for (i, item) in items
                    .as_array()
                    .context("Expected a Vec")?
                    .iter()
                    .enumerate()
                {
                    if i > 0 {
                        result.push_str(separator.as_str().context("Expected text")?);
                    }
                    result.push_str(item.as_str().context("Expected text")?);
                    ensure!(result.len() <= self.longest(), "Text limit exceeded");
                }
                result.into()
            }
            // How long a list is doesn't depend on what is in it.
            Expr::Len(list) => match &*self.holding(list, vars)? {
                Value::Array(items) => items.len().into(),
                text @ Value::String(_) => {
                    if matches!(**list, Expr::Ref(_)) {
                        self.weigh(text)?;
                    }
                    self.took("length", text);
                    text.as_str().unwrap_or_default().chars().count().into()
                }
                _ => bail!("Expected vector"),
            },
            Expr::Count(table, None) => self.reads_all(table).size().into(),
            Expr::Count(table, Some((field, expr))) => {
                let expected = self.eval(expr, vars)?;
                let trace = self.trace;
                let mut column = Column::new(field);
                self.lookup(table, &[(field, Cow::Borrowed(&expected))], true)?
                    .iter()
                    .filter(|row| {
                        let cell = column.of(&row.fields);
                        if let Some(trace) = trace {
                            trace.compared(cell, &expected);
                        }
                        cell == &*expected
                    })
                    .count()
                    .into()
            }
            Expr::Sum(table, field) => self.total(e, table, Total::Sum(field), &[], vars)?,
            Expr::Among(table, None, filters) => {
                self.total(e, table, Total::Count, filters, vars)?
            }
            Expr::Among(table, Some(field), filters) => {
                self.total(e, table, Total::Sum(field), filters, vars)?
            }
            Expr::Extreme(table, field, highest, filters) => {
                self.total(e, table, Total::Extreme(field, *highest), filters, vars)?
            }
            Expr::Insert(table, values) => self.insert(table, values, vars)?.into(),
            Expr::Got(table, id, column) => {
                let row = self.got(table, id, vars)?;
                let column = column.as_ref().context("Expected a column")?;
                let value = row.fields.get(column);
                let value = value.with_context(|| format!("Missing {table}.{column}"))?;
                self.weigh(value)?;
                value.clone()
            }
            Expr::Value(_)
            | Expr::Ref(_)
            | Expr::Logic(..)
            | Expr::Otherwise(..)
            | Expr::Item(..)
            | Expr::Part(..)
            | Expr::Named(..)
            | Expr::Invoke(..) => self.work_out(e, vars)?.into_owned(),
        })
    }

    /// Put one part of a text at the end of what is there.
    #[inline]
    fn fill(&mut self, text: &mut String, part: &Expr, vars: &Locals<'_, '_>) -> Result<()> {
        if let Expr::Value(Value::String(s)) = part {
            // Literal segments need no intermediate JSON string.
            self.tick()?;
            text.push_str(s);
        } else {
            match &*self.eval(part, vars)? {
                Value::String(s) => text.push_str(s),
                Value::Number(number) => builtins::digits(text, number)?,
                v => write!(text, "{v}")?,
            }
        }
        Ok(())
    }

    /// `all += more` and `all = "{all}{more}"` put it at the end of what is
    /// there. A loop would otherwise copy everything again in each round.
    /// Nothing is said about any other new value.
    #[inline(never)]
    fn grow(&mut self, name: &str, expr: &Expr, vars: &mut Locals<'_, '_>) -> Result<bool> {
        let Some((value, _)) = vars.end(name) else {
            return Ok(false);
        };
        let held = value.as_str().map(str::len);
        let (mut first, mut parts) = (expr, vec![]);
        if let Expr::Template(all) = expr
            && let [Expr::Value(Value::String(before)), held, rest @ ..] = &all[..]
            && before.is_empty()
        {
            first = held;
            parts.extend(rest);
        }
        let text = !parts.is_empty();
        while let Expr::Binary(left, op, right) = first
            && op == "+"
            && !text
        {
            first = left;
            parts.push(right);
        }
        if parts.is_empty() || !matches!(first, Expr::Ref(held) if **held == *name) {
            return Ok(false);
        }
        if !text {
            parts.reverse();
        }
        // As many steps as the same expression takes anywhere else.
        self.spend(if text { 3 } else { parts.len() + 1 })?;
        let (mut words, mut items) = (String::new(), vec![]);
        for part in parts {
            if let Some(held) = held {
                match text {
                    true => self.fill(&mut words, part, vars)?,
                    false => {
                        words.push_str(self.eval(part, vars)?.as_str().context("Expected text")?)
                    }
                }
                ensure!(held + words.len() <= self.longest(), "Text limit exceeded");
            } else {
                let Value::Array(mut more) = self.eval(part, vars)?.into_owned() else {
                    bail!("Expected a Vec")
                };
                self.spend(more.len() / 4)?;
                items.append(&mut more);
            }
        }
        let Some((value, weighs)) = vars.end(name) else {
            return Ok(false);
        };
        if let Some(limits) = &mut self.limits {
            if *weighs == 0 {
                *weighs = weight(value);
            }
            let size = items.iter().map(|item| 32 + weight(item)).sum::<u64>();
            limits.grew(weighs, size + words.len() as u64)?;
        }
        match value {
            Value::String(text) => text.push_str(&words),
            Value::Array(all) => all.append(&mut items),
            _ => {}
        }
        Ok(true)
    }

    fn total(
        &mut self,
        e: &Expr,
        table: &str,
        total: Total<'_>,
        filters: &[Filter],
        vars: &Locals<'_, '_>,
    ) -> Result<Value> {
        let values = filters
            .iter()
            .map(|filter| self.eval(&filter.value, vars).map(Cow::into_owned))
            .collect::<Result<_>>()?;
        // An index makes `column == value` cheap. Nothing does that for the
        // others, so they are only worked out once.
        let once = !filters.iter().any(|filter| filter.op == "==") && !self.small(table);
        let key = (Trace::key(e), values);
        if let Some(known) = once.then(|| self.totals.get(&key)).flatten() {
            return Ok(known.clone());
        }
        let values = &key.1;
        let trace = self.trace;
        // A wider accumulator allows mixed signed rows to cancel
        // without an order-dependent overflow in the partial sum.
        let (mut count, mut sum, mut extreme) = (0_i64, 0_i128, &Value::Null);
        let found = self.filtered(table, filters, values)?;
        let columns = filters.iter().map(|filter| Column::new(&filter.column));
        let mut columns: Vec<_> = columns.collect();
        let mut own = Column::new(match total {
            Total::Count => "",
            Total::Sum(column) | Total::Extreme(column, _) => column,
        });
        'rows: for row in found.iter() {
            for ((filter, value), column) in filters.iter().zip(values).zip(&mut columns) {
                let cell = column.of(&row.fields);
                if let Some(trace) = trace {
                    trace.compared(cell, value);
                }
                if !filter.fits(cell, value)? {
                    continue 'rows;
                }
            }
            match total {
                Total::Count => count += 1,
                // A column of type Int? has none where there is nothing to add.
                Total::Sum(_) => sum += i128::from(own.of(&row.fields).as_i64().unwrap_or(0)),
                Total::Extreme(_, highest) => {
                    let cell = own.of(&row.fields);
                    let beats = |other| builtins::compare(cell, other).is_gt() == highest;
                    if !cell.is_null() && (extreme.is_null() || beats(extreme)) {
                        extreme = cell;
                    }
                }
            }
        }
        let value: Value = match total {
            Total::Count => count.into(),
            Total::Sum(_) => {
                let sum = i64::try_from(sum).ok().map(Value::from);
                let sum = sum.filter(|sum| Kind::Int.accepts(self.app, sum));
                sum.context("Integer out of range")?
            }
            Total::Extreme(..) => extreme.clone(),
        };
        if once {
            let limits = self.limits.as_mut();
            if limits.is_some_and(|limits| limits.crowds(&key.1)) {
                self.totals.clear();
            }
            self.totals.insert(key, value.clone());
        }
        Ok(value)
    }

    /// The rows that conditions between the brackets of `count` or `sum` need.
    fn filtered<'s>(
        &mut self,
        table: &str,
        filters: &'s [Filter],
        values: &'s [Value],
    ) -> Result<Found<'s>> {
        let sides: Vec<_> = filters
            .iter()
            .zip(values)
            .filter(|(filter, _)| filter.op == "==")
            .map(|(filter, value)| (filter.column.as_str(), Cow::Borrowed(value)))
            .collect();
        self.lookup(table, &sides, true)
    }

    /// Run the body for each whole number or day, with both ends. They can be
    /// far apart, so there never is a list.
    #[inline(never)]
    fn range(
        &mut self,
        name: &'a str,
        (first, last): (&Expr, &Expr),
        body: &'a [Step],
        vars: &mut Locals<'a, '_>,
    ) -> Result<Flow> {
        let (first, last) = (self.eval(first, vars)?, self.eval(last, vars)?);
        let dates = first.is_string();
        let place = |value: &Value| match value.as_str() {
            Some(date) => calendar::read_date(date).context("Expected a date"),
            None => value.as_i64().context("Expected an integer"),
        };
        for at in place(&first)?..=place(&last)? {
            self.tick()?;
            let item = match dates {
                true => calendar::show_date(at)?.into(),
                false => at.into(),
            };
            let mark = vars.len();
            vars.bind(name, Local::Value(item));
            let start = self.projection.choices.len();
            let flow = self.block(body, vars);
            let flow = flow.map_err(|error| Halt::round(error, at))?;
            self.belong(start, at)?;
            vars.truncate(mark);
            if let Some(flow) = flow.ends() {
                return Ok(flow);
            }
        }
        Ok(Flow::Next)
    }

    /// How many rows a loop takes at most.
    fn most(&mut self, each: &Each, vars: &Locals<'_, '_>) -> Result<usize> {
        let Some(limit) = &each.limit else {
            return Ok(usize::MAX);
        };
        let most = self.eval(limit, vars)?;
        let most = most.as_i64().context("Expected an integer")?;
        ensure!(
            most >= 0,
            "`limit` is how many rows to take at most, so it can't be {most}"
        );
        Ok(usize::try_from(most).unwrap_or(usize::MAX))
    }

    #[inline(never)]
    fn each(&mut self, step: &'a Step, each: &'a Each, vars: &mut Locals<'a, '_>) -> Result<Flow> {
        let most = self.most(each, vars)?;
        if most == 0 {
            return Ok(Flow::Next);
        }
        // As below, the rows are those at the start of the loop.
        let first = each.by.first();
        if each.limit.is_some()
            && each.filter.is_none()
            && first.is_none_or(|order| order.column == "id")
        {
            // Nobody has to look at the other ones.
            let rows = self.reads_all(&each.table).clone();
            self.spend(most.min(rows.size()))?;
            let chosen = match first.is_some_and(|order| order.desc) {
                true => rows.values().rev().take(most).collect(),
                false => rows.values().take(most).collect(),
            };
            return self.visit(each, chosen, vars);
        }
        // All of them are checked before the body runs for the first one.
        let mark = self.once.len();
        let sides = match &each.filter {
            Some(test) => {
                self.settle(&each.table, &each.name, test);
                self.sides(&each.table, (&each.name, test, &[]), vars)
            }
            None => vec![],
        };
        let found = self.lookup(&each.table, &sides, false)?;
        let mut chosen = Vec::new();
        for record in found.iter() {
            let mark = vars.len();
            let mut fits = true;
            if let Some(filter) = &each.filter {
                let out = found.excludes(record);
                if out && self.trace.is_none() {
                    continue;
                }
                vars.bind(&each.name, Local::Record(record.clone()));
                fits = if out {
                    self.aside(|machine| machine.eval(filter, vars));
                    false
                } else {
                    *self.eval(filter, vars)? == true
                };
                vars.truncate(mark);
                if let Some(trace) = self.trace {
                    trace.went(step, fits);
                }
            }
            if fits {
                chosen.push(record);
                if each.by.is_empty() && chosen.len() == most {
                    break;
                }
            }
        }
        self.once.truncate(mark);
        if !each.by.is_empty() {
            self.spend(chosen.len())?;
            self.handle(|| builtins::keys(&chosen, &each.by))?;
            let worked = self.worked(each, &chosen, vars)?;
            builtins::sort(&mut chosen, &each.by, worked);
            if chosen.len() > 1 {
                let columns = each.by.iter().filter(|order| order.worked.is_none());
                for order in columns.filter(|order| order.among.is_empty()) {
                    (chosen.iter()).for_each(|row| self.took("order", &row.fields[&order.column]));
                }
            }
            chosen.truncate(most);
        }
        self.visit(each, chosen, vars)
    }

    /// The values that an order works out, for each of these rows.
    fn worked(
        &mut self,
        each: &'a Each,
        rows: &[&Record],
        vars: &mut Locals<'a, '_>,
    ) -> Result<Vec<Vec<Value>>> {
        let by: Vec<_> = (each.by.iter())
            .filter_map(|order| Some((order, order.worked.as_ref()?)))
            .collect();
        if by.is_empty() {
            return Ok(vec![]);
        }
        let once = self.once.len();
        for (_, value) in &by {
            self.settle(&each.table, &each.name, value);
        }
        let mut found = Vec::with_capacity(rows.len());
        for &record in rows {
            let mark = vars.len();
            vars.bind(&each.name, Local::Record(record.clone()));
            let mut values = Vec::with_capacity(by.len());
            for (order, value) in &by {
                let value = self.eval(value, vars)?.into_owned();
                if order.among.is_empty() {
                    self.handle(|| builtins::LETTERS * weight(&value))?;
                    self.took("order", &value);
                }
                values.push(value);
            }
            vars.truncate(mark);
            found.push(values);
        }
        self.once.truncate(once);
        Ok(found)
    }

    /// Run the body of a loop for these rows.
    fn visit(
        &mut self,
        each: &'a Each,
        rows: Vec<&Record>,
        vars: &mut Locals<'a, '_>,
    ) -> Result<Flow> {
        for record in rows {
            let mark = vars.len();
            vars.bind(&each.name, Local::Record(record.clone()));
            let start = self.place();
            let flow = self.block(&each.body, vars)?;
            self.point_out(&each.table, record, start)?;
            vars.truncate(mark);
            if let Some(flow) = flow.ends() {
                return Ok(flow);
            }
        }
        Ok(Flow::Next)
    }

    #[inline(never)]
    fn rows(
        &mut self,
        name: &'a str,
        table: &str,
        body: &'a [Step],
        vars: &mut Locals<'a, '_>,
    ) -> Result<Flow> {
        // Freeze the records at loop entry, in ascending ID order.
        // Writes in the body cannot extend or change this iteration.
        let sides = match body {
            // Nothing happens for a row that doesn't fit.
            [Step::If(test, yes, no)] if no.is_empty() => {
                self.sides(table, (name, test, yes), vars)
            }
            _ => vec![],
        };
        let found = self.lookup(table, &sides, false)?;
        for record in found.iter() {
            let out = found.excludes(record);
            if out && self.trace.is_none() {
                continue;
            }
            let mark = vars.len();
            vars.bind(name, Local::Record(record.clone()));
            if out {
                self.aside(|machine| machine.block(body, vars));
                vars.truncate(mark);
                continue;
            }
            let start = self.place();
            let flow = self.block(body, vars)?;
            self.point_out(table, record, start)?;
            vars.truncate(mark);
            if let Some(flow) = flow.ends() {
                return Ok(flow);
            }
        }
        Ok(Flow::Next)
    }

    /// How many parts and choices the page has so far.
    fn place(&self) -> (usize, usize) {
        let page = &self.projection;
        (page.elements.len(), page.choices.len())
    }

    /// What is on the page since `start` is about this row. Its parts say so if
    /// the last decision put it in.
    fn point_out(&mut self, table: &str, row: &Record, start: (usize, usize)) -> Result<()> {
        let about = (table, row.fields["id"].as_i64().unwrap_or(0));
        self.belong(start.1, about)?;
        let added = &self.state.added;
        if added.is_empty() {
            return Ok(());
        }
        let found = added.binary_search_by(|(name, id)| (name.as_str(), *id).cmp(&about));
        let Ok(place) = found else {
            return Ok(());
        };
        for part in &mut self.projection.elements[start.0..] {
            if part.get("added").is_none() {
                part["added"] = place.into();
            }
        }
        Ok(())
    }

    /// What doesn't fit is left out. It is no reason to refuse a decision.
    fn say(&mut self, text: &str) {
        let (sentences, letters) = match self.far {
            true => (FAR_SENTENCES, FAR_LETTERS),
            false => (SENTENCES, LETTERS),
        };
        let text = text.trim();
        if text.is_empty() || self.said.len() == sentences {
            return;
        }
        let mut short: String = text.chars().take(letters).collect();
        if short.len() < text.len() {
            short.pop();
            short.push('…');
        }
        self.said.push(short);
    }

    /// Put a new row in, and return its ID.
    fn insert(&mut self, table: &str, values: &Assignments, vars: &Locals<'_, '_>) -> Result<i64> {
        let fields = self.values(values, vars)?;
        self.put(table, fields)
    }

    fn put(&mut self, table: &str, mut fields: Row) -> Result<i64> {
        let id = match fields.get("id") {
            Some(id) => id.as_i64().context("Invalid row ID")?,
            None => {
                let id = self.state[table].next();
                let value: Value = id.into();
                ensure!(
                    Kind::Int.accepts(self.app, &value),
                    "{table} has no ID left for another row"
                );
                fields.insert("id".into(), value);
                id
            }
        };
        if self.capture == Capture::Journal {
            self.seen.entry(table.to_owned()).or_default().point(id);
        }
        let size = || fields.values().map(weight).sum::<u64>();
        self.keep(|| ROW + size())?;
        if let Some(trace) = self.trace {
            trace.wrote(size());
        }
        let record = Record {
            version: self.version,
            fields: Arc::new(fields.into()),
        };
        let rows = self.rows_mut(table);
        ensure!(!rows.contains_key(&id), "{table} #{id} already exists");
        rows.insert_mut(id, record);
        Ok(id)
    }

    // A block's own declarations end with it. What it assigned to a `var`
    // from around it stays.
    fn nested(&mut self, steps: &'a [Step], vars: &mut Locals<'a, '_>) -> Result<Flow> {
        let mark = vars.len();
        let flow = self.block(steps, vars);
        vars.truncate(mark);
        flow
    }

    fn block(&mut self, steps: &'a [Step], vars: &mut Locals<'a, '_>) -> Result<Flow> {
        for step in steps {
            let left = self.budget;
            if let Some(meter) = &mut self.meter {
                meter.starts(step);
            }
            let flow = self.step(step, vars);
            if let Some(meter) = &mut self.meter {
                meter.took(step, left.saturating_sub(self.budget));
            }
            let flow = flow.map_err(|error| Halt::at(error, step, vars))?;
            if !matches!(flow, Flow::Next) {
                return Ok(flow);
            }
        }
        Ok(Flow::Next)
    }

    #[inline]
    fn step(&mut self, step: &'a Step, vars: &mut Locals<'a, '_>) -> Result<Flow> {
        self.tick()?;
        if let Some(trace) = self.trace {
            trace.ran(step);
        }
        match step {
            Step::Bind(name, expr) => {
                let value = self.eval(expr, vars)?.into_owned();
                vars.bind(name, Local::Value(value));
            }
            Step::Set(name, expr) => {
                if !self.grow(name, expr, vars)? {
                    let value = self.eval(expr, vars)?.into_owned();
                    vars.set(name, value)?;
                }
            }
            Step::Fail(name) => return Err(Failure::new(name).into()),
            Step::Return(expr) => return Ok(Flow::Return(self.eval(expr, vars)?.into_owned())),
            Step::Break => return Ok(Flow::Break),
            Step::Continue => return Ok(Flow::Continue),
            Step::If(condition, yes, no) => {
                let taken = *self.eval(condition, vars)? == true;
                if let Some(trace) = self.trace {
                    trace.went(step, taken);
                }
                let branch = if taken { yes } else { no };
                let flow = self.nested(branch, vars)?;
                if !matches!(flow, Flow::Next) {
                    return Ok(flow);
                }
            }
            Step::For(name, Expr::Range(first, last), body) => {
                let flow = self.range(name, (first, last), body, vars)?;
                if !matches!(flow, Flow::Next) {
                    return Ok(flow);
                }
            }
            Step::For(name, items, body) => {
                let Value::Array(values) = self.eval(items, vars)?.into_owned() else {
                    bail!("Expected a Vec")
                };
                for (at, item) in (0..).zip(values) {
                    self.tick()?;
                    let mark = vars.len();
                    vars.bind(name, Local::Value(item));
                    let start = self.projection.choices.len();
                    let flow = self.block(body, vars);
                    let flow = flow.map_err(|error| Halt::round(error, at))?;
                    // With an ID, it stays the same one when the rest changes.
                    let round = vars.value(mark).map(|item| item.get("id").unwrap_or(item));
                    self.belong(start, round)?;
                    vars.truncate(mark);
                    if let Some(flow) = flow.ends() {
                        return Ok(flow);
                    }
                }
            }
            Step::ForRows(name, table, body) => {
                let flow = self.rows(name, table, body, vars)?;
                if !matches!(flow, Flow::Next) {
                    return Ok(flow);
                }
            }
            Step::Each(each) => {
                let flow = self.each(step, each, vars)?;
                if !matches!(flow, Flow::Next) {
                    return Ok(flow);
                }
            }
            Step::Get(binding, table, key) => {
                let record = self.got(table, key, vars)?;
                vars.bind(binding, Local::Record(record));
            }
            Step::Require(pred, message) => {
                let met = *self.eval(pred, vars)? == true;
                if let Some(trace) = self.trace {
                    trace.went(step, met);
                }
                if !met {
                    let message = self.eval(message, vars)?;
                    return Err(Halt::rule(message.as_str().context("Expected text")?).into());
                }
            }
            Step::Render(display) => {
                let mut flow = Flow::Next;
                self.render(display, vars, &mut flow)?;
                return Ok(flow);
            }
            Step::Fuse(name, op) => self.fuse(name, op.as_deref(), vars)?,
            Step::Do(call) => drop(self.eval(call, vars)?),
            Step::Say(text) => {
                let text = self.eval(text, vars)?;
                self.say(text.as_str().context("Expected text")?);
            }
            Step::Await(binding, name, params) => {
                let provider = self.app.provider(name);
                ensure!(provider != "disabled", "{name} disabled by provider");
                let args = self.values(params, vars)?;
                let instruction = self.app.model_prompts.get(name);
                let read = self.app.read_bindings.get(name);
                let value = if matches!(provider, "manual" | "approval")
                    || instruction.is_some()
                    || read.is_some()
                {
                    let output = &self.app.outputs[name];
                    let going = self.going.as_ref();
                    let request = Wait {
                        step: going.map_or(self.cursor + 1, fuse::Going::step),
                        provider: provider.into(),
                        effect: name.clone(),
                        instruction: instruction.cloned(),
                        binding: read.cloned(),
                        args,
                        schema: output.schema(self.app),
                    };
                    let value = match &mut self.going {
                        Some(going) => going.reply(&request),
                        None => {
                            let answer = self.answers.get(self.cursor);
                            ensure!(
                                answer.is_none_or(|answer| request == answer.request),
                                "Divergent replay at step {}",
                                request.step
                            );
                            self.cursor += answer.is_some() as usize;
                            answer.map(|answer| answer.value.clone())
                        }
                    };
                    let Some(value) = value else {
                        return Ok(Flow::Wait(Box::new(request)));
                    };
                    ensure!(output.accepts(self.app, &value), "Invalid reply to {name}");
                    // The person who waited for this reply read the rest then.
                    self.said.clear();
                    if provider == "approval" && value != true {
                        return Err(Failure::new("Approval.Denied").into());
                    }
                    value
                } else {
                    let function = &self.app.functions[provider];
                    self.invoke((provider, function), Locals::with_args(&args))?
                };
                vars.bind(binding, Local::Value(value));
            }
            Step::Emit(name, params) => {
                let provider = self.app.provider(name);
                ensure!(provider != "disabled", "{name} disabled by provider");
                let args = self.values(params, vars)?;
                self.keep(|| ROW + args.values().map(weight).sum::<u64>())?;
                if self.capture != Capture::Decisions {
                    self.effects.push(Effect {
                        effect: name.clone(),
                        args,
                        preview: provider == "preview",
                    });
                }
            }
            Step::Update(table, key, assignments) => {
                let id = self.eval(key, vars)?.as_i64().context("Invalid row ID")?;
                // Evaluate all right-hand sides before mutating the row.
                // Its validated keys are already present in the table.
                let mut changes = Vec::with_capacity(assignments.len());
                for (key, expression) in assignments {
                    changes.push((key, self.eval(expression, vars)?.into_owned()));
                }
                self.keep(|| changes.iter().map(|(_, value)| weight(value)).sum())?;
                // It can take a copy of the whole row to change one column.
                if let Some(row) = self.state[table].get(&id) {
                    let size = || row.fields.values().map(weight).sum();
                    if let Some(limits) = &mut self.limits {
                        limits.handle(size())?;
                    }
                    if let Some(trace) = self.trace {
                        trace.wrote(size());
                    }
                }
                let found = self.state[table].contains_key(&id);
                if self.capture == Capture::Journal {
                    let reads = self.seen.entry(table.clone()).or_default();
                    match found {
                        true => reads.point(id),
                        false => reads.all = true,
                    }
                }
                ensure!(found, "Missing {table} #{id}");
                let version = self.version;
                let touched = |column: &str| assignments.iter().any(|(name, _)| name == column);
                self.rows_mut(table).change(id, touched, |record| {
                    record.version = version;
                    let fields = record.fields_mut();
                    for (key, value) in changes {
                        *fields.get_mut(key).context("Missing row field")? = value;
                    }
                    Ok(())
                })?;
            }
            Step::Insert(table, values) => {
                self.insert(table, values, vars)?;
            }
            Step::Added(binding, table, values) => {
                let id = self.insert(table, values, vars)?;
                vars.bind(binding, Local::Value(id.into()));
            }
            Step::Delete(table, key) => {
                let id = self.eval(key, vars)?.as_i64().context("Invalid row ID")?;
                let found = self.rows_mut(table).delete(id);
                if self.capture == Capture::Journal {
                    let reads = self.seen.entry(table.clone()).or_default();
                    match found {
                        true => reads.point(id),
                        false => reads.all = true,
                    }
                }
                ensure!(found, "Missing {table} #{id}");
            }
        }
        Ok(Flow::Next)
    }

    /// Whether it waits, or else what it gives back.
    fn action(&mut self, name: &str, args: &Row) -> Result<(Option<Wait>, Option<Value>)> {
        let action = self
            .app
            .actions
            .get(name)
            .with_context(|| format!("Unknown action {name}"))?;
        ensure!(
            self.capture == Capture::Journal || !action.proposal,
            "Proposals require a shared session. Use serve."
        );
        ensure!(
            action.channels.contains(self.channel),
            "{name} unavailable through {}",
            self.channel
        );
        for need in &action.needs {
            ensure!(self.grants.contains(need), "Missing grant {need}");
        }
        self.app.validate(&action.params, args)?;
        let flow = self
            .block(&action.body, &mut Locals::with_args(args))
            .map_err(|mut error| {
                if let Some(halt) = Halt::inside(&mut error) {
                    let seen = std::mem::take(&mut self.seen).into_iter();
                    halt.reads = seen
                        .map(|(table, reads)| (table, (!reads.all).then_some(reads.ids)))
                        .collect();
                }
                error
            })?;
        let ended = match flow {
            Flow::Wait(request) => (Some(*request), None),
            Flow::Next if action.output.is_none() => (None, None),
            Flow::Return(value) if action.output.is_some() => (None, Some(value)),
            _ => bail!("Unexpected return"),
        };
        ensure!(
            self.answers.len() == self.cursor,
            "Unused replies in journal"
        );
        Ok(ended)
    }
}

impl Program {
    /// Evaluate all `always` invariants against `state` in read-only mode.
    /// Returns a `Halt` (with `rule: false`) when any invariant is violated so
    /// drills, `hunt`, and upgrade rehearsal all report it consistently.
    pub fn check_invariants(&self, state: &State) -> Result<()> {
        if self.invariants.is_empty() {
            return Ok(());
        }
        let grants: Names = self
            .tables
            .keys()
            .map(|table| format!("{table}.read"))
            .collect();
        for (title, body) in &self.invariants {
            let mut machine = Machine::new(self, Cow::Borrowed(state), 0, &[], &grants, "web");
            let flow = machine
                .block(body, &mut Locals::default())
                .map_err(|error| {
                    let detail = format!("{error:#}");
                    anyhow::Error::new(Halt::invariant(title, Some(&detail)))
                })?;
            let ok = match flow {
                Flow::Return(Value::Bool(ok)) => ok,
                Flow::Next => true,
                _ => false,
            };
            if !ok {
                return Err(anyhow::Error::new(Halt::invariant(title, None)));
            }
        }
        Ok(())
    }

    // Reconstruct locals by interpreting pinned instructions over the original
    // snapshot. A reply is only consumed if its entire typed request matches.
    pub fn execute(
        &self,
        state: &State,
        version: i64,
        call: Call,
        grants: &Names,
        answers: &[Answer],
    ) -> Result<Execution> {
        ensure!(
            !self
                .actions
                .get(&call.action)
                .is_some_and(|def| def.proposal),
            "{} requires review in a shared session. Use serve.",
            call.action
        );
        self.simulate(state, version, call, grants, Some(answers), None)
    }

    /// Ask one function, as somebody on this channel. Next to its answer are
    /// the rows it leaves behind and what it says.
    #[cfg(feature = "sessions")]
    pub(crate) fn answer(
        &self,
        name: &str,
        args: &Row,
        state: &State,
        (grants, channel): (&Names, &str),
        trace: Option<&Trace>,
    ) -> Result<(Value, State, Vec<String>)> {
        let function = self.functions.get(name);
        let function = function.with_context(|| format!("Unknown function {name}"))?;
        for need in &function.needs {
            ensure!(grants.contains(need), "Missing grant {need}");
        }
        let mut machine = Machine::new(self, Cow::Borrowed(state), 0, &[], grants, channel);
        machine.trace = trace;
        machine.roomy();
        let answer = machine.invoke((name, function), Locals::with_args(args));
        #[cfg(feature = "native")]
        let answer = answer.map_err(|error| {
            Halt::repeats(error, || Again {
                state: state.clone(),
                channel: channel.into(),
                far: channel == TERMINAL,
                act: Some(Act {
                    version: 0,
                    call: Call {
                        channel: channel.into(),
                        action: name.into(),
                        args: args.clone(),
                    },
                    answers: vec![],
                }),
            })
        });
        let answer = answer?;
        Ok((answer, machine.state.into_owned(), machine.said))
    }

    // A proposal can only enter the interpreter through the session's
    // simulation and approval paths, which have no answers. Other callers must
    // use execute().
    pub(crate) fn simulate(
        &self,
        state: &State,
        version: i64,
        call: Call,
        grants: &Names,
        answers: Option<&[Answer]>,
        trace: Option<&Trace>,
    ) -> Result<Execution> {
        let in_session = answers.is_none();
        let answers = answers.unwrap_or_default();
        let mut m = Machine::new(
            self,
            Cow::Borrowed(state),
            version,
            answers,
            grants,
            &call.channel,
        );
        if in_session {
            m.roomy();
        }
        m.capture = Capture::Journal;
        m.trace = trace;
        let room = m.budget;
        let ended = m.action(&call.action, &call.args);
        #[cfg(feature = "native")]
        let ended = ended.map_err(|error| {
            Halt::repeats(error, || Again {
                state: state.clone(),
                channel: call.channel.clone(),
                far: in_session && call.channel == TERMINAL,
                act: Some(Act {
                    version,
                    call: call.clone(),
                    answers: answers.to_vec(),
                }),
            })
        });
        let (wait, gives) = ended?;
        let steps = room - m.budget;
        let (records, table_sizes) = Reads::collect(m.seen, state, &m.state, version);
        let (effects, said) = (m.effects, m.said);
        Ok(Execution {
            state: m.state.into_owned(),
            entry: Entry {
                table_sizes,
                call,
                records,
                effects,
                answers: answers.to_vec(),
                clock: state.clock.clone().filter(|_| self.uses_clock),
            },
            wait,
            said,
            steps,
            gives,
        })
    }

    /// Do something again and count the steps of each of its lines. It may take
    /// more of them here, but not more memory.
    #[cfg(feature = "native")]
    pub(crate) fn metered(
        &self,
        again: &Again,
        grants: &Names,
        meter: Meter,
        most: usize,
    ) -> (usize, Meter) {
        let mut state = again.state.clone();
        state.limited |= most > again.room();
        let (version, answers) = match &again.act {
            Some(act) => (act.version, act.answers.as_slice()),
            None => (0, &[][..]),
        };
        let state = Cow::Owned(state);
        let mut m = Machine::new(self, state, version, answers, grants, &again.channel);
        if again.far {
            m.roomy();
        }
        m.budget = most;
        m.meter = Some(meter);
        // It can stop again, and that is no news.
        let done = match (&again.act, &self.screen) {
            (Some(Act { call, .. }), _) => {
                m.capture = Capture::Journal;
                match self.functions.get_key_value(&call.action) {
                    Some((name, asked)) => m
                        .invoke((name, asked), Locals::with_args(&call.args))
                        .map(drop),
                    None => m.action(&call.action, &call.args).map(drop),
                }
            }
            (None, Some(screen)) => {
                m.paint = false;
                m.block(&screen.body, &mut Locals::default()).map(drop)
            }
            _ => Ok(()),
        };
        drop(done);
        (most - m.budget, m.meter.unwrap_or_default())
    }

    /// A portable run owns its private state. Move it through the interpreter
    /// so later decisions can reuse unshared rows and table paths in place.
    pub(crate) fn play_step(
        &self,
        state: State,
        version: i64,
        decision: &Decision,
        channel: &str,
        grants: &Names,
    ) -> Result<(State, Vec<String>)> {
        let mut m = Machine::new(self, Cow::Owned(state), version, &[], grants, channel);
        let (wait, _) = m.action(&decision.action, &decision.args)?;
        ensure!(wait.is_none(), "Use a workflow run to save this wait");
        Ok((m.state.into_owned(), m.said))
    }

    /// Playback only returns the next wait and preview effects. Keep the
    /// recording borrowed and discard all local writes with the machine.
    #[cfg(any(feature = "native", feature = "playback"))]
    pub(crate) fn replay_preview(
        &self,
        state: &State,
        call: &Call,
        grants: &Names,
        answers: &[Answer],
    ) -> Result<(Option<Wait>, Vec<Effect>)> {
        let mut m = Machine::new(
            self,
            Cow::Borrowed(state),
            2,
            answers,
            grants,
            &call.channel,
        );
        m.capture = Capture::Preview;
        let (wait, _) = m.action(&call.action, &call.args)?;
        ensure!(
            m.effects.iter().all(|effect| effect.preview),
            "Playback permits preview effects only"
        );
        Ok((wait, m.effects))
    }
}
