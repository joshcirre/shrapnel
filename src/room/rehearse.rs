//! Make recorded decisions again on a changed program. Nothing is stored.
//!
//! There are two questions. Judged alone, each decision starts from the exact
//! checkpoint where somebody made it. Carried forward, the whole session runs
//! again from its first row, so one change can lead to the next.
use super::{
    ahead::{Course, Drafted, Sight, hands, in_turn},
    pages::Part,
    refusals::Refusal,
    rules,
    storage::Database,
    upgrade::{Mover, Plan, Upgrade, migrate},
    *,
};
use crate::{
    language::Kind,
    runtime::{HEAVY, Halt},
};
use std::{collections::BTreeSet, path::Path};

/// One decision, ready to be made by any program that has the same tables.
#[derive(Clone)]
pub(super) enum Act {
    Direct(Decision),
    /// By its name, so no page has to offer it.
    Call(Through, Decision),
    /// An approval depends on what the author read, so draft it again first.
    Approve {
        author: Actor,
        id: usize,
        drafted: State,
        decision: Decision,
    },
}

/// The numbers on a page, and how many digits of each stand after the point.
type Numbers = BTreeMap<String, (i64, Option<u32>)>;

pub(super) const WITHDRAWN: &str = "This action is no longer offered.";
const OTHER_FIELDS: &str = "This takes other fields now: ";

#[derive(Clone)]
pub(super) struct Rerun {
    /// For a draft, the rows it would lead to once someone approves it.
    pub state: State,
    pub effects: Value,
    /// What a call gives back. A door goes by that.
    pub gives: Option<Value>,
    /// It said what somebody wanted to know, and can't change anything, or gave
    /// something back.
    told: bool,
    metrics: Numbers,
    pub waits: bool,
    /// Tables it went through as a whole.
    pub scans: Vec<String>,
}

impl Rerun {
    /// It does nothing outside the app, and was no question either.
    #[cfg(feature = "native")]
    pub fn quiet(&self) -> bool {
        self.effects.as_array().is_none_or(Vec::is_empty) && !self.told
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

/// Whether it stopped because it needs too much memory.
fn too_heavy(outcome: &Outcome) -> bool {
    matches!(outcome, Err(Stop::Refused(reason)) if reason.ends_with(HEAVY))
}

impl Act {
    fn decision(&self) -> &Decision {
        let (Self::Direct(decision) | Self::Call(_, decision) | Self::Approve { decision, .. }) =
            self;
        decision
    }

    fn decision_mut(&mut self) -> &mut Decision {
        let (Self::Direct(decision) | Self::Call(_, decision) | Self::Approve { decision, .. }) =
            self;
        decision
    }
}

impl App {
    fn metrics(&self, state: &State) -> Result<Numbers> {
        let page = self.screen(state, Role::Reviewer, false)?;
        let digits = |name: &String| page.decimals.get(name).copied();
        let metrics = page.metrics.iter();
        Ok(metrics
            .map(|(name, value)| (name.clone(), (*value, digits(name))))
            .collect())
    }

    pub(super) fn drafts(&self, actor: &Actor, action: &str) -> Option<bool> {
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
        let base = &*self.seen_by(base, &actor.id);
        let act = self.refitted(actor, base, act)?;
        self.attempt(actor, at, base, &act)
            .map(|(rerun, _)| rerun)
            .map_err(|error| Stop::Refused(format!("{error:#}")))
    }

    /// As somebody would do it now, when it may take only so much memory.
    fn within(&self, actor: &Actor, at: usize, base: &State, act: &Act) -> Outcome {
        let (mut base, mut act) = (base.clone(), act.clone());
        base.limited = true;
        if let Act::Approve { drafted, .. } = &mut act {
            drafted.limited = true;
        }
        self.again(actor, at, &base, &act)
    }

    /// The same, but where the recorded decision itself takes more than that,
    /// this one may too. A session can be from before there were limits.
    fn retry(
        &self,
        (actor, at): (&Actor, usize),
        base: &State,
        act: &Act,
        over: impl FnOnce() -> Result<bool>,
    ) -> Result<Outcome> {
        let outcome = self.within(actor, at, base, act);
        Ok(if too_heavy(&outcome) && over()? {
            self.again(actor, at, base, act)
        } else {
            outcome
        })
    }

    /// An act from before its action changed, as somebody would do it now.
    fn refitted<'a>(
        &self,
        actor: &Actor,
        base: &State,
        act: &'a Act,
    ) -> std::result::Result<Cow<'a, Act>, Stop> {
        let (who, rows, decision) = match act {
            Act::Direct(decision) => (actor, base, decision),
            Act::Call(through, decision) => {
                let filled = self.refill(*through, decision).map_err(Stop::Refused)?;
                return Ok(match filled {
                    Some(decision) => Cow::Owned(Act::Call(*through, decision)),
                    None => Cow::Borrowed(act),
                });
            }
            Act::Approve {
                author,
                drafted,
                decision,
                ..
            } => (author, drafted, decision),
        };
        let fitted = self.refit(who, rows, decision);
        let Some(fitted) = fitted.map_err(Stop::Refused)? else {
            return Ok(Cow::Borrowed(act));
        };
        let mut act = act.clone();
        *act.decision_mut() = fitted;
        Ok(Cow::Owned(act))
    }

