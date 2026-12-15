use super::*;
use crate::language::ScenarioStep;

impl App {
    /// Each scenario starts with its own seed and takes the public decision
    /// path, including field checks, role checks, stale detection and replay.
    pub fn scenarios(&self) -> Result<Vec<String>> {
        let mut verified = vec![];
        for title in self.program.scenarios.keys() {
            self.scenario(title)?;
            verified.push(title.clone());
        }
        Ok(verified)
    }

    pub fn scenario(&self, title: &str) -> Result<()> {
        self.record(title).map(|_| ())
    }

    /// Return the verified session behind a successful regression test.
    /// Rejected attempts and assertions are not committed events.
    pub fn record(&self, title: &str) -> Result<Journal> {
        let steps = self
            .program
            .scenarios
            .get(title)
            .with_context(|| format!("Unknown scenario {title}"))?;
        let mut journal = Journal::new(self);
        for (i, (location, step)) in steps.iter().enumerate() {
            self.run_step(&mut journal, step)
                .with_context(|| format!("Scenario {title}, step {}", i + 1))
                .with_context(|| location.clone())?;
        }
        journal.verify(self)?;
        Ok(journal)
    }

    pub(super) fn run_step(&self, journal: &mut Journal, step: &ScenarioStep) -> Result<()> {
        let room = journal.room("main")?;
        let at = room.revision();
        let base = room.snapshot(at)?;
        let draft = || -> Result<&Proposal> {
            ensure!(
                base.pending.len() == 1,
                "Expected one draft, found {}",
                base.pending.len()
            );
            Ok(&base.pending[0])
        };
        let human = Actor {
            id: "Human".into(),
            role: Role::Reviewer,
        };
        let reviewer = Actor {
            id: "Reviewer".into(),
            role: Role::Reviewer,
        };
        let agent = Actor {
            id: "Agent".into(),
            role: Role::Agent,
        };
        let (actor, action) = match step {
            ScenarioStep::Choose {
                agent: as_agent,
                action,
                args,
                ..
            } => {
                let actor = if *as_agent { &agent } else { &human };
                let options = self.screen(&base.state, actor.role, false)?;
                let expected = Decision {
                    action: action.clone(),
                    args: self
                        .program
                        .scenario_values(args, &base.state, &Row::new())?,
                };
                let (index, choice) = options
                    .choices
                    .iter()
                    .enumerate()
                    .find(|(_, c)| c.matches(&expected))
                    .with_context(|| format!("{action} is not offered with those arguments"))?;
                let fields = choice
                    .fields
                    .iter()
                    .map(|field| (field.name.clone(), expected.args[&field.name].clone()))
                    .collect();
                (
                    actor,
                    Operation::Choose {
                        choice: Pick::Number(index + 1),
                        fields,
                    },
                )
            }
            ScenarioStep::Approve => (
                &reviewer,
                Operation::Approve {
                    proposal: draft()?.id,
                },
            ),
            ScenarioStep::Reject(reason) => (
                &reviewer,
                Operation::Reject {
                    proposal: draft()?.id,
                    reason: reason.clone(),
                },
            ),
            ScenarioStep::Pending => {
                self.recheck(draft()?, &base.state)
                    .context("Expected a reviewable proposal")?;
                return Ok(());
            }
            ScenarioStep::Preview {
                action,
                effect,
                args,
            } => {
                let pending = draft()?;
                ensure!(
                    &pending.entry.call.action == action,
                    "Expected a draft of {action}"
                );
                self.recheck(pending, &base.state)
                    .context("Expected a reviewable proposal")?;
                let mut previews = pending
                    .entry
                    .effects
                    .iter()
                    .filter(|item| item.preview && &item.effect == effect);
                let actual = previews
                    .next()
                    .with_context(|| format!("Missing preview of {effect}"))?;
                ensure!(
                    previews.next().is_none(),
                    "Expected just one preview of {effect}"
                );
                // Bind the actual submitted values, including those from an
                // external responder. Never substitute the reference answer.
                let vars = pending
                    .entry
                    .call
                    .args
                    .iter()
                    .map(|(key, value)| (format!("draft.{key}"), value.clone()))
                    .collect();
                let expected = self.program.scenario_values(args, &base.state, &vars)?;
                for (key, value) in expected {
                    ensure!(
                        actual.args.get(&key) == Some(&value),
                        "Preview of {effect} differs at {key}"
                    );
                }
                return Ok(());
            }
            ScenarioStep::Stale => {
                let input = Mutation {
                    room: main_room(),
                    at,
                    id: "stale-check".into(),
                    action: Operation::Approve {
                        proposal: draft()?.id,
                    },
                };
                let result = journal.dispatch(self, &reviewer, Request::Change(input), |_| {
                    bail!("Unexpected commit")
                });
                ensure!(
                    result.body["code"] == "stale_proposal",
                    "Expected approval to be stale"
                );
                return Ok(());
            }
            ScenarioStep::Clear => {
                ensure!(base.pending.is_empty(), "A proposal is still pending");
                return Ok(());
            }
            ScenarioStep::Metric(label, expected) => {
                let view = self.screen(&base.state, Role::Reviewer, false)?;
                let actual = view
                    .metrics
                    .get(label)
                    .with_context(|| format!("Missing metric {label}"))?;
                ensure!(
                    actual == expected,
                    "Expected {label} == {expected}, got {actual}"
                );
                return Ok(());
            }
        };
        let input = Mutation {
            room: main_room(),
            at,
            id: format!("step-{at}"),
            action,
        };
        let result = journal.dispatch(self, actor, Request::Change(input), |_| Ok(()));
        if let ScenarioStep::Choose {
            blocked: Some(reason),
            ..
        } = step
        {
            ensure!(
                result.status == 422 && result.body["error"] == *reason,
                "Expected the decision to be blocked with {reason:?}, got {}",
                result.body
            );
            ensure!(
                journal.room("main")?.revision() == at,
                "Blocked decision changed the room"
            );
        } else {
            ensure!(result.status == 200, "{}", result.body);
        }
        Ok(())
    }
}
