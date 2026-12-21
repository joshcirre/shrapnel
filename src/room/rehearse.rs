//! Make recorded decisions again on a changed program. Nothing is stored.
//!
//! There are two questions. Judged alone, each decision starts from the exact
//! checkpoint where somebody made it. Carried forward, the whole session runs
//! again from its first row, so one change can lead to the next.
use super::{
    refusals::Refusal,
    rules,
    storage::Database,
    upgrade::{Plan, Upgrade, migrate},
    *,
};
use crate::runtime::Halt;
use std::path::Path;

/// One decision, ready to be made by any program that has the same tables.
pub(super) enum Act {
    Direct(Decision),
    /// An approval depends on what the author read, so draft it again first.
    Approve {
        author: Actor,
        id: usize,
        drafted: State,
        decision: Decision,
    },
}

pub(super) const WITHDRAWN: &str = "This action is no longer offered.";

#[derive(Clone)]
pub(super) struct Rerun {
    /// For a draft, the rows it would lead to once someone approves it.
    pub state: State,
    pub effects: Value,
    metrics: BTreeMap<String, Value>,
    pub waits: bool,
    /// Tables it went through as a whole.
    pub scans: Vec<String>,
}

impl Rerun {
    /// It does nothing outside the app.
    #[cfg(feature = "native")]
    pub fn quiet(&self) -> bool {
        self.effects.as_array().is_none_or(Vec::is_empty)
    }

    /// Nothing is different afterwards, and nobody else has to look at it.
    #[cfg(feature = "native")]
    pub fn idle(&self, changes: &[Value]) -> bool {
        changes.is_empty() && self.quiet() && !self.waits
    }
}

#[derive(Clone)]
enum Stop {
    Refused(String),
    /// An approval with nothing to approve, since the author's own choice
    /// takes effect at once on this program.
    Immediate,
}

type Outcome = std::result::Result<Rerun, Stop>;

impl App {
    fn metrics(&self, state: &State) -> Result<BTreeMap<String, Value>> {
        Ok(self
            .screen(state, Role::Reviewer, false)?
            .metrics
            .into_iter()
            .map(|(name, value)| (name, json!(value)))
            .collect())
    }

    fn drafts(&self, actor: &Actor, action: &str) -> Option<bool> {
        let action = self.program.actions.get(action)?;
        Some(actor.role == Role::Agent || action.proposal)
    }

    // Find a recorded decision by its action and arguments. A choice number
    // could point at a different button on the new screen.
    fn again(&self, actor: &Actor, at: usize, base: &State, act: &Act) -> Outcome {
        if let Act::Approve {
            author, decision, ..
        } = act
            && self.drafts(author, &decision.action) == Some(false)
        {
            return Err(Stop::Immediate);
        }
        self.attempt(actor, at, base, act)
            .map(|(rerun, _)| rerun)
            .map_err(|error| Stop::Refused(format!("{error:#}")))
    }

    /// What it leads to, and everything it read on the way.
    pub(super) fn attempt(
        &self,
        actor: &Actor,
        at: usize,
        base: &State,
        act: &Act,
    ) -> Result<(Rerun, Entry)> {
        let trial = match act {
            Act::Direct(decision) => {
                let view = self.screen(base, actor.role, false)?;
                let choice = view
                    .choices
                    .iter()
                    .find(|choice| choice.matches(decision))
                    .context(WITHDRAWN)?;
                self.program.validate_fields(choice, decision)?;
                self.simulate(
                    base,
                    at as i64 + 2,
                    Call {
                        channel: actor.role.channel().into(),
                        action: decision.action.clone(),
                        args: decision.args.clone(),
                    },
                )?
            }
            Act::Approve {
                author,
                id,
                drafted,
                decision,
            } => {
                let view = self.screen(drafted, author.role, false)?;
                let (index, choice) = view
                    .choices
                    .iter()
                    .enumerate()
                    .find(|(_, choice)| choice.matches(decision))
                    .context(WITHDRAWN)?;
                let request = Mutation {
                    room: main_room(),
                    at: id - 1,
                    id: "again".into(),
                    action: Operation::Choose {
                        choice: Pick::Number(index + 1),
                        fields: choice
                            .fields
                            .iter()
                            .map(|field| (field.name.clone(), decision.args[&field.name].clone()))
                            .collect(),
                    },
                };
                let from = Snapshot {
                    state: drafted.clone(),
                    pending: vec![],
                    stamp: None,
                    era: 0,
                };
                let drafted = self.transition(author, &request, &from)?.snapshot;
                let draft = drafted
                    .pending
                    .last()
                    .context("This no longer waits for approval.")?;
                self.recheck(draft, base)?
            }
        };
        ensure!(trial.wait.is_none(), "This action now waits for an answer.");
        let waits = match act {
            Act::Direct(decision) => self.drafts(actor, &decision.action) == Some(true),
            Act::Approve { .. } => false,
        };
        let metrics = self
            .metrics(&trial.state)
            .map_err(|error| Halt::after(error, &trial.entry))?;
        let rerun = Rerun {
            waits,
            metrics,
            scans: trial.entry.table_sizes.keys().cloned().collect(),
            effects: json!(trial.entry.effects),
            state: trial.state,
        };
        Ok((rerun, trial.entry))
    }
}

