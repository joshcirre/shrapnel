//! Draw the pages of the next decisions side by side, before each decision is
//! made again in its turn. A record says what everybody chose, so the rows that
//! follow are quickly known. Nothing here is trusted. Whoever makes a decision
//! again still works out its rows, and takes a page from here only if it was
//! drawn on the same ones.
use super::{
    pages::{Part, ROOM},
    *,
};
use std::{
    collections::HashMap,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    sync::{
        Condvar, Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

/// More than this many at once would take too much memory.
const MOST: usize = 8;
/// As much as the first thread of a program has. Each takes what it needs.
const STACK: usize = 8 << 20;

/// How many decisions to look ahead, at first and at most.
const FIRST: usize = 4;
const FURTHEST: usize = 64;

/// How far somebody looked ahead.
pub(super) struct Sight {
    /// So many decisions from here have their pages.
    pub ready: usize,
    /// How many to look at the next time.
    pub far: usize,
}

impl Default for Sight {
    fn default() -> Self {
        Self {
            ready: 0,
            far: FIRST,
        }
    }
}

/// Do this with each of them, with several at once. The answers are in the same
/// order.
pub(super) fn side_by_side<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let mut all = vec![];
    let done = in_turn(items, work, |answer| {
        all.push(answer);
        Ok(())
    });
    debug_assert!(done.is_ok());
    all
}

/// What came out, until each has its turn.
struct Desk<R, F> {
    early: BTreeMap<usize, R>,
    /// Whose turn it is.
    turn: usize,
    take: F,
    ended: Result<()>,
}

/// The same, where `take` gets each answer in its turn. With the first one that
/// it doesn't want, all of it ends.
pub(super) fn in_turn<T: Sync, R: Send>(
    items: &[T],
    work: impl Fn(&T) -> R + Sync,
    mut take: impl FnMut(R) -> Result<()> + Send,
) -> Result<()> {
    let hands = hands().min(items.len());
    if hands < 2 {
        return items.iter().try_for_each(|item| take(work(item)));
    }
    let next = AtomicUsize::new(0);
    let desk = Mutex::new(Desk {
        early: BTreeMap::new(),
        turn: 0,
        take,
        ended: Ok(()),
    });
    let moved = Condvar::new();
    let open = || desk.lock().unwrap_or_else(PoisonError::into_inner);
    let run = || {
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let Some(item) = items.get(at) else { break };
            // Answers that wait take memory, so nobody gets too far ahead.
            let far = |desk: &mut Desk<R, _>| desk.ended.is_ok() && at > desk.turn + hands * 2;
            let desk = moved.wait_while(open(), far);
            if desk.unwrap_or_else(PoisonError::into_inner).ended.is_err() {
                break;
            }
            let answer = catch_unwind(AssertUnwindSafe(|| work(item)));
            let mut desk = open();
            match answer {
                Ok(answer) => desk.early.insert(at, answer),
                Err(panic) => {
                    // Nobody has to wait for this one.
                    desk.ended = Err(anyhow::anyhow!("This stopped in the middle."));
                    moved.notify_all();
                    drop(desk);
                    resume_unwind(panic)
                }
            };
            while desk.ended.is_ok()
                && let turn = desk.turn
                && let Some(answer) = desk.early.remove(&turn)
            {
                desk.turn += 1;
                desk.ended = (desk.take)(answer);
            }
            moved.notify_all();
        }
    };
    thread::scope(|scope| {
        for _ in 1..hands {
            let hand = thread::Builder::new().stack_size(STACK);
            // With no other thread to be had, this one does all of it.
            let _ = hand.spawn_scoped(scope, run);
        }
        run();
    });
    desk.into_inner()
        .unwrap_or_else(PoisonError::into_inner)
        .ended
}

/// How much to do at once.
pub(super) fn hands() -> usize {
    thread::available_parallelism().map_or(1, |cores| cores.get().min(MOST))
}

/// A page that somebody will ask for.
pub(super) struct Wanted {
    pub state: State,
    pub role: Role,
    pub part: Part,
    /// An earlier one in the list that can turn out to be the same.
    pub like: Option<usize>,
}

/// What an approval goes back to.
pub(super) struct Drafted {
    id: usize,
    role: Role,
    decision: Decision,
    clock: Option<Clock>,
    /// Who wrote it.
    by: String,
}

impl Drafted {
    pub fn of(pending: &Proposal) -> Self {
        Self {
            id: pending.id,
            role: pending.author.role,
            decision: pending.decision(),
            clock: pending.entry.clock.clone(),
            by: pending.author.id.clone(),
        }
    }
}

