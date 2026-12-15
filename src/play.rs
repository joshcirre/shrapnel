//! A player is an isolated fork of a trusted seed. The only portable input
//! is a list of decisions. Never accept saved rows, scores or rendered HTML.
use crate::{
    language::{Kind, Names, Program},
    runtime::{Call, Choice, Decision, Field, Projection, Row, State},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const FORMAT: u32 = 1;
pub const MAX_STEPS: usize = 128;
pub const MAX_RUN_BYTES: usize = 256 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Run {
    pub format: u32,
    pub workspace: String,
    pub fingerprint: String,
    pub steps: Vec<Decision>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Request {
    pub run: Option<Run>,
    pub at: Option<usize>,
    pub choose: Vec<Decision>,
    pub picks: Vec<usize>,
    /// Values for editable fields of the last numbered choice, if it is a form.
    pub fields: Option<Row>,
    /// Batched mode. One object per new pick, including {} for a button.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub submissions: Vec<Row>,
}

#[derive(Debug)]
pub struct FieldError {
    pub field: String,
    message: String,
}

impl std::fmt::Display for FieldError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for FieldError {}

#[derive(Debug, Serialize, PartialEq)]
pub struct Frame {
    pub title: String,
    pub run: Run,
    pub history: Vec<String>,
    /// Form labels as they appeared when each decision was made.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub inputs: BTreeMap<usize, Vec<Field>>,
    /// For each linked metric, the checkpoint immediately before its cited write.
    pub origins: BTreeMap<String, usize>,
    #[serde(flatten)]
    pub projection: Projection,
}

pub struct Player {
    app: Program,
    seed: State,
    fingerprint: String,
    grants: Names,
}

impl Projection {
    /// Visible evidence without any layout instructions or hidden rows.
    pub fn evidence(&self) -> Vec<String> {
        fn collect(nodes: &[Value], lines: &mut Vec<String>) {
            for part in nodes {
                if let Some(children) = part["children"].as_array() {
                    collect(children, lines);
                    continue;
                }
                let Some(text) = part["text"].as_str() else {
                    continue;
                };
                let line = match part["kind"].as_str() {
                    Some("metric") => continue,
                    Some("fact") => {
                        format!("{text} · {}", part["value"].as_str().unwrap_or_default())
                    }
                    Some("bar") => format!(
                        "{text} · {}–{} / {} {}",
                        part["from"],
                        part["to"],
                        part["of"],
                        part["unit"].as_str().unwrap_or_default()
                    ),
                    _ => text.to_owned(),
                };
                lines.push(line);
            }
        }
        let mut evidence = vec![];
        collect(&self.elements, &mut evidence);
        evidence
    }
}

impl Frame {
    /// Choice numbers are ephemeral. Saved steps remain typed.
    pub fn brief(&self) -> Value {
        let evidence = self.projection.evidence();
        let choices:Vec<_> = self.projection.choices.iter().enumerate().map(|(i,c)| {
            let mut option = json!({"number":i+1,"label":c.label,"detail":c.detail.as_deref().unwrap_or_default()});
            if !c.fields.is_empty() {
                option["fields"] = json!(c.fields);
            }
            option
        }).collect();
        let mut brief = json!({"title":self.title,"evidence":evidence,"choices":choices,"history":self.history,
            "metrics":self.projection.metrics,"origins":self.origins,"run":self.run});
        if !self.projection.facts.is_empty() {
            brief["facts"] = json!(self.projection.facts);
        }
        brief
    }
}

impl Program {
    pub(crate) fn validate_fields(&self, choice: &Choice, decision: &Decision) -> Result<()> {
        for field in &choice.fields {
            let valid = decision.args.get(&field.name).is_some_and(|value| {
                field.kind.accepts(self, value)
                    && value.as_str().is_none_or(|text| !text.trim().is_empty())
            });
            if !valid {
                let message = match field.kind {
                    Kind::Int => format!("Enter a whole number for “{}”.", field.label),
                    Kind::Bool => format!("Choose yes or no for “{}”.", field.label),
                    Kind::Named(_) => format!("Choose a listed option for “{}”.", field.label),
                    _ => format!("Enter text for “{}”.", field.label),
                };
                return Err(FieldError {
                    field: field.name.clone(),
                    message,
                }
                .into());
            }
        }
        Ok(())
    }
}
impl Player {
    pub fn new(app: Program, seed: State, grants: Names) -> Result<Self> {
        ensure!(
            !app.actions.values().any(|a| a.proposal),
            "Proposals require a shared session. Use serve."
        );
        ensure!(
            app.screen.is_some(),
            "Add a screen to play {}",
            app.workspace
        );
        // Pin semantics, including seeds and access, rather than formatting or file paths.
        let digest = Sha256::digest(serde_json::to_vec(&(FORMAT, &app, &seed, &grants))?);
        Ok(Self {
            app,
            seed,
            fingerprint: format!("{digest:x}"),
            grants,
        })
    }

    pub fn examples(&self) -> Result<BTreeMap<String, Run>> {
        self.app
            .examples
            .keys()
            .map(|name| Ok((name.clone(), self.example(name)?)))
            .collect()
    }
    pub fn example(&self, name: &str) -> Result<Run> {
        let example = self
            .app
            .examples
            .get(name)
            .with_context(|| format!("Unknown example {name}"))?;
        let (choose, expected) = self.app.example_inputs(example, &self.seed)?;
        let mut step = None;
        let frame = self
            .play_tracked(
                Request {
                    choose,
                    ..Default::default()
                },
                "web",
                &mut step,
            )
            .with_context(|| format!("In example {name}"))
            .with_context(|| {
                step.map_or_else(
                    || example.location.clone(),
                    |i| example.choices[i].0.clone(),
                )
            })?;
        if !frame.projection.choices.is_empty() {
            return Err(anyhow::anyhow!(
                "Example {name} ends before the last decision"
            ))
            .with_context(|| example.location.clone());
        }
        for (metric, target) in expected {
            let location = || example.expected[&metric].0.clone();
            let actual = frame
                .projection
                .metrics
                .get(&metric)
                .with_context(|| format!("Example {name} did not show metric {metric}"))
                .with_context(location)?;
            if *actual != target {
                return Err(anyhow::anyhow!(
                    "Example {name} expected {metric} == {target}, got {actual}"
                ))
                .with_context(location);
            }
        }
        Ok(frame.run)
    }

    pub fn play(&self, request: Request, channel: &str) -> Result<Frame> {
        self.play_tracked(request, channel, &mut None)
    }

    fn play_tracked(
        &self,
        request: Request,
        channel: &str,
        step: &mut Option<usize>,
    ) -> Result<Frame> {
        ensure!(
            matches!(channel, "cli" | "agent" | "web"),
            "Unknown channel"
        );
        let mut run = request.run.unwrap_or_else(|| Run {
            format: FORMAT,
            workspace: self.app.workspace.clone(),
            fingerprint: self.fingerprint.clone(),
            steps: vec![],
        });
        ensure!(run.format == FORMAT, "Unsupported run format");
        ensure!(
            run.workspace == self.app.workspace && run.fingerprint == self.fingerprint,
            "This run belongs to a different workspace, version, seed or grant set. Open the original player."
        );
        ensure!(run.steps.len() <= MAX_STEPS, "Run too long");
        if let Some(at) = request.at {
            ensure!(at <= run.steps.len(), "No checkpoint {at} in this run");
            run.steps.truncate(at);
        }
        ensure!(
            request.choose.is_empty() || request.picks.is_empty(),
            "Use all numbered choices or all named actions"
        );
        ensure!(
            request.fields.is_none() || !request.picks.is_empty(),
            "Supply a numbered choice with form fields"
        );
        ensure!(
            request.submissions.is_empty()
                || (request.fields.is_none() && request.submissions.len() == request.picks.len()),
            "Provide one submission per pick, or fields for the final pick only"
        );
        run.steps.extend(request.choose);
        let count = run.steps.len() + request.picks.len();
        ensure!(
            count <= MAX_STEPS,
            "A portable run can contain at most {MAX_STEPS} decisions"
        );
        if !run.steps.is_empty() {
            ensure!(
                serde_json::to_vec(&run)?.len() <= MAX_RUN_BYTES,
                "Run too large"
            );
        }

        let mut state = self.seed.clone();
        let mut history = vec![];
        let mut inputs = BTreeMap::new();
        let mut projection = self
            .app
            .project_frame(&state, &self.grants, channel, count == 0)?;
        let prefix = run.steps.len();
        for i in 0..count {
            *step = Some(i);
            if i >= prefix {
                let n = request.picks[i - prefix];
                let choice = n
                    .checked_sub(1)
                    .and_then(|index| projection.choices.get(index))
                    .with_context(|| format!("Choice {n} is unavailable at checkpoint {i}"))?;
                let mut decision = choice.decision.clone();
                let fields = if !request.submissions.is_empty() {
                    request.submissions.get(i - prefix)
                } else if i + 1 == count {
                    request.fields.as_ref()
                } else {
                    None
                };
                if let Some(fields) = fields {
                    for (key, value) in fields {
                        ensure!(
                            choice.fields.iter().any(|f| &f.name == key),
                            "{key} is not an editable field of choice {n}"
                        );
                        decision.args.insert(key.clone(), value.clone());
                    }
                }
                run.steps.push(decision);
            }
            let decision = &run.steps[i];
            let choice = projection
                .choices
                .iter()
                .find(|c| c.matches(decision))
                .with_context(|| {
                    format!(
                        "{} is not offered with those arguments at checkpoint {i}",
                        decision.action
                    )
                })?;
            self.app.validate_fields(choice, decision)?;
            let call = Call {
                channel: channel.to_owned(),
                action: decision.action.clone(),
                args: decision.args.clone(),
            };
            history.push(choice.label.clone());
            if !choice.fields.is_empty() {
                inputs.insert(i, choice.fields.clone());
            }
            // Seed rows have version 1. Steps are numbered from 1 in the UI.
            state = self
                .app
                .play_step(&state, i as i64 + 2, call, &self.grants)
                .with_context(|| format!("Performing {} at checkpoint {i}", decision.action))?;
            projection = self
                .app
                .project_frame(&state, &self.grants, channel, i + 1 == count)?;
        }
        if !request.picks.is_empty() || run.steps.is_empty() {
            ensure!(
                serde_json::to_vec(&run)?.len() <= MAX_RUN_BYTES,
                "Run too large"
            );
        }
        let mut origins = BTreeMap::new();
        for (name, revision) in &projection.revisions {
            ensure!(
                (1..=run.steps.len() as i64 + 1).contains(revision),
                "Metric {name} refers to a revision outside this run"
            );
            if *revision > 1 {
                origins.insert(name.clone(), *revision as usize - 2);
            }
        }
        Ok(Frame {
            title: self.app.screen.as_ref().unwrap().title.clone(),
            origins,
            run,
            inputs,
            history,
            projection,
        })
    }
}
