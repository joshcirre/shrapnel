//! One zero-import WebAssembly module. JS writes a JSON request, invokes the
//! interpreter synchronously, then copies the reply before the next call.
//! Rust owns the backing vector throughout, including allocation and cleanup.
use crate::{
    language::compile,
    play::{Frame, Player},
};
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::cell::RefCell;

thread_local! {
    static BUFFER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static PLAYER: RefCell<Option<Player>> = const { RefCell::new(None) };
}

#[derive(Deserialize)]
struct App {
    source: String,
    seed: String,
}

#[unsafe(no_mangle)]
pub extern "C" fn input(length: u32) -> *mut u8 {
    if length > 4 * 1024 * 1024 {
        return std::ptr::null_mut();
    }
    BUFFER.with_borrow_mut(|buf| {
        buf.clear();
        buf.resize(length as usize, 0);
        buf.as_mut_ptr()
    })
}

fn call(op: u32, bytes: &[u8]) -> Result<Frame> {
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

#[unsafe(no_mangle)]
pub extern "C" fn invoke(op: u32) -> usize {
    BUFFER.with_borrow_mut(|buf| {
        let result = call(op, buf);
        buf.clear();
        match result {
            Ok(frame) if op == 2 => serde_json::to_writer(&mut *buf, &frame.brief()),
            Ok(frame) => serde_json::to_writer(&mut *buf, &frame),
            Err(error) => {
                let mut result = serde_json::json!({"error":format!("{error:#}")});
                if let Some(invalid) = error.downcast_ref::<crate::play::FieldError>() {
                    result["field"] = serde_json::json!(invalid.field);
                }
                serde_json::to_writer(&mut *buf, &result)
            }
        }
        .expect("JSON in memory");
        buf.len()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn output() -> *const u8 {
    BUFFER.with_borrow(|buf| buf.as_ptr())
}
