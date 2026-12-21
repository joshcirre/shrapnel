use super::*;

pub(super) struct Outcome {
    pub snapshot: Snapshot,
    pub decision: Option<Decision>,
    pub evidence: Option<Entry>,
    // The transient state lets a preview render the result without
    // executing the proposal twice. Never retained in a room or event.
    pub projected: Option<State>,
}

impl Proposal {
    // The event digest is computed over the complete entry. Only the
    // retained review omits read-only rows covered by a table snapshot.
    fn retain(entry: &Entry) -> Entry {
        let Entry {
            call,
            answers,
            effects,
            table_sizes,
            records,
        } = entry;
        Entry {
            call: call.clone(),
            answers: answers.clone(),
            effects: effects.clone(),
            table_sizes: table_sizes.clone(),
            records: records
                .iter()
                .filter(|row| row.after.is_some() || !table_sizes.contains_key(&row.table))
                .cloned()
                .collect(),
        }
    }

    pub(super) fn check_reads(&self, live: &State) -> Result<()> {
        self.entry.check_observations(live)?;
        for (name, original) in &self.scans {
            // The membership size is checked above. The common case needs
            // just a pointer comparison. A distinct tree needs every version.
            if !original.ptr_eq(&live[name]) {
                for (id, row) in original {
                    Entry::check_version(live, name, *id, Some(row.version))?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn decision(&self) -> Decision {
        Decision {
            action: self.entry.call.action.clone(),
            args: self.entry.call.args.clone(),
        }
    }
}

impl App {
    // Both the original action reads and the control that offered it matter.
    // Recheck the actor's grants, fixed arguments, defaults and exact output.
    pub(super) fn recheck(&self, pending: &Proposal, state: &State) -> Result<Execution> {
        pending.check_reads(state)?;
        let projection = self.screen(state, pending.author.role, false)?;
        let decision = pending.decision();
        let choice = projection
            .choices
            .iter()
            .find(|c| c.matches(&decision))
            .context("This action is no longer offered.")?;
        ensure!(
            digest(choice)? == pending.choice_hash,
            "The form or its suggested values changed."
        );
        self.program.validate_fields(choice, &decision)?;
        // Preserve the logical write identity used during the proposal, as
        // the SQLite workspace does when applying a reviewed fork.
        let trial = self.simulate(state, pending.id as i64 + 1, pending.entry.call.clone())?;
        ensure!(
            trial.wait.is_none() && Proposal::retain(&trial.entry) == pending.entry,
            "This proposal would produce different changes. Request a fresh draft."
        );
        Ok(trial)
    }

    pub(super) fn choose<'a>(
        &self,
        projection: &'a Projection,
        pick: &Pick,
        fields: &Row,
    ) -> Result<(&'a Choice, Decision)> {
        let choice = match pick {
            Pick::Number(n) => n.checked_sub(1).and_then(|i| projection.choices.get(i)),
            Pick::Name(name) => {
                let mut matches = projection
                    .choices
                    .iter()
                    .filter(|c| c.decision.action == *name);
                let first = matches.next();
                ensure!(
                    matches.next().is_none(),
                    "More than one choice calls {name}. Use a choice number."
                );
                first
            }
        }
        .context("Choose an action offered at this checkpoint.")?;
        let mut decision = choice.decision.clone();
        for (name, value) in fields {
            ensure!(
                choice.fields.iter().any(|f| f.name == *name),
                "{name} is not editable here."
            );
            decision.args.insert(name.clone(), value.clone());
        }
        self.program.validate_fields(choice, &decision)?;
        Ok((choice, decision))
    }

    pub(super) fn transition(
        &self,
        actor: &Actor,
        request: &Mutation,
        base: &Snapshot,
    ) -> Result<Outcome> {
        let next = self.attempt_on(actor, request, base, None)?;
        let kind = next.snapshot.stamp.as_ref().map(|stamp| &*stamp.kind);
        if matches!(kind, Some("applied" | "approved")) {
            // Never advance into a checkpoint whose screen cannot be opened.
            for role in [Role::Reviewer, Role::Agent, Role::Observer] {
                self.screen(&next.snapshot.state, role, false)?;
            }
        }
        Ok(next)
    }

    /// The decision alone, on a screen the caller may already have. Whether
    /// the next screen opens is still to be checked.
    pub(super) fn attempt_on(
        &self,
        actor: &Actor,
        request: &Mutation,
        base: &Snapshot,
        seen: Option<&Projection>,
    ) -> Result<Outcome> {
        let mut next = base.clone();
        let mut stamp = Stamp {
            at: request.at + 1,
            actor: actor.clone(),
            kind: "applied".into(),
            label: String::new(),
            proposal: None,
            reason: None,
        };
        let mut evidence = None;
        let mut resolved = None;
        let mut projected = None;
        match &request.action {
            Operation::Choose { choice, fields } => {
                let fresh;
                let view = match seen {
                    Some(view) => view,
                    None => {
                        fresh = self.screen(&base.state, actor.role, false)?;
                        &fresh
                    }
                };
                let (option, decision) = self.choose(view, choice, fields)?;
                let call = Call {
                    channel: actor.role.channel().into(),
                    action: decision.action.clone(),
                    args: decision.args.clone(),
                };
                let trial = self.simulate(&base.state, stamp.at as i64 + 1, call)?;
                ensure!(
                    trial.wait.is_none(),
                    "Waiting workflows need the SQLite workflow host."
                );
                let is_proposal =
                    actor.role == Role::Agent || self.program.actions[&decision.action].proposal;
                stamp.label = option.label.clone();
                if is_proposal {
                    // One draft per participant. A revision replaces its
                    // predecessor but never changes the main records.
                    stamp.kind = "proposed".into();
                    if let Some(index) = next.pending.iter().position(|p| p.author == *actor) {
                        stamp.proposal = Some(next.pending.remove(index).id);
                        stamp.kind = "revised".into();
                    }
                    ensure!(
                        next.pending.len() < MAX_REVIEWS,
                        "Review an existing draft before proposing another."
                    );
                    let fields = option.fields.iter().map(|field|json!({
                        "label":field.label, "name":field.name, "value":decision.args[&field.name]
                    })).collect();
                    next.pending.push(Arc::new(Proposal {
                        id: stamp.at,
                        author: actor.clone(),
                        label: option.label.clone(),
                        detail: option.detail.clone(),
                        fields,
                        choice_hash: digest(option)?,
                        scans: trial
                            .entry
                            .table_sizes
                            .keys()
                            .map(|name| (name.clone(), base.state[name].clone()))
                            .collect(),
                        entry: Proposal::retain(&trial.entry),
                    }));
                    projected = Some(trial.state);
                } else {
                    next.state = trial.state;
                }
                resolved = Some(decision);
                evidence = Some(trial.entry);
            }
            Operation::Approve { proposal } | Operation::Reject { proposal, .. } => {
                if actor.role != Role::Reviewer {
                    return Err(problem(
                        403,
                        "reviewer_required",
                        "A human reviewer must decide.",
                    ));
                }
                let index = next
                    .pending
                    .iter()
                    .position(|p| p.id == *proposal)
                    .ok_or_else(|| {
                        problem(
                            409,
                            "closed_proposal",
                            "That proposal is no longer pending.",
                        )
                    })?;
                let pending = next.pending.remove(index);
                if pending.author.id == actor.id {
                    return Err(problem(
                        403,
                        "different_reviewer",
                        "Another reviewer must decide on your draft.",
                    ));
                }
                stamp.proposal = Some(*proposal);
                stamp.label = pending.label.clone();
                match &request.action {
                    Operation::Reject { reason, .. } => {
                        ensure!(
                            !reason.trim().is_empty() && reason.chars().count() <= 500,
                            "Give a reason in 1 to 500 characters."
                        );
                        stamp.kind = "rejected".into();
                        stamp.reason = Some(reason.trim().to_owned());
                    }
                    _ => {
                        let approved = self
                            .recheck(&pending, &base.state)
                            .map_err(|e| problem(409, "stale_proposal", format!("{e:#}")))?;
                        stamp.kind = "approved".into();
                        next.state = approved.state;
                        evidence = Some(approved.entry);
                    }
                }
            }
            Operation::Fork { .. } => {
                if actor.role != Role::Reviewer {
                    return Err(problem(
                        403,
                        "reviewer_required",
                        "Only a reviewer can create a room.",
                    ));
                }
                next.pending.clear();
                stamp.kind = "forked".into();
                stamp.label = format!("Forked from {} at step {}", request.room, request.at);
            }
        }
        next.stamp = Some(stamp);
        Ok(Outcome {
            snapshot: next,
            decision: resolved,
            evidence,
            projected,
        })
    }
}
