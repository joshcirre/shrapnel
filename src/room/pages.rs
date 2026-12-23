//! Pages that somebody drew a moment ago. One decision needs the same ones
//! again and again. Who presses a button has the page with it in front of them,
//! the page after it has to open for everybody, and then they look at it.
#[cfg(feature = "native")]
use super::ahead::{Wanted, side_by_side};
use super::*;
use crate::runtime::Drawing;
#[cfg(any(feature = "native", test))]
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::{
    collections::VecDeque,
    sync::{Mutex, MutexGuard, PoisonError},
};

/// How many stay. That is the page before a decision, and one after it for
/// everybody.
const KEEP: usize = 4;
/// How many buttons and forms there are on all of them together, if more than
/// that stay for several threads.
#[cfg(feature = "native")]
pub(super) const ROOM: usize = 200_000;

/// How much of a page there is, or how much somebody asks for.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub(super) enum Part {
    /// Only that it opens.
    Nothing,
    /// All but the elements to look at.
    Choices,
    Everything,
}

struct Sheet {
    /// The rows it shows, when that was, and whether it had to keep within the
    /// limits of a new decision.
    state: State,
    part: Part,
    page: Arc<Projection>,
    /// What a rehearsal notes about the statements that drew it.
    trace: Option<Trace>,
}

#[derive(Default)]
pub(super) struct Pages {
    /// The one that somebody asked for last is at the end.
    sheets: Mutex<VecDeque<Sheet>>,
    /// How many more stay for several threads that use them at once.
    #[cfg(feature = "native")]
    extra: AtomicUsize,
    /// Those that nobody asked for yet, in the order that somebody will.
    #[cfg(feature = "native")]
    ahead: Mutex<VecDeque<Sheet>>,
    #[cfg(test)]
    pub drawn: AtomicUsize,
}

impl Sheet {
    /// Whether to draw this page now would come to the same one.
    fn serves(&self, state: &State, role: Role, part: Part, trace: Option<&Trace>) -> bool {
        let page = &self.page;
        let same = |part: fn(&Clock) -> String| {
            self.state.clock.as_ref().map(part) == state.clock.as_ref().map(part)
        };
        self.part >= part
            && page.is_for(role.channel())
            && (self.state.limited || !state.limited)
            && (!page.daily || same(|clock| clock.day().to_owned()))
            && (!page.ticking || same(|clock| clock.minute().now))
            && (!page.personal || self.state.me == state.me)
            && trace.is_none_or(|trace| self.trace.as_ref().is_some_and(|own| own.notes(trace)))
            // Only the elements say which of them are new.
            && (self.part < Part::Everything || self.state.added == state.added)
            && self.state.same_rows(state)
    }
}

fn open(sheets: &Mutex<VecDeque<Sheet>>) -> MutexGuard<'_, VecDeque<Sheet>> {
    sheets.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Pages {
    fn find(
        &self,
        state: &State,
        role: Role,
        part: Part,
        trace: Option<&Trace>,
    ) -> Option<Arc<Projection>> {
        let serves = |sheet: &Sheet| sheet.serves(state, role, part, trace);
        let mut sheets = open(&self.sheets);
        let found = sheets.iter().rposition(serves);
        let found = found.and_then(|at| sheets.remove(at));
        #[cfg(feature = "native")]
        let found = found.or_else(|| {
            let mut ahead = open(&self.ahead);
            let at = ahead.iter().position(serves);
            at.and_then(|at| ahead.remove(at))
        });
        let sheet = found?;
        let page = sheet.page.clone();
        if let (Some(trace), Some(own)) = (trace, &sheet.trace) {
            trace.add(own);
        }
        self.put(&mut sheets, sheet);
        Some(page)
    }

    fn put(&self, sheets: &mut VecDeque<Sheet>, sheet: Sheet) {
        sheets.push_back(sheet);
        while sheets.len() > KEEP && !self.fit(sheets) {
            sheets.pop_front();
        }
    }

    /// Whether more than the usual few may stay.
    #[cfg(feature = "native")]
    fn fit(&self, sheets: &VecDeque<Sheet>) -> bool {
        let choices = sheets.iter().map(|sheet| sheet.page.choices.len());
        sheets.len() <= KEEP + self.extra.load(Relaxed) && choices.sum::<usize>() <= ROOM
    }

    #[cfg(not(feature = "native"))]
    fn fit(&self, _: &VecDeque<Sheet>) -> bool {
        false
    }

    /// So many threads are about to go from one decision to the next. Each has
    /// two pages at a time.
    #[cfg(feature = "native")]
    pub fn share(&self, threads: usize) {
        self.extra.store(threads * 2, Relaxed);
    }
}

