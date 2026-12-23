use super::*;
use crate::runtime::calendar;

/// How tightly `??` holds its sides, between `<` and `+`.
const OTHERWISE: u8 = 5;

/// What a row with this name has after a dot.
fn columns(p: &Program, table: &str, name: &str) -> impl Iterator<Item = (String, Kind)> {
    let columns = p.tables[table].iter();
    let columns = columns.map(move |(column, kind)| (qualified(name, column), kind.clone()));
    columns.chain([
        (qualified(name, "$revision"), Kind::Revision),
        (qualified(name, "$row"), Kind::Row(table.into())),
    ])
}

/// The names that a function or a component starts with.
pub(super) fn inside(p: &Program, params: &Fields) -> Scope {
    let mut scope = Scope::new();
    for (name, kind) in params {
        match kind {
            Kind::Row(table) => scope.extend(columns(p, table, name)),
            kind => drop(scope.insert(name.clone(), kind.clone())),
        }
    }
    scope
}

pub(super) struct ContextTypes<'a> {
    pub program: &'a Program,
    pub contract: &'a Contract,
    // Most nested blocks only read names. Share the parent type map until
    // a declaration first extends the current scope.
    pub scope: Cow<'a, Scope>,
}

impl<'a> ContextTypes<'a> {
    pub(super) fn read_table(&self, table: &str) -> Result<&'a Fields> {
        let fields = self
            .program
            .tables
            .get(table)
            .with_context(|| format!("Unknown table {table}"))?;
        self.contract.read(table)?;
        Ok(fields)
    }

    /// What it changes, or asks for elsewhere, stands in its `needs`.
    pub(super) fn declared(&self, need: &str, what: impl Fn() -> String) -> Result<()> {
        let needs = &self.contract.needs;
        ensure!(
            needs.contains(need),
            "Must declare {need}{}. {}",
            what(),
            hints::undeclared_need(self.program, needs, need)
        );
        Ok(())
    }

    pub(super) fn bind_row(&mut self, table: &str, binding: &str) -> Result<()> {
        self.read_table(table)?;
        self.scope
            .to_mut()
            .extend(columns(self.program, table, binding));
        Ok(())
    }

    /// The table that this is a row of.
    pub(super) fn table(&self, name: &str) -> Option<&str> {
        match self.scope.get(&qualified(name, "$row")) {
            Some(Kind::Row(table)) => Some(table),
            _ => None,
        }
    }

    /// Whether this name is a `var`, so that it can get another value.
    pub(super) fn changes(&self, name: &str) -> bool {
        self.scope.contains_key(&qualified(name, "$var"))
    }

    /// The same for a part of one, such as `trip.start`.
    fn loses(&self, path: &str) -> bool {
        self.changes(path.split('.').next().unwrap_or(path))
    }

    /// Why a value that can be missing doesn't go somewhere.
    pub(super) fn maybe(&self, value: &Expr) -> String {
        let Expr::Ref(name) = value else {
            return "This can be none. Say what to use then with `??`, or give it a name with `let` and check that for none first.".into();
        };
        let instead = self.resolve(name).ok();
        let instead = instead.and_then(|kind| self.some(kind.inner()));
        let instead = instead.map_or_else(String::new, |some| {
            format!(" Or say what to use then, as in `{name} ?? {some}`.")
        });
        if self.loses(name) {
            format!(
                "{name} can be none, also after a check, because it is a `var`. Keep it with `let`, and check that for none.{instead}"
            )
        } else {
            format!("{name} can be none. Check it first, as in `if {name} != none`.{instead}")
        }
    }

    /// Some value of this type, for an example.
    pub(super) fn some(&self, kind: &Kind) -> Option<String> {
        Some(match kind {
            Kind::Int => "0".into(),
            Kind::Text => "\"\"".into(),
            Kind::Bool => "false".into(),
            Kind::Date => "today()".into(),
            Kind::Time => "09:00".into(),
            Kind::DateTime => "now()".into(),
            Kind::Named(name) => format!("{name}.{}", self.program.variants.get(name)?[0]),
            _ => return None,
        })
    }

    /// The names that a condition showed to hold a value, with their types. A
    /// `var` can lose it again.
    pub(super) fn shown(&self, condition: &Expr, came: bool) -> Vec<(String, Kind)> {
        let mut found = vec![];
        there(condition, came, &mut found);
        let found = found.into_iter().filter(|name| !self.loses(name));
        found
            .filter_map(|name| match self.resolve(name).ok()? {
                Kind::Optional(kind) => Some((name.to_owned(), *kind)),
                _ => None,
            })
            .collect()
    }

    /// The same place in the program, once a condition came out this way.
    pub(super) fn knowing(&self, condition: &Expr, came: bool) -> Option<Self> {
        let shown = self.shown(condition, came);
        if shown.is_empty() {
            return None;
        }
        let mut scope = self.scope.as_ref().clone();
        scope.extend(shown);
        Some(Self {
            program: self.program,
            contract: self.contract,
            scope: Cow::Owned(scope),
        })
    }

    pub(super) fn resolve(&self, key: &str) -> Result<Kind> {
        if let Some(ty) = self.scope.get(key) {
            return Ok(ty.clone());
        }
        let (parent, field) = key
            .rsplit_once('.')
            .with_context(|| format!("Unknown value {key}"))?;
        let parent = self.resolve(parent)?;
        let fields = self.parts(&parent);
        let found = fields.and_then(|fields| fields.iter().find(|(k, _)| k == field));
        found
            .map(|(_, ty)| ty.clone())
            .with_context(|| format!("Unknown value {key}"))
    }

    /// What a value of this type has after a dot, if it is a struct.
    pub(super) fn parts<'k>(&'k self, kind: &'k Kind) -> Option<&'k Fields> {
        match kind {
            Kind::Tally(fields) => Some(fields),
            Kind::Named(name) => match &self.program.types[name] {
                Definition::Struct(fields) => Some(fields),
                Definition::Enum(_) => None,
            },
            _ => None,
        }
    }

    /// The values that this type goes by if it is an enum, and none if it has
    /// an order of its own. Nothing if it has no order.
    pub(super) fn order(&self, kind: &Kind) -> Option<Vec<String>> {
        match kind.inner() {
            Kind::Named(name) => self.program.variants.get(name.as_str()).cloned(),
            Kind::Text | Kind::Bool => Some(vec![]),
            Kind::Vector(of) => self.order(of),
            kind => kind.counts().then(Vec::new),
        }
    }

    /// Whether this is `none`, `true` or `Kind.Tool`, and not a name.
    fn literal(&self, key: &str) -> bool {
        let first = key.split('.').next().unwrap_or(key);
        let fixed = matches!(key, "none" | "true" | "false");
        (fixed || self.program.types.contains_key(first)) && !self.scope.contains_key(first)
    }
}

pub(super) fn quoted(word: &str) -> Result<String> {
    serde_json::from_str(word).context(
        "In a text, `\\` goes before `n` for a new line, before a quote or before another `\\`. Show a brace with `raw \"{like this}\"`.",
    )
}