    /// The same for a call, which has no form. What it takes now and can be
    /// missing is none.
    fn refill(
        &self,
        through: Through,
        decision: &Decision,
    ) -> std::result::Result<Option<Decision>, String> {
        let Decision { action, args } = decision;
        let Some(params) = self.program.takes(through, action) else {
            return Ok(None);
        };
        if self.program.validate(params, args).is_ok() {
            return Ok(None);
        }
        let filled = self.program.complete(action, params, args.clone(), false);
        filled
            .map(|args| {
                let action = action.clone();
                Some(Decision { action, args })
            })
            .map_err(|error| format!("{OTHER_FIELDS}{error:#}"))
    }

    /// A new field that can stay empty is none, and one that the button sets
    /// gets that value. Nobody knows what people would enter in any other.
    /// Nothing means that the decision is fine as it is, or has no button.
    fn refit(
        &self,
        who: &Actor,
        rows: &State,
        decision: &Decision,
    ) -> std::result::Result<Option<Decision>, String> {
        let Some(action) = self.program.actions.get(&decision.action) else {
            return Ok(None);
        };
        let mut other = vec![];
        for (name, kind) in &action.params {
            match decision.args.get(name) {
                None => other.push(format!("{name} (new)")),
                Some(value) if !kind.accepts(&self.program, value) => {
                    let one_of = match kind.inner() {
                        Kind::Named(_) => "one of ",
                        _ => "",
                    };
                    other.push(format!("{name} (now {one_of}{:?})", kind.inner()));
                }
                Some(_) => {}
            }
        }
        let known = |name: &String| action.params.iter().any(|(param, _)| param == name);
        let gone = decision.args.keys().filter(|name| !known(name));
        other.extend(gone.map(|name| format!("{name} (gone)")));
        if other.is_empty() {
            return Ok(None);
        }
        // Without a page there is nothing to say about its buttons.
        let Ok(view) = self.screen(&self.seen_by(rows, &who.id), who.role, false) else {
            return Ok(None);
        };
        let choices = view.choices.iter();
        let mut choices = choices
            .filter(|choice| choice.decision.action == decision.action)
            .peekable();
        if choices.peek().is_none() {
            return Ok(None);
        }
        let mut fitted = choices
            .filter_map(|choice| choice.refit(decision))
            .filter(|now| self.program.validate(&action.params, &now.args).is_ok());
        match fitted.next() {
            Some(now) if fitted.all(|other| other == now) => Ok(Some(now)),
            _ => Err(format!("{OTHER_FIELDS}{}.", other.join(", "))),
        }
    }

    /// What it leads to, and everything it read on the way.
    pub(super) fn attempt(
        &self,
        actor: &Actor,
        at: usize,
        base: &State,
        act: &Act,
    ) -> Result<(Rerun, Entry)> {
        let base = &*self.seen_by(base, &actor.id);
        let trial = match act {
            Act::Call(through, decision) => {
                let channel = through.channel();
                // Somebody took its name away, or its `pub`.
                self.program
                    .takes(*through, &decision.action)
                    .context(WITHDRAWN)?;
                let call = Call {
                    channel: channel.into(),
                    action: decision.action.clone(),
                    args: decision.args.clone(),
                };
                self.simulate(base, at as i64 + 2, call)?
            }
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
                let drafted = &*self.seen_by(drafted, &author.id);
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
                    offer: None,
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
                    way: way::Way::default(),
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
            Act::Approve { .. } | Act::Call(..) => false,
        };
        let metrics = self
            .metrics(&trial.state)
            .map_err(|error| Halt::after(error, &trial.entry))?;
        let action = self.program.actions.get(&act.decision().action);
        let asks = action.is_some_and(|it| it.needs.iter().all(|need| need.ends_with(".read")));
        let rerun = Rerun {
            waits,
            told: trial.gives.is_some() || asks && !trial.said.is_empty(),
            metrics,
            scans: trial.entry.table_sizes.keys().cloned().collect(),
            effects: json!(trial.entry.effects),
            gives: trial.gives,
            state: trial.state,
        };
        Ok((rerun, trial.entry))
    }
}

