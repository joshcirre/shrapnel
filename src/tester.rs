//! Project-wide language tests. Always run from trusted source and its seed.
//! A failing case must not prevent an agent from seeing the other failures.
mod affected;
use crate::reading;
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
    /// The action of the drills that takes the most steps.
    #[serde(skip_serializing_if = "Option::is_none")]
    action: Option<Value>,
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
    let program = inputs.bundle.check()?;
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
        action: None,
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
    if program.screen.is_some() || !program.scenarios.is_empty() {
        let examples = program.examples.keys().cloned().collect::<Vec<_>>();
        let scenarios = program.scenarios.keys().cloned().collect::<Vec<_>>();
        let app = App::for_drills(program, state, grants)?;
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
        result.action = app.heaviest();
        let strained = result.action.as_ref().and_then(reading::strained);
        result.notes.extend(strained);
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

#[derive(Clone, Copy, Default)]
pub struct Options {
    pub as_json: bool,
    pub affected: bool,
    pub list: bool,
    pub explain: bool,
    pub failed_only: bool,
    pub slowest: Option<usize>,
}

pub fn run(
    paths: Vec<PathBuf>,
    app: Option<PathBuf>,
    db: Option<PathBuf>,
    allow: Option<Vec<String>>,
    options: Options,
) -> Result<bool> {
    ensure!(db.is_none(), "Tests always use fresh seeds. Omit --db.");
    let roots = crate::project::roots(paths, app)?;
    let files = crate::project::workspaces(&roots)?;
    let use_cache = options.affected || options.failed_only;
    let mut cache = if use_cache {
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
    let mut reasons = vec![];
    let mut timings: Vec<(PathBuf, u64)> = vec![];
    let mut passed = 0;
    let mut failed = 0;
    for path in files {
        let inputs = Inputs::load(&path);
        let path_key = affected::Cache::path_key(&path);
        let entry = cache
            .as_ref()
            .and_then(|c| c.fingerprint(inputs.as_ref().ok()?));

        if options.failed_only
            && let Some(cache) = &mut cache
            && cache.warm
            && !cache.previously_failed(&path_key)
        {
            cache.keep_previous(&path_key);
            skipped.push(path.clone());
            reasons.push(json!({
                "path": path,
                "action": "skip",
                "reason": "passed previously",
            }));
            continue;
        }

        if let Some(cache) = &mut cache
            && options.affected
        {
            let reason = cache.classify(&path_key, entry.as_ref());
            if !reason.should_run() {
                cache.keep_previous(&path_key);
                skipped.push(path.clone());
                reasons.push(json!({
                    "path": path,
                    "action": "skip",
                    "reason": reason.label(),
                }));
                continue;
            }
            reasons.push(json!({
                "path": path,
                "action": "run",
                "reason": reason.label(),
            }));
        } else {
            reasons.push(json!({
                "path": path,
                "action": "run",
                "reason": if options.failed_only { "previously failed" } else { "selected" },
            }));
        }

        if options.list {
            continue;
        }

        let started = std::time::Instant::now();
        let result = inputs
            .and_then(|inputs| suite(&path, allow.as_deref(), inputs))
            .unwrap_or_else(|error| Suite {
                path: path.clone(),
                workspace: None,
                uses_layout: false,
                tests: vec![Case::run("check", "Load workspace", Err(error))],
                notes: vec![],
                action: None,
            });
        let duration_ms = started.elapsed().as_millis() as u64;
        timings.push((path.clone(), duration_ms));

        let suite_passed = result.tests.iter().all(|test| test.passed);
        if let (Some(cache), Some(entry)) = (&mut cache, entry) {
            cache.record(path_key, entry, suite_passed, duration_ms);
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
        if !options.list
            && let Err(error) = cache.save()
        {
            eprintln!("Could not save the affected test cache ({error:#}).");
            status = "unsaved";
        }
    }

    timings.sort_by_key(|(_, ms)| std::cmp::Reverse(*ms));

    if options.list {
        if options.as_json {
            let mut report = json!({
                "list": true,
                "planned": reasons,
                "skipped": skipped,
            });
            if use_cache {
                report["cache"] = json!(status);
            }
            crate::terminal::Output::Json.print(&report)?;
        } else {
            for item in &reasons {
                let action = item["action"]
                    .as_str()
                    .unwrap_or("run")
                    .to_ascii_uppercase();
                let path = item["path"].as_str().unwrap_or_default();
                let reason = item["reason"].as_str().unwrap_or_default();
                if options.explain {
                    println!("{action:<5} {path}  ({reason})");
                } else {
                    println!("{action:<5} {path}");
                }
            }
        }
        return Ok(true);
    }

    if options.as_json {
        let mut report =
            json!({"passed":passed,"failed":failed,"files":suites.len(),"suites":suites});
        if options.affected {
            let mut aff = json!({"cache":status, "skipped":skipped});
            if options.explain {
                aff["reasons"] = json!(reasons);
            }
            report["affected"] = aff;
        } else if options.explain {
            report["reasons"] = json!(reasons);
        }
        if let Some(limit) = options.slowest {
            let top: Vec<_> = timings
                .iter()
                .take(limit)
                .map(|(path, ms)| json!({"path": path, "duration_ms": ms}))
                .collect();
            report["slowest"] = json!(top);
        }
        crate::terminal::Output::Json.print(&report)?;
    } else {
        if options.explain {
            for item in &reasons {
                let action = item["action"]
                    .as_str()
                    .unwrap_or("run")
                    .to_ascii_uppercase();
                let path = item["path"].as_str().unwrap_or_default();
                let reason = item["reason"].as_str().unwrap_or_default();
                println!("{action:<5} {path}  ({reason})");
            }
            if !reasons.is_empty() && !suites.is_empty() {
                println!();
            }
        }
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
                let Some(problem) = &test.diagnostic else {
                    continue;
                };
                let all = problem["errors"].as_array();
                for problem in all.map_or(std::slice::from_ref(problem), Vec::as_slice) {
                    println!("        {}", problem["error"].as_str().unwrap_or_default());
                }
            }
            if let Some(most) = suite.action.as_ref().and_then(reading::exertion) {
                println!("  most  {most}");
            }
        }
        if let Some(limit) = options.slowest
            && !timings.is_empty()
        {
            println!("\nSlowest suites:");
            for (path, ms) in timings.iter().take(limit) {
                println!("  {:>5} ms  {}", ms, path.display());
            }
        }
        if options.affected {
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
