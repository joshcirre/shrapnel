use crate::language::{Definition, Expr, Fields, Kind, Names, Program, Step};
use anyhow::{Context, Result, ensure};
pub(crate) mod calendar;
mod cells;
pub(crate) mod csv;
mod halt;
mod machine;
mod sorted;
pub(crate) mod state;
mod trace;
pub use cells::Cells;
use cells::{Column, Columns};
pub(crate) use cells::{same, tag};
pub use halt::Halt;
#[cfg(feature = "native")]
pub(crate) use halt::{Act, Again};
#[cfg(feature = "sessions")]
pub(crate) use halt::{HEAVY, lifted, too_much};
#[cfg(feature = "sessions")]
pub(crate) use machine::TERMINAL;
pub(crate) use machine::screen::Drawing;
#[cfg(feature = "native")]
pub(crate) use machine::screen::length;
pub use machine::screen::{Choice, Decision, Field, Listed, Projection};
#[cfg(feature = "sessions")]
pub(crate) use machine::screen::{both_ends, in_short};
#[cfg(feature = "native")]
pub(crate) use machine::{BUDGET, room_on};
pub use machine::{File, before, decimal, measured};
pub(crate) use machine::{Files, NO_CLOCK, NOBODY, fits_a_name, weight};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
pub use state::{Clock, State, Table};
use std::{collections::BTreeMap, sync::Arc};
pub(crate) use trace::{Meter, Trace};
#[cfg(feature = "native")]
pub(crate) use trace::{Spent, Tally};

pub type Row = BTreeMap<String, Value>;

/// What `me()` is where only one person uses an app.
pub const YOU: &str = "You";

