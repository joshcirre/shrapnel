//! Look for a case where two programs disagree. The only moves are the app's
//! own buttons, forms and approvals, and what somebody can call by its name,
//! so a person could take every path here.
//! Values come from the code and the rows, starting around the numbers that
//! changed. Finding nothing proves nothing, so the report says what was tried.
//! Mistakes in the app turn up on the way. With one program, they are all it
//! looks for.
mod drill;
mod fuses;
mod values;
pub(super) use drill::literal;

use super::{
    compare::first_change,
    rehearse::with_digits,
    report::digitless,
    rules::{self, Changes},
    scenarios::{Cast, cast},
    storage::Database,
    upgrade::{Plan, migrate},
    *,
};
use crate::{
    language::{Kind, ScenarioStep},
    runtime::{Cells, File, Files, Halt, weight},
};
use std::{
    collections::{HashSet, VecDeque},
    iter,
    path::Path,
    time::{Duration, Instant},
};
use values::{Literals, candidates, combine, moments};

pub enum Start<'a> {
    /// The older program's own starting rows.
    Seed(&'a Image),
    /// The rows a session holds now. The file is only read.
    Session(&'a Path),
}

#[derive(Clone, Copy)]
pub struct Limits {
    /// Decisions to try on both programs.
    pub tries: usize,
    /// Decisions in one path.
    pub steps: usize,
    /// Stop here even if there is more to try.
    pub time: Duration,
    /// Called about once a second with the number of decisions so far.
    pub tell: fn(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
enum Class {
    /// Both refuse, for different reasons.
    Wording,
    /// Something else on the page.
    Page,
    /// A rule stops what used to be a mistake. It goes through on neither.
    Repaired,
    /// The same rows behind a different number or a missing button.
    Shown,
    /// Rows, outside actions, or whether it goes through at all.
    Outcome,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// Only actions that changed or use a function that did.
    Changed,
    /// Every action, with a few likely values.
    Likely,
    /// What changed, with an agent's drafts of what a person can also do.
    /// Somebody can change a row while a draft waits.
    Drafts,
    /// Every action, with many values.
    Wide,
}

#[derive(Clone, Debug, PartialEq)]
enum Move {
    Choose {
        /// Which of the people.
        by: usize,
        decision: Decision,
        /// What the same button did in the older version, if not this.
        was: Option<Decision>,
    },
    Approve,
    /// Call an action by its name, or ask a function, which changes nothing.
    Call {
        /// Which of the people, or a device.
        by: Option<usize>,
        decision: Decision,
    },
    /// Read the page. This ends a path and changes nothing.
    Look {
        by: usize,
    },
}

/// Who makes the moves: a person, an agent, and for a program that asks who is
/// there also some others.
struct People {
    list: Vec<Actor>,
    reviewer: Actor,
    device: Actor,
}

/// How many of those that the code or the rows name.
const KNOWN: usize = 3;

impl People {
    fn agent(&self, by: usize) -> bool {
        self.list[by].role == Role::Agent
    }

    fn caller(&self, by: Option<usize>) -> &Actor {
        by.map_or(&self.device, |by| &self.list[by])
    }

    /// Whose page says what a move led to. A drill reads it as a person.
    fn looks(&self, base: &Snapshot, act: &Move) -> &Actor {
        let by = match act {
            Move::Choose { by, .. } | Move::Look { by } => *by,
            Move::Call { by, .. } => by.unwrap_or(0),
            Move::Approve => {
                let author = base.pending.first().map(|draft| &draft.author);
                let mut list = self.list.iter();
                list.position(|it| Some(it) == author).unwrap_or(0)
            }
        };
        &self.list[if self.agent(by) { 0 } else { by }]
    }

    /// Some that the code or the rows name, if either program asks. An app that
    /// everybody can join begins without any, and a rule can ask for two others.
    fn known([from, to]: [&App; 2], state: &State) -> Self {
        let Cast {
            human,
            reviewer,
            agent,
            device,
        } = cast();
        let mut list = vec![human, agent];
        if from.program.uses_me || to.program.uses_me {
            let mut add = |name: &str, most: usize| {
                let same = |it: &Actor| it.id.to_lowercase() == name.to_lowercase();
                if list.len() < 2 + most && !list.iter().any(same) && !same(&reviewer) {
                    list.push(Actor {
                        id: name.to_owned(),
                        role: Role::Reviewer,
                    });
                }
            };
            for name in [from.known(state), to.known(state)].concat() {
                add(&name, KNOWN);
            }
            for name in [SOMEBODY, "Somebody else"] {
                add(name, 2);
            }
        }
        Self {
            list,
            reviewer,
            device,
        }
    }
}

struct Done {
    next: Snapshot,
    /// The rows this leads to, which for a draft is after its approval.
    after: State,
    kind: Cow<'static, str>,
    entry: Entry,
    metrics: BTreeMap<String, i64>,
    gives: Option<Value>,
}

enum Turn {
    /// This screen does not offer it.
    Absent,
    Refused {
        reason: String,
        stale: bool,
        /// A mistake in the app. No rule of its own said no.
        fault: Option<Box<Halt>>,
    },
    Done(Box<Done>),
    Seen(Arc<Projection>),
}

#[derive(Clone)]
struct Situation {
    old: Snapshot,
    new: Snapshot,
    path: Vec<Move>,
    /// Rows that differ from the start, which is enough to tell two
    /// situations apart without reading whole tables.
    writes: BTreeMap<(bool, String, i64), Option<Arc<Cells>>>,
}

/// One value to pretend that a row has.
struct Idea {
    order: (bool, usize, usize),
    table: String,
    id: i64,
    column: String,
    value: Value,
}

/// Which of the two programs makes a move.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Old,
    New,
}

/// Buttons and forms that kept their label and now do something else, as the
/// old choice and the new one. A person would press them all the same.
fn relabelled<'a>(old: &'a Projection, new: &'a Projection) -> Vec<(&'a Choice, &'a Choice)> {
    let only = |these: &'a Projection, those: &Projection| -> Vec<&'a Choice> {
        let known: HashSet<_> = those.choices.iter().map(|c| &c.decision).collect();
        let mine = these.choices.iter();
        mine.filter(|c| !known.contains(&c.decision)).collect()
    };
    let (gone, fresh) = (only(old, new), only(new, old));
    if gone.is_empty() || fresh.is_empty() {
        return vec![];
    }
    // A fixed value that became a field is the same choice with more room.
    let widened = |a: &Choice, b: &Choice| {
        let fixed = |from: &Choice, to: &Choice| {
            let mut fields = to.fields.iter();
            fields.any(|field| from.decision.args.contains_key(&field.name))
        };
        fixed(a, b) || fixed(b, a)
    };
    // In a list, every row can have the same label. They belong together if
    // they are about the same thing, which is another value they share.
    let related = |a: &Choice, b: &Choice| {
        let mut args = a.decision.args.iter();
        a.decision.action == b.decision.action
            && args.any(|(key, value)| b.decision.args.get(key) == Some(value))
    };
    let labelled = |list: &[&'a Choice], label: &str| -> Vec<&'a Choice> {
        let named = list.iter().copied();
        named.filter(|choice| choice.label == label).collect()
    };
    let mut pairs = vec![];
    for now in &fresh {
        let (before, after) = (labelled(&gone, &now.label), labelled(&fresh, &now.label));
        let was = match (&before[..], after.len()) {
            ([was], 1) => Some(*was),
            _ => {
                let mut close = before.iter().filter(|was| related(was, now));
                let first = close.next().filter(|_| close.next().is_none());
                first.copied().filter(|was| {
                    let rivals = after.iter().filter(|other| related(was, other));
                    rivals.count() == 1
                })
            }
        };
        if let Some(was) = was.filter(|was| !widened(was, now)) {
            pairs.push((was, *now));
        }
    }
    pairs
}

/// What each side offers in one situation, to each of the people.
struct Views {
    old: Vec<Arc<Projection>>,
    new: Vec<Arc<Projection>>,
}

/// A mistake in the new program, and the shortest way to it so far.
struct Fault {
    halt: Box<Halt>,
    path: Vec<Move>,
    /// How the old program failed there, if it did.
    was: Option<Box<Halt>>,
}

/// What went wrong, and the statement it went wrong at.
type Spot = (String, Vec<usize>);

/// Mistakes that one program makes, each once.
type Faults = BTreeMap<Spot, Fault>;

/// The outcome of a provisional move.
enum Glance {
    /// Both did the same. Carry on from here if nobody has been there.
    Agree(Option<Box<Situation>>),
    /// Make the move again with every check.
    Unsure,
}

struct Case {
    class: Class,
    path: Vec<Move>,
    detail: Value,
}

#[derive(Default)]
struct Tally {
    tries: usize,
    situations: usize,
    deepest: usize,
    sampled: bool,
    ran_out: bool,
    late: bool,
    /// Some situations were left out, because they take too much memory.
    full: bool,
}

/// How much all the situations in one search may take, in bytes.
const ROOM: u64 = 128 << 20;

struct Hunt<'a> {
    from: &'a App,
    to: &'a App,
    people: People,
    /// Actions that do something else for somebody else.
    personal: Names,
    start: Situation,
    /// The checkpoint the first decision is made at.
    at: usize,
    limits: Limits,
    began: Instant,
    /// When this part of the search has to stop, counted from the beginning.
    until: Duration,
    told: u64,
    changes: Changes,
    near: Literals,
    far: Literals,
    /// What the drills choose as a file, by the input that it is for.
    files: BTreeMap<String, Vec<String>>,
    tally: Tally,
    best: Option<Case>,
    /// A change to one row that the start only pretends to have.
    supposing: Option<Value>,
    /// Both are the same program, so there is no difference to look for.
    alone: bool,
    faults: Faults,
    /// Mistakes in the old program, to tell which of those are new.
    known: Faults,
}

impl App {
    fn look(&self, rows: &State, actor: &Actor) -> Arc<Projection> {
        let rows = self.seen_by(rows, &actor.id);
        self.screen(&rows, actor.role, false).unwrap_or_default()
    }

    /// Find the same decision on this app's screen. A form can gain or lose a
    /// field between versions, so fill in a plausible value for a new one.
    fn fit(&self, view: &Projection, decision: &Decision) -> Option<(usize, Decision)> {
        let whole = |choice: &Choice| {
            let mut fields = choice.fields.iter();
            choice.matches(decision) && fields.all(|f| decision.args.contains_key(&f.name))
        };
        if let Some(index) = view.choices.iter().position(whole) {
            return Some((index, decision.clone()));
        }
        let (index, choice) =
            view.choices.iter().enumerate().find(|(_, choice)| {
                choice.decision.action == decision.action
                    && choice.decision.args.iter().all(|(key, value)| {
                        decision.args.get(key).is_none_or(|known| known == value)
                    })
            })?;
        let mut args = choice.decision.args.clone();
        for field in &choice.fields {
            let none = Literals::default();
            let value = decision.args.get(&field.name).cloned().or_else(|| {
                candidates(
                    field,
                    &none,
                    &none,
                    &[],
                    &State::new().at(self.moment.clone()),
                    true,
                )
                .into_iter()
                .next()
            })?;
            args.insert(field.name.clone(), value);
        }
        // Nothing to adapt means the older choice is simply gone.
        (args != decision.args).then(|| {
            (
                index,
                Decision {
                    action: decision.action.clone(),
                    args,
                },
            )
        })
    }

    /// The same for what somebody calls.
    fn fit_call(&self, decision: &Decision) -> Option<Decision> {
        if !self.program.callables().contains(&decision.action) {
            return None;
        }
        let form = Projection {
            choices: vec![self.form(&decision.action)?],
            ..Projection::default()
        };
        Some(self.fit(&form, decision)?.1)
    }

    /// What a function answers, as if it was a page.
    fn asked(&self, base: &Snapshot, actor: &Actor, decision: &Decision) -> Turn {
        let Decision { action, args } = decision;
        let from = self.program.drilled_from(action).channel();
        let rows = self.seen_by(&base.state, &actor.id);
        let rows = self.dated(&rows);
        let allowed = (&self.grants, from);
        let trace = self.trace.as_ref();
        match self.program.answer(action, args, &rows, allowed, trace) {
            Ok((gives, _, said)) => Turn::Seen(Arc::new(Projection {
                elements: vec![json!({"gives":gives,"says":said})],
                ..Projection::default()
            })),
            Err(error) => Turn::refused(error, false),
        }
    }

    fn chosen_files(&self, found: &mut BTreeMap<String, Vec<String>>) {
        let seed = self.seed.by(Some(cast().human.id.into()));
        for (_, step) in self.program.scenarios.values().flatten() {
            let ScenarioStep::Choose { action, args, .. } = step else {
                continue;
            };
            let args = self.program.scenario_values(args, &seed, &Row::new());
            for (name, value) in args.unwrap_or_default() {
                let input = format!("{action}.{name}");
                if self.program.files.contains(&input)
                    && let Some(text) = value.as_str()
                    && let texts = found.entry(input).or_default()
                    && !texts.iter().any(|known| known == text)
                {
                    texts.push(text.to_owned());
                }
            }
        }
    }

    /// Make one move. With `views` the result is provisional: nobody has
    /// opened the page it leads to, and it has no metrics.
    fn take(
        &self,
        side: Side,
        base: &Snapshot,
        at: usize,
        (people, act): (&People, &Move),
        views: Option<&[Arc<Projection>]>,
    ) -> Turn {
        let mut seen = None;
        let (actor, action) = match act {
            Move::Look { by } => {
                let Actor { id, role } = &people.list[*by];
                let rows = self.seen_by(&base.state, id);
                let page = self.screen(&rows, *role, true);
                // What is in a file can go wrong too, or be something else.
                let page = page.and_then(|page| match page.files.is_empty() {
                    true => Ok(page),
                    false => self.files(&rows, *role, Files::All).map(Arc::new),
                });
                return match page {
                    Ok(view) => Turn::Seen(view),
                    Err(error) => Turn::refused(error, false),
                };
            }
            Move::Approve => {
                let Some(draft) = base.pending.first() else {
                    return Turn::Absent;
                };
                (&people.reviewer, Operation::Approve { proposal: draft.id })
            }
            Move::Call { by, decision } => {
                let actor = people.caller(*by);
                let Some(decision) = self.fit_call(decision) else {
                    return Turn::Absent;
                };
                if self.program.asks(&decision.action) {
                    return self.asked(base, actor, &decision);
                }
                let through = self.program.drilled_from(&decision.action);
                let Decision { action, args } = decision;
                let call = Operation::Call {
                    through,
                    action,
                    args,
                };
                (actor, call)
            }
            Move::Choose { by, decision, was } => {
                let was = was.as_ref().filter(|_| side == Side::Old);
                let decision = was.unwrap_or(decision);
                let actor = &people.list[*by];
                seen = views.map(|views| &views[*by]);
                let fresh = match seen {
                    Some(_) => Arc::default(),
                    None => self.look(&base.state, actor),
                };
                let view = seen.unwrap_or(&fresh);
                let Some((index, decision)) = self.fit(view, decision) else {
                    return Turn::Absent;
                };
                let fields = view.choices[index]
                    .fields
                    .iter()
                    .filter_map(|f| Some((f.name.clone(), decision.args.get(&f.name)?.clone())))
                    .collect();
                let choice = Pick::Number(index + 1);
                (actor, Operation::Choose { choice, fields })
            }
        };
        let request = Mutation {
            room: main_room(),
            at,
            id: "hunt".into(),
            offer: None,
            action,
        };
        let looks = people.looks(base, act);
        let base = &base.at(None, self.who(&actor.id));
        let outcome = match views {
            Some(_) => self.attempt_on(actor, &request, base, seen.map(AsRef::as_ref)),
            None => self.transition(actor, &request, base),
        };
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(error) => {
                let stale = error
                    .downcast_ref::<Problem>()
                    .is_some_and(|problem| problem.code == "stale_proposal");
                return Turn::refused(error, stale);
            }
        };
        let (Some(stamp), Some(entry)) = (&outcome.snapshot.stamp, outcome.evidence) else {
            return Turn::Absent;
        };
        let kind = if stamp.kind == "revised" {
            "proposed".into()
        } else {
            stamp.kind.clone()
        };
        let after = outcome
            .projected
            .unwrap_or_else(|| outcome.snapshot.state.clone());
        if let Err(error) = self.program.check_invariants(&after) {
            return Turn::refused(error, false);
        }
        let metrics = match views {
            Some(_) => BTreeMap::new(),
            None => self.look(&after, looks).metrics.clone(),
        };
        Turn::Done(Box::new(Done {
            next: outcome.snapshot,
            after,
            kind,
            entry,
            metrics,
            gives: outcome.gives,
        }))
    }
}

