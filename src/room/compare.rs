//! Replay a code change against exact, verified inputs. Each transition
//! starts from the original immutable checkpoint. Stop at the first mismatch
//! so a past approval never authorizes an altered proposal, even in memory.
use super::{rehearse::with_digits, *};
use crate::runtime::HEAVY;
use std::path::Path;

struct Compare<'a> {
    original: &'a App,
    candidate: App,
    values: bool,
    /// Whose pages to look at. Without a name it is anybody's.
    people: Vec<(Role, Option<Me>)>,
}

// Return one useful leaf instead of dumping an entire entry (which can
// include thousands of read-only rows). Keys are field names, except for
// metric labels, which can contain application data.
pub(super) fn first_change(mut left: &Value, mut right: &Value, values: bool) -> Value {
    let mut path = Vec::new();
    loop {
        match (left, right) {
            (Value::Array(a), Value::Array(b)) => {
                let Some(i) = (0..a.len().max(b.len())).find(|&i| a.get(i) != b.get(i)) else {
                    break;
                };
                path.push(json!(i));
                left = &left[i];
                right = &right[i];
            }
            (Value::Object(a), Value::Object(b)) => {
                let Some(key) = a.keys().chain(b.keys()).find(|k| a.get(*k) != b.get(*k)) else {
                    break;
                };
                path.push(json!(key));
                left = &left[key];
                right = &right[key];
            }
            _ => break,
        }
    }
    let mut detail = json!({"path":path});
    if values {
        detail["recorded"] = left.clone();
        detail["candidate"] = right.clone();
    }
    detail
}

fn mismatch(kind: &str, left: &impl Serialize, right: &impl Serialize, values: bool) -> Value {
    let mut result = first_change(&json!(left), &json!(right), values);
    result["kind"] = json!(kind);
    result
}

// Serialize the first different row or effect only. A scan may have
// thousands of unchanged observations before the first different write.
fn list_change<T: Serialize + PartialEq>(
    kind: &str,
    left: &[T],
    right: &[T],
    values: bool,
    tag: &str,
    name: impl Fn(&T) -> &str,
) -> Value {
    let i = left.iter().zip(right).take_while(|(a, b)| a == b).count();
    let a = left.get(i);
    let b = right.get(i);
    let mut result = mismatch(kind, &a, &b, values);
    result["path"].as_array_mut().unwrap().insert(0, json!(i));
    result[tag] = json!(a.or(b).map(name));
    result
}

fn refused(kind: &str, error: anyhow::Error, values: bool) -> Value {
    let mut result = json!({"kind":kind});
    if values {
        result["error"] = json!(format!("{error:#}"));
    }
    result
}

impl Journal {
    /// Everybody who decided something here.
    pub(super) fn people(&self) -> Vec<(Role, Option<Me>)> {
        let mut found: Vec<(Role, Option<Me>)> = vec![];
        for Event { actor, .. } in &self.events {
            let known = |(role, me): &(Role, Option<Me>)| {
                *role == actor.role && me.as_deref() == Some(&actor.id)
            };
            if !found.iter().any(known) {
                found.push((actor.role, Some(actor.id.as_str().into())));
            }
        }
        found
    }
}

