//! Which parts of the page take the most steps.
use super::{
    rules::{calls, nested},
    *,
};
use crate::{
    language::{Display, Step},
    runtime::{Meter, Spent, Trace, measured},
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

/// The parts for a person, a line for each.
pub fn told(page: &Value) -> Vec<String> {
    let at = |place: &Value| {
        let file = place["file"].as_str();
        let file = file.map_or(String::new(), |file| format!(" of {file}"));
        let code = place["code"].as_str().unwrap_or_default();
        format!(
            "line {}{file}, `{}`",
            place["line"],
            code.trim_end_matches(':')
        )
    };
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
        let mut heavy: Vec<_> = found
            .into_iter()
            .map(|part| (meter.spent(part, part).steps, part))
            .filter(|(spent, _)| *spent >= steps / 100)
            .collect();
        heavy.sort_by_key(|(spent, _)| std::cmp::Reverse(*spent));
        heavy.truncate(PARTS);
        // Only a customer's version has to say which of its two files it means.
        let files = &self.program.lines;
        let one = files.iter().all(|(file, _)| *file == files[0].0);
        let heavy = heavy.into_iter().map(|(spent, part)| {
            let most = self.most(part, &meter);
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
        page["parts"] = heavy.collect::<Result<_>>()?;
        Ok(page)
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
            found.extend(&self.program.components[name].body);
        }
        let mut names = Names::new();
        calls(&json!(step), &mut names);
        for name in &names {
            found.extend(&self.program.functions[name].body);
        }
        found
    }
}

fn number(page: &Value, key: &str) -> usize {
    page[key].as_u64().unwrap_or_default() as usize
}
