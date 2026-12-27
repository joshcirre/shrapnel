//! Actions and functions that somebody calls by their name, from a terminal or
//! with a request. No page offers them. What may be called says so itself, with
//! `pub(cli)` or `pub(http)`.
use super::*;
use crate::{
    language::{Definition, Fields, Kind},
    runtime::{Field, TERMINAL},
};
use serde_json::Map;

/// Where a call comes from. It is on record, because a terminal has more room,
/// and a replay has to have the same.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Through {
    Cli,
    /// A device, a script or an agent, with a request.
    #[default]
    Http,
    /// The host itself, with what a model or a service said.
    Answer,
}

impl Through {
    pub fn channel(self) -> &'static str {
        match self {
            Self::Cli => TERMINAL,
            Self::Http => "http",
            Self::Answer => crate::language::ANSWER,
        }
    }
}

/// The most that somebody can give a call from a terminal, in bytes. All of it
/// is stored, unless it was a question.
pub const MAX_CALL: usize = 64 << 20;

/// What somebody calls, and with what.
pub(super) struct Wanted {
    pub room: String,
    pub name: String,
    pub args: Row,
    pub id: Option<String>,
    pub through: Through,
}

/// `code: Text, day: Date?`
fn listed(fields: &Fields) -> String {
    let fields = fields
        .iter()
        .map(|(name, kind)| format!("{name}: {kind:?}"));
    fields.collect::<Vec<_>>().join(", ")
}

/// `a, b and c`
pub fn named(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [all @ .., last] => format!("{} and {last}", all.join(", ")),
    }
}

fn wrong(message: String) -> anyhow::Error {
    problem(400, "bad_call", message)
}

/// Somebody gave more than it takes.
pub const EXTRA: &str = "unknown_value";

/// `, not 21.5`, for a value of another kind, and what makes a number fit.
pub fn instead(kind: &Kind, given: &Value) -> String {
    const LONG: usize = 60;
    const MOST: i64 = 9_007_199_254_740_991;
    let word = given
        .as_str()
        .map_or_else(|| given.to_string(), str::to_owned);
    let large = |number: i128| number.unsigned_abs() > MOST as u128;
    let close = match kind.inner() {
        Kind::Int if word.parse().is_ok_and(large) => " up to 9007199254740991",
        Kind::Int if given.is_number() => ". A Text can take it, for `read_decimal(…, 1)`",
        Kind::Int if word.contains(['.', ',']) => ", such as 1250 for 12.50",
        _ => "",
    };
    let mut given = given.to_string();
    if let Some((end, _)) = given.char_indices().nth(LONG) {
        given.replace_range(end.., "…");
    }
    format!("{close}, not {given}")
}

impl Program {
    /// Where a drill calls this from. In a terminal it is the person at the
    /// page, so they can take it back.
    pub(super) fn drilled_from(&self, name: &str) -> Through {
        let mut from = [Through::Answer, Through::Cli].into_iter();
        from.find(|from| self.takes(*from, name).is_some())
            .unwrap_or(Through::Http)
    }

    /// What this takes, if somebody can call it from there.
    pub fn takes(&self, through: Through, name: &str) -> Option<&Fields> {
        let open = self.calls(through.channel()).any(|known| known == name);
        let action = self.actions.get(name).map(|action| &action.params);
        action
            .or_else(|| Some(&self.functions.get(name)?.params))
            .filter(|_| open)
    }

    /// The same, or else why not.
    pub fn callable_as(&self, through: Through, name: &str) -> Result<&Fields> {
        self.takes(through, name).ok_or_else(|| {
            let channel = through.channel();
            let names: Vec<_> = self.calls(channel).cloned().collect();
            let own = self.actions.contains_key(name) || self.functions.contains_key(name);
            let has = match names.as_slice() {
                [] => format!("Nothing in this app has `pub({channel})`."),
                names => format!("It has {}.", named(names)),
            };
            problem(
                404,
                "unknown_call",
                match own {
                    true => {
                        format!("{name} has no `pub({channel})`, so nobody can call it here. {has}")
                    }
                    false if name.is_empty() => format!("Write the name of what to call. {has}"),
                    false => format!("There is no {name} to call. {has}"),
                },
            )
        })
    }

