//! The way back, and forward again after that. It goes along with every step,
//! so nobody has to look for it in older ones.
use super::{
    decisions::{ENDED, NO_UNDO},
    *,
};
use crate::runtime::Observation;

/// How many decisions somebody can take back. It takes a page of history to
/// read that many, and each one is a step of its own.
const FAR: usize = 100;

/// A decision that can be taken back.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Mark {
    pub at: usize,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filled: Option<String>,
    /// A page and a terminal have the same person. An agent at the terminal
    /// shouldn't take back what that person did on the page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<Through>,
}

/// The decisions of one person, with nobody else's in between. A replay has to
/// come to the same ones, so all of it follows from the record.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Way {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    who: Option<Actor>,
    /// The latest is the last one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    done: Vec<Arc<Mark>>,
    /// What was taken back. The next one to do again is the last one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    undone: Vec<Arc<Mark>>,
    /// Whether it begins at a decision that nobody can take back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    ended: bool,
}

impl Observation {
    fn changed(&self) -> bool {
        match &self.after {
            Some(now) => self.before.as_ref() != Some(now),
            None => self.deleted,
        }
    }
}

impl Way {
    pub fn is_empty(&self) -> bool {
        self.done.is_empty() && self.undone.is_empty() && !self.ended
    }

    /// After a decision that is `final`.
    pub fn end(who: &Actor) -> Self {
        Self {
            who: Some(who.clone()),
            ended: true,
            ..Self::default()
        }
    }

    /// Whether the last thing that somebody did can't be taken back.
    pub fn ended(&self) -> bool {
        self.ended && self.done.is_empty() && self.undone.is_empty()
    }

    /// After a decision that took effect at once.
    pub fn after(&self, stamp: &Stamp, entry: &Entry) -> Self {
        // Nothing can take back what left this computer.
        if entry.effects.iter().any(|effect| !effect.preview) {
            return Self::default();
        }
        let mut way = match &self.who {
            Some(who) if *who == stamp.actor => self.clone(),
            _ => Self {
                who: Some(stamp.actor.clone()),
                ..Self::default()
            },
        };
        // To take back something that changed nothing would look broken.
        if entry.records.iter().any(Observation::changed) {
            way.undone.clear();
            way.done.drain(..(way.done.len() + 1).saturating_sub(FAR));
            way.done.push(Arc::new(Mark {
                at: stamp.at,
                label: stamp.label.clone(),
                detail: stamp.note.detail.clone(),
                filled: stamp.note.filled.clone(),
                from: stamp.note.from,
            }));
        }
        way
    }

    fn of(&self, actor: &Actor) -> bool {
        actor.role == Role::Reviewer && self.who.as_ref() == Some(actor)
    }

    /// What this person can take back, and the step that has those rows.
    pub fn back(&self, actor: &Actor) -> Option<(usize, &Mark)> {
        let mark = self.done.last().filter(|_| self.of(actor))?;
        Some((mark.at - 1, mark))
    }

    /// What they can do again.
    pub fn forth(&self, actor: &Actor) -> Option<(usize, &Mark)> {
        let mark = self.undone.last().filter(|_| self.of(actor))?;
        Some((mark.at, mark))
    }

    /// Go to the rows of step `to`. Says what that does to which decision.
    pub fn go(&self, actor: &Actor, to: usize) -> Option<(Self, &'static str, Arc<Mark>)> {
        let leads = |found: Option<(usize, &Mark)>| found.is_some_and(|(step, _)| step == to);
        let mut way = self.clone();
        if leads(self.back(actor)) {
            let mark = way.done.pop()?;
            way.undone.push(mark.clone());
            return Some((way, "undone", mark));
        }
        if leads(self.forth(actor)) {
            let mark = way.undone.pop()?;
            way.done.push(mark.clone());
            return Some((way, "redone", mark));
        }
        None
    }

    /// Why that can't be. Where people see only their own steps, it names
    /// nobody.
    pub fn closed(&self, actor: &Actor, private: bool) -> anyhow::Error {
        if self.ended() {
            return problem(409, "no_undo", ENDED);
        }
        if let Some(who) = self
            .who
            .as_ref()
            .filter(|who| !self.is_empty() && who.id != actor.id && !private)
        {
            let who = &who.id;
            let why = format!("{who} made the latest change, so only {who} can undo it.");
            return problem(403, "no_undo", why);
        }
        let ways = [self.back(actor), self.forth(actor)].map(|way| way.map(|(step, _)| step));
        let why = match ways {
            [Some(back), Some(forth)] => {
                format!("Go back to step {back}, or forward to step {forth}.")
            }
            [Some(back), None] => format!("Go back to step {back}. There is nothing to redo."),
            [None, Some(forth)] => {
                format!("Go forward to step {forth}. There is nothing more to undo.")
            }
            [None, None] => NO_UNDO.into(),
        };
        problem(409, "no_undo", why)
    }
}
