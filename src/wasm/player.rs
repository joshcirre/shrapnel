use crate::{
    language::compile,
    play::{Frame, Player},
};
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::cell::RefCell;

thread_local! {
    static PLAYER: RefCell<Option<Player>> = const { RefCell::new(None) };
}

#[derive(Deserialize)]
struct App {
    source: String,
    seed: String,
}

pub(super) fn call(op: u32, bytes: &[u8]) -> Result<Frame> {
    let mut frame = answer(op, bytes)?;
    frame.rows = std::mem::take(&mut frame.projection.rows);
    Ok(frame)
}

fn answer(op: u32, bytes: &[u8]) -> Result<Frame> {
    PLAYER.with_borrow_mut(|slot| match op {
        0 => {
            // App definitions are trusted and embedded at build time. Run
            // imports only reach play operations and cannot replace the program or seed.
            *slot = None;
            let app: App = serde_json::from_slice(bytes)?;
            let p = compile(&app.source)?;
            let seed = p.seed(&app.seed)?;
            let grants = p.grants();
            let player = Player::new(p, seed, grants)?;
            let first = player.play(Default::default(), "web")?;
            *slot = Some(player);
            Ok(first)
        }
        1 | 2 => slot.as_ref().context("Load a program first")?.play(
            serde_json::from_slice(bytes)?,
            if op == 2 { "agent" } else { "web" },
        ),
        _ => bail!("Unknown player operation"),
    })
}