// Only compare what both programs have. New columns, tables and metrics
// cannot differ from something that never existed.
pub(super) fn row_changes(
    old: &App,
    new: &App,
    was: &State,
    now: &State,
    drops: &Names,
) -> Vec<Value> {
    let mut changes = vec![];
    for (table, fields) in &old.program.tables {
        // A value someone chose to replace is not an outcome of a decision.
        let replaced = |name: &str| drops.contains(&format!("{table}.{name}"));
        let Some(kept) = new.program.tables.get(table) else {
            continue;
        };
        let ids: std::collections::BTreeSet<_> =
            was[table].keys().chain(now[table].keys()).collect();
        for id in ids {
            let (a, b) = (was[table].get(id), now[table].get(id));
            for field in fields
                .iter()
                .filter(|field| kept.contains(field) && !replaced(&field.0))
            {
                let left = a.and_then(|row| row.fields.get(&field.0));
                let right = b.and_then(|row| row.fields.get(&field.0));
                if left != right {
                    changes.push(
                        json!({"table":table,"id":id,"column":field.0,"recorded":left,"new":right}),
                    );
                }
            }
        }
    }
    changes
}

fn metric_changes(was: &BTreeMap<String, Value>, now: &BTreeMap<String, Value>) -> Vec<Value> {
    was.iter()
        .filter_map(|(name, left)| {
            let right = now.get(name)?;
            (left != right).then(|| json!({"metric":name,"recorded":left,"new":right}))
        })
        .collect()
}

/// What changed between two outcomes of the same decision, or nothing.
fn difference(old: &App, new: &App, was: &Outcome, now: &Outcome, drops: &Names) -> Option<Value> {
    match (was, now) {
        // The choice itself is where a missing or extra review shows up.
        (Err(Stop::Immediate), _) | (_, Err(Stop::Immediate)) => None,
        (Err(_), Err(_)) => None,
        (Ok(_), Err(Stop::Refused(reason))) => Some(json!({"blocked":reason})),
        // A draft sends nothing until a second person approves it.
        (Err(Stop::Refused(reason)), Ok(now)) if now.waits => {
            Some(json!({"allowed":true,"reason":reason,"waits":true}))
        }
        (Err(Stop::Refused(reason)), Ok(now)) => Some(json!({"allowed":true,"reason":reason,
            "effects":{"recorded":[],"new":now.effects}})),
        (Ok(was), Ok(now)) => {
            let rows = row_changes(old, new, &was.state, &now.state, drops);
            let metrics = metric_changes(&was.metrics, &now.metrics);
            if rows.is_empty()
                && metrics.is_empty()
                && was.effects == now.effects
                && was.waits == now.waits
            {
                return None;
            }
            let mut report = json!({"rows":rows,"metrics":metrics});
            if was.waits != now.waits {
                report["waits"] = json!(now.waits);
            }
            if was.effects != now.effects {
                report["effects"] = json!({"recorded":was.effects,"new":now.effects});
            }
            Some(report)
        }
    }
}

