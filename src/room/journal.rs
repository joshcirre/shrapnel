use super::{views::Page, *};

/// What an event that was stored before has to come to again.
pub(super) struct Outcome<'a> {
    pub digest: &'a str,
    pub clock: Option<&'a Clock>,
    /// Recordings leave this one out.
    pub decision: Option<&'a Option<Decision>>,
}

struct Prepared {
    event: Event,
    snapshot: Snapshot,
    size: usize,
    projected: Option<State>,
    said: Vec<String>,
}

impl Mutation {
    // Same room, checkpoint and typed arguments identify the same intent.
    // Preview and propose use the same envelope, including its size limits.
    pub(super) fn agent(
        room: String,
        at: usize,
        choice: Pick,
        fields: Row,
        offer: Option<String>,
    ) -> Result<Self> {
        let action = Operation::Choose { choice, fields };
        let hash = match &offer {
            Some(offer) => digest(&(&room, at, &action, offer))?,
            None => digest(&(&room, at, &action))?,
        };
        Ok(Self {
            room,
            at,
            id: format!("agent-{}", &hash[..40]),
            action,
            offer,
        })
    }

    /// The step that this starts from or brings back, which can be an old one.
    #[cfg(feature = "native")]
    pub(super) fn earlier(&self) -> Option<usize> {
        match self.action {
            Operation::Fork { .. } => Some(self.at),
            Operation::Undo { to } => Some(to),
            _ => None,
        }
    }

    pub(super) fn target(&self) -> &str {
        if let Operation::Fork { name } = &self.action {
            name
        } else {
            &self.room
        }
    }
}

impl Stamp {
    /// A draft changes nothing yet. Who approves it hears what it says.
    pub(super) fn drafted(&self) -> bool {
        matches!(&*self.kind, "proposed" | "revised")
    }
}

impl Journal {
    fn prepare(
        &self,
        app: &App,
        actor: &Actor,
        request: &Mutation,
        clock: Option<&Clock>,
        limited: bool,
    ) -> Result<Prepared> {
        ensure!(valid_name(&actor.id), "Invalid participant ID");
        if actor.role == Role::Observer {
            return Err(problem(
                403,
                "read_only",
                "Observers cannot change the session.",
            ));
        }
        ensure!(
            valid_name(&request.id),
            "Use a unique request ID up to 48 letters, digits, dots, underscores or dashes."
        );
        let room = self.room(&request.room)?;
        if let Operation::Fork { name } = &request.action {
            ensure!(
                valid_name(name),
                "Use a unique room name up to 48 letters, digits, dots, underscores or dashes."
            );
            if self.rooms.contains_key(name) {
                return Err(problem(409, "room_exists", "Choose a different room name."));
            }
            ensure!(
                self.rooms.len() < MAX_ROOMS,
                "This session has reached its room limit."
            );
        } else if request.at != room.revision() {
            return Err(Problem {
                status: 409,
                code: "stale_checkpoint",
                current: Some(room.revision()),
                message: format!(
                    "This room moved from step {} to {}. Review the latest evidence.",
                    request.at,
                    room.revision()
                ),
            }
            .into());
        }
        let snapshot = self
            .holding(&request.room, request.at)?
            .snapshot(request.at)?;
        // Only a fork can start from a checkpoint of an earlier program.
        let moved = (snapshot.era < self.past.len())
            .then(|| self.modernize(app, Some(request.at as i64 + 1), snapshot))
            .transpose()?;
        let clock = app.when(clock)?;
        let mut base = moved.as_ref().unwrap_or(snapshot).at(clock.as_ref());
        if base.state.limited != limited {
            base.to_mut().state.limited = limited;
        }
        let outcome = match request.action {
            Operation::Undo { to } => {
                let held = self.holding(&request.room, to)?;
                app.undo(actor, request, &base, to, held.snapshot(to))?
            }
            _ => app.transition(actor, request, &base)?,
        };
        let previous = self.last_hash(app);
        let seq = self.len() + 1;
        let made = (
            previous,
            seq,
            actor,
            request,
            &outcome.decision,
            &outcome.evidence,
            &outcome.snapshot.stamp,
        );
        let digest = match &clock {
            Some(clock) => digest(&(made, clock))?,
            None => digest(&made)?,
        };
        let event = Event {
            seq,
            actor: actor.clone(),
            request: request.clone(),
            decision: outcome.decision,
            digest,
            clock,
        };
        let size = serde_json::to_vec(&event)?.len();
        let most = app.max_event();
        if size > most {
            return Err(problem(
                413,
                "too_large",
                format!("The resolved decision exceeded {} KiB.", most / 1024),
            ));
        }
        Ok(Prepared {
            event,
            snapshot: outcome.snapshot,
            size,
            projected: outcome.projected,
            said: outcome.said,
        })
    }