    /// The same values in full: one that can be missing is none. With `extra`,
    /// nobody minds what it doesn't take.
    pub fn complete(&self, name: &str, params: &Fields, args: Row, extra: bool) -> Result<Row> {
        let args = args.into_iter().collect();
        let args = self.each("", name, params, args, extra)?;
        Ok(args.into_iter().collect())
    }

    /// The parameters of a call, or the fields of a struct in it. `place` is
    /// where the struct stands, such as `readings[1]`.
    fn each(
        &self,
        place: &str,
        name: &str,
        fields: &Fields,
        mut given: Map<String, Value>,
        extra: bool,
    ) -> Result<Map<String, Value>> {
        let takes = || match fields.is_empty() {
            true => format!("{name} takes nothing."),
            false => format!("{name} takes {}.", listed(fields)),
        };
        let known = |key: &String| fields.iter().any(|(field, _)| field == key);
        if let Some(other) = given.keys().find(|key| !extra && !known(key)) {
            let message = format!("{name} has no {other}. {}", takes());
            return Err(problem(400, EXTRA, message));
        }
        let each = fields.iter().map(|(field, kind)| {
            let place = match place {
                "" => field.clone(),
                place => format!("{place}.{field}"),
            };
            let value = match given.remove(field) {
                None if kind.optional() => Value::Null,
                None => return Err(wrong(format!("{place} is missing. {}", takes()))),
                Some(value) => self.full(&place, kind, value, extra)?,
            };
            Ok((field.clone(), value))
        });
        each.collect()
    }

    fn full(&self, place: &str, kind: &Kind, value: Value, extra: bool) -> Result<Value> {
        match (kind.inner(), self.fields(kind), value) {
            (Kind::Vector(kind), _, Value::Array(items)) => {
                let items = items.into_iter().enumerate();
                let full = |(at, item)| self.full(&format!("{place}[{at}]"), kind, item, extra);
                items.map(full).collect()
            }
            (_, Some(fields), Value::Object(given)) => {
                Ok(self.each(place, place, fields, given, extra)?.into())
            }
            (_, _, value) if kind.accepts(self, &value) => Ok(value),
            // A sensor sends 21.5, and there are no such numbers here.
            (Kind::Text, _, Value::Number(number)) => Ok(number.to_string().into()),
            (_, _, value) => {
                let expects = self.expects(kind);
                Err(wrong(format!(
                    "{place} {expects}{}.",
                    instead(kind, &value)
                )))
            }
        }
    }

    /// What a struct has in it.
    pub(super) fn fields(&self, kind: &Kind) -> Option<&Fields> {
        match kind.inner() {
            Kind::Named(name) => match &self.types[name] {
                Definition::Struct(fields) => Some(fields),
                Definition::Enum(_) => None,
            },
            _ => None,
        }
    }

    /// `is a day, such as 2026-07-31`, for a value that is something else.
    pub fn expects(&self, kind: &Kind) -> String {
        match kind {
            Kind::Text => "is a text".into(),
            Kind::Int | Kind::Revision => "is a whole number".into(),
            Kind::Bool => "is true or false".into(),
            Kind::Date => "is a day, such as 2026-07-31".into(),
            Kind::Time => "is a time, such as 14:05".into(),
            Kind::DateTime => "is a day and a time, such as 2026-07-31T14:05:00".into(),
            Kind::Optional(kind) => self.expects(kind),
            Kind::Vector(kind) => format!("is a list, where each {}", self.expects(kind)),
            Kind::Row(_) | Kind::Tally(_) | Kind::Nothing => "can't be given".into(),
            Kind::Named(name) => match (&self.types[name], self.variants.get(name)) {
                (Definition::Enum(_), Some(words)) => format!("is one of {}", words.join(", ")),
                (Definition::Struct(fields), _) => {
                    format!("is an object with {}", listed(fields))
                }
                _ => format!("is one of {name}"),
            },
        }
    }

