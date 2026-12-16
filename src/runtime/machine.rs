use super::*;
use crate::language::Assignments;
use anyhow::bail;
use std::{borrow::Cow, collections::BTreeSet};
pub(super) mod screen;

#[derive(Default)]
struct Reads {
    all: bool,
    ids: BTreeSet<i64>,
}

impl Reads {
    fn point(&mut self, id: i64) {
        if !self.all {
            self.ids.insert(id);
        }
    }

    // Observation order is part of the durable journal format. An action can
    // insert or edit rows, never remove them. After a scan the final table
    // therefore covers every original row and every insert, in order.
    fn collect(
        seen: BTreeMap<String, Self>,
        base: &State,
        state: &State,
        version: i64,
    ) -> (Vec<Observation>, BTreeMap<String, usize>) {
        let mut records = Vec::new();
        let mut sizes = BTreeMap::new();
        for (table, reads) in seen {
            let before = &base[&table];
            let after = &state[&table];
            let observe = |id, old: Option<&Record>, new: &Record| Observation {
                table: table.clone(),
                id,
                version: old.map(|r| r.version),
                before: old.map(|r| r.fields.clone()),
                after: (new.version == version).then(|| new.fields.clone()),
            };
            if reads.all {
                sizes.insert(table.clone(), before.size());
                let unchanged = before.ptr_eq(after);
                records.reserve(after.size());
                for (id, new) in after {
                    let old = if unchanged { Some(new) } else { before.get(id) };
                    records.push(observe(*id, old, new));
                }
            } else {
                records.extend(
                    reads
                        .ids
                        .into_iter()
                        .map(|id| observe(id, before.get(&id), &after[&id])),
                );
            }
        }
        (records, sizes)
    }
}

struct Machine<'a> {
    app: &'a Program,
    state: Cow<'a, State>,
    version: i64,
    observe: bool,
    seen: BTreeMap<String, Reads>,
    effects: Vec<Effect>,
    answers: &'a [Answer],
    cursor: usize,
    budget: usize,
    grants: &'a Names,
    channel: &'a str,
    projection: Projection,
    paint: bool,
    offline: bool,
}

enum Flow {
    Next,
    Return(Value),
    Wait(Wait),
}

impl<'a> Machine<'a> {
    fn new(
        app: &'a Program,
        state: &'a State,
        version: i64,
        answers: &'a [Answer],
        grants: &'a Names,
        channel: &'a str,
    ) -> Self {
        Self {
            app,
            state: Cow::Borrowed(state),
            version,
            observe: false,
            answers,
            grants,
            channel,
            seen: BTreeMap::new(),
            effects: vec![],
            cursor: 0,
            budget: 100_000,
            projection: Projection::default(),
            paint: true,
            offline: false,
        }
    }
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

    fn scan(&mut self, table: &str) -> Result<&Table> {
        let rows = &self.state[table];
        self.budget = self
            .budget
            .checked_sub(rows.size())
            .context("Instruction budget exhausted")?;
        // A projection never becomes a proposal. For a persistent action,
        // record all dependencies, including rows excluded by a filter.
        if self.observe {
            self.seen.entry(table.to_owned()).or_default().all = true;
        }
        Ok(rows)
    }

    fn bind_record(vars: &mut Row, binding: &str, record: &Record) {
        vars.insert(format!("{binding}.$revision"), record.version.into());
        vars.extend(
            record
                .fields
                .iter()
                .map(|(k, v)| (format!("{binding}.{k}"), v.clone())),
        );
    }

