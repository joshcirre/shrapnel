//! The digest is over the original bytes. Block order and parity are transport
//! details. Only a digest kept separately can establish which bytes to trust.
use super::compatibility::{FORMAT, LEGACY, Requirements};
use crate::{language::Program, sha256 as hash};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};

const BLOCK: usize = 512;
const MAX_PAYLOAD: usize = 2 * 1024 * 1024;
pub const MAX_INPUT: usize = 4 * 1024 * 1024;

/// The parity shard recovers exactly one lost data shard. Distinguish this
/// failure from a malformed envelope or an unrelated replay error.
#[derive(Debug)]
pub struct MultipleShardLoss;

impl std::fmt::Display for MultipleShardLoss {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("More than one block is missing or damaged")
    }
}

impl std::error::Error for MultipleShardLoss {}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Block {
    index: usize,
    data: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Checkpoint {
    pub(super) format: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    runtime: Option<Requirements>,
    length: usize,
    pub digest: String,
    hashes: Vec<String>,
    blocks: Vec<Block>,
    parity: String,
}

fn xor(parity: &mut [u8], bytes: &[u8]) {
    for (dest, src) in parity.iter_mut().zip(bytes) {
        *dest ^= src;
    }
}

impl Checkpoint {
    #[cfg(any(feature = "native", feature = "host"))]
    pub(super) fn encode(bytes: &[u8], program: &Program) -> Result<Self> {
        ensure!(
            (1..=MAX_PAYLOAD).contains(&bytes.len()),
            "A checkpoint can hold up to 2 MiB"
        );
        let mut parity = [0; BLOCK];
        let mut hashes = Vec::new();
        let mut blocks = Vec::new();
        for (index, data) in bytes.chunks(BLOCK).enumerate() {
            hashes.push(hash(data));
            xor(&mut parity, data);
            blocks.push(Block {
                index,
                data: STANDARD.encode(data),
            });
        }
        Ok(Self {
            format: FORMAT.into(),
            runtime: Some(Requirements::new(
                program,
                Some(env!("CARGO_PKG_VERSION").into()),
            )),
            length: bytes.len(),
            digest: hash(bytes),
            hashes,
            blocks,
            parity: STANDARD.encode(parity),
        })
    }

    pub fn count(&self) -> usize {
        self.hashes.len()
    }

    pub(super) fn requirements(&self, program: &Program) -> Result<Requirements> {
        // Compute the requirements again from the verified program. A header
        // is a compatibility hint, never a grant or proof of provenance.
        let writer = self.runtime.as_ref().and_then(|r| r.writer.clone());
        let actual = Requirements::new(program, writer);
        ensure!(
            self.runtime.as_ref().is_none_or(|saved| saved == &actual),
            "Checkpoint requirements do not match its program"
        );
        Ok(actual)
    }

    /// Drop one actual data block and reverse the remaining transport order.
    /// Both public demos start from the identical, intact capture.
    #[cfg(feature = "native")]
    pub fn without_block(mut self, index: usize) -> Result<Self> {
        ensure!(
            index < self.count() && self.blocks.len() == self.count(),
            "Choose a valid block in a complete checkpoint"
        );
        self.blocks.retain(|block| block.index != index);
        self.blocks.reverse();
        let (_, repaired) = self.decode(None)?;
        ensure!(
            repaired == Some(index),
            "Expected to reconstruct the omitted block"
        );
        Ok(self)
    }

    pub(super) fn decode(&self, expected: Option<&str>) -> Result<(Vec<u8>, Option<usize>)> {
        ensure!(
            expected.is_none_or(|s| s == self.digest),
            "Unexpected checkpoint digest"
        );
        match (self.format.as_str(), &self.runtime) {
            (LEGACY, None) => (),
            (FORMAT, Some(runtime)) => runtime.check()?,
            (LEGACY | FORMAT, _) => anyhow::bail!("Invalid checkpoint runtime header"),
            _ => anyhow::bail!(
                "Unsupported checkpoint format. Use a compatible Shrapnel release. This build reads {LEGACY} and {FORMAT}."
            ),
        }
        let count = self.count();
        ensure!(
            (1..=MAX_PAYLOAD).contains(&self.length)
                && count == self.length.div_ceil(BLOCK)
                && self.blocks.len() <= count,
            "Invalid checkpoint size"
        );
        let mut parity = STANDARD.decode(&self.parity).context("Invalid parity")?;
        ensure!(parity.len() == BLOCK, "Invalid parity length");
        let mut slots = vec![None; count];
        for block in &self.blocks {
            let slot = slots
                .get_mut(block.index)
                .context("Unexpected block index")?;
            ensure!(
                slot.replace(&block.data).is_none(),
                "Duplicate block {}",
                block.index
            );
        }
        let mut bytes = vec![0; self.length];
        let mut loss = None;
        for (i, (slot, part)) in slots.iter().zip(bytes.chunks_mut(BLOCK)).enumerate() {
            if let Some(data) = slot.and_then(|s| STANDARD.decode(s).ok())
                && data.len() == part.len()
                && hash(&data) == self.hashes[i]
            {
                xor(&mut parity, &data);
                part.copy_from_slice(&data);
            } else {
                ensure!(loss.replace(i).is_none(), MultipleShardLoss);
            }
        }
        if let Some(i) = loss {
            let part = &mut bytes[i * BLOCK..self.length.min((i + 1) * BLOCK)];
            ensure!(
                parity[part.len()..].iter().all(|&b| b == 0),
                "Damaged parity padding"
            );
            part.copy_from_slice(&parity[..part.len()]);
            ensure!(hash(part) == self.hashes[i], "Cannot recover block {i}");
        } else {
            ensure!(parity.iter().all(|&b| b == 0), "Damaged checkpoint parity");
        }
        ensure!(hash(&bytes) == self.digest, "Checkpoint digest mismatch");
        Ok((bytes, loss))
    }
}
