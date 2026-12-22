//! Pure playback of a workflow that started at the program's seed. Both
//! hosts use the normal interpreter and its full request equality check.
//! A recording is trusted input, not a signed assertion about its author.
use crate::{
    language::{Names, Program},
    runtime::{Answer, Call, Effect, State, Wait},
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

impl Recording {
    pub fn verify(&self, program: &Program, seed: &State, grants: &Names) -> Result<()> {
        ensure!(
            !program.uses_clock,
            "A recording has no clock. Record a program that doesn't ask for the date."
        );
        ensure!(
            self.answers.iter().all(|a| a.request.portable()),
            "Only recorded model replies and bound reads can be reused"
        );
        ensure!(
            self.wait.provider == "approval",
            "The recording must stop before review"
        );
        let (initial, _) = program.replay_preview(seed, &self.call, grants, &self.answers)?;
        ensure!(
            initial.as_ref() == Some(&self.wait),
            "The program no longer produces this review request"
        );
        Ok(())
    }
}

impl Playback {
    pub fn new(program: Program, seed: State, grants: Names, recording: Recording) -> Result<Self> {
        recording.verify(&program, &seed, &grants)?;
        Ok(Self {
            program,
            seed,
            grants,
            recording,
        })
    }

    fn execute(&self, answers: &[Answer]) -> Result<(Option<Wait>, Vec<Effect>)> {
        self.program
            .replay_preview(&self.seed, &self.recording.call, &self.grants, answers)
    }

    /// Run different code against the same seed and exact recorded requests.
    /// The draft may differ. Neither version can be approved by this call.
    pub fn compare_review(&self, candidate: &Program) -> Result<Value> {
        ensure!(
            candidate.tables == self.program.tables && candidate.types == self.program.types,
            "Compare programs with the same tables and types"
        );
        let (review, effects) = candidate.replay_preview(
            &self.seed,
            &self.recording.call,
            &self.grants,
            &self.recording.answers,
        )?;
        ensure!(effects.is_empty(), "Unexpected effect before review");
        let review = review
            .filter(|wait| wait.provider == "approval")
            .context("The comparison must stop at a review")?;
        Ok(json!({
            "reused":self.recording.answers.len(),
            "matches":review == self.recording.wait,
            "original":self.recording.wait,
            "wait":review
        }))
    }

    pub fn run(&self, request: Request) -> Result<Value> {
        let saved = &self.recording.answers;
        let through = request.through.unwrap_or(saved.len());
        let prefix = saved.get(..through).context("Unknown checkpoint")?;
        let mut replies = std::borrow::Cow::Borrowed(prefix);
        let (mut wait, mut effects) = self.execute(&replies)?;
        let replaced = request.answer.is_some();
        if let Some(value) = request.answer {
            let next = wait.take().context("No pending model request")?;
            ensure!(
                next.provider == "model",
                "A model answer cannot replace a read or approve a request"
            );
            replies.to_mut().push(Answer {
                request: next,
                value,
            });
            (wait, effects) = self.execute(&replies)?;
        }
        if let Some(review) = request.approval {
            ensure!(
                review.provider == "approval" && wait.as_ref() == Some(&review),
                "Review the current preview before approving"
            );
            replies.to_mut().push(Answer {
                request: review,
                value: Value::Bool(true),
            });
            (wait, effects) = self.execute(&replies)?;
        }
        Ok(json!({
            "reused":through,
            "replaced":replaced,
            "wait":wait,
            "effects":effects,
        }))
    }
}
