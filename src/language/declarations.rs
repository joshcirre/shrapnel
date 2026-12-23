use super::{
    expressions::{ContextTypes, inside},
    *,
};

impl Parser<'_> {
    pub(super) fn qualify(&self, n: &str) -> String {
        format!("{}{n}", self.module)
    }

    pub(super) fn kind(&mut self, p: &Program) -> Result<Kind> {
        let kind = self.required(p)?;
        ensure!(
            self.peek() != "|" && !(self.peek() == "or" && self.next_is("none")),
            "A type whose value can be none ends in `?`, as in `due: Date?`"
        );
        if !self.eat("?") {
            return Ok(kind);
        }
        ensure!(
            !matches!(kind, Kind::Vector(_) | Kind::Revision),
            "{}",
            if kind == Kind::Revision {
                "A Revision is always there"
            } else {
                "A Vec can be empty, so it needs no `?`"
            }
        );
        Ok(Kind::Optional(Box::new(kind)))
    }

    fn required(&mut self, p: &Program) -> Result<Kind> {
        let keyword = self.identifier()?;
        match keyword {
            "Int" => Ok(Kind::Int),
            "Date" if !self.own_type(p, keyword) => Ok(Kind::Date),
            "Time" if !self.own_type(p, keyword) => Ok(Kind::Time),
            "DateTime" if !self.own_type(p, keyword) => Ok(Kind::DateTime),
            "Revision" => Ok(Kind::Revision),
            "Bool" => Ok(Kind::Bool),
            "Text" => Ok(Kind::Text),
            "Vec" => {
                self.expect("<")?;
                let element = self.nested(|parser| parser.kind(p))?;
                self.expect(">")?;
                Ok(Kind::Vector(Box::new(element)))
            }
            _ => {
                let mut name = keyword.to_owned();
                if self.eat(".") {
                    name.push('.');
                    name.push_str(self.identifier()?);
                }
                if !self.module.is_empty() {
                    let qualified = self.qualify(&name);
                    if p.types.contains_key(&qualified) {
                        name = qualified;
                    }
                }
                if !p.types.contains_key(&name) {
                    self.pos -= 1;
                    ensure!(
                        !self.later(&["table", "struct", "enum"], &name),
                        "Unknown type {name}. It comes further down. Put it above this."
                    );
                    bail!("{}", hints::unknown_type(p, &name));
                }
                Ok(Kind::Named(name))
            }
        }
    }

    /// Whether the program has a type of this name itself, or a module of this
    /// name with a type in it.
    fn own_type(&self, p: &Program, name: &str) -> bool {
        self.peek() == "."
            || p.types.contains_key(name)
            || p.types.contains_key(&self.qualify(name))
    }

    pub(super) fn fields(&mut self, p: &Program, record: bool) -> Result<Fields> {
        self.columns(p, record, None)
    }

    /// What a function or a component takes. That can be a row, which counts
    /// as reading its table.
    pub(super) fn params(&mut self, p: &Program) -> Result<Fields> {
        self.rows = true;
        let params = self.columns(p, false, None);
        self.rows = false;
        params
    }

    /// `loans`, for one of its rows.
    fn row_kind(&mut self, p: &Program) -> Result<Option<Kind>> {
        let table = self.peek();
        if !self.rows || !p.tables.contains_key(table) || self.own_type(p, table) {
            return Ok(None);
        }
        let table = self.name()?;
        ensure!(
            self.peek() != "?",
            "A row that was read is always there, so it needs no `?`"
        );
        Ok(Some(Kind::Row(table)))
    }

    fn columns(
        &mut self,
        p: &Program,
        record: bool,
        mut defaults: Option<&mut Defaults>,
    ) -> Result<Fields> {
        let (open, close) = if record { ("{", "}") } else { ("(", ")") };
        self.expect(open)?;
        let mut out = Fields::new();
        let depth = self.open.len();
        while !self.eat(close) {
            if record && self.begins(depth) {
                self.pos = mistakes::end(&self.words, self.pos, true);
                continue;
            }
            let name = self.name()?;
            ensure!(
                !out.iter().any(|(n, _)| n == &name),
                "Duplicate field {name}"
            );
            self.expect(":")?;
            let list = "Write a list as `Vec<Text>`.";
            ensure!(self.peek() != "[", list);
            let kind = match self.row_kind(p)? {
                Some(row) => row,
                None => self.kind(p)?,
            };
            ensure!(self.peek() != "[", list);
            ensure!(
                self.peek() != "default" || self.next_is(":") || self.next_is(","),
                "Write `=` before the default of a column, as in `left: Int = 0`"
            );
            if self.peek() == "=" {
                let defaults = defaults.as_deref_mut().context(
                    "Only a column of a table and a field of a form have a default. Give the value where this is used, or add a `?` to the type to begin with none.",
                )?;
                ensure!(name != "id", "The table picks the ID of a new row itself");
                self.take()?;
                defaults.insert(name.clone(), self.fixed(p, &kind)?);
            }
            out.push((name, kind));
            if !self.eat(",") && !record && self.peek() != close {
                bail!("Expected comma");
            }
        }
        self.open.truncate(depth);
        Ok(out)
    }

    /// A column's default, which is the same on every day and in every row.
    fn fixed(&mut self, p: &Program, kind: &Kind) -> Result<Value> {
        let start = self.pos;
        let cx = ContextTypes {
            program: p,
            contract: &Contract::default(),
            scope: Cow::Owned(Scope::new()),
        };
        let value = self.expr(&cx, kind)?;
        constant(value).with_context(|| {
            self.pos = start;
            "A default is one fixed value, such as `0`, `\"\"`, `false` or `2026-01-31`. Write what has to be worked out in each `insert`."
        })
    }

    fn capabilities(&mut self, p: &Program) -> Result<Names> {
        let braces = self.eat("{");
        let mut result = Names::new();
        loop {
            let start = self.pos;
            let root = self.name()?;
            if self.eat(".") {
                let member = self.name()?;
                let name = format!("{root}.{member}");
                let known = p.effects.contains_key(&name)
                    || (p.tables.contains_key(&root)
                        && matches!(member.as_str(), "read" | "write"));
                if !known {
                    self.pos = start;
                    bail!("{}", hints::unknown_need(p, &name));
                }
                result.insert(name);
            } else {
                let Some(layer) = p.layers.get(&root) else {
                    self.pos = start;
                    bail!("{}", hints::unknown_need(p, &root));
                };
                result.extend(layer.iter().cloned());
            }
            if !self.eat(",") {
                break;
            }
        }
        if braces {
            self.expect("}")?;
        }
        Ok(result)
    }

    pub(super) fn contract(&mut self, p: &Program) -> Result<Contract> {
        let mut c = Contract {
            looks: true,
            ..Default::default()
        };
        if self.eat("needs") {
            c.needs = self.capabilities(p)?;
        }
        if self.eat("fails") {
            self.expect("{")?;
            loop {
                let Kind::Named(name) = self.kind(p)? else {
                    bail!("Expected an error enum")
                };
                ensure!(
                    matches!(p.types[&name], Definition::Enum(_)),
                    "Expected an error enum"
                );
                c.fails.insert(name);
                if !self.eat(",") {
                    break;
                }
            }
            self.expect("}")?;
        }
        Ok(c)
    }

    fn library_item(&mut self, p: &mut Program) -> Result<()> {
        let keyword = self.take()?;
        let start = self.pos;
        let base = self.name()?;
        ensure!(
            !matches!(
                base.as_str(),
                "Int" | "Revision" | "Text" | "Bool" | "Vec" | "len" | "join" | "revision"
            ),
            "{base} is a name of the language itself. Choose another one"
        );
        let name = self.qualify(&base);
        ensure!(
            !p.types.contains_key(&name) && !p.functions.contains_key(&name),
            "Duplicate declaration {name}"
        );
        match keyword {
            "struct" => {
                let fields = self.fields(p, true)?;
                p.types.insert(name, Definition::Struct(fields));
            }
            "enum" => {
                self.expect("{")?;
                let (variants, names) = self.variants()?;
                if ["=", ":", "("].contains(&self.peek())
                    && self.words[self.pos + 1].1.starts_with('"')
                {
                    let (word, name) = (self.words[self.pos - 1].1, self.words[self.pos + 1].1);
                    bail!("Write only `{word} {name}`");
                }
                ensure!(self.peek() != "'", "Put text between double quotes.");
                ensure!(
                    self.eat("}"),
                    "Expected `}}`. Put a comma between the values of an enum."
                );
                if !names.is_empty() {
                    p.names.insert(name.clone(), names);
                }
                p.variants.insert(name.clone(), variants.clone());
                p.types
                    .insert(name, Definition::Enum(variants.into_iter().collect()));
            }
            "fn" => {
                let params = self.params(p)?;
                let output = self.eat("->").then(|| self.kind(p)).transpose()?;
                ensure!(
                    output.is_some() || matches!(self.peek(), "{" | "needs" | "fails"),
                    "Expected `->`. Say what {base} gives back, as in `fn {base}(…) -> Bool:`."
                );
                let mut c = self.contract(p)?;
                c.takes(&params);
                c.returns.clone_from(&output);
                c.function = true;
                c.writes = true;
                c.random = true;
                let outer = std::mem::take(&mut self.random);
                self.writes = false;
                self.strays = None;
                let body = self
                    .block(p, &c, Cow::Owned(inside(p, &params)))
                    .with_context(|| format!("In function {name}"))?;
                ensure!(
                    output.is_none() || answers(&body),
                    "Function {name} must return on every path"
                );
                if output.is_none() && !self.writes && !acts(&body) {
                    self.pos = start;
                    bail!(
                        "{base} does nothing. Say what it gives back, as in `fn {base}(…) -> Int:`, or let it change a table or stop with `require`."
                    );
                }
                self.declaration(start, "fn", &name);
                p.functions.insert(
                    name,
                    Function {
                        params,
                        output,
                        needs: c.uses(),
                        fails: c.fails,
                        body,
                        writes: std::mem::take(&mut self.writes),
                        random: std::mem::replace(&mut self.random, outer),
                        strays: self.strays.take(),
                    },
                );
            }
            _ => bail!("A module can contain structs, enums, functions and components"),
        }
        Ok(())
    }

    fn providers(&mut self, p: &mut Program) -> Result<()> {
        self.expect("{")?;
        loop {
            let name = self.path()?;
            let signature = p
                .effects
                .get(&name)
                .with_context(|| format!("Unknown effect {name}"))?;
            self.expect(":")?;
            let mut handler = self.name()?;
            if self.eat(".") {
                handler = format!("{handler}.{}", self.name()?);
            }
            let returns = p.outputs.get(&name);
            match handler.as_str() {
                "disabled" => (),
                "manual" => ensure!(returns.is_some(), "Manual provider needs a return value"),
                "model" if self.peek().starts_with('"') || !p.functions.contains_key("model") => {
                    ensure!(
                        matches!(returns, Some(Kind::Named(ty)) if matches!(p.types.get(ty), Some(Definition::Struct(_)))),
                        "Model provider {name} must return a struct"
                    );
                    // The instruction belongs to the program, never to its input.
                    let mut instruction = String::new();
                    loop {
                        let line: String = serde_json::from_str(self.plain()?)
                            .context("Give the model a quoted instruction")?;
                        instruction.push_str(&line);
                        if !self.eat("+") {
                            break;
                        }
                    }
                    ensure!(
                        !instruction.trim().is_empty(),
                        "Empty model instruction for {name}"
                    );
                    p.model_prompts.insert(name.clone(), instruction);
                }
                "read" if self.peek().starts_with('"') || !p.functions.contains_key("read") => {
                    ensure!(
                        matches!(returns, Some(Kind::Named(ty)) if matches!(p.types.get(ty), Some(Definition::Struct(_)))),
                        "Read provider {name} must return a struct"
                    );
                    // This is a host registry key, never a URL or a credential.
                    let binding: String = serde_json::from_str(self.plain()?)
                        .context("Give the read a quoted host binding")?;
                    ensure!(
                        (1..=96).contains(&binding.len())
                            && binding.split('/').all(|segment| segment
                                .as_bytes()
                                .first()
                                .is_some_and(u8::is_ascii_alphanumeric)
                                && segment
                                    .bytes()
                                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))),
                        "Invalid read binding for {name}"
                    );
                    p.read_bindings.insert(name.clone(), binding);
                }
                "approval" => ensure!(returns == Some(&Kind::Bool), "Approval must return Bool"),
                "preview" | "outbox" => {
                    ensure!(returns.is_none(), "A write provider cannot return a value")
                }
                _ => {
                    let f = p
                        .functions
                        .get(&handler)
                        .with_context(|| format!("Unknown provider {handler}"))?;
                    ensure!(
                        f.params == *signature
                            && returns == f.output.as_ref()
                            && returns.is_some()
                            && f.needs.is_empty()
                            && f.fails.is_empty()
                            && !f.writes
                            && !f.random,
                        "Provider {handler} must be pure and match {name}"
                    );
                }
            }
            ensure!(
                p.providers.insert(name.clone(), handler).is_none(),
                "Duplicate provider for {name}"
            );
            if !self.eat(",") {
                break;
            }
        }
        self.expect("}")
    }

    /// `-> Bool`, after what an action takes.
    fn gives(
        &mut self,
        p: &Program,
        name: &str,
        (workflow, proposal): (bool, bool),
    ) -> Result<Option<Kind>> {
        if self.peek() != "->" {
            return Ok(None);
        }
        ensure!(
            !workflow,
            "A fuse gives nothing back, because it can wait for days. Use `say` for what people should read, or `pub(cli) spark {name}(…) -> Text:`."
        );
        ensure!(
            !proposal,
            "A draft gives nothing back, because nothing happens until somebody approves it."
        );
        self.take()?;
        self.kind(p).map(Some)
    }

    /// `pub(cli) fn balance() -> Text:`, which somebody can ask by its name. It
    /// only reads, so nobody keeps that they did.
    fn question(&mut self, p: &mut Program, channels: Names) -> Result<()> {
        let start = self.pos + 1;
        if let Some(other) = channels.iter().find(|it| !CALLED.contains(&it.as_str())) {
            bail!(
                "A `fn` can have `pub(cli)`, `pub(http)` or both. {}",
                match other.as_str() {
                    "web" => "The page uses it without that.",
                    _ => "An agent reads what the page says.",
                }
            );
        }
        self.library_item(p)?;
        let name = self.words[start].1;
        let function = &p.functions[name];
        let wrong = if function.writes {
            Some(format!(
                "{name} {}, and a `fn` that somebody calls only reads. Write `pub(…) spark {name}` instead.",
                function.does()
            ))
        } else if function.output.is_none() {
            Some(format!(
                "Say what {name} gives back, as in `fn {name}(…) -> Text:`. Nothing else comes of asking it."
            ))
        } else {
            let row = function.params.iter().find(|(_, kind)| kind.has_row());
            row.map(|(param, _)| {
                format!(
                    "Nobody can type a whole row for {param}. Take its ID, as in `{param}: Int`, and `get` the row."
                )
            })
        };
        if let Some(wrong) = wrong {
            self.pos = start;
            bail!(wrong);
        }
        if p.actions.contains_key(name) {
            self.pos = start;
            bail!(
                "There is a `spark` {name} already. Whoever calls it by name can't tell them apart, so give one of them another name."
            );
        }
        p.questions.insert(name.to_owned(), channels);
        Ok(())
    }

    pub(super) fn program(&mut self) -> Result<Program> {
        let uses_layout = self.eat("app");
        if !uses_layout {
            self.expect("workspace")
                .context("Start with `app Name` or `workspace Name { ... }`")?;
        }
        let mut p = Program {
            uses_layout,
            workspace: self.name()?,
            ..Default::default()
        };
        self.expect("{")?;
        let mut modules = Names::new();
        while !self.eat("}") {
            if self.begins(0) {
                self.pos = mistakes::end(&self.words, self.pos, false);
                continue;
            }
            match self.peek() {
                "module" => {
                    self.take()?;
                    let n = self.name()?;
                    ensure!(modules.insert(n.clone()), "Duplicate module {n}");
                    self.module = format!("{n}.");
                    self.expect("{")?;
                    while !self.eat("}") {
                        if self.begins(1) {
                            self.pos = mistakes::end(&self.words, self.pos, false);
                        } else if self.peek() == "component" {
                            self.screen_item(&mut p)?;
                        } else {
                            self.library_item(&mut p)?;
                        }
                    }
                    self.module.clear();
                }
                "struct" | "enum" | "fn" => self.library_item(&mut p)?,
                "open" => {
                    self.take()?;
                    let name = self.words[(self.pos + 1).min(self.words.len() - 1)].1;
                    match self.peek() {
                        "fn" => self.library_item(&mut p)?,
                        "scenario" => self.scenario(&mut p)?,
                        _ => bail!("Only a function or a drill can be `open`"),
                    }
                    p.open.insert(name.to_owned());
                }
                "table" => {
                    self.take()?;
                    let named = self.pos;
                    let n = self.name()?;
                    let mut defaults = Defaults::new();
                    let fields = self.columns(&p, true, Some(&mut defaults))?;
                    if !fields.contains(&("id".into(), Kind::Int)) {
                        self.pos = named;
                        bail!("{n} requires id: Int");
                    }
                    ensure!(
                        !p.effects.keys().any(|e| e.starts_with(&format!("{n}."))),
                        "Effect namespace overlaps a table"
                    );
                    if !defaults.is_empty() {
                        p.defaults.insert(n.clone(), defaults);
                    }
                    ensure!(
                        p.tables.insert(n.clone(), fields).is_none(),
                        "Duplicate table {n}"
                    );
                }
                "effect" => {
                    self.take()?;
                    ensure!(
                        !p.uses_layout || self.next_is("."),
                        "A signal has a name of two words, as in `signal Mail.send(email: Text)`"
                    );
                    let n = self.path()?;
                    ensure!(
                        !p.tables.contains_key(n.split_once('.').unwrap().0),
                        "Effect namespace overlaps a table"
                    );
                    let args = self.fields(&p, false)?;
                    ensure!(
                        p.effects.insert(n.clone(), args).is_none(),
                        "Duplicate effect {n}"
                    );
                    if self.eat("->") {
                        let output = self.kind(&p)?;
                        p.outputs.insert(n, output);
                    }
                }
                "layer" => {
                    self.take()?;
                    let n = self.name()?;
                    self.expect("=")?;
                    let members = self.capabilities(&p)?;
                    ensure!(
                        p.layers.insert(n.clone(), members).is_none(),
                        "Duplicate layer {n}"
                    );
                }
                "provide" => {
                    self.take()?;
                    self.providers(&mut p)?;
                }
                "expose" => {
                    self.take()?;
                    let channels = self.list(false)?;
                    for c in &channels {
                        ensure!(
                            matches!(c.as_str(), "web" | "cli" | "http" | "agent"),
                            "Unknown channel {c}. Use `web` for a person on the page, `agent`, `cli` for a terminal, or `http` for a device or a script."
                        );
                    }
                    let last = self.eat("final");
                    if self.peek() == "fn" {
                        ensure!(
                            !last,
                            "Leave out `final`. A function only reads, so there is nothing to take back."
                        );
                        self.question(&mut p, channels.into_iter().collect())?;
                        continue;
                    }
                    let workflow = self.eat("workflow");
                    let proposal = self.eat("proposal");
                    if last && (workflow || proposal) {
                        self.pos -= 1;
                        bail!(
                            "Leave out `final`. {}",
                            match workflow {
                                true => "Nothing takes back what a fuse did.",
                                false => "Nobody can take back an approved draft.",
                            }
                        );
                    }
                    if proposal {
                        ensure!(
                            !workflow && !channels.iter().any(|c| c == "cli"),
                            p.wording(
                                "A proposal requires a shared session. Use expose web, agent or either channel.",
                                "A draft requires a shared session. Use pub(web), pub(agent) or pub(web, agent)."
                            )
                        );
                    } else if !workflow {
                        self.expect("action")?;
                    }
                    let start = self.pos;
                    let name = self.name()?;
                    ensure!(
                        !p.questions.contains_key(&name),
                        "There is a `pub` function {name} already. Whoever calls it by name can't tell them apart, so give one of them another name."
                    );
                    let params = self.fields(&p, false)?;
                    let output = self.gives(&p, &name, (workflow, proposal))?;
                    let mut c = self.contract(&p)?;
                    c.returns.clone_from(&output);
                    c.workflow = workflow;
                    c.writes = true;
                    c.random = true;
                    let page = workflow && self.asks.contains_key(name.as_str());
                    let questions = match page {
                        true => {
                            c.begins_again();
                            self.asks_on_a_page(&mut p, &name, &params)
                                .inspect_err(|_| self.pos = start)?
                        }
                        false => BTreeMap::new(),
                    };
                    let body = self
                        .block(&p, &c, Cow::Owned(params.iter().cloned().collect()))
                        .with_context(|| format!("In action {name}"))?;
                    ensure!(!body.is_empty(), "Empty action");
                    if output.is_some() && !answers(&body) {
                        self.pos = start;
                        bail!(
                            "{name} must give something back on every path. End with `return`, as in `return true`."
                        );
                    }
                    let kind = if workflow {
                        "workflow"
                    } else if proposal {
                        "proposal"
                    } else {
                        "action"
                    };
                    self.declaration(start, kind, &name);
                    let action = Action {
                        channels: channels.into_iter().collect(),
                        params,
                        output,
                        needs: c.uses(),
                        fails: c.fails,
                        workflow,
                        proposal,
                        last,
                        body,
                    };
                    let action = match page {
                        true => fuses::split(&mut p, &name, action, questions)?,
                        false => action,
                    };
                    ensure!(
                        p.actions.insert(name.clone(), action).is_none(),
                        "Duplicate action {name}"
                    );
                    if page {
                        fuses::who_answers(&mut p);
                    }
                }
                "view" => {
                    self.take()?;
                    ensure!(p.view.is_none(), "Only one view per workspace");
                    p.view = Some(self.view(&p)?);
                }
                "screen" | "component" => self.screen_item(&mut p)?,
                "browser" => {
                    ensure!(
                        p.browser.is_none(),
                        "Only one browser declaration per workspace"
                    );
                    p.browser = Some(self.browser(&p)?);
                }
                "scenario" => self.scenario(&mut p)?,
                "always" => self.invariant(&mut p)?,
                "example" => self.example(&mut p)?,
                word => {
                    let expected = p.wording(
                        "Expected a workspace declaration",
                        "Expected an app declaration",
                    );
                    bail!("{expected}.{}", hints::undeclared(word).unwrap_or_default())
                }
            }
        }
        self.open.clear();
        ensure!(self.peek() == "<end>", "Unexpected trailing input");
        fuses::who_answers(&mut p);
        ensure!(
            p.browser.is_none() || p.screen.is_some(),
            p.wording(
                "A browser declaration needs a screen",
                "A browser declaration needs a page"
            )
        );
        ensure!(
            p.screen.is_some()
                || p.examples.is_empty()
                    && (p.callable() || p.scenarios.values().all(|steps| scenarios::about_a_fuse(steps))),
            p.wording(
                "Examples and scenarios need a screen",
                "Examples and drills need a page, or a `spark` or `fn` with `pub(cli)` or `pub(http)` to call"
            )
        );
        if p.screen.is_none() {
            // `approve` and `reject` answer a fuse there.
            let looks = p.scenarios.values().find_map(|steps| {
                let fuse = scenarios::about_a_fuse(steps);
                let answers = |step: &ScenarioStep| {
                    fuse && matches!(step, ScenarioStep::Approve | ScenarioStep::Reject(_))
                };
                let step = steps.iter().find(|it| it.1.looks() && !answers(&it.1));
                step.map(|(at, step)| (at, step))
            });
            if let Some((at, _)) = looks {
                let here = (at.line, at.column);
                let found = self.words.iter().position(|word| (word.0, word.2) == here);
                self.pos = found.unwrap_or(self.pos);
                bail!(
                    "This looks at a page, and the app has none. A drill can also `call` a `spark`, and `expect` what it `says` or what a function gives."
                );
            }
        }
        if p.actions.values().any(|a| a.proposal) {
            ensure!(
                p.screen.is_some(),
                p.wording("A proposal needs a screen", "A draft needs a page")
            );
            ensure!(
                p.examples.is_empty(),
                p.wording(
                    "Use scenario for apps with proposals",
                    "Use a drill to test an app with drafts"
                )
            );
        }
        Ok(p)
    }

    fn invariant(&mut self, p: &mut Program) -> Result<()> {
        self.expect("always")?;
        let start = self.pos;
        let title: String = serde_json::from_str(self.plain()?)
            .context("Give the `always` invariant a quoted name")?;
        ensure!(!title.trim().is_empty(), "Empty invariant name");
        let contract = Contract {
            needs: p
                .tables
                .keys()
                .map(|table| qualified(table, "read"))
                .collect(),
            returns: Some(Kind::Bool),
            function: true,
            looks: true,
            invariant: true,
            ..Contract::default()
        };
        let cx = ContextTypes {
            program: p,
            contract: &contract,
            scope: Cow::Owned(Scope::new()),
        };
        let clock = self.clock;
        // Either what has to be true, or lines that go through rows and
        // `expect` something of each.
        let lines = ["for", "let", "var", "if", "expect", "return"];
        let body = if !self.eat("{") {
            vec![Step::Return(self.expr(&cx, &Kind::Bool)?)]
        } else if lines.contains(&self.peek()) {
            self.pos -= 1;
            let mut steps = self
                .block(p, &contract, Cow::Owned(Scope::new()))
                .with_context(|| format!("In always {title:?}"))?;
            if !terminates(&steps) {
                steps.push(Step::Return(Expr::Value(Value::Bool(true))));
            }
            steps
        } else {
            let expr = self
                .expr(&cx, &Kind::Bool)
                .with_context(|| format!("In always {title:?}"))?;
            ensure!(
                self.eat("}"),
                "An `always` has one condition, or lines with `for` and `expect`. Put `and` between two conditions."
            );
            vec![Step::Return(expr)]
        };
        self.clock = clock;
        self.declaration(start, "always", &title);
        ensure!(
            p.invariants.insert(title.clone(), body).is_none(),
            "Duplicate invariant {title}"
        );
        Ok(())
    }
}

