//! Portable, input-only session recordings. One download spans all rooms.
//! No program text, seed, grants, resolved decisions or host keys cross
//! this boundary. Submitted values and participant IDs are still private.
use super::{journal::Outcome, *};

const RECORDING: &str = "shrapnel.recording/1";

/// Decisions in one part of a download, and about how many bytes.
pub(super) const PAGE: usize = 128;
pub(super) const PART: usize = 192 * 1024;

pub(super) fn too_long() -> anyhow::Error {
    problem(
        409,
        "recording_long",
        "This history is too long to download. Copy the .sqlite file instead.",
    )
}

impl Journal {
    fn decided(&self, seq: usize) -> Option<&Event> {
        #[cfg(feature = "native")]
        if seq <= self.dropped {
            return self.page.iter().find(|event| event.seq == seq);
        }
        self.events.get(seq.checked_sub(self.dropped + 1)?)
    }

    pub(super) fn recording(
        &self,
        app: &App,
        after: usize,
        through: usize,
        expected: &str,
    ) -> Result<Value> {
        if !self.upgrades.is_empty() {
            return Err(problem(
                409,
                "recording_upgraded",
                "This session has been upgraded. A download covers one version of the app. Copy the .sqlite file instead.",
            ));
        }
        // What opens a download holds no more than this.
        if through > MAX_EVENTS {
            return Err(too_long());
        }
        // The journal is append-only. Pinning both the length and digest
        // makes pagination stable even if new proposals arrive mid-download.
        let gone = || {
            problem(
                409,
                "recording_mismatch",
                "The requested history is unavailable. Verify replay again.",
            )
        };
        let last = self.decided(through).ok_or_else(gone)?;
        if after >= through || last.digest != expected {
            return Err(gone());
        }
        let mut steps = Vec::new();
        let mut bytes = 0;
        for seq in (after + 1..=through).take(PAGE) {
            // Storage brings back no more than there is room for.
            let Some(event) = self.decided(seq) else {
                break;
            };
            let mut step = json!({
                "seq":event.seq, "actor":event.actor,
                "request":event.request, "digest":event.digest
            });
            if let Some(clock) = &event.clock {
                step["clock"] = json!(clock);
            }
            bytes += serde_json::to_vec(&step)?.len();
            if bytes > PART && !steps.is_empty() {
                break;
            }
            steps.push(step);
        }
        if steps.is_empty() {
            return Err(gone());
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
    #[serde(default)]
    clock: Option<Clock>,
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
    pub fn from_recording(app: &App, bytes: &[u8], expected_digest: Option<&str>) -> Result<Self> {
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
                    &Outcome {
                        digest: &step.digest,
                        clock: step.clock.as_ref(),
                        decision: None,
                    },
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
        File::open(from)
            .with_context(|| from.display().to_string())?
            .take(MAX_RECORDING_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        let app = image.compile()?;
        let journal = Journal::from_recording(&app, &bytes, expected_digest)?;
        Self::snapshot(out, image, &journal)
    }
}
