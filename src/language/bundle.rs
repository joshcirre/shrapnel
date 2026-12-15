//! The CLI and optional Cargo embedder resolve the same sibling modules.
use anyhow::{Context, Result, ensure};

pub(super) fn ident(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        && !matches!(s, "true" | "false" | "__proto__")
}

pub(super) struct Bundle {
    pub source: String,
    pub lines: Vec<(String, usize)>,
}

pub(super) fn read(path: &std::path::Path) -> Result<Bundle> {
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
            emit(path, n + 1, &format!("module {name} {{"));
            for (index, line) in text.lines().enumerate() {
                emit(&file, index + 1, line);
            }
            emit(&file, text.lines().count().max(1), "}");
        } else {
            emit(path, n + 1, line);
        }
    }
    Ok(Bundle {
        source: bundled,
        lines,
    })
}