impl Projection {
    /// The first thing that reads differently, and the form or button it is in.
    fn difference(&self, other: &Self) -> Option<Value> {
        let leaf = |place: Option<&String>, a: &Value, b: &Value| {
            let mut leaf = first_change(a, b, true);
            let path = leaf["path"].as_array().into_iter().flatten();
            let steps = path.map(|step| step.as_str().map_or(step.to_string(), str::to_owned));
            let path: String = steps.map(|step| format!("/{step}")).collect();
            let within = path
                .rsplit_once('/')
                .and_then(|(within, _)| b.pointer(within));
            let digits = within.and_then(|part| part["decimals"].as_u64());
            let digits = digits.filter(|_| leaf["candidate"].is_i64());
            let mut shows = |side: &str| json!({"result":"shows","value":leaf[side].take()});
            let found = json!({"in":place,"old":shows("recorded"),"new":shows("candidate")});
            with_digits(found, digits.map(|digits| digits as u32))
        };
        if self.elements != other.elements {
            return Some(leaf(None, &json!(self.elements), &json!(other.elements)));
        }
        if self.notices != other.notices {
            let place = "notify".to_owned();
            return Some(leaf(
                Some(&place),
                &json!(self.notices),
                &json!(other.notices),
            ));
        }
        if let Some((a, b)) = (self.files.iter().zip(&other.files)).find(|(a, b)| a.text != b.text)
        {
            let lines = |file: &File| json!(file.lines().collect::<Vec<_>>());
            return Some(leaf(Some(&a.label), &lines(a), &lines(b)));
        }
        let mut pairs = self.choices.iter().zip(&other.choices);
        let (a, b) = pairs.find(|(a, b)| a != b)?;
        Some(leaf(Some(&a.label), &json!(a), &json!(b)))
    }
}

