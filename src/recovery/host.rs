//! Stateless execution for hosts that already own a queue and transactions.
//! Each reply is tied to both the checkpoint digest and the exact pending
//! request. The host owns authorization and compare-and-swap of the new head.
use super::{Checkpoint, Image};
use crate::{
    language::{Program, compile},
    runtime::{Answer, Call, Clock, Execution, Row, State, Wait},
};
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Start {
        source: String,
        action: String,
        args: Row,
        seed: Option<String>,
        /// When this is, for a program that asks for the date.
        clock: Option<Clock>,
    },
    Resume {
        checkpoint: Box<Checkpoint>,
        digest: String,
        through: Option<usize>,
        request: Wait,
        value: Value,
    },
}

struct Origin {
    source: String,
    state: State,
    base: i64,
    run: i64,
    branch: String,
}

impl Request {
    pub fn execute(self) -> Result<Value> {
        match self {
            Self::Start {
                source,
                action,
                args,
                seed,
                clock,
            } => {
                let program = compile(&source)?;
                ensure!(
                    clock.is_some() == program.uses_clock,
                    "{}",
                    if program.uses_clock {
                        "This program asks for the date. Pass a clock, as in {\"now\":\"2026-07-31T14:05:00\"}"
                    } else {
                        "This program never asks for the date. Leave out the clock."
                    }
                );
                let mut state = program.seed(seed.as_deref().unwrap_or("{}"))?;
                state.clock = clock;
                let call = Call {
                    channel: "cli".into(),
                    action,
                    args,
                };
                let execution = program.execute(&state, 2, call, &program.grants(), &[])?;
                finish(
                    &program,
                    execution,
                    Origin {
                        source,
                        state,
                        base: 1,
                        run: 1,
                        branch: "main".into(),
                    },
                )
            }
            Self::Resume {
                checkpoint,
                digest,
                through,
                request,
                value,
            } => {
                let recovered = checkpoint.recover(Some(&digest), through)?;
                ensure!(
                    recovered.execution.wait.as_ref() == Some(&request),
                    "Unexpected pending request"
                );
                ensure!(
                    request.portable(),
                    "A host can only answer a model request or a bound read"
                );
                let mut answers = recovered.execution.entry.answers;
                answers.push(Answer { request, value });
                let image = recovered.image;
                let execution = image.execute(&recovered.program, &answers)?;
                finish(
                    &recovered.program,
                    execution,
                    Origin {
                        source: image.source,
                        state: image.state,
                        base: image.base,
                        run: image.run,
                        branch: image.branch,
                    },
                )
            }
        }
    }
}

fn finish(program: &Program, execution: Execution, origin: Origin) -> Result<Value> {
    ensure!(
        execution.entry.effects.iter().all(|e| e.preview),
        "A portable host cannot deliver effects"
    );
    // Action results are previews, never a transaction or a delivery receipt.
    let mut result = json!({"workspace":program.workspace, "committed":false});
    if let Some(wait) = execution.wait {
        result["wait"] = json!(&wait);
        let image = Image {
            source: origin.source,
            state: origin.state,
            base: origin.base,
            run: origin.run,
            branch: origin.branch,
            entry: execution.entry,
            wait,
        };
        result["checkpoint"] = json!(image.seal(program)?);
    } else {
        ensure!(
            execution
                .entry
                .records
                .iter()
                .all(|row| row.before == row.after),
            "A portable host cannot commit table edits"
        );
        result["effects"] = json!(execution.entry.effects);
    }
    Ok(result)
}
