//! Which statements ran, and which way each condition went. A rehearsal uses
//! this to point at changed rules that the recorded history never reached.
use super::{Row, State};
use crate::language::{Expr, Names, Step};
use serde_json::Value;
use std::{collections::HashMap, sync::Mutex};

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Tally {
    pub runs: usize,
    /// Conditions only. A `require` that passed, or an `if` that was true.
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
    calls: Mutex<Vec<Called>>,
    /// Text that was compared with a stand-in from a report.
    met: Option<Mutex<Names>>,
}

/// Tables share their rows with the checkpoint they came from.
#[derive(Clone, Debug)]
#[cfg_attr(not(feature = "native"), allow(dead_code))]
pub(crate) struct Called {
    pub name: String,
    pub args: Row,
    pub state: State,
}

const MAX_CALLS: usize = 20_000;

/// Whether it has `text 1` or another such name in it.
fn stands_in(text: &str) -> bool {
    let mut found = text.match_indices("text ");
    found.any(|(at, _)| text[at + 5..].starts_with(|c: char| c.is_ascii_digit()))
}

impl Trace {
    pub(super) fn called(&self, name: &str, args: &Row, state: &State) {
        if self.watched.contains(name)
            && let Ok(mut calls) = self.calls.lock()
            && calls.len() < MAX_CALLS
        {
            calls.push(Called {
                name: name.into(),
                args: args.clone(),
                state: state.clone(),
            });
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

    pub(super) fn key<T>(item: &T) -> usize {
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

    pub fn calls(&self, name: &str) -> Vec<Called> {
        self.calls
            .lock()
            .map(|calls| calls.iter().filter(|c| c.name == name).cloned().collect())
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