    fn install(&mut self, prepared: Prepared) {
        let event = prepared.event;
        let input = &event.request;
        if let Operation::Fork { name } = &input.action {
            let mut room = self
                .holding(&input.room, input.at)
                .and_then(|room| room.prefix(input.at))
                .expect("checked room");
            room.from = Some(Origin {
                room: input.room.clone(),
                at: input.at,
            });
            self.rooms.insert(name.clone(), room);
        }
        let mut snapshot = prepared.snapshot;
        snapshot.state.limited = false;
        self.rooms
            .get_mut(input.target())
            .expect("checked room")
            .frames
            .push(Arc::new(snapshot));
        self.ids
            .insert((event.actor.id.clone(), input.id.clone()), self.len());
        self.bytes += prepared.size;
        self.tip = Some(event.digest.clone());
        self.said = prepared.said;
        #[cfg(feature = "native")]
        for offer in self.offers.values_mut().flatten() {
            offer.settle(&event);
        }
        self.events.push(event);
        self.sizes.push(prepared.size);
    }

    // Prepare without installing. Preview cannot reserve an ID, replace an
    // author's pending draft, move the checkpoint or reach a storage writer.
    fn preview(
        &self,
        app: &App,
        actor: &Actor,
        request: Mutation,
        clock: Option<&Clock>,
    ) -> Result<Value> {
        let prepared = self.prepare(app, actor, &request, clock, self.limited)?;
        let snapshot = &prepared.snapshot;
        let proposal = snapshot.pending.last().context("Missing simulated draft")?;
        let before = app.screen(&snapshot.state, actor.role, false)?;
        let projected = prepared.projected.context("Missing simulated state")?;
        let after = app.screen(&projected, actor.role, false)?;
        let changes = before.metric_changes(&after);
        let preview = json!({
            "room":request.room,"at":request.at,"committed":false,"review_required":true,
            "action":proposal.entry.call.action,"label":proposal.label,"detail":proposal.detail,
            "replaces":snapshot.stamp.as_ref().and_then(|s|s.proposal),
            "changes":changes,"previews":proposal.previews()
        });
        Ok(saying(preview, &prepared.said))
    }

    /// Only the storage adapter can call restore. A mismatch must stop
    /// recovery. Silently skipping part of the history could resend an effect.
    pub fn restore(&mut self, app: &App, stored: &Event) -> Result<()> {
        let result = Outcome {
            digest: &stored.digest,
            clock: stored.clock.as_ref(),
            decision: Some(&stored.decision),
        };
        self.replay_input(app, stored.seq, &stored.actor, &stored.request, &result)
    }

    // Portable recordings omit resolved arguments. Recompute them from
    // trusted code. The digest still commits to the entire decision.
    pub(super) fn replay_input(
        &mut self,
        app: &App,
        seq: usize,
        actor: &Actor,
        request: &Mutation,
        stored: &Outcome,
    ) -> Result<()> {
        ensure!(
            seq == self.len() + 1,
            "Non-contiguous journal at event {seq}"
        );
        ensure!(
            !self
                .ids
                .contains_key(&(actor.id.clone(), request.id.clone())),
            "Duplicate journal request at event {seq}"
        );
        let verified = self.prepare(app, actor, request, stored.clock, false)?;
        let Event {
            digest,
            clock,
            decision,
            ..
        } = &verified.event;
        ensure!(
            stored.digest == digest
                && stored.clock == clock.as_ref()
                && stored.decision.is_none_or(|expected| expected == decision),
            "Replay diverged at event {seq}"
        );
        self.install(verified);
        Ok(())
    }

