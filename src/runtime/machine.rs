use super::*;
use crate::language::Assignments;
use anyhow::bail;
use std::collections::BTreeSet;

struct Machine<'a> {
    app: &'a Program,
    state: State,
    version: i64,
    seen: BTreeSet<(String, i64)>,
    effects: Vec<Effect>,
    answers: &'a [Answer],
    cursor: usize,
    budget: usize,
}

enum Flow {
    Next,
    Return(Value),
    Wait(Wait),
}

impl Machine<'_> {
    fn tick(&mut self) -> Result<()> {
        self.budget = self
            .budget
            .checked_sub(1)
            .context("Instruction budget exhausted")?;
        Ok(())
    }

    fn values(&mut self, args: &Assignments, vars: &Row) -> Result<Row> {
        args.iter()
            .map(|(k, e)| Ok((k.clone(), self.eval(e, vars)?)))
            .collect()
    }

    fn invoke(&mut self, name: &str, mut args: Row) -> Result<Value> {
        let f = &self.app.functions[name];
        match self.block(&f.body, &mut args)? {
            Flow::Return(v) => Ok(v),
            _ => bail!("Missing return in {name}"),
        }
    }

    fn eval(&mut self, e: &Expr, vars: &Row) -> Result<Value> {
        self.tick()?;
        Ok(match e {
            Expr::Value(v) => v.clone(),
            Expr::Ref(key) => {
                let mut path = key.as_str();
                let mut fields = vec![];
                while !vars.contains_key(path) {
                    let (root, field) = path
                        .rsplit_once('.')
                        .with_context(|| format!("Missing {key}"))?;
                    fields.push(field);
                    path = root;
                }
                let mut value = &vars[path];
                for part in fields.into_iter().rev() {
                    value = value.get(part).context("Missing field")?;
                }
                value.clone()
            }
            Expr::Compare(a, equal, b) => {
                ((self.eval(a, vars)? == self.eval(b, vars)?) == *equal).into()
            }
            Expr::Binary(a, op, b) => {
                let left = self.eval(a, vars)?;
                let right = self.eval(b, vars)?;
                if let (Some(a), Some(b)) = (left.as_str(), right.as_str()) {
                    ensure!(a.len() + b.len() <= 1_048_576, "Text limit exceeded");
                    format!("{a}{b}").into()
                } else {
                    let a = left.as_i64().context("Expected an integer")?;
                    let b = right.as_i64().context("Expected an integer")?;
                    match op.as_str() {
                        "<" => (a < b).into(),
                        ">" => (a > b).into(),
                        _ => {
                            let n: Value = if op == "+" { a + b } else { a - b }.into();
                            ensure!(Kind::Int.accepts(self.app, &n), "Integer out of range");
                            n
                        }
                    }
                }
            }
            Expr::Template(parts) => {
                let mut text = String::new();
                for part in parts {
                    match self.eval(part, vars)? {
                        Value::String(s) => text.push_str(&s),
                        v => text.push_str(&v.to_string()),
                    }
                    ensure!(text.len() <= 1_048_576, "Text limit exceeded");
                }
                text.into()
            }
            Expr::Invoke(name, args) => {
                let args = self.values(args, vars)?;
                self.invoke(name, args)?
            }
            Expr::Record(args) => json!(self.values(args, vars)?),
            Expr::List(items) => Value::Array(
                items
                    .iter()
                    .map(|i| self.eval(i, vars))
                    .collect::<Result<_>>()?,
            ),
            Expr::Join(list, separator) => {
                let items = self.eval(list, vars)?;
                let separator = self.eval(separator, vars)?;
                let mut result = String::new();
                for (i, item) in items
                    .as_array()
                    .context("Expected a Vec")?
                    .iter()
                    .enumerate()
                {
                    if i > 0 {
                        result.push_str(separator.as_str().context("Expected text")?);
                    }
                    result.push_str(item.as_str().context("Expected text")?);
                    ensure!(result.len() <= 1_048_576, "Text limit exceeded");
                }
                result.into()
            }
            Expr::Len(list) => self
                .eval(list, vars)?
                .as_array()
                .context("Expected vector")?
                .len()
                .into(),
        })
    }

    fn block(&mut self, steps: &[Step], vars: &mut Row) -> Result<Flow> {
        for step in steps {
            self.tick()?;
            match step {
                Step::Bind(name, expr) => {
                    let value = self.eval(expr, vars)?;
                    vars.insert(name.clone(), value);
                }
                Step::Fail(name) => return Err(Failure(name.clone()).into()),
                Step::Return(expr) => return Ok(Flow::Return(self.eval(expr, vars)?)),
                Step::If(condition, yes, no) => {
                    let branch = if self.eval(condition, vars)? == true {
                        yes
                    } else {
                        no
                    };
                    let flow = self.block(branch, &mut vars.clone())?;
                    if !matches!(flow, Flow::Next) {
                        return Ok(flow);
                    }
                }
                Step::For(name, items, body) => {
                    let Value::Array(values) = self.eval(items, vars)? else {
                        bail!("Expected a Vec")
                    };
                    for item in values {
                        self.tick()?;
                        let mut nested = vars.clone();
                        nested.insert(name.clone(), item);
                        let flow = self.block(body, &mut nested)?;
                        if !matches!(flow, Flow::Next) {
                            return Ok(flow);
                        }
                    }
                }
                Step::Get(binding, table, key) => {
                    let id = self.eval(key, vars)?.as_i64().context("Invalid row ID")?;
                    let record = self.state[table]
                        .get(&id)
                        .with_context(|| format!("Missing {table} #{id}"))?;
                    self.seen.insert((table.clone(), id));
                    vars.extend(
                        record
                            .fields
                            .iter()
                            .map(|(k, v)| (format!("{binding}.{k}"), v.clone())),
                    );
                }
                Step::Require(pred, message) => {
                    if self.eval(pred, vars)? != true {
                        bail!(
                            "{}",
                            self.eval(message, vars)?
                                .as_str()
                                .context("Expected text")?
                        )
                    }
                }
                Step::Await(binding, name, params) => {
                    let provider = self.app.provider(name);
                    ensure!(provider != "disabled", "{name} disabled by provider");
                    let args = self.values(params, vars)?;
                    let value = if matches!(provider, "manual" | "approval") {
                        let output = &self.app.outputs[name];
                        let request = Wait {
                            step: self.cursor + 1,
                            provider: provider.into(),
                            effect: name.clone(),
                            args,
                            schema: output.schema(self.app),
                        };
                        let Some(answer) = self.answers.get(self.cursor) else {
                            return Ok(Flow::Wait(request));
                        };
                        ensure!(
                            request == answer.request,
                            "Divergent replay at step {}",
                            request.step
                        );
                        ensure!(
                            output.accepts(self.app, &answer.value),
                            "Invalid reply to {name}"
                        );
                        self.cursor += 1;
                        if provider == "approval" && answer.value != true {
                            return Err(Failure("Approval.Denied".into()).into());
                        }
                        answer.value.clone()
                    } else {
                        self.invoke(provider, args)?
                    };
                    vars.insert(binding.clone(), value);
                }
                Step::Emit(name, params) => {
                    let provider = self.app.provider(name);
                    ensure!(provider != "disabled", "{name} disabled by provider");
                    let args = self.values(params, vars)?;
                    self.effects.push(Effect {
                        effect: name.clone(),
                        args,
                        preview: provider == "preview",
                    });
                }
                Step::Update(table, key, assignments) => {
                    let id = self.eval(key, vars)?.as_i64().context("Invalid row ID")?;
                    let changes = self.values(assignments, vars)?;
                    let record = self
                        .state
                        .get_mut(table)
                        .unwrap()
                        .get_mut(&id)
                        .with_context(|| format!("Missing {table} #{id}"))?;
                    self.seen.insert((table.clone(), id));
                    record.version = self.version;
                    record.fields.extend(changes);
                }
                Step::Insert(table, assignments) => {
                    let fields = self.values(assignments, vars)?;
                    let id = fields["id"].as_i64().context("Invalid row ID")?;
                    self.seen.insert((table.clone(), id));
                    let record = Record {
                        version: self.version,
                        fields,
                    };
                    ensure!(
                        self.state
                            .get_mut(table)
                            .unwrap()
                            .insert(id, record)
                            .is_none(),
                        "{table} #{id} already exists"
                    );
                }
            }
        }
        Ok(Flow::Next)
    }
}

