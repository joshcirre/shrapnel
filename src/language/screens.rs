//! Screens are pure projections of application state. The action behind a
//! button or form is checked here, then matched against the visible choices on play.
use super::{expressions::ContextTypes, *};

#[derive(Debug, Default)]
pub struct Example {
    pub location: Location,
    pub choices: Vec<(Location, String, Assignments)>,
    pub expected: BTreeMap<String, (Location, Expr)>,
}

#[derive(Debug, Serialize)]
pub struct Screen {
    pub title: String,
    pub needs: Names,
    pub body: Vec<Step>,
}

#[derive(Debug, Serialize)]
pub struct Component {
    pub params: Fields,
    pub needs: Names,
    pub body: Vec<Step>,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    Normal,
    Accent,
    Muted,
    Good,
    Warning,
    Danger,
}

#[derive(Debug, Serialize)]
pub enum Display {
    Audience(String, Vec<Step>),
    Group(String, Tone, Vec<Step>),
    Section(String, Vec<Step>),
    Copy(String, Expr, Tone),
    Link(Expr, String, Tone),
    Image(String, Expr),
    Rule,
    Fact(Expr, Expr, Tone),
    Evidence(String, Expr),
    Metric(Expr, Expr, Option<Expr>, Tone),
    Bar {
        name: Expr,
        from: Expr,
        to: Expr,
        of: Expr,
        unit: Option<Expr>,
        tone: Tone,
    },
    Button {
        label: Expr,
        detail: Option<Expr>,
        action: String,
        args: Assignments,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        fields: Vec<(String, Kind, Expr)>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        defaults: Assignments,
    },
    Use(String, Assignments),
}

