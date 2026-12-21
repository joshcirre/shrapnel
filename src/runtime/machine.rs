use super::*;
use crate::language::Assignments;
use anyhow::bail;
use std::fmt::Write as _;
use std::{borrow::Cow, collections::BTreeSet};
mod locals;
use locals::Local;
pub(super) use locals::Locals;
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

/// Outputs needed by the caller. All modes evaluate the same program,
/// including provider checks, instruction limits and every await.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Capture {
    Decisions,
    #[cfg(any(feature = "native", feature = "playback"))]
    Preview,
    Journal,
}

/// Enough for one loop over 100,000 rows. A page or an action that needs all
/// of it takes a few hundredths of a second.
const BUDGET: usize = 1_000_000;

struct Machine<'a> {
    app: &'a Program,
    state: Cow<'a, State>,
    version: i64,
    capture: Capture,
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
    trace: Option<&'a Trace>,
}

enum Flow {
    Next,
    Return(Value),
    Wait(Box<Wait>),
}

impl<'a> Machine<'a> {
    fn new(
        app: &'a Program,
        state: Cow<'a, State>,
        version: i64,
        answers: &'a [Answer],
        grants: &'a Names,
        channel: &'a str,
    ) -> Self {
        Self {
            app,
            state,
            version,
            capture: Capture::Decisions,
            answers,
            grants,
            channel,
            seen: BTreeMap::new(),
            effects: vec![],
            cursor: 0,
            budget: BUDGET,
            projection: Projection::default(),
            paint: true,
            offline: false,
            trace: None,
        }
    }
    fn tick(&mut self) -> Result<()> {
        self.budget = self.budget.checked_sub(1).context(halt::EXHAUSTED)?;
        Ok(())
    }

    fn values(&mut self, args: &Assignments, vars: &Locals<'_, '_>) -> Result<Row> {
        let mut row = Row::new();
        for (key, expr) in args {
            row.insert(key.clone(), self.eval(expr, vars)?);
        }
        Ok(row)
    }

    fn scan(&mut self, table: &str) -> Result<&Table> {
        let rows = &self.state[table];
        self.budget = self
            .budget
            .checked_sub(rows.size())
            .context(halt::EXHAUSTED)?;
        // A projection never becomes a proposal. For a persistent action,
        // record all dependencies, including rows excluded by a filter.
        if self.capture == Capture::Journal {
            self.seen.entry(table.to_owned()).or_default().all = true;
        }
        Ok(rows)
    }

    fn invoke(&mut self, name: &str, args: Row) -> Result<Value> {
        if let Some(trace) = self.trace {
            trace.called(name, &args, &self.state);
        }
        let f = &self.app.functions[name];
        match self.block(&f.body, &mut Locals::with_args(&args))? {
            Flow::Return(v) => Ok(v),
            _ => bail!("Missing return in {name}"),
        }
    }

