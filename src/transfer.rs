//! Native I/O for portable workflow recovery. Files are explicit data, never
//! scripts to execute, and every output must be a new file or directory.
use anyhow::{Context, Result, ensure};
use clap::Args;
use serde_json::{Value, json};
use shrapnel::{
    language::Program,
    recovery::{Checkpoint, MAX_CANDIDATE, MAX_INPUT},
    store::Store,
};
use std::{
    collections::BTreeSet,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[derive(Args)]
pub struct Recover {
    /// Print the full verified report as JSON
    #[arg(long)]
    json: bool,
    #[arg(required_unless_present = "demo", conflicts_with = "demo")]
    file: Option<PathBuf>,
    /// Rebuild Junior's included example with one missing shard
    #[arg(long)]
    demo: bool,
    /// Independently supplied SHA-256 of the saved run
    #[arg(long)]
    expect_digest: Option<String>,
    /// Keep this many model replies and bound reads. Zero returns to the first request.
    #[arg(long)]
    through: Option<usize>,
    /// Include the recorded inputs and a dry run of the pending approval
    #[arg(long, conflicts_with = "out")]
    preview: bool,
    /// Create a new, private SQLite workspace with run 1 waiting
    #[arg(long)]
    out: Option<PathBuf>,
    /// Project the pending review in memory with this program and the original.
    /// Reads the file as one program: no imports, seed or output.
    #[arg(
        long,
        requires_all = ["file", "expect_digest"],
        conflicts_with_all = ["demo", "through", "preview", "out"]
    )]
    compare: Option<PathBuf>,
}

impl Recover {
    pub fn summary(&self) -> bool {
        !self.json && !self.preview && self.out.is_none() && self.compare.is_none()
    }
}

fn sqlite(path: &Path) -> Result<()> {
    ensure!(
        path.extension().is_some_and(|ext| ext == "sqlite"),
        "Choose a new .sqlite file"
    );
    Ok(())
}

fn fresh(path: &Path) -> Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
        .open(path)
        .with_context(|| format!("Use a new file for {}", path.display()))
}

/// Write a new private file.
pub(super) fn create(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = fresh(path)?;
    file.write_all(bytes)?;
    Ok(file.sync_all()?)
}

pub(super) fn read(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let metadata = path
        .metadata()
        .with_context(|| path.display().to_string())?;
    ensure!(
        metadata.is_file() && metadata.len() <= limit as u64,
        "Expected a regular file up to {limit} bytes"
    );
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    fs::File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= limit, "File too large");
    Ok(bytes)
}

pub fn recover(options: Recover) -> Result<Value> {
    let checkpoint: Checkpoint = if let Some(file) = &options.file {
        serde_json::from_slice(&read(file, MAX_INPUT)?)?
    } else {
        crate::flak::crash()?
    };
    if let Some(candidate) = &options.compare {
        let digest = options
            .expect_digest
            .as_deref()
            .context("Pass --expect-digest")?;
        let source = String::from_utf8(read(candidate, MAX_CANDIDATE)?)
            .context("Expected a UTF-8 candidate program")?;
        return checkpoint.compare(digest, &source);
    }
    let recovered = checkpoint.recover(options.expect_digest.as_deref(), options.through)?;
    if let Some(out) = options.out {
        sqlite(&out)?;
        return Store::import_run(&out, recovered);
    }
    if options.preview {
        recovered.preview()
    } else {
        Ok(recovered.report)
    }
}

pub fn save(store: &Store, id: i64, through: Option<usize>, out: &Path) -> Result<Value> {
    let checkpoint = store.save_run(id, through)?;
    write_checkpoint(&checkpoint, out)
}

