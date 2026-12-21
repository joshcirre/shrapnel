use super::*;

/// Which page of a session somebody asked for.
#[derive(Default)]
pub(super) struct Page<'a> {
    pub room: &'a str,
    pub at: Option<usize>,
    /// What they have already. Nothing is sent while it is still the latest.
    pub since: Option<usize>,
    pub brief: bool,
}

impl Proposal {
    pub(super) fn previews(&self) -> Vec<&crate::runtime::Effect> {
        self.entry
            .effects
            .iter()
            .filter(|effect| effect.preview)
            .collect()
    }

    fn forecast(
        &self,
        app: &App,
        state: &State,
        role: Role,
        before: &Projection,
    ) -> Result<Vec<Value>> {
        let trial = app.recheck(self, state)?;
        let after = app.screen(&trial.state, role, false)?;
        Ok(before.metric_changes(&after))
    }
}

impl Projection {
    /// Only compare metrics that the requesting participant can see.
    pub(super) fn metric_changes(&self, after: &Self) -> Vec<Value> {
        let mut changes = vec![];
        for name in self
            .metrics
            .keys()
            .chain(after.metrics.keys())
            .collect::<std::collections::BTreeSet<_>>()
        {
            let from = self.metrics.get(name);
            let to = after.metrics.get(name);
            if from != to {
                let mut change = json!({"metric":name,"from":from,"to":to});
                let sides = [after, self];
                if let Some(digits) = sides.iter().find_map(|it| it.decimals.get(name)) {
                    change["decimals"] = json!(digits);
                }
                if let Some(unit) = sides.iter().find_map(|it| it.units.get(name)) {
                    change["unit"] = json!(unit);
                }
                changes.push(change);
            }
        }
        changes
    }
}

impl Journal {
    /// The rows that a step put in.
    fn added(&self, room: &str, at: usize) -> Vec<(String, i64)> {
        let step = |at: usize| self.holding(room, at).and_then(|room| room.snapshot(at));
        match (at.checked_sub(1).map(step), step(at)) {
            (Some(Ok(before)), Ok(after)) => after.state.added_since(&before.state),
            _ => vec![],
        }
    }

    // An upgrade changes every room, so a polling client must see it too.
    pub(crate) fn cursor(&self) -> usize {
        self.len() + self.upgrades.len()
    }

