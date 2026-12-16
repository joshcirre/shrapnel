//! Project-wide language tests. Always run from trusted source and its seed.
//! A failing case must not prevent an agent from seeing the other failures.
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use shrapnel::{
    language::{compile_file, read_seed},
    room::App,
};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

#[derive(Serialize)]
struct Case {
    kind: &'static str,
    name: String,
    passed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    diagnostic: Option<Value>,
}
impl Case {
    fn run(kind: &'static str, name: &str, outcome: Result<()>) -> Self {
        Self {
            kind,
            name: name.into(),
            passed: outcome.is_ok(),
            diagnostic: outcome.err().as_ref().map(crate::diagnostic),
        }
    }
}

#[derive(Serialize)]
struct Suite {
    path: PathBuf,
    workspace: Option<String>,
    tests: Vec<Case>,
}

fn discover(path: &Path, files: &mut BTreeSet<PathBuf>) -> Result<()> {
    if !path.is_dir() {
        ensure!(
            path == Path::new("@embedded") || path.extension().is_some_and(|v| v == "shr"),
            "Expected a .shr file or a directory"
        );
        files.insert(path.into());
        return Ok(());
    }
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        if ty.is_symlink() {
            continue;
        }
        let file = entry.path();
        if ty.is_dir() {
            let name = entry.file_name();
            if !name.to_string_lossy().starts_with('.')
                && name != "target"
                && name != "node_modules"
            {
                discover(&file, files)?;
            }
        } else if ty.is_file() && file.extension().is_some_and(|v| v == "shr") {
            // Modules start with a type, function or component. They are
            // compiled with the workspace that imports them. A malformed
            // entry point should still surface as a failing suite.
            let text = fs::read_to_string(&file)?;
            let first = text
                .lines()
                .filter_map(|line| line.split("//").next()?.split_whitespace().next())
                .next();
            if !matches!(first, Some("struct" | "enum" | "fn" | "component")) {
                files.insert(file);
            }
        }
    }
    Ok(())
}

fn suite(path: &Path, allow: Option<&[String]>) -> Result<Suite> {
    let program = compile_file(path)?;
    let state = program.seed(&read_seed(path)?)?;
    let mut grants = program.grants();
    if let Some(subset) = allow {
        ensure!(
            subset.iter().all(|cap| grants.contains(cap)),
            "Unknown grant"
        );
        grants = subset.iter().cloned().collect();
    }
    let mut result = Suite {
        path: path.into(),
        workspace: Some(program.workspace.clone()),
        tests: vec![],
    };
    let recording = path.with_extension("test.json");
    if path.extension().is_some_and(|ext| ext == "shr") && recording.try_exists()? {
        let check = || -> Result<()> {
            let bytes = crate::transfer::read(&recording, shrapnel::recovery::MAX_INPUT)?;
            let trace: shrapnel::playback::Recording = serde_json::from_slice(&bytes)?;
            trace.verify(&program, &state, &grants)
        };
        result.tests.push(Case::run(
            "replay",
            &recording.display().to_string(),
            check(),
        ));
    }
    if program.screen.is_some() {
        let examples = program.examples.keys().cloned().collect::<Vec<_>>();
        let scenarios = program.scenarios.keys().cloned().collect::<Vec<_>>();
        let app = App::new(program, state, grants)?;
        for name in scenarios {
            result
                .tests
                .push(Case::run("scenario", &name, app.scenario(&name)));
        }
        if !examples.is_empty() {
            let player = app.into_player()?;
            for name in examples {
                result.tests.push(Case::run(
                    "example",
                    &name,
                    player.example(&name).map(|_| ()),
                ));
            }
        }
    }
    Ok(result)
}

pub fn run(
    mut paths: Vec<PathBuf>,
    app: Option<PathBuf>,
    db: Option<PathBuf>,
    allow: Option<Vec<String>>,
    as_json: bool,
) -> Result<bool> {
    ensure!(db.is_none(), "Tests always use fresh seeds. Omit --db.");
    paths.extend(app);
    if paths.is_empty() {
        if crate::project::local_app().is_none() && !Path::new("apps").try_exists()? {
            anyhow::bail!("{}", crate::project::NO_PROJECT)
        }
        paths.push(crate::project::local_app().unwrap_or_else(|| "apps".into()));
    }
    let mut files = BTreeSet::new();
    for path in paths {
        discover(&path, &mut files).with_context(|| path.display().to_string())?;
    }
    ensure!(!files.is_empty(), "No Shrapnel workspaces found.");
    let mut suites = vec![];
    let mut passed = 0;
    let mut failed = 0;
    for path in files {
        let result = suite(&path, allow.as_deref()).unwrap_or_else(|error| Suite {
            path: path.clone(),
            workspace: None,
            tests: vec![Case::run("check", "Load workspace", Err(error))],
        });
        for test in &result.tests {
            if test.passed {
                passed += 1;
            } else {
                failed += 1;
            }
        }
        suites.push(result);
    }
    if as_json {
        let report = json!({"passed":passed,"failed":failed,"files":suites.len(),"suites":suites});
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        for suite in &suites {
            let name = suite.workspace.as_deref().unwrap_or("Load failed");
            println!("{}  {}", suite.path.display(), name);
            if suite.tests.is_empty() {
                println!("  checked  program and seed");
            }
            for test in &suite.tests {
                println!(
                    "  {}  {}  {}",
                    if test.passed { "pass" } else { "FAIL" },
                    test.kind,
                    test.name
                );
                if let Some(problem) = &test.diagnostic {
                    println!("        {}", problem["error"].as_str().unwrap_or_default());
                }
            }
        }
        println!(
            "\n{passed} passed, {failed} failed, {} files checked",
            suites.len()
        );
    }
    Ok(failed == 0)
}