    pub fn verify(&self, app: &App) -> Result<Value> {
        ensure!(self.dropped == 0, "Verify a long session from its file.");
        let mut replay = Self::new(self.past.first().map_or(app, AsRef::as_ref));
        let mut start = 0;
        for (era, upgrade) in self.upgrades.iter().enumerate() {
            let from = &self.past[era];
            for record in &self.events[start..upgrade.after] {
                replay.restore(from, record)?;
            }
            let to = self.past.get(era + 1).map_or(app, AsRef::as_ref);
            replay.upgrade(from.clone(), to, upgrade, false)?;
            ensure!(
                replay.tip.as_ref() == Some(&upgrade.digest),
                "Replay diverged at upgrade {}",
                era + 1
            );
            start = upgrade.after;
        }
        for record in &self.events[start..] {
            replay.restore(app, record)?;
        }
        for refusal in &self.refusals {
            replay.keep(app, refusal.clone())?;
        }
        Ok(replay.report(app))
    }

    pub(crate) fn report(&self, app: &App) -> Value {
        let mut report = json!({"verified":true,"events":self.len(),"rooms":self.rooms.len(),"bytes":self.bytes,
            "fingerprint":app.fingerprint,"digest":self.tip});
        if !self.upgrades.is_empty() {
            report["upgrades"] = json!(self.upgrades.len());
        }
        report
    }

    fn receipt(&self, event: &Event, reused: bool) -> Value {
        let request = &event.request;
        let room = request.target();
        let at = request.at + 1;
        let held = self.holding(room, at).and_then(|room| room.snapshot(at));
        let stamp = held.ok().and_then(|snapshot| snapshot.stamp.as_ref());
        let drafted = stamp.is_some_and(Stamp::drafted);
        let receipt =
            json!({"id":request.id,"room":room,"revision":at,"event":stamp,"reused":reused});
        let latest = event.seq == self.len() && !drafted;
        saying(receipt, if latest { &self.said } else { &[] })
    }

    fn change(
        &mut self,
        app: &App,
        actor: &Actor,
        mutation: &Mutation,
        clock: Option<&Clock>,
        save: impl FnOnce(&Event) -> Result<()>,
    ) -> Result<Value> {
        // Check a duplicate BEFORE checking the head. A committed write's
        // receipt must survive both a lost reply and subsequent decisions.
        let known = self.ids.get(&(actor.id.clone(), mutation.id.clone()));
        let known = known.map(|index| &self.events[*index - self.dropped]);
        if let Some(prior) = known.or(self.recalled.as_ref()) {
            if prior.actor != *actor || prior.request != *mutation {
                return Err(problem(
                    409,
                    "id_reused",
                    "This request ID was already used for a different decision.",
                ));
            }
            return Ok(self.receipt(prior, true));
        }
        let prepared = match self.prepare(app, actor, mutation, clock, self.limited) {
            Ok(prepared) => prepared,
            Err(error) => {
                self.stage(app, actor, mutation, clock, &error);
                return Err(error);
            }
        };
        let full = self.len() >= MAX_EVENTS || self.bytes + prepared.size > MAX_LOG_BYTES;
        if full && !self.endless {
            return Err(problem(
                409,
                "session_full",
                "This session has no room for that, so it wasn't saved. Everything before it stays. Go on in a new session.",
            ));
        }
        save(&prepared.event).map_err(|_| {
            problem(
                503,
                "storage_unavailable",
                "Could not commit the decision. Retry with the same request ID.",
            )
        })?;
        self.install(prepared);
        Ok(self.receipt(self.events.last().unwrap(), false))
    }