impl Choice {
    /// The same decision with this button, where the new fields are none.
    fn refit(&self, decision: &Decision) -> Option<Decision> {
        let mut now = decision.clone();
        for (name, value) in &self.decision.args {
            now.args
                .entry(name.clone())
                .or_insert_with(|| value.clone());
        }
        for field in self.fields.iter().filter(|field| field.optional) {
            let none = || field.entered(&Value::Null);
            now.args.entry(field.name.clone()).or_insert_with(none);
        }
        let whole = self.fields.iter().all(|f| now.args.contains_key(&f.name));
        (whole && self.matches(&now)).then_some(now)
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
        let replaced =
            |name: &str| name == crate::language::RUN || drops.contains(&format!("{table}.{name}"));
        let Some(kept) = new.program.tables.get(table) else {
            continue;
        };
        for id in was[table].apart(&now[table]) {
            let (a, b) = (was[table].get(&id), now[table].get(&id));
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

fn metric_changes(was: &Numbers, now: &Numbers) -> Vec<Value> {
    was.iter()
        .filter_map(|(name, (left, before))| {
            let (right, digits) = now.get(name)?;
            let change = || json!({"metric":name,"recorded":left,"new":right});
            (left != right).then(|| with_digits(change(), digits.or(*before)))
        })
        .collect()
}

/// A number that people read as 12.50 says so.
pub(super) fn with_digits(mut change: Value, digits: Option<u32>) -> Value {
    if let Some(digits) = digits {
        change["decimals"] = json!(digits);
    }
    change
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
            let gives = was.gives.as_ref().zip(now.gives.as_ref());
            let gives = gives.filter(|(was, now)| was != now);
            if rows.is_empty()
                && metrics.is_empty()
                && gives.is_none()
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
            if let Some((was, now)) = gives {
                report["gives"] = json!({"recorded":was,"new":now});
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
    /// From each program of the session to the next one, up to the new one.
    moves: Vec<Mover<'a>>,
}

/// What somebody does on one program, and what it comes to.
struct Made {
    base: State,
    act: Act,
    outcome: Outcome,
}

impl Made {
    /// What takes too much memory depends on more than this.
    fn keep(known: &mut Known, seq: &Value, (base, act): (&State, &Act), outcome: &Outcome) {
        if let Some(seq) = seq.as_u64()
            && !too_heavy(outcome)
        {
            // Mostly these are the rows that the last one led to. There are
            // thousands of them, so have them once.
            let last = known.last_key_value();
            let last = last.and_then(|(_, made)| made.outcome.as_ref().ok());
            let last = last.filter(|made| made.state.same_rows(base));
            let mut rows = last.map_or(base, |made| &made.state).at(base.clock.clone());
            rows.limited = base.limited;
            rows.rest();
            let mut outcome = outcome.clone();
            if let Ok(rerun) = &mut outcome {
                rerun.state.rest();
            }
            let made = Self {
                base: rows,
                act: act.clone(),
                outcome,
            };
            known.insert(seq as usize, made);
        }
    }

    /// Whether this is the same on the same rows.
    fn fits(&self, base: &State, act: &Act) -> bool {
        let same =
            |a: &State, b: &State| a.clock == b.clock && a.limited == b.limited && a.same_rows(b);
        let acts = match (&self.act, act) {
            (Act::Direct(a), Act::Direct(b)) => a == b,
            (Act::Call(from, a), Act::Call(with, b)) => from == with && a == b,
            (
                Act::Approve {
                    author,
                    id,
                    drafted,
                    decision,
                },
                Act::Approve {
                    author: by,
                    id: number,
                    drafted: rows,
                    decision: other,
                },
            ) => author == by && id == number && decision == other && same(drafted, rows),
            _ => false,
        };
        acts && same(&self.base, base)
    }
}

/// Where the rooms come to, for who wants to look ahead.
struct Forward<'a> {
    journal: &'a Journal,
    rooms: &'a BTreeMap<String, Vec<State>>,
}

impl Course for Forward<'_> {
    fn rows(&self, room: &str, at: usize) -> Option<State> {
        self.rooms.get(room)?.get(at).cloned()
    }

    fn draft(&self, room: &str, at: usize, id: usize) -> Option<Drafted> {
        self.journal.draft(room, at, id)
    }

    fn after(&self, _: Role) -> Vec<(Role, Part)> {
        vec![(Role::Reviewer, Part::Choices)]
    }

    fn limited(&self) -> bool {
        true
    }
}

/// How many decisions one thread takes at a time. The page after one of them is
/// the page before the next, so this is not a few.
const PART: usize = 16;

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
    /// The same on the current program and on the new one, for whoever carries
    /// it forward. Most of the time that leads to the same rows.
    now: Known,
    new: Known,
}

/// By the number of the decision.
type Known = BTreeMap<usize, Made>;

/// How many of them stay. Each takes some memory, and the rest of a very long
/// session is worked out again.
const KNOWN: usize = 10_000;

impl Findings {
    /// What another one found later on.
    fn add(&mut self, later: Self) {
        self.checked += later.checked;
        self.refused += later.refused;
        self.differences.extend(later.differences);
        self.restored.extend(later.restored);
        for (name, count) in later.new_writes {
            *self.new_writes.entry(name).or_default() += count;
        }
        self.recorded.extend(later.recorded);
        for (known, later) in [(&mut self.now, later.now), (&mut self.new, later.new)] {
            let room = KNOWN.saturating_sub(known.len());
            known.extend(later.into_iter().take(room));
        }
    }
}

impl<'a> Rehearsal<'a> {
    fn new(journal: &'a Journal, from: &'a App, to: &'a App, plan: &'a Plan) -> Self {
        let past = journal.past.iter().zip(&journal.upgrades).enumerate();
        let moves = past.map(|(era, (old, link))| {
            let next = journal.past.get(era + 1).map_or(from, AsRef::as_ref);
            Mover::new(old, next, Cow::Owned(link.plan()))
        });
        let last = Mover::new(from, to, Cow::Borrowed(plan));
        for app in journal.past.iter().map(AsRef::as_ref).chain([from, to]) {
            app.pages.share(hands());
        }
        Self {
            journal,
            from,
            to,
            plan,
            moves: moves.chain([last]).collect(),
        }
    }

