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
            let state = ["pending", "preview", "stale", "clear", "blocked"].contains(&word);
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
        self.expect("{")?;
        while !self.eat("}") {
            let mut location = self.position();
            let step = match self.identifier()? {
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
                "reject" => ScenarioStep::Reject(
                    serde_json::from_str(self.plain()?).context("Give a reason for rejection")?,
                ),
                "expect" => {
                    assertions += 1;
                    if let Some(step) = self.expected(&cx)? {
                        steps.push((location, step));
                        continue;
                    }
                    match self.take()? {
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
                                "After `expect` comes a text in quotes, an action such as `send(1)`, `says \"Saved.\"` for what the last decision said, `saves \"payments.csv\"` for a file, or pending, preview, stale or clear. On the line of a decision it can be `blocked \"Why not.\"`"
                            )
                        }
                    }
                }
                word => {
                    self.pos -= 1;
                    bail!(
                        "A step in {title} begins with human, agent, approve, reject, today, now or expect.{}",
                        match p.actions.contains_key(word) {
                            true => format!(" Say who does it, as in `human {word}(…)`."),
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
}
