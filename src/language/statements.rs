use super::{
    declarations::terminates,
    expressions::{ContextTypes, listed, outcome, unfit},
    *,
};

const NEW_ID: &str = "An insert gives back the ID, which is an Int";

impl Parser<'_> {
    fn conditional(&mut self, cx: &ContextTypes) -> Result<Step> {
        let condition = self.expr(cx, &Kind::Bool)?;
        let known = cx.knowing(&condition, true);
        let scope = &known.as_ref().unwrap_or(cx).scope;
        let yes = self.block(cx.program, cx.contract, Cow::Borrowed(scope))?;
        let known = cx.knowing(&condition, false);
        let cx = known.as_ref().unwrap_or(cx);
        let no = if !self.eat("else") {
            vec![]
        } else if self.eat("if") {
            self.statement(self.pos - 1);
            vec![self.nested(|parser| parser.conditional(cx))?]
        } else {
            self.block(cx.program, cx.contract, Cow::Borrowed(&cx.scope))?
        };
        Ok(Step::If(condition, yes, no))
    }

    /// `total = …`, `total += …` or `total -= …`.
    fn assignment(&mut self, cx: &ContextTypes) -> Result<Step> {
        let start = self.pos;
        let name = self.name()?;
        let Some(kind) = cx.scope.get(&name).filter(|_| cx.changes(&name)).cloned() else {
            self.pos = start;
            ensure!(
                !cx.scope.contains_key(&qualified(&name, "$shown")),
                "What is in a `save` is only worked out when somebody asks for the file, so it can't change {name}. Declare a `var` inside of it."
            );
            ensure!(
                !cx.scope.contains_key(&name),
                "{name} keeps its first value. Declare it with `var` to change it."
            );
            bail!("Unknown value {name}. Declare it first with `var {name} = …`.");
        };
        let sign = self.take()?;
        let Some(op) = sign.strip_suffix('=').filter(|op| !op.is_empty()) else {
            return Ok(Step::Set(name, self.kept(cx, Some(&kind))?.0));
        };
        ensure!(
            !self.inserts(cx.program),
            "An insert gives back the new ID. Write `{name} = …` to keep it."
        );
        let (value, other) = self.kept(cx, None)?;
        let end = std::mem::replace(&mut self.pos, start);
        let before = Expr::Ref(name.as_str().into());
        ensure!(!kind.optional(), "{}", cx.maybe(&before));
        ensure!(!other.optional(), "{}", cx.maybe(&value));
        let result = outcome(cx.program, op, (&before, &kind), (&value, &other))?;
        ensure!(result == kind, "{}", unfit(sign, &kind));
        self.pos = end;
        let (a, b) = (Box::new(before), Box::new(value));
        let value = if kind.dated() {
            self.moves(&kind, op, &other, &b, super::builtins::DAYS);
            Expr::Dated(a, op.into(), b)
        } else {
            Expr::Binary(a, op.into(), b)
        };
        Ok(Step::Set(name, value))
    }

    /// Whether a loop goes through the rows of a table here.
    fn has_rows(&self, cx: &ContextTypes) -> bool {
        let word = |at: usize| self.words.get(self.pos + at).map_or("", |word| word.1);
        let total = matches!(word(2), "count" | "sum" | "min" | "max" | "find");
        cx.program.tables.contains_key(word(0))
            && !cx.scope.contains_key(word(0))
            && match word(1) {
                "{" | "[" => true,
                "." => !total,
                next => identifier_token(next) && next != "to",
            }
    }

    /// The rest of `first to last`, and the type of what is in between.
    pub(super) fn range(&mut self, cx: &ContextTypes, first: (Expr, Kind)) -> Result<(Expr, Kind)> {
        let (first, kind) = first;
        ensure!(!kind.optional(), "{}", cx.maybe(&first));
        self.expect("to")?;
        let (last, other) = self.infer(cx, 0)?;
        ensure!(!other.optional(), "{}", cx.maybe(&last));
        ensure!(
            kind == other && matches!(kind, Kind::Int | Kind::Date),
            "`to` goes from one Int to another, or from one Date to another. This is {kind:?} to {other:?}"
        );
        ensure!(
            !matches!(self.peek(), "by" | "step" | "where" | "limit"),
            "`to` goes one by one, and that is all it does. Work out the rest from it, as in `i * 2`"
        );
        Ok((Expr::Range(Box::new(first), Box::new(last)), kind))
    }

    /// How many rows a loop takes at most. No row is there yet to ask.
    fn limit(&mut self, cx: &ContextTypes, binding: &str) -> Result<Expr> {
        let start = self.pos;
        let count = self.expr(cx, &Kind::Int);
        let read = |word: &Token| word.1 == binding;
        let read = self.words[start..]
            .iter()
            .take(self.pos + 1 - start)
            .any(read);
        count.map_err(|error| match read {
            true => anyhow::anyhow!(
                "`limit` is worked out once, before the first row, so it can't use {binding}"
            ),
            false => error,
        })
    }

    /// What rows go by: a column, or a value that is worked out for each row.
    fn order(&mut self, cx: &ContextTypes, table: &str, binding: &str) -> Result<Order> {
        const OPERATORS: &str = "== != < <= > >= + - * / % ?? and or in";
        let p = cx.program;
        let here = self.pos;
        let named = self.peek() == binding && self.next_is(".");
        let word = |at: usize| self.words.get(here + at).map_or("", |word| word.1);
        let at = if named { 2 } else { 0 };
        let (column, next) = (word(at), word(at + 1));
        let worked = matches!(next, "(" | ".") || OPERATORS.split(' ').any(|it| it == next);
        let is_column = p.tables[table].iter().any(|(name, _)| name == column);
        ensure!(
            is_column || column != "desc",
            "Write `desc` after it, as in `by due desc`"
        );
        ensure!(
            named || !is_column || !worked || next == "(",
            "Write `{binding}.{column}` in what is worked out for each row, as in `by {binding}.{column} {next} …`"
        );
        let (column, kind, worked) =
            if worked || !identifier_token(column) || column == "not" || column == "true" {
                let (value, kind) = self.infer(cx, 0)?;
                (String::new(), kind, Some(value))
            } else {
                // `by task.due` says the same as `by due`.
                self.pos += at;
                let (column, kind) = self.column(table, &p.tables[table])?;
                (column, kind.clone(), None)
            };
        let among = cx
            .order(&kind)
            .filter(|_| !matches!(kind.inner(), Kind::Vector(_)));
        let Some(among) = among else {
            self.pos = here;
            bail!("{kind:?} has no order");
        };
        let desc = self.eat("desc");
        ensure!(
            !matches!(self.peek(), "asc" | "down" | "descending" | "reversed"),
            "Rows go from low to high. Write `desc` for the other way round."
        );
        Ok(Order::new(column, desc, among).worked(worked))
    }

    /// `for x in table`, with a condition, an order, a limit, or none of them.
    fn rows(&mut self, cx: &ContextTypes, binding: String) -> Result<Step> {
        let start = self.pos;
        let p = cx.program;
        let table = self.name()?;
        self.site(start, Operation::Scan, &table);
        let mut nested = ContextTypes {
            program: p,
            contract: cx.contract,
            scope: Cow::Borrowed(&cx.scope),
        };
        let bound = nested.bind_row(&table, &binding);
        bound.inspect_err(|_| self.pos = start)?;
        ensure!(
            !matches!(self.peek(), "." | "order" | "sort" | "sorted"),
            "Write `for {binding} in {table} where … by … limit …`, as in `for task in tasks where not task.done by due desc limit 5`"
        );
        let filter = self
            .eat("where")
            .then(|| self.expr(&nested, &Kind::Bool))
            .transpose()?;
        // What the condition says about a row holds for the order as well.
        let known = filter.as_ref().and_then(|test| nested.knowing(test, true));
        let nested = known.unwrap_or(nested);
        let mut by: Vec<Order> = vec![];
        while if by.is_empty() {
            self.eat("by")
        } else {
            self.eat(",")
        } {
            let here = self.pos;
            let order = self.order(&nested, &table, &binding)?;
            if by.iter().any(|earlier| {
                earlier.worked.is_none() && order.worked.is_none() && earlier.column == order.column
            }) {
                self.pos = here;
                bail!("{} is already part of the order", order.column);
            }
            by.push(order);
        }
        ensure!(
            self.peek() != "where",
            "Place `where` before `by`, as in `for {binding} in {table} where … by …`"
        );
        let limit = self
            .eat("limit")
            .then(|| self.limit(cx, &binding))
            .transpose()?;
        ensure!(
            limit.is_none() || !matches!(self.peek(), "where" | "by"),
            "Place `limit` last, as in `for {binding} in {table} where … by … limit 5`"
        );
        ensure!(
            self.peek() != "[",
            "For the first three rows, end with `limit 3`, as in `for {binding} in {table} by … limit 3`"
        );
        if filter.is_none() && by.is_empty() && limit.is_none() {
            return Ok(Step::ForRows(
                binding,
                table,
                self.round(p, cx.contract, nested.scope)?,
            ));
        }
        let body = self.round(p, cx.contract, nested.scope)?;
        Ok(Step::Each(Box::new(Each {
            name: binding,
            table,
            filter,
            by,
            limit,
            body,
        })))
    }

    /// Whether an `insert` into a table comes next.
    fn inserts(&self, p: &Program) -> bool {
        p.tables.contains_key(self.peek())
            && self.next_is(".")
            && matches!(self.words.get(self.pos + 2), Some((_, "insert", _)))
    }

    /// The value that a statement keeps or gives back. Nowhere else can it be
    /// an `insert`, or a function that changes rows.
    fn kept(&mut self, cx: &ContextTypes, expected: Option<&Kind>) -> Result<(Expr, Kind)> {
        let start = self.pos;
        if self.inserts(cx.program) {
            ensure!(expected.is_none_or(|kind| kind.takes(&Kind::Int)), NEW_ID);
            let Step::Insert(table, args) = self.write(cx, None)? else {
                bail!("Expected `insert`");
            };
            return Ok((Expr::Insert(table, args), Kind::Int));
        }
        let writes = std::mem::take(&mut self.writes);
        self.whole = Some(start);
        let (value, kind) = match expected {
            Some(kind) => (self.expr(cx, kind)?, kind.clone()),
            None => self.infer(cx, 0)?,
        };
        self.whole = None;
        if self.writes && !matches!(value, Expr::Invoke(..)) {
            self.pos = start;
            bail!(
                "Give the result of a function that changes rows or says something a name first, as in `let result = …`, and go on with that"
            );
        }
        self.writes |= writes;
        Ok((value, kind))
    }

    /// The function that is called here for what it does, and how many words
    /// name it. One from another file has the name of that in front.
    fn called(&self, p: &Program) -> Option<(String, usize)> {
        let word = |at: usize| self.words.get(self.pos + at).map_or("", |word| word.1);
        let (names, words) = match (word(1), word(2), word(3)) {
            ("(", ..) => (vec![self.qualify(word(0)), word(0).to_owned()], 1),
            (".", name, "(") => (vec![qualified(word(0), name)], 3),
            _ => return None,
        };
        let mut names = names.into_iter();
        Some((names.find(|name| p.functions.contains_key(name))?, words))
    }

    /// Whether `say` comes next. A table, a `var` or a function can have that
    /// name too.
    fn says(&self, p: &Program) -> bool {
        self.peek() == "say"
            && !self.next_is(".")
            && !(self.next_is("(") && self.called(p).is_some())
    }

    /// Whether only a column is taken of `table.get(id)`, which comes next.
    fn of_a_row(&self) -> bool {
        let mut open = 0;
        for (at, word) in self.words.iter().enumerate().skip(self.pos + 3) {
            match word.1 {
                "(" | "[" | "{" => open += 1,
                ")" | "]" | "}" => open -= 1,
                _ => {}
            }
            if open == 0 {
                return self.words.get(at + 1).is_some_and(|next| next.1 == ".");
            }
        }
        false
    }

    /// `table.insert(…)`, `table.update(id, …)` or `table.delete(id)`. The
    /// first can keep its ID under a name.
    fn write(&mut self, cx: &ContextTypes, binding: Option<String>) -> Result<Step> {
        let start = self.pos;
        let table = self.name()?;
        let fields = cx
            .program
            .tables
            .get(&table)
            .with_context(|| format!("Unknown statement or table {table}"))?;
        ensure!(
            cx.contract.writes,
            "Only a spark, a draft or a fuse can write tables, or a function that one calls"
        );
        self.writes = true;
        cx.declared(&qualified(&table, "write"), String::new)?;
        self.expect(".")?;
        let (insert, delete) = (self.eat("insert"), self.eat("delete"));
        ensure!(
            delete || !table.contains('.') || self.peek() == "remove",
            "Only its fuse fills {table}. Answer a question with a button or a form, or take it back with `{table}.delete(id)`."
        );
        ensure!(
            self.peek() != "remove",
            "Use `{table}.delete(id)` to delete a row"
        );
        let op = match (insert, delete) {
            (true, _) => Operation::Insert,
            (_, true) => Operation::Delete,
            _ => Operation::Update,
        };
        self.site(start, op, &table);
        if !insert && !delete {
            ensure!(
                self.eat("update"),
                "A table has `insert`, `update` and `delete`, and nothing else that changes it"
            );
        }
        self.expect("(")?;
        if delete {
            ensure!(
                !self.next_is(":") || self.peek() == "id",
                "`delete` takes the ID of one row. Use a loop with `where` for more."
            );
            if self.next_is(":") {
                self.pos += 2;
            }
            let id = self.expr(cx, &Kind::Int)?;
            self.expect(")")?;
            return Ok(Step::Delete(table, id));
        }
        let id = if insert {
            None
        } else {
            ensure!(
                !self.next_is(":"),
                "`update` takes the ID first, as in `{table}.update(id, {}: …)`",
                match self.peek() {
                    "id" => fields
                        .iter()
                        .find(|(name, _)| name != "id")
                        .map_or("id", |(name, _)| name),
                    name => name,
                }
            );
            let key = self.expr(cx, &Kind::Int)?;
            ensure!(
                self.peek() != ")",
                "Say what changes, as in `{table}.update(id, {}: …)`",
                fields
                    .iter()
                    .find(|(name, _)| name != "id")
                    .map_or("id", |it| &it.0)
            );
            self.expect(",")?;
            Some(key)
        };
        let mut args = Assignments::new();
        while self.peek() != ")" || (args.is_empty() && id.is_some()) {
            ensure!(
                self.next_is(":"),
                "Name each column, as in `{table}.{}`",
                match (id.is_some(), fields.iter().find(|(name, _)| name != "id")) {
                    (true, column) => format!("update(id, {}: …)", column.map_or("id", |it| &it.0)),
                    (_, column) => format!("insert({}: …)", column.map_or("id", |it| &it.0)),
                }
            );
            let key = self.name()?;
            ensure!(insert || key != "id", "Row IDs cannot change");
            ensure!(
                !args.iter().any(|(k, _)| k == &key),
                "Duplicate field {key}"
            );
            let Some((_, ty)) = fields.iter().find(|(k, _)| k == &key) else {
                self.pos -= 1;
                bail!("{table} has no column `{key}`. It has {}.", listed(fields));
            };
            self.expect(":")?;
            args.push((key, self.expr(cx, ty)?));
            if !self.eat(",") {
                break;
            }
        }
        self.closes(")")?;
        if let Some(id) = id {
            return Ok(Step::Update(table, id, args));
        }
        let named = !args.is_empty();
        // A column that can be none is, unless the program says otherwise.
        let defaults = cx.program.defaults.get(&table);
        for (name, ty) in fields {
            let value = defaults.and_then(|all| all.get(name)).cloned();
            let value = value.or_else(|| ty.optional().then_some(Value::Null));
            if let Some(value) = value.filter(|_| !args.iter().any(|(key, _)| key == name)) {
                args.push((name.clone(), Expr::Value(value)));
            }
        }
        let missing = fields
            .iter()
            .filter(|(name, _)| name != "id" && !args.iter().any(|(key, _)| key == name));
        let missing: Vec<_> = missing.collect();
        if !missing.is_empty() {
            self.pos = start;
            bail!(hints::left_out(cx, &table, &missing, named));
        }
        ensure!(
            !matches!(self.peek(), "+" | "-" | "*" | "/" | "%" | "==" | "!="),
            "Give the new ID a name first, as in `let id = {table}.insert(…)`"
        );
        Ok(match binding {
            Some(binding) => Step::Added(binding, table, args),
            None => Step::Insert(table, args),
        })
    }

    /// The body of a loop.
    pub(super) fn round(
        &mut self,
        p: &Program,
        c: &Contract,
        scope: Cow<'_, Scope>,
    ) -> Result<Vec<Step>> {
        let around = std::mem::replace(&mut self.looping, true);
        let body = self.block(p, c, scope);
        self.looping = around;
        body
    }

    /// `break` or `continue`, unless it is a name.
    fn leaves(&mut self) -> Result<Option<Step>> {
        let word = self.words[self.pos].1;
        let step = match word {
            "break" => Step::Break,
            "continue" => Step::Continue,
            _ => return Ok(None),
        };
        if self.next_is(".") || self.next_is("(") {
            return Ok(None);
        }
        ensure!(
            self.looping,
            "`{word}` is for a `for`, and there is none around this line"
        );
        self.take()?;
        ensure!(
            self.peek() == "}",
            "Write `{word}` alone, as the last line of an `if`. Nothing after it ever happens."
        );
        Ok(Some(step))
    }

    pub(super) fn block(
        &mut self,
        p: &Program,
        c: &Contract,
        scope: Cow<'_, Scope>,
    ) -> Result<Vec<Step>> {
        self.nested(|parser| parser.statements(p, c, scope))
    }

    fn statements(
        &mut self,
        p: &Program,
        c: &Contract,
        scope: Cow<'_, Scope>,
    ) -> Result<Vec<Step>> {
        if self.peek() != "{" {
            ensure!(self.peek() != ":", "Start a new line after `:`");
            let word = self.peek();
            ensure!(word != "needs", hints::NEEDS);
            if let Some(advice) = self.stray(p).filter(|_| p.uses_layout) {
                bail!("{advice}");
            }
            bail!(
                "{}.{}",
                p.wording(
                    "Expected `{`",
                    "End this line with `:` and indent what belongs to it"
                ),
                hints::instead(word)
            );
        }
        self.expect("{")?;
        let mut cx = ContextTypes {
            program: p,
            contract: c,
            scope,
        };
        let mut body = vec![];
        let depth = self.open.len();
        while !self.eat("}") {
            if self.begins(depth) {
                body.push(self.instead(&cx)?);
                continue;
            }
            self.statement(self.pos);
            let var = self.peek() == "var" && !self.next_is(".") && !self.next_is("(");
            let step = if var || self.peek() == "let" {
                self.take()?;
                ensure!(
                    self.peek() != "mut" || !identifier_token(self.words[self.pos + 1].1),
                    "Write `var {} = …`",
                    self.words[self.pos + 1].1
                );
                let binding = self.name()?;
                ensure!(
                    !cx.scope.contains_key(&binding)
                        && !cx.scope.contains_key(&qualified(&binding, "id")),
                    "There is a `{binding}` here already. Choose another name, or write `{binding} = …` to change a `var`"
                );
                let says = self.eat(":").then(|| self.kind(p)).transpose()?;
                self.expect("=")?;
                let row = p.tables.contains_key(self.peek())
                    && self.words.get(self.pos + 1).is_some_and(|x| x.1 == ".")
                    && self.words.get(self.pos + 2).is_some_and(|x| x.1 == "get")
                    && !self.of_a_row();
                let added = !row && self.inserts(p);
                ensure!(
                    !var || !(row || self.peek() == "await"),
                    "Use `let` for {binding}. A row or a reply keeps its value."
                );
                ensure!(
                    says.is_none() || !(row || self.peek() == "await"),
                    "Leave out the type of {binding}. A row or a reply has its own."
                );
                if self.eat("await") {
                    ensure!(
                        c.workflow,
                        p.wording(
                            "Only workflows can await",
                            "Only a fuse can request a reply with `<-`"
                        )
                    );
                    let start = self.pos;
                    let effect = self.path()?;
                    self.site(start, Operation::Await, &effect);
                    let output = p
                        .outputs
                        .get(&effect)
                        .with_context(|| format!("Expected a reply from {effect}"))?;
                    cx.declared(&effect, String::new)?;
                    let args = self.args(&cx, &p.effects[&effect])?;
                    cx.scope.to_mut().insert(binding.clone(), output.clone());
                    Step::Await(binding, effect, args)
                } else if row {
                    let table = self.name()?;
                    self.expect(".")?;
                    self.expect("get")?;
                    self.site(self.pos - 3, Operation::Get, &table);
                    self.expect("(")?;
                    let id = self.expr(&cx, &Kind::Int)?;
                    self.expect(")")?;
                    cx.bind_row(&table, &binding)?;
                    Step::Get(binding, table, id)
                } else if added {
                    ensure!(matches!(says, None | Some(Kind::Int)), NEW_ID);
                    let step = self.write(&cx, Some(binding.clone()))?;
                    let scope = cx.scope.to_mut();
                    if var {
                        scope.insert(qualified(&binding, "$var"), Kind::Bool);
                    }
                    scope.insert(binding, Kind::Int);
                    step
                } else {
                    let start = self.pos;
                    let (expr, ty) = self.kept(&cx, says.as_ref())?;
                    if ty == Kind::Nothing {
                        self.pos = start;
                        bail!("Say what {binding} can be, as in `{binding}: Date? = none`");
                    }
                    let scope = cx.scope.to_mut();
                    if var {
                        scope.insert(qualified(&binding, "$var"), Kind::Bool);
                    }
                    scope.insert(binding.clone(), ty);
                    Step::Bind(binding, expr)
                }
            } else if matches!(
                self.words.get(self.pos + 1),
                Some((_, "=" | "+=" | "-=", _))
            ) {
                self.assignment(&cx)?
            } else if self.eat("expect") && c.invariant {
                let cond = self.expr(&cx, &Kind::Bool)?;
                Step::If(
                    Expr::Not(Box::new(cond)),
                    vec![Step::Return(Expr::Value(Value::Bool(false)))],
                    vec![],
                )
            } else if self.eat("if") {
                let step = self.conditional(&cx)?;
                // Whoever comes past it took the other branch.
                if let Step::If(condition, yes, no) = &step {
                    let mut shown = vec![];
                    if terminates(yes) {
                        shown.extend(cx.shown(condition, false));
                    }
                    if terminates(no) {
                        shown.extend(cx.shown(condition, true));
                    }
                    if !shown.is_empty() {
                        cx.scope.to_mut().extend(shown);
                    }
                }
                step
            } else if self.eat("for") {
                let binding = self.name()?;
                ensure!(
                    !cx.scope.contains_key(&binding)
                        && !cx.scope.contains_key(&qualified(&binding, "id")),
                    "There is a `{binding}` here already. Choose another name"
                );
                ensure!(
                    self.peek() != ",",
                    "A `for` takes one name. Count along in a `var`, as in `place += 1`."
                );
                self.expect("in")?;
                if self.has_rows(&cx) {
                    self.rows(&cx, binding)?
                } else {
                    let (items, ty) = self.infer(&cx, 0)?;
                    let (items, inner) = match ty {
                        _ if self.peek() == "to" => self.range(&cx, (items, ty))?,
                        Kind::Vector(inner) => (items, *inner),
                        Kind::Int | Kind::Date => {
                            let advice = hints::instead(self.peek());
                            bail!("Say where it ends, as in `for {binding} in 0 to 6`.{advice}")
                        }
                        _ => bail!("Expected a Vec or table for iteration"),
                    };
                    ensure!(
                        !matches!(self.peek(), "by" | "where"),
                        "Only rows of a table can be sorted or filtered by a loop. Sort a list first, as in `for {binding} in sorted(names)`, and skip some with an `if`."
                    );
                    ensure!(
                        self.peek() != "limit",
                        "`limit` is for the rows of a table. Take a part of a list with `slice`, as in `for {binding} in slice(names, 0, 5)`"
                    );
                    let mut nested = cx.scope.as_ref().clone();
                    nested.insert(binding.clone(), inner);
                    Step::For(binding, items, self.round(p, c, Cow::Owned(nested))?)
                }
            } else if self.says(p) {
                ensure!(
                    c.writes,
                    "`say` tells somebody what they just did, so it belongs in a spark, a draft or a fuse, or in a function that one calls. Write `text` to show a sentence on a page."
                );
                self.writes = true;
                self.take()?;
                ensure!(
                    !matches!(self.peek(), "}" | ":"),
                    "Expected a sentence, as in `say \"Saved.\"`"
                );
                Step::Say(self.expr(&cx, &Kind::Text)?)
            } else if let Some(step) = self.leaves()? {
                step
            } else if c.rendering {
                Step::Render(Box::new(self.display(&cx)?))
            } else if self.peek() == "return" {
                let gives = c.function || c.returns.is_some();
                let value =
                    !self.next_is("}") && self.words[self.pos + 1].0 == self.words[self.pos].0;
                ensure!(
                    gives || !value || c.workflow || c.rendering,
                    "Say above what this gives back, as in `spark name(…) -> Text:`. To stop, use `require … else`."
                );
                ensure!(
                    gives || !self.looping,
                    "Only a function, or a spark that gives something back, can return. Write `break` to leave the `for`, or `continue` for its next round."
                );
                ensure!(
                    gives,
                    "Only a function, or a spark that gives something back, can return. Use `require … else` to stop, or `if` to skip the rest."
                );
                self.take()?;
                match &c.returns {
                    Some(expected) => Step::Return(self.kept(&cx, Some(expected))?.0),
                    None => {
                        // Nothing comes after it, so whatever does is a value.
                        ensure!(
                            self.peek() == "}",
                            "This function gives nothing back. Say what it gives, as in `fn name(…) -> Bool:`."
                        );
                        Step::Return(Expr::Value(Value::Null))
                    }
                }
            } else if self.eat("fail") {
                ensure!(
                    !self.peek().starts_with('"'),
                    "Stop with a sentence as in `require false else \"Too many.\"`"
                );
                let path = self.dotted()?;
                let (root, variant) = path.rsplit_once('.').context("Expected Error.Variant")?;
                let ty = if p.types.contains_key(&self.qualify(root)) {
                    self.qualify(root)
                } else {
                    root.to_string()
                };
                ensure!(c.fails.contains(&ty), "Must declare fails {{ {ty} }}");
                ensure!(
                    matches!(&p.types[&ty],Definition::Enum(values) if values.contains(variant)),
                    "Unknown error {path}"
                );
                Step::Fail(format!("{ty}.{variant}"))
            } else if self.eat("require") {
                let predicate = self.expr(&cx, &Kind::Bool)?;
                ensure!(
                    self.eat("else"),
                    "Expected `else`. Say why not, as in `require paid else \"Pay first.\"`"
                );
                let known = cx.knowing(&predicate, false);
                let message = self.expr(known.as_ref().unwrap_or(&cx), &Kind::Text)?;
                let shown = cx.shown(&predicate, true);
                if !shown.is_empty() {
                    cx.scope.to_mut().extend(shown);
                }
                Step::Require(predicate, message)
            } else if self.eat("emit") {
                ensure!(
                    !c.function,
                    p.wording(
                        "Functions cannot emit effects",
                        "A function can't `emit`. Do that in the spark that uses it."
                    )
                );
                let start = self.pos;
                ensure!(
                    !p.uses_layout || self.next_is("."),
                    "`emit` hands a signal to a program outside of this one, as in `emit Mail.send(email)`. For anything in the app, change a table here. `say \"Saved.\"` tells people what they did."
                );
                let name = self.path()?;
                self.site(start, Operation::Emit, &name);
                let signature = p.effects.get(&name).with_context(|| match p.uses_layout {
                    true => {
                        let near = hints::near(&name, p.effects.keys().map(String::as_str));
                        let advice = match near.is_empty() {
                            true => format!(
                                " Declare what goes to the program outside above it, as in `signal {name}(name: Text)`."
                            ),
                            false => near,
                        };
                        format!("Unknown signal {name}.{advice}")
                    }
                    false => format!("Unknown effect {name}"),
                })?;
                ensure!(
                    !p.outputs.contains_key(&name),
                    "Use {} for {name}{}",
                    p.wording("await", "`<-`"),
                    p.wording(
                        "",
                        ", because it gives an answer. Only a fuse can wait for that, as in `answer <- …`."
                    )
                );
                cx.declared(&name, String::new)?;
                Step::Emit(name, self.args(&cx, signature)?)
            } else if let Some((name, words)) = self.called(p).filter(|(name, _)| {
                // A customer's version of it may no longer write anything.
                let function = &p.functions[name];
                function.writes || function.output.is_none() || p.open.contains(name)
            }) {
                let start = self.pos;
                self.pos += words;
                Step::Do(self.invoke(&cx, &name, start)?)
            } else {
                ensure!(
                    p.tables.contains_key(self.peek()) && self.next_is("."),
                    "{}",
                    self.unknown_statement(&cx)
                );
                self.write(&cx, None)?
            };
            body.push(step);
        }
        self.open.truncate(depth);
        Ok(body)
    }
}