    /// A recorded step at the moment that somebody decided something on it.
    fn step(room: &Room, at: usize, clock: Option<&Clock>) -> Result<Snapshot> {
        Ok(room.snapshot(at)?.at(clock, None).into_owned())
    }

    /// The numbers on the page of this person today, if it still opens.
    fn numbers(&self, app: &App, state: &State, who: &str) -> Result<Numbers> {
        let mut today = state.at(self.to.moment.clone()).by(app.who(who));
        today.limited = true;
        app.metrics(&today)
    }

    /// A recorded state as the current program and the new program would hold it.
    fn states(&self, base: &Snapshot) -> Result<(State, State)> {
        let (last, earlier) = self.moves.split_last().context("Expected a program")?;
        let mut current = base.state.clone();
        for step in earlier.iter().skip(base.era) {
            current = step.migrate(&current)?;
        }
        let next = last.migrate(&current)?;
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
            Operation::Call {
                through,
                action,
                args,
            } => Ok(Some([(); 3].map(|()| {
                let (action, args) = (action.clone(), args.clone());
                Act::Call(*through, Decision { action, args })
            }))),
            Operation::Approve { proposal } => {
                let Some(draft) = base.pending.iter().find(|draft| draft.id == *proposal) else {
                    return Ok(None);
                };
                let source = Self::step(room, draft.id - 1, draft.entry.clock.as_ref())?;
                let (current, next) = self.states(&source)?;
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
        let over = || {
            let within = || era.within(actor, at, &base.state, &acts[0]);
            Ok(recorded.is_ok() && too_heavy(&within()))
        };
        // The current program made this decision, unless it is an older one.
        let now = if std::ptr::eq(era, self.from) {
            recorded.clone()
        } else {
            let now = self.from.retry((actor, at), &current, &acts[1], over)?;
            Made::keep(&mut found.now, &report["seq"], (&current, &acts[1]), &now);
            now
        };
        let new = self.to.retry((actor, at), &next, &acts[2], over)?;
        if let Ok(new) = &new {
            self.note_writes(found, &next, &new.state);
        }
        Made::keep(&mut found.new, &report["seq"], (&next, &acts[2]), &new);
        let decision = acts[0].decision();
        let author = match &acts[0] {
            Act::Approve { author, .. } => Some(author),
            _ => None,
        };
        report["actor"] = json!(actor.id);
        report["at"] = json!(at);
        report["action"] = json!(decision.action);
        report["args"] = json!(self.from.in_short(&decision.action, &decision.args));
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
        let approved: BTreeSet<_> = self
            .journal
            .events
            .iter()
            .filter_map(|event| match event.request.action {
                Operation::Approve { proposal } => Some((event.request.room.as_str(), proposal)),
                _ => None,
            })
            .collect();
        // Each was decided on its own rows, so none has to wait for another.
        let parts: Vec<_> = self.journal.events.chunks(PART).collect();
        // A part goes on from rows that moved already. Most of them never
        // change, so thousands of steps have them together.
        let moved = || self.moves.iter().map(Mover::moved).collect::<Vec<_>>();
        let resume = |own: &Rehearsal, moved: Vec<_>| {
            let moves = own.moves.iter().zip(moved);
            moves.for_each(|(mover, moved)| mover.resume(moved));
        };
        if parts.len() > 1 {
            let _ = self.states(self.journal.room("main")?.snapshot(0)?);
        }
        let judge = |part: &&[Event]| {
            // What they note adds up in the order of the decisions.
            let (from, to) = (self.from.beside(), self.to.beside());
            let own = Rehearsal::new(self.journal, &from, &to, self.plan);
            resume(&own, moved());
            let found = own.each(part, &approved)?;
            let moved = own.moves.iter().map(Mover::moved).collect::<Vec<_>>();
            Ok((found, moved, from, to))
        };
        in_turn(&parts, judge, |part: Result<_>| {
            let (part, moved, from, to) = part?;
            found.add(part);
            resume(self, moved);
            self.from.heed(&from);
            self.to.heed(&to);
            Ok(())
        })?;
        for refusal in &self.journal.refusals {
            let Some((base, acts)) = self.attempt(refusal)? else {
                continue;
            };
            let Refusal { actor, request, .. } = refusal;
            found.refused += 1;
            let report = json!({"after":refusal.after,"room":request.room,"kind":"refused"});
            let _ = self.judge(&mut found, actor, &base, request.at, &acts, report)?;
        }
        Ok(found)
    }

    fn each(&self, events: &[Event], approved: &BTreeSet<(&str, usize)>) -> Result<Findings> {
        let mut found = Findings::default();
        for event in events {
            let input = &event.request;
            let room = self.journal.room(&input.room)?;
            let base = &Self::step(room, input.at, event.clock.as_ref())?;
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
                found.now.extend(draft.now);
                found.new.extend(draft.new);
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
        Ok(found)
    }

    /// A refused attempt, ready to be made again.
    fn attempt(&self, refusal: &Refusal) -> Result<Option<(Snapshot, [Act; 3])>> {
        let Refusal { actor, request, .. } = refusal;
        let room = self.journal.room(&request.room)?;
        let held = room.snapshot(request.at)?;
        let era = self.journal.app_at(self.from, held);
        let base = refusal.on(era, held).into_owned();
        let acts = if let Operation::Choose { choice, fields } = &request.action {
            // Without its button there is nothing to make again, and a page
            // from yesterday need not open today.
            let Ok(view) = era.screen(&base.state, actor.role, false) else {
                return Ok(None);
            };
            let Ok((_, decision)) = era.choose(&view, choice, fields) else {
                return Ok(None);
            };
            Some([(); 3].map(|()| Act::Direct(decision.clone())))
        } else {
            self.acts(room, &request.action, &base, None)?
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

    /// Whether somebody decided it before there were limits, and it takes more.
    fn over(&self, event: &Event) -> Result<bool> {
        let input = &event.request;
        let room = self.journal.room(&input.room)?;
        let base = Self::step(room, input.at, event.clock.as_ref())?;
        let era = self.journal.app_at(self.from, &base);
        let acts = self.acts(room, &input.action, &base, Some(event))?;
        Ok(acts.is_some_and(|[act, ..]| {
            too_heavy(&era.within(&event.actor, input.at, &base.state, &act))
        }))
    }

    /// Run the session from its first row as if a program had always been
    /// there. The same people make the same decisions, which is not a claim
    /// about what they would have done.
    fn carry(&self, app: &App, first: State, known: &Known) -> Result<Carried> {
        let mut rooms = BTreeMap::from([(main_room(), vec![first])]);
        let mut steps = Steps::new();
        let mut upgrades = self.journal.upgrades.iter().peekable();
        let events = &self.journal.events;
        let mut sight = Sight::default();
        for event in events.iter().map(Some).chain([None]) {
            let seq = event.map_or(self.journal.len() + 1, |event| event.seq);
            while upgrades.next_if(|upgrade| upgrade.after < seq).is_some() {
                for frames in rooms.values_mut() {
                    frames.extend(frames.last().cloned());
                }
            }
            let Some(event) = event else { break };
            let ready = sight.ready > 0;
            sight.ready = sight.ready.saturating_sub(1);
            let input = &event.request;
            let frames = &rooms[&input.room];
            let base = match &event.clock {
                Some(clock) => &frames[input.at].at(Some(clock.clone())),
                None => &frames[input.at],
            };
            let act = match &input.action {
                Operation::Fork { name } => {
                    let mut prefix = frames[..=input.at].to_vec();
                    prefix.push(base.clone());
                    rooms.insert(name.clone(), prefix);
                    continue;
                }
                Operation::Undo { to } => {
                    let back = frames[*to].again(base);
                    rooms.entry(input.room.clone()).or_default().push(back);
                    continue;
                }
                Operation::Reject { .. } => None,
                Operation::Choose { .. } => event
                    .decision
                    .as_ref()
                    .map(|decision| Act::Direct(decision.clone())),
                Operation::Call { through, .. } => event
                    .decided()
                    .map(|decision| Act::Call(*through, decision.into_owned())),
                Operation::Approve { proposal } => {
                    let room = self.journal.room(&input.room)?;
                    let pending = &room.snapshot(input.at)?.pending;
                    pending
                        .iter()
                        .find(|draft| draft.id == *proposal)
                        .map(|draft| Act::Approve {
                            author: draft.author.clone(),
                            id: draft.id,
                            drafted: match &draft.entry.clock {
                                Some(clock) => frames[draft.id - 1].at(Some(clock.clone())),
                                None => frames[draft.id - 1].clone(),
                            },
                            decision: draft.decision(),
                        })
                }
            };
            let outcome = act.map(|act| {
                let known = known.get(&seq).filter(|known| known.fits(base, &act));
                if let Some(known) = known {
                    return Ok(known.outcome.clone());
                }
                if !ready {
                    // An upgrade is a step of its own, without a decision.
                    let until = upgrades.peek().map_or(events.len(), |link| link.after);
                    let next = events[seq - 1..until].iter().take(sight.far);
                    let (journal, rooms) = (self.journal, &rooms);
                    app.ahead(&Forward { journal, rooms }, next, &mut sight);
                    sight.ready -= 1;
                }
                app.retry((&event.actor, input.at), base, &act, || self.over(event))
            });
            let outcome = outcome.transpose()?;
            let mut next = match &outcome {
                // A draft changes nothing until somebody approves it, and
                // nobody approved what used to take effect at once.
                Some(Ok(rerun)) if !rerun.waits => rerun.state.clone(),
                _ => base.clone(),
            };
            next.limited = false;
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
    fn forward(&self, found: &Findings) -> Result<Vec<Value>> {
        let (first, next) = self.states(self.journal.room("main")?.snapshot(0)?)?;
        let new = self.carry(self.to, next, &found.new)?;
        let known = if self.journal.past.is_empty() {
            None
        } else {
            Some(self.carry(self.from, first, &found.now)?)
        };
        // Decisions that come out differently only because of earlier ones do
        // not show up when each is judged alone.
        let mut decisions: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
        for (key, (seq, step)) in &new.steps {
            let was = found.recorded.get(key).map(|(_, step)| step);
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
            let who = room.regular().unwrap_or(SOMEBODY);
            let (_, actual) = self.states(room.snapshot(room.revision())?)?;
            let Some(carried) = new.states.get(name) else {
                continue;
            };
            // A page that nobody ever had on the screen may not open at all.
            let compare = |was: &State| {
                let rows = row_changes(self.to, self.to, was, carried, &Names::new());
                let [was, now] = [was, carried].map(|rows| self.numbers(self.to, rows, who).ok());
                let metrics = was.zip(now).map(|(was, now)| metric_changes(&was, &now));
                (rows, metrics)
            };
            let (mut rows, metrics) = compare(&actual);
            let mut metrics = metrics.unwrap_or_default();
            if let Some(known) = known.as_ref().and_then(|known| known.states.get(name)) {
                let state = migrate(self.from, self.to, self.plan, known, None)?;
                let (fresh_rows, fresh_metrics) = compare(&state);
                let place =
                    |item: &Value| ["table", "id", "column", "metric"].map(|k| item[k].clone());
                let only = |list: &mut Vec<Value>, fresh: &[Value]| {
                    list.retain(|item| fresh.iter().any(|other| place(other) == place(item)));
                };
                only(&mut rows, &fresh_rows);
                if let Some(fresh) = fresh_metrics {
                    only(&mut metrics, &fresh);
                }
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
            let (current, _) = self.states(room.snapshot(room.revision())?)?;
            let page = self.numbers(self.from, &current, who).ok();
            for item in &mut metrics {
                let name = item["metric"].as_str().unwrap_or_default();
                if page.as_ref().is_some_and(|page| !page.contains_key(name)) {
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
                endings.push(self.seen(
                    who,
                    json!({"room":name,"rows":rows,"metrics":metrics,
                    "refused":refused,"waiting":waiting,"decisions":decisions}),
                ));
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
            item["args"] = json!(self.from.in_short(action, args));
        };
        if let Some(decision) = event.decided() {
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
            let who = room.regular().unwrap_or(SOMEBODY);
            let now = self.numbers(self.to, &next, who)?;
            // Perhaps this program is here because the page stopped opening.
            let was = self.numbers(self.from, &current, who).unwrap_or_default();
            let mut metrics = metric_changes(&was, &now);
            let gone = was.iter().filter(|(name, _)| !now.contains_key(*name));
            metrics.extend(gone.map(|(name, (value, digits))| {
                with_digits(json!({"metric":name,"recorded":value,"gone":true}), *digits)
            }));
            if !metrics.is_empty() {
                rooms.push(self.seen(who, json!({"room":name,"metrics":metrics})));
            }
        }
        Ok(rooms)
    }

    /// Say whose page these numbers are on, if they can be others for somebody
    /// else.
    fn seen(&self, who: &str, mut item: Value) -> Value {
        if self.from.program.uses_me || self.to.program.uses_me {
            item["seen_by"] = json!(who);
        }
        item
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
        let read = storage::read_as(&storage::look(path)?, &image.source)?;
        let returns = plan.returns.or_else(|| {
            let mut each = versions.iter().cloned().enumerate();
            let same = each.position(|(index, mut was)| {
                // A package had this version with other comments.
                if read == Some(index) {
                    was.source.clone_from(&image.source);
                }
                was == image
            });
            same.map(|index| index + 1)
        });
        let old = versions.pop().context("This session has no program.")?;
        let mut to = match returns {
            Some(_) => image.compile()?,
            None => image.checked()?,
        };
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
            plan.settled(&from.program, &to.program)
        } else {
            plan.needed(&from, &to)?
        };
        plan.check(&from.program, &to.program)?;
        plan.values(&to.program)?;
        let before = journal.last_hash(&from).clone();
        let link = Upgrade {
            after: journal.len(),
            by: by.into(),
            fills: plan.fills.clone(),
            drops: plan.drops.clone(),
            images: Some(digest(&(&old, &image))?),
            returns,
            digest: String::new(),
            clock: to.program.uses_clock.then(Clock::noon).transpose()?,
            number: None,
        };
        // A decision from before a program asked for the date has none.
        let today = Some(Clock::noon()?);
        from.moment.clone_from(&today);
        to.moment = today;
        from.trace = Some(Trace::default());
        to.trace = Some(Trace::watching(rules::changed_functions(&from, &to)?));
        let found = Rehearsal::new(&journal, &from, &to, &plan).alone()?;
        let untested = rules::untested(&from, &to)?;
        let authority = rules::authority(&from, &to);
        from.trace = Some(Trace::default());
        Rehearsal::new(&journal, &from, &to, &plan).refused_here()?;
        let removed = rules::removed(&from, &to)?;
        from.trace = None;
        to.trace = None;
        let rehearsal = Rehearsal::new(&journal, &from, &to, &plan);
        let today = rehearsal.today()?;
        let forward = rehearsal.forward(&found)?;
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
        let last = journal.rooms.values().filter_map(|room| room.frames.last());
        let gone = super::upgrade::unanswered(&to, last.map(|last| &last.state));
        if !gone.is_empty() {
            report["questions_gone"] = json!(gone);
        }
        let partial = plan.partial(&from.program, &to.program);
        if !partial.is_empty() {
            report["filled_where_none"] = json!(partial);
        }
        if !to.program.invariants.is_empty() {
            let mut broken = vec![];
            for (name, room) in &journal.rooms {
                if let Some(last) = room.frames.last()
                    && let Ok(migrated) = migrate(&from, &to, &plan, &last.state, None)
                    && let Err(error) = to.program.check_invariants(&migrated)
                {
                    broken.push(json!({"room": name, "error": format!("{error:#}")}));
                }
            }
            for (seq, made) in &found.new {
                if let Ok(rerun) = &made.outcome
                    && let Err(error) = to.program.check_invariants(&rerun.state)
                {
                    broken.push(json!({"event": seq, "error": format!("{error:#}")}));
                }
            }
            if !broken.is_empty() {
                report["broken_invariants"] = json!(broken);
            }
        }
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
        (from.moment, to.moment) = (None, None);
        journal.upgrade(Arc::new(from), &to, &link, true)?;
        let Some(approved) = approve else {
            report["approve"] = json!(code);
            return Ok(report);
        };
        ensure!(
            approved == code || (approved.len() >= 12 && code.starts_with(approved)),
            "The session, the program, the options or the day changed since that preview. Preview the upgrade again."
        );
        Self::commit_upgrade(path, &old, &image, &to, &journal, &before)?;
        report["applied"] = json!(true);
        report["journal"] = Self::verify(path)?;
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            ahead::tests::{ORDERS, app, busy},
            upgrade::Fill,
        },
        *,
    };

    fn before() -> App {
        let long = "fn long(name: Text) -> Int:\n    return 20\n\npub(web, agent) spark add";
        app(&(ORDERS.replacen("pub(web, agent) spark add", long, 1))
            .replace("len(name) < 5", "len(name) < 5 and len(name) < long(name)"))
    }

    /// Names are shorter now, there are more days, and each order has a price.
    fn changed() -> (App, Plan) {
        let swaps = [
            (
                "pub(web, agent) spark add",
                "fn long(name: Text) -> Int:\n    return 10 + 10\n\npub(web, agent) spark add",
            ),
            ("len(name) < 5", "len(name) < 4 and len(name) < long(name)"),
            ("today() + 1", "today() + len(name)"),
            ("open: Bool }", "open: Bool, price: Int }"),
            ("open: true)", "open: true, price: orders.count())"),
        ];
        let source = swaps.iter().fold(ORDERS.to_owned(), |source, (old, new)| {
            assert!(source.contains(old));
            source.replace(old, new)
        });
        let plan = Plan {
            fills: BTreeMap::from([("orders.price".into(), Fill::Value(json!(7)))]),
            ..Plan::default()
        };
        (app(&source), plan)
    }

    #[test]
    fn rows_that_moved_before_end_up_as_if_they_moved_now() {
        let (from, (to, mut plan)) = (app(ORDERS), changed());
        let text = |state: &State| json!([state, state.clock]).to_string();
        for drops in [vec![], vec!["orders.name"], vec!["orders.*"]] {
            plan.drops = drops.iter().map(ToString::to_string).collect();
            if drops == ["orders.name"] {
                let same = Fill::Value(json!("tea"));
                plan.fills.insert("orders.name".into(), same);
            }
            let mover = Mover::new(&from, &to, Cow::Borrowed(&plan));
            for seed in 0..4 {
                let journal = busy(&from, seed, 80);
                for at in 0..400 {
                    let room = journal.rooms.values().nth(at % journal.rooms.len());
                    let frames = &room.unwrap().frames;
                    let state = &frames[at * 31 % frames.len()].state;
                    let known = migrate(&from, &to, &plan, state, None).unwrap();
                    assert_eq!(text(&mover.migrate(state).unwrap()), text(&known));
                }
            }
        }
        // One that doesn't fit says the same each time, also after one that does.
        plan = Plan::default();
        let mover = Mover::new(&from, &to, Cow::Borrowed(&plan));
        let journal = busy(&from, 1, 80);
        let mut refused = 0;
        for frame in &journal.rooms["main"].frames {
            let known = migrate(&from, &to, &plan, &frame.state, None);
            match (mover.migrate(&frame.state), known) {
                (Ok(now), Ok(known)) => assert_eq!(text(&now), text(&known)),
                (now, known) => {
                    let [now, known] = [now, known].map(|it| format!("{:#}", it.unwrap_err()));
                    assert_eq!(now, known);
                    refused += 1;
                }
            }
        }
        assert!(refused > 10 && refused < journal.len());
    }

    #[test]
    fn a_report_is_the_same_however_many_work_on_it() {
        let mut later = 0;
        for seed in 0..4 {
            let (from, (to, plan)) = (before(), changed());
            let journal = busy(&from, seed, 150);
            let report = |together: bool, kept: usize| {
                let (mut from, mut to) = (from.beside(), to.beside());
                // Nothing is left from the last time.
                from.pages = Arc::default();
                to.pages = Arc::default();
                from.trace = Some(Trace::default());
                let changed = rules::changed_functions(&from, &to).unwrap();
                to.trace = Some(Trace::watching(changed));
                let all = Rehearsal::new(&journal, &from, &to, &plan);
                let mut found = if together {
                    all.alone().unwrap()
                } else {
                    let approve = |event: &'_ Event| match event.request.action {
                        Operation::Approve { proposal } => Some(proposal),
                        _ => None,
                    };
                    let approved = journal
                        .events
                        .iter()
                        .filter_map(|event| Some((event.request.room.as_str(), approve(event)?)));
                    all.each(&journal.events, &approved.collect()).unwrap()
                };
                found.new.retain(|seq, _| *seq < kept);
                let untested = rules::untested(&from, &to).unwrap();
                let forward = all.forward(&found).unwrap();
                json!([
                    found.checked,
                    found.differences,
                    found.restored,
                    found.new_writes,
                    untested,
                    forward
                ])
            };
            let known = report(false, 0);
            for kept in [0, 60, usize::MAX] {
                assert_eq!(report(true, kept), known);
            }
            assert!(known[0].as_u64() > Some(80) && known[1].as_array().unwrap().len() > 10);
            assert!(known[4][0]["calls"].as_u64() > Some(8), "{}", known[4]);
            later += known[5].as_array().unwrap().len();
        }
        assert!(later > 0);
    }
}