impl<'source> Parser<'source> {
    /// What this name holds. In a drill's loop that is known already.
    fn held(&mut self, key: &str) -> Result<Expr> {
        let mut path = key.split('.');
        let name = path.next().unwrap_or(key);
        let Some(round) = self.rounds.iter().find(|round| round.name == name) else {
            return Ok(Expr::Ref(key.into()));
        };
        let value = path
            .fold(&round.value, |value, field| &value[field])
            .clone();
        self.holds(&value)?;
        Ok(Expr::Value(value))
    }

    fn reference(&mut self, cx: &ContextTypes, key: &str, start: usize) -> Result<Kind> {
        if self.source_kind == SourceKind::Candidate && key.split('.').nth(MAX_NESTING).is_some() {
            self.pos = start;
            bail!("Field path exceeds {MAX_NESTING} levels");
        }
        let called = self.peek() == "(";
        cx.resolve(key).map_err(|_| {
            self.pos = start;
            anyhow::anyhow!(self.unknown(cx, key, called))
        })
    }

    pub(super) fn dotted(&mut self) -> Result<String> {
        let name = self.identifier()?;
        if !self.eat(".") {
            return Ok(name.into());
        }
        let mut path = qualified(name, self.identifier()?);
        while self.eat(".") {
            path.push('.');
            path.push_str(self.identifier()?);
        }
        Ok(path)
    }
    /// The values between the brackets of a call. What is called stands just
    /// before them.
    pub(super) fn args(&mut self, cx: &ContextTypes, signature: &Fields) -> Result<Assignments> {
        let name = self.pos - 1;
        ensure!(
            self.peek() == "(",
            "Put its values between brackets, as in `{}({})`",
            self.callee(name),
            listed(signature)
        );
        self.expect("(")?;
        if self.next_is(":") {
            return self.named_args(cx, signature, name);
        }
        if let Some(count) = self.given().filter(|count| *count != signature.len()) {
            self.commas(cx)?;
            let missing = self.missing(cx, signature, count);
            let advice = match missing.as_slice() {
                [] => format!("It takes {}.", listed(signature)),
                all if all.len() == signature.len() => format!("Missing: {}.", all.join(", ")),
                some => format!(
                    "Missing: {}. They go in this order: {}.",
                    some.join(", "),
                    listed(signature)
                ),
            };
            return Err(self.miscounted(name, signature, count, &advice));
        }
        let mut args = Vec::with_capacity(signature.len());
        for (k, ty) in signature {
            if !args.is_empty() {
                self.expect(",")?;
            }
            ensure!(
                !self.next_is(":"),
                "Use either named or positional arguments throughout a call"
            );
            args.push((k.clone(), self.expr(cx, ty)?));
        }
        self.expect(")")?;
        Ok(args)
    }

    /// Says where a comma is missing between the values from here on.
    fn commas(&mut self, cx: &ContextTypes) -> Result<()> {
        let start = self.pos;
        while self.infer(cx, 0).is_ok() {
            self.comma()?;
            if !self.eat(",") {
                break;
            }
        }
        self.pos = start;
        Ok(())
    }

    /// After a value in a list comes a comma, or the end of that list.
    fn comma(&mut self) -> Result<()> {
        let (line, word, _) = self.words[self.pos];
        let value = word.starts_with(|c: char| c == '"' || c.is_alphanumeric());
        if value && !hints::follows(word) {
            self.pos -= 1;
            let place = match self.words[self.pos].0 == line {
                true => "Put a comma after this",
                false => "Put a comma after this, at the end of the line",
            };
            bail!("{place}, before `{word}`.");
        }
        Ok(())
    }

    /// The end of a list of values.
    pub(super) fn closes(&mut self, end: &str) -> Result<()> {
        self.comma()?;
        self.expect(end)
    }

    /// How many values go up to the closing bracket, if none has a name.
    fn given(&self) -> Option<usize> {
        let (mut open, mut commas, mut last) = (0_usize, 0, "(");
        for (_, word, _) in &self.words[self.pos..] {
            match *word {
                "(" | "[" | "{" => open += 1,
                ")" | "]" | "}" if open > 0 => open -= 1,
                ")" => return Some(commas + usize::from(!matches!(last, "(" | ","))),
                ":" | "]" | "}" if open == 0 => return None,
                "," if open == 0 => commas += 1,
                _ => {}
            }
            last = word;
        }
        None
    }

