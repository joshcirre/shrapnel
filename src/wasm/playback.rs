//! A host with no network, clock, storage, model or delivery imports.
//! Source, seed and answers are supplied by the same trusted page build.
use crate::{
    language::compile,
    play::Player,
    playback::{Playback, Recording},
};
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::{Value, json};
use std::cell::RefCell;

thread_local! {
    static PLAYBACK: RefCell<Option<Playback>> = const { RefCell::new(None) };
    static APP: RefCell<Option<Player>> = const { RefCell::new(None) };
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct App {
    source: String,
    seed: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Setup {
    source: String,
    seed: String,
    recording: Recording,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Restore {
    checkpoint: crate::recovery::Checkpoint,
    digest: String,
    through: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Compare {
    checkpoint: crate::recovery::Checkpoint,
    digest: String,
    source: String,
}

#[unsafe(no_mangle)]
pub extern "C" fn shrapnel_playback_v1() -> u32 {
    1
}

#[cfg(feature = "host")]
#[unsafe(no_mangle)]
pub extern "C" fn shrapnel_host_v1() -> u32 {
    1
}

pub(super) fn call(op: u32, bytes: &[u8]) -> Result<Value> {
    PLAYBACK.with_borrow_mut(|slot| match op {
        0 => {
            *slot = None;
            let setup: Setup = serde_json::from_slice(bytes)?;
            let program = compile(&setup.source)?;
            let seed = program.seed(&setup.seed)?;
            let grants = program.grants();
            let player = Playback::new(program, seed, grants, setup.recording)?;
            let result = player.run(Default::default())?;
            *slot = Some(player);
            Ok(result)
        }
        1 => slot
            .as_ref()
            .context("Load a recording first")?
            .run(serde_json::from_slice(bytes)?),
        2 => {
            // A separate compiler check cannot replace the loaded recording.
            let source: String = serde_json::from_slice(bytes)?;
            let program = compile(&source)?;
            Ok(json!({"workspace":program.workspace, "grants":program.grants()}))
        }
        // Interactive examples use the same player and decisions as the CLI.
        // This slot is separate from the saved model conversation and the editor.
        3 => APP.with_borrow_mut(|app| {
            *app = None;
            let App { source, seed } = serde_json::from_slice(bytes)?;
            let program = compile(&source)?;
            let state = program.seed(&seed)?;
            let grants = program.grants();
            *app = Some(Player::new(program, state, grants)?);
            Ok(Value::Null)
        }),
        4 | 5 => APP.with_borrow(|app| {
            let player = app.as_ref().context("Load an example first")?;
            let frame = player.play(
                serde_json::from_slice(bytes)?,
                if op == 4 { "web" } else { "agent" },
            )?;
            Ok(frame.brief())
        }),
        // Run a candidate against the original seed without replacing either slot.
        6 => {
            let player = slot.as_ref().context("Load a recording first")?;
            let source: String = serde_json::from_slice(bytes)?;
            player.compare_review(&compile(&source)?)
        }
        // A separate machine, with no access to either live slot.
        7 => {
            let restore: Restore = serde_json::from_slice(bytes)?;
            restore
                .checkpoint
                .recover(Some(&restore.digest), restore.through)?
                .preview()
        }
        #[cfg(feature = "host")]
        8 => serde_json::from_slice::<crate::recovery::host::Request>(bytes)?.execute(),
        // The same verifier as `recover --compare`, with no access to either slot.
        9 => {
            let compare: Compare = serde_json::from_slice(bytes)?;
            compare.checkpoint.compare(&compare.digest, &compare.source)
        }
        _ => bail!("Unknown playback operation"),
    })
}
