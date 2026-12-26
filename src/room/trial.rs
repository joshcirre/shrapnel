//! Reuse the human turns and expectations of a scenario, substituting
//! an external responder for its scripted agent. The responder receives
//! the current observation, never the reference calls or the next step.
use super::{scenarios::Scene, views::Page, *};
use crate::language::ScenarioStep;

#[derive(Serialize)]
pub struct Challenge {
    pub name: String,
    pub turns: usize,
    pub checks: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    at: usize,
    choice: Pick,
    #[serde(default)]
    fields: Row,
}

pub struct Outcome {
    pub journal: Journal,
    pub report: Value,
}

impl ScenarioStep {
    fn assertion(&self) -> bool {
        matches!(
            self,
            Self::Pending
                | Self::Preview { .. }
                | Self::Stale
                | Self::Clear
                | Self::Metric(..)
                | Self::Fact(..)
                | Self::Says { .. }
                | Self::Said { .. }
                | Self::Notifies { .. }
                | Self::Offers { .. }
                | Self::Waiting { .. }
                | Self::Emits { .. }
                | Self::Failed(_)
                | Self::Done
                | Self::Crash
                | Self::Stuck { .. }
                | Self::Goes { .. }
                | Self::Gives(_)
                | Self::Answers { .. }
                | Self::Choose {
                    blocked: Some(_),
                    ..
                }
                | Self::Call {
                    blocked: Some(_),
                    ..
                }
        )
    }
}

impl App {
    /// A negative test that demands an invalid agent action is a guard
    /// test. Asking a responder to infer that it ought to fail would be unfair.
    pub fn challenges(&self) -> Vec<Challenge> {
        self.program
            .scenarios
            .iter()
            .filter_map(|(name, steps)| {
                let mut turns = 0;
                let mut checks = 0;
                for (_, step) in steps {
                    if let ScenarioStep::Choose {
                        agent: true,
                        blocked,
                        ..
                    } = step
                    {
                        if blocked.is_some() {
                            return None;
                        }
                        turns += 1;
                    }
                    checks += usize::from(step.assertion());
                }
                (turns > 0).then(|| Challenge {
                    name: name.clone(),
                    turns,
                    checks,
                })
            })
            .collect()
    }

    pub fn trial(
        &self,
        name: &str,
        retries: u8,
        respond: impl FnMut(&Value) -> Result<Answer>,
    ) -> Result<Outcome> {
        ensure!(
            self.program.scenarios.contains_key(name),
            "Choose a scenario from trial --list."
        );
        self.on_its_rows(name, |app| app.tried(name, retries, respond))
    }

    fn tried(
        &self,
        name: &str,
        retries: u8,
        mut respond: impl FnMut(&Value) -> Result<Answer>,
    ) -> Result<Outcome> {
        let challenge = self
            .challenges()
            .into_iter()
            .find(|c| c.name == name)
            .context("Choose a scenario from trial --list.")?;
        ensure!(retries <= 5, "Allow at most five retries per turn.");
        let agent = Actor {
            id: "Agent".into(),
            role: Role::Agent,
        };
        let mut journal = Journal::new(self);
        let mut scene = Scene::new();
        let mut attempts = 0;
        let mut turns = 0;
        let mut passed = 0;
        let mut failure = None;
        for (index, (_, step)) in self.program.scenarios[name].iter().enumerate() {
            scene.clock.seed = index as u64 + 1;
            if !matches!(step, ScenarioStep::Choose { agent: true, .. }) {
                if let Err(e) = self.run_step(&mut journal, step, &mut scene) {
                    failure = Some(
                        json!({"step":index+1,"code":"scenario_failed","error":format!("{e:#}")}),
                    );
                    break;
                }
                passed += usize::from(step.assertion());
                continue;
            }

            let expected = journal.room("main")?.revision();
            let page = Page {
                room: "main",
                brief: true,
                ..Page::default()
            };
            let mut view = journal.view(self, &agent, &page, Some(&scene.clock))?;
            // Default answers can encode the very fact a trial asks an
            // agent to infer. Preserve types, labels and enumerated options.
            for choice in view["choices"].as_array_mut().context("Missing choices")? {
                if let Some(fields) = choice.get_mut("fields").and_then(Value::as_array_mut) {
                    for field in fields {
                        field
                            .as_object_mut()
                            .context("Invalid field")?
                            .remove("default");
                    }
                }
            }
            let mut prompt = json!({"kind":"turn","turn":turns+1,"observation":view});
            for attempt in 1..=retries + 1 {
                prompt["attempt"] = json!(attempt);
                attempts += 1;
                let result = match respond(&prompt) {
                    Ok(answer) if answer.at == expected => {
                        let input = Request::Propose {
                            room: main_room(),
                            at: answer.at,
                            choice: answer.choice,
                            fields: answer.fields,
                            offer: None,
                        };
                        let journal = journal.at(Some(scene.clock.clone()));
                        journal.dispatch(self, &agent, input, |_| Ok(()))
                    }
                    Ok(_) => Reply::error(
                        409,
                        "stale_checkpoint",
                        "Use the checkpoint in the current observation.",
                    ),
                    Err(e) => Reply::error(400, "invalid_reply", &format!("{e:#}")),
                };
                if result.status == 200 {
                    ensure!(
                        journal.room("main")?.revision() == expected + 1,
                        "No new proposal"
                    );
                    turns += 1;
                    break;
                }
                ensure!(
                    journal.room("main")?.revision() == expected,
                    "Rejected input advanced the room"
                );
                if attempt > retries {
                    let mut reason = result.body;
                    reason["turn"] = json!(turns + 1);
                    failure = Some(reason);
                    break;
                }
                prompt["feedback"] = result.body;
            }
            if failure.is_some() {
                break;
            }
        }
        let replay = journal.verify(self)?;
        let room = journal.room("main")?;
        let end = room.snapshot(room.revision())?;
        let me = self.who(scene.me.as_deref().unwrap_or("Human"));
        let mut end = end.state.at(self.when(Some(&scene.clock))?).by(me);
        end.limited = true;
        let metrics = self.screen(&end, Role::Reviewer, false)?.metrics.clone();
        // Tests do not participate in the app fingerprint. Pin this trial's
        // steps separately so changing a rubric is visible to a test runner.
        let steps: Vec<_> = self.program.scenarios[name]
            .iter()
            .map(|(_, step)| step)
            .collect();
        let challenge_id = digest(&("shrapnel.trial/1", &self.fingerprint, name, steps))?;
        let report = json!({
            "scenario":name,"challenge_id":challenge_id,"retries_per_turn":retries,
            "kind":"result","passed":failure.is_none(),"failure":failure,
            "turns_completed":turns,"turns_total":challenge.turns,"attempts":attempts,
            "checks_passed":passed,"checks_total":challenge.checks,
            "metrics":metrics,"journal":replay
        });
        Ok(Outcome { journal, report })
    }
}