impl App {
    /// Two rows can hit the same mistake. Where it stopped for having too much
    /// to do depends on how much there was, so only the action counts then.
    fn spot(&self, halt: &Halt) -> Spot {
        if halt.exhausted() {
            let place = self.place(halt).unwrap_or_default();
            return (json!(place.last().map(|at| &at["in"])).to_string(), vec![]);
        }
        (digitless(&halt.plain), halt.steps.clone())
    }

    /// The same for two programs, where each statement has another address.
    /// A helper that both have can fail in an action that only one has, so
    /// this takes in the whole way there.
    fn cause(&self, halt: &Halt) -> Result<(String, Vec<(Value, Value)>)> {
        let mut trail = self.trail(halt)?;
        if halt.exhausted() {
            let action = trail.pop().map(|(action, _)| (action, Value::Null));
            trail = action.into_iter().collect();
        }
        Ok((digitless(&halt.plain), trail))
    }
}

impl Turn {
    fn refused(error: anyhow::Error, stale: bool) -> Self {
        Self::Refused {
            reason: format!("{error:#}"),
            stale,
            fault: Halt::of(error).filter(|halt| !halt.rule).map(Box::new),
        }
    }

    fn fault(&self) -> Option<&Halt> {
        match self {
            Self::Refused { fault, .. } => fault.as_deref(),
            _ => None,
        }
    }

    fn done(&self) -> Option<&Done> {
        match self {
            Self::Done(done) => Some(done),
            _ => None,
        }
    }

    fn report(&self) -> Value {
        match self {
            Self::Absent => json!({"result":"not_offered"}),
            Self::Seen(_) => json!({"result":"shows"}),
            Self::Refused {
                reason,
                fault: Some(_),
                ..
            } => json!({"result":"fails","reason":reason}),
            Self::Refused {
                reason,
                stale: false,
                ..
            } => json!({"result":"refused","reason":reason}),
            Self::Refused { reason, .. } => json!({"result":"stale","reason":reason}),
            Self::Done(done) => {
                let mut report = json!({"result":if done.kind == "proposed" {"waits"} else {"goes_through"},
                    "effects":done.entry.effects});
                if let Some(gives) = &done.gives {
                    report["gives"] = gives.clone();
                }
                report
            }
        }
    }
}

