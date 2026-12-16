//! The CLI has two distinct web targets. An explicit override always wins,
//! then the built-in copy from ./shr dist, then the development build.
use anyhow::{Context, Result, ensure};
use std::{borrow::Cow, fs, path::Path};

pub fn player(path: Option<&Path>) -> Result<Cow<'static, [u8]>> {
    load(
        path,
        include_bytes!(concat!(env!("OUT_DIR"), "/player.wasm")),
        "target/wasm32-unknown-unknown/web/shrapnel.wasm",
        false,
    )
}

pub fn sessions(path: Option<&Path>) -> Result<Cow<'static, [u8]>> {
    load(
        path,
        include_bytes!(concat!(env!("OUT_DIR"), "/sessions.wasm")),
        "target/room-runtime/wasm32-unknown-unknown/web/shrapnel.wasm",
        true,
    )
}

fn load(
    path: Option<&Path>,
    embedded: &'static [u8],
    default: &str,
    sessions: bool,
) -> Result<Cow<'static, [u8]>> {
    let name = if sessions { "sessions" } else { "player" };
    let bytes = if path.is_none() && !embedded.is_empty() {
        Cow::Borrowed(embedded)
    } else {
        let file = path.unwrap_or(Path::new(default));
        Cow::Owned(fs::read(file).with_context(|| {
            format!(
                "Missing {name} runtime at {}. Use ./shr dist or supply --wasm.",
                file.display()
            )
        })?)
    };
    let marker = b"shrapnel_room_v1";
    let playback = b"shrapnel_playback_v1";
    ensure!(
        bytes.starts_with(b"\0asm\x01\0\0\0")
            && !bytes.windows(playback.len()).any(|w| w == playback)
            && bytes.windows(marker.len()).any(|w| w == marker) == sessions,
        "Expected the {name} WebAssembly runtime."
    );
    Ok(bytes)
}