/// Whether the program behind the record had everything that changed. Without
/// that, the record cannot show an outcome coming back.
fn on_record(era: &App, recorded: &Outcome, change: &Value) -> bool {
    let items = |key: &str| change[key].as_array().into_iter().flatten();
    let column = |item: &Value| {
        let (Some(table), Some(name)) = (item["table"].as_str(), item["column"].as_str()) else {
            return false;
        };
        let fields = era.program.tables.get(table);
        fields.is_some_and(|fields| fields.iter().any(|(field, _)| field == name))
    };
    let metric = |item: &Value| {
        let known = recorded.as_ref().ok().zip(item["metric"].as_str());
        known.is_some_and(|(was, name)| was.metrics.contains_key(name))
    };
    items("rows").all(column) && items("metrics").all(metric)
}

/// What one decision came to.
#[derive(Clone)]
enum Step {
    Sent(Value),
    Waits,
    Refused(String),
}

impl Step {
    fn of(outcome: Outcome) -> Option<Self> {
        match outcome {
            Ok(rerun) if rerun.waits => Some(Self::Waits),
            Ok(rerun) => Some(Self::Sent(rerun.effects)),
            Err(Stop::Refused(reason)) => Some(Self::Refused(reason)),
            // The author's own choice already says what happened.
            Err(Stop::Immediate) => None,
        }
    }

    fn change(&self, now: &Self) -> Option<Value> {
        match (self, now) {
            (Self::Refused(_), Self::Refused(_)) | (Self::Waits, Self::Waits) => None,
            (_, Self::Refused(reason)) => Some(json!({"blocked":reason})),
            (_, Self::Waits) => Some(json!({"waits":true})),
            (Self::Sent(was), Self::Sent(now)) if was == now => None,
            (Self::Sent(was), Self::Sent(now)) => {
                Some(json!({"effects":{"recorded":was,"new":now}}))
            }
            (Self::Waits, Self::Sent(now)) => {
                Some(json!({"waits":false,"effects":{"recorded":[],"new":now}}))
            }
            (Self::Refused(reason), Self::Sent(now)) => Some(json!({"allowed":true,
                "reason":reason,"effects":{"recorded":[],"new":now}})),
        }
    }
}

/// By room and by the step that chose it, so an approval stands in for the
/// draft it decided.
type Steps = BTreeMap<(String, usize), (usize, Step)>;

/// Where the rooms end when every decision is carried forward.
struct Carried {
    states: BTreeMap<String, State>,
    steps: Steps,
}

fn chosen(event: &Event) -> (String, usize) {
    let input = &event.request;
    let step = match input.action {
        Operation::Approve { proposal } => proposal,
        _ => input.at + 1,
    };
    (input.room.clone(), step)
}

struct Rehearsal<'a> {
    journal: &'a Journal,
    from: &'a App,
    to: &'a App,
    plan: &'a Plan,
}

#[derive(Default)]
struct Findings {
    checked: usize,
    refused: usize,
    differences: Vec<Value>,
    /// The new program agrees with the record but not with the current program.
    restored: Vec<Value>,
    /// Tables and columns only the new program has, and how many decisions
    /// would write to each. The past has nothing to compare them with.
    new_writes: BTreeMap<String, usize>,
    /// What each decision came to when somebody made it.
    recorded: Steps,
}