impl App {
    /// What somebody can do and read on these rows. It only has `elements` if
    /// they are asked for with `paint`.
    pub(super) fn screen(&self, state: &State, role: Role, paint: bool) -> Result<Arc<Projection>> {
        let part = if paint {
            Part::Everything
        } else {
            Part::Choices
        };
        self.page(state, role, part)
    }

    /// Whether the page opens. Nobody reads it, so nothing of it stays.
    pub(super) fn try_page(&self, state: &State, role: Role) -> Result<()> {
        self.page(state, role, Part::Nothing).map(|_| ())
    }

    /// The page for somebody to look at, and its elements, which are theirs.
    pub(super) fn shown(&self, state: &State, role: Role) -> Result<(Arc<Projection>, Vec<Value>)> {
        let page = self.screen(state, role, true)?;
        let mut sheets = open(&self.pages.sheets);
        let Some(sheet) = (sheets.iter_mut()).find(|sheet| Arc::ptr_eq(&sheet.page, &page)) else {
            return Ok((page.clone(), page.elements.clone()));
        };
        drop(page);
        let elements = match Arc::get_mut(&mut sheet.page) {
            Some(own) => {
                sheet.part = Part::Choices;
                std::mem::take(&mut own.elements)
            }
            None => sheet.page.elements.clone(),
        };
        Ok((sheet.page.clone(), elements))
    }

    fn page(&self, state: &State, role: Role, part: Part) -> Result<Arc<Projection>> {
        let state = self.dated(state);
        let trace = self.trace.as_ref();
        if let Some(page) = self.pages.find(&state, role, part, trace) {
            return Ok(page);
        }
        let sheet = self.draw(state.into_owned(), role, part)?;
        let page = sheet.page.clone();
        let pages = &self.pages;
        pages.put(&mut open(&pages.sheets), sheet);
        Ok(page)
    }

    fn draw(&self, state: State, role: Role, part: Part) -> Result<Sheet> {
        let trace = self.trace.as_ref();
        #[cfg(test)]
        self.pages.drawn.fetch_add(1, Relaxed);
        let own = trace.map(Trace::another);
        let channel = role.channel();
        let drawing = Drawing {
            paint: part == Part::Everything,
            trace: own.as_ref(),
            ..Drawing::default()
        };
        let drawn = self
            .program
            .project_target(&state, &self.grants, channel, drawing);
        if let (Some(trace), Some(own)) = (trace, &own) {
            trace.add(own);
        }
        let mut page = drawn?;
        if part == Part::Nothing {
            page.forget();
        }
        Ok(Sheet {
            state,
            part,
            page: Arc::new(page),
            trace: own,
        })
    }

