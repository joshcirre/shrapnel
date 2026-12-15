use crate::language::{Assignments, Expr, Fields, Kind, Names, Program, Step};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub type Row = BTreeMap<String, Value>;
pub type State = BTreeMap<String, BTreeMap<i64, Record>>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    // A change keeps its identity when accepted on main. Versions are opaque.
    pub version: i64,
    pub fields: Row,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Call {
    pub channel: String,
    pub action: String,
    pub args: Row,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Effect {
    pub effect: String,
    pub args: Row,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Observation {
    pub table: String,
    pub id: i64,
    pub version: Option<i64>,
    pub before: Option<Row>,
    pub after: Option<Row>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub call: Call,
    pub records: Vec<Observation>,
    pub effects: Vec<Effect>,
}

fn validate(fields: &Fields, data: &Row) -> Result<()> {
    for (key, ty) in fields {
        let v = data.get(key).with_context(|| format!("Missing {key}"))?;
        ensure!(ty.accepts(v), "Expected {key} to be {ty:?}");
    }
    for key in data.keys() {
        ensure!(
            fields.iter().any(|(n, _)| n == key),
            "Unexpected field {key}"
        );
    }
    Ok(())
}

impl Expr {
    fn eval(&self, vars: &Row) -> Value {
        match self {
            Self::Value(v) => v.clone(),
            Self::Ref(key) => vars[key].clone(),
            Self::Compare(a, eq, b) => Value::Bool((a.eval(vars) == b.eval(vars)) == *eq),
            Self::Template(parts) => Value::String(
                parts
                    .iter()
                    .map(|p| match p.eval(vars) {
                        Value::String(s) => s,
                        v => v.to_string(),
                    })
                    .collect(),
            ),
        }
    }
}

fn values(args: &Assignments, vars: &Row) -> Row {
    args.iter()
        .map(|(name, e)| (name.clone(), e.eval(vars)))
        .collect()
}

impl Program {
    pub fn seed(&self, source: &str) -> Result<State> {
        let mut rows: BTreeMap<String, Vec<Row>> = serde_json::from_str(source)?;
        let mut state = State::new();
        for (table, fields) in &self.tables {
            let mut items = BTreeMap::new();
            for row in rows.remove(table).unwrap_or_default() {
                validate(fields, &row).with_context(|| format!("Invalid {table} seed"))?;
                let id = row["id"].as_i64().unwrap();
                ensure!(
                    items
                        .insert(
                            id,
                            Record {
                                version: 1,
                                fields: row
                            }
                        )
                        .is_none(),
                    "Duplicate {table} ID {id}"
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
            .collect()
    }

    pub fn tools(&self, grants: &Names) -> Vec<Value> {
        self.actions.iter().filter(|(_,a)|a.channels.contains("agent") && a.needs.is_subset(grants)).map(|(name,a)|{
            let properties:Row=a.params.iter().map(|(k,t)|{
                let ty=match t {Kind::Int=>"integer",Kind::Bool=>"boolean",Kind::Text=>"string"};
                (k.clone(),json!({"type":ty}))
            }).collect();
            json!({"name":name, "needs":a.needs, "inputSchema":{
                "type":"object","properties":properties,"required":properties.keys().collect::<Vec<_>>(),"additionalProperties":false
            }})
        }).collect()
    }

    // All edits live in a copy until the host commits both state and intents.
    pub fn plan(
        &self,
        state: &State,
        version: i64,
        call: Call,
        grants: &Names,
    ) -> Result<(State, Entry)> {
        let action = self
            .actions
            .get(&call.action)
            .with_context(|| format!("Unknown action {}", call.action))?;
        ensure!(
            action.channels.contains(&call.channel),
            "{} unavailable through {}",
            call.action,
            call.channel
        );
        for need in &action.needs {
            ensure!(grants.contains(need), "Missing grant {need}");
        }
        validate(&action.params, &call.args)?;
        let mut vars = call.args.clone();
        let mut next = state.clone();
        let mut seen = std::collections::BTreeSet::new();
        let mut effects = vec![];
        for step in &action.body {
            match step {
                Step::Get(binding, table, key) => {
                    let id = key.eval(&vars).as_i64().unwrap();
                    let record = next[table]
                        .get(&id)
                        .with_context(|| format!("Missing {table} #{id}"))?;
                    seen.insert((table, id));
                    vars.extend(
                        record
                            .fields
                            .iter()
                            .map(|(k, v)| (format!("{binding}.{k}"), v.clone())),
                    );
                }
                Step::Require(predicate, message) => {
                    ensure!(
                        predicate.eval(&vars) == true,
                        "{}",
                        message.eval(&vars).as_str().unwrap()
                    );
                }
                Step::Emit(effect, args) => {
                    effects.push(Effect {
                        effect: effect.clone(),
                        args: values(args, &vars),
                    });
                }
                Step::Update(table, key, assignments) => {
                    let id = key.eval(&vars).as_i64().unwrap();
                    let record = next
                        .get_mut(table)
                        .unwrap()
                        .get_mut(&id)
                        .with_context(|| format!("Missing {table} #{id}"))?;
                    seen.insert((table, id));
                    record.version = version;
                    record.fields.extend(values(assignments, &vars));
                }
                Step::Insert(table, assignments) => {
                    let fields = values(assignments, &vars);
                    let id = fields["id"].as_i64().unwrap();
                    seen.insert((table, id));
                    let record = Record { version, fields };
                    ensure!(
                        next.get_mut(table).unwrap().insert(id, record).is_none(),
                        "{table} #{id} already exists"
                    );
                }
            }
        }
        // Capture reads as well as writes, including the absence of an inserted key.
        let records = seen
            .into_iter()
            .map(|(table, id)| {
                let old = state[table].get(&id);
                let new = &next[table][&id];
                Observation {
                    table: table.clone(),
                    id,
                    version: old.map(|r| r.version),
                    before: old.map(|r| r.fields.clone()),
                    after: (new.version == version).then(|| new.fields.clone()),
                }
            })
            .collect();
        Ok((
            next,
            Entry {
                call,
                records,
                effects,
            },
        ))
    }
}
