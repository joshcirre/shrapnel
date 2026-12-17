//! Run an explicit candidate program over a verified checkpoint's original
//! tables and exact recorded replies, then project one approval in memory on
//! both sides. Nothing is approved, written, delivered or asked for.
mod depth;

use super::{Checkpoint, Image};
use crate::{
    language::{Names, Program, compile_candidate},
    runtime::{Answer, Effect, Execution, Observation, Wait},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

/// Candidate source is text, never a path or module list. 1 MiB is ample.
pub const MAX_CANDIDATE: usize = 1024 * 1024;

fn digest_text(digest: &str) -> Result<()> {
    ensure!(
        digest.len() == 64
            && digest
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
        "Expected a trusted SHA-256 digest of 64 lowercase hex digits"
    );
    Ok(())
}

// A candidate may change logic, not the interface the recording was made under.
fn contract(original: &Program, candidate: &Program) -> Result<()> {
    ensure!(
        candidate.workspace == original.workspace,
        "The candidate must use workspace {}",
        original.workspace
    );
    ensure!(
        candidate.tables == original.tables && candidate.types == original.types,
        "The candidate changed tables or types"
    );
    ensure!(
        candidate.effects == original.effects && candidate.outputs == original.outputs,
        "The candidate changed an effect or request signature"
    );
    ensure!(
        candidate.providers == original.providers
            && candidate.read_bindings == original.read_bindings
            && candidate.model_prompts == original.model_prompts,
        "The candidate changed a provider, read binding or model instruction"
    );
    ensure!(
        candidate.actions.keys().eq(original.actions.keys()),
        "The candidate changed the set of actions or workflows"
    );
    // A candidate file is a whole program. Do not let an unrelated entry
    // point acquire new channels or authority behind an unchanged review.
    for (name, old) in &original.actions {
        let new = &candidate.actions[name];
        ensure!(
            new.workflow == old.workflow
                && new.proposal == old.proposal
                && new.params == old.params
                && new.channels == old.channels
                && new.fails == old.fails,
            "The candidate changed the contract of action or workflow {name}"
        );
        ensure!(
            new.needs.is_subset(&old.needs),
            "The candidate needs capabilities that {name} did not have"
        );
    }
    ensure!(
        candidate.grants().is_subset(&original.grants()),
        "The candidate changed screen capabilities"
    );
    Ok(())
}

struct Side {
    source_digest: String,
    wait: Wait,
    effects: Vec<Effect>,
    pending_records: Vec<Observation>,
    records: Vec<Observation>,
}

impl Side {
    fn json(&self) -> Value {
        json!({"source_digest":self.source_digest, "wait":self.wait,
            "effects":self.effects, "pending_records":self.pending_records,
            "records":self.records})
    }
}

fn changed(records: Vec<Observation>) -> Vec<Observation> {
    // A write advances the row revision even if it restores the same field
    // values. Only observations without an after image are pure reads.
    records
        .into_iter()
        .filter(|row| row.after.is_some())
        .collect()
}

impl Image {
    /// Project the pending review in memory. Recovery already replayed the
    /// original through this step, so reuse that verification.
    fn project(
        &self,
        program: &Program,
        grants: &Names,
        source: &str,
        paused: Execution,
    ) -> Result<Side> {
        let wait = paused
            .wait
            .filter(|wait| wait.provider == "approval")
            .context("Expected to stop at a review using only the recorded replies")?;
        ensure!(
            wait.effect == self.wait.effect && wait.step == self.wait.step,
            "Expected the same review as the recorded workflow"
        );
        ensure!(
            paused.entry.effects.is_empty(),
            "Unexpected effect before review"
        );
        let mut approved = paused.entry.answers;
        approved.push(Answer {
            request: wait.clone(),
            value: Value::Bool(true),
        });
        let Execution {
            entry, wait: next, ..
        } = program.execute(
            &self.state,
            self.base + 1,
            self.entry.call.clone(),
            grants,
            &approved,
        )?;
        ensure!(
            next.is_none(),
            "Unexpected request after the projected approval"
        );
        ensure!(
            entry.effects.iter().all(|effect| effect.preview),
            "A comparison can only describe preview effects"
        );
        Ok(Side {
            source_digest: crate::sha256(source.as_bytes()),
            wait,
            effects: entry.effects,
            pending_records: changed(paused.entry.records),
            records: changed(entry.records),
        })
    }
}

impl Checkpoint {
    /// Shared by `recover --compare` and WebAssembly operation 9.
    pub fn compare(&self, expected: &str, candidate: &str) -> Result<Value> {
        digest_text(expected)?;
        ensure!(
            candidate.len() <= MAX_CANDIDATE,
            "The candidate program is too large"
        );
        // Every block, request and reply, replayed against the saved review.
        let recovered = self.recover(Some(expected), None)?;
        let image = &recovered.image;
        ensure!(
            image.wait.provider == "approval",
            "The checkpoint must stop at a review"
        );
        let candidate_program = compile_candidate(candidate)?;
        contract(&recovered.program, &candidate_program)?;
        depth::check(&candidate_program, &image.entry.call.action)?;
        // The candidate never gains a capability from its own declarations.
        let grants = recovered.program.grants();
        let original = image.project(
            &recovered.program,
            &grants,
            &image.source,
            recovered.execution,
        )?;
        let paused = candidate_program.execute(
            &image.state,
            image.base + 1,
            image.entry.call.clone(),
            &grants,
            &image.entry.answers,
        )?;
        let candidate = image.project(&candidate_program, &grants, candidate, paused)?;
        let matches = original.wait == candidate.wait
            && original.effects == candidate.effects
            && original.pending_records == candidate.pending_records
            && original.records == candidate.records;
        Ok(json!({
            "verified":true, "committed":false, "digest":self.digest,
            "reused":image.entry.answers.len(), "matches":matches,
            "original":original.json(), "candidate":candidate.json()
        }))
    }
}
