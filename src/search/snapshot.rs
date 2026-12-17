//! Select regular blobs by object ID. Never check out the tree, follow a
//! symlink, execute filters, or mix files from different revisions.
use super::{Options, process};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeMap,
    io::{Seek, Write},
    path::Path,
    process::Command,
};

const MAX_FILES: usize = 4096;
const MAX_BYTES: usize = 32 * 1024 * 1024;

pub(super) struct Snapshot {
    pub revision: String,
    pub files: BTreeMap<String, String>,
}

fn object_id(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn visible(path: &str) -> bool {
    path.split('/')
        .all(|part| !part.is_empty() && !part.starts_with('.'))
}

fn portable(path: &str) -> bool {
    path.len() <= 240 && !path.contains(['\\', ':']) && !path.chars().any(char::is_control)
}

pub(super) fn normalize(paths: &mut Vec<String>) -> Result<()> {
    ensure!(paths.len() <= 64, "Choose up to 64 paths");
    for path in paths.iter_mut() {
        ensure!(
            !path.is_empty() && !path.starts_with('/') && portable(path),
            "Use a repository-relative path"
        );
        let parts = path
            .split('/')
            .filter(|part| !matches!(*part, "" | "."))
            .collect::<Vec<_>>();
        ensure!(
            parts.iter().all(|part| !part.starts_with('.')),
            "Omit hidden components and parent paths"
        );
        *path = if parts.is_empty() {
            ".".into()
        } else {
            parts.join("/")
        };
    }
    paths.sort();
    paths.dedup();
    Ok(())
}

fn git(root: &Path, home: &Path) -> Command {
    let mut cmd = process::isolated(Path::new("git"), root, home);
    cmd.env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .args([
            "--no-pager",
            "--no-replace-objects",
            "--literal-pathspecs",
            "-c",
            "core.fsmonitor=false",
        ]);
    cmd
}

impl Snapshot {
    pub fn read(options: &Options, home: &Path) -> Result<Self> {
        let root = &options.root;
        ensure!(
            options.rev == "HEAD" || object_id(&options.rev),
            "Choose HEAD or a full commit ID"
        );
        let rev = format!("{}^{{commit}}", options.rev);
        let (_, head) = process::output(
            git(root, home).args([
                "rev-parse",
                "--show-prefix",
                "--verify",
                "--end-of-options",
                &rev,
            ]),
            4096,
            "Cannot resolve the local Git revision. Check --root and --rev",
            false,
        )?;
        let mut lines = std::str::from_utf8(&head)?.lines();
        ensure!(
            lines.next() == Some(""),
            "Use the repository root for --root and relative paths for the search scope"
        );
        let revision = lines
            .next()
            .filter(|id| object_id(id))
            .context("Expected a Git commit ID")?
            .to_owned();
        ensure!(
            options.rev == "HEAD" || revision.eq_ignore_ascii_case(&options.rev),
            "Expected the selected commit"
        );
        let mut list = git(root, home);
        list.args(["ls-tree", "-rlz", "--full-tree", &revision, "--"]);
        if !options.paths.iter().any(|scope| scope == ".") {
            list.args(&options.paths);
        }
        let (_, tree) =
            process::output(&mut list, 8 * 1024 * 1024, "Cannot list the commit", false)?;
        let mut blobs = vec![];
        let mut total = 0;
        let mut input = tempfile::tempfile_in(home)?;
        for row in tree.split(|byte| *byte == 0).filter(|s| !s.is_empty()) {
            let (header, path) = std::str::from_utf8(row)?
                .split_once('\t')
                .context("Invalid Git tree")?;
            let mut fields = header.split_ascii_whitespace();
            if !matches!(fields.next(), Some("100644" | "100755"))
                || fields.next() != Some("blob")
                || !visible(path)
                || (!options.paths.is_empty()
                    && !options
                        .paths
                        .iter()
                        .any(|scope| scope == "." || Path::new(path).starts_with(scope)))
                || options.ext.as_ref().is_some_and(|ext| {
                    Path::new(path)
                        .extension()
                        .is_none_or(|actual| actual != ext.as_str())
                })
            {
                continue;
            }
            ensure!(
                portable(path),
                "A selected path is too long or contains unsupported characters. Narrow the search."
            );
            let oid = fields
                .next()
                .filter(|id| object_id(id))
                .context("Missing blob ID")?;
            let size = fields
                .next()
                .context("Missing blob length")?
                .parse::<usize>()?;
            ensure!(
                blobs.len() < MAX_FILES && size <= MAX_BYTES - total,
                "Select at most {MAX_FILES} files and 32 MiB. Narrow the search by path or --ext."
            );
            total += size;
            writeln!(input, "{oid}")?;
            blobs.push((path, oid, size));
        }
        ensure!(
            !blobs.is_empty(),
            "No regular files in this scope at {revision}"
        );
        input.rewind()?;
        let (_, data) = process::output(
            git(root, home).args(["cat-file", "--batch"]).stdin(input),
            total + blobs.len() * 96,
            "Cannot read local Git blobs",
            false,
        )?;
        let mut remaining = data.as_slice();
        let mut files = BTreeMap::new();
        for (path, oid, size) in blobs {
            remaining = remaining
                .strip_prefix(format!("{oid} blob {size}\n").as_bytes())
                .context("Git blob header mismatch")?;
            let (bytes, rest) = remaining
                .split_at_checked(size)
                .context("Truncated Git blob")?;
            remaining = rest.strip_prefix(b"\n").context("Truncated Git blob")?;
            if !bytes.contains(&0)
                && let Ok(text) = std::str::from_utf8(bytes)
            {
                files.insert(path.to_owned(), text.to_owned());
            }
        }
        ensure!(remaining.is_empty(), "Unexpected Git output");
        ensure!(!files.is_empty(), "No UTF-8 text files in this scope");
        Ok(Self { revision, files })
    }

    pub fn materialize(&self, root: &Path) -> Result<()> {
        for (path, text) in &self.files {
            let file = root.join(path);
            std::fs::create_dir_all(file.parent().unwrap())?;
            std::fs::File::create_new(&file)?.write_all(text.as_bytes())?;
        }
        Ok(())
    }
}
