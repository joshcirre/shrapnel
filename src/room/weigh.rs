//! Which parts of the page take the most steps.
use super::{
    rules::{calls, nested},
    *,
};
use crate::{
    language::{Display, Step},
    runtime::{Act, Again, BUDGET, Halt, Meter, Spent, TERMINAL, Trace, measured, room_on},
};
use std::{collections::BTreeSet, iter};

/// How many parts to name. What comes after them is small next to them.
const PARTS: usize = 8;

/// A statement that takes fewer steps each time only adds up because it runs
/// so often. Then the loop around it is the one to look at.
const HEAVY: usize = 200;

/// The statements that make up the page. Groups and conditions hold other parts,
/// and take steps of their own for what they ask.
fn parts<'a>(steps: &'a [Step], found: &mut Vec<&'a Step>) {
    for step in steps {
        found.push(step);
        let holds = match step {
            Step::If(..) => true,
            Step::Render(display) => matches!(
                display.as_ref(),
                Display::Audience(..) | Display::Group(..) | Display::Section(..)
            ),
            _ => false,
        };
        if holds {
            let bodies = nested(step);
            bodies.iter().for_each(|(_, body)| parts(body, found));
        }
    }
}

/// 12345 as 12,345.
pub(super) fn grouped(number: &Value) -> String {
    measured(number.as_i64().unwrap_or_default(), None, "")
}

/// A line of the program for a person.
fn at(place: &Value) -> String {
    let file = place["file"].as_str();
    let file = file.map_or(String::new(), |file| format!(" of {file}"));
    let code = place["code"].as_str().unwrap_or_default();
    format!(
        "line {}{file}, `{}`",
        place["line"],
        code.trim_end_matches(':')
    )
}

/// The line that most steps go to, or more than to any other.
pub fn heaviest(size: &Value) -> Option<String> {
    let first = size["parts"].as_array()?.first()?;
    let most = Some(&first["most"]).filter(|most| most.is_object());
    Some(at(most.unwrap_or(first)))
}

