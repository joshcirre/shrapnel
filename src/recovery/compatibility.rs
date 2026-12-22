//! The transport format and interpreter contract can change independently.
//! Keep the canonical payload (and its SHA-256) independent of the writer.
use crate::language::Program;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const LEGACY: &str = "shrapnel.checkpoint/1";
pub const FORMAT: &str = "shrapnel.checkpoint/2";
pub const ABI: u32 = 1;
const READ: &str = "bound-read/v1";
const MODEL: &str = "model/v1";
const WORKFLOW: &str = "workflow/v1";
const LAYOUT: &str = "layout/v1";
const CLOCK: &str = "clock/v1";
pub const FEATURES: &[&str] = &[WORKFLOW, MODEL, READ, LAYOUT, CLOCK];

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Requirements {
    pub writer: Option<String>,
    abi: u32,
    requires: Vec<String>,
    bindings: Vec<String>,
}

impl Requirements {
    pub(super) fn new(program: &Program, writer: Option<String>) -> Self {
        let mut requires = vec![WORKFLOW.to_owned()];
        if !program.model_prompts.is_empty() {
            requires.push(MODEL.to_owned());
        }
        if !program.read_bindings.is_empty() {
            requires.push(READ.to_owned());
        }
        if program.uses_layout {
            requires.push(LAYOUT.to_owned());
        }
        if program.uses_clock {
            requires.push(CLOCK.to_owned());
        }
        let bindings: BTreeSet<_> = program.read_bindings.values().cloned().collect();
        Self {
            writer,
            abi: ABI,
            requires,
            bindings: bindings.into_iter().collect(),
        }
    }

    pub(super) fn check(&self) -> Result<()> {
        let writer = self.writer.as_deref().unwrap_or("");
        ensure!(
            writer.len() <= 80
                && writer.as_bytes().first().is_some_and(u8::is_ascii_digit)
                && writer
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".+-".contains(&b)),
            "Invalid checkpoint writer version"
        );
        ensure!(
            self.abi == ABI,
            "Checkpoint requires interpreter ABI {}, this Shrapnel supports ABI {ABI}. The file reports writer {writer}. Choose a compatible release from a trusted source.",
            self.abi
        );
        for feature in &self.requires {
            ensure!(
                feature.len() <= 96
                    && feature
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._/-".contains(&b)),
                "Invalid checkpoint feature name"
            );
            ensure!(
                FEATURES.contains(&feature.as_str()),
                "Missing checkpoint feature {feature}. The file reports writer {writer}. Choose a compatible Shrapnel release from a trusted source."
            );
        }
        Ok(())
    }
}