    /// A function that somebody calls. Any other name is an action.
    pub(super) fn asks(&self, name: &str) -> bool {
        self.questions.contains_key(name)
    }
}

#[cfg(feature = "native")]
impl Image {
    /// Ask a function of a program that keeps nothing, so it needs no file.
    /// None if this is no function.
    pub fn asks(
        &self,
        actor: &Actor,
        name: &str,
        request: Request,
        clock: &Clock,
    ) -> Result<Option<Reply>> {
        let app = self.still()?;
        if !app.program.asks(name) {
            return Ok(None);
        }
        let mut journal = Journal::new(&app);
        let journal = journal.at(Some(clock.clone()));
        Ok(Some(journal.dispatch(&app, actor, request, |_| Ok(()))))
    }
}

impl App {
    /// Who may call something from there. A replay asks this again.
    pub(super) fn may_call(&self, actor: &Actor, through: Through, name: &str) -> Result<()> {
        self.program.callable_as(through, name)?;
        ensure!(
            through != Through::Cli || actor.role == Role::Reviewer,
            "Only the person at the terminal can call it like that."
        );
        Ok(())
    }

    /// The lines of a mistake in the program. Only who has the program sees
    /// them.
    pub(super) fn tripped(&self, error: &anyhow::Error) -> Option<Value> {
        #[cfg(feature = "native")]
        if let Some(halt) = error.downcast_ref::<crate::runtime::Halt>()
            && !halt.rule
        {
            return Some(json!(self.place(halt).ok()?));
        }
        let _ = error;
        None
    }

    /// What it takes, as if it was a form.
    pub(super) fn form(&self, name: &str) -> Option<Choice> {
        let program = &self.program;
        let action = program.actions.get(name).map(|action| &action.params);
        let params = action.or_else(|| Some(&program.functions.get(name)?.params))?;
        let fields = params.iter().map(|(name, kind)| {
            let own = match kind.inner() {
                Kind::Named(own) => own.as_str(),
                _ => "",
            };
            Field {
                name: name.clone(),
                label: name.clone(),
                kind: kind.clone(),
                options: program.variants.get(own).cloned().unwrap_or_default(),
                names: program.names.get(own).cloned().unwrap_or_default(),
                default: None,
                optional: kind.optional(),
                decimals: None,
                lines: None,
                choices: None,
                file: vec![],
                moves: false,
                suggest: None,
            }
        });
        let decision = Decision {
            action: name.to_owned(),
            args: Row::new(),
        };
        Some(Choice {
            label: name.to_owned(),
            detail: None,
            decision,
            fields: fields.collect(),
            confirm: None,
            tone: None,
            primary: false,
            timed: Names::new(),
            dated: Names::new(),
            shifts: false,
        })
    }

    /// `project: acme · note: fix the door`, for the history.
    pub(super) fn given(&self, name: &str, args: &Row) -> Option<String> {
        const MOST: usize = 6;
        let form = self.form(name)?;
        let said = form.fields.iter().filter_map(|field| {
            let text = field.says(args.get(&field.name)?)?;
            Some(format!("{}: {text}", field.label))
        });
        let mut said: Vec<_> = said.collect();
        if said.len() > MOST {
            said.truncate(MOST);
            said.push("…".into());
        }
        (!said.is_empty()).then(|| said.join(" · "))
    }
}

/// Something that a fuse waits for, which a model or a service can answer.
pub struct Asked {
    pub room: String,
    /// The table and the action for it, such as `assign.suggest`.
    pub name: String,
    pub id: i64,
    /// Its arguments, what the program tells a model, and the shape of a reply.
    pub request: Value,
    /// Who started it, in a program where that matters.
    pub by: Option<String>,
}