    /// The transport authenticates the actor independently of the message.
    /// Save runs once per new decision and must complete before acknowledgment.
    pub fn dispatch(
        &mut self,
        app: &App,
        actor: &Actor,
        request: Request,
        save: impl FnOnce(&Event) -> Result<()>,
    ) -> Reply {
        if matches!(
            request,
            Request::Observe { .. } | Request::Preview { .. } | Request::Propose { .. }
        ) && actor.role != Role::Agent
        {
            return Reply::error(403, "agent_required", "Configure a dedicated agent key.");
        }
        let moment = self.moment.take();
        let clock = moment.as_ref();
        let result = match request {
            Request::View {
                room,
                at,
                since,
                brief,
            } => {
                let page = Page {
                    room: &room,
                    at,
                    since,
                    brief,
                };
                self.view(app, actor, &page, clock)
            }
            Request::Change(input) => self.change(app, actor, &input, clock, save),
            Request::Observe { room } => {
                let page = Page {
                    room: &room,
                    brief: true,
                    ..Page::default()
                };
                self.view(app, actor, &page, clock)
            }
            Request::Preview {
                room,
                at,
                choice,
                fields,
                offer,
            } => Mutation::agent(room, at, choice, fields, offer)
                .and_then(|input| self.preview(app, actor, input, clock)),
            Request::Propose {
                room,
                at,
                choice,
                fields,
                offer,
            } => Mutation::agent(room, at, choice, fields, offer)
                .and_then(|input| self.change(app, actor, &input, clock, save)),
            Request::File {
                room,
                at,
                number,
                file,
                now,
            } => {
                let asked = (number, &*file, now.as_deref());
                self.file(app, actor.role, (&room, at), asked, clock)
            }
            Request::Recording {
                after,
                through,
                digest,
                authorized,
            } => {
                if actor.role != Role::Reviewer || !authorized {
                    Err(problem(
                        403,
                        "export_disabled",
                        "Recording downloads require an authorized reviewer.",
                    ))
                } else {
                    self.recording(app, after, through, &digest)
                }
            }
            Request::Dismiss { .. } => Err(anyhow::anyhow!("This host has nothing to dismiss.")),
            #[cfg(feature = "native")]
            Request::Entered { number } => self.entered(actor, number),
            #[cfg(not(feature = "native"))]
            Request::Entered { .. } => Err(anyhow::anyhow!("This host keeps no attempts.")),
            Request::Verify {} => {
                if actor.role != Role::Reviewer {
                    Err(problem(
                        403,
                        "reviewer_required",
                        "Only a reviewer can verify the full journal.",
                    ))
                } else {
                    self.verify(app)
                }
            }
        };
        match result {
            Ok(body) => Reply::ok(body),
            Err(error) => Reply::problem(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ahead::tests::{ORDERS, app, busy};
    use super::*;

    #[test]
    fn a_session_without_room_can_still_be_read() {
        let app = app(ORDERS);
        let mut journal = busy(&app, 1, 20);
        journal.bytes = MAX_LOG_BYTES;
        let digest = journal.report(&app)["digest"].clone();
        let ana = Actor {
            id: "Ana".into(),
            role: Role::Reviewer,
        };
        let clock = || {
            Some(Clock {
                now: "2026-04-01T09:00:00".into(),
                seed: 0,
            })
        };
        let mut ask = |body: Value| {
            let request = serde_json::from_value(body).unwrap();
            let reply = journal
                .at(clock())
                .dispatch(&app, &ana, request, |_| panic!("saved"));
            (reply.status, reply.body)
        };
        let at = ask(json!({"op":"view","room":"main"})).1["at"].clone();
        let (status, body) = ask(json!({"op":"change","room":"main","at":at,"id":"more",
            "action":{"kind":"choose","choice":1,"fields":{"name":"tea"}}}));
        assert_eq!((status, &body["code"]), (409, &json!("session_full")));
        let error = body["error"].as_str().unwrap();
        assert!(error.contains("it wasn't saved"), "{error}");
        assert_eq!(ask(json!({"op":"verify"})).1["digest"], digest);
    }
}
