use super::{expressions::ContextTypes, *};

impl Parser<'_> {
    fn conditional(&mut self, cx: &ContextTypes) -> Result<Step> {
        let condition = self.expr(cx, &Kind::Bool)?;
        let yes = self.block(cx.program, cx.contract, Cow::Borrowed(&cx.scope))?;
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
        self.expect("{")?;
        let mut cx = ContextTypes {
            program: p,
            contract: c,
            scope,
        };
        let mut body = vec![];
        while !self.eat("}") {
            self.statement(self.pos);
            let step = if self.eat("let") {
                let binding = self.name()?;
                ensure!(
                    !cx.scope.contains_key(&binding)
                        && !cx.scope.contains_key(&qualified(&binding, "id")),
                    "Duplicate binding {binding}"
                );
                self.expect("=")?;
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
                    ensure!(c.needs.contains(&effect), "Must declare {effect}");
                    let args = self.args(&cx, &p.effects[&effect])?;
                    cx.scope.to_mut().insert(binding.clone(), output.clone());
                    Step::Await(binding, effect, args)
                } else if p.tables.contains_key(self.peek())
                    && self.words.get(self.pos + 1).is_some_and(|x| x.1 == ".")
                    && self.words.get(self.pos + 2).is_some_and(|x| x.1 == "get")
                {
                    let table = self.name()?;
                    self.expect(".")?;
                    self.expect("get")?;
                    self.site(self.pos - 3, Operation::Get, &table);
                    self.expect("(")?;
                    let id = self.expr(&cx, &Kind::Int)?;
                    self.expect(")")?;
                    cx.bind_row(&table, &binding)?;
                    Step::Get(binding, table, id)
                } else {
                    let (expr, ty) = self.infer(&cx, 0)?;
                    cx.scope.to_mut().insert(binding.clone(), ty);
                    Step::Bind(binding, expr)
                }
            } else if self.eat("if") {
                self.conditional(&cx)?
            } else if self.eat("for") {
                let binding = self.name()?;
                ensure!(
                    !cx.scope.contains_key(&binding)
                        && !cx.scope.contains_key(&qualified(&binding, "id")),
                    "Duplicate binding {binding}"
                );
                self.expect("in")?;
                if p.tables.contains_key(self.peek())
                    && !cx.scope.contains_key(self.peek())
                    && self.words.get(self.pos + 1).is_some_and(|x| x.1 == "{")
                {
                    let table = self.name()?;
                    self.site(self.pos - 1, Operation::Scan, &table);
                    let mut nested = ContextTypes {
                        program: p,
                        contract: c,
                        scope: Cow::Borrowed(&cx.scope),
                    };
                    let start = self.pos - 1;
                    let bound = nested.bind_row(&table, &binding);
                    bound.inspect_err(|_| self.pos = start)?;
                    Step::ForRows(binding, table, self.block(p, c, nested.scope)?)
                } else {
                    let (items, ty) = self.infer(&cx, 0)?;
                    let Kind::Vector(inner) = ty else {
                        bail!("Expected a Vec or table for iteration")
                    };
                    let mut nested = cx.scope.as_ref().clone();
                    nested.insert(binding.clone(), *inner);
                    Step::For(binding, items, self.block(p, c, Cow::Owned(nested))?)
                }
            } else if c.rendering {
                Step::Render(Box::new(self.display(&cx)?))
            } else if self.eat("return") {
                let expected = c.returns.as_ref().context("Only functions can return")?;
                Step::Return(self.expr(&cx, expected)?)
            } else if self.eat("fail") {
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
                self.expect("else")?;
                Step::Require(predicate, self.expr(&cx, &Kind::Text)?)
            } else if self.eat("emit") {
                ensure!(c.returns.is_none(), "Functions cannot emit effects");
                let start = self.pos;
                let name = self.path()?;
                self.site(start, Operation::Emit, &name);
                let signature = p
                    .effects
                    .get(&name)
                    .with_context(|| format!("Unknown effect {name}"))?;
                ensure!(
                    !p.outputs.contains_key(&name),
                    "Use {} for {name}",
                    p.wording("await", "`<-`")
                );
                ensure!(c.needs.contains(&name), "Must declare {name}");
                Step::Emit(name, self.args(&cx, signature)?)
            } else {
                ensure!(
                    !self.next_is("=") || !cx.scope.contains_key(self.peek()),
                    "{} keeps its first value. Store a running total in a row.",
                    self.peek()
                );
                ensure!(c.returns.is_none(), "Functions cannot write tables");
                let start = self.pos;
                let table = self.name()?;
                let fields = p
                    .tables
                    .get(&table)
                    .with_context(|| format!("Unknown statement or table {table}"))?;
                ensure!(
                    c.needs.contains(&qualified(&table, "write")),
                    "Must declare {table}.write"
                );
                self.expect(".")?;
                let insert = self.eat("insert");
                self.site(
                    start,
                    if insert {
                        Operation::Insert
                    } else {
                        Operation::Update
                    },
                    &table,
                );
                if !insert {
                    ensure!(
                        !matches!(self.peek(), "delete" | "remove"),
                        "Rows cannot be deleted. Add a Bool column that hides them."
                    );
                    self.expect("update")?;
                }
                self.expect("(")?;
                let id = if insert {
                    None
                } else {
                    let key = self.expr(&cx, &Kind::Int)?;
                    self.expect(",")?;
                    Some(key)
                };
                let mut args = Assignments::new();
                loop {
                    let key = self.name()?;
                    ensure!(insert || key != "id", "Row IDs cannot change");
                    ensure!(
                        !args.iter().any(|(k, _)| k == &key),
                        "Duplicate field {key}"
                    );
                    let (_, ty) = fields
                        .iter()
                        .find(|(k, _)| k == &key)
                        .with_context(|| format!("Unknown {table} field {key}"))?;
                    self.expect(":")?;
                    args.push((key, self.expr(&cx, ty)?));
                    if !self.eat(",") {
                        break;
                    }
                }
                self.expect(")")?;
                if let Some(id) = id {
                    Step::Update(table, id, args)
                } else {
                    ensure!(
                        fields.len() == args.len(),
                        "Insert must set every {table} field"
                    );
                    Step::Insert(table, args)
                }
            };
            body.push(step);
        }
        Ok(body)
    }
}
