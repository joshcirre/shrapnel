use super::*;

struct Prepared {
    event: Event,
    snapshot: Snapshot,
    size: usize,
    projected: Option<State>,
}

impl Mutation {
    // Same room, checkpoint and typed arguments identify the same intent.
    // Preview and propose use the same envelope, including its size limits.
    pub(super) fn agent(room: String, at: usize, choice: Pick, fields: Row) -> Result<Self> {
        let action = Operation::Choose { choice, fields };
        let hash = digest(&(&room, at, &action))?;
        Ok(Self {
            room,
            at,
            id: format!("agent-{}", &hash[..40]),
            action,
        })
    }

    pub(super) fn target(&self) -> &str {
        if let Operation::Fork { name } = &self.action {
            name
        } else {
            &self.room
        }
    }
}

impl Journal {
    fn prepare(&self, app: &App, actor: &Actor, request: &Mutation) -> Result<Prepared> {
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
        let outcome = app.transition(actor, request, moved.as_ref().unwrap_or(snapshot))?;
        let previous = self.last_hash(app);
        let seq = self.len() + 1;
        let digest = digest(&(
            previous,
            seq,
            actor,
            request,
            &outcome.decision,
            &outcome.evidence,
            &outcome.snapshot.stamp,
        ))?;
        let event = Event {
            seq,
            actor: actor.clone(),
            request: request.clone(),
            decision: outcome.decision,
            digest,
        };
        let size = serde_json::to_vec(&event)?.len();
        ensure!(
            size <= 128 * 1024,
            "The resolved decision exceeded 128 KiB."
        );
        Ok(Prepared {
            event,
            snapshot: outcome.snapshot,
            size,
            projected: outcome.projected,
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
        self.rooms
            .get_mut(input.target())
            .expect("checked room")
            .frames
            .push(Arc::new(prepared.snapshot));
        self.ids
            .insert((event.actor.id.clone(), input.id.clone()), self.len());
        self.bytes += prepared.size;
        self.tip = Some(event.digest.clone());
        #[cfg(feature = "native")]
        for offer in self.offers.values_mut().flatten() {
            offer.settle(&event);
        }
        self.events.push(event);
    }

    // Prepare without installing. Preview cannot reserve an ID, replace an
    // author's pending draft, move the checkpoint or reach a storage writer.
    fn preview(&self, app: &App, actor: &Actor, request: Mutation) -> Result<Value> {
        let prepared = self.prepare(app, actor, &request)?;
        let snapshot = &prepared.snapshot;
        let proposal = snapshot.pending.last().context("Missing simulated draft")?;
        let before = app.screen(&snapshot.state, actor.role, false)?;
        let projected = prepared.projected.context("Missing simulated state")?;
        let after = app.screen(&projected, actor.role, false)?;
        let changes = before.metric_changes(&after);
        Ok(json!({
            "room":request.room,"at":request.at,"committed":false,"review_required":true,
            "action":proposal.entry.call.action,"label":proposal.label,"detail":proposal.detail,
            "replaces":snapshot.stamp.as_ref().and_then(|s|s.proposal),
            "changes":changes,"previews":proposal.previews()
        }))
    }

    /// Only the storage adapter can call restore. A mismatch must stop
    /// recovery. Silently skipping part of the history could resend an effect.
    pub fn restore(&mut self, app: &App, stored: &Event) -> Result<()> {
        self.replay_input(
            app,
            stored.seq,
            &stored.actor,
            &stored.request,
            &stored.digest,
            Some(&stored.decision),
        )
    }

    // Portable recordings omit resolved arguments. Recompute them from
    // trusted code. The digest still commits to the entire decision.
    pub(super) fn replay_input(
        &mut self,
        app: &App,
        seq: usize,
        actor: &Actor,
        request: &Mutation,
        digest: &str,
        resolved: Option<&Option<Decision>>,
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
        let verified = self.prepare(app, actor, request)?;
        ensure!(
            digest == verified.event.digest
                && resolved.is_none_or(|expected| expected == &verified.event.decision),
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
            replay.upgrade(from.clone(), to, upgrade)?;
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
        json!({"id":request.id,"room":room,"revision":at,"event":stamp,"reused":reused})
    }

    fn change(
        &mut self,
        app: &App,
        actor: &Actor,
        mutation: &Mutation,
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
        let prepared = match self.prepare(app, actor, mutation) {
            Ok(prepared) => prepared,
            Err(error) => {
                self.stage(app, actor, mutation, &error);
                return Err(error);
            }
        };
        let full = self.len() >= MAX_EVENTS || self.bytes + prepared.size > MAX_LOG_BYTES;
        if full && !self.endless {
            return Err(problem(
                409,
                "session_full",
                "Session history is full. Retain the journal and start a new session.",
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
        let result = match request {
            Request::View {
                room,
                at,
                since,
                brief,
            } => self.view(app, actor, &room, at, since, brief),
            Request::Change(input) => self.change(app, actor, &input, save),
            Request::Observe { room } => self.view(app, actor, &room, None, None, true),
            Request::Preview {
                room,
                at,
                choice,
                fields,
            } => Mutation::agent(room, at, choice, fields)
                .and_then(|input| self.preview(app, actor, input)),
            Request::Propose {
                room,
                at,
                choice,
                fields,
            } => Mutation::agent(room, at, choice, fields)
                .and_then(|input| self.change(app, actor, &input, save)),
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
