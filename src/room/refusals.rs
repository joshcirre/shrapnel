//! Attempts that a rule turned away. The journal holds decisions that changed
//! something. These changed nothing, so they live beside it, outside the digest
//! chain. Each one can be checked by making the same attempt again. A missing
//! one cannot be detected.
use super::*;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Refusal {
    /// The number of events decided before this attempt.
    pub after: usize,
    pub actor: Actor,
    pub request: Mutation,
    pub code: String,
    pub reason: String,
    /// What they pressed, in the words they saw.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
}

impl Refusal {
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

impl Journal {
    // Nothing is kept unless the same attempt fails the same way from the
    // checkpoint alone. That is also the check made when it is read back.
    fn confirm(&self, app: &App, refusal: &Refusal) -> Result<&'static str> {
        ensure!(
            matches!(
                refusal.request.action,
                Operation::Choose { .. } | Operation::Approve { .. }
            ) && refusal.after <= self.len(),
            "Invalid refused attempt."
        );
        let (room, at) = (&refusal.request.room, refusal.request.at);
        let base = self.holding(room, at)?.snapshot(at)?;
        // A newer runtime can allow more.
        if refusal.reason.ends_with(crate::runtime::EXHAUSTED) {
            return Ok(FAULT);
        }
        let error = self
            .app_at(app, base)
            .transition(&refusal.actor, &refusal.request, base)
            .err()
            .context("A refused attempt is now accepted by the same program.")?;
        let code = ruling(&error).unwrap_or_default();
        // Mistakes in the app had no code of their own before.
        let known = code == refusal.code || (code == FAULT && refusal.code == REFUSED);
        ensure!(
            known && format!("{error:#}") == refusal.reason,
            "A refused attempt does not match its recorded reason."
        );
        Ok(code)
    }

    /// Take one from a session that somebody opens to use it. Attempts changed
    /// nothing, so one that no longer checks out must not lock people out of
    /// their data. `verify` still says so.
    #[cfg(feature = "native")]
    pub(super) fn admit(&mut self, app: &App, refusal: &Refusal) -> Result<()> {
        if self.keep(app, refusal.clone()).is_err() {
            ensure!(self.refusals.len() < MAX_REFUSALS, TOO_MANY);
            let mut refusal = refusal.clone();
            refusal.label = self.attempted(app, &refusal).unwrap_or_default();
            self.refusals.push(refusal);
        }
        Ok(())
    }

    pub(super) fn stage(
        &mut self,
        app: &App,
        actor: &Actor,
        request: &Mutation,
        error: &anyhow::Error,
    ) {
        self.refused = None;
        self.known = false;
        let Some(code) = ruling(error) else { return };
        let refusal = Refusal {
            after: self.len(),
            actor: actor.clone(),
            request: request.clone(),
            code: code.into(),
            reason: format!("{error:#}"),
            label: String::new(),
        };
        let head = self.room(&request.room).map(Room::revision).ok();
        self.known = self.refusals.iter().any(|known| known.repeats(&refusal));
        if self.refusals.len() < MAX_REFUSALS
            && head == Some(request.at)
            && !self.known
            && self.confirm(app, &refusal).is_ok()
        {
            self.refused = Some(refusal);
        }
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
        let label = self.attempted(app, &refusal)?;
        ensure!(
            refusal.label.is_empty() || refusal.label == label,
            "Refused attempt {number} was made on a different button."
        );
        refusal.label = label;
        self.refusals.push(refusal);
        Ok(())
    }

    /// Earlier versions kept neither the words on the button nor whose mistake
    /// it was. Both take the step the attempt was made on.
    #[cfg(feature = "native")]
    pub(super) fn describe(&mut self, app: &App, index: usize) {
        let refusal = &self.refusals[index];
        let (room, at) = (&refusal.request.room, refusal.request.at);
        let held = self.holding(room, at).is_ok_and(|room| room.holds(at));
        if !refusal.label.is_empty() || !held {
            return;
        }
        let code = self.confirm(app, refusal);
        let label = self.attempted(app, refusal);
        if let (Ok(code), Ok(label)) = (code, label) {
            self.refusals[index].code = code.into();
            self.refusals[index].label = label;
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
            item.label.is_empty() && item.request.room == name && steps.contains(&item.request.at)
        });
        found
            .map(|(index, item)| (index, item.request.at))
            .collect()
    }

    /// Attempts refused between two checkpoints of a room, in order. People
    /// see their own. A reviewer sees everyone's, since a reason can quote a row.
    pub(super) fn refused(
        &self,
        room: &str,
        steps: std::ops::RangeInclusive<usize>,
        viewer: &Actor,
    ) -> Vec<Value> {
        self.refusals
            .iter()
            .filter(|refusal| {
                refusal.request.room == room
                    && steps.contains(&refusal.request.at)
                    && (viewer.role == Role::Reviewer || *viewer == refusal.actor)
            })
            .map(|refusal| {
                let kind = match refusal.request.action {
                    Operation::Approve { .. } => "approve",
                    _ => "choose",
                };
                let mut item = json!({"at":refusal.request.at,"actor":refusal.actor,"kind":kind,
                    "label":refusal.label,"reason":refusal.reason});
                if refusal.code == FAULT {
                    item["fault"] = json!(true);
                }
                item
            })
            .collect()
    }

    /// What the person pressed, in the words they saw.
    pub(super) fn attempted(&self, app: &App, refusal: &Refusal) -> Result<String> {
        let input = &refusal.request;
        let base = self.holding(&input.room, input.at)?.snapshot(input.at)?;
        Ok(match &refusal.request.action {
            Operation::Approve { proposal } => base
                .pending
                .iter()
                .find(|draft| draft.id == *proposal)
                .map_or_else(|| format!("#{proposal}"), |draft| draft.label.clone()),
            Operation::Choose { choice, .. } => {
                let app = self.app_at(app, base);
                let view = app.screen(&base.state, refusal.actor.role, false)?;
                let found = match choice {
                    Pick::Number(number) => number.checked_sub(1).and_then(|i| view.choices.get(i)),
                    Pick::Name(name) => view.choices.iter().find(|c| c.decision.action == *name),
                };
                match (found, choice) {
                    (Some(found), _) => found.label.clone(),
                    (None, Pick::Name(name)) => name.clone(),
                    (None, Pick::Number(number)) => format!("Choice {number}"),
                }
            }
            _ => String::new(),
        })
    }
}
