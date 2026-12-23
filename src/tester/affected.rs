//! A local optimization for trusted projects. Only successful suites are
//! reusable. Never store file paths, source, recorded answers or prior test
//! output here — only opaque hashes, pass/fail status, and durations.
use super::Inputs;
use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Entry {
    pub runner: String,
    pub source: String,
    pub seed: Option<String>,
    pub own: Option<String>,
    pub recording: Option<String>,
    pub passed: bool,
    #[serde(default)]
    pub duration_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reason {
    Unchanged,
    ColdCache,
    NewWorkspace,
    PreviouslyFailed,
    RunnerChanged,
    SourceChanged,
    SeedChanged,
    OwnRowsChanged,
    RecordingChanged,
    LoadError,
}

impl Reason {
    pub fn should_run(self) -> bool {
        self != Self::Unchanged
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Unchanged => "inputs unchanged",
            Self::ColdCache => "cold cache",
            Self::NewWorkspace => "new workspace",
            Self::PreviouslyFailed => "previously failed",
            Self::RunnerChanged => "runner or grants changed",
            Self::SourceChanged => "source or imports changed",
            Self::SeedChanged => "seed changed",
            Self::OwnRowsChanged => "tenant rows changed",
            Self::RecordingChanged => "recording changed",
            Self::LoadError => "failed to load inputs",
        }
    }
}

pub(super) struct Cache {
    path: PathBuf,
    runner: String,
    previous: BTreeMap<String, Entry>,
    pub next: BTreeMap<String, Entry>,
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

fn hash_bytes(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    field(&mut h, bytes);
    finish(h)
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
        let path = dir.join(format!("affected-v2-{}.json", finish(scope)));
        if path.try_exists()? {
            ensure!(
                fs::symlink_metadata(&path)?.is_file(),
                "Expected a local cache file"
            );
        }
        let prior: Option<BTreeMap<String, Entry>> = crate::transfer::read(&path, 4 * 1024 * 1024)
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
            runner: finish(runner),
            warm: prior.is_some(),
            previous: prior.unwrap_or_default(),
            next: BTreeMap::new(),
        })
    }

    pub fn path_key(path: &Path) -> String {
        hash_bytes(path.as_os_str().as_encoded_bytes())
    }

    pub fn fingerprint(&self, inputs: &Inputs) -> Option<Entry> {
        let recording = match &inputs.recording {
            Some(Ok(bytes)) => Some(hash_bytes(bytes)),
            Some(Err(_)) => return None,
            None => None,
        };
        Some(Entry {
            runner: self.runner.clone(),
            source: hash_bytes(inputs.bundle.source().as_bytes()),
            seed: inputs.seed.as_deref().map(|s| hash_bytes(s.as_bytes())),
            own: inputs.own.as_deref().map(|s| hash_bytes(s.as_bytes())),
            recording,
            passed: false,
            duration_ms: 0,
        })
    }

    pub fn classify(&self, path_key: &str, current: Option<&Entry>) -> Reason {
        let Some(cur) = current else {
            return Reason::LoadError;
        };
        if !self.warm {
            return Reason::ColdCache;
        }
        let Some(prev) = self.previous.get(path_key) else {
            return Reason::NewWorkspace;
        };
        if !prev.passed {
            return Reason::PreviouslyFailed;
        }
        if prev.runner != cur.runner {
            return Reason::RunnerChanged;
        }
        if prev.source != cur.source {
            return Reason::SourceChanged;
        }
        if prev.seed != cur.seed {
            return Reason::SeedChanged;
        }
        if prev.own != cur.own {
            return Reason::OwnRowsChanged;
        }
        if prev.recording != cur.recording {
            return Reason::RecordingChanged;
        }
        Reason::Unchanged
    }

    pub fn previously_failed(&self, path_key: &str) -> bool {
        self.previous.get(path_key).is_some_and(|prev| !prev.passed)
    }

    pub fn keep_previous(&mut self, path_key: &str) {
        if let Some(prev) = self.previous.get(path_key) {
            self.next.insert(path_key.to_owned(), prev.clone());
        }
    }

    pub fn record(&mut self, path_key: String, mut entry: Entry, passed: bool, duration_ms: u64) {
        entry.passed = passed;
        entry.duration_ms = duration_ms;
        self.next.insert(path_key, entry);
    }

    pub fn save(self) -> Result<()> {
        if !self.warm || self.next != self.previous {
            let mut file = tempfile::NamedTempFile::new_in(self.path.parent().unwrap())?;
            serde_json::to_writer(&mut file, &self.next)?;
            file.persist(self.path)?;
        }
        Ok(())
    }
}