impl Parser<'_> {
    pub(super) fn example(&mut self, p: &mut Program) -> Result<()> {
        let location = self.position();
        self.expect("example")?;
        let start = self.pos;
        let name: String =
            serde_json::from_str(self.take()?).context("Give the example a quoted name")?;
        ensure!(!name.trim().is_empty(), "Empty example name");
        let mut example = Example {
            location,
            ..Default::default()
        };
        let contract = Contract::default();
        let cx = ContextTypes {
            program: p,
            contract: &contract,
            scope: Cow::Owned(Scope::new()),
        };
        self.expect("{")?;
        while !self.eat("}") {
            let here = self.position();
            if self.eat("expect") {
                let metric: String =
                    serde_json::from_str(self.take()?).context("Expected a metric name")?;
                self.expect("==")?;
                let target = self.expr(&cx, &Kind::Int)?;
                ensure!(
                    example
                        .expected
                        .insert(metric.clone(), (here, target))
                        .is_none(),
                    "Duplicate expectation for {metric}"
                );
            } else {
                ensure!(
                    example.expected.is_empty(),
                    "Place expectations after all decisions"
                );
                let action = self.name()?;
                self.site(self.pos - 1, Operation::Choose, &action);
                let def = p
                    .actions
                    .get(&action)
                    .with_context(|| format!("Unknown action {action} in {name}"))?;
                ensure!(
                    def.channels.contains("web") && !def.workflow,
                    "Expected a web action in {name}"
                );
                example
                    .choices
                    .push((here, action, self.args(&cx, &def.params)?));
            }
        }
        ensure!(
            !example.choices.is_empty(),
            "Example {name} needs a decision"
        );
        ensure!(
            !example.expected.is_empty(),
            "Example {name} needs an expected metric"
        );
        self.declaration(start, "example", &name);
        ensure!(
            p.examples.insert(name.clone(), example).is_none(),
            "Duplicate example {name}"
        );
        Ok(())
    }

    pub(super) fn screen_item(&mut self, p: &mut Program) -> Result<()> {
        let component = self.take()? == "component";
        let start = self.pos;
        let (name, params) = if component {
            let n = self.name()?;
            ensure!(
                n.starts_with(|c: char| c.is_ascii_uppercase()),
                "Component names must start with a capital letter"
            );
            let n = self.qualify(&n);
            ensure!(!p.components.contains_key(&n), "Duplicate component {n}");
            (n, self.fields(p, false)?)
        } else {
            ensure!(
                p.screen.is_none(),
                p.wording("Only one screen per workspace", "Only one page per app")
            );
            let title: String = serde_json::from_str(self.take()?).context(p.wording(
                "Give the screen a quoted title",
                "Give the page a quoted title",
            ))?;
            ensure!(
                !title.trim().is_empty(),
                "Empty {} title",
                p.wording("screen", "page")
            );
            (title, vec![])
        };
        let mut c = self.contract(p)?;
        ensure!(
            c.fails.is_empty(),
            "{} and components cannot declare failures",
            p.wording("Screens", "Pages")
        );
        for cap in &c.needs {
            ensure!(
                cap.strip_suffix(".read")
                    .is_some_and(|table| p.tables.contains_key(table)),
                "{} and components can only request table reads, got {cap}",
                p.wording("Screens", "Pages")
            );
        }
        c.rendering = true;
        let body = self
            .block(p, &c, Cow::Owned(params.iter().cloned().collect()))
            .with_context(|| format!("In {name}"))?;
        ensure!(
            !body.is_empty(),
            "Empty {} or component",
            p.wording("screen", "page")
        );
        self.declaration(start, if component { "component" } else { "screen" }, &name);
        if component {
            p.components.insert(
                name,
                Component {
                    params,
                    needs: c.needs,
                    body,
                },
            );
        } else {
            p.screen = Some(Screen {
                title: name,
                needs: c.needs,
                body,
            });
        }
        Ok(())
    }

    fn tone(&mut self) -> Result<Tone> {
        if !self.eat("tone") {
            return Ok(Tone::Normal);
        }
        Ok(match self.identifier()? {
            "normal" => Tone::Normal,
            "accent" => Tone::Accent,
            "muted" => Tone::Muted,
            "good" => Tone::Good,
            "warning" => Tone::Warning,
            "danger" => Tone::Danger,
            invalid => {
                bail!("Unknown tone {invalid}. Use normal, accent, muted, good, warning or danger")
            }
        })
    }

    pub(super) fn display(&mut self, cx: &ContextTypes) -> Result<Display> {
        let start = self.pos;
        let kind = self.dotted()?;
        Ok(match kind.as_str() {
            "section" => {
                let name: String =
                    serde_json::from_str(self.take()?).context("Use a quoted section name")?;
                Display::Section(
                    section_id(&name)?,
                    self.block(cx.program, cx.contract, Cow::Borrowed(&cx.scope))?,
                )
            }
            "stack" | "row" | "grid" | "split" | "panel" | "notice" | "header" | "nav"
            | "footer" => {
                let tone = self.tone()?;
                let body = self.block(cx.program, cx.contract, Cow::Borrowed(&cx.scope))?;
                Display::Group(kind, tone, body)
            }
            "audience" => {
                let channel = self.name()?;
                ensure!(
                    matches!(
                        channel.as_str(),
                        "web" | "agent" | "cli" | "online" | "offline"
                    ),
                    "Expected audience web, agent, cli, online or offline"
                );
                Display::Audience(
                    channel,
                    self.block(cx.program, cx.contract, Cow::Borrowed(&cx.scope))?,
                )
            }
            "title" | "heading" | "label" | "text" | "caption" | "badge" | "code" => {
                Display::Copy(kind, self.expr(cx, &Kind::Text)?, self.tone()?)
            }
            "link" => {
                let label = self.expr(cx, &Kind::Text)?;
                let external = self.eat("external");
                if !external {
                    self.expect("to")?;
                }
                let path: String =
                    serde_json::from_str(self.take()?).context("Use a quoted link target")?;
                Display::Link(
                    label,
                    if external {
                        external_link(&path)?
                    } else {
                        site_link(&path)?
                    },
                    self.tone()?,
                )
            }
            "image" => {
                let path = self.site_path()?;
                self.expect("alt")?;
                Display::Image(path, self.expr(cx, &Kind::Text)?)
            }
            "rule" => Display::Rule,
            "evidence" => {
                let (value, ty) = self.infer(cx, 0)?;
                if let Kind::Named(name) = ty
                    && matches!(cx.program.types.get(&name), Some(Definition::Struct(_)))
                {
                    Display::Evidence(name, value)
                } else {
                    bail!("Use a declared struct to select the evidence shared with agents")
                }
            }
            "fact" => {
                let name = self.expr(cx, &Kind::Text)?;
                let value = self.expr(cx, &Kind::Text)?;
                Display::Fact(name, value, self.tone()?)
            }
            "metric" => {
                let name = self.expr(cx, &Kind::Text)?;
                let value = self.expr(cx, &Kind::Int)?;
                let origin = self
                    .eat("at")
                    .then(|| self.expr(cx, &Kind::Revision))
                    .transpose()?;
                Display::Metric(name, value, origin, self.tone()?)
            }
            "bar" => {
                let name = self.expr(cx, &Kind::Text)?;
                self.expect("from")?;
                let from = self.expr(cx, &Kind::Int)?;
                self.expect("to")?;
                let to = self.expr(cx, &Kind::Int)?;
                self.expect("of")?;
                let of = self.expr(cx, &Kind::Int)?;
                Display::Bar {
                    name,
                    from,
                    to,
                    of,
                    unit: self
                        .eat("unit")
                        .then(|| self.expr(cx, &Kind::Text))
                        .transpose()?,
                    tone: self.tone()?,
                }
            }
            "button" | "form" => {
                let label = self.expr(cx, &Kind::Text)?;
                let detail = self
                    .eat("detail")
                    .then(|| self.expr(cx, &Kind::Text))
                    .transpose()?;
                self.expect("->")?;
                let action = self.name()?;
                self.site(self.pos - 1, Operation::Offer, &action);
                let def = cx
                    .program
                    .actions
                    .get(&action)
                    .with_context(|| format!("Unknown action {action}"))?;
                ensure!(
                    def.channels.contains("web")
                        || (def.proposal && def.channels.contains("agent")),
                    "{action} must {}",
                    cx.program.wording("expose web", "include web in pub(...)")
                );
                ensure!(
                    !def.workflow,
                    cx.program.wording(
                        "Buttons and forms currently support actions only. Use a view for a waiting workflow.",
                        "Buttons and forms can trigger a spark or a draft. Use a view for a fuse."
                    )
                );
                // The action is the single source of field types. A form may
                // pin some arguments, such as the record that owns the edit.
                let mut fields = vec![];
                let mut defaults = vec![];
                let args = if kind == "form" {
                    self.expect("{")?;
                    let mut args = vec![];
                    let mut remaining: Scope = def.params.iter().cloned().collect();
                    while !self.eat("}") {
                        let fixed = self.eat("bind");
                        if !fixed {
                            self.expect("field")?;
                        }
                        let name = self.name()?;
                        let ty = remaining.remove(&name).with_context(|| {
                            format!("Unknown or repeated parameter {name} for {action}")
                        })?;
                        if fixed {
                            self.expect("=")?;
                            args.push((name, self.expr(cx, &ty)?));
                        } else {
                            ensure!(
                                matches!(ty, Kind::Int | Kind::Text | Kind::Bool)
                                    || matches!(&ty,Kind::Named(n) if matches!(cx.program.types[n],Definition::Enum(_))),
                                "Field {name} must be Int, Text, Bool or an enum. Use bind for {ty:?}."
                            );
                            let label = self.expr(cx, &Kind::Text)?;
                            if self.eat("default") {
                                defaults.push((name.clone(), self.expr(cx, &ty)?));
                            }
                            fields.push((name, ty, label));
                        }
                    }
                    if let Some(name) = remaining.keys().next() {
                        bail!("Form for {action} needs a field or bind for {name}");
                    }
                    ensure!(
                        !fields.is_empty(),
                        "Use a button for {action} with no editable fields"
                    );
                    args
                } else {
                    self.args(cx, &def.params)
                        .with_context(|| format!("In button for {action}"))?
                };
                Display::Button {
                    label,
                    detail,
                    action,
                    args,
                    fields,
                    defaults,
                }
            }
            _ => {
                let qualified = self.qualify(&kind);
                let kind = if cx.program.components.contains_key(&qualified) {
                    qualified
                } else {
                    kind
                };
                let def = cx.program.components.get(&kind).with_context(|| {
                    format!(
                        "Unknown element {kind}. A {} can only read data and offer buttons or forms.",
                        cx.program.wording("screen", "page")
                    )
                })?;
                if let Some(missing) = def.needs.difference(&cx.contract.needs).next() {
                    bail!("Must declare {missing} for {kind}");
                }
                self.site(start, Operation::Render, &kind);
                Display::Use(
                    kind.clone(),
                    self.args(cx, &def.params)
                        .with_context(|| format!("In component {kind}"))?,
                )
            }
        })
    }
}
