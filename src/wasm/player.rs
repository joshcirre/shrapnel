use crate::{
    language::compile,
    play::{Frame, Player, Request},
};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cell::RefCell;

thread_local! {
    static PLAYER: RefCell<Option<Player>> = const { RefCell::new(None) };
}

#[derive(Deserialize)]
struct App {
    source: String,
    seed: String,
}

#[derive(Deserialize)]
struct Asked {
    page: Request,
    number: usize,
}

#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum Answer {
    Page(Box<Frame>),
    Other(Value),
}

pub(super) fn call(op: u32, bytes: &[u8]) -> Result<Answer> {
    if op == 3 {
        let asked: Asked = serde_json::from_slice(bytes)?;
        return PLAYER.with_borrow(|slot| {
            let player = slot.as_ref().context("Load a program first")?;
            player.file(asked.page, asked.number).map(Answer::Other)
        });
    }
    let mut frame = answer(op, bytes)?;
    if op == 2 {
        return Ok(Answer::Other(frame.brief()));
    }
    frame.rows = std::mem::take(&mut frame.projection.rows);
    Ok(Answer::Page(Box::new(frame)))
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