impl Rehearsal<'_> {
    /// A recorded state as the current program and the new program would hold it.
    fn states(&self, base: &Snapshot) -> Result<(State, State)> {
        let current = self.journal.modernize(self.from, None, base)?.state;
        let next = migrate(self.from, self.to, self.plan, &current, None)?;
        Ok((current, next))
    }

    /// The same act against the three programs that matter.
    fn acts(
        &self,
        room: &Room,
        act: &Operation,
        base: &Snapshot,
        event: Option<&Event>,
    ) -> Result<Option<[Act; 3]>> {
        match act {
            Operation::Choose { .. } => {
                let Some(decision) = event.and_then(|event| event.decision.as_ref()) else {
                    return Ok(None);
                };
                Ok(Some([(); 3].map(|()| Act::Direct(decision.clone()))))
            }
            Operation::Approve { proposal } => {
                let Some(draft) = base.pending.iter().find(|draft| draft.id == *proposal) else {
                    return Ok(None);
                };
                let source = room.snapshot(draft.id - 1)?;
                let (current, next) = self.states(source)?;
                let act = |drafted| Act::Approve {
                    author: draft.author.clone(),
                    id: draft.id,
                    drafted,
                    decision: draft.decision(),
                };
                Ok(Some([act(source.state.clone()), act(current), act(next)]))
            }
            _ => Ok(None),
        }
    }

    fn judge(
        &self,
        found: &mut Findings,
        actor: &Actor,
        base: &Snapshot,
        at: usize,
        acts: &[Act; 3],
        mut report: Value,
    ) -> Result<Outcome> {
        let era = self.journal.app_at(self.from, base);
        let (current, next) = self.states(base)?;
        let recorded = era.again(actor, at, &base.state, &acts[0]);
        // The current program made this decision, unless it is an older one.
        let now = if std::ptr::eq(era, self.from) {
            recorded.clone()
        } else {
            self.from.again(actor, at, &current, &acts[1])
        };
        let new = self.to.again(actor, at, &next, &acts[2]);
        if let Ok(new) = &new {
            self.note_writes(found, &next, &new.state);
        }
        let (decision, author) = match &acts[0] {
            Act::Direct(decision) => (decision, None),
            Act::Approve {
                decision, author, ..
            } => (decision, Some(author)),
        };
        report["actor"] = json!(actor.id);
        report["at"] = json!(at);
        report["action"] = json!(decision.action);
        report["args"] = json!(decision.args);
        if let Some(author) = author {
            report["drafted_by"] = json!(author.id);
        }
        let merge = |mut report: Value, detail: Value| {
            for (key, value) in detail.as_object().into_iter().flatten() {
                report[key] = value.clone();
            }
            report
        };
        let drops = &self.plan.drops;
        let Some(change) = difference(self.from, self.to, &now, &new, drops) else {
            return Ok(recorded);
        };
        match difference(era, self.to, &recorded, &new, drops) {
            Some(detail) => found.differences.push(merge(report, detail)),
            None if on_record(era, &recorded, &change) => {
                found.restored.push(merge(report, change));
            }
            None => {
                report["compared_with"] = json!("current");
                found.differences.push(merge(report, change));
            }
        }
        Ok(recorded)
    }

    /// Writes to rows or columns that the current program does not have.
    fn note_writes(&self, found: &mut Findings, before: &State, after: &State) {
        for (table, fields) in &self.to.program.tables {
            if before[table].ptr_eq(&after[table]) {
                continue;
            }
            let Some(old) = self.from.program.tables.get(table) else {
                *found.new_writes.entry(table.clone()).or_default() += 1;
                continue;
            };
            for (name, _) in fields {
                let cell = |row: Option<&crate::runtime::Record>| {
                    row.and_then(|row| row.fields.get(name).cloned())
                };
                let fresh = !old.iter().any(|(known, _)| known == name);
                if fresh
                    && after[table]
                        .iter()
                        .any(|(id, row)| cell(Some(row)) != cell(before[table].get(id)))
                {
                    let key = format!("{table}.{name}");
                    *found.new_writes.entry(key).or_default() += 1;
                }
            }
        }
    }

    fn alone(&self) -> Result<Findings> {
        let mut found = Findings::default();
        // An approval covers its draft. Report the outcome that was committed.
        let approved: std::collections::BTreeSet<_> = self
            .journal
            .events
            .iter()
            .filter_map(|event| match event.request.action {
                Operation::Approve { proposal } => Some((event.request.room.as_str(), proposal)),
                _ => None,
            })
            .collect();
        for event in &self.journal.events {
            let input = &event.request;
            let room = self.journal.room(&input.room)?;
            let base = room.snapshot(input.at)?;
            let Some(acts) = self.acts(room, &input.action, base, Some(event))? else {
                continue;
            };
            found.checked += 1;
            let after = room.snapshot(input.at + 1)?;
            let kind = after.stamp.as_ref().map_or("applied", |stamp| &*stamp.kind);
            let report = json!({"seq":event.seq,"room":input.room,"kind":kind});
            let outcome = if approved.contains(&(input.room.as_str(), input.at + 1)) {
                let mut draft = Findings::default();
                let outcome =
                    self.judge(&mut draft, &event.actor, base, input.at, &acts, report)?;
                // Without a review there is no approval to report, so the
                // author's choice is the whole story. Otherwise only say here
                // that the review itself is new or gone.
                let alone = matches!(&acts[0], Act::Direct(decision)
                    if self.to.drafts(&event.actor, &decision.action) == Some(false));
                let keep = |list: Vec<Value>| {
                    let mut list = list;
                    list.retain(|item| alone || item["waits"].is_boolean());
                    list
                };
                found.differences.extend(keep(draft.differences));
                found.restored.extend(keep(draft.restored));
                if alone {
                    for (name, count) in draft.new_writes {
                        *found.new_writes.entry(name).or_default() += count;
                    }
                }
                outcome
            } else {
                self.judge(&mut found, &event.actor, base, input.at, &acts, report)?
            };
            if let Some(step) = Step::of(outcome) {
                found.recorded.insert(chosen(event), (event.seq, step));
            }
        }
        for refusal in &self.journal.refusals {
            let Some((base, acts)) = self.attempt(refusal)? else {
                continue;
            };
            let Refusal { actor, request, .. } = refusal;
            found.refused += 1;
            let report = json!({"after":refusal.after,"room":request.room,"kind":"refused"});
            let _ = self.judge(&mut found, actor, base, request.at, &acts, report)?;
        }
        Ok(found)
    }

    /// A refused attempt, ready to be made again.
    fn attempt(&self, refusal: &Refusal) -> Result<Option<(&Snapshot, [Act; 3])>> {
        let Refusal { actor, request, .. } = refusal;
        let room = self.journal.room(&request.room)?;
        let base = room.snapshot(request.at)?;
        let acts = if let Operation::Choose { choice, fields } = &request.action {
            // Without a matching button there is nothing to make again.
            let era = self.journal.app_at(self.from, base);
            let view = era.screen(&base.state, actor.role, false)?;
            let Ok((_, decision)) = era.choose(&view, choice, fields) else {
                return Ok(None);
            };
            Some([(); 3].map(|()| Act::Direct(decision.clone())))
        } else {
            self.acts(room, &request.action, base, None)?
        };
        Ok(acts.map(|acts| (base, acts)))
    }

    /// Make only what the current program itself refused, so its trace counts
    /// how often each of its rules stopped a real attempt.
    fn refused_here(&self) -> Result<()> {
        for refusal in &self.journal.refusals {
            if let Some((base, [act, ..])) = self.attempt(refusal)?
                && base.era == self.journal.past.len()
            {
                let at = refusal.request.at;
                let _ = self.from.again(&refusal.actor, at, &base.state, &act);
            }
        }
        Ok(())
    }

    /// Run the session from its first row as if a program had always been
    /// there. The same people make the same decisions, which is not a claim
    /// about what they would have done.
    fn carry(&self, app: &App, first: State) -> Result<Carried> {
        let mut rooms = BTreeMap::from([(main_room(), vec![first])]);
        let mut steps = Steps::new();
        let mut upgrades = self.journal.upgrades.iter().peekable();
        for event in self.journal.events.iter().map(Some).chain([None]) {
            let seq = event.map_or(self.journal.len() + 1, |event| event.seq);
            while upgrades.next_if(|upgrade| upgrade.after < seq).is_some() {
                for frames in rooms.values_mut() {
                    frames.extend(frames.last().cloned());
                }
            }
            let Some(event) = event else { break };
            let input = &event.request;
            let frames = &rooms[&input.room];
            let base = &frames[input.at];
            let act = match &input.action {
                Operation::Fork { name } => {
                    let mut prefix = frames[..=input.at].to_vec();
                    prefix.push(base.clone());
                    rooms.insert(name.clone(), prefix);
                    continue;
                }
                Operation::Reject { .. } => None,
                Operation::Choose { .. } => event
                    .decision
                    .as_ref()
                    .map(|decision| Act::Direct(decision.clone())),
                Operation::Approve { proposal } => {
                    let room = self.journal.room(&input.room)?;
                    let pending = &room.snapshot(input.at)?.pending;
                    pending
                        .iter()
                        .find(|draft| draft.id == *proposal)
                        .map(|draft| Act::Approve {
                            author: draft.author.clone(),
                            id: draft.id,
                            drafted: frames[draft.id - 1].clone(),
                            decision: draft.decision(),
                        })
                }
            };
            let outcome = act.map(|act| app.again(&event.actor, input.at, base, &act));
            let next = match &outcome {
                // A draft changes nothing until somebody approves it, and
                // nobody approved what used to take effect at once.
                Some(Ok(rerun)) if !rerun.waits => rerun.state.clone(),
                _ => base.clone(),
            };
            if let Some(step) = outcome.and_then(Step::of) {
                steps.insert(chosen(event), (event.seq, step));
            }
            if let Some(frames) = rooms.get_mut(&input.room) {
                frames.push(next);
            }
        }
        let states = rooms
            .into_iter()
            .filter_map(|(name, mut frames)| Some((name, frames.pop()?)))
            .collect();
        Ok(Carried { states, steps })
    }

    /// Where the same decisions lead on the new program, against the rows
    /// each room has now. What they already lead to on the current program
    /// came with an earlier version, so it is left out.
    fn forward(&self, recorded: &Steps) -> Result<Vec<Value>> {
        let (first, next) = self.states(self.journal.room("main")?.snapshot(0)?)?;
        let new = self.carry(self.to, next)?;
        let known = if self.journal.past.is_empty() {
            None
        } else {
            Some(self.carry(self.from, first)?)
        };
        // Decisions that come out differently only because of earlier ones do
        // not show up when each is judged alone.
        let mut decisions: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
        for (key, (seq, step)) in &new.steps {
            let was = recorded.get(key).map(|(_, step)| step);
            let Some(change) = was.and_then(|was| was.change(step)) else {
                continue;
            };
            let already = known.as_ref().and_then(|known| known.steps.get(key));
            if already.is_some_and(|(_, was)| was.change(step).is_none()) {
                continue;
            }
            let mut item = self.describe(*seq)?;
            for (key, value) in change.as_object().into_iter().flatten() {
                item[key] = value.clone();
            }
            decisions.entry(&key.0).or_default().push(item);
        }
        let mut endings = vec![];
        for (name, room) in &self.journal.rooms {
            let (_, actual) = self.states(room.snapshot(room.revision())?)?;
            let Some(carried) = new.states.get(name) else {
                continue;
            };
            let compare = |was: &State| -> Result<_> {
                let rows = row_changes(self.to, self.to, was, carried, &Names::new());
                let (was, now) = (self.to.metrics(was)?, self.to.metrics(carried)?);
                Ok((rows, metric_changes(&was, &now)))
            };
            let (mut rows, mut metrics) = compare(&actual)?;
            if let Some(known) = known.as_ref().and_then(|known| known.states.get(name)) {
                let state = migrate(self.from, self.to, self.plan, known, None)?;
                let (fresh_rows, fresh_metrics) = compare(&state)?;
                let place =
                    |item: &Value| ["table", "id", "column", "metric"].map(|k| item[k].clone());
                let only = |list: &mut Vec<Value>, fresh: &[Value]| {
                    list.retain(|item| fresh.iter().any(|other| place(other) == place(item)));
                };
                only(&mut rows, &fresh_rows);
                only(&mut metrics, &fresh_metrics);
            }
            // What only the new program has may move without surprising anyone.
            for item in &mut rows {
                let place = (item["table"].as_str(), item["column"].as_str());
                let known = place.0.zip(place.1).is_some_and(|(table, column)| {
                    let fields = self.from.program.tables.get(table);
                    fields.is_some_and(|fields| fields.iter().any(|(name, _)| name == column))
                });
                if !known {
                    item["is_new"] = json!(true);
                }
            }
            let page = self
                .from
                .metrics(&self.states(room.snapshot(room.revision())?)?.0)?;
            for item in &mut metrics {
                if !item["metric"]
                    .as_str()
                    .is_some_and(|name| page.contains_key(name))
                {
                    item["is_new"] = json!(true);
                }
            }
            let decisions = decisions.remove(name.as_str()).unwrap_or_default();
            if !rows.is_empty() || !metrics.is_empty() || !decisions.is_empty() {
                let count = |test: &dyn Fn(&Value) -> bool| {
                    decisions.iter().filter(|item| test(item)).count()
                };
                let refused = count(&|item| item["blocked"].is_string());
                let waiting = count(&|item| item["waits"] == true);
                endings.push(json!({"room":name,"rows":rows,"metrics":metrics,
                    "refused":refused,"waiting":waiting,"decisions":decisions}));
            }
        }
        Ok(endings)
    }

    /// Who decided what in one event.
    fn describe(&self, seq: usize) -> Result<Value> {
        let event = &self.journal.events[seq - 1];
        let input = &event.request;
        let mut item = json!({"seq":seq,"room":input.room,"at":input.at,
            "actor":event.actor.id,"kind":"applied"});
        let mut named = |action: &str, args: &Row| {
            item["action"] = json!(action);
            item["args"] = json!(args);
        };
        if let Some(decision) = &event.decision {
            named(&decision.action, &decision.args);
        } else if let Operation::Approve { proposal } = input.action {
            let base = self.journal.room(&input.room)?.snapshot(input.at)?;
            if let Some(draft) = base.pending.iter().find(|draft| draft.id == proposal) {
                let decision = draft.decision();
                named(&decision.action, &decision.args);
                item["drafted_by"] = json!(draft.author.id);
            }
        }
        Ok(item)
    }

    /// Numbers on the page that change the moment a session moves, before
    /// anybody decides anything.
    fn today(&self) -> Result<Vec<Value>> {
        let mut rooms = vec![];
        for (name, room) in &self.journal.rooms {
            let (current, next) = self.states(room.snapshot(room.revision())?)?;
            let (was, now) = (self.from.metrics(&current)?, self.to.metrics(&next)?);
            let mut metrics = metric_changes(&was, &now);
            let gone = was.iter().filter(|(name, _)| !now.contains_key(*name));
            metrics.extend(
                gone.map(|(name, value)| json!({"metric":name,"recorded":value,"gone":true})),
            );
            if !metrics.is_empty() {
                rooms.push(json!({"room":name,"metrics":metrics}));
            }
        }
        Ok(rooms)
    }
}