    /// The parameters without a value, when this many stand here. The types
    /// tell which of them that are, as far as they can.
    fn missing<'f>(
        &mut self,
        cx: &ContextTypes,
        signature: &'f Fields,
        count: usize,
    ) -> Vec<&'f str> {
        let mut kinds = vec![];
        while kinds.len() < count {
            let Ok((_, kind)) = self.infer(cx, 0) else {
                break;
            };
            kinds.push(kind);
            self.eat(",");
        }
        let all = kinds.len() == count;
        let mut kinds = kinds.iter().peekable();
        let missing: Vec<_> = signature
            .iter()
            .filter(|(_, ty)| kinds.next_if(|kind| ty.takes(kind)).is_none())
            .map(|(name, _)| name.as_str())
            .collect();
        if all && kinds.peek().is_none() {
            return missing;
        }
        let rest = signature.iter().skip(count);
        rest.map(|(name, _)| name.as_str()).collect()
    }

    /// Why this is not how many values go there, at the name of what is called.
    fn miscounted(
        &mut self,
        name: usize,
        signature: &Fields,
        count: usize,
        advice: &str,
    ) -> anyhow::Error {
        let called = self.callee(name);
        self.pos = name;
        let takes = match signature.len() {
            0 => return anyhow::anyhow!("{called} takes no values. Write `{called}()`."),
            1 => "1 value".into(),
            many => format!("{many} values"),
        };
        let gives = if count == 0 {
            "none".into()
        } else {
            count.to_string()
        };
        anyhow::anyhow!("{called} takes {takes} and this gives {gives}. {advice}")
    }

    /// The whole name that ends with this word, such as `Support.post`.
    fn callee(&self, name: usize) -> String {
        let mut start = name;
        while start > 1 && self.words[start - 1].1 == "." {
            start -= 2;
        }
        self.words[start..=name].iter().map(|word| word.1).collect()
    }

    // Canonicalize to declaration order so spelling out parameter names or
    // reordering them preserves both evaluation order and program identity.
    fn named_args(
        &mut self,
        cx: &ContextTypes,
        signature: &Fields,
        called: usize,
    ) -> Result<Assignments> {
        let mut values = BTreeMap::new();
        while self.peek() != ")" {
            ensure!(
                self.next_is(":"),
                "Use either named or positional arguments throughout a call"
            );
            let name = self.identifier()?;
            let Some((_, ty)) = signature.iter().find(|(k, _)| *k == name) else {
                self.pos -= 1;
                bail!(
                    "{} has no `{name}`. It takes {}.",
                    self.callee(called),
                    listed(signature)
                );
            };
            self.expect(":")?;
            ensure!(!values.contains_key(name), "Repeated argument {name}");
            let value = self
                .expr(cx, ty)
                .with_context(|| format!("Argument {name}"))?;
            values.insert(name, value);
            if !self.eat(",") {
                break;
            }
        }
        self.closes(")")?;
        let count = values.len();
        let missing = signature.iter().map(|(name, _)| name.as_str());
        let missing: Vec<_> = missing.filter(|name| !values.contains_key(name)).collect();
        if !missing.is_empty() {
            let advice = format!("Missing: {}.", missing.join(", "));
            return Err(self.miscounted(called, signature, count, &advice));
        }
        let args = signature
            .iter()
            .filter_map(|(name, _)| Some((name.clone(), values.remove(name.as_str())?)));
        Ok(args.collect())
    }
    pub(super) fn expr(&mut self, cx: &ContextTypes, expected: &Kind) -> Result<Expr> {
        let start = self.pos;
        if matches!(expected, Kind::Vector(_)) && self.peek() == "[" && self.next_is("]") {
            self.pos += 2;
            return Ok(Expr::List(vec![]));
        }
        if let Kind::Row(table) = expected {
            return self.row(cx, table);
        }
        let (v, kind) = self.infer(cx, 0)?;
        if !expected.takes(&kind) {
            self.pos = start;
            ensure!(
                !(kind.optional() && expected == kind.inner()),
                "{}",
                cx.maybe(&v)
            );
            bail!("{}", hints::mismatch(cx.program, expected, (&v, &kind)));
        }
        Ok(v)
    }
    /// A row by its name. It can't be made here, so nothing else goes there.
    fn row(&mut self, cx: &ContextTypes, table: &str) -> Result<Expr> {
        let start = self.pos;
        if self.gets(cx, table) {
            let row = self.got(cx, table)?;
            if self.peek() != "." {
                return Ok(row);
            }
            self.pos = start;
        }
        let name = self.peek();
        ensure!(
            cx.table(name) == Some(table) && matches!(self.words[self.pos + 1].1, "," | ")"),
            hints::no_row(cx, table, name)
        );
        Ok(Expr::Ref(self.name()?.into()))
    }
    /// Whether `table.get(` comes next, and no row has the name of its table.
    fn gets(&self, cx: &ContextTypes, table: &str) -> bool {
        let words = self.words.get(self.pos..self.pos + 4);
        let words = words.map(|words| [words[0].1, words[1].1, words[2].1, words[3].1]);
        words == Some([table, ".", "get", "("]) && !cx.scope.contains_key(&qualified(table, "get"))
    }

    /// `table.get(id)`, up to its last bracket.
    fn got(&mut self, cx: &ContextTypes, table: &str) -> Result<Expr> {
        self.site(self.pos, Operation::Get, table);
        self.pos += 3;
        cx.read_table(table)?;
        self.expect("(")?;
        let id = self.expr(cx, &Kind::Int)?;
        self.expect(")")?;
        Ok(Expr::Got(table.to_owned(), Box::new(id), None))
    }

    pub(super) fn infer(&mut self, cx: &ContextTypes, min: u8) -> Result<(Expr, Kind)> {
        self.nested(|parser| parser.expression(cx, min))
    }
    fn expression(&mut self, cx: &ContextTypes, min: u8) -> Result<(Expr, Kind)> {
        let start = self.pos;
        let around = std::mem::take(&mut self.tall);
        let first = self.atom(cx)?;
        let (mut left, mut kind) = self.item(cx, first)?;
        let mut tall = self.tall;
        self.chained(start)?;
        // A flat chain also constructs a nested tree on its left side.
        let mut operators = 0;
        loop {
            let strength = match self.peek() {
                "or" => 1,
                "and" => 2,
                "==" | "!=" => 3,
                ">" | "<" | ">=" | "<=" => 4,
                "??" => OTHERWISE,
                "+" | "-" => 6,
                "*" | "/" | "%" => 7,
                word @ ("in" | "is" | "mod" | "?" | "|" | "&") if !self.names(cx, word) => {
                    bail!("Unknown operator `{word}`.{}", hints::instead(word))
                }
                _ => break,
            };
            if strength < min {
                break;
            }
            operators += 1;
            ensure!(
                self.source_kind != SourceKind::Candidate || operators <= MAX_NESTING,
                "Operator chain exceeds {MAX_NESTING} operators. Use a local binding."
            );
            ensure!(
                tall < TALLEST,
                "This value has more than {TALLEST} parts. Give the first ones a name with `let`, or go through a list with `for`."
            );
            let sign = self.pos;
            let op = self.take()?;
            self.tall = 0;
            if strength == OTHERWISE {
                (left, kind) = self.otherwise(cx, (left, kind), sign)?;
                tall = tall.max(self.tall) + 1;
                continue;
            }
            // `and` only goes on when the left side was true, and `or` when it
            // wasn't. So a value that was checked there is known here.
            let known = (strength < 3)
                .then(|| cx.knowing(&left, op == "and"))
                .flatten();
            let second = self.pos;
            let (right, other) = self.infer(known.as_ref().unwrap_or(cx), strength + 1)?;
            tall = tall.max(self.tall) + 1;
            if strength != 3 {
                for (side, kind, at) in [(&left, &kind, start), (&right, &other, second)] {
                    if kind.optional() {
                        self.bracketed()?;
                        self.pos = at;
                        bail!("{}", cx.maybe(side));
                    }
                }
            }
            // A mistake is at the sign, not at whatever comes after all this.
            let end = std::mem::replace(&mut self.pos, sign);
            if strength == 3 && [&kind, &other].contains(&&Kind::Nothing) {
                ensure!(
                    kind.optional() || other.optional(),
                    "That is always there, so it is never none"
                );
            }
            if strength > 3 {
                let result = outcome(cx.program, op, (&left, &kind), (&right, &other));
                let result = result.map_err(|error| {
                    let advice = self.grouped(cx, start, (&kind, &other), end);
                    anyhow::anyhow!("{error}{}", advice.unwrap_or_default())
                })?;
                self.pos = end;
                let (a, b) = (Box::new(left), Box::new(right));
                left = if kind.dated() {
                    self.moves(&kind, op, &other, &b, builtins::DAYS);
                    Expr::Dated(a, op.to_owned(), b)
                } else {
                    Expr::Binary(a, op.to_owned(), b)
                };
                kind = result;
                continue;
            }
            ensure!(
                kind.takes(&other) || strength == 3 && other.takes(&kind),
                "{}",
                hints::apart(cx.program, op, (&left, &kind), (&right, &other))
            );
            if strength < 3 {
                ensure!(kind == Kind::Bool, "{op} needs two Booleans");
                left = Expr::Logic(Box::new(left), op == "and", Box::new(right));
            } else {
                left = Expr::Compare(Box::new(left), op == "==", Box::new(right));
            }
            self.pos = end;
            kind = Kind::Bool;
        }
        self.tall = around.max(tall + 1);
        Ok((left, kind))
    }

    /// `left ?? right`, from after the sign. The right side can go on with
    /// another one, so a chain of them ends with what is always there.
    fn otherwise(
        &mut self,
        cx: &ContextTypes,
        (left, kind): (Expr, Kind),
        sign: usize,
    ) -> Result<(Expr, Kind)> {
        let stops = match (&kind, &left) {
            (Kind::Nothing, _) => "This is always none. Write only what comes after `??`.",
            (Kind::Optional(_), _) => "",
            (_, Expr::Item(..)) => {
                "An item that isn't there stops the action. Check first, as in `len(cells) > 3` before `cells[3]`."
            }
            (_, Expr::Got(..)) => {
                "A row that isn't there stops the action. Check first, as in `jobs.count(id: id) > 0`."
            }
            _ => "",
        };
        if !stops.is_empty() {
            self.pos = sign;
            bail!("{stops}");
        }
        let start = self.pos;
        if let Some([(_, table, _), (_, ".", _), (_, "insert", _)]) =
            self.words.get(start..start + 3)
            && cx.program.tables.contains_key(*table)
        {
            bail!(
                "`??` only picks a value. To add a row if there is none, write a function with `let found = {table}.find(…)`, then `if found != none:` with `return found` in it, and `return {table}.insert(…)` below that."
            );
        }
        let (right, other) = self.infer(cx, OTHERWISE)?;
        if other.inner() != kind.inner() {
            let sign = self.words[std::mem::replace(&mut self.pos, start)].1;
            ensure!(
                other != Kind::Nothing,
                "`?? none` changes nothing, so leave it out"
            );
            // `a ?? b > 0` compares what `??` gives.
            let whole = self.infer(cx, 0);
            let last = self.words[std::mem::replace(&mut self.pos, start) - 1];
            let (line, _, first) = self.words[start];
            let rest = self.lines[line - 1].get(first - 1..last.2 - 1 + last.1.len());
            if let Some(rest) = rest.filter(|_| last.0 == line)
                && whole.is_ok_and(|(_, whole)| whole == *kind.inner())
            {
                bail!(
                    "`??` comes before `{sign}`. Put brackets around all that comes after it, as in `?? ({rest})`."
                );
            }
            let quoted = self.peek().strip_prefix('"');
            ensure!(
                other != Kind::Text
                    || quoted.is_some_and(|text| text.starts_with(|c: char| c.is_ascii_digit())),
                "Both sides of `??` have one type, not {:?} and Text. To show other words for none, write `if … != none:` with an `else:`.",
                kind.inner()
            );
            bail!(
                "Both sides of `??` have one type. {}",
                hints::mismatch(cx.program, kind.inner(), (&right, &other))
            );
        }
        // What is always there needs nothing else, and saying so does no harm.
        if !kind.optional() {
            return Ok((left, kind));
        }
        Ok((Expr::Otherwise(Box::new(left), Box::new(right)), other))
    }

    /// Nothing that can be none came before this, or it has no `??` yet.
    fn bracketed(&self) -> Result<()> {
        ensure!(
            self.peek() != "??",
            "`??` takes everything on its left. Put brackets around the part it is for, as in `total + (cents ?? 0)`."
        );
        Ok(())
    }

    /// Whether this word begins the next value, where two stand side by side.
    fn names(&self, cx: &ContextTypes, word: &str) -> bool {
        let functions = &cx.program.functions;
        let line = |at: usize| self.words[at].0;
        cx.scope.contains_key(word)
            || word.starts_with(char::is_alphabetic) && line(self.pos) != line(self.pos - 1)
            || self.next_is(".")
            || self.next_is("(")
                && (functions.contains_key(word) || functions.contains_key(&self.qualify(word)))
    }

    /// What follows a value: one item of a list, or one field of a struct.
    fn item(&mut self, cx: &ContextTypes, value: (Expr, Kind)) -> Result<(Expr, Kind)> {
        let (mut value, mut kind) = value;
        loop {
            if self.peek() == "." && cx.parts(kind.inner()).is_some() {
                (value, kind) = self.part(cx, value, kind)?;
                continue;
            }
            if self.peek() != "[" || !self.adjacent() {
                return Ok((value, kind));
            }
            let Kind::Vector(of) = kind else {
                ensure!(
                    kind != Kind::Text,
                    "Only a list has items. For a part of a text, write `slice(text, 0, 3)`. It counts from 0 and leaves the end out."
                );
                bail!("Only a list has items to take with `[0]`, and this is {kind:?}");
            };
            self.take()?;
            const PART: &str = "Write `slice(list, 0, 3)` for a part of a list";
            let ends = |word: &Token| word.1 == ":";
            ensure!(!self.words[self.pos..].iter().take(2).any(ends), PART);
            ensure!(
                !self.peek().starts_with('"'),
                "An item has a number and no name, as in `cells[0]` for the first one."
            );
            let at = self.expr(cx, &Kind::Int)?;
            ensure!(self.peek() != ":", PART);
            ensure!(
                !matches!(&at, Expr::Value(at) if at.as_i64() < Some(0)),
                "Items count from 0. `last(list)` gives the last one, and `slice(list, -3)` the last three."
            );
            self.expect("]")?;
            value = Expr::Item(Box::new(value), Box::new(at));
            kind = *of;
        }
    }

    /// `.cents` after a value without a name, or `.size.wide`.
    fn part(&mut self, cx: &ContextTypes, value: Expr, kind: Kind) -> Result<(Expr, Kind)> {
        let (mut path, mut kind) = (String::new(), kind);
        while self.peek() == "."
            && let Some(fields) = cx.parts(kind.inner())
        {
            if kind.optional() {
                let words = if path.is_empty() { "This" } else { &path };
                bail!(
                    "{words} can be none. Say what to use then with `??` and put brackets around both, or give it a name with `let` and check that for none first."
                );
            }
            self.take()?;
            let name = self.identifier()?;
            let Some((_, ty)) = fields.iter().find(|(key, _)| key == name) else {
                self.pos -= 1;
                let names = fields.iter().map(|(name, _)| name.as_str());
                bail!("{kind:?} has no `{name}`.{}", hints::choose(name, names));
            };
            if !path.is_empty() {
                path.push('.');
            }
            path.push_str(name);
            kind = ty.clone();
        }
        ensure!(
            self.source_kind != SourceKind::Candidate || path.split('.').nth(MAX_NESTING).is_none(),
            "Field path exceeds {MAX_NESTING} levels"
        );
        Ok((Expr::Part(Box::new(value), path), kind))
    }

    /// Only a name can have a dot after it, not the value that begins here.
    fn chained(&self, start: usize) -> Result<()> {
        let part = self.words.get(self.pos + 1).map_or("", |word| word.1);
        if self.peek() != "." || !identifier_token(part) {
            return Ok(());
        }
        let words = self.words[start..self.pos].iter();
        let value: String = words
            .map(|word| if word.1 == "," { ", " } else { word.1 })
            .collect();
        let value = if value.len() < 40 { &value } else { "…" };
        match Builtin::on(part, value) {
            Some(advice) => bail!(advice),
            None if value == "me()" => bail!(hints::ONLY_A_NAME),
            None => bail!("Give this a name with `let` first.{}", hints::instead(part)),
        }
    }

    /// Whether the word this far on begins with a digit.
    fn digits(&self, further: usize) -> bool {
        let word = self.words.get(self.pos + further);
        word.is_some_and(|word| word.1.starts_with(|c: char| c.is_ascii_digit()))
    }

    /// Whether the next word touches the last one.
    fn adjacent(&self) -> bool {
        let (last, next) = (self.words[self.pos - 1], self.words[self.pos]);
        last.0 == next.0 && last.2 + last.1.len() == next.2
    }
    /// Text with more than a name between its braces. What is in there can
    /// have quotes of its own, so it is read from the line.
    fn interpolated(&mut self, cx: &ContextTypes, start: usize) -> Result<(Expr, Kind)> {
        self.pos = start;
        let (line, word, column) = self.words[start];
        let end = column + word.len() - 2;
        let code = &self.lines[line - 1][..end];
        let bytes = code.as_bytes();
        let plain = |from: usize, to: usize| -> Result<Expr> {
            let text = quoted(&format!("\"{}\"", &code[from..to]))?;
            Ok(Expr::Value(text.into()))
        };
        let mut parts = vec![];
        let (mut from, mut at) = (column, column);
        while at < end {
            match bytes[at] {
                b'\\' => at += 2,
                b'{' => {
                    let length = pair(b'{', &bytes[at + 1..]).with_context(|| {
                        if bytes[at..].contains(&b'\\') {
                            "Write quotes between braces without a backslash"
                        } else {
                            "Unclosed `{` in text"
                        }
                    })?;
                    parts.push(plain(from, at)?);
                    at += length + 1;
                    parts.push(self.between(cx, start, line, &code[..at], at - length)?);
                    at += 1;
                    from = at;
                }
                _ => at += 1,
            }
        }
        parts.push(plain(from, end)?);
        self.pos = start + 1;
        Ok((Expr::Template(parts), Kind::Text))
    }

    /// The value between one pair of braces.
    fn between(
        &mut self,
        cx: &ContextTypes,
        start: usize,
        line: usize,
        code: &'source str,
        from: usize,
    ) -> Result<Expr> {
        let mut words = vec![];
        ensure!(
            lex(&mut words, line, code, from).is_ok(),
            "Unclosed `{{` in text"
        );
        let end = words.last().map_or(from, |word| word.2 + word.1.len() - 1);
        ensure!(
            skip_space(&code[end..]).is_empty(),
            "`//` starts a comment, so the rest is never read. One `/` already divides into whole numbers."
        );
        if self.dates {
            join_dates(&mut words, self.lines);
        } else {
            dates(&mut words, self.lines);
        }
        fuses::join(&mut words, self.lines, &self.asks);
        ensure!(!words.is_empty(), "Put a value between the braces");
        words.push((line, "<end>", code.len() + 1));
        let outer = std::mem::replace(&mut self.words, words);
        let inside = self.inside.replace(self.inside.unwrap_or(start));
        self.pos = 0;
        // An error in here keeps its own place.
        let (value, kind) = self.infer(cx, 0)?;
        ensure!(self.peek() == "<end>", "Expected `}}`");
        ensure!(!kind.optional(), "{}", cx.maybe(&value));
        ensure!(kind != Kind::Nothing, "There is nothing to show for none");
        self.words = outer;
        self.inside = inside;
        self.pos = start;
        Ok(readable(cx.program, value, &kind))
    }

    pub(super) fn atom(&mut self, cx: &ContextTypes) -> Result<(Expr, Kind)> {
        if self.eat("not") {
            let start = self.pos;
            let (value, kind) = self.nested(|parser| {
                let value = parser.atom(cx)?;
                parser.item(cx, value)
            })?;
            if kind.optional() {
                self.bracketed()?;
                bail!("{}", cx.maybe(&value));
            }
            if kind != Kind::Bool && matches!(self.peek(), ":" | "{" | ")" | "and" | "or") {
                self.pos = start;
                bail!(
                    "{}",
                    hints::mismatch(cx.program, &Kind::Bool, (&value, &kind))
                );
            }
            ensure!(
                kind == Kind::Bool,
                "`not` takes only what is next to it. Write `a != b` or `not (a == b)`"
            );
            return Ok((Expr::Not(Box::new(value)), Kind::Bool));
        }
        if self.eat("(") {
            let inner = self.infer(cx, 0)?;
            self.expect(")")?;
            return Ok(inner);
        }
        if self.eat("[") {
            let compared = self.pos > 1 && matches!(self.words[self.pos - 2].1, "==" | "!=");
            ensure!(
                self.peek() != "]" || !compared,
                "Ask how long the list is, as in `len(names) == 0`"
            );
            ensure!(
                self.peek() != "]",
                "Say what an empty list holds, as in `let names: Vec<Text> = []`"
            );
            let (head, ty) = self.infer(cx, 0)?;
            ensure!(ty != Kind::Nothing, "A list can't hold none");
            ensure!(!ty.optional(), "{}", cx.maybe(&head));
            let mut items = vec![head];
            while self.eat(",") {
                items.push(self.expr(cx, &ty)?);
            }
            self.closes("]")?;
            return Ok((Expr::List(items), Kind::Vector(Box::new(ty))));
        }
        // A source or JSON example can contain braces without interpolating
        // them. Keep "raw" usable as a normal binding before other tokens.
        if self.peek() == "raw"
            && self
                .words
                .get(self.pos + 1)
                .is_some_and(|w| w.1.starts_with('"'))
        {
            self.take()?;
            let value: String = serde_json::from_str(self.plain()?)?;
            return Ok((Expr::Value(value.into()), Kind::Text));
        }
        if self.peek().starts_with('"') {
            let start = self.pos;
            let word = self.take()?;
            if closing(&word.as_bytes()[1..]) != Some(word.len() - 2) {
                return self.interpolated(cx, start);
            }
            let value = quoted(word)?;
            if !value.contains('{') {
                // Keep the existing AST and fingerprint for plain text.
                return Ok((Expr::Template(vec![Expr::Value(value.into())]), Kind::Text));
            }
            let mut text = value.as_str();
            let mut parts = vec![];
            while let Some((prefix, tail)) = text.split_once('{') {
                let Some((key, rest)) = tail
                    .split_once('}')
                    .filter(|(key, _)| key.split('.').all(bundle::ident))
                    .filter(|(key, _)| !cx.literal(key))
                else {
                    return self.interpolated(cx, start);
                };
                let kind = self.reference(cx, key, start)?;
                let value = self.held(key)?;
                if kind.optional() {
                    self.pos = start;
                    bail!("{}", cx.maybe(&value));
                }
                parts.push(Expr::Value(prefix.into()));
                parts.push(readable(cx.program, value, &kind));
                text = rest;
            }
            parts.push(Expr::Value(text.into()));
            return Ok((Expr::Template(parts), Kind::Text));
        }
        if matches!(self.peek(), "true" | "false") {
            return Ok((Expr::Value((self.take()? == "true").into()), Kind::Bool));
        }
        ensure!(
            self.peek() != "->",
            "Something is missing before the arrow, as in `button \"Save\" -> save()`."
        );
        if self.peek() == "-" || self.peek().starts_with(|c: char| c.is_ascii_digit()) {
            let start = self.pos;
            let negative = self.eat("-");
            if !self.peek().starts_with(|c: char| c.is_ascii_digit()) {
                let (value, kind) = self.nested(|parser| {
                    let value = parser.atom(cx)?;
                    parser.item(cx, value)
                })?;
                if kind != Kind::Int {
                    if kind.optional() {
                        self.bracketed()?;
                    }
                    self.pos = start;
                    ensure!(!kind.optional(), "{}", cx.maybe(&value));
                    bail!("Only a number can have a `-` before it, and this is {kind:?}");
                }
                let zero = Box::new(Expr::Value(0.into()));
                let value = Expr::Binary(zero, "-".into(), Box::new(value));
                return Ok((value, Kind::Int));
            }
            if let Some(date) = self.date(!negative)? {
                return Ok(date);
            }
            let word = self.peek();
            let n = word.parse::<i64>().ok();
            let n = n.with_context(|| {
                format!("{word} is not a number. A time is written as 14:05, and cents as 1250.")
            })?;
            let n: Value = (if negative { -n } else { n }).into();
            ensure!(Kind::Int.accepts(cx.program, &n), "Integer out of range");
            self.pos += 1;
            if self.peek() == "." {
                let next = self.words[self.pos + 1].1;
                bail!("{}", hints::after_number(next));
            }
            ensure!(
                !(self.peek() == ":" && self.adjacent() && self.digits(1)),
                "Write a time with two digits for the hour, as in 09:00"
            );
            return Ok((Expr::Value(n), Kind::Int));
        }
        let start = self.pos;
        let key = self.dotted()?;
        if let Some((table, op @ ("count" | "sum" | "min" | "max" | "find"))) = key.rsplit_once('.')
            && cx.program.tables.contains_key(table)
            // A row can have the name of its table, and a column this one.
            && (matches!(op, "count" | "sum") || !cx.scope.contains_key(&key) || self.adjacent())
            && self.eat("(")
        {
            let fields = cx.read_table(table)?;
            let site = match op {
                "count" => Operation::Count,
                "sum" => Operation::Sum,
                "min" => Operation::Min,
                "max" => Operation::Max,
                _ => Operation::Find,
            };
            self.site(start, site, table);
            if op == "find" {
                return self.first_row(cx, table, fields);
            }
            let named = matches!(self.words.get(self.pos + 1), Some((_, "," | ")", _)));
            ensure!(
                op == "count" || named,
                "Name a column, as in `{table}.{op}(cents)`. Conditions come after it, as in `{table}.{op}(cents, paid: true)`."
            );
            if matches!(op, "min" | "max") {
                return self.extreme(cx, table, fields, op == "max");
            }
            if op == "count" && self.eat(")") {
                return Ok((Expr::Count(table.into(), None), Kind::Int));
            }
            let mut column = None;
            if op == "sum" {
                let (name, ty) = self.column(table, fields)?;
                ensure!(
                    *ty.inner() == Kind::Int,
                    "Expected an Int field for {table}.sum"
                );
                if !self.eat(",") {
                    self.expect(")")?;
                    let expr = match ty {
                        Kind::Int => Expr::Sum(table.into(), name),
                        _ => Expr::Among(table.into(), Some(name), vec![]),
                    };
                    return Ok((expr, Kind::Int));
                }
                column = Some(name);
            }
            let mut filters = self.filters(cx, table, fields)?;
            // One of these could always be written, so it stays what it was.
            let expr = match filters.as_slice() {
                [only] if op == "count" && only.op == "==" => {
                    let only = filters.remove(0);
                    Expr::Count(table.into(), Some((only.column, Box::new(only.value))))
                }
                _ => Expr::Among(table.into(), column, filters),
            };
            return Ok((expr, Kind::Int));
        }
        if let Some((table, "get")) = key.rsplit_once('.')
            && cx.program.tables.contains_key(table)
            && !cx.scope.contains_key(&key)
            && self.peek() == "("
        {
            self.pos = start;
            let row = self.got(cx, table)?;
            let Expr::Got(table, id, _) = row else {
                bail!("Expected a row");
            };
            ensure!(
                self.eat("."),
                "This is a whole row. Name one of its columns, as in `{table}.get(id).id`, or keep it with `let found = {table}.get(id)`."
            );
            let fields = &cx.program.tables[&table];
            let (column, kind) = self.column(&table, fields)?;
            return Ok((Expr::Got(table, id, Some(column)), kind.clone()));
        }
        if key == "revision" && self.eat("(") {
            let row = self.name()?;
            self.expect(")")?;
            let version = format!("{row}.$revision");
            ensure!(
                cx.scope.contains_key(&version),
                "revision expects a row from table.get(id) or a table loop"
            );
            return Ok((Expr::Ref(version.into()), Kind::Revision));
        }
        if key == "grouped" && !cx.program.functions.contains_key(&key) && self.eat("(") {
            let n = self.expr(cx, &Kind::Int)?;
            self.expect(")")?;
            return Ok((Expr::Grouped(Box::new(n)), Kind::Text));
        }
        if key == "replace_once" && !cx.program.functions.contains_key(&key) && self.eat("(") {
            let source = self.expr(cx, &Kind::Text)?;
            self.expect(",")?;
            let before = self.expr(cx, &Kind::Text)?;
            self.expect(",")?;
            let after = self.expr(cx, &Kind::Text)?;
            self.expect(")")?;
            return Ok((
                Expr::ReplaceOnce(Box::new(source), Box::new(before), Box::new(after)),
                Kind::Text,
            ));
        }
        if key == "join" && self.eat("(") {
            let items = self.expr(cx, &Kind::Vector(Box::new(Kind::Text)))?;
            self.expect(",")?;
            let sep = self.expr(cx, &Kind::Text)?;
            self.expect(")")?;
            return Ok((Expr::Join(Box::new(items), Box::new(sep)), Kind::Text));
        }
        if key == "len" && self.eat("(") {
            let (list, ty) = self.infer(cx, 0)?;
            ensure!(!ty.optional(), "{}", cx.maybe(&list));
            ensure!(
                matches!(ty, Kind::Vector(_) | Kind::Text),
                "len needs a Vec or a Text"
            );
            self.expect(")")?;
            return Ok((Expr::Len(Box::new(list)), Kind::Int));
        }
        if let Some(function) = self.builtin(cx, &key, start) {
            return self.call(cx, function, start);
        }
        let p = cx.program;
        let local = (!self.module.is_empty() && matches!(self.peek(), "(" | "{"))
            .then(|| self.qualify(&key));
        for name in local.iter().chain([&key]) {
            if self.peek() == "("
                && let Some(f) = p.functions.get(name)
            {
                let whole = self.whole == Some(start);
                let value = self.invoke(cx, name, start)?;
                let end = std::mem::replace(&mut self.pos, start);
                let output = f.output.clone().with_context(|| {
                    format!("{name} gives nothing back, so it needs a line of its own")
                })?;
                ensure!(
                    !f.writes || whole,
                    "{name} {}, so give its result a name first, as in `let result = {name}({})`",
                    f.does(),
                    if f.params.is_empty() { "" } else { "…" }
                );
                self.pos = end;
                return Ok((value, output));
            }
            if self.peek() == "{"
                && let Some(Definition::Struct(fields)) = p.types.get(name)
            {
                self.expect("{")?;
                let mut args = vec![];
                while !self.eat("}") {
                    let field = self.name()?;
                    let Some((_, ty)) = fields.iter().find(|(k, _)| k == &field) else {
                        self.pos -= 1;
                        bail!("{name} has no `{field}`. It has {}.", listed(fields));
                    };
                    ensure!(
                        !args.iter().any(|(k, _)| k == &field),
                        "Duplicate field {field}"
                    );
                    self.expect(":")?;
                    args.push((field, self.expr(cx, ty)?));
                    if !self.eat(",") {
                        self.closes("}")?;
                        break;
                    }
                }
                let missing = fields.iter().map(|(field, _)| field.as_str());
                let missing = missing.filter(|field| !args.iter().any(|(key, _)| key == field));
                let missing: Vec<_> = missing.collect();
                if !missing.is_empty() {
                    self.pos = start;
                    bail!(
                        "{name} needs all of its fields. Missing: {}.",
                        missing.join(", ")
                    );
                }
                return Ok((Expr::Record(args), Kind::Named(name.clone())));
            }
        }
        if let Some((name, variant)) = key.rsplit_once('.') {
            let local = (!self.module.is_empty()).then(|| self.qualify(name));
            for ty in local.as_deref().into_iter().chain([name]) {
                if let Some(Definition::Enum(variants)) = p.types.get(ty) {
                    if !variants.contains(variant) {
                        self.pos -= 1;
                        let known = p.variants[ty].iter().map(String::as_str);
                        bail!("{ty} has no `{variant}`.{}", hints::choose(variant, known));
                    }
                    return Ok((Expr::Value(variant.into()), Kind::Named(ty.to_owned())));
                }
            }
        }
        if key == "none" && !cx.scope.contains_key(&key) {
            return Ok((Expr::Value(Value::Null), Kind::Nothing));
        }
        if self.peek() == "("
            && let Some((value, name)) = key.rsplit_once('.')
            && let Some(advice) = Builtin::on(name, value)
            && cx.resolve(value).is_ok()
        {
            self.pos = start;
            bail!(advice);
        }
        let ty = self.reference(cx, &key, start)?;
        Ok((self.held(&key)?, ty))
    }

    /// Call this function, with whatever it needs.
    pub(super) fn invoke(&mut self, cx: &ContextTypes, name: &str, start: usize) -> Result<Expr> {
        let f = &cx.program.functions[name];
        if f.writes && !cx.contract.writes {
            self.pos = start;
            bail!(
                "{name} {}, so only a spark, a draft, a fuse or another function can call it",
                f.does()
            );
        }
        for required in &f.needs {
            // An effect can end in `.read` too.
            let table = required.strip_suffix(".read");
            match table.filter(|table| cx.program.tables.contains_key(*table)) {
                Some(table) => cx.contract.read(table)?,
                None if cx.contract.rendering => bail!(
                    "{name} says that it needs {required}, and a page only reads. Leave that out in {name}, or call it in an action."
                ),
                None => cx.declared(required, || format!(" for {name}"))?,
            }
        }
        ensure!(
            f.fails.is_subset(&cx.contract.fails),
            "Must declare failures {:?} for {name}",
            f.fails
        );
        let args = self.args(cx, &f.params)?;
        if f.random {
            ensure!(
                cx.contract.random,
                "{name} uses random{}",
                match cx.contract.again {
                    true => format!(". {}", builtins::AGAIN),
                    false => ", so only a spark, a draft or a fuse can call it".into(),
                }
            );
            self.random = true;
        }
        self.writes |= f.writes;
        self.site(start, Operation::Call, name);
        Ok(Expr::Invoke(name.to_owned(), args))
    }

    /// A date or a time that is written out, such as 2026-07-31.
    fn date(&mut self, alone: bool) -> Result<Option<(Expr, Kind)>> {
        let text = self.peek();
        let (kind, value) = match text.len() {
            10 => (Kind::Date, text.to_owned()),
            5 if text.contains(':') => (Kind::Time, text.to_owned()),
            16 => (Kind::DateTime, format!("{text}:00")),
            19 => (Kind::DateTime, text.to_owned()),
            _ => return Ok(None),
        };
        if !text.contains(['-', ':']) {
            return Ok(None);
        }
        ensure!(
            alone,
            "Only a number can have a `-` before it, and this is {kind:?}"
        );
        ensure!(
            match kind {
                Kind::Date => calendar::read_date(&value),
                Kind::Time => calendar::read_time(&value),
                _ => calendar::read_moment(&value),
            }
            .is_some(),
            "There is no {text}"
        );
        self.take()?;
        Ok(Some((Expr::Value(value.into()), kind)))
    }

    pub(super) fn column<'f>(
        &mut self,
        table: &str,
        fields: &'f Fields,
    ) -> Result<(String, &'f Kind)> {
        let start = self.pos;
        let name = self.name()?;
        let Some((_, ty)) = fields.iter().find(|(key, _)| *key == name) else {
            self.pos = start;
            let columns = fields.iter().map(|(name, _)| name.as_str());
            bail!(
                "{table} has no column `{name}`.{}",
                hints::choose(&name, columns)
            );
        };
        Ok((name, ty))
    }

    /// `table.min(column, …)` from after its bracket. It is none when no row fits.
    fn extreme(
        &mut self,
        cx: &ContextTypes,
        table: &str,
        fields: &Fields,
        highest: bool,
    ) -> Result<(Expr, Kind)> {
        let start = self.pos;
        let (op, desc) = if highest {
            ("max", " desc")
        } else {
            ("min", "")
        };
        let (column, ty) = self.column(table, fields)?;
        let kind = ty.inner().clone();
        if !kind.counts() {
            self.pos = start;
            bail!(
                "{table}.{op} takes a column with an Int, a Date, a Time or a DateTime, and {column} is {ty:?}. To get one row in order, write `for found in {table} by {column}{desc} limit 1`"
            );
        }
        let filters = if self.eat(",") {
            self.filters(cx, table, fields)?
        } else {
            self.expect(")")?;
            vec![]
        };
        let found = Expr::Extreme(table.into(), column, highest, filters);
        Ok((found, Kind::Optional(Box::new(kind))))
    }

    /// `table.find(name: me())` from after its bracket: the ID of the first row
    /// that fits, or none.
    fn first_row(
        &mut self,
        cx: &ContextTypes,
        table: &str,
        fields: &Fields,
    ) -> Result<(Expr, Kind)> {
        ensure!(
            self.peek() != ")",
            "Say which row, as in `{table}.find({}: …)`. The first one of all is `{table}.min(id)`.",
            fields.get(1).map_or("id", |(name, _)| name)
        );
        let alone = self.next_is(")") || self.next_is(".") || self.next_is("(");
        let start = self.pos;
        let filters = self.filters(cx, table, fields).map_err(|error| {
            if !alone {
                return error;
            }
            self.pos = start;
            anyhow::anyhow!(
                "`find` looks for a row by what is in its columns, as in `{table}.find({}: …)`. The row with an ID is `{table}.get(id)`.",
                fields.get(1).map_or("id", |(name, _)| name)
            )
        })?;
        let found = Expr::Extreme(table.into(), "id".into(), false, filters);
        Ok((found, Kind::Optional(Kind::Int.into())))
    }

    /// The conditions of `count` and `sum`, up to the closing bracket. Each has
    /// a column on its left: `paid: false, due < today()`.
    pub(super) fn filters(
        &mut self,
        cx: &ContextTypes,
        table: &str,
        fields: &Fields,
    ) -> Result<Vec<Filter>> {
        let mut filters = vec![];
        loop {
            const SIGNS: [&str; 7] = [":", "==", "!=", "<", "<=", ">", ">="];
            let begins = SIGNS.iter().any(|sign| self.next_is(sign));
            let found = self.column(table, fields);
            let (column, ty) = match begins {
                true => found?,
                false => found.context(
                    "Begin a condition with a column, as in `paid: false` or `due < today()`. For anything else, use a loop with `where`",
                )?,
            };
            if !SIGNS.contains(&self.peek()) {
                ensure!(
                    *ty != Kind::Bool,
                    "Expected `:`. Write `{column}: true` or `{column}: false`."
                );
                self.expect(":")?;
            }
            let op = self.take()?;
            let sign = if op == ":" { "==" } else { op };
            let other = self.peek();
            let alone = !self.next_is("(") && !self.next_is(".") && cx.resolve(other).is_err();
            ensure!(
                !alone || fields.iter().all(|(name, _)| name != other),
                "{other} is a column of {table}, and this looks at one value. Go through them, as in `for one in {table} where one.{column} {sign} one.{other}:`."
            );
            let value = match op {
                ":" => self.expr(cx, ty)?,
                _ => {
                    let start = self.pos;
                    let (value, kind) = self.infer(cx, OTHERWISE)?;
                    let end = std::mem::replace(&mut self.pos, start);
                    let other = |ty| hints::mismatch(cx.program, ty, (&value, &kind));
                    if matches!(op, "==" | "!=") {
                        let missing = matches!(&kind, Kind::Optional(kind) if **kind == *ty);
                        ensure!(!missing, "{}", cx.maybe(&value));
                        ensure!(ty.takes(&kind), "{}", other(ty));
                    } else {
                        ensure!(!kind.optional(), "{}", cx.maybe(&value));
                        ensure!(ty.inner().counts(), "{}", unfit(op, ty.inner()));
                        ensure!(*ty.inner() == kind, "{}", other(ty.inner()));
                    }
                    self.pos = end;
                    ensure!(
                        !matches!(self.peek(), "and" | "or"),
                        "Put a comma between conditions that must all hold. For anything else, use a loop with `where`."
                    );
                    value
                }
            };
            filters.push(Filter {
                column,
                op: sign.into(),
                value,
            });
            if !self.eat(",") {
                break;
            }
        }
        self.closes(")")?;
        Ok(filters)
    }
}

