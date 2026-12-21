//! What is in a saved session: its rows at one step, and what happened in it.
//! Whoever gets a file from somebody looks at this first.
use super::{storage::Database, *};
use std::path::Path;

/// `None` where a decision left the rows as they were.
fn changes(app: &App, was: &State, now: &State) -> Vec<Value> {
    let mut found = vec![];
    for (table, fields) in &app.program.tables {
        let (Some(before), Some(after)) = (was.get(table), now.get(table)) else {
            continue;
        };
        if before.ptr_eq(after) {
            continue;
        }
        let ids: std::collections::BTreeSet<_> = before.keys().chain(after.keys()).collect();
        for id in ids {
            let [a, b] = [before, after].map(|rows| rows.get(id).map(|row| &row.fields));
            if a == b {
                continue;
            }
            let mut item = json!({"table":table,"id":id});
            for (key, row, other) in [("was", a, b), ("now", b, a)] {
                let Some(row) = row else { continue };
                let columns = fields.iter().map(|(name, _)| name);
                let columns = columns
                    .filter(|name| other.is_none_or(|other| other.get(name) != row.get(name)));
                item[key] = columns
                    .map(|name| (name.clone(), json!(row.get(name))))
                    .collect();
            }
            found.push(item);
        }
    }
    found
}

impl App {
    /// The columns of each table as the program has them, such as `due: Date?`.
    fn columns(&self) -> Value {
        let tables = self.program.tables.iter();
        let tables = tables.map(|(table, fields)| {
            let columns = fields
                .iter()
                .map(|(name, kind)| format!("{name}: {kind:?}"));
            (table.clone(), columns.collect())
        });
        Value::Object(tables.collect())
    }
}

impl Journal {
    /// The room that a step was made in. A fork has its earlier steps from
    /// another one.
    fn maker<'a>(&'a self, mut name: &'a str, step: usize) -> &'a str {
        while let Some(from) = self.rooms.get(name).and_then(|room| room.from.as_ref())
            && step <= from.at
        {
            name = &from.room;
        }
        name
    }

    /// A step of a room, with what it did to the rows.
    fn told(&self, app: &App, room: &Room, stamp: &Stamp, event: Option<&Event>) -> Result<Value> {
        let (before, after) = (room.snapshot(stamp.at - 1)?, room.snapshot(stamp.at)?);
        let mut item = json!({"step":stamp.at,"kind":stamp.kind,"actor":stamp.actor.id,
            "label":stamp.label});
        let Note {
            detail,
            filled,
            said,
            ..
        } = &stamp.note;
        for (key, text) in [
            ("detail", detail),
            ("filled", filled),
            ("said", said),
            ("reason", &stamp.reason),
        ] {
            if let Some(text) = text {
                item[key] = json!(text);
            }
        }
        let Some(event) = event else {
            item["version"] = json!(after.era + 1);
            return Ok(item);
        };
        if let Some(clock) = &event.clock {
            item["when"] = json!(clock.now);
        }
        let draft = match event.request.action {
            Operation::Approve { proposal } | Operation::Reject { proposal, .. } => {
                item["proposal"] = json!(proposal);
                before.pending.iter().find(|draft| draft.id == proposal)
            }
            _ => None,
        };
        let decision = event.decision.clone().or(draft.map(|it| it.decision()));
        if let Some(decision) = decision {
            item["action"] = json!(decision.action);
            item["args"] = json!(decision.args);
        }
        let era = self.app_at(app, after);
        let rows = changes(era, &before.state, &after.state);
        if !rows.is_empty() {
            item["rows"] = json!(rows);
        }
        Ok(item)
    }
}