impl Program {
    // Reconstruct locals by interpreting pinned instructions over the original
    // snapshot. A reply is only consumed if its entire typed request matches.
    pub fn execute(
        &self,
        state: &State,
        version: i64,
        call: Call,
        grants: &Names,
        answers: &[Answer],
    ) -> Result<Execution> {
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
        self.validate(&action.params, &call.args)?;
        let mut m = Machine {
            app: self,
            state: state.clone(),
            version,
            seen: BTreeSet::new(),
            effects: vec![],
            answers,
            cursor: 0,
            budget: 100_000,
        };
        let wait = match m.block(&action.body, &mut call.args.clone())? {
            Flow::Wait(request) => Some(request),
            Flow::Next => None,
            Flow::Return(_) => bail!("Unexpected return"),
        };
        ensure!(answers.len() == m.cursor, "Unused replies in journal");
        let records = m
            .seen
            .into_iter()
            .map(|(table, id)| {
                let old = state[&table].get(&id);
                let new = &m.state[&table][&id];
                Observation {
                    table,
                    id,
                    version: old.map(|r| r.version),
                    before: old.map(|r| r.fields.clone()),
                    after: (new.version == version).then(|| new.fields.clone()),
                }
            })
            .collect();
        Ok(Execution {
            state: m.state,
            entry: Entry {
                call,
                records,
                effects: m.effects,
                answers: answers.to_vec(),
            },
            wait,
        })
    }
}