impl Database {
    /// Report what a new program would change. With the code from that
    /// report, make the switch. A decision made in between voids the code.
    pub fn upgrade(
        path: &Path,
        image: Image,
        plan: Plan,
        by: &str,
        approve: Option<&str>,
    ) -> Result<Value> {
        let (mut versions, mut from, mut journal) = Self::history(path)?;
        let returns = plan.returns.or_else(|| {
            let same = versions.iter().position(|was| *was == image);
            same.map(|index| index + 1)
        });
        let old = versions.pop().context("This session has no program.")?;
        let mut to = image.compile()?;
        ensure!(
            from.fingerprint != to.fingerprint || old.tenant != image.tenant,
            "This session already runs this program."
        );
        // Something withheld from this session needs a person to add it back.
        let known = from.program.grants();
        let added = image.grants.difference(&old.grants);
        let withheld: Vec<_> = added
            .filter(|name| known.contains(*name))
            .cloned()
            .collect();
        ensure!(
            withheld.is_empty() || plan.grants_chosen,
            "This session was started without {}. Use --allow to list what the new program may do.",
            withheld.join(" and ")
        );
        ensure!(
            from.program.workspace == to.program.workspace,
            "The new program is a different app."
        );
        let leaves = old
            .tenant
            .as_ref()
            .filter(|was| image.tenant.as_ref().is_none_or(|now| now.name != was.name));
        if let Some(tenant) = leaves {
            ensure!(
                plan.leave.as_ref() == Some(&tenant.name),
                "This session runs {name}'s version, and the new program is not {name}'s. Add --leave {name} to give it up, or use {name}'s file.",
                name = tenant.name
            );
        }
        let plan = if plan.earlier.is_empty() {
            plan
        } else {
            plan.needed(&from, &to)?
        };
        plan.check(&from.program, &to.program)?;
        let before = journal.last_hash(&from).clone();
        let link = Upgrade {
            after: journal.len(),
            by: by.into(),
            fills: plan.fills.clone(),
            drops: plan.drops.clone(),
            images: Some(digest(&(&old, &image))?),
            returns,
            digest: String::new(),
        };
        from.trace = Some(Trace::default());
        to.trace = Some(Trace::watching(rules::changed_functions(&from, &to)?));
        let found = Rehearsal {
            journal: &journal,
            from: &from,
            to: &to,
            plan: &plan,
        }
        .alone()?;
        let untested = rules::untested(&from, &to)?;
        let authority = rules::authority(&from, &to);
        from.trace = Some(Trace::default());
        Rehearsal {
            journal: &journal,
            from: &from,
            to: &to,
            plan: &plan,
        }
        .refused_here()?;
        let removed = rules::removed(&from, &to)?;
        from.trace = None;
        to.trace = None;
        let rehearsal = Rehearsal {
            journal: &journal,
            from: &from,
            to: &to,
            plan: &plan,
        };
        let forward = rehearsal.forward(&found.recorded)?;
        let today = rehearsal.today()?;
        let drafts: usize = journal
            .rooms
            .values()
            .filter_map(|room| room.frames.last())
            .map(|last| last.pending.len())
            .sum();
        let added: BTreeMap<_, _> = to
            .program
            .tables
            .keys()
            .filter(|name| !from.program.tables.contains_key(*name))
            .map(|name| (name, to.seed[name].size()))
            .collect();
        let dropped: BTreeMap<_, BTreeMap<_, _>> = plan
            .drops
            .iter()
            .map(|key| {
                let table = key.split('.').next().unwrap_or(key);
                let rows = journal
                    .rooms
                    .iter()
                    .filter_map(|(name, room)| {
                        Some((name, room.frames.last()?.state[table].size()))
                    })
                    .collect();
                (key, rows)
            })
            .collect();
        let mut report = json!({
            "workspace":to.program.workspace,
            "from":from.fingerprint, "to":to.fingerprint,
            "version":journal.past.len() + 2,
            "events":journal.len(), "rooms":journal.rooms.len(),
            "decisions_checked":found.checked, "refusals_checked":found.refused,
            "differences":found.differences, "restored":found.restored,
            "if_it_had_always_run":forward, "numbers_today":today,
            "new_writes":found.new_writes,
            "untested":untested, "removed_rules":removed, "authority":authority,
            "new_capabilities":image.grants.difference(&old.grants).collect::<Vec<_>>(),
            "new_tables":added, "filled":plan.fills, "dropped":dropped,
            "drafts_withdrawn":drafts, "applied":false,
        });
        if let Some(tenant) = &image.tenant {
            report["tenant"] = tenant.summary();
            if let Some(was) = old.tenant.as_ref().filter(|was| was.name == tenant.name) {
                report["tenant"]["overtaken"] = json!(was.overtaken(tenant));
            }
        }
        if let Some(tenant) = leaves {
            report["leaves"] = tenant.summary();
        }
        if let Some(version) = returns {
            report["returns_to"] = json!(version);
        }
        // The code covers this file, both programs as stored and everything
        // the report says, which also depends on attempts that changed nothing.
        let code = code(&(
            "shrapnel.approval/2",
            path.canonicalize()?,
            journal.upgrade_digest(&from, &to, &link)?,
            &journal.refusals,
            &plan.leave,
            &report,
        ))?;
        report["file"] = json!(path);
        // Find anything that would stop the switch before offering it.
        journal.upgrade(Arc::new(from), &to, &link)?;
        let Some(approved) = approve else {
            report["approve"] = json!(code);
            return Ok(report);
        };
        ensure!(
            approved == code || (approved.len() >= 12 && code.starts_with(approved)),
            "The session, the program or the options changed since that preview. Preview the upgrade again."
        );
        Self::commit_upgrade(path, &old, &image, &to, &journal, &before)?;
        report["applied"] = json!(true);
        report["journal"] = Self::verify(path)?;
        Ok(report)
    }
}
