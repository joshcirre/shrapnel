//! What only one person's page offers, and anybody can do by calling it.
//!
//! A page can keep a button for whoever a row belongs to. Whoever has a key can
//! still call the action by its name, with any values. So the same decision is
//! made again by somebody whose page doesn't have it. If it changes a row that
//! was there, the rule is only on the page.
use super::{rehearse::Act, *};
use crate::{language::Kind, runtime::Field};

/// Enough to see each kind of row and each step of a drill that matters.
const STATES: usize = 60;
const PEOPLE: usize = 4;
const CHOICES: usize = 60;
/// One of them says enough about how to go on.
const WARNINGS: usize = 5;
/// Nobody in the rows has this name.
const STRANGER: &str = "somebody else";
/// Who does something first in an app that has neither rows nor drills.
const SOMEBODY: &str = "Ada";

fn person(name: &str) -> Actor {
    Actor {
        id: name.into(),
        role: Role::Reviewer,
    }
}

/// Something to put in a field. A rule can refuse it, and then nothing is said.
fn filled(field: &Field) -> Value {
    if let Some(value) = &field.default {
        return value.clone();
    }
    let rows = field.choices.as_ref().and_then(|rows| rows.first());
    let row = rows.map(|row| json!(row.value));
    let option = field.options.first().map(|option| json!(option));
    row.or(option).unwrap_or_else(|| sample(&field.kind))
}

fn sample(kind: &Kind) -> Value {
    match kind {
        Kind::Text => json!("x"),
        Kind::Int => json!(1),
        Kind::Bool => json!(true),
        Kind::Date => json!("2026-01-01"),
        Kind::Vector(_) => json!([]),
        _ => Value::Null,
    }
}

/// A row that is gone or different, with its table.
fn touched<'a>(before: &'a State, after: &State) -> Option<(&'a str, i64)> {
    before.iter().find_map(|(name, table)| {
        let after = after.get(name)?;
        let mut rows = table.iter();
        let row = rows.find(|(id, row)| after.get(id).is_none_or(|now| now.fields != row.fields));
        row.map(|(id, _)| (name.as_str(), *id))
    })
}

impl App {
    fn offers_it(&self, rows: &State, wanted: &Decision) -> bool {
        let page = self.screen(rows, Role::Reviewer, false);
        page.is_ok_and(|page| page.choices.iter().any(|choice| choice.matches(wanted)))
    }

    /// The rows after each step of the drills, and actions that a drill lets
    /// somebody call whose page doesn't have them. Those are meant that way.
    fn walked(&self) -> (Vec<State>, Names) {
        let (mut found, mut meant) = (vec![self.seed.clone()], Names::new());
        for title in self.program.scenarios.keys() {
            let Ok(played) = self.rehearse(title, usize::MAX) else {
                continue;
            };
            let Ok(room) = played.journal.room("main") else {
                continue;
            };
            let clock = self.program.uses_clock.then(|| Clock {
                now: played.now,
                ..Clock::fixed()
            });
            let mut calls = played.journal.events.iter();
            for at in room.start..=room.revision() {
                let Ok(step) = room.snapshot(at) else { break };
                let state = step.state.at(clock.clone());
                if at > room.start
                    && let Some(event) = calls.next()
                    && let Operation::Call { action, args, .. } = &event.request.action
                    && event.actor.role != Role::Device
                    && let Ok(before) = room.snapshot(at - 1)
                {
                    let before = before.state.at(event.clock.clone().or(clock.clone()));
                    let wanted = Decision {
                        action: action.clone(),
                        args: args.clone(),
                    };
                    if !self.offers_it(&before.by(self.who(&event.actor.id)), &wanted) {
                        meant.insert(action.clone());
                    }
                }
                found.push(state);
            }
        }
        found.extend(self.begun_by_somebody());
        // The last ones have the most in them.
        let more = found.len().saturating_sub(STATES);
        found.drain(1..1 + more);
        (found, meant)
    }