impl Compare<'_> {
    /// What the candidate does when it may take only so much memory. It may
    /// take more where the recorded program does, since a session can be from
    /// before there were limits.
    fn candidate<T>(&self, run: impl Fn(&App, bool) -> Result<T>) -> Result<T> {
        let heavy = |error: &anyhow::Error| format!("{error:#}").ends_with(HEAVY);
        let result = run(&self.candidate, true);
        if result.as_ref().is_err_and(heavy) && run(self.original, true).is_err_and(|e| heavy(&e)) {
            return run(&self.candidate, false);
        }
        result
    }

    // Compare meaning and order for every participant, ignoring layout
    // containers, colors, and other purely visual changes.
    fn screen(&self, state: &State) -> Result<Option<Value>> {
        for (role, me) in &self.people {
            let role = *role;
            let view = |app: &App, limited| {
                let mut state = state.clone();
                state.limited = limited;
                state.me.clone_from(me);
                app.screen(&state, role, true)
            };
            let shown = |mut diff: Value| {
                diff["role"] = json!(role);
                if let Some(me) = me {
                    diff["seen_by"] = json!(**me);
                }
                Ok(Some(diff))
            };
            let (left, right) = match [view(self.original, false), self.candidate(view)] {
                [Ok(left), Ok(right)] => (left, right),
                // A draft can lead to a page that opens in neither of them.
                [Err(was), Err(error)] if format!("{was:#}") == format!("{error:#}") => continue,
                [Err(_), Ok(_)] => {
                    return shown(json!({"kind":"screen_opens"}));
                }
                [_, Err(error)] => {
                    return shown(refused("screen_blocked", error, self.values));
                }
            };
            let diff = if left.choices != right.choices {
                mismatch("choice", &left.choices, &right.choices, self.values)
            } else if role == Role::Reviewer
                && let Some(choice) = left.choices.iter().find(|choice| {
                    let name = &choice.decision.action;
                    self.original.program.actions[name].proposal
                        != self.candidate.program.actions[name].proposal
                })
            {
                json!({"kind":"review","action":choice.decision.action})
            } else if left.metrics != right.metrics {
                if self.values {
                    let diff = mismatch("metric", &left.metrics, &right.metrics, true);
                    let name = diff["path"][0].as_str().unwrap_or_default();
                    let pages = [&right, &left].into_iter();
                    let digits = pages.filter_map(|page| page.decimals.get(name)).next();
                    let digits = digits.copied();
                    with_digits(diff, digits)
                } else {
                    json!({"kind":"metric"})
                }
            } else if left.facts != right.facts {
                mismatch("facts", &left.facts, &right.facts, self.values)
            } else if left.elements != right.elements && left.evidence() != right.evidence() {
                mismatch("evidence", &left.evidence(), &right.evidence(), self.values)
            } else if left.notices != right.notices {
                mismatch("notice", &left.notices, &right.notices, self.values)
            } else {
                continue;
            };
            return shown(diff);
        }
        Ok(None)
    }

    fn event(&self, journal: &Journal, event: &Event) -> Result<Option<Value>> {
        let input = &event.request;
        let base = journal.room(&input.room)?.snapshot(input.at)?;
        let personal = self.people.iter().any(|(_, me)| me.is_some());
        let me = personal.then(|| Me::from(event.actor.id.as_str()));
        let base = base.at(event.clock.as_ref(), me);
        if matches!(input.action, Operation::Undo { .. }) {
            // None of either program ran, so only the pages can differ.
            let after = journal.room(&input.room)?.snapshot(input.at + 1)?;
            return self.screen(&after.state);
        }
        let make = |app: &App, limited| {
            let mut base = base.clone().into_owned();
            base.state.limited = limited;
            app.transition(&event.actor, input, &base)
        };
        let left = make(self.original, false)?;
        let mut right = match self.candidate(make) {
            Ok(outcome) => outcome,
            Err(error) => return Ok(Some(refused("blocked", error, self.values))),
        };
        // Perhaps only one of them asks for the time. What matters is what it
        // does with it.
        if let (Some(left), Some(right)) = (&left.evidence, &mut right.evidence) {
            right.clock.clone_from(&left.clock);
        }
        let change = if left.decision != right.decision {
            mismatch("decision", &left.decision, &right.decision, self.values)
        } else if left.snapshot.stamp.as_ref().map(|s| &s.kind)
            != right.snapshot.stamp.as_ref().map(|s| &s.kind)
        {
            mismatch(
                "review",
                &left.snapshot.stamp,
                &right.snapshot.stamp,
                self.values,
            )
        } else if left.gives != right.gives {
            mismatch("gives", &left.gives, &right.gives, self.values)
        } else if left.evidence != right.evidence {
            match (&left.evidence, &right.evidence) {
                (Some(a), Some(b)) if a.effects != b.effects => list_change(
                    "effect",
                    &a.effects,
                    &b.effects,
                    self.values,
                    "effect",
                    |e| &e.effect,
                ),
                (Some(a), Some(b)) if a.table_sizes != b.table_sizes => {
                    mismatch("scan", &a.table_sizes, &b.table_sizes, self.values)
                }
                (Some(a), Some(b)) if a.records != b.records => list_change(
                    "record",
                    &a.records,
                    &b.records,
                    self.values,
                    "table",
                    |r| &r.table,
                ),
                _ => mismatch("execution", &left.evidence, &right.evidence, self.values),
            }
        } else {
            // Equal entries include every write, row version and captured
            // dependency. Only now is it safe to reuse the recorded state.
            if let Some(projected) = &left.projected {
                return self.screen(projected);
            }
            if left.evidence.is_some() {
                let state = &left.snapshot.state;
                if let Some(diff) = self.screen(state)? {
                    return Ok(Some(diff));
                }
                for draft in &left.snapshot.pending {
                    let check = |app: &App, limited| {
                        let mut state = state.clone();
                        state.limited = limited;
                        app.recheck(draft, &state)
                    };
                    let was_ready = check(self.original, false).is_ok();
                    if was_ready != self.candidate(check).is_ok() {
                        return Ok(Some(json!({"kind":"freshness","proposal":draft.id})));
                    }
                }
            }
            return Ok(None);
        };
        Ok(Some(change))
    }
}