    /// Draw these side by side, and say how many choices the longest has.
    #[cfg(feature = "native")]
    pub(super) fn draw_ahead(&self, pages: &[Wanted]) -> usize {
        // What nobody asked for by now was on rows that never came.
        open(&self.pages.ahead).clear();
        let serves = |sheet: &Sheet, at: usize| {
            let page = &pages[at];
            sheet.serves(&page.state, page.role, page.part, None)
        };
        // Some are still there from the last time.
        let kept = open(&self.pages.sheets);
        let fresh = (0..pages.len()).filter(|at| !kept.iter().any(|sheet| serves(sheet, *at)));
        let (first, then): (Vec<_>, Vec<_>) = fresh.partition(|at| pages[*at].like.is_none());
        drop(kept);
        let mut drawn: Vec<Option<Sheet>> = pages.iter().map(|_| None).collect();
        let draw = |at: &usize| {
            let page = &pages[*at];
            self.draw(page.state.clone(), page.role, page.part).ok()
        };
        for (at, sheet) in first.iter().zip(side_by_side(&first, draw)) {
            drawn[*at] = sheet;
        }
        let mut found: Vec<_> = (0..pages.len()).collect();
        let then = then.into_iter().filter(|at| {
            let like = pages[*at].like.map_or(*at, |like| found[like]);
            let same = drawn[like].as_ref().is_some_and(|it| serves(it, *at));
            if same {
                found[*at] = like;
            }
            !same
        });
        let then: Vec<_> = then.collect();
        for (at, sheet) in then.iter().zip(side_by_side(&then, draw)) {
            drawn[*at] = sheet;
        }
        let drawn: VecDeque<_> = drawn.into_iter().flatten().collect();
        let longest = drawn.iter().map(|sheet| sheet.page.choices.len()).max();
        *open(&self.pages.ahead) = drawn;
        longest.unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTES: &str = r#"app Notes

struct Count { n: Int }
table notes { id: Int, text: Text, due: Date }

fn late(due: Date, day: Date) -> Bool:
    return due < day

pub(web) spark add(text: Text, due: Date):
    needs notes.write
    notes.insert(text: text, due: due)

pub(web, agent) spark drop(id: Int):
    needs notes.write
    notes.delete(id)

page "Notes":
    needs notes.read
    form "Add" -> add:
        field text "Text"
        field due "Due"
    for note in notes:
        text note.text
    metric "Notes" notes.count()
PAGE"#;

    /// Parts to add to the page, with how many ways there are to see it.
    const PARTS: [(&str, usize); 6] = [
        ("", 2),
        (
            "    for note in notes where late(note.due, today()):\n        text \"late\"\n",
            2,
        ),
        ("    text \"{now()}\"\n", 2),
        (
            "    for note in notes:\n        button \"Drop {note.text}\" -> drop(note.id)\n",
            3,
        ),
        ("    audience agent:\n        text \"For you.\"\n", 3),
        ("    evidence Count { n: notes.count() }\n", 3),
    ];

    fn app(part: &str) -> App {
        let program = crate::language::compile(&NOTES.replace("PAGE", part)).unwrap();
        let (grants, seed) = (program.grants(), program.seed("{}").unwrap());
        App::new(program, seed, grants).unwrap()
    }

    fn noon(minute: usize) -> Option<Clock> {
        let (day, hour) = (1 + minute / 1440, minute / 60 % 24);
        Some(Clock {
            now: format!("2026-03-{day:02}T{hour:02}:{:02}:07", minute % 60),
            seed: minute as u64,
        })
    }

    #[test]
    fn a_page_that_is_still_there_is_the_one_to_draw_now() {
        let mut dice = 7_u64;
        let mut roll = |sides: usize| {
            dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(9);
            (dice >> 33) as usize % sides
        };
        for (part, _) in PARTS {
            let mut app = app(part);
            let all = || Trace::all(Names::from(["late".into()]));
            let (mut asked, mut states) = (0, vec![app.seed.clone()]);
            for step in 0..300 {
                let traced = step % 100 >= 50;
                if step % 25 == 0 {
                    app.trace = traced.then(all);
                }
                // Go on from any state there was, and some steps lead to the
                // same rows as others.
                let mut state = states[states.len() - 1 - roll(states.len().min(3))].clone();
                state.limited = roll(2) == 0;
                state.clock = noon([0, 1, 1439, 1440, 1441, 2880][roll(6)]);
                let channel = Role::Reviewer.channel().into();
                let text = ["a", "b"][roll(2)];
                let (action, args) = match roll(3) {
                    0 => ("drop", json!({"id":1 + roll(4)})),
                    _ => ("add", json!({"text":text,"due":"2026-03-02"})),
                };
                let call = Call {
                    channel,
                    action: action.into(),
                    args: serde_json::from_value(args).unwrap(),
                };
                if let Ok(next) = app.simulate(&state, states.len() as i64 + 1, call) {
                    states.push(next.state);
                }
                for _ in 0..3 {
                    let role = [Role::Reviewer, Role::Agent, Role::Observer][roll(3)];
                    let (paint, trace) = (roll(2) == 0, traced.then(all));
                    let grants = &app.grants;
                    let drawing = Drawing {
                        paint,
                        trace: trace.as_ref(),
                        ..Drawing::default()
                    };
                    let fresh =
                        (app.program).project_target(&state, grants, role.channel(), drawing);
                    let fresh = fresh.unwrap();
                    let before = app.trace.as_ref().map(Trace::counts);
                    let was = app.trace.replace(all()).filter(|_| traced);
                    if !traced {
                        app.trace = None;
                    }
                    match roll(3) {
                        0 => app.try_page(&state, role).unwrap(),
                        1 if paint => {
                            let (page, elements) = app.shown(&state, role).unwrap();
                            assert_eq!(elements, fresh.elements);
                            assert_eq!(page.choices, fresh.choices);
                            assert_eq!(page.facts, fresh.facts);
                        }
                        _ => {
                            let page = app.screen(&state, role, paint).unwrap();
                            assert!(!paint || *page == fresh, "{part}");
                            assert_eq!(page.choices, fresh.choices);
                            assert_eq!(page.metrics, fresh.metrics);
                            assert_eq!(page.revisions, fresh.revisions);
                            assert_eq!((page.daily, page.ticking), (fresh.daily, fresh.ticking));
                        }
                    }
                    asked += 1;
                    // It notes the same, whether or not anybody drew it.
                    let noted = app.trace.as_ref().map(Trace::counts);
                    assert_eq!(noted, trace.as_ref().map(Trace::counts), "{part}");
                    if let (Some(was), Some(now)) = (was, app.trace.take()) {
                        was.add(&now);
                        app.trace = Some(was);
                        assert!(before.is_some());
                    }
                }
            }
            let drawn = app.pages.drawn.load(Relaxed);
            assert!(drawn * 10 < asked * 9, "{drawn} of {asked} for {part}");
            assert!(open(&app.pages.sheets).len() <= KEEP);
        }
    }

    #[test]
    fn one_press_draws_each_page_once() {
        for (part, ways) in PARTS {
            let app = app(part);
            let mut journal = Journal::new(&app);
            let person = Actor {
                id: "Ada".into(),
                role: Role::Reviewer,
            };
            let drawn = || app.pages.drawn.swap(0, Relaxed);
            let look = || json!({"op":"view","room":"main"});
            let mut send = |request: Value, minute| {
                let request = serde_json::from_value(request).unwrap();
                let journal = journal.at(noon(minute));
                let reply = journal.dispatch(&app, &person, request, |_| Ok(()));
                assert_eq!(reply.status, 200, "{part}: {}", reply.body);
                reply.body
            };
            let first = send(look(), 0);
            drawn();
            let press = json!({"op":"change","room":"main","at":0,"id":"1",
                "offer":first["choices"][0]["offer"],"action":{"kind":"choose","choice":1,
                "fields":{"text":"Milk","due":"2026-02-27"}}});
            send(press, 0);
            let after = send(look(), 0);
            assert!(after["elements"].to_string().contains("Milk"), "{after}");
            assert_eq!(drawn(), ways, "{part}");
            open(&app.pages.sheets).clear();
            journal.verify(&app).unwrap();
            // The page before it, and those after it.
            assert_eq!(drawn(), ways + 1, "{part}");
        }
    }
}
