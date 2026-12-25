//! Attempts that a rule turned away. The journal holds decisions that changed
//! something. These changed nothing, so they live beside it, outside the digest
//! chain. Each one can be checked by making the same attempt again. A missing
//! one cannot be detected.
use super::*;
#[cfg(feature = "native")]
use crate::runtime::TERMINAL;
use crate::runtime::{HEAVY, both_ends};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Refusal {
    /// The number of events decided before this attempt.
    pub after: usize,
    pub actor: Actor,
    pub request: Mutation,
    pub code: String,
    /// In short. Earlier versions kept a whole file that it quotes.
    #[serde(deserialize_with = "short")]
    pub reason: String,
    /// What they pressed, in the words they saw.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// When it was, for a program that asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<Clock>,
    /// What was filled in isn't here any more. It had a file, and others came
    /// after it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub emptied: bool,
    /// What stood with the button. The step it was on says so, if that is at
    /// hand, so nobody has to keep it. The outer `None` is for one that isn't.
    #[serde(skip)]
    pub detail: Option<Option<String>>,
}

fn short<'de, D: serde::Deserializer<'de>>(from: D) -> Result<String, D::Error> {
    String::deserialize(from).map(|reason| both_ends(&reason))
}

impl Refusal {
    /// The step it was made on, at the moment it was. What was too much then is
    /// never worked out in full now, only to say so again.
    pub(super) fn on<'a>(&self, app: &App, step: &'a Snapshot) -> Cow<'a, Snapshot> {
        let mut base = step.at(self.clock.as_ref(), app.who(&self.actor.id));
        if self.reason.ends_with(HEAVY) {
            base.to_mut().state.limited = true;
        }
        base
    }

    // The same person trying the same thing again adds nothing.
    fn repeats(&self, other: &Self) -> bool {
        self.actor == other.actor
            && self.reason == other.reason
            && (&self.request.room, self.request.at, &self.request.action)
                == (&other.request.room, other.request.at, &other.request.action)
    }
}

/// A rule, a mistake in the app or stale evidence, rather than a typo, a lost
/// race or a bad key.
fn ruling(error: &anyhow::Error) -> Option<&'static str> {
    match error.downcast_ref::<Problem>() {
        Some(problem) if problem.code == "stale_proposal" => Some(problem.code),
        Some(_) => None,
        None if error.is::<FieldError>() => None,
        None if fault(error) => Some(FAULT),
        None => Some(REFUSED),
    }
}

/// The app stopped by itself. No rule of its own said no.
pub(super) fn fault(error: &anyhow::Error) -> bool {
    let halt = error.downcast_ref::<crate::runtime::Halt>();
    halt.is_some_and(|halt| !halt.rule)
}
pub(super) const FAULT: &str = "app_fault";
const REFUSED: &str = "invalid_choice";
const TOO_MANY: &str = "Too many refused attempts.";
/// How many letters the attempts of a program that takes files keep together.
#[cfg(feature = "native")]
const FILLED: u64 = 20_000_000;

