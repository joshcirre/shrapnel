use super::{way::Way, *};
use crate::runtime::{Field, in_short};

pub(super) struct Outcome {
    pub snapshot: Snapshot,
    pub decision: Option<Decision>,
    pub evidence: Option<Entry>,
    // The transient state lets a preview render the result without
    // executing the proposal twice. Never retained in a room or event.
    pub projected: Option<State>,
    pub said: Vec<String>,
    /// What a call gives back to whoever made it.
    pub gives: Option<Value>,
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
            clock,
        } = entry;
        Entry {
            call: call.clone(),
            answers: answers.clone(),
            effects: effects.clone(),
            table_sizes: table_sizes.clone(),
            records: records
                .iter()
                .filter(|row| row.wrote() || !table_sizes.contains_key(&row.table))
                .cloned()
                .collect(),
            clock: clock.clone(),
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

/// Whether these texts together have every word of a label.
fn has_words(label: &str, texts: &[&str]) -> bool {
    let words = |text: &str| -> Names {
        let words = text.split(|letter: char| !letter.is_alphanumeric());
        words.map(str::to_lowercase).collect()
    };
    let mut said = Names::from([String::new()]);
    said.extend(texts.iter().flat_map(|text| words(text)));
    words(label).is_subset(&said)
}

/// What somebody filled in. A form that changes a row suggests what it has, so
/// only what is new counts, unless they took all of it as it was. A label stays
/// out where it is a whole question. So does the only one, if the button or the
/// value says the same.
fn filled(form: &Choice, args: &Row) -> Option<String> {
    const MOST: usize = 4;
    const SHORT: usize = 24;
    let new = |field: &Field| {
        let value = args.get(&field.name).unwrap_or(&Value::Null);
        match &field.default {
            Some(suggested) => suggested != value,
            None => field.says(value).is_some(),
        }
    };
    let left = !form.fields.iter().any(new);
    let fields = form.fields.iter().filter(|field| left || new(field));
    let said = fields.filter_map(|field| {
        let value = args.get(&field.name)?;
        let text = field.says(value);
        // Without any of its label, “Yes” or “left empty” could be about anything.
        let bare = text.is_some() && !value.is_boolean();
        let empty = (!left).then(|| "left empty".into());
        Some((&field.label, text.or(empty)?, bare))
    });
    let said: Vec<_> = said.collect();
    let one = said.len() == 1;
    let said = said.into_iter().map(|(label, text, bare)| {
        let long = label
            .char_indices()
            .nth(SHORT)
            .map(|(end, _)| &label[..end]);
        let button = [&form.label, form.detail.as_deref().unwrap_or_default()];
        let twice = || has_words(label, &[button[0], button[1], &text]);
        match long {
            _ if bare && (long.is_some() || one && twice()) => text,
            Some(start) => format!("{}… {text}", start.trim_end()),
            None if label.ends_with('?') => format!("{label} {text}"),
            None => format!("{label}: {text}"),
        }
    });
    let mut said: Vec<_> = said.collect();
    if said.len() > MOST {
        said.truncate(MOST);
        said.push("…".into());
    }
    (!said.is_empty()).then(|| said.join(" · "))
}

pub(super) const ENDED: &str =
    "The last change can't be taken back, and neither can what was done before it.";
pub(super) const NO_UNDO: &str = "There is nothing to undo here. You can take back your own latest changes, until somebody else decides something.";

impl Projection {
    /// Whether this is still what somebody pressed.
    fn offers(&self, pick: &Pick, seen: &str, state: &State) -> Result<bool> {
        let choice = match pick {
            Pick::Number(n) => n.checked_sub(1).and_then(|i| self.choices.get(i)),
            Pick::Name(name) => self.choices.iter().find(|c| c.decision.action == *name),
        };
        let day = state.clock.as_ref().map_or("", Clock::day);
        choice.map_or(Ok(false), |choice| choice.holds(seen, day))
    }
}

impl App {
    // Both the original action reads and the control that offered it matter.
    // Recheck the actor's grants, fixed arguments, defaults and exact output.
    // That is at the moment of the draft. Somebody approves on Wednesday what
    // was written on Monday, with Monday's date in it and the name of whoever
    // wrote it.
    pub(super) fn recheck(&self, pending: &Proposal, live: &State) -> Result<Execution> {
        pending.check_reads(live)?;
        let then = pending.entry.clock.as_ref();
        let state = &match then {
            Some(clock) => Cow::Owned(live.at(Some(clock.clone()))),
            None => Cow::Borrowed(live),
        };
        let state = &self.seen_by(state, &pending.author.id);
        let projection = self.screen(state, pending.author.role, false)?;
        let decision = pending.decision();
        let choices = projection.choices.iter();
        let mut same = choices.filter(|c| c.matches(&decision)).peekable();
        ensure!(same.peek().is_some(), "This action is no longer offered.");
        // Two buttons that do the same can have other words.
        let sealed = |c: &&Choice| c.seal().is_ok_and(|seal| seal == pending.choice_hash);
        let choice = same
            .find(sealed)
            .context("The form or its suggested values changed.")?;
        self.program.validate_fields(choice, &decision)?;
        // Preserve the logical write identity used during the proposal, as
        // the SQLite workspace does when applying a reviewed fork.
        let mut trial = self.simulate(state, pending.id as i64 + 1, pending.entry.call.clone())?;
        ensure!(
            trial.wait.is_none() && Proposal::retain(&trial.entry) == pending.entry,
            "This proposal would produce different changes. Request a fresh draft."
        );
        trial.state.clock.clone_from(&live.clock);
        trial.state.me.clone_from(&live.me);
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
                    matches.all(|other| first.is_some_and(|first| first.stands_for(other))),
                    "More than one choice calls {name}. Use a choice number."
                );
                first
            }
        }
        .context("Choose an action offered at this checkpoint.")?;
        let mut decision = choice.decision.clone();
        for (name, value) in fields {
            let field = choice.fields.iter().find(|f| f.name == *name);
            let field = field.with_context(|| format!("{name} is not editable here."))?;
            decision.args.insert(name.clone(), field.entered(value));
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
            self.every_page(&base.state, &next.snapshot.state, actor.role)?;
        }
        Ok(next)
    }

    /// Never advance into a checkpoint whose screen cannot be opened. Whoever
    /// is `here` sees it next, or goes on from it. The others stand for all who
    /// could come, so they have no name that the rows know. Those that the rows
    /// do name can have more on their page than whoever is `here`. What was
    /// saved is there already, so they only count for what is new.
    fn every_page(&self, before: &State, state: &State, here: Role) -> Result<()> {
        for role in EVERYONE {
            match role == here {
                // Somebody looks at it now, and at what is new on it.
                true if state.limited => {
                    let mut now = state.clone();
                    now.added = state.added_since(before);
                    self.screen(&now, role, true).map(|_| ())?;
                }
                true => self.screen(state, role, false).map(|_| ())?,
                false => self.try_page(&self.seen_by(state, SOMEBODY), role)?,
            }
        }
        match state.limited {
            true => self.spares(before, state),
            false => Ok(()),
        }
    }

    /// Take back a decision, or do it again. None of the program runs for
    /// this, only the pages that show the rows that come back.
    pub(super) fn undo(
        &self,
        actor: &Actor,
        request: &Mutation,
        base: &Snapshot,
        private: bool,
        (to, then): (usize, Result<&Snapshot>),
    ) -> Result<Outcome> {
        let way = base.way.go(actor, to);
        let (way, kind, mark) = way.ok_or_else(|| base.way.closed(actor, private))?;
        let state = then?.state.again(&base.state);
        self.every_page(&base.state, &state, actor.role)?;
        Ok(Outcome {
            snapshot: Snapshot {
                stamp: Some(Stamp {
                    at: request.at + 1,
                    actor: actor.clone(),
                    kind: kind.into(),
                    label: mark.label.clone(),
                    proposal: None,
                    reason: None,
                    note: Note {
                        detail: mark.detail.clone(),
                        filled: mark.filled.clone(),
                        when: state.clock.as_ref().map(|clock| clock.now.clone()),
                        // Nobody wrote down where they took it back.
                        ..Note::default()
                    },
                }),
                state,
                pending: base.pending.clone(),
                era: base.era,
                way,
            },
            decision: None,
            evidence: None,
            projected: None,
            said: vec![],
            gives: None,
        })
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
            note: Note {
                when: base.state.clock.as_ref().map(|clock| clock.now.clone()),
                ..Note::default()
            },
        };
        let mut evidence = None;
        let mut resolved = None;
        let mut projected = None;
        let mut said = vec![];
        let mut gives = None;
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
                // Their page can be from before midnight.
                if let Some(offer) = &request.offer
                    && !view.offers(choice, offer, &base.state)?
                {
                    return Err(Problem {
                        status: 409,
                        code: "stale_checkpoint",
                        current: Some(request.at),
                        message: view.lacks(choice).unwrap_or_else(|| {
                            "The page changed with the time. Look at it again first.".into()
                        }),
                    }
                    .into());
                }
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
                stamp.note.detail.clone_from(&option.detail);
                stamp.note.filled = filled(option, &decision.args);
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
                        "Too much waits for approval already. Somebody has to look at that first."
                    );
                    let fields = option.fields.iter().map(|field| {
                        let value = &decision.args[&field.name];
                        let mut entry =
                            json!({"label":field.label, "name":field.name, "value":value});
                        if let Some(text) = field.reads(value) {
                            // Every page has this, and a file is long.
                            if !field.file.is_empty() {
                                entry["value"] = Value::Null;
                            }
                            entry["text"] = json!(text);
                        }
                        entry
                    });
                    let fields = fields.collect();
                    next.pending.push(Arc::new(Proposal {
                        id: stamp.at,
                        author: actor.clone(),
                        label: option.label.clone(),
                        detail: option.detail.clone(),
                        filled: stamp.note.filled.clone(),
                        fields,
                        choice_hash: option.seal()?,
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
                said = trial.said;
                resolved = Some(decision);
                evidence = Some(trial.entry);
            }
            Operation::Call {
                through,
                action,
                args,
            } => {
                self.may_call(actor, *through, action)?;
                let call = Call {
                    channel: through.channel().into(),
                    action: action.clone(),
                    args: args.clone(),
                };
                let trial = self.simulate(&base.state, stamp.at as i64 + 1, call)?;
                stamp.label.clone_from(action);
                stamp.note.filled = self.given(action, args);
                stamp.note.from = Some(*through);
                next.state = trial.state;
                (said, gives) = (trial.said, trial.gives);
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
                stamp.note.detail.clone_from(&pending.detail);
                stamp.note.filled.clone_from(&pending.filled);
                stamp.note.author = self.program.uses_me.then(|| pending.author.id.clone());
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
                        said = approved.said;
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
            Operation::Undo { .. } => return Err(problem(409, "no_undo", NO_UNDO)),
        }
        // A draft hasn't said anything yet.
        if matches!(&*stamp.kind, "applied" | "approved") {
            stamp.note.said = in_short(&said.join(" "));
        }
        next.way = match (&*stamp.kind, &evidence) {
            ("applied", Some(entry)) if self.program.actions[&entry.call.action].last => {
                Way::end(actor)
            }
            ("applied", Some(entry)) => base.way.after(&stamp, entry),
            _ => Way::default(),
        };
        next.stamp = Some(stamp);
        Ok(Outcome {
            snapshot: next,
            decision: resolved,
            evidence,
            projected,
            said,
            gives,
        })
    }
}

impl Projection {
    /// Why nothing on the page has this number or name. Whoever sent it may
    /// have made it up, so don't only blame the time.
    fn lacks(&self, pick: &Pick) -> Option<String> {
        let count = self.choices.len();
        let found = match pick {
            Pick::Number(n) => (1..=count).contains(n),
            Pick::Name(name) => self.choices.iter().any(|c| c.decision.action == *name),
        };
        let sent = match pick {
            _ if found => return None,
            Pick::Number(number) => number.to_string(),
            Pick::Name(name) if name.parse::<usize>().is_ok() => {
                return Some("Send the number of a choice without quotes, such as 1.".into());
            }
            Pick::Name(name) => name.clone(),
        };
        let has = match count {
            0 => "no choices".into(),
            1 => "one choice".into(),
            _ => format!("choices 1 to {count}"),
        };
        Some(format!(
            "There is no choice {sent} on the page now. It has {has}. Look at it again first."
        ))
    }
}