impl Hunt<'_> {
    fn shared(&self) -> impl Iterator<Item = (&String, Vec<&String>)> {
        self.from
            .program
            .tables
            .iter()
            .filter_map(|(table, fields)| {
                let kept = self.to.program.tables.get(table)?;
                let names = fields
                    .iter()
                    .filter(|f| kept.contains(f) && f.0 != crate::language::RUN)
                    .map(|(name, _)| name);
                Some((table, names.collect()))
            })
    }

    /// Rows that end up different, on the columns both programs have.
    fn rows(&self, was: &State, now: &State) -> Vec<Value> {
        let mut changes = vec![];
        for (table, columns) in self.shared() {
            for id in was[table].apart(&now[table]) {
                let cell = |state: &State, column: &str| {
                    state[table]
                        .get(&id)
                        .and_then(|row| row.fields.get(column).cloned())
                };
                for column in &columns {
                    let (old, new) = (cell(was, column), cell(now, column));
                    if old != new {
                        changes.push(
                            json!({"table":table,"id":id,"column":column,"old":old,"new":new}),
                        );
                    }
                }
            }
        }
        changes
    }

    /// What two turns from the same situation disagree about, if anything.
    fn compare(
        &self,
        here: &Situation,
        act: &Move,
        old: &Turn,
        new: &Turn,
    ) -> Option<(Class, Value)> {
        let class = match (old, new) {
            (Turn::Refused { fault: None, .. }, Turn::Refused { fault: Some(_), .. }) => {
                Class::Outcome
            }
            (Turn::Refused { fault: Some(_), .. }, Turn::Refused { fault: None, .. }) => {
                Class::Repaired
            }
            (Turn::Refused { reason: a, .. }, Turn::Refused { reason: b, .. }) if a != b => {
                Class::Wording
            }
            (Turn::Done(_), Turn::Refused { .. }) | (Turn::Refused { .. }, Turn::Done(_)) => {
                Class::Outcome
            }
            (Turn::Done(_), Turn::Absent) | (Turn::Absent, Turn::Done(_)) => Class::Shown,
            (Turn::Seen(a), Turn::Seen(b)) => {
                return a.difference(b).map(|detail| (Class::Page, detail));
            }
            (Turn::Done(a), Turn::Done(b)) => {
                let written = |done: &Done| {
                    let rows = done.entry.records.iter().filter(|row| row.wrote());
                    rows.map(|r| ((r.table.clone(), r.id), r.after.clone()))
                        .collect::<BTreeMap<_, _>>()
                };
                let moved = written(a) != written(b) && !self.rows(&a.after, &b.after).is_empty();
                let sent = a.entry.effects != b.entry.effects;
                if moved || a.kind != b.kind || sent || a.gives != b.gives {
                    Class::Outcome
                } else if a
                    .metrics
                    .iter()
                    .any(|(k, v)| b.metrics.get(k).is_some_and(|w| w != v))
                {
                    Class::Shown
                } else {
                    return None;
                }
            }
            _ => return None,
        };
        let mut detail = json!({"old":old.report(),"new":new.report()});
        if class != Class::Wording {
            let after = |turn: &Turn, app: &App, base: &Snapshot| match turn.done() {
                Some(done) => (done.after.clone(), done.metrics.clone()),
                None => {
                    let looks = self.people.looks(base, act);
                    let metrics = app.look(&base.state, looks).metrics.clone();
                    (base.state.clone(), metrics)
                }
            };
            let (left, was) = after(old, self.from, &here.old);
            let (right, now) = after(new, self.to, &here.new);
            detail["rows"] = json!(self.rows(&left, &right));
            let looks = self.people.looks(&here.new, act);
            let digits = self.to.look(&right, looks).decimals.clone();
            detail["metrics"] = was
                .iter()
                .filter_map(|(name, a)| {
                    let b = now.get(name)?;
                    let change = || json!({"metric":name,"old":a,"new":b});
                    (a != b).then(|| with_digits(change(), digits.get(name).copied()))
                })
                .collect();
        }
        Some((class, detail))
    }

    fn act(&self, here: &Situation, act: &Move) -> (Turn, Turn) {
        let at = self.at + here.path.len();
        (
            (self.from).take(Side::Old, &here.old, at, (&self.people, act), None),
            (self.to).take(Side::New, &here.new, at, (&self.people, act), None),
        )
    }

    fn views(&self, here: &Situation) -> Views {
        let all = |app: &App, base: &Snapshot| {
            let people = self.people.list.iter();
            people.map(|actor| app.look(&base.state, actor)).collect()
        };
        Views {
            old: all(self.from, &here.old),
            new: all(self.to, &here.new),
        }
    }

    /// Whether an agent's draft of this can only lead where a person's does.
    /// That takes a draft either way, open to the same people in both.
    fn same_draft(&self, action: &str) -> bool {
        let find = |app: &'_ App| {
            app.program
                .actions
                .get(action)
                .map(|a| (a.proposal, a.channels.clone()))
        };
        let (old, new) = (find(self.from), find(self.to));
        old == new && old.is_some_and(|(proposal, _)| proposal)
    }

    /// Everything somebody could do next, likely moves first.
    fn moves(&mut self, here: &Situation, views: &Views, reach: Reach) -> Vec<Move> {
        let wide = reach == Reach::Wide;
        let most = if wide { 120 } else { 24 };
        let mut found: Vec<((bool, usize, usize), Move)> = vec![];
        let mut seen = HashSet::new();
        let mut human = Names::new();
        if here.old.pending.len() == 1 || here.new.pending.len() == 1 {
            found.push(((false, 0, 0), Move::Approve));
        }
        for (by, (old, new)) in views.old.iter().zip(&views.new).enumerate() {
            let agent = self.people.agent(by);
            let mut groups: BTreeMap<&str, Vec<&Choice>> = BTreeMap::new();
            let pairs = relabelled(old, new);
            for choice in old.choices.iter().chain(&new.choices) {
                // The new one of a pair stands for both.
                if pairs.iter().any(|(was, _)| std::ptr::eq(*was, choice)) {
                    continue;
                }
                // An agent's draft mostly leads to what the same choice does
                // for a person, so leave those copies for later.
                let action = &choice.decision.action;
                if !agent {
                    // The same button does the same for the next person, if it
                    // doesn't ask who that is.
                    let same = |views: &[Arc<Projection>]| views[0].choices.contains(choice);
                    if by > 0
                        && !self.personal.contains(action)
                        && (same(&views.old) || same(&views.new))
                    {
                        continue;
                    }
                    human.insert(action.clone());
                } else if human.contains(action)
                    && (reach != Reach::Drafts || self.same_draft(action))
                {
                    continue;
                }
                let group = groups.entry(&choice.decision.action).or_default();
                if !group.contains(&choice) {
                    group.push(choice);
                }
            }
            for (action, choices) in groups {
                let quiet = !self.changes.touches(action);
                if quiet && reach == Reach::Changed {
                    continue;
                }
                // Rows in a long list mostly behave alike. Take those the
                // code names, and different others in each situation.
                let several = if wide { 32 } else { 12 };
                self.tally.sampled |= choices.len() > several;
                let stride = choices.len().div_ceil(several).max(1);
                let skip = self.tally.situations.saturating_sub(1) % stride;
                let named = choices.iter().filter(|choice| {
                    let mut fixed = choice.decision.args.values().filter_map(Value::as_i64);
                    stride > 1 && fixed.any(|value| self.near.ints.contains(&value))
                });
                let picked = named
                    .take(4)
                    .chain(choices.iter().skip(skip).step_by(stride));
                for (index, choice) in picked.enumerate() {
                    let options = self.options(here, choice, wide);
                    for (distance, fields) in combine(&choice.fields, &options, most) {
                        let mut decision = choice.decision.clone();
                        let was = pairs.iter().find(|(_, now)| std::ptr::eq(*now, *choice));
                        let was = was.map(|(was, _)| {
                            let mut was = was.decision.clone();
                            was.args.extend(fields.clone());
                            was
                        });
                        decision.args.extend(fields);
                        // Say it the way the new version would hear it.
                        if let Some((_, fitted)) = self.to.fit(new, &decision) {
                            decision = fitted;
                        }
                        if seen.insert((by, decision.clone())) {
                            let act = Move::Choose { by, decision, was };
                            found.push(((quiet, distance, index), act));
                        }
                    }
                }
            }
        }
        let mut called = self.from.program.callables();
        called.extend(self.to.program.callables());
        for (index, name) in called.into_iter().enumerate() {
            let quiet = !self.changes.touches(name);
            if quiet && reach == Reach::Changed {
                continue;
            }
            let form = self.to.form(name).or_else(|| self.from.form(name));
            let Some(form) = form else { continue };
            // Without `me()` it is the same for whoever calls it.
            let first = match self.to.program.drilled_from(name) {
                Through::Cli => Some(0),
                Through::Http | Through::Answer => None,
            };
            let others = 2..self.people.list.len();
            let others = others.filter(|_| self.personal.contains(name)).map(Some);
            let callers: Vec<_> = iter::once(first).chain(others).collect();
            let options = self.options(here, &form, wide);
            for (distance, args) in combine(&form.fields, &options, most) {
                let decision = Decision {
                    action: name.clone(),
                    args,
                };
                for by in &callers {
                    let (by, decision) = (*by, decision.clone());
                    let act = Move::Call { by, decision };
                    found.push(((quiet, distance, index), act));
                }
            }
        }
        found.sort_by_key(|(order, _)| *order);
        found.into_iter().map(|(_, act)| act).collect()
    }

    /// What to try in each field of a form.
    fn options(&self, here: &Situation, form: &Choice, wide: bool) -> Vec<Vec<Value>> {
        let action = &form.decision.action;
        let each = form.fields.iter().map(|field| {
            let files = self.files.get(&format!("{action}.{}", field.name));
            let files = files.map_or(&[][..], Vec::as_slice);
            candidates(field, &self.near, &self.far, files, &here.old.state, wide)
        });
        each.collect()
    }

    /// The situation after a decision both programs agreed on.
    fn advance(&self, here: &Situation, act: &Move, old: &Done, new: &Done) -> Option<Situation> {
        // A drill can only review the one draft that is waiting.
        if old.next.pending.len() > 1 || new.next.pending.len() > 1 {
            return None;
        }
        let mut next = Situation {
            old: old.next.clone(),
            new: new.next.clone(),
            path: here.path.clone(),
            writes: here.writes.clone(),
        };
        next.path.push(act.clone());
        for (side, done, start) in [(false, old, &self.start.old), (true, new, &self.start.new)] {
            if done.kind == "proposed" {
                continue;
            }
            for row in &done.entry.records {
                if !row.wrote() {
                    continue;
                }
                let after = &row.after;
                let key = (side, row.table.clone(), row.id);
                let before = start.state[&row.table].get(&row.id);
                if before.map(|row| &row.fields) == after.as_ref() {
                    next.writes.remove(&key);
                } else {
                    next.writes.insert(key, after.clone());
                }
            }
        }
        Some(next)
    }

    /// What tells one situation from another. Two ways to the same rows and
    /// the same waiting draft need only one look.
    fn key(next: &Situation) -> Result<String> {
        let pending = |side: &Snapshot| {
            let draft = side.pending.first()?;
            let fresh = draft.check_reads(&side.state).is_ok();
            Some((
                draft.entry.call.clone(),
                draft.entry.effects.clone(),
                draft.author.clone(),
                fresh,
            ))
        };
        // The next row of a table gets another ID after its last one went.
        let last = |side: &Snapshot| -> Vec<(String, i64)> {
            let tables = side.state.iter();
            let tables = tables.filter_map(|(name, table)| Some((name.clone(), table.last()?)));
            tables.collect()
        };
        let writes: Vec<_> = next.writes.iter().collect();
        let last = (last(&next.old), last(&next.new));
        digest(&(writes, pending(&next.old), pending(&next.new), last))
    }

    /// Judge a provisional move, opening as few pages as possible. Most moves
    /// agree and end somewhere the search has already been.
    fn glance(
        &self,
        here: &Situation,
        act: &Move,
        (old, new): (&Turn, &Turn),
        seen: &mut HashSet<String>,
    ) -> Result<Glance> {
        let (a, b) = match (old, new) {
            (Turn::Absent, Turn::Absent) => return Ok(Glance::Agree(None)),
            (Turn::Seen(a), Turn::Seen(b)) if a.elements == b.elements => {
                return Ok(Glance::Agree(None));
            }
            (Turn::Refused { reason: a, .. }, Turn::Refused { reason: b, .. }) => {
                let best = self.best.as_ref().map(|best| best.class);
                let known = match (old.fault().is_some(), new.fault().is_some()) {
                    (false, true) => false,
                    (true, false) => best >= Some(Class::Repaired),
                    _ => a == b || best.is_some(),
                };
                return Ok(if known {
                    Glance::Agree(None)
                } else {
                    Glance::Unsure
                });
            }
            (Turn::Done(a), Turn::Done(b)) => (a, b),
            _ => return Ok(Glance::Unsure),
        };
        if self.compare(here, act, old, new).is_some() {
            return Ok(Glance::Unsure);
        }
        let next = self.advance(here, act, a, b);
        let key = match &next {
            Some(next) => Self::key(next)?,
            // A second draft. What it does depends only on the rows.
            None => digest(&(
                "aside",
                here.writes.iter().collect::<Vec<_>>(),
                &a.entry.call,
                &b.entry.call,
            ))?,
        };
        if !seen.insert(key) {
            return Ok(Glance::Agree(None));
        }
        let numbers = |app: &App, base: &Snapshot, done: &Done| {
            let rows = app.seen_by(&done.after, &self.people.looks(base, act).id);
            let view = app.screen(&rows, Role::Reviewer, false);
            view.map(|view| view.metrics.clone()).ok()
        };
        let (Some(was), Some(now)) = (
            numbers(self.from, &here.old, a),
            numbers(self.to, &here.new, b),
        ) else {
            return Ok(Glance::Unsure);
        };
        let differ = was.iter().any(|(k, v)| now.get(k).is_some_and(|w| w != v));
        Ok(if differ {
            Glance::Unsure
        } else {
            Glance::Agree(next.map(Box::new))
        })
    }

    /// Whether everyone can open the page here, on both sides. Moves are
    /// judged on the reviewer's page alone, to keep them quick.
    fn opens(&self, here: &Situation) -> bool {
        [(self.from, &here.old), (self.to, &here.new)]
            .iter()
            .all(|(app, base)| {
                let agent = &*self.people.list[1].id;
                let mut others = [(Role::Agent, agent), (Role::Observer, SOMEBODY)].into_iter();
                others.all(|(role, name)| {
                    let rows = app.seen_by(&base.state, name);
                    app.screen(&rows, role, false).is_ok()
                })
            })
    }

    /// Remember a mistake. One that both programs make is no difference, so
    /// `compare` has nothing to say about it.
    fn note(&mut self, side: Side, path: &[Move], halt: &Halt, was: Option<&Halt>) {
        let (app, faults) = match side {
            Side::Old => (self.from, &mut self.known),
            Side::New => (self.to, &mut self.faults),
        };
        let fault = || Fault {
            halt: Box::new(halt.clone()),
            path: path.to_vec(),
            was: was.cloned().map(Box::new),
        };
        let found = faults.entry(app.spot(halt)).or_insert_with(fault);
        if path.len() < found.path.len() {
            *found = fault();
        }
    }

    fn notice(&mut self, here: &Situation, act: &Move, old: &Turn, new: &Turn) {
        for (side, turn) in [(Side::Old, old), (Side::New, new)] {
            if let Some(halt) = turn.fault() {
                let path = [&here.path[..], std::slice::from_ref(act)].concat();
                self.note(side, &path, halt, old.fault());
            }
        }
    }

    /// Walk a path until this program makes a mistake.
    fn trip(&self, side: Side, path: &[Move]) -> Option<(usize, Box<Halt>)> {
        let mut here = self.start.clone();
        for (index, act) in path.iter().enumerate() {
            let (old, new) = self.act(&here, act);
            let turn = if side == Side::Old { &old } else { &new };
            if let Some(halt) = turn.fault() {
                return Some((index + 1, Box::new(halt.clone())));
            }
            here = self.advance(&here, act, old.done()?, new.done()?)?;
        }
        None
    }

    /// Whether there is room to remember where a decision led. The rows it
    /// wrote are new, and so is the list of all that differs from the start.
    fn fits(&mut self, room: &mut u64, next: &Situation, turns: [&Turn; 2]) -> bool {
        let entries = || turns.iter().filter_map(|turn| Some(&turn.done()?.entry));
        let rows = entries().flat_map(|entry| entry.records.iter().filter(|row| row.wrote()));
        let rows = rows.filter_map(|row| row.after.as_deref());
        let rows = rows.map(|row| row.values().map(weight).sum::<u64>());
        let sent = entries().flat_map(|entry| &entry.effects);
        let sent = sent.map(|effect| effect.args.values().map(weight).sum());
        let sizes = rows.chain(sent).map(|size| 512 + size);
        let size = 256 * next.writes.len() as u64 + sizes.sum::<u64>();
        let left = room.checked_sub(size);
        *room = left.unwrap_or(*room);
        self.tally.full |= left.is_none();
        left.is_some()
    }

    fn out_of_time(&mut self) -> bool {
        let spent = self.began.elapsed();
        if spent.as_secs() > self.told {
            self.told = spent.as_secs();
            (self.limits.tell)(self.tally.tries);
        }
        let late = spent >= self.until;
        self.tally.late |= late;
        late
    }

    fn search(&mut self, reach: Reach, tries: usize) -> Result<()> {
        let stop = self.tally.tries + tries;
        let mut seen = HashSet::new();
        let mut queue = VecDeque::from([self.start.clone()]);
        let mut room = ROOM;
        while let Some(here) = queue.pop_front() {
            self.tally.situations += 1;
            if !here.path.is_empty() && !self.opens(&here) {
                // The decision that led here fails on one side, or on both.
                for side in [Side::Old, Side::New] {
                    if let Some((steps, halt)) = self.trip(side, &here.path) {
                        self.note(side, &here.path[..steps], &halt, None);
                    }
                }
                if let Some((case, ..)) = self.walk(&here.path, Class::Outcome) {
                    self.best = Some(case);
                    return Ok(());
                }
                continue;
            }
            for by in 0..self.people.list.len() {
                if self.best.is_none() {
                    let look = Move::Look { by };
                    let (old, new) = self.act(&here, &look);
                    self.notice(&here, &look, &old, &new);
                    let found = self.compare(&here, &look, &old, &new);
                    self.best = found.map(|(class, mut detail)| {
                        detail["to_agent"] = json!(self.people.agent(by));
                        if by > 1 {
                            detail["to"] = json!(self.people.list[by].id);
                        }
                        Case {
                            class,
                            path: [&here.path[..], &[look]].concat(),
                            detail,
                        }
                    });
                }
            }
            let at = self.at + here.path.len();
            let views = self.views(&here);
            for act in self.moves(&here, &views, reach) {
                if self.tally.tries >= stop || self.out_of_time() {
                    self.tally.ran_out = true;
                    return Ok(());
                }
                self.tally.tries += 1;
                self.tally.deepest = self.tally.deepest.max(here.path.len() + 1);
                let turn = (&self.people, &act);
                let old = (self.from).take(Side::Old, &here.old, at, turn, Some(&views.old));
                let new = (self.to).take(Side::New, &here.new, at, turn, Some(&views.new));
                self.notice(&here, &act, &old, &new);
                let deeper = here.path.len() + 1 < self.limits.steps;
                if let Glance::Agree(next) = self.glance(&here, &act, (&old, &new), &mut seen)? {
                    if let Some(next) = next.filter(|_| deeper)
                        && self.fits(&mut room, &next, [&old, &new])
                    {
                        queue.push_back(*next);
                    }
                    continue;
                }
                let (old, new) = self.act(&here, &act);
                self.notice(&here, &act, &old, &new);
                let found = self.compare(&here, &act, &old, &new);
                let class = found.as_ref().map(|(class, _)| *class);
                if let Some((class, detail)) = found
                    && self.best.as_ref().is_none_or(|best| best.class < class)
                {
                    let path = [&here.path[..], std::slice::from_ref(&act)].concat();
                    self.best = Some(Case {
                        class,
                        path,
                        detail,
                    });
                }
                if class == Some(Class::Outcome) {
                    return Ok(());
                }
                if deeper
                    && let (Some(a), Some(b)) = (old.done(), new.done())
                    && let Some(next) = self.advance(&here, &act, a, b)
                    && self.fits(&mut room, &next, [&old, &new])
                {
                    queue.push_back(next);
                }
            }
        }
        Ok(())
    }

    fn settled(&self) -> bool {
        self.best
            .as_ref()
            .is_some_and(|best| best.class == Class::Outcome)
    }

    /// Change one value in one row to something the changed code cares about,
    /// and look again from there. Such a row may not be possible in practice.
    fn suppose(&mut self, plan: &Plan) -> Result<()> {
        let start = self.start.clone();
        let mut fallback = None;
        for idea in self.ideas() {
            let Idea {
                table,
                id,
                column,
                value,
                ..
            } = idea;
            let left = self.limits.tries.saturating_sub(self.tally.tries);
            if left == 0 || self.out_of_time() {
                break;
            }
            let mut state = start.old.state.clone();
            let Some(mut record) = state[&table].get(&id).cloned() else {
                continue;
            };
            let was = record.fields_mut().insert(column.clone(), value.clone());
            if let Some(rows) = state.get_mut(&table) {
                rows.insert_mut(id, record);
            }
            // A row the page cannot show is not worth looking at.
            let mut next = migrate(self.from, self.to, plan, &state, None)?;
            next.limited = true;
            let opens = |app: &App, rows: &State| {
                let rows = app.seen_by(rows, &self.people.list[0].id);
                app.screen(&rows, Role::Reviewer, false).is_ok()
            };
            if !opens(self.from, &state) || !opens(self.to, &next) {
                continue;
            }
            self.start.old.state = state;
            self.start.new.state = next;
            let known = self.best.take();
            self.search(Reach::Likely, left.min(600))?;
            let change = json!({"table":table,"id":id,"column":column,"was":was,"value":value});
            if self.settled() {
                self.supposing = Some(change);
                return Ok(());
            }
            let case = std::mem::replace(&mut self.best, known);
            if let Some(case) = case
                && fallback.is_none()
            {
                fallback = Some((case, self.start.clone(), change));
            }
        }
        self.start = start;
        if self.best.is_none()
            && let Some((case, start, change)) = fallback
        {
            self.best = Some(case);
            self.start = start;
            self.supposing = Some(change);
        }
        Ok(())
    }

    /// Values to pretend a row has, those named in the changed code first.
    fn ideas(&self) -> Vec<Idea> {
        let code = json!(self.changes.code).to_string();
        let mut ideas = vec![];
        // What a fuse waits for goes with what it asked.
        for (table, columns) in self.shared().filter(|it| !super::upgrade::asks(it.0)) {
            let rows = &self.start.old.state[table];
            let stride = rows.size().div_ceil(8).max(1);
            for (name, kind) in &self.from.program.tables[table] {
                if name == "id" || !columns.contains(&name) {
                    continue;
                }
                let texts = self.near.texts.iter().map(|text| json!(text));
                let mut values: Vec<Value> = match kind.inner() {
                    Kind::Int => {
                        let near = self.near.ints.iter();
                        near.flat_map(|n| [*n, n + 1, n - 1])
                            .map(Value::from)
                            .collect()
                    }
                    Kind::Bool => vec![json!(true), json!(false)],
                    Kind::Text => texts.collect(),
                    Kind::Named(_) => texts
                        .filter(|value| kind.accepts(&self.from.program, value))
                        .collect(),
                    dated if dated.dated() => {
                        let around = moments(dated, self.from.moment.as_ref());
                        texts
                            .filter(|value| dated.accepts(&self.from.program, value))
                            .chain(around)
                            .collect()
                    }
                    _ => continue,
                };
                if kind.optional() {
                    values.push(Value::Null);
                }
                let named = code.contains(&format!(".{name}\""));
                for (index, (id, row)) in rows.iter().step_by(stride).enumerate() {
                    for (distance, value) in values.iter().enumerate() {
                        if row.fields[name] != *value {
                            ideas.push(Idea {
                                order: (!named, distance, index),
                                table: table.clone(),
                                id: *id,
                                column: name.clone(),
                                value: value.clone(),
                            });
                        }
                    }
                }
            }
        }
        ideas.sort_by_key(|idea| idea.order);
        ideas
    }

    /// Walk a path again. Returns the first disagreement of this class.
    fn walk(&self, path: &[Move], class: Class) -> Option<(Case, Situation, Turn, Turn)> {
        let mut here = self.start.clone();
        for act in path {
            let (old, new) = self.act(&here, act);
            if let Some((found, detail)) = self.compare(&here, act, &old, &new)
                && found == class
            {
                let path = [&here.path[..], std::slice::from_ref(act)].concat();
                return Some((
                    Case {
                        class,
                        path,
                        detail,
                    },
                    here,
                    old,
                    new,
                ));
            }
            here = self.advance(&here, act, old.done()?, new.done()?)?;
        }
        None
    }

    /// Leave out every step that does not matter.
    fn shorten(&self, mut case: Case) -> Case {
        let mut index = 0;
        while index + 1 < case.path.len() {
            let mut path = case.path.clone();
            path.remove(index);
            match self.walk(&path, case.class) {
                Some((shorter, ..)) => case = shorter,
                None => index += 1,
            }
        }
        case
    }

    /// The mistakes it came across, those with the shortest way first.
    fn mistakes(&mut self) -> Result<Vec<Value>> {
        let known = self.known.values();
        let known: Vec<_> = known
            .map(|fault| self.from.cause(&fault.halt))
            .collect::<Result<_>>()?;
        // Somebody can edit the statement and not fix it.
        let alike = |(a, old): &(String, Vec<(Value, Value)>), (b, new): &(String, Vec<_>)| {
            let names = |trail: &[(Value, Value)]| {
                let mut names: Vec<_> = trail.iter().map(|(name, _)| name.clone()).collect();
                names.dedup();
                names
            };
            a == b && names(old) == names(new)
        };
        let mut found = vec![];
        for (spot, mut fault) in std::mem::take(&mut self.faults) {
            let mut index = 0;
            while index + 1 < fault.path.len() && self.began.elapsed() < self.until {
                let mut path = fault.path.clone();
                path.remove(index);
                match self.trip(Side::New, &path) {
                    Some((steps, halt)) if self.to.spot(&halt) == spot => {
                        path.truncate(steps);
                        (fault.halt, fault.path) = (halt, path);
                    }
                    _ => index += 1,
                }
            }
            let cause = self.to.cause(&fault.halt)?;
            let was = fault.was.map(|was| self.from.cause(&was)).transpose()?;
            let both = known.contains(&cause) || was.is_some_and(|was| alike(&was, &cause));
            found.push(
                json!({"error":fault.halt.message,"place":self.to.place(&fault.halt)?,
                "both":both && !self.alone,"steps":self.steps(&fault.path)}),
            );
        }
        // Then in the order of the program. `faults` has them by address.
        found.sort_by_cached_key(|fault| {
            let places = fault["place"].as_array().into_iter().flatten().rev();
            let lines: Vec<_> = places
                .map(|at| (at["file"].to_string(), at["line"].as_u64()))
                .collect();
            let steps = fault["steps"].as_array().map(Vec::len);
            (steps, lines, fault["error"].to_string())
        });
        Ok(found)
    }

    fn describe(&self, case: &Case) -> Value {
        let mut report = json!({"class":case.class,"steps":self.steps(&case.path)});
        for (key, value) in case.detail.as_object().into_iter().flatten() {
            report[key] = value.clone();
        }
        report
    }

    fn steps(&self, path: &[Move]) -> Vec<Value> {
        let mut author = None;
        path.iter()
            .map(|act| match act {
                Move::Look { by } => json!({"actor":self.people.list[*by].id,"action":null}),
                Move::Choose { by, decision, was } => {
                    let actor = &self.people.list[*by].id;
                    let action = self.to.program.actions.get(&decision.action);
                    if self.people.agent(*by) || action.is_some_and(|action| action.proposal) {
                        author = Some((actor, decision));
                    }
                    let mut step =
                        json!({"actor":actor,"action":decision.action,"args":decision.args});
                    if let Some(was) = was {
                        step["was"] = json!(was);
                    }
                    step
                }
                Move::Call { by, decision } => {
                    let actor = &self.people.caller(*by).id;
                    json!({"actor":actor,"action":decision.action,"args":decision.args})
                }
                Move::Approve => {
                    let (by, decision) =
                        author.map_or((&self.people.list[0].id, None), |(a, d)| (a, Some(d)));
                    json!({"actor":self.people.reviewer.id,"drafted_by":by,
                        "action":decision.map(|d| &d.action),"args":decision.map(|d| &d.args)})
                }
            })
            .collect()
    }
}

