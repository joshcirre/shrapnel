//! Executable, role-aware scenarios for a shared screen. Each call is parsed
//! against the action signature and must also be visible at that checkpoint.
use super::{expressions::ContextTypes, *};

#[derive(Debug, Serialize)]
pub enum ScenarioStep {
    Choose {
        agent: bool,
        action: String,
        args: Assignments,
        blocked: Option<String>,
    },
    Approve,
    Reject(String),
    Pending,
    Preview {
        action: String,
        effect: String,
        args: Assignments,
    },
    Stale,
    Clear,
    Metric(String, i64),
    /// What a `fact` says.
    Fact(String, String),
    /// Whether these words are on the page.
    Says {
        text: String,
        not: bool,
    },
    /// Whether the last decision said these words to whoever made it.
    Said {
        text: String,
        not: bool,
    },
    /// Whether the page offers a file with this name, which has this line.
    Saves {
        file: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        line: Option<String>,
        not: bool,
    },
    /// Whether the page lets a person do this.
    Offers {
        action: String,
        args: Assignments,
        not: bool,
    },
    /// What the clock on the wall says from here on, as a moment.
    Clock(String),
    /// A person presses Undo, or Redo.
    Undo,
    Redo,
    /// Start a resumable fuse (`start assign(1)` or `cli assign(1)`).
    Start {
        channel: String,
        action: String,
        args: Assignments,
    },
    /// Supply a typed reply to a waiting signal.
    Reply {
        #[serde(skip_serializing_if = "Option::is_none")]
        effect: Option<String>,
        value: Expr,
    },
    /// Assert a fuse is waiting on this signal (optionally checking args).
    Waiting {
        effect: String,
        args: Assignments,
    },
    /// Assert a fuse emitted this effect (optionally checking args).
    Emits {
        effect: String,
        args: Assignments,
    },
    /// Assert a fuse failed with this declared error variant (`Problem.NotFailed`).
    Failed(String),
    /// Assert a fuse finished without waiting or failing.
    Done,
    /// Drop execution state, replay from the initial seed + answers, and verify the same wait.
    Crash,
}

impl ScenarioStep {
    pub fn needs_screen(&self) -> bool {
        matches!(
            self,
            Self::Choose { .. }
                | Self::Pending
                | Self::Preview { .. }
                | Self::Stale
                | Self::Clear
                | Self::Metric(..)
                | Self::Fact(..)
                | Self::Says { .. }
                | Self::Said { .. }
                | Self::Saves { .. }
                | Self::Offers { .. }
                | Self::Undo
                | Self::Redo
        )
    }

    pub fn is_fuse_step(&self) -> bool {
        matches!(
            self,
            Self::Start { .. }
                | Self::Reply { .. }
                | Self::Waiting { .. }
                | Self::Emits { .. }
                | Self::Failed(_)
                | Self::Done
                | Self::Crash
        )
    }
}

