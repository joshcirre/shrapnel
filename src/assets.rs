//! An explicit override wins, then the CLI's embedded copy, then a development build.
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::{borrow::Cow, collections::BTreeSet, fs, path::Path};
use wasmparser::{ExternalKind, Parser, Payload};

pub fn bundled() -> bool {
    !include_bytes!(concat!(env!("OUT_DIR"), "/player.wasm")).is_empty()
        && !include_bytes!(concat!(env!("OUT_DIR"), "/sessions.wasm")).is_empty()
        && !include_bytes!(concat!(env!("OUT_DIR"), "/playback.wasm")).is_empty()
}

pub(crate) fn digest(text: &str) -> String {
    format!(
        "'sha256-{}'",
        STANDARD.encode(Sha256::digest(text.as_bytes()))
    )
}

pub fn player(path: Option<&Path>) -> Result<Cow<'static, [u8]>> {
    load(
        path,
        include_bytes!(concat!(env!("OUT_DIR"), "/player.wasm")),
        "target/wasm32-unknown-unknown/web/shrapnel.wasm",
        "player",
    )
}

pub fn sessions(path: Option<&Path>) -> Result<Cow<'static, [u8]>> {
    load(
        path,
        include_bytes!(concat!(env!("OUT_DIR"), "/sessions.wasm")),
        "target/room-runtime/wasm32-unknown-unknown/web/shrapnel.wasm",
        "sessions",
    )
}

pub fn playback(path: Option<&Path>) -> Result<Cow<'static, [u8]>> {
    load(
        path,
        include_bytes!(concat!(env!("OUT_DIR"), "/playback.wasm")),
        "target/site-runtime/wasm32-unknown-unknown/web/shrapnel.wasm",
        "playback",
    )
}

fn load(
    path: Option<&Path>,
    embedded: &'static [u8],
    default: &str,
    name: &str,
) -> Result<Cow<'static, [u8]>> {
    let bytes = if path.is_none() && !embedded.is_empty() {
        Cow::Borrowed(embedded)
    } else {
        let file = path.map(Path::to_owned).unwrap_or_else(|| {
            let root = std::env::var_os("SHRAPNEL_DEV_WEB_ROOT").unwrap_or_default();
            Path::new(&root).join(default)
        });
        Cow::Owned(fs::read(&file).with_context(|| {
            format!(
                "Missing {name} runtime at {}. Use ./frag dist or supply --wasm.",
                file.display()
            )
        })?)
    };
    inspect(&bytes, name).with_context(|| format!("Expected the {name} WebAssembly runtime."))?;
    Ok(bytes)
}

// Check the actual export table. A marker found in an unrelated data segment
// does not identify a runtime, and a browser runtime must never request a host import.
fn inspect(bytes: &[u8], name: &str) -> Result<()> {
    let mut functions = BTreeSet::new();
    let mut memory = false;
    for payload in Parser::new(0).parse_all(bytes) {
        match payload? {
            Payload::ImportSection(imports) => ensure!(imports.count() == 0, "Unexpected import"),
            Payload::ExportSection(exports) => {
                for item in exports {
                    let export = item?;
                    if export.kind == ExternalKind::Func {
                        functions.insert(export.name);
                    } else if export.kind == ExternalKind::Memory && export.name == "memory" {
                        memory = true;
                    }
                }
            }
            _ => {}
        }
    }
    ensure!(
        memory
            && ["input", "invoke", "output"]
                .iter()
                .all(|f| functions.contains(f))
            && functions.contains("shrapnel_room_v1") == (name == "sessions")
            && functions.contains("shrapnel_playback_v1") == (name == "playback"),
        "Wrong runtime interface"
    );
    Ok(())
}
