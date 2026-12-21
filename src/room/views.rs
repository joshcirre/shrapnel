use super::*;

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
                changes.push(json!({"metric":name,"from":from,"to":to}));
            }
        }
        changes
    }
}

impl Journal {
    // An upgrade changes every room, so a polling client must see it too.
    pub(crate) fn cursor(&self) -> usize {
        self.len() + self.upgrades.len()
    }

    pub(super) fn view(
        &self,
        app: &App,
        actor: &Actor,
        name: &str,
        at: Option<usize>,
        since: Option<usize>,
        brief: bool,
    ) -> Result<Value> {
        let room = self.room(name)?;
        let head = room.revision();
        if at.is_none() && since == Some(self.cursor()) {
            return Ok(json!({"unchanged":true,"revision":head,"cursor":self.cursor()}));
        }
        let at = at.unwrap_or(head);
        let held = self.holding(name, at)?;
        let snapshot = held.snapshot(at)?;
        // Show an old checkpoint with the screen people saw at the time.
        let current_app = app;
        let app = self.app_at(app, snapshot);
        let view = app.screen(&snapshot.state, actor.role, true)?;
        let current = at == head;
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
                if !choice.fields.is_empty() {
                    item["fields"] = json!(choice.fields);
                    if !brief {
                        // Stable across reorderings and changes in defaults.
                        // Never move a draft to a different bound record.
                        item["form_id"] = json!(digest(&choice.decision)?);
                    }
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
        let history = held.stamps(start, at);
        let mut data = json!({"room":name,"workspace":app.program.workspace,"actor":actor,
            "title":app.program.screen.as_ref().unwrap().title,"cursor":self.cursor(),
            "at":at,"revision":head,"current":current,"choices":choices,"reviews":reviews,
            "metrics":view.metrics,"history":history});
        let refused = self.refused(name, start..=at, actor);
        if !refused.is_empty() {
            data["refused"] = Value::Array(refused);
        }
        if brief {
            data["evidence"] = json!(view.evidence());
            if !view.facts.is_empty() {
                data["facts"] = json!(view.facts);
            }
        } else {
            data["elements"] = Value::Array(view.elements);
            data["rooms"] = Value::Array(rooms);
            data["fingerprint"] = json!(current_app.fingerprint);
            #[cfg(feature = "native")]
            if current {
                let unfinished = self.unfinished(current_app, actor, name)?;
                if !unfinished.is_empty() {
                    data["unfinished"] = Value::Array(unfinished);
                }
            }
        }
        Ok(data)
    }
}
