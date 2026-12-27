//! What is in a saved session: its rows at one step, and what happened in it.
//! Whoever gets a file from somebody looks at this first.
use super::{storage::Database, *};
use crate::runtime::length;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::Path,
    ptr,
};

/// The letters of a line from a file that say which file it is.
const LINE: usize = 250;

/// The lines of a file that say anything.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().map(str::trim).filter(|line| !line.is_empty())
}

/// How many lines of a later text were in this one.
pub(super) fn shared(then: &str, later: &str) -> usize {
    let known: HashSet<_> = lines(then).collect();
    lines(later).filter(|line| known.contains(line)).count()
}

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
        let ids: BTreeSet<_> = before.keys().chain(after.keys()).collect();
        for id in ids {
            let [a, b] = [before, after].map(|rows| rows.get(id).map(|row| &row.fields));
            if a == b {
                continue;
            }
            let mut item = json!({"table":table,"id":id});
            for (key, row, other) in [("was", a, b), ("now", b, a)] {
                let Some(row) = row else { continue };
                let columns = fields.iter().map(|(name, _)| name);
                let columns = columns.filter(|name| *name != crate::language::RUN);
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
    /// The values of a decision to read. Of a file that is how many lines it has.
    pub(super) fn in_short(&self, action: &str, args: &Row) -> Row {
        let told = args.iter().map(|(name, value)| {
            let file = self.program.files.contains(&format!("{action}.{name}"));
            let words = value.as_str().filter(|_| file).and_then(length);
            (
                name.clone(),
                words.map_or_else(|| value.clone(), Value::from),
            )
        });
        told.collect()
    }

    /// The texts of the files in a decision, by field.
    fn chosen<'t>(&self, action: &str, args: &'t Row) -> BTreeMap<&'t String, &'t str> {
        let file = |name: &str| self.program.files.contains(&format!("{action}.{name}"));
        let texts = args.iter().filter(|(name, _)| file(name));
        texts
            .filter_map(|(name, text)| Some((name, text.as_str()?)))
            .collect()
    }

    /// What tells the files in these decisions apart, by field. Two months can
    /// have as many lines, so first comes one that no other file here has. Then,
    /// for what somebody did since, how many of its lines are the same.
    pub(super) fn apart(&self, made: &[(&Decision, Option<&Row>)]) -> Vec<(Row, Row)> {
        let none = Row::new();
        let files = made.iter().map(|(decision, since)| {
            [&decision.args, since.unwrap_or(&none)].map(|args| self.chosen(&decision.action, args))
        });
        let files: Vec<_> = files.collect();
        let texts: BTreeSet<_> = files.iter().flatten().flat_map(BTreeMap::values).collect();
        let mut owners: HashMap<&str, Option<&str>> = HashMap::new();
        for text in &texts {
            for line in lines(text) {
                let owner = owners.entry(line).or_insert(Some(text));
                *owner = owner.filter(|owner| ptr::eq(*owner, **text));
            }
        }
        let own = |text| {
            let mut own = lines(text).filter(|line| owners[line].is_some());
            let line = own.next().or_else(|| lines(text).last())?;
            Some(line.chars().take(LINE).collect::<String>())
        };
        let told = files.iter().map(|[then, since]| {
            let several = then.iter().filter(|_| texts.len() > 1);
            let line =
                several.filter_map(|(name, text)| Some(((*name).clone(), own(text)?.into())));
            let same = since.iter().filter_map(|(name, text)| {
                Some(((*name).clone(), shared(then.get(name)?, text).into()))
            });
            (line.collect(), same.collect())
        });
        told.collect()
    }

    /// The columns of each table as the program has them, such as `due: Date?`.
    fn columns(&self) -> Value {
        let tables = self.program.tables.iter();
        let tables = tables.map(|(table, fields)| {
            let columns = fields
                .iter()
                .filter(|(name, _)| name != crate::language::RUN)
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
        if let Some(from) = stamp.note.from {
            item["from"] = json!(from);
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
        let era = self.app_at(app, after);
        let decision = event.decided().map(Cow::into_owned);
        let decision = decision.or(draft.map(|it| it.decision()));
        if let Some(decision) = decision {
            item["action"] = json!(decision.action);
            item["args"] = json!(era.in_short(&decision.action, &decision.args));
        }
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
        let who = era.program.uses_me.then(|| {
            let until = room.prefix(at.unwrap_or(head));
            until
                .ok()
                .and_then(|room| room.regular().map(str::to_owned))
                .unwrap_or_else(|| SOMEBODY.into())
        });
        let state = snapshot.state.at(clock.clone());
        let mut state = state.by(who.as_deref().map(Me::from));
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
        if let Some(who) = who {
            report["seen_by"] = json!(who);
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
                "action":decision.action,"args":era.in_short(&decision.action, &decision.args)})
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
        if let Ok(Some((action, args))) = self.tried(app, item) {
            told["action"] = json!(action);
            told["args"] = json!(args);
        }
        told
    }

    /// What somebody wanted when a rule or a mistake stopped them.
    fn tried(&self, app: &App, refusal: &refusals::Refusal) -> Result<Option<(String, Row)>> {
        let base = self.holding(&refusal.request.room, refusal.request.at)?;
        let base = base.snapshot(refusal.request.at)?;
        let era = self.app_at(app, base);
        let (choice, fields) = match &refusal.request.action {
            Operation::Choose { choice, fields } => (choice, fields),
            Operation::Call { action, args, .. } => {
                return Ok(Some((action.clone(), era.in_short(action, args))));
            }
            _ => return Ok(None),
        };
        let base = refusal.on(app, base);
        let page = era.screen(&base.state, refusal.actor.role, false)?;
        let decision = era.choose(&page, choice, fields)?.1;
        let args = era.in_short(&decision.action, &decision.args);
        Ok(Some((decision.action, args)))
    }
}