impl Database {
    /// Try the same decisions on both programs until they disagree. If both
    /// are the same program, look for mistakes in it instead.
    pub fn hunt(start: &Start<'_>, image: &Image, plan: &Plan, limits: Limits) -> Result<Value> {
        let preview = crate::language::compile(&image.source)?;
        if preview.screen.is_none() && preview.actions.values().any(|a| a.workflow) {
            return fuses::hunt_standalone(start, image, limits);
        }
        let saved = match start {
            Start::Seed(_) => false,
            Start::Session(path) => Self::read_image(path)? == *image,
        };
        // A session can be from before there were limits.
        let mut to = if saved {
            image.still()
        } else {
            image.checked()
        }?;
        let (mut from, mut state, at) = match start {
            Start::Seed(old) => {
                let app = old.still()?;
                let state = app.seed.clone();
                (app, state, 0)
            }
            Start::Session(path) => {
                let (_, app, journal) = Self::recover(path)?;
                let room = journal.room("main")?;
                let at = room.revision();
                let state = room.snapshot(at)?.state.clone();
                (app, state, at)
            }
        };
        ensure!(
            from.program.workspace == to.program.workspace,
            "The new program is a different app."
        );
        let alone = from.fingerprint == to.fingerprint;
        let plan = &match plan.earlier.is_empty() {
            true => plan.settled(&from.program, &to.program),
            false => plan.needed(&from, &to)?,
        };
        plan.check(&from.program, &to.program)?;
        plan.values(&to.program)?;
        // Every path is walked more than once, so time stands still.
        let mut moment = Clock {
            seed: 0,
            ..state.clock.take().unwrap_or_else(Clock::fixed)
        };
        if (from.program.uses_clock || to.program.uses_clock)
            && let Some(chosen) = super::clock::chosen()?
        {
            moment.now = chosen;
        }
        from.moment = Some(moment.clone());
        to.moment = Some(moment.clone());
        // Every try is a new decision, which may take only so much memory.
        state.limited = true;
        from.seed.limited = true;
        to.seed.limited = true;
        if alone {
            // Each page is the same for both, so nobody has to draw it twice.
            from.pages = to.pages.clone();
            to.trace = Some(Trace::default());
        } else {
            to.trace = Some(Trace::watching(rules::changed_functions(&from, &to)?));
        }
        let era = |state| Snapshot {
            state,
            pending: vec![],
            stamp: None,
            era: 0,
            way: way::Way::default(),
        };
        let mut start_rows = migrate(&from, &to, plan, &state, None)?;
        start_rows.limited = true;
        let changes = rules::changes(&from, &to)?;
        let (mut near, mut far) = (Literals::default(), Literals::default());
        near.read(&Value::Array(changes.code.clone()), false);
        far.read(&Value::Array(rules::every_statement(&from)?), false);
        far.read(&Value::Array(rules::every_statement(&to)?), false);
        if alone {
            // Nothing changed, so no statement matters more than another.
            near.read(&Value::Array(rules::every_statement(&to)?), false);
            near.ints.insert(0);
        }
        let people = People::known([&from, &to], &state);
        let mut personal = Names::new();
        if from.program.uses_me || to.program.uses_me {
            personal.extend(rules::personal(&from)?);
            personal.extend(rules::personal(&to)?);
            let names = people.list.iter().filter(|it| it.role != Role::Agent);
            near.texts.extend(names.map(|it| it.id.clone()));
        }
        let mut files = BTreeMap::new();
        for app in [&to, &from] {
            app.chosen_files(&mut files);
        }
        let mut hunt = Hunt {
            from: &from,
            to: &to,
            people,
            personal,
            start: Situation {
                old: era(state),
                new: era(start_rows),
                path: vec![],
                writes: BTreeMap::new(),
            },
            at,
            limits,
            began: Instant::now(),
            until: limits.time,
            told: 0,
            changes,
            near,
            far,
            files,
            tally: Tally::default(),
            best: None,
            supposing: None,
            alone,
            faults: Faults::new(),
            known: Faults::new(),
        };
        // Go deep on what changed, then across the app, then try many values.
        // Only then suppose that a row holds a value nobody has entered yet.
        // Each takes its part of what is left, so a short one helps the rest.
        let order = [
            (Reach::Changed, 8),
            (Reach::Likely, 3),
            (Reach::Drafts, 2),
            (Reach::Wide, 3),
        ];
        // One program has no changes, and nothing to suppose at the end.
        let order = if alone { &order[1..] } else { &order[..] };
        let whole: u32 = if alone { 8 } else { 20 };
        // Keep some time to find the shortest way to each mistake.
        let clock = f64::from(whole + 1);
        let mut parts = whole;
        for &(reach, part) in order {
            let left = limits.tries.saturating_sub(hunt.tally.tries);
            let share = (left * part as usize).div_ceil(parts as usize);
            parts -= part;
            hunt.until = limits.time.mul_f64(f64::from(whole - parts) / clock);
            if !hunt.settled() && share > 0 {
                hunt.search(reach, share)?;
            }
        }
        let ran_out = hunt.tally.ran_out;
        // A mistake on rows that it makes up may never happen.
        hunt.until = limits.time.mul_f64(f64::from(whole + 1 - parts) / clock);
        let mut mistakes = hunt.mistakes()?;
        hunt.until = limits.time;
        if !hunt.settled() && !alone {
            hunt.suppose(plan)?;
        }
        let case = hunt.best.take().map(|case| hunt.shorten(case));
        // Also hunt any resumable fuses declared alongside the page.
        let mut fuse_tried = 0usize;
        let mut fuse_case = None;
        if to.program.actions.values().any(|a| a.workflow) {
            let fuse_budget = Limits {
                tries: limits.tries.saturating_sub(hunt.tally.tries).max(64),
                steps: limits.steps,
                time: limits
                    .time
                    .saturating_sub(hunt.began.elapsed())
                    .max(Duration::from_secs(1)),
                tell: limits.tell,
            };
            let fuse_report = fuses::explore(
                if alone {
                    None
                } else {
                    Some((&from.program, &hunt.start.old.state, &from.grants))
                },
                &to.program,
                &hunt.start.new.state,
                &to.grants,
                fuse_budget,
            );
            fuse_tried = fuse_report.tried;
            mistakes.extend(fuse_report.mistakes);
            if case.is_none() {
                fuse_case = fuse_report.case;
            }
        }
        let mut report = json!({
            "workspace":to.program.workspace, "from":from.fingerprint, "to":to.fingerprint,
            "start":match start { Start::Seed(_) => "seed", Start::Session(_) => "session" },
            "tried":hunt.tally.tries + fuse_tried, "situations":hunt.tally.situations,
            "longest_path":hunt.tally.deepest, "sampled":hunt.tally.sampled,
            "ran_out":ran_out, "out_of_time":hunt.tally.late, "out_of_room":hunt.tally.full,
            "found":case.is_some() || fuse_case.is_some() || !mistakes.is_empty(),
            "alone":alone, "mistakes":mistakes,
        });
        if let Some(fc) = fuse_case {
            report["case"] = fc;
        }
        if from.program.uses_clock || to.program.uses_clock {
            report["now"] = json!(moment.now);
        }
        if let Some(case) = &case {
            report["case"] = hunt.describe(case);
            let own_rows = match start {
                Start::Seed(old) => old.drill_seed.is_some() || image.drill_seed.is_some(),
                Start::Session(_) => true,
            };
            let case_report = &mut report["case"];
            if let Some(change) = &hunt.supposing {
                case_report["supposing"] = change.clone();
                case_report["no_drill"] =
                    json!("No row has that value yet, so no drill can start from it.");
            } else if own_rows {
                case_report["no_drill"] =
                    json!("Drills start from the app's rows, and this one starts from others.");
            } else {
                match hunt.drill(case) {
                    Some(drill::Proof::New(drill)) => case_report["drill"] = json!(drill),
                    // Pasting it in does not stop the two versions differing.
                    Some(drill::Proof::Known(title)) => case_report["covered_by"] = json!(title),
                    None if case_report["new"]["result"] == "fails" => {
                        case_report["no_drill"] = json!("The new version makes a mistake here.");
                    }
                    None => {
                        case_report["no_drill"] = json!(
                            "`hunt` only writes one about a refusal, a metric or what a call gives. Check what else the page says with `expect \"…\"` in your own."
                        );
                    }
                }
            }
        }
        if !alone && case.is_none_or(|case| case.class != Class::Outcome) {
            report["never_reached"] = json!(rules::untested(&from, &to)?);
        } else if alone {
            let unreached = rules::untested_alone(&to)?;
            if !unreached.is_empty() {
                report["never_reached"] = json!(unreached);
            }
        }
        Ok(report)
    }
}