impl Journal {
    // Nothing is kept unless the same attempt fails the same way from the
    // checkpoint alone. That is also the check made when it is read back.
    fn confirm(&self, app: &App, refusal: &Refusal) -> Result<&'static str> {
        ensure!(
            matches!(
                refusal.request.action,
                Operation::Choose { .. } | Operation::Approve { .. } | Operation::Call { .. }
            ) && refusal.after <= self.len(),
            "Invalid refused attempt."
        );
        let (room, at) = (&refusal.request.room, refusal.request.at);
        let base = self.holding(room, at)?.snapshot(at)?;
        // A newer runtime can allow more, and look at the page of others.
        if crate::runtime::too_much(&refusal.reason)
            || refusal.reason.starts_with(people::ELSEWHERE)
        {
            return Ok(FAULT);
        }
        let app = self.app_at(app, base);
        let clock = app.when(refusal.clock.as_ref())?;
        ensure!(clock == refusal.clock, "Invalid refused attempt.");
        let was = if refusal.code == FAULT {
            FAULT
        } else {
            REFUSED
        };
        if refusal.emptied {
            return Ok(was);
        }
        let lifted = crate::runtime::lifted(&refusal.reason).then_some(was);
        let base = base.at(clock.as_ref(), app.who(&refusal.actor.id));
        let tried = app.transition(&refusal.actor, &refusal.request, &base);
        let Some(error) = tried.err() else {
            return lifted.context("A refused attempt is now accepted by the same program.");
        };
        let code = ruling(&error).unwrap_or_default();
        // Mistakes in the app had no code of their own before.
        let known = code == refusal.code || (code == FAULT && refusal.code == REFUSED);
        // And they said less about two buttons that are the same.
        let halt = error.downcast_ref::<crate::runtime::Halt>();
        let says = |reason: &str| both_ends(reason) == refusal.reason;
        let before = halt.is_some_and(|halt| says(&halt.plain));
        match known && (before || says(&format!("{error:#}"))) {
            true => Ok(code),
            false => lifted.context("A refused attempt does not match its recorded reason."),
        }
    }

    /// Take one from a session that somebody opens to use it. Attempts changed
    /// nothing, so one that no longer checks out must not lock people out of
    /// their data. `verify` still says so.
    #[cfg(feature = "native")]
    pub(super) fn admit(&mut self, app: &App, refusal: &Refusal) -> Result<()> {
        if self.keep(app, refusal.clone()).is_err() {
            ensure!(self.refusals.len() < MAX_REFUSALS, TOO_MANY);
            let mut refusal = refusal.clone();
            let (label, detail) = self.attempted(app, &refusal).unwrap_or_default();
            refusal.label = label;
            refusal.detail = Some(detail);
            self.refusals.push(refusal);
        }
        Ok(())
    }

    pub(super) fn stage(
        &mut self,
        app: &App,
        actor: &Actor,
        request: &Mutation,
        clock: Option<&Clock>,
        error: &anyhow::Error,
    ) {
        self.refused = None;
        self.known = None;
        let Some(code) = ruling(error) else { return };
        let refusal = Refusal {
            after: self.len(),
            actor: actor.clone(),
            request: request.clone(),
            code: code.into(),
            reason: both_ends(&format!("{error:#}")),
            label: String::new(),
            detail: None,
            emptied: false,
            clock: clock.filter(|_| app.program.uses_clock).cloned(),
        };
        let head = self.room(&request.room).map(Room::revision).ok();
        let known = self.refusals.iter();
        let known = known.enumerate().find(|(_, known)| known.repeats(&refusal));
        self.known = known.map(|(index, _)| index + 1);
        if self.refusals.len() < MAX_REFUSALS
            && head == Some(request.at)
            && self.known.is_none()
            && self.confirm(app, &refusal).is_ok()
        {
            self.refused = Some(refusal);
        }
    }

    /// Leave out what was filled in for the oldest attempts, as soon as the later
    /// ones have enough of it. Why they were turned away stays. Returns the
    /// indexes of those that changed.
    #[cfg(feature = "native")]
    pub(super) fn lighten(&mut self, app: &App) -> Vec<usize> {
        let mut programs = self.past.iter().map(AsRef::as_ref).chain([app]);
        let short = |app: &App| {
            app.program.files.is_empty() && app.program.calls(TERMINAL).next().is_none()
        };
        if programs.all(short) {
            return vec![];
        }
        let mut found = vec![];
        let mut size = 0;
        for (index, item) in self.refusals.iter_mut().enumerate().rev() {
            let (Operation::Choose { fields, .. } | Operation::Call { args: fields, .. }) =
                &mut item.request.action
            else {
                continue;
            };
            size += fields.values().map(crate::runtime::weight).sum::<u64>();
            if size > FILLED && !fields.is_empty() {
                fields.clear();
                item.emptied = true;
                found.push(index);
            }
        }
        found
    }

    /// Add one attempt after checking it against the program that refused it.
    pub(super) fn keep(&mut self, app: &App, mut refusal: Refusal) -> Result<()> {
        ensure!(self.refusals.len() < MAX_REFUSALS, TOO_MANY);
        let number = self.refusals.len() + 1;
        let input = &refusal.request;
        // A host that opened a long session has only its latest steps. The
        // full check starts from the first one.
        if self.dropped > 0 && !self.room(&input.room)?.holds(input.at) {
            ensure!(refusal.after <= self.len(), "Invalid refused attempt.");
            self.refusals.push(refusal);
            return Ok(());
        }
        let code = self
            .confirm(app, &refusal)
            .with_context(|| format!("Refused attempt {number}"))?;
        refusal.code = code.into();
        let (label, detail) = self.attempted(app, &refusal)?;
        ensure!(
            refusal.label.is_empty() || refusal.label == label,
            "Refused attempt {number} was made on a different button."
        );
        refusal.label = label;
        refusal.detail = Some(detail);
        self.refusals.push(refusal);
        Ok(())
    }

    /// What the attempt itself doesn't say. Earlier versions kept neither the
    /// words on the button nor whose mistake it was. All of it takes the step
    /// the attempt was made on.
    #[cfg(feature = "native")]
    pub(super) fn describe(&mut self, app: &App, index: usize) {
        let refusal = &self.refusals[index];
        let (room, at) = (&refusal.request.room, refusal.request.at);
        let held = self.holding(room, at).is_ok_and(|room| room.holds(at));
        let old = refusal.label.is_empty();
        if refusal.detail.is_some() || !held {
            // It took too long once, and it would again.
            if !old {
                self.refusals[index].detail.get_or_insert_default();
            }
            return;
        }
        let code = old.then(|| self.confirm(app, refusal)).transpose();
        let found = self.attempted(app, refusal);
        let refusal = &mut self.refusals[index];
        refusal.detail = Some(None);
        if let (Ok(code), Ok((label, detail))) = (code, found) {
            if let Some(code) = code {
                refusal.code = code.into();
                refusal.label = label;
            }
            refusal.detail = Some(detail);
        }
    }

    /// The ones that a page shows without it, with the step each was made on.
    /// The latest come first, because finding a step brings back some after it.
    #[cfg(feature = "native")]
    pub(super) fn bare(&self, name: &str, at: Option<usize>) -> Vec<(usize, usize)> {
        let Ok(room) = self.room(name) else {
            return vec![];
        };
        let at = at.unwrap_or(room.revision());
        let steps = at.saturating_sub(RECENT)..=at;
        let found = self.refusals.iter().enumerate().rev().filter(|(_, item)| {
            item.detail.is_none() && item.request.room == name && steps.contains(&item.request.at)
        });
        found
            .map(|(index, item)| (index, item.request.at))
            .collect()
    }

    /// Attempts refused between two checkpoints of a room, in order. People
    /// see their own. A reviewer sees everyone's, since a reason can quote a
    /// row, but not in a `private` room.
    pub(super) fn refused(
        &self,
        private: bool,
        room: &str,
        steps: std::ops::RangeInclusive<usize>,
        viewer: &Actor,
        brief: bool,
    ) -> Vec<Value> {
        self.refusals
            .iter()
            .filter(|refusal| {
                refusal.request.room == room
                    && steps.contains(&refusal.request.at)
                    && (viewer.role == Role::Reviewer && !private || *viewer == refusal.actor)
            })
            .map(|refusal| {
                let kind = match refusal.request.action {
                    Operation::Approve { .. } => "approve",
                    Operation::Call { .. } => "call",
                    _ => "choose",
                };
                let mut item = json!({"at":refusal.request.at,"actor":refusal.actor,"kind":kind,
                    "label":refusal.label,"reason":refusal.reason});
                if refusal.code == FAULT {
                    item["fault"] = json!(true);
                }
                if let Some(Some(detail)) = refusal.detail.as_ref().filter(|_| !brief) {
                    item["detail"] = json!(detail);
                }
                if let Some(clock) = refusal.clock.as_ref().filter(|_| !brief) {
                    item["when"] = json!(clock.now);
                }
                item
            })
            .collect()
    }

    /// What the person pressed, in the words they saw, and what stood with it.
    fn attempted(&self, app: &App, refusal: &Refusal) -> Result<(String, Option<String>)> {
        let input = &refusal.request;
        let base = self.holding(&input.room, input.at)?.snapshot(input.at)?;
        Ok(match &refusal.request.action {
            Operation::Approve { proposal } => base
                .pending
                .iter()
                .find(|draft| draft.id == *proposal)
                .map_or_else(
                    || (format!("#{proposal}"), None),
                    |draft| (draft.label.clone(), draft.detail.clone()),
                ),
            Operation::Choose { choice, .. } => {
                let app = self.app_at(app, base);
                let base = refusal.on(app, base);
                let view = app.screen(&base.state, refusal.actor.role, false)?;
                let found = match choice {
                    Pick::Number(number) => number.checked_sub(1).and_then(|i| view.choices.get(i)),
                    Pick::Name(name) => view.choices.iter().find(|c| c.decision.action == *name),
                };
                match (found, choice) {
                    (Some(found), _) => (found.label.clone(), found.detail.clone()),
                    (None, Pick::Name(name)) => (name.clone(), None),
                    (None, Pick::Number(number)) => (format!("Choice {number}"), None),
                }
            }
            Operation::Call { action, .. } => (action.clone(), None),
            _ => Default::default(),
        })
    }
}
