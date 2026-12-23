//! A portable checkpoint of one suspended workflow, including its original
//! tables. No file I/O, SQLite, inference or remote tools in the verifier.
mod blocks;
mod compare;
mod compatibility;
#[cfg(any(feature = "native", feature = "host"))]
pub mod host;
pub use blocks::{Checkpoint, MAX_INPUT, MultipleShardLoss};
pub use compare::MAX_CANDIDATE;
pub use compatibility::{ABI, FEATURES, FORMAT, LEGACY};

use crate::{
    language::{Program, compile},
    runtime::{Answer, Entry, Execution, State, Wait, YOU},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Image {
    pub source: String,
    pub run: i64,
    pub branch: String,
    pub base: i64,
    pub state: State,
    pub entry: Entry,
    pub wait: Wait,
}

pub struct Recovered {
    pub(crate) program: Program,
    pub(crate) image: Image,
    pub(crate) execution: Execution,
    pub report: Value,
}

impl Image {
    #[cfg(any(feature = "native", feature = "host"))]
    pub(crate) fn seal(&self, program: &Program) -> Result<Checkpoint> {
        let checkpoint = Checkpoint::encode(&serde_json::to_vec(self)?, program)?;
        // Refuse to hand out a checkpoint a fresh host cannot verify.
        checkpoint.recover(None, None)?;
        Ok(checkpoint)
    }

    fn validate(&self, program: &Program) -> Result<()> {
        ensure!(
            (1..i64::MAX - 1).contains(&self.base) && self.run > 0,
            "Invalid origin"
        );
        ensure!(
            self.state.keys().eq(program.tables.keys()),
            "Checkpoint tables changed"
        );
        ensure!(
            self.entry.clock.is_some() == program.uses_clock,
            "Checkpoint clock changed"
        );
        for (name, table) in &self.state {
            let last = table.last().unwrap_or(1);
            ensure!(
                crate::language::Kind::Int.accepts(program, &last.into()) && last > 0,
                "Invalid checkpoint table {name}"
            );
            for (id, record) in table {
                program.validate(&program.tables[name], &*record.fields)?;
                ensure!(
                    record.fields["id"] == *id && (1..=self.base).contains(&record.version),
                    "Invalid checkpoint row in {name}"
                );
            }
        }
        let call = &self.entry.call;
        ensure!(
            program
                .actions
                .get(&call.action)
                .is_some_and(|a| a.workflow),
            "Expected a suspended workflow"
        );
        ensure!(
            call.channel != "agent",
            "An agent proposal must stay on a fork"
        );
        ensure!(
            self.entry.answers.iter().all(|a| a.request.portable()),
            "Only model replies and bound reads can travel. Review decisions stay on the original machine."
        );
        Ok(())
    }

    fn execute(&self, program: &Program, answers: &[Answer]) -> Result<Execution> {
        program.execute(
            &self.state,
            self.base + 1,
            self.entry.call.clone(),
            &program.grants(),
            answers,
        )
    }
}

impl Checkpoint {
    pub fn recover(&self, expected: Option<&str>, through: Option<usize>) -> Result<Recovered> {
        let (bytes, repaired) = self.decode(expected)?;
        let mut image: Image = serde_json::from_slice(&bytes)?;
        image.state.clock.clone_from(&image.entry.clock);
        image.state.me = Some(YOU.into());
        let program = compile(&image.source)?;
        let runtime = self.requirements(&program)?;
        image.validate(&program)?;
        let answers = &image.entry.answers;
        let keep = through.unwrap_or(answers.len());
        let prefix = answers.get(..keep).context("Unknown workflow checkpoint")?;
        // Verify the entire recording even when reopening an earlier step.
        let mut execution = image.execute(&program, answers)?;
        ensure!(
            execution.wait.as_ref() == Some(&image.wait) && execution.entry == image.entry,
            "Replay diverged from the saved workflow"
        );
        if keep != answers.len() {
            execution = image.execute(&program, prefix)?;
        }
        let next = execution
            .wait
            .as_ref()
            .context("Expected a pending request")?;
        let report = json!({
            "format": self.format, "runtime":runtime,
            "verified":true, "digest":self.digest, "blocks":self.count(), "repaired_block":repaired,
            "workspace":program.workspace, "action":image.entry.call.action,
            "source_digest":crate::sha256(image.source.as_bytes()),
            "origin":{"run":image.run,"branch":image.branch,"checkpoint":image.base},
            "available":answers.len(), "reused":keep, "wait":next, "committed":false
        });
        Ok(Recovered {
            program,
            image,
            execution,
            report,
        })
    }
}

impl Recovered {
    pub fn source(&self) -> &str {
        &self.image.source
    }

    /// Disposable, read-only projection for a reviewer. No approval or change
    /// is carried back to SQLite. A model cannot supply an approval here.
    pub fn preview(&self) -> Result<Value> {
        let mut report = self.report.clone();
        report["call"] = json!(self.execution.entry.call);
        report["answers"] = json!(self.execution.entry.answers);
        report["state"] = json!(self.image.state);
        if let Some(wait) = &self.execution.wait
            && wait.provider == "approval"
        {
            let mut answers = self.execution.entry.answers.clone();
            answers.push(Answer {
                request: wait.clone(),
                value: Value::Bool(true),
            });
            let draft = self.image.execute(&self.program, &answers)?;
            report["preview"] = json!({"state":draft.state,"wait":draft.wait,
                "effects":draft.entry.effects});
        }
        Ok(report)
    }
}
