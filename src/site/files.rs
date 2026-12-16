//! Input paths come from literal public file declarations. No directory
//! walks on the source side, no databases, environment variables or globs.
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub(super) struct Root(PathBuf);

impl Root {
    pub fn new(app: &Path) -> Result<Self> {
        Ok(Self(
            app.parent()
                .context("Expected a site source")?
                .join(".")
                .canonicalize()?,
        ))
    }

    pub fn path(&self, name: &str) -> Result<PathBuf> {
        let file = self.0.join(name);
        let real = file
            .canonicalize()
            .with_context(|| format!("Missing site file {name}"))?;
        ensure!(
            real == file && real.is_file(),
            "Public file must stay within the site directory without symlinks: {name}"
        );
        ensure!(
            real.metadata()?.len() <= 4 * 1024 * 1024,
            "Public file {name} exceeds 4 MiB"
        );
        Ok(file)
    }

    pub fn text(&self, name: &str) -> Result<String> {
        let source = fs::read_to_string(self.path(name)?)?;
        // Embedded text passes through the HTML parser, which normalizes newlines.
        Ok(source.replace("\r\n", "\n").replace('\r', "\n"))
    }
}

#[derive(Default)]
pub(super) struct Output(pub BTreeMap<String, Vec<u8>>);

pub(super) const GENERATOR: &str = r#"<meta name="generator" content="Shrapnel site">"#;

impl Output {
    pub fn add(&mut self, name: &str, data: impl Into<Vec<u8>>) -> Result<()> {
        ensure!(
            name.split('/')
                .all(|part| !part.starts_with('.') && !part.is_empty())
                && name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"/._-".contains(&c)),
            "Invalid site output {name}"
        );
        // A site compiled on Linux must also unpack on case-insensitive disks.
        let folded = name.to_ascii_lowercase();
        let prefix = format!("{folded}/");
        ensure!(
            !self.0.keys().any(|file| {
                let other = file.to_ascii_lowercase();
                other == folded
                    || other.starts_with(&prefix)
                    || folded.starts_with(&format!("{other}/"))
            }),
            "Conflicting public file {name}"
        );
        self.0.insert(name.into(), data.into());
        Ok(())
    }

    fn check_existing(&self, dir: &Path, base: &str) -> Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = format!("{base}{}", entry.file_name().to_string_lossy());
            if entry.file_type()?.is_dir() {
                let prefix = format!("{name}/");
                ensure!(
                    self.0.keys().any(|f| f.starts_with(&prefix)),
                    "Unrelated directory {name}. Choose a fresh --out"
                );
                self.check_existing(&entry.path(), &prefix)?;
            } else {
                ensure!(
                    entry.file_type()?.is_file() && self.0.contains_key(&name),
                    "Unrelated file or symlink {name}. Choose a fresh --out"
                );
            }
        }
        Ok(())
    }

    // All compiler and packaging checks finish before replacing a file.
    // Refuse unrelated directories and stale files in an upload directory.
    pub fn publish(&self, dir: &Path) -> Result<()> {
        fs::create_dir_all(dir)?;
        ensure!(
            dir.symlink_metadata()?.is_dir(),
            "Use a directory, not a symlink, as --out"
        );
        if fs::read_dir(dir)?.next().is_some() {
            self.check_existing(dir, "")?;
            ensure!(
                fs::read_to_string(dir.join("index.html"))?.contains(GENERATOR),
                "Choose a fresh --out directory for the site"
            );
        }
        for (name, bytes) in &self.0 {
            let file = dir.join(name);
            fs::create_dir_all(file.parent().context("Missing output directory")?)?;
            // Renaming a fresh file also avoids following a pre-existing hard link.
            let tmp = file.with_extension(format!("shrapnel-{}.tmp", std::process::id()));
            let mut handle = fs::File::create_new(&tmp)?;
            use std::io::Write;
            handle.write_all(bytes)?;
            drop(handle);
            fs::rename(tmp, file)?;
        }
        Ok(())
    }
}