/// Where a session stood, for as far as that is known already.
pub(super) trait Course {
    /// The rows of a room at one of its steps.
    fn rows(&self, room: &str, at: usize) -> Option<State>;
    /// A draft that waits at a step, or did at the last one that is known.
    fn draft(&self, room: &str, at: usize, id: usize) -> Option<Drafted>;
    /// The pages to open once somebody `here` made a decision.
    fn after(&self, here: Role) -> Vec<(Role, Part)>;
    /// Whether a decision has to keep within the limits for new ones.
    fn limited(&self) -> bool;
}

impl Course for Journal {
    fn rows(&self, room: &str, at: usize) -> Option<State> {
        let room = self.holding(room, at).ok()?;
        Some(room.snapshot(at).ok()?.state.clone())
    }

    fn draft(&self, room: &str, at: usize, id: usize) -> Option<Drafted> {
        let room = self.room(room).ok()?;
        let waiting = &room.snapshot(at.min(room.revision())).ok()?.pending;
        let found = waiting.iter().find(|draft| draft.id == id)?;
        Some(Drafted::of(found))
    }

    fn after(&self, here: Role) -> Vec<(Role, Part)> {
        let part = |role| match role == here {
            true => Part::Choices,
            false => Part::Nothing,
        };
        EVERYONE.map(|role| (role, part(role))).into()
    }

    fn limited(&self) -> bool {
        false
    }
}