    fn eval(&mut self, e: &Expr, vars: &Locals<'_, '_>) -> Result<Value> {
        self.tick()?;
        Ok(match e {
            Expr::Value(v) => v.clone(),
            Expr::Ref(key) => vars.read(key)?,
            Expr::Compare(a, equal, b) => {
                let (left, right) = (self.eval(a, vars)?, self.eval(b, vars)?);
                if let Some(trace) = self.trace {
                    trace.compared(&left, &right);
                }
                ((left == right) == *equal).into()
            }
            Expr::Not(value) => (self.eval(value, vars)? == false).into(),
            Expr::Logic(left, and, right) => {
                let value = self.eval(left, vars)?;
                if let Some(trace) = self.trace {
                    trace.operand(left, value == true);
                }
                if value == *and {
                    let value = self.eval(right, vars)?;
                    if let Some(trace) = self.trace {
                        trace.operand(right, value == true);
                    }
                    value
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
                            let result = match op.as_str() {
                                "+" => a.checked_add(b),
                                "-" => a.checked_sub(b),
                                "*" => a.checked_mul(b),
                                "/" if b == 0 => bail!("Division by zero"),
                                "/" => a.checked_div(b),
                                _ => bail!("Unknown integer operator {op}"),
                            };
                            let n: Value = result.context("Integer out of range")?.into();
                            ensure!(Kind::Int.accepts(self.app, &n), "Integer out of range");
                            n
                        }
                    }
                }
            }
            Expr::Template(parts) => {
                if let [Expr::Value(Value::String(s))] = parts.as_slice() {
                    self.tick()?;
                    ensure!(s.len() <= 1_048_576, "Text limit exceeded");
                    return Ok(Value::String(s.clone()));
                }
                let mut text = String::with_capacity(32);
                for part in parts {
                    if let Expr::Value(Value::String(s)) = part {
                        // Literal segments need no intermediate JSON string.
                        self.tick()?;
                        text.push_str(s);
                    } else {
                        match self.eval(part, vars)? {
                            Value::String(s) => text.push_str(&s),
                            v => write!(text, "{v}")?,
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
            Expr::Record(args) => {
                let mut fields = serde_json::Map::new();
                for (key, expr) in args {
                    fields.insert(key.clone(), self.eval(expr, vars)?);
                }
                Value::Object(fields)
            }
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
            Expr::ReplaceOnce(source, before, after) => {
                let source = self.eval(source, vars)?;
                let before = self.eval(before, vars)?;
                let after = self.eval(after, vars)?;
                if let Some(trace) = self.trace {
                    trace.compared(&source, &before);
                }
                let text = source.as_str().context("Expected Text")?;
                let from = before.as_str().context("Expected Text")?;
                let to = after.as_str().context("Expected Text")?;
                ensure!(
                    !from.is_empty(),
                    "replace_once needs nonempty text to match"
                );
                let at = text.find(from).context("replace_once found no match")?;
                // rfind also catches overlapping matches, e.g. "aa" in "aaa".
                ensure!(
                    text.rfind(from) == Some(at),
                    "replace_once found multiple matches"
                );
                ensure!(
                    text.len() - from.len() + to.len() <= 1_048_576,
                    "Text limit exceeded"
                );
                text.replacen(from, to, 1).into()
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
                let trace = self.trace;
                self.scan(table)?
                    .values()
                    .filter(|row| {
                        if let Some(trace) = trace {
                            trace.compared(&row.fields[field], &expected);
                        }
                        row.fields[field] == expected
                    })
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

    // Blocks can declare locals but cannot assign to the enclosing scope.
    // Popping the declarations preserves outer bindings across sibling blocks.
    fn nested(&mut self, steps: &'a [Step], vars: &mut Locals<'a, '_>) -> Result<Flow> {
        let mark = vars.len();
        let flow = self.block(steps, vars);
        vars.truncate(mark);
        flow
    }

    fn block(&mut self, steps: &'a [Step], vars: &mut Locals<'a, '_>) -> Result<Flow> {
        for step in steps {
            let flow = self
                .step(step, vars)
                .map_err(|error| Halt::at(error, step, vars))?;
            if !matches!(flow, Flow::Next) {
                return Ok(flow);
            }
        }
        Ok(Flow::Next)
    }

    #[inline]
    fn step(&mut self, step: &'a Step, vars: &mut Locals<'a, '_>) -> Result<Flow> {
        self.tick()?;
        if let Some(trace) = self.trace {
            trace.ran(step);
        }
        match step {
            Step::Bind(name, expr) => {
                let value = self.eval(expr, vars)?;
                vars.bind(name, Local::Value(value));
            }
            Step::Fail(name) => return Err(Failure::new(name).into()),
            Step::Return(expr) => return Ok(Flow::Return(self.eval(expr, vars)?)),
            Step::If(condition, yes, no) => {
                let taken = self.eval(condition, vars)? == true;
                if let Some(trace) = self.trace {
                    trace.went(step, taken);
                }
                let branch = if taken { yes } else { no };
                let flow = self.nested(branch, vars)?;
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
                    let mark = vars.len();
                    vars.bind(name, Local::Value(item));
                    let flow = self.block(body, vars)?;
                    vars.truncate(mark);
                    if !matches!(flow, Flow::Next) {
                        return Ok(flow);
                    }
                }
            }
            Step::ForRows(name, table, body) => {
                // Freeze the records at loop entry, in ascending ID order.
                // Writes in the body cannot extend or change this iteration.
                let rows = self.scan(table)?.clone();
                for record in rows.values() {
                    let mark = vars.len();
                    vars.bind(name, Local::Record(record.clone()));
                    let flow = self.block(body, vars)?;
                    vars.truncate(mark);
                    if !matches!(flow, Flow::Next) {
                        return Ok(flow);
                    }
                }
            }
            Step::Get(binding, table, key) => {
                let id = self.eval(key, vars)?.as_i64().context("Invalid row ID")?;
                let record = self.state[table].get(&id);
                if self.capture == Capture::Journal {
                    let reads = self.seen.entry(table.clone()).or_default();
                    match record {
                        Some(_) => reads.point(id),
                        // No single row explains why this one is missing.
                        None => reads.all = true,
                    }
                }
                let record = record.with_context(|| format!("Missing {table} #{id}"))?;
                vars.bind(binding, Local::Record(record.clone()));
            }
            Step::Require(pred, message) => {
                let met = self.eval(pred, vars)? == true;
                if let Some(trace) = self.trace {
                    trace.went(step, met);
                }
                if !met {
                    let message = self.eval(message, vars)?;
                    return Err(Halt::rule(message.as_str().context("Expected text")?).into());
                }
            }
            Step::Render(display) => self.render(display, vars)?,
            Step::Await(binding, name, params) => {
                let provider = self.app.provider(name);
                ensure!(provider != "disabled", "{name} disabled by provider");
                let args = self.values(params, vars)?;
                let instruction = self.app.model_prompts.get(name);
                let read = self.app.read_bindings.get(name);
                let value = if matches!(provider, "manual" | "approval")
                    || instruction.is_some()
                    || read.is_some()
                {
                    let output = &self.app.outputs[name];
                    let request = Wait {
                        step: self.cursor + 1,
                        provider: provider.into(),
                        effect: name.clone(),
                        instruction: instruction.cloned(),
                        binding: read.cloned(),
                        args,
                        schema: output.schema(self.app),
                    };
                    let Some(answer) = self.answers.get(self.cursor) else {
                        return Ok(Flow::Wait(Box::new(request)));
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
                        return Err(Failure::new("Approval.Denied").into());
                    }
                    answer.value.clone()
                } else {
                    self.invoke(provider, args)?
                };
                vars.bind(binding, Local::Value(value));
            }
            Step::Emit(name, params) => {
                let provider = self.app.provider(name);
                ensure!(provider != "disabled", "{name} disabled by provider");
                let args = self.values(params, vars)?;
                if self.capture != Capture::Decisions {
                    self.effects.push(Effect {
                        effect: name.clone(),
                        args,
                        preview: provider == "preview",
                    });
                }
            }
            Step::Update(table, key, assignments) => {
                let id = self.eval(key, vars)?.as_i64().context("Invalid row ID")?;
                // Evaluate all right-hand sides before mutating the row.
                // Its validated keys are already present in the table.
                let mut changes = Vec::with_capacity(assignments.len());
                for (key, expression) in assignments {
                    changes.push((key, self.eval(expression, vars)?));
                }
                let rows = self.state.to_mut().get_mut(table).unwrap();
                let record = rows.get_mut(&id);
                if self.capture == Capture::Journal {
                    let reads = self.seen.entry(table.clone()).or_default();
                    match record {
                        Some(_) => reads.point(id),
                        None => reads.all = true,
                    }
                }
                let record = record.with_context(|| format!("Missing {table} #{id}"))?;
                record.version = self.version;
                let fields = record.fields_mut();
                for (key, value) in changes {
                    *fields.get_mut(key).context("Missing row field")? = value;
                }
            }
            Step::Insert(table, assignments) => {
                let fields = self.values(assignments, vars)?;
                let id = fields["id"].as_i64().context("Invalid row ID")?;
                if self.capture == Capture::Journal {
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
        Ok(Flow::Next)
    }

    fn action(&mut self, name: &str, args: &Row) -> Result<Option<Wait>> {
        let action = self
            .app
            .actions
            .get(name)
            .with_context(|| format!("Unknown action {name}"))?;
        ensure!(
            self.capture == Capture::Journal || !action.proposal,
            "Proposals require a shared session. Use serve."
        );
        ensure!(
            action.channels.contains(self.channel),
            "{name} unavailable through {}",
            self.channel
        );
        for need in &action.needs {
            ensure!(self.grants.contains(need), "Missing grant {need}");
        }
        self.app.validate(&action.params, args)?;
        let flow = self
            .block(&action.body, &mut Locals::with_args(args))
            .map_err(|mut error| {
                if let Some(halt) = Halt::inside(&mut error) {
                    let seen = std::mem::take(&mut self.seen).into_iter();
                    halt.reads = seen
                        .map(|(table, reads)| (table, (!reads.all).then_some(reads.ids)))
                        .collect();
                }
                error
            })?;
        let wait = match flow {
            Flow::Wait(request) => Some(*request),
            Flow::Next => None,
            Flow::Return(_) => bail!("Unexpected return"),
        };
        ensure!(
            self.answers.len() == self.cursor,
            "Unused replies in journal"
        );
        Ok(wait)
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
        self.simulate(state, version, call, grants, answers, None)
    }

    /// Ask one pure function again, with the inputs of an earlier call.
    #[cfg(feature = "native")]
    pub(crate) fn answer(
        &self,
        name: &str,
        args: &Row,
        state: &State,
        grants: &Names,
    ) -> Result<Value> {
        ensure!(self.functions.contains_key(name), "Unknown function {name}");
        Machine::new(self, Cow::Borrowed(state), 0, &[], grants, "web").invoke(name, args.clone())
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
        trace: Option<&Trace>,
    ) -> Result<Execution> {
        let mut m = Machine::new(
            self,
            Cow::Borrowed(state),
            version,
            answers,
            grants,
            &call.channel,
        );
        m.capture = Capture::Journal;
        m.trace = trace;
        let wait = m.action(&call.action, &call.args)?;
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

    /// A portable run owns its private state. Move it through the interpreter
    /// so later decisions can reuse unshared rows and table paths in place.
    pub(crate) fn play_step(
        &self,
        state: State,
        version: i64,
        decision: &Decision,
        channel: &str,
        grants: &Names,
    ) -> Result<State> {
        let mut m = Machine::new(self, Cow::Owned(state), version, &[], grants, channel);
        let wait = m.action(&decision.action, &decision.args)?;
        ensure!(wait.is_none(), "Use a workflow run to save this wait");
        Ok(m.state.into_owned())
    }

    /// Playback only returns the next wait and preview effects. Keep the
    /// recording borrowed and discard all local writes with the machine.
    #[cfg(any(feature = "native", feature = "playback"))]
    pub(crate) fn replay_preview(
        &self,
        state: &State,
        call: &Call,
        grants: &Names,
        answers: &[Answer],
    ) -> Result<(Option<Wait>, Vec<Effect>)> {
        let mut m = Machine::new(
            self,
            Cow::Borrowed(state),
            2,
            answers,
            grants,
            &call.channel,
        );
        m.capture = Capture::Preview;
        let wait = m.action(&call.action, &call.args)?;
        ensure!(
            m.effects.iter().all(|effect| effect.preview),
            "Playback permits preview effects only"
        );
        Ok((wait, m.effects))
    }
}
