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

/// What a page has to tell somebody, and whether another day or minute can
/// change that.
#[cfg(feature = "native")]
pub struct Notices {
    pub texts: Vec<String>,
    pub daily: bool,
    pub ticking: bool,
}

/// What a page calls each of its choices, which is the same wherever they stand.
/// The same one can be on a page twice.
pub fn names(choices: &[Value]) -> Vec<String> {
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    let mut made = vec![];
    for choice in choices {
        let id = choice["form_id"].as_str().unwrap_or_default();
        let count = seen.entry(id).or_default();
        *count += 1;
        made.push(match *count {
            1 => id.to_owned(),
            count => format!("{id}#{count}"),
        });
    }
    made
}

/// Say which choice a button or form is by its name instead of its place. Then a
/// row that comes, goes or moves leaves everything else on the page as it was.
fn call_by_name(parts: &mut [Value], names: &[String]) {
    for part in parts {
        if let Some(children) = part.get_mut("children").and_then(Value::as_array_mut) {
            call_by_name(children, names);
        }
        if let Some(part) = part.as_object_mut()
            && let Some(at) = part.remove("index")
            && let Some(name) = at.as_u64().and_then(|at| names.get(at as usize))
        {
            part.insert("choice".into(), json!(name));
        }
    }
}

/// What many fields of a page can have in common.
#[derive(Serialize)]
#[serde(untagged)]
enum Shared<'a> {
    Rows(&'a Arc<Vec<Listed>>),
    Texts(&'a Arc<Vec<String>>),
}

impl<'a> Shared<'a> {
    fn of(field: &'a crate::runtime::Field) -> Option<Self> {
        let rows = field.choices.as_ref().map(Self::Rows);
        rows.or_else(|| field.suggest.as_ref().map(Self::Texts))
    }

    fn len(&self) -> usize {
        match self {
            Self::Rows(list) => list.len(),
            Self::Texts(list) => list.len(),
        }
    }

    fn is(&self, other: &Shared) -> bool {
        match (self, other) {
            (Self::Rows(a), Shared::Rows(b)) => Arc::ptr_eq(a, b),
            (Self::Texts(a), Shared::Texts(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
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

    /// Whether people see only what they did themselves. A page for one person
    /// has what is not for others, and so do its buttons and forms. Next to the
    /// numbers of two steps, a name alone can say what somebody chose.
    pub(super) fn private(&self, app: &App) -> bool {
        let mut programs = self.past.iter().map(AsRef::as_ref).chain([app]);
        programs.any(|app| app.program.uses_me)
    }

    /// What the page of a step is drawn with: the program and the moment that
    /// people had then, and the rows for whoever looks.
    pub(super) fn page_at<'a>(
        &'a self,
        app: &'a App,
        actor: &Actor,
        (room, at): (&str, usize),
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
        let mut snapshot = snapshot.at(clock.as_ref(), app.who(&actor.id));
        snapshot.to_mut().state.limited = true;
        Ok((app, clock, snapshot))
    }

    /// What the page of now has to tell this person.
    #[cfg(feature = "native")]
    pub(super) fn notices(&self, app: &App, who: &Actor, clock: &Clock) -> Result<Notices> {
        let head = self.room("main")?.revision();
        let (app, _, snapshot) = self.page_at(app, who, ("main", head), Some(clock))?;
        let page = app.screen(&snapshot.state, who.role, false)?;
        Ok(Notices {
            texts: page.notices.clone(),
            daily: page.daily,
            ticking: page.ticking,
        })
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
        let (app, clock, mut snapshot) = self.page_at(app, actor, (name, at), clock)?;
        let own = snapshot.stamp.as_ref().is_some_and(|it| it.actor == *actor);
        if own && current {
            snapshot.to_mut().state.added = self.added(name, at);
        }
        let (view, mut elements) = match brief {
            // Only the words are read from these.
            true => (app.screen(&snapshot.state, actor.role, true)?, vec![]),
            false => app.shown(&snapshot.state, actor.role)?,
        };
        // Forms in a long list often offer the same rows or texts. Send those once.
        let mut lists: Vec<(Shared, usize)> = vec![];
        for list in view.choices.iter().flat_map(|choice| &choice.fields) {
            let Some(list) = Shared::of(list).filter(|list| list.len() > 8) else {
                continue;
            };
            match lists.iter_mut().find(|(known, _)| known.is(&list)) {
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
                if choice.primary {
                    item["primary"] = json!(true);
                }
                if !choice.fields.is_empty() {
                    let mut fields = choice.fields.clone();
                    // Writing down a shared list for each form, only to take it
                    // out again, would take seconds for a thousand of them.
                    let shared = fields.iter_mut().map(|field| {
                        let list = Shared::of(field)?;
                        let at = lists.iter().position(|(known, _)| known.is(&list))?;
                        let name = match list {
                            Shared::Rows(_) => "choices",
                            Shared::Texts(_) => "suggest",
                        };
                        (field.choices, field.suggest) = (None, None);
                        Some((name, at))
                    });
                    let shared: Vec<_> = shared.collect();
                    item["fields"] = json!(fields);
                    for (at, list) in shared.into_iter().enumerate() {
                        if let Some((name, list)) = list {
                            item["fields"][at][name] = json!(list);
                        }
                    }
                }
                // Stable across reorderings and changes in defaults.
                // Never move a draft to a different bound record.
                let offer = choice.offer()?;
                let day = clock.as_ref().filter(|_| view.daily || view.ticking);
                item["offer"] = json!(choice.seen(&offer, day.map_or("any", Clock::day))?);
                if !brief {
                    item["form_id"] = json!(offer);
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
        // Whoever has to decide on a draft sees all of it.
        let private = self.private(current_app);
        let shared =
            |draft: &Proposal| !private || actor.role == Role::Reviewer || draft.author == *actor;
        let reviews: Vec<_> = snapshot
            .pending
            .iter()
            .filter(|pending| shared(pending))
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
            let own = stamp.actor == *actor || stamp.note.author.as_ref() == Some(&actor.id);
            let host = matches!(&*stamp.kind, "forked" | "upgraded");
            if private && !own && !host {
                return json!({"at":stamp.at,"kind":stamp.kind});
            }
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
            if let Some(from) = stamp.note.from.filter(|_| !brief) {
                entry["from"] = json!(from);
            }
            entry
        };
        let history: Vec<_> = held.stamps(start, at).into_iter().map(told).collect();
        let screen = app.program.screen.as_ref();
        let title = screen.map_or(&app.program.workspace, |screen| &screen.title);
        let mut data = json!({"room":name,"workspace":app.program.workspace,"actor":actor,
            "title":title,"cursor":self.cursor(),
            "at":at,"revision":head,"current":current,"choices":choices,"reviews":reviews,
            "metrics":view.metrics,"history":history});
        if !view.notices.is_empty() && current {
            data["notices"] = json!(view.notices);
        }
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
        let refused = self.refused(private, name, start..=at, actor, brief);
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
            let choices = data["choices"].as_array().map_or(&[][..], Vec::as_slice);
            call_by_name(&mut elements, &names(choices));
            data["elements"] = Value::Array(elements);
            data["rooms"] = Value::Array(rooms);
            data["fingerprint"] = json!(current_app.fingerprint);
            if app.program.notifies {
                data["notifies"] = json!(true);
            }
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
                if let Some(from) = mark.from {
                    data[name]["from"] = json!(from);
                }
            }
            #[cfg(feature = "native")]
            if current {
                let mut unfinished = self.unfinished(current_app, actor, name, &snapshot.state)?;
                // Whoever shows only some choices can find this one by it.
                for item in &mut unfinished {
                    let place = item["choice"].as_u64().unwrap_or(0) as usize;
                    let choice = place.checked_sub(1).and_then(|at| data["choices"].get(at));
                    if let Some(offer) = choice.map(|choice| choice["offer"].clone()) {
                        item["offer"] = offer;
                    }
                }
                if !unfinished.is_empty() {
                    data["unfinished"] = Value::Array(unfinished);
                }
            }
        }
        Ok(data)
    }
}
