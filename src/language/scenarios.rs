//! Executable, role-aware scenarios for a shared screen. Each call is parsed
//! against the action signature and must also be visible at that checkpoint.
use super::{expressions::ContextTypes, *};

#[derive(Debug)]
pub enum ScenarioStep {
    Choose {
        agent: bool,
        action: String,
        args: Assignments,
    },
    Approve,
    Reject(String),
    Pending,
    Stale,
    Clear,
    Metric(String, i64),
}

impl Parser<'_> {
    pub(super) fn scenario(&mut self, p: &mut Program) -> Result<()> {
        self.expect("scenario")?;
        let title: String =
            serde_json::from_str(&self.take()?).context("Give the scenario a quoted name")?;
        ensure!(!title.trim().is_empty(), "Empty scenario name");
        let contract = Contract::default();
        let cx = ContextTypes {
            program: p,
            contract: &contract,
            scope: Scope::new(),
        };
        let mut steps = vec![];
        let mut assertions = 0;
        self.expect("{")?;
        while !self.eat("}") {
            let step = match self.name()?.as_str() {
                role @ ("agent" | "human") => {
                    let action = self.name()?;
                    let def = p
                        .actions
                        .get(&action)
                        .with_context(|| format!("Unknown action {action} in {title}"))?;
                    let channel = if role == "human" { "web" } else { "agent" };
                    ensure!(
                        def.channels.contains(channel) && !def.workflow,
                        "{action} is not available to {role} in a scenario"
                    );
                    ScenarioStep::Choose {
                        agent: role == "agent",
                        action,
                        args: self.args(&cx, &def.params)?,
                    }
                }
                "approve" => ScenarioStep::Approve,
                "reject" => ScenarioStep::Reject(
                    serde_json::from_str(&self.take()?).context("Give a reason for rejection")?,
                ),
                "expect" => {
                    assertions += 1;
                    match self.take()?.as_str() {
                        "pending" => ScenarioStep::Pending,
                        "stale" => ScenarioStep::Stale,
                        "clear" => ScenarioStep::Clear,
                        metric => {
                            let label: String = serde_json::from_str(metric)
                                .context("Expected pending, stale, clear or a quoted metric")?;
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
            steps.push(step);
        }
        ensure!(assertions > 0, "Scenario {title} needs an expectation");
        ensure!(
            p.scenarios.insert(title.clone(), steps).is_none(),
            "Duplicate scenario {title}"
        );
        Ok(())
    }
}
