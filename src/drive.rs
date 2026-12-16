//! One JSON line per model request and response. The model adapter has
//! no reason to see unrelated records, the journal, or an approval body.
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use shrapnel::{room::MAX_REQUEST, store::Store};
use std::io::{self, BufRead, Read, Write};

#[derive(Deserialize)]
#[serde(deny_unknown_fields, untagged)]
enum Reply {
    Answer { id: i64, step: usize, value: Value },
    Unavailable { error: String },
}

pub fn run(
    store: &mut Store,
    id: i64,
    limit: u8,
    expected_step: Option<usize>,
    checkpoints: Option<&std::path::Path>,
) -> Result<Value> {
    // Check the program, grants, journal and pending request before revealing
    // any observations. No transaction remains open during inference.
    let mut run = store.replay_run(id)?["run"].take();
    if let Some(step) = expected_step {
        ensure!(
            run["wait"]["provider"] == "model" && run["wait"]["step"] == step,
            "This model request has changed. Refresh the run."
        );
    }
    if let Some(dir) = checkpoints {
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(dir)
            .context("Choose a new directory for checkpoints")?;
    }
    let mut input = io::stdin().lock();
    for turn in 0..=limit {
        let wait = &run["wait"];
        // Save before handing control to an external process. Even if the
        // host dies during inference, all previous answers are recoverable.
        if let Some(dir) = checkpoints
            && !wait.is_null()
        {
            let step = wait["step"].as_u64().context("Missing workflow step")?;
            let out = dir.join(format!("step-{step:03}.shrun"));
            crate::transfer::save(store, id, None, &out)?;
        }
        let reason = if wait.is_null() {
            "terminal"
        } else if wait["provider"] != "model" {
            wait["provider"].as_str().context("Missing provider")?
        } else if turn == limit {
            "limit"
        } else {
            let request = json!({"kind":"model","id":id,"request":wait});
            let mut output = io::stdout().lock();
            writeln!(output, "{request}")?;
            output.flush()?;
            let mut line = Vec::new();
            let read = input
                .by_ref()
                .take((MAX_REQUEST + 2) as u64)
                .read_until(b'\n', &mut line)?;
            ensure!(
                read != 0,
                "No reply for run {id}. Restart drive to continue."
            );
            if line.last() == Some(&b'\n') {
                line.pop();
            } else if read > MAX_REQUEST {
                input.skip_until(b'\n')?;
            }
            ensure!(
                line.len() <= MAX_REQUEST,
                "A model reply can use at most 16 KiB."
            );
            let reply: Reply = serde_json::from_slice(&line)
                .context("Reply with id, step and value on one line")?;
            let (reply_id, step, value) = match reply {
                Reply::Answer { id, step, value } => (id, step, value),
                Reply::Unavailable { error } => bail!("Model unavailable. {error}"),
            };
            ensure!(
                reply_id == id && wait["step"] == step,
                "Unexpected run or step"
            );
            // Resume checks both the declared result type and the current
            // pending step in the same transaction that stores the answer.
            run = store.resume(id, step, value)?;
            continue;
        };
        return Ok(json!({"kind":"stop","id":id,"status":run["status"],"reason":reason}));
    }
    unreachable!("The last iteration always stops")
}