/// What this is, if that doesn't depend on anything.
fn constant(value: Expr) -> Option<Value> {
    match value {
        Expr::Value(value) => Some(value),
        Expr::Template(parts) => {
            let parts = parts.into_iter().map(constant);
            let text = parts.map(|part| part.and_then(|part| Some(part.as_str()?.to_owned())));
            Some(text.collect::<Option<String>>()?.into())
        }
        Expr::List(items) => Some(
            items
                .into_iter()
                .map(constant)
                .collect::<Option<Vec<_>>>()?
                .into(),
        ),
        Expr::Record(fields) => {
            let fields = fields
                .into_iter()
                .map(|(name, value)| Some((name, constant(value)?)));
            Some(Value::Object(fields.collect::<Option<_>>()?))
        }
        _ => None,
    }
}

/// Whether something in here can stop an action, or calls what can. `return`
/// on its own says that doing nothing is meant, as one customer may want.
fn acts(body: &[Step]) -> bool {
    body.iter().any(|step| match step {
        Step::Require(..) | Step::Fail(_) | Step::Do(_) | Step::Return(_) => true,
        Step::If(_, yes, no) => acts(yes) || acts(no),
        Step::For(_, _, body) | Step::ForRows(_, _, body) => acts(body),
        Step::Each(each) => acts(&each.body),
        _ => false,
    })
}

/// Whether nobody comes past this. A loop can have no rounds, so what is in one
/// doesn't matter to the function around it.
pub(super) fn terminates(body: &[Step]) -> bool {
    body.iter().any(|step| match step {
        Step::Return(_) | Step::Fail(_) | Step::Break | Step::Continue => true,
        Step::If(_, left, right) => terminates(left) && terminates(right),
        _ => false,
    })
}

/// Whether every way through it gives something back, or stops at a
/// `require false`.
fn answers(body: &[Step]) -> bool {
    body.iter().any(|step| match step {
        Step::Require(Expr::Value(Value::Bool(false)), _) => true,
        Step::If(_, left, right) => answers(left) && answers(right),
        step => terminates(std::slice::from_ref(step)),
    })
}