/// Goes through the next decisions without a look at any page.
struct Scout<'a, C> {
    app: &'a App,
    course: &'a C,
    /// Rooms at the steps that come next.
    steps: HashMap<(&'a str, usize), State>,
    drafts: HashMap<(&'a str, usize), Drafted>,
    pages: Vec<Wanted>,
    /// The latest of those for a room, a role and whoever looks.
    latest: HashMap<(&'a str, &'static str, Option<Me>), usize>,
}

impl<'a, C: Course> Scout<'a, C> {
    fn rows(&self, room: &'a str, at: usize) -> Option<State> {
        let made = self.steps.get(&(room, at)).cloned();
        made.or_else(|| self.course.rows(room, at))
    }

    fn want(&mut self, room: &'a str, state: &State, role: Role, part: Part, like: Option<usize>) {
        let who = (room, role.channel(), state.me.clone());
        self.latest.insert(who, self.pages.len());
        self.pages.push(Wanted {
            state: state.clone(),
            role,
            part,
            like,
        });
    }

    /// The page that somebody decided on. Often it is the one after the last
    /// decision, unless another day began.
    fn before(&mut self, room: &'a str, state: &State, role: Role) {
        let who = (room, role.channel(), state.me.clone());
        let like = self.latest.get(&who).copied();
        self.want(room, state, role, Part::Choices, like);
    }

    /// The pages of a step that nobody was on before.
    fn after(&mut self, room: &'a str, state: &State, here: Role) {
        let mut agent = None;
        let others = self.app.seen_by(state, SOMEBODY);
        for (role, part) in self.course.after(here) {
            let state = if role == here { state } else { &others };
            // Most pages are the same for an agent and an observer.
            let like = agent.filter(|_| role == Role::Observer);
            self.want(room, state, role, part, like);
            if role == Role::Agent {
                agent = Some(self.pages.len() - 1);
            }
        }
    }

    fn make(&self, state: &State, version: usize, from: &str, what: &Decision) -> Option<State> {
        let call = Call {
            channel: from.into(),
            action: what.action.clone(),
            args: what.args.clone(),
        };
        let made = self.app.simulate(state, version as i64, call).ok()?;
        Some(made.state)
    }

    /// Nothing if it can't be known where this leads.
    fn go(&mut self, event: &'a Event) -> Option<()> {
        let (input, role) = (&event.request, event.actor.role);
        let (room, at) = (input.room.as_str(), input.at);
        let then = |state: &State, clock: &Option<Clock>, who: &str| {
            let state = match clock {
                Some(_) => state.at(clock.clone()),
                None => state.clone(),
            };
            self.app.seen_by(&state, who).into_owned()
        };
        let mut base = then(&self.rows(room, at)?, &event.clock, &event.actor.id);
        base.limited = self.course.limited();
        let made = match &input.action {
            Operation::Choose { .. } => {
                let decision = event.decision.as_ref()?;
                self.before(room, &base, role);
                if self.app.drafts(&event.actor, &decision.action)? {
                    let draft = Drafted {
                        id: at + 1,
                        role,
                        decision: decision.clone(),
                        clock: event.clock.clone(),
                        by: event.actor.id.clone(),
                    };
                    self.drafts.insert((room, at + 1), draft);
                    None
                } else {
                    self.make(&base, at + 2, role.channel(), decision)
                }
            }
            // It takes no page.
            Operation::Call { through, .. } => {
                self.make(&base, at + 2, through.channel(), &*event.decided()?)
            }
            Operation::Approve { proposal } => {
                let draft = self.drafts.remove(&(room, *proposal));
                let draft = draft.or_else(|| self.course.draft(room, at, *proposal))?;
                let base = then(&base, &draft.clock, &draft.by);
                self.before(room, &base, draft.role);
                self.make(&base, draft.id + 1, draft.role.channel(), &draft.decision)
            }
            Operation::Undo { to } => Some(self.rows(room, *to)?.again(&base)),
            Operation::Reject { .. } => None,
            Operation::Fork { .. } => return None,
        };
        let next = match made {
            Some(mut next) => {
                next.clock.clone_from(&base.clock);
                next.me.clone_from(&base.me);
                self.after(room, &next, role);
                next
            }
            // A draft, or something that is refused.
            None => base,
        };
        self.steps.insert((room, at + 1), next);
        Some(())
    }
}

impl App {
    /// The same program for another thread, which takes notes of its own.
    pub(super) fn beside(&self) -> Self {
        Self {
            program: self.program.clone(),
            grants: self.grants.clone(),
            seed: self.seed.clone(),
            fingerprint: self.fingerprint.clone(),
            trace: self.trace.as_ref().map(Trace::another),
            moment: self.moment.clone(),
            pages: self.pages.clone(),
            effort: Default::default(),
            signed: self.signed.clone(),
        }
    }

    /// Add what that one noted.
    pub(super) fn heed(&self, other: &Self) {
        if let (Some(all), Some(trace)) = (&self.trace, &other.trace) {
            all.add(trace);
        }
    }

    /// Get the pages ready that these decisions need.
    pub(super) fn ahead<'a>(
        &'a self,
        course: &'a impl Course,
        events: impl Iterator<Item = &'a Event>,
        sight: &mut Sight,
    ) {
        let mut scout = Scout {
            app: self,
            course,
            steps: HashMap::new(),
            drafts: HashMap::new(),
            pages: vec![],
            latest: HashMap::new(),
        };
        let mut seen = 0;
        for event in events {
            seen += 1;
            if scout.go(event).is_none() {
                break;
            }
        }
        sight.ready = seen;
        // Most of the time somebody only waits for one decision.
        if seen > 1 {
            let longest = self.draw_ahead(&scout.pages).max(1);
            sight.far = (seen * 2).min(ROOM / longest).clamp(FIRST, FURTHEST);
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub const ORDERS: &str = r#"app Orders

table orders { id: Int, name: Text, due: Date, open: Bool }

pub(web, agent) spark add(name: Text):
    needs orders.write
    require len(name) < 5 else "Too long."
    orders.insert(name: name, due: today() + 1, open: true)

pub(web, agent) draft close(id: Int):
    needs orders.write
    orders.update(id, open: false)

pub(web) spark drop(id: Int):
    needs orders.write
    orders.delete(id)

page "Orders":
    needs orders.read
    form "Add" -> add:
        field name "Name"
    for order in orders where order.open:
        text order.name
        if order.due < today():
            text "late"
        button "Close {order.id}" -> close(order.id)
        button "Drop {order.id}" -> drop(order.id)
    metric "Open" orders.count()
"#;

    pub fn app(source: &str) -> App {
        let program = crate::language::compile(source).unwrap();
        let (grants, seed) = (program.grants(), program.seed("{}").unwrap());
        App::new(program, seed, grants).unwrap()
    }

    /// Two people and an agent who do whatever there is to do.
    pub fn busy(app: &App, seed: u64, steps: usize) -> Journal {
        let mut dice = seed;
        let mut roll = |sides: usize| {
            dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(9);
            (dice >> 33) as usize % sides
        };
        let people = [
            ("Ada", Role::Reviewer),
            ("Bo", Role::Reviewer),
            ("bot", Role::Agent),
        ];
        let people = people.map(|(id, role)| Actor {
            id: id.into(),
            role,
        });
        let mut journal = Journal::new(app);
        for step in 0..steps * 3 {
            if journal.len() == steps {
                break;
            }
            let rooms: Vec<_> = journal.rooms.keys().cloned().collect();
            let room = &rooms[roll(rooms.len())];
            let head = journal.rooms[room].revision();
            let waiting = &journal.rooms[room].snapshot(head).unwrap().pending;
            let draft = waiting.first().map_or(1, |draft| draft.id);
            let pick = 1 + roll(5);
            let name = ["tea", "salt", "a cake"][roll(3)];
            let fields = match pick {
                1 => json!({"name":name}),
                _ => json!({}),
            };
            let person = &people[roll(3)];
            let way = &journal.rooms[room].snapshot(head).unwrap().way;
            let (back, forth) = (way.back(person), way.forth(person));
            let to = [back, forth][roll(2)].or(back).map_or(0, |(to, _)| to);
            let (at, action) = match roll(12) {
                0 | 11 => (head, json!({"kind":"undo","to":to})),
                1 | 2 => (head, json!({"kind":"approve","proposal":draft})),
                3 => (
                    head,
                    json!({"kind":"reject","proposal":draft,"reason":"No."}),
                ),
                4 if rooms.len() < 2 => {
                    let name = format!("copy-{step}");
                    (roll(head + 1), json!({"kind":"fork","name":name}))
                }
                _ => (head, json!({"kind":"choose","choice":pick,"fields":fields})),
            };
            let change = json!({"op":"change","room":room,"at":at,"id":format!("id-{step}"),
                "action":action});
            let (day, minute) = (1 + step / 20, step % 60);
            let clock = Clock {
                now: format!("2026-03-{:02}T09:{minute:02}:00", 1 + day % 28),
                seed: 0,
            };
            let change = serde_json::from_value(change).unwrap();
            let _ = journal
                .at(Some(clock))
                .dispatch(app, person, change, |_| Ok(()));
        }
        journal
    }

    #[test]
    fn looking_ahead_draws_the_pages_that_somebody_asks_for() {
        let app = app(ORDERS);
        let mut kinds = Names::new();
        for seed in 0..6 {
            let done = busy(&app, seed, 120);
            let drawn = || app.pages.drawn.swap(0, Ordering::Relaxed);
            drawn();
            let known = done.verify(&app).unwrap();
            let one_by_one = drawn();
            let mut journal = Journal::new(&app);
            let (mut sight, mut furthest) = (Sight::default(), 0);
            let mut events = &done.events[..];
            let (mut early, mut late) = (0, 0);
            while let Some((event, rest)) = events.split_first() {
                if sight.ready == 0 {
                    let far = sight.far.min(events.len());
                    app.ahead(&journal, events[..far].iter(), &mut sight);
                    furthest = furthest.max(sight.ready);
                    early += drawn();
                }
                journal.restore(&app, event).unwrap();
                late += drawn();
                sight.ready -= 1;
                kinds.extend(
                    journal.rooms[event.request.target()]
                        .frames
                        .last()
                        .map(|frame| {
                            let stamp = frame.stamp.as_ref().unwrap();
                            stamp.kind.clone().into_owned()
                        }),
                );
                events = rest;
            }
            assert_eq!(journal.report(&app), known);
            // Almost nothing is left to draw when its turn comes, and it is
            // not much more work than one after the other.
            let counts = format!("{early} and {late}, or {one_by_one}");
            assert!(late * 10 < one_by_one, "{counts}");
            assert!((early + late) * 4 < one_by_one * 5, "{counts}");
            assert!(furthest > 8, "{furthest}");
        }
        let all = [
            "applied", "approved", "forked", "proposed", "redone", "rejected", "undone",
        ];
        assert!(all.iter().all(|kind| kinds.contains(*kind)), "{kinds:?}");
    }

    #[test]
    fn the_answers_come_in_the_order_of_the_questions() {
        let all: Vec<u64> = (0..500).collect();
        let slow = |n: &u64| {
            thread::sleep(std::time::Duration::from_micros(n * 7 % 50));
            n * 2
        };
        let twice: Vec<_> = all.iter().map(|n| n * 2).collect();
        assert_eq!(side_by_side(&all, slow), twice);
        assert!(side_by_side(&[] as &[u8], |_| 0).is_empty());
        // The first mistake ends it, and nobody hears of a later one.
        let mut taken = vec![];
        let ended = in_turn(&all, slow, |n| {
            ensure!(n < 400, "{n} is too much");
            taken.push(n);
            Ok(())
        });
        assert_eq!(ended.unwrap_err().to_string(), "400 is too much");
        assert_eq!(taken, twice[..200]);
        let fails = || in_turn(&all, |n| assert!(*n != 77, "no 77"), |()| Ok(()));
        assert!(catch_unwind(fails).is_err());
    }
}
