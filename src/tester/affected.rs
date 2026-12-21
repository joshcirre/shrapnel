//! A local optimization for trusted projects. Only successful suites are
//! reusable. Never store source, recorded answers or prior test output here.
use super::Inputs;
use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

pub(super) struct Cache {
    path: PathBuf,
    runner: Sha256,
    previous: BTreeSet<String>,
    pub passed: BTreeSet<String>,
    pub warm: bool,
}

// Length prefixes distinguish adjacent fields, even when they contain NULs.
fn field(hash: &mut Sha256, bytes: &[u8]) {
    hash.update((bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
}

fn finish(hash: Sha256) -> String {
    URL_SAFE_NO_PAD.encode(hash.finalize())
}

impl Cache {
    pub fn open(roots: &BTreeSet<PathBuf>, allow: Option<&[String]>) -> Result<Self> {
        let mut scope = Sha256::new();
        for root in roots {
            field(&mut scope, root.as_os_str().as_encoded_bytes());
        }
        let dir = Path::new(".shrapnel");
        if !dir.try_exists()? {
            fs::create_dir(dir)?;
        }
        ensure!(
            fs::symlink_metadata(dir)?.is_dir(),
            "Expected a local .shrapnel directory"
        );
        let path = dir.join(format!("affected-v1-{}.json", finish(scope)));
        if path.try_exists()? {
            ensure!(
                fs::symlink_metadata(&path)?.is_file(),
                "Expected a local cache file"
            );
        }
        let prior = crate::transfer::read(&path, 4 * 1024 * 1024)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());

        let mut runner = Sha256::new();
        field(
            &mut runner,
            include_bytes!(concat!(env!("OUT_DIR"), "/test-runner")),
        );
        field(&mut runner, env!("SHRAPNEL_BUILD_LABEL").as_bytes());
        let grants = allow.map(|names| names.iter().collect::<BTreeSet<_>>());
        field(&mut runner, &serde_json::to_vec(&grants)?);
        Ok(Self {
            path,
            runner,
            warm: prior.is_some(),
            previous: prior.unwrap_or_default(),
            passed: BTreeSet::new(),
        })
    }

    pub fn key(&self, path: &Path, inputs: &Inputs) -> Option<String> {
        let mut hash = self.runner.clone();
        field(&mut hash, path.as_os_str().as_encoded_bytes());
        field(&mut hash, inputs.bundle.source().as_bytes());
        hash.update([
            inputs.seed.is_some() as u8,
            inputs.recording.is_some() as u8,
            inputs.own.is_some() as u8,
        ]);
        if let Some(seed) = &inputs.seed {
            field(&mut hash, seed.as_bytes());
        }
        if let Some(rows) = &inputs.own {
            field(&mut hash, rows.as_bytes());
        }
        if let Some(recording) = &inputs.recording {
            field(&mut hash, recording.as_ref().ok()?);
        }
        Some(finish(hash))
    }

    pub fn unchanged(&self, key: &str) -> bool {
        self.previous.contains(key)
    }

    pub fn save(self) -> Result<()> {
        if !self.warm || self.passed != self.previous {
            let mut file = tempfile::NamedTempFile::new_in(self.path.parent().unwrap())?;
            serde_json::to_writer(&mut file, &self.passed)?;
            file.persist(self.path)?;
        }
        Ok(())
    }
}
