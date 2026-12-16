//! Pure playback of a workflow that started at the program's seed. Both
//! hosts use the normal interpreter and its full request equality check.
//! A recording is trusted input, not a signed assertion about its author.
use crate::{
    language::{Names, Program},
    runtime::{Answer, Call, Execution, State, Wait},
};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recording {
    call: Call,
    answers: Vec<Answer>,
    wait: Wait,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub through: Option<usize>,
    pub answer: Option<Value>,
    // Only an exact match with the current preview can advance a review.
    pub approval: Option<Wait>,
}

pub struct Playback {
    program: Program,
    seed: State,
    grants: Names,
    recording: Recording,
}

impl Playback {
    pub fn new(program: Program, seed: State, grants: Names, recording: Recording) -> Result<Self> {
        ensure!(
            recording
                .answers
                .iter()
                .all(|a| a.request.provider == "model"),
            "Only recorded model replies can be reused"
        );
        ensure!(
            recording.wait.provider == "approval",
            "The recording must stop before review"
        );
        let playback = Self {
            program,
            seed,
            grants,
            recording,
        };
        let initial = playback.execute(&playback.recording.answers)?;
        ensure!(
            initial.wait.as_ref() == Some(&playback.recording.wait),
            "The program no longer produces this review request"
        );
        Ok(playback)
    }

    fn execute(&self, answers: &[Answer]) -> Result<Execution> {
        let result = self.program.execute(
            &self.seed,
            2,
            self.recording.call.clone(),
            &self.grants,
            answers,
        )?;
        ensure!(
            result.entry.effects.iter().all(|effect| effect.preview),
            "Playback permits preview effects only"
        );
        Ok(result)
    }

    pub fn run(&self, request: Request) -> Result<Value> {
        let saved = &self.recording.answers;
        let through = request.through.unwrap_or(saved.len());
        let prefix = saved.get(..through).context("Unknown checkpoint")?;
        let mut execution = self.execute(prefix)?;
        let replaced = request.answer.is_some();
        if let Some(value) = request.answer {
            let next = execution.wait.take().context("No pending model request")?;
            ensure!(
                next.provider == "model",
                "A model answer cannot approve a request"
            );
            let mut replies = execution.entry.answers;
            replies.push(Answer {
                request: next,
                value,
            });
            execution = self.execute(&replies)?;
        }
        if let Some(review) = request.approval {
            ensure!(
                review.provider == "approval" && execution.wait.as_ref() == Some(&review),
                "Review the current preview before approving"
            );
            let mut replies = execution.entry.answers;
            replies.push(Answer {
                request: review,
                value: Value::Bool(true),
            });
            execution = self.execute(&replies)?;
        }
        Ok(json!({
            "reused":through,
            "replaced":replaced,
            "wait":execution.wait,
            "effects":execution.entry.effects,
        }))
    }
}