    /// The rows after each thing that somebody could do first.
    fn begun_by_somebody(&self) -> Vec<State> {
        let program = &self.program;
        let rows = self.seed.at(program.uses_clock.then(Clock::fixed));
        let rows = rows.by(self.who(SOMEBODY));
        let called = program.actions.iter().filter(|(name, action)| {
            program.takes(Through::Http, name).is_some() && !action.workflow && !action.proposal
        });
        let called = called.map(|(name, action)| {
            let args = action.params.iter();
            let args = args.map(|(name, kind)| (name.clone(), sample(kind)));
            let decision = Decision {
                action: name.clone(),
                args: args.collect(),
            };
            Act::Call(Through::Http, decision)
        });
        let page = self.screen(&rows, Role::Reviewer, false).ok();
        let choices = page.iter().flat_map(|page| page.choices.iter());
        let chosen = choices.map(|choice| {
            let mut decision = choice.decision.clone();
            let fields = choice.fields.iter();
            let fields = fields.map(|field| (field.name.clone(), filled(field)));
            decision.args.extend(fields);
            Act::Direct(decision)
        });
        let acts: Vec<_> = called.chain(chosen).take(STATES / 2).collect();
        let done = acts.iter().filter_map(|act| {
            let (next, _) = self.attempt(&person(SOMEBODY), 0, &rows, act).ok()?;
            (!next.waits).then_some(next.state)
        });
        done.collect()
    }

    /// What to say about each action that only its page guards.
    pub fn unguarded(&self) -> Vec<String> {
        let program = &self.program;
        let open = |name: &str| {
            let called = program.takes(Through::Http, name).is_some();
            let action = program.actions.get(name);
            called && action.is_some_and(|action| !action.workflow && !action.proposal)
        };
        if !program.uses_me
            || program.screen.is_none()
            || !program.actions.keys().any(|it| open(it))
        {
            return vec![];
        }
        let (states, mut done) = self.walked();
        let mut found = vec![];
        for state in states {
            let clock = self.when(state.clock.as_ref().or(Some(&Clock::fixed())));
            let state = state.at(clock.unwrap_or_default());
            let other = state.by(self.who(STRANGER));
            for name in self.known(&state).into_iter().take(PEOPLE) {
                let Ok(page) = self.screen(&state.by(self.who(&name)), Role::Reviewer, false)
                else {
                    continue;
                };
                for choice in page.choices.iter().take(CHOICES) {
                    let mut wanted = choice.decision.clone();
                    if !open(&wanted.action) || done.contains(&wanted.action) {
                        continue;
                    }
                    let fields = choice.fields.iter();
                    let fields = fields.map(|field| (field.name.clone(), filled(field)));
                    wanted.args.extend(fields);
                    if self.offers_it(&other, &wanted) {
                        continue;
                    }
                    let act = Act::Call(Through::Http, wanted.clone());
                    let Ok((next, _)) = self.attempt(&person(STRANGER), 0, &other, &act) else {
                        continue;
                    };
                    let Some((table, id)) = touched(&other, &next.state) else {
                        continue;
                    };
                    done.insert(wanted.action.clone());
                    found.push(self.warned(&name, &wanted, table, id, &state));
                }
            }
        }
        found.truncate(WARNINGS);
        found
    }

    fn warned(&self, name: &str, wanted: &Decision, table: &str, id: i64, rows: &State) -> String {
        let action = &wanted.action;
        let call = self
            .quoted(action, &wanted.args)
            .unwrap_or_else(|| format!("{action}(…)"));
        let row = &rows[table][&id].fields;
        // The row says whose it is.
        let owner = self.program.tables[table].iter().find(|(column, _)| {
            self.signed.has(table, column) && row[column.as_str()].as_str() == Some(name)
        });
        let param = wanted.args.iter().find(|(_, value)| **value == id);
        let rule = match owner.zip(param) {
            Some(((column, _), (param, _))) => format!(
                "add `require {table}.get({param}).{column} == me() else \"This isn't yours.\"` to {action}"
            ),
            None => format!("add a `require` to {action} that asks for `me()`"),
        };
        // Nobody called that is in the app. A drill or this file made them up.
        let made_up = ["Human", "Reviewer", SOMEBODY].contains(&name);
        let (whose, who) = match made_up {
            true => ("one person's page", "whoever it belongs to"),
            false => (&*format!("{name}'s page"), name),
        };
        format!(
            "{call} is on {whose} and not on everybody's, but anybody with a key can call it. If only {who} should, {rule}. If anybody can, say so in a drill, with `me \"Somebody else\"` and then `call {call}`."
        )
    }
}
