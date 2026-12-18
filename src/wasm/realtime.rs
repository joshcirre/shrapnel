//! Separate zero-import target for live rooms. Only the trusted host loads
//! a program. Live clients submit fields, never a program or a state snapshot.
use crate::{
    language::compile,
    play::{
        Player,
        realtime::{Settings, Timeline},
    },
};
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::{Value, json};
use std::cell::RefCell;

thread_local! {
    static ROOM: RefCell<Option<Timeline>> = const { RefCell::new(None) };
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct App {
    source: String,
    seed: String,
    settings: Settings,
}

#[unsafe(no_mangle)]
pub extern "C" fn shrapnel_realtime_v1() -> u32 {
    1
}

pub(super) fn call(op: u32, bytes: &[u8]) -> Result<Value> {
    ROOM.with_borrow_mut(|slot| {
        if op == 10 {
            *slot = None;
            let setup: App = serde_json::from_slice(bytes)?;
            let app = compile(&setup.source)?;
            let seed = app.seed(&setup.seed)?;
            let grants = app.grants();
            let timeline = Timeline::new(Player::new(app, seed, grants)?, setup.settings)?;
            let result = json!({"run":timeline.run(), "frame": timeline.current()});
            *slot = Some(timeline);
            return Ok(result);
        }
        let timeline = slot.as_mut().context("Load a live app first")?;
        match op {
            11 => Ok(serde_json::to_value(
                timeline.append(serde_json::from_slice(bytes)?)?,
            )?),
            12 => Ok(serde_json::to_value(
                timeline.restore(serde_json::from_slice(bytes)?)?,
            )?),
            13 => Ok(serde_json::to_value(
                timeline.seek(serde_json::from_slice(bytes)?),
            )?),
            14 => {
                let fork = timeline.fork(serde_json::from_slice(bytes)?)?;
                Ok(json!({"run":fork.run(), "frame":fork.current()}))
            }
            15 => Ok(serde_json::to_value(timeline.run())?),
            _ => bail!("Unknown realtime operation"),
        }
    })
}