/// A value the way somebody would type it in a program.
pub fn written(value: &Value) -> String {
    let list = |items: Vec<String>| items.join(", ");
    match value {
        Value::Null => "none".into(),
        Value::String(text) => {
            calendar::typed(text).map_or_else(|| value.to_string(), str::to_owned)
        }
        Value::Array(items) => format!("[{}]", list(items.iter().map(written).collect())),
        Value::Object(fields) if !fields.is_empty() => {
            let fields = fields.iter();
            let fields = fields.map(|(name, value)| format!("{name}: {}", written(value)));
            format!("{{ {} }}", list(fields.collect()))
        }
        _ => value.to_string(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    // A change keeps its identity when accepted on main. Versions are opaque.
    pub version: i64,
    pub fields: Arc<Cells>,
}

impl Record {
    /// History, read observations and forks can share a record's values.
    /// A writer pays for a copy only when another snapshot needs the old row.
    pub fn fields_mut(&mut self) -> &mut Cells {
        Arc::make_mut(&mut self.fields)
    }

    /// Rows of one table have the names of their columns only once.
    fn share(&mut self, other: &Self) {
        if let Some(fields) = Arc::get_mut(&mut self.fields) {
            fields.share(&other.fields);
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Call {
    pub channel: String,
    pub action: String,
    pub args: Row,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Effect {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub preview: bool,
    pub effect: String,
    pub args: Row,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Observation {
    pub table: String,
    pub id: i64,
    pub version: Option<i64>,
    pub before: Option<Arc<Cells>>,
    /// What it wrote. A row that was only read has nothing here.
    pub after: Option<Arc<Cells>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
}

impl Observation {
    pub fn wrote(&self) -> bool {
        self.after.is_some() || self.deleted
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub call: Call,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<Answer>,
    /// A scan also depends on which rows existed, even for an empty table.
    /// Row observations cover changes and removals. Size covers insertions.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub table_sizes: BTreeMap<String, usize>,
    pub records: Vec<Observation>,
    pub effects: Vec<Effect>,
    /// When it ran, for a program that asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<Clock>,
}

impl Entry {
    pub(crate) fn check_version(
        live: &State,
        table: &str,
        id: i64,
        version: Option<i64>,
    ) -> Result<()> {
        let found = live[table].get(&id).map(|r| r.version);
        ensure!(
            version.is_some() || found.is_none(),
            "{table} #{id} changed since the proposal, because somebody added it. Propose this again."
        );
        ensure!(
            found == version,
            "{table} #{id} changed since the proposal. Review the latest record."
        );
        Ok(())
    }

    /// Authoritative observations shared by durable workspaces and sessions.
    /// Returning to the same value at a later revision still invalidates the read.
    pub fn check_observations(&self, live: &State) -> Result<()> {
        self.check_table_sizes(live)?;
        for read in &self.records {
            Self::check_version(live, &read.table, read.id, read.version)?;
        }
        Ok(())
    }

    pub fn check_table_sizes(&self, live: &State) -> Result<()> {
        for (table, expected) in &self.table_sizes {
            let actual = live[table].size();
            ensure!(
                actual == *expected,
                "Table {table} changed from {expected} to {actual} rows. Review the updated set."
            );
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Wait {
    pub step: usize,
    pub effect: String,
    pub provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instruction: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding: Option<String>,
    pub args: Row,
    pub schema: Value,
}

impl Wait {
    /// Only explicit observations can be reused outside their original host.
    /// Replay also checks the entire request against the compiled program.
    pub fn portable(&self) -> bool {
        self.provider == "model" || (self.provider == "read" && self.binding.is_some())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Answer {
    pub request: Wait,
    pub value: Value,
}

pub struct Execution {
    pub state: State,
    pub entry: Entry,
    pub wait: Option<Wait>,
    /// For the person who did this, right away. No journal has it.
    pub said: Vec<String>,
    /// How many steps it took.
    pub steps: usize,
    /// What it gives back to whoever called it by its name. The same goes for
    /// that.
    pub gives: Option<Value>,
}

/// An answer to a decision, with what the program says about it.
pub(crate) fn saying(mut answer: Value, said: &[String]) -> Value {
    if !said.is_empty() {
        answer["said"] = said.into();
    }
    answer
}

/// A failure the program declares and raises by name, and where it did.
#[derive(Debug)]
pub struct Failure(pub String, pub(crate) Box<Halt>);
impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}
impl std::error::Error for Failure {}

impl Kind {
    pub fn accepts(&self, p: &Program, v: &Value) -> bool {
        match self {
            Self::Int => v
                .as_i64()
                .is_some_and(|i| i.unsigned_abs() <= 9_007_199_254_740_991),
            Self::Revision => v
                .as_u64()
                .is_some_and(|i| (1..=9_007_199_254_740_991).contains(&i)),
            Self::Text => v.is_string(),
            Self::Bool => v.is_boolean(),
            Self::Date => v.as_str().and_then(calendar::read_date).is_some(),
            Self::Time => v.as_str().and_then(calendar::read_time).is_some(),
            Self::DateTime => v.as_str().and_then(calendar::read_moment).is_some(),
            Self::Optional(kind) => v.is_null() || kind.accepts(p, v),
            Self::Nothing => v.is_null(),
            Self::Vector(ty) => v
                .as_array()
                .is_some_and(|a| a.iter().all(|item| ty.accepts(p, item))),
            Self::Row(table) => v.as_object().is_some_and(|row| {
                let mut columns = p.tables[table].iter();
                columns.all(|(name, kind)| row.get(name).is_some_and(|it| kind.accepts(p, it)))
            }),
            Self::Tally(fields) => v.as_object().is_some_and(|one| {
                let mut fields = fields.iter();
                fields.all(|(name, kind)| one.get(name).is_some_and(|it| kind.accepts(p, it)))
            }),
            Self::Named(name) => match &p.types[name] {
                Definition::Enum(names) => v.as_str().is_some_and(|n| names.contains(n)),
                Definition::Struct(fields) => v.as_object().is_some_and(|o| {
                    o.len() == fields.len()
                        && fields
                            .iter()
                            .all(|(k, t)| o.get(k).is_some_and(|val| t.accepts(p, val)))
                }),
            },
        }
    }

    pub fn schema(&self, p: &Program) -> Value {
        match self {
            Self::Int => {
                json!({"type":"integer","minimum":-9007199254740991_i64,"maximum":9007199254740991_i64})
            }
            Self::Revision => {
                json!({"type":"integer","minimum":1,"maximum":9007199254740991_i64,"description":"An opaque row revision"})
            }
            Self::Text => json!({"type":"string"}),
            Self::Bool => json!({"type":"boolean"}),
            Self::Date => json!({"type":"string","format":"date"}),
            Self::Time => {
                json!({"type":"string","pattern":r"^\d{2}:\d{2}$","description":"A time of day, such as 14:05"})
            }
            Self::DateTime => {
                json!({"type":"string","pattern":r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}$","description":"A date and a time of day where the person is, such as 2026-07-31T14:05:00"})
            }
            Self::Optional(kind) => json!({"anyOf":[kind.schema(p),{"type":"null"}]}),
            Self::Nothing => json!({"type":"null"}),
            Self::Vector(t) => json!({"type":"array","items":t.schema(p)}),
            Self::Row(table) => p.schema(&p.tables[table]),
            Self::Tally(fields) => p.schema(fields),
            Self::Named(n) => match &p.types[n] {
                Definition::Enum(names) => json!({"type":"string","enum":names}),
                Definition::Struct(fields) => p.schema(fields),
            },
        }
    }
}

impl Program {
    pub fn schema(&self, fields: &Fields) -> Value {
        let properties: Row = fields
            .iter()
            .map(|(k, t)| (k.clone(), t.schema(self)))
            .collect();
        json!({"type":"object","properties":properties,"required":properties.keys().collect::<Vec<_>>(),"additionalProperties":false})
    }
    pub(crate) fn validate(&self, fields: &Fields, data: &impl Columns) -> Result<()> {
        for (key, ty) in fields {
            let empty = matches!(ty, Kind::Optional(_));
            let v = data.cell(key).with_context(|| {
                let hint = if empty {
                    ". Write null if there is none"
                } else {
                    ""
                };
                format!("Missing {key}{hint}")
            })?;
            let sample = match ty.inner() {
                Kind::Date => ", such as 2026-07-31",
                Kind::Time => ", such as 14:05",
                Kind::DateTime => ", such as 2026-07-31T14:05:00",
                _ => "",
            };
            ensure!(ty.accepts(self, v), "Expected {key} to be {ty:?}{sample}");
        }
        for key in data.columns() {
            ensure!(
                fields.iter().any(|(n, _)| n == key),
                "Unexpected field {key}"
            );
        }
        Ok(())
    }

    pub fn provider(&self, name: &str) -> &str {
        self.providers
            .get(name)
            .map(String::as_str)
            .unwrap_or_else(|| {
                if self.outputs.contains_key(name) {
                    "manual"
                } else {
                    "outbox"
                }
            })
    }

    pub fn tools(&self, grants: &Names) -> Vec<Value> {
        self.actions.iter().filter(|(_,a)|a.channels.contains("agent") && a.needs.is_subset(grants)).map(|(name,a)|{
            json!({"name":name,"needs":a.needs,"fails":a.fails,"workflow":a.workflow,"proposal":a.proposal,"inputSchema":self.schema(&a.params)})
        }).collect()
    }

    pub fn plan(
        &self,
        state: &State,
        version: i64,
        call: Call,
        grants: &Names,
    ) -> Result<(State, Entry)> {
        let attempt = self.execute(state, version, call, grants, &[])?;
        ensure!(
            attempt.wait.is_none(),
            "Use a workflow run to save this wait"
        );
        Ok((attempt.state, attempt.entry))
    }

    pub fn seed(&self, source: &str) -> Result<State> {
        let mut rows: BTreeMap<String, Vec<Row>> = serde_json::from_str(source)?;
        let mut state = State::new();
        for (table, fields) in &self.tables {
            let mut items = Table::new_sync();
            let mut last = None;
            let defaults = self.defaults.get(table);
            for mut row in rows.remove(table).unwrap_or_default() {
                // Not a row: every row has an ID. The table goes on from here.
                if let (1, Some(id)) = (row.len(), row.get(state::LAST)) {
                    last = Some(id.as_i64().context("The last ID of a table is a number")?);
                    continue;
                }
                for (column, value) in defaults.into_iter().flatten() {
                    row.entry(column.clone()).or_insert_with(|| value.clone());
                }
                for (column, _) in fields.iter().filter(|(_, kind)| kind.optional()) {
                    row.entry(column.clone()).or_insert(Value::Null);
                }
                self.validate(fields, &row)
                    .with_context(|| format!("Invalid {table} seed"))?;
                let id = row["id"].as_i64().unwrap();
                ensure!(!items.contains_key(&id), "Duplicate {table} ID {id}");
                items.insert_mut(
                    id,
                    Record {
                        version: 1,
                        fields: Arc::new(row.into()),
                    },
                );
            }
            items.resume(last);
            state.insert(table.clone(), items);
        }
        ensure!(
            rows.is_empty(),
            "Unexpected tables in seed {:?}",
            rows.keys()
        );
        state.me = self.uses_me.then(|| YOU.into());
        Ok(state)
    }

    pub fn grants(&self) -> Names {
        let questions = self.questions.keys();
        self.actions
            .values()
            .flat_map(|a| a.needs.iter().cloned())
            .chain(self.screen.iter().flat_map(|s| s.needs.iter().cloned()))
            .chain(questions.flat_map(|name| self.functions[name].needs.iter().cloned()))
            .collect()
    }
}