impl Journal {
    /// What waits for a model or a service in each room, the oldest first.
    #[cfg(feature = "native")]
    pub(super) fn asked(&self, app: &App) -> Vec<Asked> {
        let program = &app.program;
        let mut found = vec![];
        for (room, frames) in &self.rooms {
            let Some(last) = frames.frames.last() else {
                continue;
            };
            for name in program.calls(crate::language::ANSWER) {
                for (id, row) in last.state.get(name).into_iter().flatten() {
                    let run = row.fields.get(crate::language::RUN);
                    let run = run.and_then(|run| serde_json::from_str(run.as_str()?).ok());
                    let Some(run): Option<Value> = run else {
                        continue;
                    };
                    let mut request = json!({"room":room, "name":name, "id":id});
                    for key in ["instruction", "binding", "args", "schema"] {
                        if let Some(value) = run["asked"].get(key) {
                            request[key] = value.clone();
                        }
                    }
                    found.push(Asked {
                        room: room.clone(),
                        name: name.clone(),
                        id: *id,
                        request,
                        by: run["by"].as_str().map(str::to_owned),
                    });
                }
            }
        }
        found
    }

    /// Do what somebody called, on the rows of now, or answer their question.
    pub(super) fn call(
        &mut self,
        app: &App,
        actor: &Actor,
        wanted: Wanted,
        clock: Option<&Clock>,
        save: impl FnOnce(&Event) -> Result<()>,
    ) -> Result<Value> {
        let Wanted {
            room,
            name,
            args,
            id,
            through,
        } = wanted;
        let params = app.program.callable_as(through, &name)?;
        app.may_call(actor, through, &name)?;
        let args = app.program.complete(&name, params, args, false)?;
        if app.program.asks(&name) {
            let (said, gives) = self.question(app, actor, (&room, &name), &args, through, clock)?;
            self.gives = Some(gives.clone());
            return Ok(json!({"ok":true,"said":said,"gives":gives}));
        }
        let at = self.room(&room)?.revision();
        let action = Operation::Call {
            through,
            action: name,
            args,
        };
        let id = match id {
            Some(id) if valid_name(&id) => id,
            Some(_) => return Err(wrong(ODD_ID.into())),
            // Nobody sends it again, so it only has to be one of a kind.
            None => {
                let hash = digest(&(self.last_hash(app), &actor.id, &room, at))?;
                format!("call-{}", &hash[..40])
            }
        };
        let input = Mutation {
            room,
            at,
            id,
            action,
            offer: None,
        };
        let receipt = self.change(app, actor, &input, clock, save)?;
        let mut answer = json!({"ok":true,"said":[]});
        for key in ["said", "gives", "id", "revision", "reused"] {
            if let Some(value) = receipt
                .get(key)
                .filter(|value| **value != false || key == "gives")
            {
                answer[key] = value.clone();
            }
        }
        Ok(answer)
    }

    /// Ask a function. Nobody keeps what it was asked.
    fn question(
        &self,
        app: &App,
        actor: &Actor,
        (room, name): (&str, &str),
        args: &Row,
        through: Through,
        clock: Option<&Clock>,
    ) -> Result<(Vec<String>, Value)> {
        let room = self.room(room)?;
        let clock = app.when(clock)?;
        let mut state = room
            .snapshot(room.revision())?
            .at(clock.as_ref(), app.who(&actor.id))
            .state
            .clone();
        state.limited = self.limited;
        let allowed = (&app.grants, through.channel());
        let (gives, _, said) = app.program.answer(name, args, &state, allowed, None)?;
        Ok((said, gives))
    }

    /// What a call said and gave back, worked out once more. Somebody can ask
    /// again after a lost reply, when others went on long ago.
    pub(super) fn once_more(
        &self,
        app: &App,
        event: &Event,
    ) -> Option<(Vec<String>, Option<Value>)> {
        let input = &event.request;
        let base = self.holding(&input.room, input.at).ok()?;
        let base = base.snapshot(input.at).ok()?;
        let era = self.app_at(app, base);
        let base = base.at(event.clock.as_ref(), app.who(&event.actor.id));
        let made = era.attempt_on(&event.actor, input, &base, None).ok()?;
        Some((made.said, made.gives))
    }
}