    // Loop bindings change value at each iteration. Reuse the owned names
    // and map nodes instead of reconstructing the enclosing scope per row.
    fn rebind(vars: &mut Row, name: &str, value: Value) {
        if let Some(slot) = vars.get_mut(name) {
            *slot = value;
        } else {
            vars.insert(name.to_owned(), value);
        }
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
                let mut value = loop {
                    if let Some(value) = vars.get(path) {
                        break value;
                    }
                    let (root, field) = path
                        .rsplit_once('.')
                        .with_context(|| format!("Missing {key}"))?;
                    fields.push(field);
                    path = root;
                };
                for part in fields.into_iter().rev() {
                    value = value.get(part).context("Missing field")?;
                }
                value.clone()
            }
            Expr::Compare(a, equal, b) => {
                ((self.eval(a, vars)? == self.eval(b, vars)?) == *equal).into()
            }
            Expr::Not(value) => (self.eval(value, vars)? == false).into(),
            Expr::Logic(left, and, right) => {
                let value = self.eval(left, vars)?;
                if value == *and {
                    self.eval(right, vars)?
                } else {
                    value
                }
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
                        "<=" => (a <= b).into(),
                        ">=" => (a >= b).into(),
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
                    if let Expr::Value(Value::String(s)) = part {
                        // Literal segments need no intermediate JSON string.
                        self.tick()?;
                        text.push_str(s);
                    } else {
                        match self.eval(part, vars)? {
                            Value::String(s) => text.push_str(&s),
                            v => text.push_str(&v.to_string()),
                        }
                    }
                    ensure!(text.len() <= 1_048_576, "Text limit exceeded");
                }
                text.into()
            }
            Expr::Invoke(name, args) => {
                let args = self.values(args, vars)?;
                self.invoke(name, args)?
            }
            Expr::Record(args) => Value::Object(self.values(args, vars)?.into_iter().collect()),
            Expr::List(items) => Value::Array(
                items
                    .iter()
                    .map(|i| self.eval(i, vars))
                    .collect::<Result<_>>()?,
            ),
            Expr::Grouped(value) => {
                let number = self
                    .eval(value, vars)?
                    .as_i64()
                    .context("Expected an integer")?;
                let digits = number.unsigned_abs().to_string();
                let mut result = String::new();
                if number < 0 {
                    result.push('-');
                }
                for (i, digit) in digits.char_indices() {
                    if i > 0 && (digits.len() - i).is_multiple_of(3) {
                        result.push(',');
                    }
                    result.push(digit);
                }
                result.into()
            }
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
            Expr::Count(table, None) => self.scan(table)?.size().into(),
            Expr::Count(table, Some((field, expr))) => {
                let expected = self.eval(expr, vars)?;
                self.scan(table)?
                    .values()
                    .filter(|row| row.fields[field] == expected)
                    .count()
                    .into()
            }
            Expr::Sum(table, field) => {
                // A wider accumulator allows mixed signed rows to cancel
                // without an order-dependent overflow in the partial sum.
                let mut sum = 0_i128;
                for row in self.scan(table)?.values() {
                    sum += i128::from(row.fields[field].as_i64().context("Expected an integer")?);
                }
                let value: Value = i64::try_from(sum).context("Integer out of range")?.into();
                ensure!(Kind::Int.accepts(self.app, &value), "Integer out of range");
                value
            }
        })
    }

    // Layout and condition blocks commonly introduce no locals. Only a
    // declaration in this scope can require an independent variable map.
    fn nested(&mut self, steps: &[Step], vars: &mut Row) -> Result<Flow> {
        if steps
            .iter()
            .any(|step| matches!(step, Step::Bind(..) | Step::Get(..) | Step::Await(..)))
        {
            self.block(steps, &mut vars.clone())
        } else {
            self.block(steps, vars)
        }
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
                    let flow = self.nested(branch, vars)?;
                    if !matches!(flow, Flow::Next) {
                        return Ok(flow);
                    }
                }
                Step::For(name, items, body) => {
                    let Value::Array(values) = self.eval(items, vars)? else {
                        bail!("Expected a Vec")
                    };
                    if values.is_empty() {
                        continue;
                    }
                    let mut nested = vars.clone();
                    for item in values {
                        self.tick()?;
                        Self::rebind(&mut nested, name, item);
                        let flow = self.nested(body, &mut nested)?;
                        if !matches!(flow, Flow::Next) {
                            return Ok(flow);
                        }
                    }
                }
                Step::ForRows(name, table, body) => {
                    // Freeze the records at loop entry, in ascending ID order.
                    // Writes in the body cannot extend or change this iteration.
                    let rows = self.scan(table)?.clone();
                    if rows.is_empty() {
                        continue;
                    }
                    let mut nested = vars.clone();
                    let revision = format!("{name}.$revision");
                    let fields: Vec<_> = self.app.tables[table]
                        .iter()
                        .map(|(key, _)| (key, format!("{name}.{key}")))
                        .collect();
                    for record in rows.values() {
                        Self::rebind(&mut nested, &revision, record.version.into());
                        for (key, binding) in &fields {
                            Self::rebind(&mut nested, binding, record.fields[*key].clone());
                        }
                        let flow = self.nested(body, &mut nested)?;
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
                    if self.observe {
                        self.seen.entry(table.clone()).or_default().point(id);
                    }
                    Self::bind_record(vars, binding, record);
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
                Step::Render(display) => self.render(display, vars)?,
                Step::Await(binding, name, params) => {
                    let provider = self.app.provider(name);
                    ensure!(provider != "disabled", "{name} disabled by provider");
                    let args = self.values(params, vars)?;
                    let instruction = self.app.model_prompts.get(name);
                    let value =
                        if matches!(provider, "manual" | "approval") || instruction.is_some() {
                            let output = &self.app.outputs[name];
                            let request = Wait {
                                step: self.cursor + 1,
                                provider: provider.into(),
                                effect: name.clone(),
                                instruction: instruction.cloned(),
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
                    if self.observe {
                        self.effects.push(Effect {
                            effect: name.clone(),
                            args,
                            preview: provider == "preview",
                        });
                    }
                }
                Step::Update(table, key, assignments) => {
                    let id = self.eval(key, vars)?.as_i64().context("Invalid row ID")?;
                    let changes = self.values(assignments, vars)?;
                    let record = self
                        .state
                        .to_mut()
                        .get_mut(table)
                        .unwrap()
                        .get_mut(&id)
                        .with_context(|| format!("Missing {table} #{id}"))?;
                    if self.observe {
                        self.seen.entry(table.clone()).or_default().point(id);
                    }
                    record.version = self.version;
                    record.fields_mut().extend(changes);
                }
                Step::Insert(table, assignments) => {
                    let fields = self.values(assignments, vars)?;
                    let id = fields["id"].as_i64().context("Invalid row ID")?;
                    if self.observe {
                        self.seen.entry(table.clone()).or_default().point(id);
                    }
                    let record = Record {
                        version: self.version,
                        fields: fields.into(),
                    };
                    let rows = self.state.to_mut().get_mut(table).unwrap();
                    ensure!(!rows.contains_key(&id), "{table} #{id} already exists");
                    rows.insert_mut(id, record);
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
        ensure!(
            !self
                .actions
                .get(&call.action)
                .is_some_and(|def| def.proposal),
            "{} requires review in a shared session. Use serve.",
            call.action
        );
        self.simulate(state, version, call, grants, answers)
    }

    // A proposal can only enter the interpreter through the session's
    // simulation and approval paths. Other callers must use execute().
    pub(crate) fn simulate(
        &self,
        state: &State,
        version: i64,
        call: Call,
        grants: &Names,
        answers: &[Answer],
    ) -> Result<Execution> {
        self.interpret(state, version, call, grants, answers, true)
    }

    /// An offline journal stores only the decisions. Evaluate every guard,
    /// effect argument and provider, but skip audit data nobody will consume.
    pub(crate) fn play_step(
        &self,
        state: &State,
        version: i64,
        call: Call,
        grants: &Names,
    ) -> Result<State> {
        let result = self.interpret(state, version, call, grants, &[], false)?;
        ensure!(
            result.wait.is_none(),
            "Use a workflow run to save this wait"
        );
        Ok(result.state)
    }

    fn interpret(
        &self,
        state: &State,
        version: i64,
        call: Call,
        grants: &Names,
        answers: &[Answer],
        observe: bool,
    ) -> Result<Execution> {
        let action = self
            .actions
            .get(&call.action)
            .with_context(|| format!("Unknown action {}", call.action))?;
        ensure!(
            observe || !action.proposal,
            "Proposals require a shared session. Use serve."
        );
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
        let mut m = Machine::new(self, state, version, answers, grants, &call.channel);
        m.observe = observe;
        let wait = match m.block(&action.body, &mut call.args.clone())? {
            Flow::Wait(request) => Some(request),
            Flow::Next => None,
            Flow::Return(_) => bail!("Unexpected return"),
        };
        ensure!(answers.len() == m.cursor, "Unused replies in journal");
        let (records, table_sizes) = Reads::collect(m.seen, state, &m.state, version);
        let effects = m.effects;
        Ok(Execution {
            state: m.state.into_owned(),
            entry: Entry {
                table_sizes,
                call,
                records,
                effects,
                answers: answers.to_vec(),
            },
            wait,
        })
    }
}