impl Database {
    /// The rows of a room, written as in a seed file, and what its page counts.
    /// That is as whoever opens it today sees it, or as it was at one step.
    pub fn rows(path: &Path, name: &str, at: Option<usize>) -> Result<Value> {
        let (versions, app, journal) = match at {
            None => Self::latest(path)?,
            Some(_) => Self::history(path)?,
        };
        let room = journal.named(name)?;
        let head = room.revision();
        let snapshot = room.snapshot(at.unwrap_or(head))?;
        let era = journal.app_at(&app, snapshot);
        let clock = match &snapshot.state.clock {
            Some(then) if at.is_some() => Some(then.clone()),
            _ if era.program.uses_clock => Some(Clock::local(None)?),
            _ => None,
        };
        let mut state = snapshot.state.at(clock.clone());
        // A page that nobody can open anymore still has its rows.
        state.limited = true;
        let mut tables = serde_json::Map::new();
        for table in era.program.tables.keys() {
            let rows = state.get(table).into_iter().flat_map(|rows| rows.iter());
            let rows: Vec<_> = rows.map(|(_, row)| json!(*row.fields)).collect();
            tables.insert(table.clone(), json!(rows));
        }
        let mut report = json!({"file":path,"workspace":era.program.workspace,"room":name,
            "step":at.unwrap_or(head),"steps":head,"version":snapshot.era + 1,"versions":versions.len(),
            "tables":tables,"columns":era.columns()});
        if let Some(clock) = clock {
            report["now"] = json!(clock.now);
        }
        match era.screen(&state, Role::Reviewer, false) {
            Ok(page) => {
                report["metrics"] = json!(page.metrics);
                report["page"] = era.weigh(&state)?;
                if !page.decimals.is_empty() {
                    report["decimals"] = json!(page.decimals);
                }
            }
            Err(error) => {
                // One that takes too much still has parts to look at.
                if let Ok(page) = era.weigh(&state) {
                    report["page"] = page;
                }
                report["page_error"] = json!(format!("{error:#}"));
            }
        }
        let waiting = snapshot.pending.iter().map(|draft| {
            let decision = draft.decision();
            json!({"proposal":draft.id,"author":draft.author.id,"label":draft.label,
                "action":decision.action,"args":decision.args})
        });
        let waiting: Vec<_> = waiting.collect();
        if !waiting.is_empty() {
            report["waiting"] = json!(waiting);
        }
        if journal.rooms.len() > 1 {
            report["rooms"] = journal.rooms.keys().map(|name| json!(name)).collect();
        }
        Ok(report)
    }

    /// Every step of a room and every attempt that was turned away, in the
    /// order they happened.
    pub fn told(path: &Path, name: &str) -> Result<Value> {
        let (versions, app, journal) = Self::history(path)?;
        let room = journal.named(name)?;
        let mut events = BTreeMap::new();
        for event in &journal.events {
            let input = &event.request;
            let place = match &input.action {
                Operation::Fork { name } => name,
                _ => &input.room,
            };
            events.insert((place.as_str(), input.at + 1), event);
        }
        let refused = journal.refusals.iter().enumerate();
        let mut refused = refused
            .filter(|(_, item)| item.request.room == name)
            .peekable();
        let mut list = vec![];
        let mut turned_away = |until: usize, list: &mut Vec<Value>| {
            while let Some((index, item)) = refused.next_if(|(_, item)| item.request.at < until) {
                list.push(journal.refusal(&app, index, item));
            }
        };
        for stamp in room.stamps(0, room.revision()) {
            turned_away(stamp.at, &mut list);
            let place = journal.maker(name, stamp.at);
            let event = events.get(&(place, stamp.at)).copied();
            list.push(journal.told(&app, room, stamp, event)?);
        }
        turned_away(usize::MAX, &mut list);
        Ok(
            json!({"file":path,"workspace":app.program.workspace,"room":name,
            "steps":room.revision(),"versions":versions.len(),"columns":app.columns(),
            "history":list}),
        )
    }
}

impl Journal {
    fn named(&self, name: &str) -> Result<&Room> {
        self.rooms.get(name).with_context(|| {
            let names: Vec<_> = self.rooms.keys().map(String::as_str).collect();
            format!(
                "This session has no room {name}. It has {}.",
                names.join(", ")
            )
        })
    }

    fn refusal(&self, app: &App, index: usize, item: &refusals::Refusal) -> Value {
        let mut told = json!({"after":item.request.at,"kind":"refused","actor":item.actor.id,
            "label":item.label,"error":item.reason,"report":index + 1});
        if let Some(clock) = &item.clock {
            told["when"] = json!(clock.now);
        }
        if item.code == refusals::FAULT {
            told["fault"] = json!(true);
        }
        if let Ok(Some(decision)) = self.tried(app, item) {
            told["action"] = json!(decision.action);
            told["args"] = json!(decision.args);
        }
        told
    }

    /// What somebody wanted when a rule or a mistake stopped them.
    fn tried(&self, app: &App, refusal: &refusals::Refusal) -> Result<Option<Decision>> {
        let Operation::Choose { choice, fields } = &refusal.request.action else {
            return Ok(None);
        };
        let base = self.holding(&refusal.request.room, refusal.request.at)?;
        let base = base.snapshot(refusal.request.at)?;
        let era = self.app_at(app, base);
        let base = refusal.on(base);
        let page = era.screen(&base.state, refusal.actor.role, false)?;
        Ok(Some(era.choose(&page, choice, fields)?.1))
    }
}
