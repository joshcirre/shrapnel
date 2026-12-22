//! Which statements ran, and which way each condition went. A rehearsal uses
//! this to point at changed rules that the recorded history never reached.
use super::{Row, State, machine::weight};
use crate::language::{Expr, Names, Step};
use serde_json::Value;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::Mutex,
};

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Tally {
    pub runs: usize,
    /// Conditions only. A `require` that passed, an `if` that was true, or a
    /// row that a loop took.
    pub yes: usize,
    pub no: usize,
}

/// Statements never move once a program is compiled, so their address is a
/// stable identity for as long as the program is alive.
#[derive(Debug, Default)]
pub(crate) struct Trace {
    tallies: Mutex<HashMap<usize, Tally>>,
    /// Keep the inputs of every call to these functions.
    watched: Names,
    calls: Mutex<Calls>,
    /// Text that was compared with a stand-in from a report.
    met: Option<Mutex<Names>>,
    /// What an action found out about which stand-in. The real text can have
    /// another length or number, and another place in a list.
    took: Mutex<BTreeSet<(&'static str, String)>>,
}

/// Tables share their rows with the checkpoint they came from.
#[derive(Clone, Debug)]
#[cfg_attr(not(feature = "native"), allow(dead_code))]
pub(crate) struct Called {
    pub name: String,
    pub args: Row,
    pub state: State,
    /// What it took of the room for all of them.
    size: u64,
}

#[derive(Debug, Default)]
struct Calls {
    list: Vec<Called>,
    /// How much their inputs take, and the rows written before each.
    size: u64,
    /// The rows written since the last one.
    fresh: u64,
}

const MAX_CALLS: usize = 20_000;
/// One row can be a megabyte, and a loop can pass it on each time around.
const MAX_SIZE: u64 = 32 << 20;

/// Whether it has `text 1` or another such name in it, or the first half of
/// one that was split. A program can turn it into capitals.
fn stands_in(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    let mut found = text.match_indices("text ");
    text == "text" || found.any(|(at, _)| text[at + 5..].starts_with(|c: char| c.is_ascii_digit()))
}

impl Trace {
    pub(super) fn called(&self, name: &str, args: impl FnOnce() -> Row, state: &State) {
        if self.watched.contains(name)
            && let Ok(mut calls) = self.calls.lock()
            && calls.list.len() < MAX_CALLS
            && calls.size < MAX_SIZE
        {
            let args = args();
            let size = args.values().map(weight).sum::<u64>() + calls.fresh;
            calls.size += size;
            calls.fresh = 0;
            calls.list.push(Called {
                name: name.into(),
                args,
                state: state.clone(),
                size,
            });
        }
    }

    /// The next call keeps this row as it is now, also once it is gone.
    pub(super) fn wrote(&self, size: u64) {
        if let Ok(mut calls) = self.calls.lock() {
            calls.fresh += 256 + size;
        }
    }

