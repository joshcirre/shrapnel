pub mod address;
pub mod language;
pub mod play;
#[cfg(any(feature = "native", feature = "playback"))]
pub mod playback;
#[cfg(any(feature = "native", feature = "playback"))]
pub mod recovery;
#[cfg(feature = "sessions")]
pub mod room;
pub mod runtime;
#[cfg(feature = "native")]
pub mod store;
#[cfg(target_arch = "wasm32")]
mod wasm;

use sha2::{Digest, Sha256};
use std::io::{self, Write};

struct Hash(Sha256);

impl io::Write for Hash {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.update(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Portable runs and journal events share the SHA-256 of their exact JSON
/// encoding. Keep leading zeroes and lowercase hex on every host.
fn digest(value: &impl serde::Serialize) -> anyhow::Result<String> {
    // Rows can be many megabytes, so this never has all of their text at once.
    let mut hash = Hash(Sha256::new());
    let mut text = io::BufWriter::new(&mut hash);
    serde_json::to_writer(&mut text, value)?;
    text.flush()?;
    drop(text);
    Ok(hex(hash.0))
}

#[cfg(any(feature = "native", feature = "playback"))]
fn sha256(data: &[u8]) -> String {
    hex(Sha256::new_with_prefix(data))
}

fn hex(hash: Sha256) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let bytes = hash.finalize();
    let mut hex = String::with_capacity(64);
    for byte in bytes {
        hex.push(HEX[usize::from(byte >> 4)] as char);
        hex.push(HEX[usize::from(byte & 15)] as char);
    }
    hex
}

#[test]
fn journal_digest_preserves_utf8_order_and_leading_zeroes() {
    #[derive(serde::Serialize)]
    struct Step {
        step: u8,
        args: (&'static str, u8),
    }
    let event = Step {
        step: 1,
        args: ("Café", 42),
    };
    // SHA-256 of the compact UTF-8 bytes, in declaration order.
    assert_eq!(
        digest(&event).unwrap(),
        "0d0c6c508134331689ba1f90b9d867f5b559bece956a89b8fd50c400fc3420dc"
    );
}
