use super::*;

impl Parser<'_> {
    pub(super) fn qualify(&self, n: &str) -> String {
        format!("{}{n}", self.module)
    }

    fn kind(&mut self, p: &Program) -> Result<Kind> {
        let keyword = self.identifier()?;
        match keyword {
            "Int" => Ok(Kind::Int),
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
                ensure!(p.types.contains_key(&name), "Unknown type {name}");
                Ok(Kind::Named(name))
            }
        }
    }

    pub(super) fn fields(&mut self, p: &Program, record: bool) -> Result<Fields> {
        let (open, close) = if record { ("{", "}") } else { ("(", ")") };
        self.expect(open)?;
        let mut out = Fields::new();
        while !self.eat(close) {
            let name = self.name()?;
            ensure!(
                !out.iter().any(|(n, _)| n == &name),
                "Duplicate field {name}"
            );
            self.expect(":")?;
            out.push((name, self.kind(p)?));
            if !self.eat(",") && !record && self.peek() != close {
                bail!("Expected comma");
            }
        }
        Ok(out)
    }

    fn capabilities(&mut self, p: &Program) -> Result<Names> {
        let braces = self.eat("{");
        let mut result = Names::new();
        loop {
            let root = self.name()?;
            if self.eat(".") {
                let member = self.name()?;
                let name = format!("{root}.{member}");
                ensure!(
                    p.effects.contains_key(&name)
                        || (p.tables.contains_key(&root)
                            && matches!(member.as_str(), "read" | "write")),
                    "Unknown capability {name}"
                );
                result.insert(name);
            } else {
                result.extend(
                    p.layers
                        .get(&root)
                        .with_context(|| format!("Unknown layer {root}"))?
                        .iter()
                        .cloned(),
                );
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
        let mut c = Contract::default();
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
            "Reserved name {base}"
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
                let variants = self.list(false)?;
                self.expect("}")?;
                p.types
                    .insert(name, Definition::Enum(variants.into_iter().collect()));
            }
            "fn" => {
                let params = self.fields(p, false)?;
                self.expect("->")?;
                let output = self.kind(p)?;
                let mut c = self.contract(p)?;
                c.returns = Some(output.clone());
                let body = self
                    .block(p, &c, Cow::Owned(params.iter().cloned().collect()))
                    .with_context(|| format!("In function {name}"))?;
                ensure!(
                    terminates(&body),
                    "Function {name} must return on every path"
                );
                self.declaration(start, "fn", &name);
                p.functions.insert(
                    name,
                    Function {
                        params,
                        output,
                        needs: c.needs,
                        fails: c.fails,
                        body,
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
                        let line: String = serde_json::from_str(self.take()?)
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
                    let binding: String = serde_json::from_str(self.take()?)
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
                            && returns == Some(&f.output)
                            && f.needs.is_empty()
                            && f.fails.is_empty(),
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
            match self.peek() {
                "module" => {
                    self.take()?;
                    let n = self.name()?;
                    ensure!(modules.insert(n.clone()), "Duplicate module {n}");
                    self.module = format!("{n}.");
                    self.expect("{")?;
                    while !self.eat("}") {
                        if self.peek() == "component" {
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
                    let n = self.name()?;
                    let fields = self.fields(&p, true)?;
                    ensure!(
                        fields.contains(&("id".into(), Kind::Int)),
                        "{n} requires id: Int"
                    );
                    ensure!(
                        !p.effects.keys().any(|e| e.starts_with(&format!("{n}."))),
                        "Effect namespace overlaps a table"
                    );
                    ensure!(
                        p.tables.insert(n.clone(), fields).is_none(),
                        "Duplicate table {n}"
                    );
                }
                "effect" => {
                    self.take()?;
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
                            matches!(c.as_str(), "web" | "cli" | "agent"),
                            "Unknown channel {c}"
                        );
                    }
                    let workflow = self.eat("workflow");
                    let proposal = self.eat("proposal");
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
                    let params = self.fields(&p, false)?;
                    let mut c = self.contract(&p)?;
                    c.workflow = workflow;
                    let body = self
                        .block(&p, &c, Cow::Owned(params.iter().cloned().collect()))
                        .with_context(|| format!("In action {name}"))?;
                    ensure!(!body.is_empty(), "Empty action");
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
                        needs: c.needs,
                        fails: c.fails,
                        workflow,
                        proposal,
                        body,
                    };
                    ensure!(
                        p.actions.insert(name.clone(), action).is_none(),
                        "Duplicate action {name}"
                    );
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
                "example" => self.example(&mut p)?,
                _ => bail!(p.wording(
                    "Expected a workspace declaration",
                    "Expected an app declaration"
                )),
            }
        }
        ensure!(self.peek() == "<end>", "Unexpected trailing input");
        ensure!(
            p.browser.is_none() || p.screen.is_some(),
            p.wording(
                "A browser declaration needs a screen",
                "A browser declaration needs a page"
            )
        );
        ensure!(
            (p.examples.is_empty() && p.scenarios.is_empty()) || p.screen.is_some(),
            p.wording(
                "Examples and scenarios need a screen",
                "Examples and drills need a page"
            )
        );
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
}

fn terminates(body: &[Step]) -> bool {
    body.iter().any(|step| match step {
        Step::Return(_) | Step::Fail(_) => true,
        Step::If(_, left, right) => terminates(left) && terminates(right),
        _ => false,
    })
}