    /// What the page of a step is drawn with: the program and the moment that
    /// people had then, and the rows.
    pub(super) fn page_at<'a>(
        &'a self,
        app: &'a App,
        room: &str,
        at: usize,
        clock: Option<&Clock>,
    ) -> Result<(&'a App, Option<Clock>, Cow<'a, Snapshot>)> {
        let snapshot = self.holding(room, at)?.snapshot(at)?;
        // Show an old checkpoint with the screen people saw at the time.
        let app = self.app_at(app, snapshot);
        // The same goes for the moment. The first step has none of its own.
        let clock = match &snapshot.state.clock {
            Some(then) if at != self.room(room)?.revision() => Some(then.clone()),
            _ => app.when(clock)?,
        };
        let mut snapshot = snapshot.at(clock.as_ref());
        snapshot.to_mut().state.limited = true;
        Ok((app, clock, snapshot))
    }

    pub(super) fn view(
        &self,
        app: &App,
        actor: &Actor,
        page: &Page,
        clock: Option<&Clock>,
    ) -> Result<Value> {
        let &Page {
            room: name,
            at,
            since,
            brief,
        } = page;
        let room = self.room(name)?;
        let head = room.revision();
        if at.is_none() && since == Some(self.cursor()) {
            return Ok(json!({"unchanged":true,"revision":head,"cursor":self.cursor()}));
        }
        let at = at.unwrap_or(head);
        let held = self.holding(name, at)?;
        let current_app = app;
        let current = at == head;
        let (app, clock, mut snapshot) = self.page_at(app, name, at, clock)?;
        let own = snapshot.stamp.as_ref().is_some_and(|it| it.actor == *actor);
        if own && current {
            snapshot.to_mut().state.added = self.added(name, at);
        }
        let (view, elements) = match brief {
            // Only the words are read from these.
            true => (app.screen(&snapshot.state, actor.role, true)?, vec![]),
            false => app.shown(&snapshot.state, actor.role)?,
        };
        // Forms in a long list often offer the same rows. Send those once.
        let mut lists: Vec<(&Arc<Vec<Listed>>, usize)> = vec![];
        for list in view.choices.iter().flat_map(|choice| &choice.fields) {
            let Some(list) = list.choices.as_ref().filter(|list| list.len() > 8) else {
                continue;
            };
            match lists.iter_mut().find(|(known, _)| Arc::ptr_eq(known, list)) {
                Some((_, uses)) => *uses += 1,
                None => lists.push((list, 1)),
            }
        }
        lists.retain(|(_, uses)| *uses > 1);
        let choices: Vec<_> = view
            .choices
            .iter()
            .enumerate()
            .map(|(index, choice)| -> Result<Value> {
                let action = &choice.decision.action;
                let review = actor.role == Role::Agent || app.program.actions[action].proposal;
                let mut item = json!({"number":index+1,"label":choice.label,"action":action,
                "mode":if review{"propose"} else {"apply"}});
                if let Some(text) = &choice.detail {
                    item["detail"] = json!(text);
                }
                if let Some(text) = &choice.confirm {
                    item["confirm"] = json!(text);
                }
                if let Some(tone) = &choice.tone {
                    item["tone"] = json!(tone);
                }
                if !choice.fields.is_empty() {
                    let mut fields = choice.fields.clone();
                    // Writing down a shared list for each form, only to take it
                    // out again, would take seconds for a thousand of them.
                    let shared = fields.iter_mut().map(|field| {
                        let list = field.choices.as_ref()?;
                        let mut known = lists.iter();
                        let at = known.position(|(known, _)| Arc::ptr_eq(known, list))?;
                        field.choices = None;
                        Some(at)
                    });
                    let shared: Vec<_> = shared.collect();
                    item["fields"] = json!(fields);
                    for (at, list) in shared.into_iter().enumerate() {
                        if let Some(list) = list {
                            item["fields"][at]["choices"] = json!(list);
                        }
                    }
                }
                if clock.is_some() || !brief {
                    // Stable across reorderings and changes in defaults.
                    // Never move a draft to a different bound record.
                    item["form_id"] = json!(choice.offer()?);
                }
                if let Some(clock) = &clock {
                    let day = if view.daily || view.ticking {
                        clock.day()
                    } else {
                        "any"
                    };
                    item["offer"] = json!(choice.seen(day)?);
                }
                if clock.is_some() && !brief {
                    item["about"] = json!(choice.about()?);
                }
                let row = view.rows.get(index).filter(|row| !row.is_empty());
                if let Some(row) = row.filter(|_| !brief) {
                    item["row"] = json!(row);
                }
                Ok(item)
            })
            .collect::<Result<_>>()?;
        let reviews: Vec<_> = snapshot
            .pending
            .iter()
            .map(|pending| {
                // Show the impact using only metrics visible to this participant.
                // A stale draft never advertises an outcome it can no longer deliver.
                let (changes,blocked) = match pending.forecast(app,&snapshot.state,actor.role,&view) {
                    Ok(changes) => (changes,None),
                    Err(error) => (vec![],Some(format!("{error:#}"))),
                };
                let can_review =
                    current && actor.role == Role::Reviewer && actor.id != pending.author.id;
                // Only declared preview payloads may appear on the review surface.
                // Never expose journal records, private rows or participant keys.
                let previews = pending.previews();
                let mut review = json!({"id":pending.id,"author":pending.author,"label":pending.label,
                "action":pending.entry.call.action,"fields":pending.fields,"previews":previews,"changes":changes,
                "status":if blocked.is_some(){"stale"}else{"ready"},"reason":blocked,
                "can_approve":can_review && blocked.is_none(),"can_reject":can_review});
                if let Some(detail) = &pending.detail {
                    review["detail"] = json!(detail);
                }
                review
            })
            .collect();
        let rooms: Vec<_> = self
            .rooms
            .iter()
            .map(|(slug, room)| json!({"name":slug,"revision":room.revision()}))
            .collect();
        // Leave the full journal on the host. Older entries are available by
        // requesting an earlier checkpoint, even for a long-lived room.
        let start = at.saturating_sub(if brief { 4 } else { RECENT });
        let told = |stamp: &Stamp| {
            let mut entry = json!(stamp);
            if let Some(detail) = stamp.note.detail.as_ref().filter(|_| !brief) {
                entry["detail"] = json!(detail);
            }
            // It can quote what only some people may see.
            let reads = actor.role == Role::Reviewer || *actor == stamp.actor;
            let Note { filled, said, .. } = &stamp.note;
            for (key, text) in [("filled", filled), ("said", said)] {
                if let Some(text) = text.as_ref().filter(|_| reads && !brief) {
                    entry[key] = json!(text);
                }
            }
            if let Some(when) = stamp.note.when.as_ref().filter(|_| !brief) {
                entry["when"] = json!(when);
            }
            entry
        };
        let history: Vec<_> = held.stamps(start, at).into_iter().map(told).collect();
        let mut data = json!({"room":name,"workspace":app.program.workspace,"actor":actor,
            "title":app.program.screen.as_ref().unwrap().title,"cursor":self.cursor(),
            "at":at,"revision":head,"current":current,"choices":choices,"reviews":reviews,
            "metrics":view.metrics,"history":history});
        if !lists.is_empty() {
            data["lists"] = lists.iter().map(|(list, _)| json!(list)).collect();
        }
        if let Some(clock) = &clock {
            data["now"] = json!(clock.now);
            // Seconds until this looks different by itself.
            if current && (view.daily || view.ticking) {
                data["lasts"] = json!(clock.lasts(view.ticking));
            }
        }
        let refused = self.refused(name, start..=at, actor, brief);
        if !refused.is_empty() {
            data["refused"] = Value::Array(refused);
        }
        if brief {
            data["evidence"] = json!(view.evidence());
            if !view.files.is_empty() {
                data["files"] = view.saves();
            }
            if !view.decimals.is_empty() {
                data["decimals"] = json!(view.decimals);
            }
            if !view.units.is_empty() {
                data["units"] = json!(view.units);
            }
            if !view.facts.is_empty() {
                data["facts"] = json!(view.facts);
            }
        } else {
            data["elements"] = Value::Array(elements);
            data["rooms"] = Value::Array(rooms);
            data["fingerprint"] = json!(current_app.fingerprint);
            if !current_app.program.files.is_empty() {
                data["max_request"] = json!(current_app.max_request());
            }
            let way = &snapshot.way;
            for (name, found) in [("undo", way.back(actor)), ("redo", way.forth(actor))] {
                let Some((to, mark)) = found.filter(|_| current) else {
                    continue;
                };
                data[name] = json!({"to":to,"label":mark.label});
                for (key, text) in [("detail", &mark.detail), ("filled", &mark.filled)] {
                    if let Some(text) = text {
                        data[name][key] = json!(text);
                    }
                }
            }
            #[cfg(feature = "native")]
            if current {
                let unfinished = self.unfinished(current_app, actor, name, &snapshot.state)?;
                if !unfinished.is_empty() {
                    data["unfinished"] = Value::Array(unfinished);
                }
            }
        }
        Ok(data)
    }
}
