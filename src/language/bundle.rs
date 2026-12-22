//! The CLI and optional Cargo embedder resolve the same sibling modules.
use anyhow::{Context, Result, ensure};

/// The lexer groups only ASCII letters, digits and underscores into words.
/// A raw module name below also needs its remaining bytes checked.
pub(super) fn identifier_token(s: &str) -> bool {
    matches!(s.as_bytes().first(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'_'))
        && !matches!(s, "true" | "false" | "__proto__")
}

pub(super) fn ident(s: &str) -> bool {
    identifier_token(s) && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

pub(super) struct Files {
    pub source: String,
    pub lines: Vec<(String, usize)>,
}

pub(super) fn read(path: &std::path::Path) -> Result<Files> {
    let source = std::fs::read_to_string(path)?;
    // The parent of a bare "app.shr" is an empty path. Resolve sibling
    // modules against the current directory in that case.
    let dir = path
        .parent()
        .context("Missing program directory")?
        .join(".")
        .canonicalize()?;
    let mut bundled = String::new();
    let mut lines = vec![];
    let mut emit = |file: &std::path::Path, n: usize, text: &str| {
        lines.push((file.display().to_string(), n));
        bundled.push_str(text);
        bundled.push('\n');
    };
    // Old checkpoint payloads contain unindented module wrappers. For an
    // indented app, preserve the import's column so it cannot escape a block.
    let layout = source
        .lines()
        .find_map(|line| line.split("//").next()?.split_whitespace().next())
        == Some("app");
    for (n, line) in source.lines().enumerate() {
        let code = line.split("//").next().unwrap().trim();
        if let Some(name) = code.strip_prefix("import ") {
            let name = name.trim();
            ensure!(ident(name), "Expected a sibling module name");
            let file = dir
                .join(format!("{name}.shr"))
                .canonicalize()
                .with_context(|| format!("Cannot load module {name}"))?;
            ensure!(
                file.parent() == Some(dir.as_path()),
                "Module must live beside the app"
            );
            let text = std::fs::read_to_string(&file)?;
            let indent = if layout {
                &line[..line.len() - line.trim_start().len()]
            } else {
                ""
            };
            emit(path, n + 1, &format!("{indent}module {name} {{"));
            for (index, line) in text.lines().enumerate() {
                emit(&file, index + 1, line);
            }
            emit(&file, text.lines().count().max(1), "}");
        } else {
            emit(path, n + 1, line);
        }
    }
    Ok(Files {
        source: bundled,
        lines,
    })
}
