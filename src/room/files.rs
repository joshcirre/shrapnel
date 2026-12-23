//! The files that a page offers. Nobody works out what is in one before
//! somebody asks, and then for the page that they look at.
use super::*;
use crate::runtime::{Drawing, Files, calendar};

impl App {
    /// The page with what is in these files. It has its parts to look at if
    /// that is all of them.
    pub(super) fn files(&self, state: &State, role: Role, files: Files) -> Result<Projection> {
        let drawing = Drawing {
            paint: files == Files::All,
            files,
            trace: self.trace.as_ref(),
            ..Drawing::default()
        };
        let state = self.dated(state);
        self.program
            .project_target(&state, &self.grants, role.channel(), drawing)
    }
}

impl Journal {
    /// The file with this number on the page of that step, as it was at the
    /// moment that they say. Whoever can open the page can have it. It leaves
    /// nothing behind, as when they look at a page.
    pub(super) fn file(
        &self,
        app: &App,
        actor: &Actor,
        (room, at): (&str, usize),
        (number, name, seen): (usize, &str, Option<&str>),
        today: Option<&Clock>,
    ) -> Result<Value> {
        let changed = || {
            problem(
                409,
                "stale_checkpoint",
                "This page changed in the meantime, so there is no file yet. Look at it again.",
            )
        };
        let (app, mut clock, snapshot) = self.page_at(app, actor, (room, at), today)?;
        let seen = seen.map(|now| Clock {
            now: now.into(),
            seed: 0,
        });
        // Nobody saw a step before it was made. If that seems to be later than
        // now, whoever made it is in another time zone.
        let made = self.holding(room, at)?.snapshot(at)?.state.clock.as_ref();
        // Their page stays as it is while they type. A minute can have gone by
        // since, or somebody else made the next step.
        if let (Some(clock), Some(today), Some(seen)) = (&mut clock, today, &seen)
            && calendar::read_moment(&seen.now).is_some()
            && seen.day() == today.day()
            && seen.minute().now <= today.now
            && made.is_none_or(|made| made.minute().now <= seen.now || made.now > today.now)
        {
            clock.now.clone_from(&seen.now);
        }
        let snapshot = snapshot.at(clock.as_ref(), None);
        let page = app.screen(&snapshot.state, actor.role, false)?;
        let offered = number.checked_sub(1).and_then(|at| page.files.get(at));
        ensure!(offered.is_some_and(|file| file.name == name), changed());
        let made = app.files(&snapshot.state, actor.role, Files::One(number))?;
        // Midnight went by, or the clock went back.
        let same = |part: fn(&Clock) -> String| {
            let moments = seen.as_ref().zip(clock.as_ref());
            moments.is_none_or(|(seen, drawn)| part(seen) == part(drawn))
        };
        ensure!(!made.daily || same(|clock| clock.day().into()), changed());
        ensure!(!made.ticking || same(|clock| clock.minute().now), changed());
        let text = made.files.into_iter().find_map(|file| file.text);
        Ok(json!({"file":name,"text":text}))
    }
}