    /// A stand-in never equals anything but itself. What somebody wrote could.
    pub(super) fn compared(&self, left: &Value, right: &Value) {
        let Some(met) = &self.met else { return };
        match (left, right) {
            (Value::String(a), Value::String(b)) => {
                let other = match (stands_in(a), stands_in(b)) {
                    (true, false) => b,
                    (false, true) => a,
                    _ => return,
                };
                if !other.is_empty()
                    && let Ok(mut met) = met.lock()
                {
                    met.insert(other.clone());
                }
            }
            (Value::Array(items), Value::String(_)) => {
                items.iter().for_each(|item| self.compared(item, right));
            }
            (Value::Array(a), Value::Array(b)) => {
                a.iter().zip(b).for_each(|(a, b)| self.compared(a, b));
            }
            (Value::Object(a), Value::Object(b)) => {
                for (key, a) in a {
                    if let Some(b) = b.get(key) {
                        self.compared(a, b);
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn took(&self, what: &'static str, text: &Value) {
        if self.met.is_some()
            && let Some(text) = text.as_str().filter(|text| stands_in(text))
            && let Ok(mut took) = self.took.lock()
        {
            took.insert((what, text.into()));
        }
    }

    pub fn key<T>(item: &T) -> usize {
        std::ptr::from_ref(item) as usize
    }

    fn change<T>(&self, item: &T, edit: impl FnOnce(&mut Tally)) {
        if let Ok(mut tallies) = self.tallies.lock() {
            edit(tallies.entry(Self::key(item)).or_default());
        }
    }

    pub(super) fn ran(&self, step: &Step) {
        self.change(step, |tally| tally.runs += 1);
    }

    pub(super) fn went(&self, step: &Step, yes: bool) {
        self.change(step, |tally| {
            *(if yes { &mut tally.yes } else { &mut tally.no }) += 1;
        });
    }

    /// One side of an `and` or `or`. The other side can decide the outcome
    /// first, so a condition that ran says nothing about each of its parts.
    pub(super) fn operand(&self, part: &Expr, yes: bool) {
        self.change(part, |tally| {
            tally.runs += 1;
            *(if yes { &mut tally.yes } else { &mut tally.no }) += 1;
        });
    }
}

// Only a session keeps pages to use again.
#[cfg(feature = "sessions")]
impl Trace {
    /// An empty one for a part of the work, to [`Self::add`] later. If there is
    /// no more room for calls, then it doesn't keep any either.
    pub(crate) fn another(&self) -> Self {
        Self {
            watched: if self.full() {
                Names::new()
            } else {
                self.watched.clone()
            },
            met: self.met.is_some().then(Mutex::default),
            ..Self::default()
        }
    }

    fn full(&self) -> bool {
        let calls = self.calls.lock();
        calls.is_ok_and(|calls| calls.list.len() >= MAX_CALLS || calls.size >= MAX_SIZE)
    }

    /// Whether this has all that the other one would take from the same work.
    pub(crate) fn notes(&self, other: &Self) -> bool {
        self.met.is_some() == other.met.is_some() && (self.watched == other.watched || other.full())
    }

    /// Note all that another one did, as if it had happened here just now.
    pub(crate) fn add(&self, other: &Self) {
        if let (Ok(mut ours), Ok(theirs)) = (self.tallies.lock(), other.tallies.lock()) {
            for (key, more) in theirs.iter() {
                let tally = ours.entry(*key).or_default();
                tally.runs += more.runs;
                tally.yes += more.yes;
                tally.no += more.no;
            }
        }
        if let (Ok(mut ours), Ok(theirs)) = (self.calls.lock(), other.calls.lock()) {
            for call in &theirs.list {
                if ours.list.len() >= MAX_CALLS || ours.size >= MAX_SIZE {
                    break;
                }
                let size = call.size + std::mem::take(&mut ours.fresh);
                ours.size += size;
                ours.list.push(Called {
                    size,
                    ..call.clone()
                });
            }
            ours.fresh += theirs.fresh;
        }
        for (ours, theirs) in self.met.iter().zip(&other.met) {
            if let (Ok(mut ours), Ok(theirs)) = (ours.lock(), theirs.lock()) {
                ours.extend(theirs.iter().cloned());
            }
        }
        if let (Ok(mut ours), Ok(theirs)) = (self.took.lock(), other.took.lock()) {
            ours.extend(theirs.iter().cloned());
        }
    }
}

#[cfg(test)]
impl Trace {
    /// Note everything there is to note.
    pub fn all(watched: Names) -> Self {
        Self {
            watched,
            met: Some(Mutex::default()),
            ..Self::default()
        }
    }

    /// The same without where each statement is, which differs each time that
    /// somebody compiles it.
    pub fn counts(&self) -> String {
        let tallies = self.tallies.lock().unwrap();
        let tallies = tallies.values().map(|it| (it.runs, it.yes, it.no));
        let mut tallies: Vec<_> = tallies.collect();
        tallies.sort_unstable();
        let calls = self.calls.lock().unwrap();
        let calls = calls.list.iter().map(|call| (&call.name, &call.args));
        let calls: Vec<_> = calls.collect();
        format!("{tallies:?} {calls:?} {:?} {:?}", self.met, self.took)
    }

    pub fn noted(&self) -> impl std::fmt::Debug + PartialEq {
        let tallies = self.tallies.lock().unwrap();
        let tallies = tallies
            .iter()
            .map(|(at, it)| (*at, (it.runs, it.yes, it.no)));
        let calls = self.calls.lock().unwrap();
        let calls = calls
            .list
            .iter()
            .map(|call| format!("{} {:?}", call.name, call.args));
        (
            tallies.collect::<std::collections::BTreeMap<_, _>>(),
            calls.collect::<Vec<_>>(),
            self.met.as_ref().unwrap().lock().unwrap().clone(),
        )
    }
}

/// How often a statement ran, and the steps it took with all that is in it.
#[derive(Clone, Copy, Default)]
pub(crate) struct Spent {
    pub runs: usize,
    pub steps: usize,
}

/// Counts the steps of each statement, for each part of the page by itself. Two
/// parts can use the same function.
#[derive(Default)]
pub(crate) struct Meter {
    parts: HashSet<usize>,
    /// The parts that are being drawn, the innermost last, each with the steps
    /// of the ones in it.
    open: Vec<(usize, usize)>,
    spent: HashMap<(usize, usize), Spent>,
}

impl Meter {
    pub fn starts(&mut self, step: &Step) {
        let key = Trace::key(step);
        if self.parts.contains(&key) {
            self.open.push((key, 0));
        }
    }

    /// A part doesn't count what the parts in it took, so all of them together
    /// are the page.
    pub fn took(&mut self, step: &Step, steps: usize) {
        let key = Trace::key(step);
        let Some(&(part, inner)) = self.open.last() else {
            return;
        };
        let spent = self.spent.entry((part, key)).or_default();
        spent.runs += 1;
        spent.steps += steps;
        if part == key {
            spent.steps -= inner;
            self.open.pop();
            if let Some((_, inner)) = self.open.last_mut() {
                *inner += steps;
            }
        }
    }
}

#[cfg(feature = "native")]
impl Meter {
    pub fn new(parts: &[&Step]) -> Self {
        Self {
            parts: parts.iter().map(|part| Trace::key(*part)).collect(),
            ..Self::default()
        }
    }

    pub fn spent(&self, part: &Step, step: &Step) -> Spent {
        let key = (Trace::key(part), Trace::key(step));
        self.spent.get(&key).copied().unwrap_or_default()
    }
}

// Only a rehearsal reads the results.
#[cfg(feature = "native")]
impl Trace {
    pub fn watching(watched: Names) -> Self {
        Self {
            watched,
            ..Self::default()
        }
    }

    pub fn comparing() -> Self {
        Self {
            met: Some(Mutex::default()),
            ..Self::default()
        }
    }

    pub fn met(&self) -> Names {
        let met = self.met.as_ref().and_then(|met| met.lock().ok());
        met.map(|met| met.clone()).unwrap_or_default()
    }

    pub fn taken(&self) -> BTreeSet<(&'static str, String)> {
        self.took.lock().map(|it| it.clone()).unwrap_or_default()
    }

    pub fn calls(&self, name: &str) -> Vec<Called> {
        self.calls
            .lock()
            .map(|calls| {
                let calls = calls.list.iter().filter(|call| call.name == name);
                calls.cloned().collect()
            })
            .unwrap_or_default()
    }

    pub fn step(&self, step: &Step) -> Tally {
        self.get(step)
    }

    pub fn part(&self, part: &Expr) -> Tally {
        self.get(part)
    }

    fn get<T>(&self, item: &T) -> Tally {
        self.tallies
            .lock()
            .ok()
            .and_then(|tallies| tallies.get(&Self::key(item)).copied())
            .unwrap_or_default()
    }
}
