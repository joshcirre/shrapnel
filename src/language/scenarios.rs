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
}

impl Parser<'_> {
    pub(super) fn scenario(&mut self, p: &mut Program) -> Result<()> {
        self.expect("scenario")?;
        let start = self.pos;
        let kind = p.wording("scenario", "drill");
        let title: String = serde_json::from_str(self.take()?)
            .with_context(|| format!("Give the {kind} a quoted name"))?;
        ensure!(!title.trim().is_empty(), "Empty {kind} name");
        let contract = Contract::default();
        let cx = ContextTypes {
            program: p,
            contract: &contract,
            scope: Cow::Owned(Scope::new()),
        };
        let mut steps = vec![];
        let mut assertions = 0;
        let mut pending = None;
        self.expect("{")?;
        while !self.eat("}") {
            let mut location = self.position();
            let step = match self.identifier()? {
                role @ ("agent" | "human") => {
                    let action = self.name()?;
                    self.site(self.pos - 1, Operation::Choose, &action);
                    let def = p
                        .actions
                        .get(&action)
                        .with_context(|| format!("Unknown action {action} in {title}"))?;
                    let channel = if role == "human" { "web" } else { "agent" };
                    ensure!(
                        def.channels.contains(channel) && !def.workflow,
                        "{action} is not available to {role} in a {kind}"
                    );
                    let args = self.args(&cx, &def.params)?;
                    let blocked = if self.peek() == "expect" && self.next_is("blocked") {
                        location = self.position();
                        self.expect("expect")?;
                        self.expect("blocked")?;
                        let reason: String = serde_json::from_str(self.take()?)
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
                    if blocked.is_none() && (role == "agent" || def.proposal) {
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
                "reject" => ScenarioStep::Reject(
                    serde_json::from_str(self.take()?).context("Give a reason for rejection")?,
                ),
                "expect" => {
                    assertions += 1;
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
                        metric => {
                            let label: String = serde_json::from_str(metric).context(
                                "Expected pending, preview, stale, clear or a quoted metric",
                            )?;
                            self.expect("==")?;
                            let negative = self.eat("-");
                            let number = self
                                .take()?
                                .parse::<i64>()
                                .context("Expected an integer metric")?;
                            let value = if negative { -number } else { number };
                            ensure!(Kind::Int.accepts(p, &value.into()), "Metric out of range");
                            ScenarioStep::Metric(label, value)
                        }
                    }
                }
                _ => bail!("Expected agent, human, approve, reject or expect in {title}"),
            };
            if matches!(step, ScenarioStep::Approve | ScenarioStep::Reject(_)) {
                pending = None;
            }
            steps.push((location, step));
        }
        ensure!(
            assertions > 0,
            "{} {title} needs an expectation",
            p.wording("Scenario", "Drill")
        );
        self.declaration(start, "scenario", &title);
        ensure!(
            p.scenarios.insert(title.clone(), steps).is_none(),
            "Duplicate {kind} {title}"
        );
        Ok(())
    }
}
