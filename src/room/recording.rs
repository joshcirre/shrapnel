//! Portable, input-only session recordings. One download spans all rooms.
//! No program text, seed, grants, resolved decisions or host keys cross
//! this boundary. Submitted values and participant IDs are still private.
use super::*;

const RECORDING: &str = "shrapnel.recording/1";

impl Journal {
    pub(super) fn recording(
        &self,
        app: &App,
        after: usize,
        through: usize,
        expected: &str,
    ) -> Result<Value> {
        // The journal is append-only. Pinning both the length and digest
        // makes pagination stable even if new proposals arrive mid-download.
        if after >= through || through > self.len() || self.events[through - 1].digest != expected {
            return Err(problem(
                409,
                "recording_mismatch",
                "The requested history is unavailable. Verify replay again.",
            ));
        }
        let mut steps = Vec::new();
        let mut bytes = 0;
        for event in self.events[after..through].iter().take(128) {
            let step = json!({
                "seq":event.seq, "actor":event.actor,
                "request":event.request, "digest":event.digest
            });
            bytes += serde_json::to_vec(&step)?.len();
            if bytes > 192 * 1024 && !steps.is_empty() {
                break;
            }
            steps.push(step);
        }
        Ok(json!({
            "format":RECORDING, "fingerprint":app.fingerprint,
            "events":through, "digest":expected, "steps":steps,
        }))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    seq: usize,
    actor: Actor,
    request: Mutation,
    digest: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recording {
    format: String,
    fingerprint: String,
    events: usize,
    digest: String,
    steps: Vec<Input>,
}

impl Journal {
    /// Replay typed inputs against the trusted program, never executable state
    /// supplied by the recording. Publish the result only after the last check.
    pub(crate) fn from_recording(
        app: &App,
        bytes: &[u8],
        expected_digest: Option<&str>,
    ) -> Result<Self> {
        ensure!(
            bytes.len() <= MAX_RECORDING_BYTES,
            "Recording exceeds the session size limit."
        );
        let data: Recording =
            serde_json::from_slice(bytes).context("Expected a Shrapnel recording.")?;
        ensure!(data.format == RECORDING, "Unknown recording format.");
        ensure!(
            (1..=MAX_EVENTS).contains(&data.events) && data.steps.len() == data.events,
            "Incomplete recording."
        );
        if let Some(digest) = expected_digest {
            ensure!(
                digest == data.digest,
                "Recording does not match the expected digest."
            );
        }
        ensure!(
            data.fingerprint == app.fingerprint,
            "Recording needs its original program, seed and grants. Use --app to select them."
        );
        let mut journal = Journal::new(app);
        for step in data.steps {
            journal
                .replay_input(
                    app,
                    step.seq,
                    &step.actor,
                    &step.request,
                    &step.digest,
                    None,
                )
                .with_context(|| format!("Cannot restore event {}", step.seq))?;
        }
        ensure!(
            journal.last_hash(app) == &data.digest,
            "Recording digest mismatch."
        );
        Ok(journal)
    }
}

#[cfg(feature = "native")]
impl storage::Database {
    /// Never append to a running room or create a file before full replay.
    pub fn restore_recording(
        from: &std::path::Path,
        out: &std::path::Path,
        image: Image,
        expected_digest: Option<&str>,
    ) -> Result<Value> {
        use std::{fs::File, io::Read};
        let mut bytes = vec![];
        File::open(from)?
            .take(MAX_RECORDING_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        let app = image.compile()?;
        let journal = Journal::from_recording(&app, &bytes, expected_digest)?;
        Self::snapshot(out, image, &journal)
    }
}