impl Parser<'_> {
    /// `send(1)`, as somebody in that role could choose it.
    fn chosen(&mut self, cx: &ContextTypes, role: &str) -> Result<(String, Assignments)> {
        let p = cx.program;
        let action = self.name()?;
        self.site(self.pos - 1, Operation::Choose, &action);
        let Some(def) = p.actions.get(&action) else {
            self.pos -= 1;
            bail!("{}", self.unknown_action(p, &action));
        };
        let channel = if role == "human" { "web" } else { "agent" };
        ensure!(
            def.channels.contains(channel) && !def.workflow,
            "{action} is not available to {role} in a {}",
            p.wording("scenario", "drill")
        );
        let args = self.args(cx, &def.params)?;
        Ok((action, args))
    }

    /// What follows `expect`, where it isn't a word such as `pending`.
    fn expected(&mut self, cx: &ContextTypes) -> Result<Option<ScenarioStep>> {
        let not = self.eat("not");
        if self.next_is("(") && identifier_token(self.peek()) {
            let (action, args) = self.chosen(cx, "human")?;
            return Ok(Some(ScenarioStep::Offers { action, args, not }));
        }
        let next = self.words.get(self.pos + 1).map_or("", |next| next.1);
        if self.peek() == "says"
            && (next.starts_with('"') || !cx.program.actions.contains_key("says"))
        {
            self.pos += 1;
            let text: String = serde_json::from_str(self.plain()?)
                .context("Say which words, as in `expect says \"Saved.\"`")?;
            ensure!(!text.trim().is_empty(), "Give some text to look for");
            return Ok(Some(ScenarioStep::Said { text, not }));
        }
        if self.peek() == "saves"
            && (next.starts_with('"') || !cx.program.actions.contains_key("saves"))
        {
            self.pos += 1;
            let file: String = serde_json::from_str(self.plain()?)
                .context("Say which file, as in `expect saves \"payments.csv\"`")?;
            let line = self.eat("with").then(|| {
                serde_json::from_str(self.plain()?).context(
                    "Give a whole line of the file after `with`, as in `with \"Tea,4.50\"`",
                )
            });
            let line = line.transpose()?;
            return Ok(Some(ScenarioStep::Saves { file, line, not }));
        }
        if !self.peek().starts_with('"') {
            let word = self.peek();
            // An action can have the name of one of these. Then they still win,
            // because they meant this before an action could stand here.
            let state = [
                "pending", "preview", "stale", "clear", "blocked", "waiting", "asks", "emits",
                "failed", "fails", "denied", "done",
            ]
            .contains(&word);
            ensure!(
                state && !not || !cx.program.actions.contains_key(word),
                "Say with which values, as in `expect {}{word}(1)`",
                if not { "not " } else { "" }
            );
            ensure!(
                !not,
                "After `expect not` comes a text in quotes or an action, such as `send(1)`"
            );
            return Ok(None);
        }
        let here = self.pos;
        let text: String =
            serde_json::from_str(self.plain()?).context("Give the text that is on the page")?;
        if text.trim().is_empty() {
            self.pos = here;
            bail!("Give some text to look for");
        }
        if !self.eat("==") {
            const STEPS: &str = "agent human approve reject today now expect }";
            ensure!(
                self.position().line > self.words[here].0
                    || STEPS.split(' ').any(|step| step == self.peek()),
                "Compare a metric or a fact with `==`. To look for a text, write only `expect {text:?}`"
            );
            return Ok(Some(ScenarioStep::Says { text, not }));
        }
        if not {
            let other = self.peek().to_owned();
            self.pos = here - 1;
            if other.starts_with('"') {
                bail!(
                    "Write `expect not {other}` if the page shouldn't say that anywhere, or say what it is instead, as in `expect {text:?} == \"…\"`"
                );
            }
            bail!("Say what it is instead, as in `expect {text:?} == 1`");
        }
        if self.peek().starts_with('"') {
            let value =
                serde_json::from_str(self.plain()?).context("Give the exact text of the fact")?;
            return Ok(Some(ScenarioStep::Fact(text, value)));
        }
        let negative = self.eat("-");
        let number = self
            .take()?
            .parse::<i64>()
            .context("Expected an integer metric")?;
        ensure!(
            self.peek() != ".",
            "Give the whole number that is stored, as in `== 1250` for 12.50"
        );
        let value = if negative { -number } else { number };
        ensure!(
            Kind::Int.accepts(cx.program, &value.into()),
            "Metric out of range"
        );
        Ok(Some(ScenarioStep::Metric(text, value)))
    }

    pub(super) fn scenario(&mut self, p: &mut Program) -> Result<()> {
        self.expect("scenario")?;
        let start = self.pos;
        let kind = p.wording("scenario", "drill");
        let title: String = serde_json::from_str(self.plain()?)
            .with_context(|| format!("Give the {kind} a quoted name"))?;
        ensure!(!title.trim().is_empty(), "Empty {kind} name");
        let contract = Contract::default();
        let cx = ContextTypes {
            program: p,
            contract: &contract,
            scope: Cow::Owned(Scope::new()),
        };
        let mut steps = vec![];
        let clock = self.clock;
        let mut assertions = 0;
        let mut pending = None;
        let mut active_fuse: Option<String> = None;
        self.expect("{")?;
        while !self.eat("}") {
            let mut location = self.position();
            let step = match self.identifier()? {
                // Start a resumable fuse (`start assign(1)` or `cli assign(1)`).
                word @ ("start" | "cli") => {
                    let action = self.name()?;
                    self.site(self.pos - 1, Operation::Choose, &action);
                    let Some(def) = p.actions.get(&action) else {
                        self.pos -= 1;
                        bail!("{}", self.unknown_action(p, &action));
                    };
                    ensure!(
                        def.workflow,
                        "{action} is not a {}. Use `human` or `agent` instead of `{word}`.",
                        p.wording("workflow", "fuse")
                    );
                    let channel = if word == "cli" {
                        ensure!(
                            def.channels.contains("cli"),
                            "{action} is not exposed to cli"
                        );
                        "cli".to_owned()
                    } else if def.channels.contains("cli") {
                        "cli".to_owned()
                    } else {
                        def.channels
                            .iter()
                            .next()
                            .cloned()
                            .unwrap_or_else(|| "cli".to_owned())
                    };
                    let args = self.args(&cx, &def.params)?;
                    active_fuse = Some(action.clone());
                    ScenarioStep::Start {
                        channel,
                        action,
                        args,
                    }
                }
                "reply" => {
                    ensure!(
                        active_fuse.is_some(),
                        "Place `reply` after starting a {} with `start` or `cli`",
                        p.wording("workflow", "fuse")
                    );
                    let effect = if self.next_is(".") {
                        let start_pos = self.pos;
                        let candidate = self.path()?;
                        if p.effects.contains_key(&candidate) {
                            Some(candidate)
                        } else {
                            self.pos = start_pos;
                            None
                        }
                    } else {
                        None
                    };
                    let value = if let Some(ref eff) = effect {
                        let output = p
                            .outputs
                            .get(eff)
                            .with_context(|| format!("{eff} does not return a reply"))?;
                        self.expr(&cx, output)?
                    } else {
                        let (expr, _) = self.infer(&cx, 0)?;
                        expr
                    };
                    ScenarioStep::Reply { effect, value }
                }
                "crash" => {
                    ensure!(
                        active_fuse.is_some(),
                        "Place `crash` after starting a {} with `start` or `cli`",
                        p.wording("workflow", "fuse")
                    );
                    assertions += 1;
                    ScenarioStep::Crash
                }
                // An action with one of these names always has its brackets.
                role @ ("agent" | "human")
                    if ["undo", "redo"].contains(&self.peek()) && !self.next_is("(") =>
                {
                    let word = self.peek();
                    ensure!(
                        role == "human",
                        "An agent has nothing to {word}, because its decisions are drafts. Only a person does, as in `human {word}`"
                    );
                    match self.take()? {
                        "undo" => ScenarioStep::Undo,
                        _ => ScenarioStep::Redo,
                    }
                }
                role @ ("agent" | "human") => {
                    let (action, args) = self.chosen(&cx, role)?;
                    let blocked = if self.peek() == "expect" && self.next_is("blocked") {
                        location = self.position();
                        self.expect("expect")?;
                        self.expect("blocked")?;
                        let reason: String = serde_json::from_str(self.plain()?)
                            .context("Give the exact rejection message after expect blocked")?;
                        ensure!(
                            !reason.trim().is_empty(),
                            "Expected a nonempty rejection message"
                        );
                        assertions += 1;
                        Some(reason)
                    } else {
                        None
                    };
                    let proposal = p.actions[&action].proposal;
                    if blocked.is_none() && (role == "agent" || proposal) {
                        pending = Some(action.clone());
                    }
                    ScenarioStep::Choose {
                        agent: role == "agent",
                        action,
                        args,
                        blocked,
                    }
                }
                "approve" => ScenarioStep::Approve,
                word @ ("today" | "now") => {
                    let kind = if word == "today" {
                        Kind::Date
                    } else {
                        Kind::DateTime
                    };
                    let here = self.pos;
                    let value = match self.expr(&cx, &kind) {
                        Ok(Expr::Value(Value::String(value))) => Some(value),
                        _ => None,
                    };
                    let value = value.with_context(|| {
                        self.pos = here;
                        if word == "today" {
                            "Say which day it is, as in `today 2026-07-31`"
                        } else {
                            "Say when it is, as in `now 2026-07-31T14:05`"
                        }
                    })?;
                    ScenarioStep::Clock(match word {
                        "today" => format!("{value}T09:00:00"),
                        _ => value,
                    })
                }
                "reject" => {
                    if active_fuse.is_some() && !self.peek().starts_with('"') {
                        ScenarioStep::Reject(String::new())
                    } else {
                        ScenarioStep::Reject(
                            serde_json::from_str(self.plain()?)
                                .context("Give a reason for rejection")?,
                        )
                    }
                }
                "expect" => {
                    assertions += 1;
                    if let Some(step) = self.expected(&cx)? {
                        steps.push((location, step));
                        continue;
                    }
                    match self.take()? {
                        "waiting" | "asks" => {
                            let effect = self.path()?;
                            let signature = p
                                .effects
                                .get(&effect)
                                .with_context(|| format!("Unknown signal {effect}"))?;
                            let args = if self.peek() == "(" {
                                self.partial_args(&cx, signature)?
                            } else {
                                vec![]
                            };
                            ScenarioStep::Waiting { effect, args }
                        }
                        "emits" => {
                            let effect = self.path()?;
                            let signature = p
                                .effects
                                .get(&effect)
                                .with_context(|| format!("Unknown signal {effect}"))?;
                            let args = if self.peek() == "(" {
                                self.partial_args(&cx, signature)?
                            } else {
                                vec![]
                            };
                            ScenarioStep::Emits { effect, args }
                        }
                        "denied" => ScenarioStep::Failed("Approval.Denied".into()),
                        "failed" | "fails" => {
                            let ty = self.name()?;
                            self.expect(".")?;
                            let variant = self.name()?;
                            if ty == "Approval" && variant == "Denied" {
                                ScenarioStep::Failed("Approval.Denied".into())
                            } else {
                                match p.types.get(&ty) {
                                    Some(Definition::Enum(variants))
                                        if variants.contains(&variant) =>
                                    {
                                        ScenarioStep::Failed(format!("{ty}.{variant}"))
                                    }
                                    Some(Definition::Enum(_)) => {
                                        let known = p.variants[&ty].iter().map(String::as_str);
                                        bail!(
                                            "{ty} has no `{variant}`.{}",
                                            hints::choose(&variant, known)
                                        );
                                    }
                                    _ => bail!("Unknown failure enum {ty}"),
                                }
                            }
                        }
                        "done" => ScenarioStep::Done,
                        "pending" => ScenarioStep::Pending,
                        "preview" => {
                            let action = pending.as_ref().context(
                                "Place expect preview after a draft and before its review",
                            )?;
                            let effect = self.dotted()?;
                            let signature = p
                                .effects
                                .get(&effect)
                                .with_context(|| format!("Unknown effect {effect}"))?;
                            let scope = p.actions[action]
                                .params
                                .iter()
                                .map(|(key, kind)| (format!("draft.{key}"), kind.clone()))
                                .collect();
                            let preview = ContextTypes {
                                program: p,
                                contract: &contract,
                                scope: Cow::Owned(scope),
                            };
                            ScenarioStep::Preview {
                                action: action.clone(),
                                effect,
                                args: self.args(&preview, signature)?,
                            }
                        }
                        "stale" => ScenarioStep::Stale,
                        "clear" => ScenarioStep::Clear,
                        "blocked" => bail!(
                            "Place expect blocked immediately after an agent or human decision"
                        ),
                        _ => {
                            self.pos -= 1;
                            bail!(
                                "After `expect` comes a text in quotes, an action such as `send(1)`, `says \"Saved.\"` for what the last decision said, `saves \"payments.csv\"` for a file, `waiting`/`asks`/`emits`/`failed`/`done` for a fuse, or pending, preview, stale or clear. On the line of a decision it can be `blocked \"Why not.\"`"
                            )
                        }
                    }
                }
                word => {
                    self.pos -= 1;
                    let starters = if active_fuse.is_some()
                        || p.actions.values().any(|action| action.workflow)
                    {
                        "human, agent, start, cli, reply, crash, approve, reject, today, now or expect"
                    } else {
                        "human, agent, approve, reject, today, now or expect"
                    };
                    bail!(
                        "A step in {title} begins with {starters}.{}",
                        match p.actions.contains_key(word) {
                            true => format!(
                                " Say who does it, as in `{} {word}(…)`.",
                                if p.actions[word].workflow {
                                    "start"
                                } else {
                                    "human"
                                }
                            ),
                            false if ["undo", "redo"].contains(&word) =>
                                format!(" Say who does it, as in `human {word}`."),
                            false if word == "assert" => {
                                " Write `expect \"Late\" == 0`, with the name of a metric.".into()
                            }
                            false => hints::instead(word),
                        }
                    )
                }
            };
            if matches!(step, ScenarioStep::Approve | ScenarioStep::Reject(_)) {
                pending = None;
            }
            steps.push((location, step));
        }
        if assertions == 0 {
            self.pos = start;
            bail!(
                "{} {title} needs an expectation",
                p.wording("Scenario", "Drill")
            );
        }
        // A date in a drill doesn't make the app itself ask for one.
        self.clock = clock;
        self.declaration(start, "scenario", &title);
        ensure!(
            p.scenarios.insert(title.clone(), steps).is_none(),
            "Duplicate {kind} {title}"
        );
        Ok(())
    }

    /// Parse full positional/named args or a named subset for `expect waiting` / `expect emits`.
    fn partial_args(&mut self, cx: &ContextTypes, signature: &Fields) -> Result<Assignments> {
        let start = self.pos;
        if let Ok(full) = self.args(cx, signature) {
            return Ok(full);
        }
        self.pos = start;
        self.expect("(")?;
        let mut out = vec![];
        while !self.eat(")") {
            let field = self.name()?;
            let Some((_, ty)) = signature.iter().find(|(k, _)| k == &field) else {
                self.pos -= 1;
                bail!(
                    "Unknown argument `{field}`. Expected one of {}.",
                    signature
                        .iter()
                        .map(|(k, _)| k.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            };
            ensure!(
                !out.iter().any(|(k, _)| k == &field),
                "Duplicate argument {field}"
            );
            self.expect(":")?;
            out.push((field, self.expr(cx, ty)?));
            if !self.eat(",") {
                self.expect(")")?;
                break;
            }
        }
        Ok(out)
    }
}