impl storage::Database {
    /// Read-only. Deliberately ignore the candidate's sibling seed and
    /// scenarios. This test is the recorded session itself.
    pub fn compare(path: &Path, candidate: Program, values: bool) -> Result<Value> {
        let (image, mut original, journal) = Self::recover(path)?;
        journal.single_version()?;
        let mut report = json!({
            "matches":false,"recording":journal.report(&original),
            "matched_events":0,"first_difference":null
        });
        let stored = &original.program;
        if candidate.workspace != stored.workspace
            || candidate.tables != stored.tables
            || stored
                .tables
                .values()
                .any(|fields| stored.schema(fields) != candidate.schema(fields))
        {
            report["first_difference"] = json!({"kind":"schema","seq":0});
            return Ok(report);
        }
        let required = candidate.grants();
        if let Some(capability) = required.difference(&stored.grants()).next() {
            report["first_difference"] =
                json!({"kind":"capability","seq":0,"requested":capability});
            return Ok(report);
        }
        let grants = required.intersection(&original.grants).cloned().collect();
        let mut seed = candidate.seed(&image.seed)?;
        let mut start = original.seed.clone();
        start.limited = true;
        seed.limited = original.welcomes(&start, "then").is_ok();
        let mut candidate = match App::new(candidate, seed, grants) {
            Ok(app) => app,
            Err(e) => {
                let mut diff = refused("screen_blocked", e, values);
                diff["seq"] = json!(0);
                report["first_difference"] = diff;
                return Ok(report);
            }
        };
        report["candidate_fingerprint"] = json!(candidate.fingerprint);
        let title = |app: &App| app.program.screen.as_ref().map(|s| s.title.clone());
        if title(&original) != title(&candidate) {
            let mut diff = mismatch("title", &title(&original), &title(&candidate), values);
            diff["seq"] = json!(0);
            report["first_difference"] = diff;
            return Ok(report);
        }
        // The first page has no moment of its own, so it gets the one of the
        // first decision. Tomorrow the answer is the same.
        let first = journal.events.iter().find_map(|event| event.clock.clone());
        original.moment = Some(first.unwrap_or_else(Clock::fixed));
        candidate.moment.clone_from(&original.moment);
        let mut people = EVERYONE.map(|role| (role, None)).to_vec();
        if original.program.uses_me || candidate.program.uses_me {
            people = journal.people();
            people.extend(EVERYONE.map(|role| (role, Some(SOMEBODY.into()))));
        }
        let check = Compare {
            original: &original,
            candidate,
            values,
            people,
        };
        if let Some(mut diff) = check.screen(&original.seed)? {
            diff["seq"] = json!(0);
            report["first_difference"] = diff;
            return Ok(report);
        }
        for event in &journal.events {
            if let Some(mut diff) = check.event(&journal, event)? {
                diff["seq"] = json!(event.seq);
                diff["room"] = json!(event.request.room);
                diff["at"] = json!(event.request.at);
                if let Some(decision) = event.decided() {
                    diff["action"] = json!(decision.action);
                }
                report["matched_events"] = json!(event.seq - 1);
                report["first_difference"] = diff;
                return Ok(report);
            }
        }
        report["matched_events"] = json!(journal.len());
        report["matches"] = json!(true);
        Ok(report)
    }
}