/// The parts for a person, a line for each.
pub fn told(page: &Value) -> Vec<String> {
    let line = |part: &Value| {
        let mut line = format!("  {:>9}  {}", grouped(&part["steps"]), at(part));
        if part["most"].is_object() {
            line += &format!(", most of it in {}", at(&part["most"]));
        }
        line
    };
    page["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .map(line)
        .collect()
}

/// What the actions of the drills take, as long as those run.
#[derive(Default)]
pub(super) struct Effort {
    drill: Option<String>,
    most: Option<Value>,
    /// What the last one takes that took too much.
    stopped: Option<Value>,
}

impl App {
    /// What it takes to open the page on these rows, and which parts of it
    /// take the most.
    pub(super) fn weigh(&self, rows: &State) -> Result<Value> {
        let mut found = vec![];
        if let Some(screen) = &self.program.screen {
            parts(&screen.body, &mut found);
        }
        let meter = Meter::new(&found);
        let (mut page, meter) = self.program.page_size(rows, &self.grants, "web", meter)?;
        let (steps, limit) = (number(&page, "steps"), number(&page, "limit"));
        // A page this small has nothing to look for.
        if steps < limit / 100 {
            return Ok(page);
        }
        page["parts"] = self.program.heavy(found, &meter, steps)?;
        Ok(page)
    }

    /// The actions that run from here on are part of this drill, or of none.
    pub(super) fn within_drill(&self, title: Option<&str>) {
        if let Ok(mut effort) = self.effort.lock() {
            effort.drill = title.map(str::to_owned);
            effort.stopped = None;
        }
    }

    /// Note what an action of a drill took, if none took more.
    pub(super) fn exerts(&self, state: &State, version: i64, done: &Execution) {
        let Ok(mut effort) = self.effort.lock() else {
            return;
        };
        let (steps, call) = (done.steps, &done.entry.call);
        // A call from a terminal has more room, so what counts is how much of it
        // is gone.
        let limit = room_on(&call.channel);
        let more = effort
            .most
            .as_ref()
            .is_none_or(|most| steps * number(most, "limit") > number(most, "steps") * limit);
        let Some(drill) = effort.drill.as_ref().filter(|_| more) else {
            return;
        };
        let mut size = json!({"action":call.action,"drill":drill,"steps":steps,"limit":limit});
        // What takes most of this is good to know before it takes too much.
        if steps > limit / 10 {
            let again = Again {
                state: state.clone(),
                channel: call.channel.clone(),
                far: call.channel == TERMINAL,
                act: Some(Act {
                    version,
                    call: call.clone(),
                    answers: vec![],
                }),
            };
            let weighed = self.program.weigh_again(&again, &self.grants, limit);
            size["parts"] = weighed.map_or(json!([]), |mut size| size["parts"].take());
        }
        effort.most = Some(size);
    }

    /// The action of the drills that takes the most steps, and which one that
    /// was in.
    pub fn heaviest(&self) -> Option<Value> {
        self.effort.lock().ok()?.most.clone()
    }

    /// The same program on other rows still knows what its drills took.
    pub(super) fn after_drills(self, other: &Self) -> Self {
        if let (Ok(mut effort), Some(most)) = (self.effort.lock(), other.heaviest()) {
            effort.most = Some(most);
        }
        self
    }

    /// How far a decision that takes too much is from the limit.
    pub(super) fn too_far(&self) -> Option<String> {
        let effort = self.effort.lock().ok()?;
        let size = effort.stopped.as_ref()?;
        let (steps, limit) = (grouped(&size["steps"]), grouped(&size["limit"]));
        Some(format!(
            "It takes at least {steps} steps, and {limit} is the limit."
        ))
    }

    /// The error of a drill, with the line that takes so much if that is what is
    /// wrong. Nobody waits for a drill, so this can go on for a while. Whoever
    /// uses the app can't do anything with a line of it, and may not see it.
    pub(super) fn blamed(&self, mut error: anyhow::Error) -> anyhow::Error {
        let Ok(mut effort) = self.effort.lock() else {
            return error;
        };
        if effort.drill.is_none() {
            return error;
        }
        let again = Halt::inside(&mut error).and_then(|halt| halt.again.as_deref());
        let size = again.map(|again| {
            let most = again.room() + BUDGET * 9;
            self.program.weigh_again(again, &self.grants, most)
        });
        effort.stopped = size.and_then(Result::ok);
        self.program.blamed(error, &self.grants)
    }
}

impl Program {
    /// Do something again to see which of its lines take the most steps.
    fn weigh_again(&self, again: &Again, grants: &Names, most: usize) -> Result<Value> {
        let body = match &again.act {
            Some(act) => {
                let name = &act.call.action;
                let asked = self.functions.get(name).map(|it| &it.body);
                asked.or_else(|| Some(&self.actions.get(name)?.body))
            }
            None => self.screen.as_ref().map(|screen| &screen.body),
        };
        let mut found = vec![];
        parts(body.map_or(&[], Vec::as_slice), &mut found);
        let (steps, meter) = self.metered(again, grants, Meter::new(&found), most);
        let parts = self.heavy(found, &meter, steps)?;
        Ok(json!({"steps":steps,"limit":again.room(),"parts":parts}))
    }

    /// The error of an action or a page that takes too much, with the line that
    /// takes most of it. Any other error stays what it is.
    pub(crate) fn blamed(&self, mut error: anyhow::Error, grants: &Names) -> anyhow::Error {
        if let Some(halt) = Halt::inside(&mut error)
            && let Some(again) = halt.again.take()
            && let Ok(size) = self.weigh_again(&again, grants, again.room())
            && let Some(line) = heaviest(&size)
        {
            halt.blame(&line);
        }
        error
    }

    /// The parts that take the most steps, each with the line in it that does.
    fn heavy(&self, found: Vec<&Step>, meter: &Meter, steps: usize) -> Result<Value> {
        let mut heavy: Vec<_> = found
            .into_iter()
            .map(|part| (meter.spent(part, part).steps, part))
            .filter(|(spent, _)| *spent >= steps / 100)
            .collect();
        heavy.sort_by_key(|(spent, _)| std::cmp::Reverse(*spent));
        heavy.truncate(PARTS);
        // Only a customer's version has to say which of its two files it means.
        let files = &self.lines;
        let one = files.iter().all(|(file, _)| *file == files[0].0);
        let heavy = heavy.into_iter().map(|(spent, part)| {
            let most = self.most(part, meter);
            let places: Vec<_> = iter::once(part).chain(most).map(Trace::key).collect();
            let mut places = self.cited(&places)?.into_iter().map(|mut place| {
                if one && let Some(place) = place.as_object_mut() {
                    place.remove("file");
                }
                place
            });
            let mut item = places.next().unwrap_or_default();
            item["steps"] = json!(spent);
            if let Some(most) = places.next() {
                item["most"] = most;
            }
            Ok(item)
        });
        heavy.collect()
    }

    /// The statement inside of a part that more than half of its steps go to.
    fn most<'a>(&'a self, part: &'a Step, meter: &Meter) -> Option<&'a Step> {
        let spent = |step: &Step| meter.spent(part, step);
        let mut known = BTreeSet::new();
        let mut at = part;
        while let Some(next) = self.inside(at).into_iter().max_by_key(|it| spent(it).steps) {
            let Spent { runs, steps } = spent(next);
            let new = known.insert(Trace::key(next));
            if !new || steps * 2 <= spent(at).steps || steps < runs * HEAVY {
                break;
            }
            at = next;
        }
        (!std::ptr::eq(at, part)).then_some(at)
    }

    /// The statements in it, in its component and in the functions it calls.
    fn inside<'a>(&'a self, step: &'a Step) -> Vec<&'a Step> {
        let mut found: Vec<_> = nested(step)
            .into_iter()
            .flat_map(|(_, body)| body)
            .collect();
        if let Step::Render(display) = step
            && let Display::Use(name, _) = display.as_ref()
        {
            found.extend(&self.components[name].body);
        }
        let mut names = Names::new();
        calls(&json!(step), &mut names);
        for name in &names {
            found.extend(&self.functions[name].body);
        }
        found
    }
}

fn number(page: &Value, key: &str) -> usize {
    page[key].as_u64().unwrap_or_default() as usize
}
