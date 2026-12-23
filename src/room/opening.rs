//! Whether the page opens for somebody who starts, and the line where it
//! stops if it doesn't.
use super::{weigh::grouped, *};
use crate::{
    language::{Location, Step},
    runtime::{Files, Halt},
};

/// The tables that these statements delete rows from.
fn deletes(steps: &[Step], found: &mut Names) {
    for step in steps {
        if let Step::Delete(table, _) = step {
            found.insert(table.clone());
        }
        for (_, body) in rules::nested(step) {
            deletes(body, found);
        }
    }
}

/// How many steps all the pages together may take while this presses deletes.
const STEPS: usize = 2_000_000;

impl App {
    /// The statement a page stopped at.
    pub(super) fn stopped(&self, error: &anyhow::Error) -> Option<Location> {
        let stops = self
            .program
            .stops(&error.downcast_ref::<Halt>()?.steps)
            .ok()?;
        let at = stops.first()?.1.checked_sub(1)?;
        let code = self.program.source.lines().nth(at)?;
        let column = code.len() - code.trim_start().len() + 1;
        Some(self.program.place(at, column))
    }

    /// The error of a page with the place where it stopped. If it takes too
    /// much, it also says what takes so much.
    pub(super) fn explained(
        &self,
        error: anyhow::Error,
        what: String,
        rows: &State,
    ) -> anyhow::Error {
        let place = self.stopped(&error);
        let mut error = error.context(what);
        if let Ok(page) = self.weigh(rows)
            && page["bytes"].is_null()
        {
            let (steps, limit) = (grouped(&page["steps"]), grouped(&page["limit"]));
            let parts = weigh::told(&page).join("\n");
            error = anyhow::anyhow!(
                "{error:#}. It takes at least {steps} steps, and {limit} is the limit:\n{parts}"
            );
        }
        match place {
            Some(place) => error.context(place),
            None => error,
        }
    }

    /// Whether the page still opens once somebody has deleted whatever the app
    /// lets them delete. Whoever presses the last delete only gets an error
    /// otherwise. This returns a warning if nobody may ever get that far.
    pub fn opens_empty(&self) -> Result<Option<String>> {
        let actions = self.program.actions.values().map(|action| &action.body);
        let functions = self.program.functions.values().map(|each| &each.body);
        let mut gone = Names::new();
        for body in actions.chain(functions) {
            deletes(body, &mut gone);
        }
        let mut none = self.program.seed("{}")?;
        none.limited = self.seed.limited;
        let mut left = self.seed.clone();
        for table in &gone {
            let empty = none[table].clone();
            left.insert(table.clone(), empty);
        }
        let when = "without the rows that the app can delete";
        // A row that stays can belong to one that the app never lets go. So it
        // has to fail without any rows, too.
        let opens = self
            .welcomes(&left, when)
            .or_else(|error| self.welcomes(&none, when).map_err(|_| error));
        let Err(error) = opens else { return Ok(None) };
        let warning = format!("{error:#}. `frag hunt` looks for a way to get there.");
        let clock = self.program.uses_clock.then(Clock::fixed);
        let mut kept = false;
        for rows in self.everybody(self.seed.at(clock)) {
            kept |= self.keeps_some(&gone, rows)?;
        }
        Ok((!kept).then_some(warning))
    }

    /// The same rows for somebody the app can't know, and for some that they
    /// name.
    fn everybody(&self, rows: State) -> Vec<State> {
        let first = rows.by(self.who(SOMEBODY));
        let mut all = self.others(&first);
        all.insert(0, first);
        all
    }

    /// Press whatever deletes rows, one after another, until nothing does.
    /// Whether a rule of the app stopped it. This fails if the page did.
    fn keeps_some(&self, gone: &Names, mut state: State) -> Result<bool> {
        let size = |state: &State| gone.iter().map(|table| state[table].size()).sum::<usize>();
        let page = self.weigh(&state)?;
        let steps = page["steps"].as_u64().unwrap_or_default() as usize;
        let mut tries = STEPS / steps.max(20_000);
        'page: loop {
            let view = self.screen(&state, Role::Reviewer, false)?;
            let mut kept = false;
            for (index, choice) in view.choices.iter().enumerate() {
                let action = &choice.decision.action;
                if !self.clears(action) {
                    continue;
                }
                if tries == 0 {
                    return Ok(false);
                }
                tries -= 1;
                let pick = Pick::Number(index + 1);
                let Ok((_, decision)) = self.choose(&view, &pick, &Row::new()) else {
                    continue;
                };
                let call = Call {
                    channel: Role::Reviewer.channel().into(),
                    action: decision.action,
                    args: decision.args,
                };
                match self.simulate(&state, tries as i64 + 1, call) {
                    Ok(next) if next.wait.is_none() && size(&next.state) < size(&state) => {
                        let label = &choice.label;
                        let when = format!(
                            "once somebody has deleted all the rows they can, the last with {label:?}"
                        );
                        self.welcomes(&next.state, &when)?;
                        state = next.state;
                        continue 'page;
                    }
                    Ok(_) => {}
                    Err(error) => kept |= Halt::of(error).is_some_and(|halt| halt.rule),
                }
            }
            return Ok(kept);
        }
    }

    /// Whether this action can delete a row, itself or through a function.
    fn clears(&self, action: &str) -> bool {
        let (mut gone, mut calls) = (Names::new(), Names::new());
        let mut bodies = vec![&self.program.actions[action].body];
        while let Some(body) = bodies.pop() {
            deletes(body, &mut gone);
            let mut next = Names::new();
            rules::calls(&json!(body), &mut next);
            for name in next.difference(&calls) {
                bodies.push(&self.program.functions[name].body);
            }
            calls.extend(next);
        }
        !gone.is_empty()
    }

    /// What it takes to open the page at this moment, on the starting rows or
    /// on others. If it isn't the same for everybody, this is the largest one
    /// it finds, and says whose.
    pub fn page_size(&self, rows: Option<&str>, now: Option<Clock>) -> Result<Value> {
        let mut state = match rows {
            Some(rows) => self.program.seed(rows)?,
            None => self.seed.clone(),
        };
        state.limited = self.seed.limited;
        let which = match rows {
            Some(_) => "these rows",
            None => "the seed today",
        };
        let mut largest = Value::Null;
        for state in self.everybody(state.at(now)) {
            let page = self.size_with(&state, which)?;
            if page["steps"].as_u64() > largest["steps"].as_u64() {
                largest = page;
            }
        }
        Ok(largest)
    }

    fn size_with(&self, state: &State, which: &str) -> Result<Value> {
        let fails = |error, what: &str| {
            let what = format!("{what} fails with {which}");
            self.explained(error, what, state)
        };
        self.try_page(state, Role::Reviewer)
            .map_err(|error| fails(error, "The page"))?;
        let mut page = self.weigh(state)?;
        let files = self.files(state, Role::Reviewer, Files::All);
        let files = files.map_err(|error| fails(error, "A file on the page"))?;
        if let Some(who) = state.me.as_deref().filter(|who| *who != SOMEBODY) {
            page["seen_by"] = json!(who);
        }
        let limit = &page["limit"];
        let made = files.files.iter().filter_map(|file| {
            let bytes = file.text.as_ref()?.len();
            Some(json!({"file":file.name,"steps":file.steps,"limit":limit,"bytes":bytes}))
        });
        let made: Vec<_> = made.collect();
        if !made.is_empty() {
            page["files"] = json!(made);
        }
        Ok(page)
    }
}
