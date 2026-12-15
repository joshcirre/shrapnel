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

#[cfg(feature = "native")]
mod native {
    use super::*;
    use std::{fs::File, io::Read, path::Path};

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

    impl storage::Database {
        /// The supplied image is local and trusted. Replay the entire input
        /// before even creating a new file. Never append to a running room.
        pub fn restore_recording(
            from: &Path,
            out: &Path,
            image: Image,
            expected_digest: Option<&str>,
        ) -> Result<Value> {
            // Browser-generated JSON is compact. Reserve space for the
            // envelope, delimiters and a trailing newline.
            let limit = MAX_LOG_BYTES + 64 * 1024;
            let mut bytes = vec![];
            File::open(from)?
                .take(limit as u64 + 1)
                .read_to_end(&mut bytes)?;
            ensure!(
                bytes.len() <= limit,
                "Recording exceeds the session size limit."
            );
            let data: Recording =
                serde_json::from_slice(&bytes).context("Expected a Shrapnel recording.")?;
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
            let app = image.compile()?;
            ensure!(
                data.fingerprint == app.fingerprint,
                "Recording needs its original program, seed and grants. Use --app to select them."
            );
            let mut journal = Journal::new(&app);
            for step in data.steps {
                journal
                    .replay_input(
                        &app,
                        step.seq,
                        &step.actor,
                        &step.request,
                        &step.digest,
                        None,
                    )
                    .with_context(|| format!("Cannot restore event {}", step.seq))?;
            }
            ensure!(
                journal.last_hash(&app) == &data.digest,
                "Recording digest mismatch."
            );
            Self::snapshot(out, image, &journal)
        }
    }
}