/// The names of these, for a message.
pub(super) fn listed(fields: &Fields) -> String {
    let names: Vec<_> = fields.iter().map(|(name, _)| name.as_str()).collect();
    names.join(", ")
}

/// Why this can't be calculated or put in order.
pub(super) fn unfit(op: &str, kind: &Kind) -> String {
    match op {
        "<" | "<=" | ">" | ">=" => {
            format!("`{op}` compares two numbers, dates or times, and this is {kind:?}")
        }
        _ if kind.dated() && op.starts_with(['+', '-']) => {
            format!("Put a number after `{op}`, not another {kind:?}")
        }
        _ => format!("`{op}` calculates with numbers, and this is {kind:?}"),
    }
}

/// One side of an operator, with its type.
pub(super) type Side<'e> = (&'e Expr, &'e Kind);

/// The type of `a op b`, for everything that calculates or puts in order.
pub(super) fn outcome(p: &Program, op: &str, left: Side<'_>, right: Side<'_>) -> Result<Kind> {
    let (a, b) = (left.1, right.1);
    let arithmetic = matches!(op, "+" | "-");
    let result = match (a, b) {
        (Kind::Int, Kind::Int) if arithmetic || matches!(op, "*" | "/" | "%") => Kind::Int,
        (Kind::Text, Kind::Text) if op == "+" => Kind::Text,
        (Kind::Vector(_), _) if op == "+" && a == b => a.clone(),
        (_, Kind::Int) if a.dated() && arithmetic => a.clone(),
        _ if a == b && a.dated() && op == "-" => Kind::Int,
        _ if a == b && a.counts() && matches!(op, "<" | "<=" | ">" | ">=") => Kind::Bool,
        _ => {
            ensure!(a == b, "{}", hints::apart(p, op, left, right));
            bail!("{}", unfit(op, a))
        }
    };
    Ok(result)
}

/// A value in a text, for people. A moment goes without the T and the seconds
/// that it is stored with, and a value of an enum by its name.
pub(super) fn readable(p: &Program, value: Expr, kind: &Kind) -> Expr {
    match kind {
        Kind::DateTime => {
            let pattern = Expr::Value("YYYY-MM-DD HH:mm".into());
            Expr::Call(Builtin::Format, vec![value, pattern])
        }
        Kind::Named(name) if p.names.contains_key(name) => {
            Expr::Named(Box::new(value), name.clone())
        }
        _ => value,
    }
}

/// Names that are certain to hold a value if a condition came out this way.
fn there<'e>(condition: &'e Expr, came: bool, found: &mut Vec<&'e str>) {
    match condition {
        Expr::Compare(a, equal, b) => {
            if let (Expr::Ref(name), Expr::Value(Value::Null))
            | (Expr::Value(Value::Null), Expr::Ref(name)) = (a.as_ref(), b.as_ref())
                && *equal != came
            {
                found.push(name);
            }
        }
        Expr::Not(inner) => there(inner, !came, found),
        Expr::Logic(a, and, b) if *and == came => {
            there(a, came, found);
            there(b, came, found);
        }
        _ => {}
    }
}
