use super::*;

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
        ensure!(
            self.contract.needs.contains(&qualified(table, "read"))
                || self.contract.needs.contains(&qualified(table, "write")),
            "Must declare {table}.read or {table}.write"
        );
        Ok(fields)
    }

    pub(super) fn bind_row(&mut self, table: &str, binding: &str) -> Result<()> {
        let fields = self.read_table(table)?;
        let scope = self.scope.to_mut();
        scope.extend(
            fields
                .iter()
                .map(|(k, t)| (qualified(binding, k), t.clone())),
        );
        scope.insert(qualified(binding, "$revision"), Kind::Revision);
        Ok(())
    }

    fn resolve(&self, key: &str) -> Result<Kind> {
        if let Some(ty) = self.scope.get(key) {
            return Ok(ty.clone());
        }
        let (parent, field) = key
            .rsplit_once('.')
            .with_context(|| format!("Unknown value {key}"))?;
        if let Kind::Named(name) = self.resolve(parent)?
            && let Definition::Struct(fields) = &self.program.types[&name]
            && let Some((_, ty)) = fields.iter().find(|(k, _)| k == field)
        {
            return Ok(ty.clone());
        }
        bail!("Unknown value {key}")
    }
}

impl Parser<'_> {
    fn reference(&mut self, cx: &ContextTypes, key: &str, start: usize) -> Result<Kind> {
        if self.source_kind == SourceKind::Candidate && key.split('.').nth(MAX_NESTING).is_some() {
            self.pos = start;
            bail!("Field path exceeds {MAX_NESTING} levels");
        }
        cx.resolve(key).inspect_err(|_| self.pos = start)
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
    pub(super) fn args(&mut self, cx: &ContextTypes, signature: &Fields) -> Result<Assignments> {
        self.expect("(")?;
        if self.next_is(":") {
            return self.named_args(cx, signature);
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

    // Canonicalize to declaration order so spelling out parameter names or
    // reordering them preserves both evaluation order and program identity.
    fn named_args(&mut self, cx: &ContextTypes, signature: &Fields) -> Result<Assignments> {
        let mut values = BTreeMap::new();
        while self.peek() != ")" {
            ensure!(
                self.next_is(":"),
                "Use either named or positional arguments throughout a call"
            );
            let name = self.identifier()?;
            self.expect(":")?;
            let (_, ty) = signature
                .iter()
                .find(|(k, _)| *k == name)
                .with_context(|| format!("Unknown argument {name}"))?;
            ensure!(!values.contains_key(name), "Repeated argument {name}");
            let value = self
                .expr(cx, ty)
                .with_context(|| format!("Argument {name}"))?;
            values.insert(name, value);
            if !self.eat(",") {
                break;
            }
        }
        let args = signature
            .iter()
            .map(|(name, _)| {
                let value = values
                    .remove(name.as_str())
                    .with_context(|| format!("Missing argument {name}"))?;
                Ok((name.clone(), value))
            })
            .collect::<Result<_>>()?;
        self.expect(")")?;
        Ok(args)
    }
    pub(super) fn expr(&mut self, cx: &ContextTypes, expected: &Kind) -> Result<Expr> {
        let start = self.pos;
        let (v, kind) = self.infer(cx, 0)?;
        if expected != &kind {
            self.pos = start;
            bail!("Expected {expected:?}, got {kind:?}");
        }
        Ok(v)
    }
    pub(super) fn infer(&mut self, cx: &ContextTypes, min: u8) -> Result<(Expr, Kind)> {
        self.nested(|parser| parser.expression(cx, min))
    }
    fn expression(&mut self, cx: &ContextTypes, min: u8) -> Result<(Expr, Kind)> {
        let (mut left, mut kind) = self.atom(cx)?;
        // A flat chain also constructs a nested tree on its left side.
        let mut operators = 0;
        loop {
            let strength = match self.peek() {
                "or" => 1,
                "and" => 2,
                "==" | "!=" => 3,
                ">" | "<" | ">=" | "<=" => 4,
                "+" | "-" => 5,
                "*" | "/" => 6,
                "%" => bail!("There is no `%`. The rest of a division is a - a / b * b."),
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
            let op = self.take()?;
            let (right, other) = self.infer(cx, strength + 1)?;
            ensure!(kind == other, "Cannot combine {kind:?} and {other:?}");
            if strength < 3 {
                ensure!(kind == Kind::Bool, "{op} needs two Booleans");
                left = Expr::Logic(Box::new(left), op == "and", Box::new(right));
            } else if strength == 3 {
                left = Expr::Compare(Box::new(left), op == "==", Box::new(right));
            } else {
                ensure!(
                    kind == Kind::Int || (op == "+" && kind == Kind::Text),
                    "Invalid {op} on {kind:?}"
                );
                left = Expr::Binary(Box::new(left), op.to_owned(), Box::new(right));
            }
            if strength < 5 {
                kind = Kind::Bool;
            }
        }
        Ok((left, kind))
    }
    fn atom(&mut self, cx: &ContextTypes) -> Result<(Expr, Kind)> {
        if self.eat("not") {
            let (value, kind) = self.nested(|parser| parser.atom(cx))?;
            ensure!(kind == Kind::Bool, "not needs a Boolean");
            return Ok((Expr::Not(Box::new(value)), Kind::Bool));
        }
        if self.eat("(") {
            let inner = self.infer(cx, 0)?;
            self.expect(")")?;
            return Ok(inner);
        }
        if self.eat("[") {
            ensure!(
                self.peek() != "]",
                "Use a typed Vec input for an empty list"
            );
            let (head, ty) = self.infer(cx, 0)?;
            let mut items = vec![head];
            while self.eat(",") {
                items.push(self.expr(cx, &ty)?);
            }
            self.expect("]")?;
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
            let value: String = serde_json::from_str(self.take()?)?;
            return Ok((Expr::Value(value.into()), Kind::Text));
        }
        if self.peek().starts_with('"') {
            let start = self.pos;
            let value: String = serde_json::from_str(self.take()?)?;
            if !value.contains('{') {
                // Keep the existing AST and fingerprint for plain text.
                return Ok((Expr::Template(vec![Expr::Value(value.into())]), Kind::Text));
            }
            let mut text = value.as_str();
            let mut parts = vec![];
            while let Some((prefix, tail)) = text.split_once('{') {
                let (key, rest) = tail.split_once('}').context("Unclosed interpolation")?;
                if !key.split('.').all(bundle::ident) {
                    self.pos = start;
                    bail!(
                        "Only a name or a field can go between braces in text, not `{key}`. Give it a name with `let` first."
                    );
                }
                self.reference(cx, key, start)?;
                parts.push(Expr::Value(prefix.into()));
                parts.push(Expr::Ref(key.into()));
                text = rest;
            }
            parts.push(Expr::Value(text.into()));
            return Ok((Expr::Template(parts), Kind::Text));
        }
        if matches!(self.peek(), "true" | "false") {
            return Ok((Expr::Value((self.take()? == "true").into()), Kind::Bool));
        }
        if self
            .peek()
            .starts_with(|c: char| c.is_ascii_digit() || c == '-')
        {
            let sign = if self.eat("-") { -1 } else { 1 };
            let n: Value = (sign * self.take()?.parse::<i64>()?).into();
            ensure!(Kind::Int.accepts(cx.program, &n), "Integer out of range");
            ensure!(
                self.peek() != ".",
                "Numbers are whole. Store cents as an Int."
            );
            return Ok((Expr::Value(n), Kind::Int));
        }
        let start = self.pos;
        let key = self.dotted()?;
        if let Some((table, op @ ("count" | "sum"))) = key.split_once('.')
            && cx.program.tables.contains_key(table)
            && self.eat("(")
        {
            let fields = cx.read_table(table)?;
            self.site(
                start,
                if op == "sum" {
                    Operation::Sum
                } else {
                    Operation::Count
                },
                table,
            );
            if op == "count" && self.eat(")") {
                return Ok((Expr::Count(table.into(), None), Kind::Int));
            }
            let name = self.name()?;
            let (_, ty) = fields
                .iter()
                .find(|(key, _)| *key == name)
                .with_context(|| format!("Unknown field {name} on {table}"))?;
            let expr = if op == "sum" {
                ensure!(*ty == Kind::Int, "Expected an Int field for {table}.sum");
                Expr::Sum(table.into(), name)
            } else {
                self.expect(":")?;
                let value = self.expr(cx, ty)?;
                Expr::Count(table.into(), Some((name, Box::new(value))))
            };
            self.expect(")")?;
            return Ok((expr, Kind::Int));
        }
        if key == "revision" && self.eat("(") {
            let row = self.name()?;
            self.expect(")")?;
            let version = format!("{row}.$revision");
            ensure!(
                cx.scope.contains_key(&version),
                "revision expects a row from table.get(id) or a table loop"
            );
            return Ok((Expr::Ref(version), Kind::Revision));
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
            ensure!(matches!(ty, Kind::Vector(_)), "len needs a Vec");
            self.expect(")")?;
            return Ok((Expr::Len(Box::new(list)), Kind::Int));
        }
        let p = cx.program;
        let local = (!self.module.is_empty() && matches!(self.peek(), "(" | "{"))
            .then(|| self.qualify(&key));
        for name in local.iter().chain([&key]) {
            if self.peek() == "("
                && let Some(f) = p.functions.get(name)
            {
                for required in f.needs.difference(&cx.contract.needs) {
                    ensure!(
                        required
                            .strip_suffix(".read")
                            .is_some_and(|n| cx.contract.needs.contains(&format!("{n}.write"))),
                        "Must declare {required} for {name}"
                    );
                }
                ensure!(
                    f.fails.is_subset(&cx.contract.fails),
                    "Must declare failures {:?} for {name}",
                    f.fails
                );
                let args = self.args(cx, &f.params)?;
                self.site(start, Operation::Call, name);
                return Ok((Expr::Invoke(name.clone(), args), f.output.clone()));
            }
            if self.peek() == "{"
                && let Some(Definition::Struct(fields)) = p.types.get(name)
            {
                self.expect("{")?;
                let mut args = vec![];
                while !self.eat("}") {
                    let field = self.name()?;
                    let (_, ty) = fields
                        .iter()
                        .find(|(k, _)| k == &field)
                        .with_context(|| format!("Unknown {name} field {field}"))?;
                    ensure!(
                        !args.iter().any(|(k, _)| k == &field),
                        "Duplicate field {field}"
                    );
                    self.expect(":")?;
                    args.push((field, self.expr(cx, ty)?));
                    if !self.eat(",") {
                        self.expect("}")?;
                        break;
                    }
                }
                ensure!(args.len() == fields.len(), "Missing {name} fields");
                return Ok((Expr::Record(args), Kind::Named(name.clone())));
            }
        }
        if let Some((name, variant)) = key.rsplit_once('.') {
            let local = (!self.module.is_empty()).then(|| self.qualify(name));
            for ty in local.as_deref().into_iter().chain([name]) {
                if let Some(Definition::Enum(variants)) = p.types.get(ty) {
                    ensure!(variants.contains(variant), "Unknown {ty} variant {variant}");
                    return Ok((Expr::Value(variant.into()), Kind::Named(ty.to_owned())));
                }
            }
        }
        let ty = self.reference(cx, &key, start)?;
        Ok((Expr::Ref(key), ty))
    }
}