pub fn write_checkpoint(checkpoint: &Checkpoint, out: &Path) -> Result<Value> {
    let bytes = serde_json::to_vec(checkpoint)?;
    ensure!(bytes.len() <= MAX_INPUT, "Checkpoint too large");
    // A watcher may copy each new .shrun to another machine. Only publish
    // the final name after all bytes are durable, without replacing a backup.
    let dir = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(&bytes)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(out)
        .with_context(|| format!("Use a new file for {}", out.display()))?;
    #[cfg(unix)]
    fs::File::open(dir)?.sync_all()?;
    Ok(
        json!({"out":out,"digest":checkpoint.digest,"bytes":bytes.len(),"blocks":checkpoint.count()}),
    )
}

// Validate relative, portable paths in their entirety before writing. In
// particular reject aliases on case-insensitive filesystems and file/dir clashes.
fn validate<'a>(names: impl Iterator<Item = &'a str>) -> Result<()> {
    let mut paths = BTreeSet::new();
    for name in names {
        ensure!(
            !name.is_empty()
                && name.len() <= 240
                && name.split('/').all(|part| {
                    let base = part.split('.').next().unwrap().to_ascii_uppercase();
                    !part.is_empty()
                        && !part.starts_with('.')
                        && !part.ends_with('.')
                        && part
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                        && !matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
                        && !(base.len() == 4
                            && (base.starts_with("COM") || base.starts_with("LPT"))
                            && base.as_bytes()[3].is_ascii_digit())
                }),
            "Use a relative file path with no hidden components: {name:?}"
        );
        ensure!(
            paths.insert(name.to_ascii_lowercase()),
            "Duplicate file {name}"
        );
    }
    ensure!((1..=256).contains(&paths.len()), "Select 1–256 files");
    for path in &paths {
        for (i, _) in path.match_indices('/') {
            ensure!(
                !paths.contains(&path[..i]),
                "A file cannot also be a directory"
            );
        }
    }
    Ok(())
}

pub fn capture(
    program: Program,
    seed: &str,
    root: &Path,
    out: &Path,
    files: Vec<String>,
) -> Result<Value> {
    sqlite(out)?;
    validate(files.iter().map(String::as_str))?;
    let root = root.canonicalize()?;
    let mut rows = Vec::new();
    let mut remaining = 1024 * 1024;
    for (i, path) in files.iter().enumerate() {
        let file = root.join(path);
        ensure!(
            file.canonicalize()? == file,
            "A captured file cannot be a symlink: {path}"
        );
        let content = String::from_utf8(read(&file, remaining)?)?;
        ensure!(!content.contains('\0'), "Expected UTF-8 text in {path}");
        remaining -= content.len();
        rows.push(json!({"id":i+1,"path":path,"content":content}));
    }
    let mut data: serde_json::Map<String, Value> = serde_json::from_str(seed)?;
    ensure!(
        data.get("files")
            .is_none_or(|v| v.as_array().is_some_and(Vec::is_empty)),
        "The files table must start empty"
    );
    data.insert("files".into(), Value::Array(rows));
    let seed = program.seed(&serde_json::to_string(&data)?)?;
    let grants = program.grants();
    Store::create(out, program, seed, grants)?;
    Ok(json!({"out":out,"files":files,"checkpoint":1}))
}

pub fn export(store: &Store, branch: &str, at: Option<i64>, out: &Path) -> Result<Value> {
    let (checkpoint, state) = store.snapshot(branch, at)?;
    let mut files = Vec::new();
    for (_, record) in state.get("files").context("Expected a files table")? {
        let text = |key: &str| {
            record
                .fields
                .get(key)
                .and_then(Value::as_str)
                .with_context(|| format!("Expected files.{key} to be Text"))
        };
        files.push((text("path")?, text("content")?));
    }
    let names: Vec<_> = files.iter().map(|(name, _)| *name).collect();
    validate(names.iter().copied())?;
    let mut dir = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        dir.mode(0o700);
    }
    dir.create(out).context("Export into a new directory")?;
    for (name, content) in files {
        let path = out.join(name);
        fs::create_dir_all(path.parent().context("Missing output directory")?)?;
        fresh(&path)?.write_all(content.as_bytes())?;
    }
    Ok(json!({"out":out, "branch":branch, "checkpoint":checkpoint, "files":names}))
}
