//! Project-wide language tests. Always run from trusted source and its seed.
//! A failing case must not prevent an agent from seeing the other failures.
mod affected;
use anyhow::{Result, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use shrapnel::{
    language::{Bundle, optional_seed, read_drill_seed},
    room::App,
};
use std::path::{Path, PathBuf};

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
    #[serde(skip)]
    uses_layout: bool,
    tests: Vec<Case>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    notes: Vec<String>,
}

struct Inputs {
    bundle: Bundle,
    seed: Option<String>,
    /// A customer's own starting rows. Drills use the base app's.
    own: Option<String>,
    recording: Option<Result<Vec<u8>>>,
}

impl Inputs {
    fn load(path: &Path) -> Result<Self> {
        let bundle = Bundle::read(path)?;
        let (seed, own) = match read_drill_seed(path)? {
            Some(base) => (Some(base), optional_seed(path)?),
            None => (optional_seed(path)?, None),
        };
        let recording = path.with_extension("test.json");
        let has_recording =
            path.extension().is_some_and(|ext| ext == "shr") && recording.try_exists()?;
        Ok(Self {
            bundle,
            seed,
            own,
            recording: has_recording
                .then(|| crate::transfer::read(&recording, shrapnel::recovery::MAX_INPUT)),
        })
    }
}

fn suite(path: &Path, allow: Option<&[String]>, inputs: Inputs) -> Result<Suite> {
    let program = inputs.bundle.compile()?;
    let mut state = program.seed(inputs.seed.as_deref().unwrap_or("{}"))?;
    state.limited = true;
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
        uses_layout: program.uses_layout,
        tests: vec![],
        notes: program.notes(),
    };
    if let Some(recording) = inputs.recording {
        let check = || -> Result<()> {
            let bytes = recording?;
            let trace: shrapnel::playback::Recording = serde_json::from_slice(&bytes)?;
            trace.verify(&program, &state, &grants)
        };
        result.tests.push(Case::run(
            "replay",
            &path.with_extension("test.json").display().to_string(),
            check(),
        ));
    }
    if program.screen.is_some() {
        let examples = program.examples.keys().cloned().collect::<Vec<_>>();
        let scenarios = program.scenarios.keys().cloned().collect::<Vec<_>>();
        let app = App::new(program, state, grants)?;
        let empty = app.opens_empty();
        let empty = empty.unwrap_or_else(|error| Some(format!("{error:#}")));
        result.notes.extend(empty);
        for name in scenarios {
            let outcome = app.test(&name);
            let outcome = match &inputs.bundle.tenant {
                Some(tenant) => tenant.explain(&name, outcome),
                None => outcome,
            };
            result.tests.push(Case::run("scenario", &name, outcome));
        }
        if let Some(rows) = &inputs.own {
            result.tests.push(Case::run(
                "rows",
                &path.with_extension("seed.json").display().to_string(),
                app.fits(rows),
            ));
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
    paths: Vec<PathBuf>,
    app: Option<PathBuf>,
    db: Option<PathBuf>,
    allow: Option<Vec<String>>,
    as_json: bool,
    affected: bool,
) -> Result<bool> {
    ensure!(db.is_none(), "Tests always use fresh seeds. Omit --db.");
    let roots = crate::project::roots(paths, app)?;
    let files = crate::project::workspaces(&roots)?;
    let mut cache = if affected {
        affected::Cache::open(&roots, allow.as_deref())
            .map_err(|error| {
                eprintln!("Running all suites. Test cache unavailable ({error:#}).");
            })
            .ok()
    } else {
        None
    };
    let mut skipped = vec![];
    let mut suites = vec![];
    let mut passed = 0;
    let mut failed = 0;
    for path in files {
        let inputs = Inputs::load(&path);
        let key = cache
            .as_ref()
            .and_then(|c| c.key(&path, inputs.as_ref().ok()?));
        if let (Some(cache), Some(key)) = (&mut cache, &key)
            && cache.unchanged(key)
        {
            cache.passed.insert(key.clone());
            skipped.push(path);
            continue;
        }
        let result = inputs
            .and_then(|inputs| suite(&path, allow.as_deref(), inputs))
            .unwrap_or_else(|error| Suite {
                path: path.clone(),
                workspace: None,
                uses_layout: false,
                tests: vec![Case::run("check", "Load workspace", Err(error))],
                notes: vec![],
            });
        if let (Some(cache), Some(key)) = (&mut cache, key)
            && result.tests.iter().all(|test| test.passed)
        {
            cache.passed.insert(key);
        }
        for test in &result.tests {
            if test.passed {
                passed += 1;
            } else {
                failed += 1;
            }
        }
        suites.push(result);
    }
    let mut status = "unavailable";
    if let Some(cache) = cache {
        status = if cache.warm { "warm" } else { "cold" };
        if let Err(error) = cache.save() {
            eprintln!("Could not save the affected test cache ({error:#}).");
            status = "unsaved";
        }
    }
    if as_json {
        let mut report =
            json!({"passed":passed,"failed":failed,"files":suites.len(),"suites":suites});
        if affected {
            report["affected"] = json!({"cache":status, "skipped":skipped});
        }
        crate::terminal::Output::Json.print(&report)?;
    } else {
        for suite in &suites {
            let name = suite.workspace.as_deref().unwrap_or("Load failed");
            println!("{}  {}", suite.path.display(), name);
            if suite.tests.is_empty() {
                println!("  checked  program and seed");
            }
            for note in &suite.notes {
                println!("  note  {note}");
            }
            for test in &suite.tests {
                println!(
                    "  {}  {}  {}",
                    if test.passed { "pass" } else { "FAIL" },
                    if suite.uses_layout {
                        crate::terminal::spelling(test.kind)
                    } else {
                        test.kind
                    },
                    test.name
                );
                if let Some(problem) = &test.diagnostic {
                    println!("        {}", problem["error"].as_str().unwrap_or_default());
                }
            }
        }
        if affected {
            println!(
                "{} unchanged workspaces skipped (cache {status})",
                skipped.len()
            );
        }
        println!(
            "\n{}{passed} passed, {failed} failed, {} files checked",
            crate::terminal::mark(if failed == 0 { "💥" } else { "💣" }),
            suites.len()
        );
    }
    Ok(failed == 0)
}
