//! Replay a code change against exact, verified inputs. Each transition
//! starts from the original immutable checkpoint. Stop at the first mismatch
//! so a past approval never authorizes an altered proposal, even in memory.
use super::*;
use std::path::Path;

struct Compare<'a> {
    original: &'a App,
    candidate: App,
    values: bool,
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

impl Compare<'_> {
    // Compare meaning and order for every participant, ignoring layout
    // containers, colors, and other purely visual changes.
    fn screen(&self, state: &State) -> Result<Option<Value>> {
        for role in [Role::Reviewer, Role::Agent, Role::Observer] {
            let left = self.original.screen(state, role, true)?;
            let right = match self.candidate.screen(state, role, true) {
                Ok(view) => view,
                Err(error) => {
                    let mut diff = refused("screen_blocked", error, self.values);
                    diff["role"] = json!(role);
                    return Ok(Some(diff));
                }
            };
            let mut diff = if left.choices != right.choices {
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
                    mismatch("metric", &left.metrics, &right.metrics, true)
                } else {
                    json!({"kind":"metric"})
                }
            } else if left.facts != right.facts {
                mismatch("facts", &left.facts, &right.facts, self.values)
            } else if left.elements != right.elements && left.evidence() != right.evidence() {
                mismatch("evidence", &left.evidence(), &right.evidence(), self.values)
            } else {
                continue;
            };
            diff["role"] = json!(role);
            return Ok(Some(diff));
        }
        Ok(None)
    }

    fn event(&self, journal: &Journal, event: &Event) -> Result<Option<Value>> {
        let input = &event.request;
        let base = journal.room(&input.room)?.snapshot(input.at)?;
        let left = self.original.transition(&event.actor, input, base)?;
        let right = match self.candidate.transition(&event.actor, input, base) {
            Ok(outcome) => outcome,
            Err(error) => return Ok(Some(refused("blocked", error, self.values))),
        };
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
                    let was_ready = self.original.recheck(draft, state).is_ok();
                    let ready = self.candidate.recheck(draft, state).is_ok();
                    if was_ready != ready {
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
        let (image, original, journal) = Self::recover(path)?;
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
        let seed = candidate.seed(&image.seed)?;
        let candidate = match App::new(candidate, seed, grants) {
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
        let check = Compare {
            original: &original,
            candidate,
            values,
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
                if let Some(decision) = &event.decision {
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
