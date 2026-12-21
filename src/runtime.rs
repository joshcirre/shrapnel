use crate::language::{Definition, Expr, Fields, Kind, Names, Program, Step};
use anyhow::{Context, Result, ensure};
mod halt;
mod machine;
mod trace;
#[cfg(feature = "sessions")]
pub(crate) use halt::EXHAUSTED;
pub use halt::Halt;
pub use machine::screen::{Choice, Decision, Field, Projection};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc};
#[cfg(feature = "native")]
pub(crate) use trace::Tally;
pub(crate) use trace::Trace;

pub type Row = BTreeMap<String, Value>;
// Retain the original sorted, JSON-compatible tables. Snapshots share
// unchanged nodes, so a one-row edit only copies its search path.
pub type Table = rpds::RedBlackTreeMapSync<i64, Record>;
pub type State = BTreeMap<String, Table>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    // A change keeps its identity when accepted on main. Versions are opaque.
    pub version: i64,
    pub fields: Arc<Row>,
}

impl Record {
    /// History, read observations and forks can share a record's values.
    /// A writer pays for a copy only when another snapshot needs the old row.
    pub fn fields_mut(&mut self) -> &mut Row {
        Arc::make_mut(&mut self.fields)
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
    pub before: Option<Arc<Row>>,
    pub after: Option<Arc<Row>>,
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
}

impl Entry {
    pub(crate) fn check_version(
        live: &State,
        table: &str,
        id: i64,
        version: Option<i64>,
    ) -> Result<()> {
        ensure!(
            live[table].get(&id).map(|r| r.version) == version,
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
            Self::Vector(ty) => v
                .as_array()
                .is_some_and(|a| a.iter().all(|item| ty.accepts(p, item))),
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
            Self::Vector(t) => json!({"type":"array","items":t.schema(p)}),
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
    pub(crate) fn validate(&self, fields: &Fields, data: &Row) -> Result<()> {
        for (key, ty) in fields {
            let v = data.get(key).with_context(|| format!("Missing {key}"))?;
            ensure!(ty.accepts(self, v), "Expected {key} to be {ty:?}");
        }
        for key in data.keys() {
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
            for row in rows.remove(table).unwrap_or_default() {
                self.validate(fields, &row)
                    .with_context(|| format!("Invalid {table} seed"))?;
                let id = row["id"].as_i64().unwrap();
                ensure!(!items.contains_key(&id), "Duplicate {table} ID {id}");
                items.insert_mut(
                    id,
                    Record {
                        version: 1,
                        fields: row.into(),
                    },
                );
            }
            state.insert(table.clone(), items);
        }
        ensure!(
            rows.is_empty(),
            "Unexpected tables in seed {:?}",
            rows.keys()
        );
        Ok(state)
    }

    pub fn grants(&self) -> Names {
        self.actions
            .values()
            .flat_map(|a| a.needs.iter().cloned())
            .chain(self.screen.iter().flat_map(|s| s.needs.iter().cloned()))
            .collect()
    }
}
