//! Compile a public, progressively enhanced screen. The browser declaration
//! lists public files. Explicit --project arguments add standalone players.
mod bindings;
mod bridge;
mod document;
mod files;
mod interactive;
mod practice;
mod projects;
mod recovery;

use anyhow::{Context, Result, ensure};
use clap::Args;
use files::{Output, Root};
use serde_json::{Value, json};
use shrapnel::{
    language::{Program, browser::Browser, compile_file, read_seed},
    runtime::Projection,
};
use std::path::{Path, PathBuf};

#[derive(Args)]
pub struct Options {
    /// Public static output directory. Keep private files out of this directory.
    #[arg(long, default_value = "target/browser-site")]
    out: PathBuf,
    /// Explicit public recording for a recovery screen. Only use synthetic data.
    #[arg(long)]
    checkpoint: Option<PathBuf>,
    /// Reviewed original, test and expected JavaScript files for the two-file repair example
    #[arg(long, requires = "checkpoint")]
    checks: Option<PathBuf>,
    /// Keep a second interactive screen at /lab/ and use it for the offline file
    #[arg(long, requires = "checkpoint")]
    lab: Option<PathBuf>,
    /// Override the built-in WebAssembly compiler and playback runtime
    #[arg(long)]
    wasm: Option<PathBuf>,
    /// Publish a playable screen and its public seed. Repeat a route to group screens.
    #[arg(long = "project", value_name = "/path/=app.shr")]
    projects: Vec<String>,
    /// Override the WebAssembly interpreter for playable projects
    #[arg(long, requires = "projects")]
    player_wasm: Option<PathBuf>,
    /// Publish a public in-memory review session and its seed. Never takes a database.
    #[arg(long = "practice", value_name = "/path/=app.shr")]
    practices: Vec<String>,
    /// Embed named, public input recordings in a practice room. Never use private data.
    #[arg(long, value_name = "/path/=samples.json", requires = "practices")]
    practice_recordings: Vec<String>,
    /// Override the WebAssembly session runtime in practice rooms
    #[arg(long, requires = "practices")]
    session_wasm: Option<PathBuf>,
}

fn source_path(name: &str) -> String {
    if name.ends_with(".shr") || name.ends_with(".ts") {
        format!("{name}.txt")
    } else {
        name.into()
    }
}

fn find<'a>(items: &'a [Value], key: &str, value: &str) -> Option<&'a Value> {
    for node in items {
        if node[key] == value {
            return Some(node);
        }
        if let Some(children) = node["children"].as_array()
            && let Some(found) = find(children, key, value)
        {
            return Some(found);
        }
    }
    None
}

fn targets(spec: &Browser, projection: &Projection, data: &mut Value) -> Result<()> {
    let section = |id: &str| {
        find(&projection.elements, "id", id)
            .and_then(|node| node["children"].as_array())
            .with_context(|| format!("Missing browser section {id}"))
    };
    for id in [
        spec.comparison.as_ref().map(|x| &x.section),
        spec.prompt.as_ref().map(|x| &x.section),
        spec.editor.as_ref().map(|x| &x.section),
        spec.replay.as_ref().map(|x| &x.section),
        spec.recovery.as_ref().map(|x| &x.section),
        spec.benchmark.as_ref().map(|x| &x.section),
    ]
    .into_iter()
    .flatten()
    {
        let panel = find(section(id)?, "kind", "panel")
            .with_context(|| format!("Add a fallback panel to section {id}"))?;
        if let Some(children) = panel["children"].as_array() {
            if spec.prompt.as_ref().is_some_and(|p| p.section == *id) {
                ensure!(
                    find(children, "kind", "code").is_some(),
                    "Add a code block with the prompt to {id}"
                );
            }
            ensure!(
                find(children, "kind", "section").is_none(),
                "Place sections outside the fallback panel in {id}. A control replaces that panel"
            );
        }
    }
    if let Some(recovery) = &spec.recovery {
        let id = &recovery.section;
        let nodes = section(id)?;
        let stack = nodes
            .iter()
            .find(|node| node["kind"] == "stack")
            .and_then(|node| node["children"].as_array())
            .with_context(|| format!("Add a stack to recovery section {id}"))?;
        for kind in ["badge", "heading", "text", "label", "caption"] {
            ensure!(
                find(stack, "kind", kind).is_some(),
                "Add a {kind} to the recovery stack in {id}"
            );
        }
        ensure!(
            nodes.iter().any(|node| node["kind"] == "panel"),
            "Put the recovery panel next to the stack in {id}"
        );
        if recovery.simulate {
            let scenes: Vec<_> = nodes
                .iter()
                .filter(|node| node["kind"] == "stack")
                .collect();
            ensure!(
                scenes.len() == 3,
                "A crash simulation needs three stacks for running, crashed and resumed"
            );
            for scene in scenes {
                let children = scene["children"].as_array().context("Missing scene")?;
                for kind in ["badge", "title", "heading", "text", "label", "caption"] {
                    ensure!(
                        children.iter().filter(|node| node["kind"] == kind).count() == 1,
                        "Use one {kind} in each simulation stack in {id}"
                    );
                }
            }
            let labels = nodes
                .iter()
                .find(|node| node["kind"] == "row")
                .and_then(|row| row["children"].as_array())
                .with_context(|| format!("Add a row of step labels to {id}"))?;
            ensure!(
                (2..=17).contains(&labels.len()) && labels.iter().all(|n| n["kind"] == "label"),
                "Add one label per saved reply and one for the next step in {id}"
            );
            // Both projections must agree before binding the labels to a recording.
            let steps = &mut data["recovery"]["saved"];
            let saved = labels.len() - 1;
            ensure!(
                steps.is_null() || steps == &json!(saved),
                "The simulation step count changed offline"
            );
            *steps = json!(saved);
        }
    }
    if let Some(timeline) = &spec.timeline {
        let nodes = section(&timeline.section)?;
        ensure!(
            find(nodes, "kind", "image").is_some(),
            "A voxel timeline needs a poster image"
        );
        if let Some(word) = &timeline.rewind {
            ensure!(
                find(nodes, "kind", "title")
                    .and_then(|node| node["text"].as_str())
                    .is_some_and(|t| t.ends_with(word)),
                "The rewind word must end the title"
            );
        }
    }
    Ok(())
}

fn manifest(program: &Program, spec: &Browser, files: &bindings::Files) -> Result<Value> {
    let comparison = spec
        .comparison
        .as_ref()
        .map(|c| interactive::comparison(c, files))
        .transpose()?;
    let mut timeline = serde_json::to_value(&spec.timeline)?;
    if let Some(instrument) = spec.timeline.as_ref().and_then(|t| t.instrument.as_ref()) {
        timeline["instrument"]["phrase"] = interactive::instrument(instrument, files)?;
    }
    let trial = spec.benchmark.as_ref().and_then(|b| b.trial.as_ref());
    let replay = spec
        .replay
        .as_ref()
        .map(|r| bindings::replay(program, r, files, trial))
        .transpose()?;
    let editor = spec
        .editor
        .as_ref()
        .map(|e| bindings::editor(e, files))
        .transpose()?;
    Ok(json!({
        "name":program.workspace, "filename":program.workspace.to_ascii_lowercase(), "recovery":spec.recovery,
        "files":files, "sources":spec.sources, "editor":editor, "replay":replay,
        "benchmark":spec.benchmark, "timeline":timeline, "history":spec.history,
        "shortcuts":spec.shortcuts, "comparison":comparison, "prompt":spec.prompt
    }))
}

fn sources(root: &Root, spec: &Browser) -> Result<bindings::Files> {
    let mut files = bindings::Files::new();
    let mut size = 0;
    for name in &spec.sources {
        let text = root.text(name)?;
        size += text.len();
        ensure!(
            size < 2 * 1024 * 1024,
            "Public sources must be under 2 MiB combined"
        );
        files.insert(name.clone(), text);
    }
    Ok(files)
}

struct Site {
    output: Output,
    data: Value,
    online: String,
    offline: String,
    portable_css: String,
}

fn check_seed(source: &Path) -> Result<()> {
    let seed = source.with_extension("seed.json");
    ensure!(!seed.is_symlink(), "Use a regular page seed");
    Ok(())
}

// Both commands resolve exactly the same public inputs, projections, and
// checkpoint views. Only site needs a Wasm runtime or writes any output.
fn prepare(path: &Path, program: &Program, spec: &Browser) -> Result<Site> {
    let root = Root::new(path)?;
    check_seed(path)?;
    ensure!(
        !program.uses_clock,
        "A site is built once, so it can't show the date or roll dice."
    );
    let state = program.seed(&read_seed(path)?)?;
    let grants = program.grants();
    let online = program.project(&state, &grants, "web")?;
    let offline = program.offline_screen(&state, &grants)?;
    let files = sources(&root, spec)?;
    let mut data = manifest(program, spec, &files)?;
    let mut output = Output::default();
    for (file, text) in files {
        output.add(&source_path(&file), text)?;
    }
    for file in spec.assets.iter().chain(&spec.icon) {
        output.add(file, std::fs::read(root.path(file)?)?)?;
    }
    let mut css = String::new();
    if spec.styles.is_empty() {
        css.push_str(include_str!("../browser/base.css"));
    }
    for file in &spec.styles {
        if !css.is_empty() {
            css.push('\n');
        }
        css.push_str(&root.text(file)?);
    }
    output.add(document::styles(spec), css.as_bytes())?;
    for sibling in &spec.pages {
        let mut route = sibling.route[1..].to_string();
        if route.ends_with('/') {
            route.push_str("index.html");
        }
        let source = root.path(&sibling.file)?;
        check_seed(&source)?;
        let html = crate::page::sibling(
            &source,
            spec.icon.as_ref().map(|i| format!("/{i}")),
            &sibling.description,
        )?;
        output.add(&route, html)?;
    }

    let mut render = |projection: &Projection| -> Result<String> {
        targets(spec, projection, &mut data)?;
        ensure!(
            projection.choices.is_empty(),
            "Use page for button paths and the browser declaration for interactive controls"
        );
        crate::page::body(projection, 0, 1)
    };
    let online = render(&online)?;
    let offline = document::offline_body(render(&offline)?, spec, &output)?;
    let portable_css = document::offline_style(&css, spec, &output)?;
    Ok(Site {
        output,
        data,
        online,
        offline,
        portable_css,
    })
}

pub fn check(path: &Path, program: &Program, spec: &Browser) -> Result<Value> {
    let data = prepare(path, program, spec)?.data;
    Ok(json!({
        "sources":spec.sources, "checkpoints":data["replay"]["steps"].as_array().map_or(0,Vec::len),
        "editor_choices":data["editor"]["choices"].as_array().map_or(0,Vec::len),
        "benchmark":spec.benchmark, "timeline":spec.timeline, "comparison":spec.comparison, "prompt":spec.prompt,
        "recovery":spec.recovery
    }))
}

fn public_runtime(wasm: &[u8]) -> Result<()> {
    ensure!(
        ![b"/Users/".as_slice(), b"/home/"]
            .iter()
            .any(|dir| wasm.windows(dir.len()).any(|window| window == *dir)),
        "Remap build paths before publishing the Wasm runtime"
    );
    Ok(())
}

pub fn build(path: PathBuf, options: Options) -> Result<Value> {
    ensure!(
        path.extension().is_some_and(|ext| ext == "shr"),
        "Use the path to a .shr site"
    );
    let program = compile_file(&path)?;
    let spec = program
        .browser
        .as_ref()
        .context("Add a browser declaration or use page for static HTML")?;
    let screen = program.screen.as_ref().context("Expected a screen")?;
    let Site {
        mut output,
        mut data,
        online,
        offline,
        portable_css,
    } = prepare(&path, &program, spec)?;
    ensure!(
        spec.recovery.is_some() == options.checkpoint.is_some(),
        "Use --checkpoint PUBLIC.shrun only with a recovery screen"
    );
    if let (Some(config), Some(file)) = (&spec.recovery, &options.checkpoint) {
        data["lab"] = json!(options.lab.is_some());
        recovery::publish(
            &mut output,
            &mut data,
            config,
            file,
            options.checks.as_deref(),
        )?;
    }
    let wasm = crate::assets::playback(options.wasm.as_deref())?;
    public_runtime(&wasm)?;
    let interpreter = document::Interpreter::new(&wasm);
    let module = bridge::emit(spec, &interpreter)?;
    let offline_lab = options
        .lab
        .as_deref()
        .map(|path| recovery::lab(&mut output, &mut data, path, &interpreter))
        .transpose()?;
    let page = document::Page {
        workspace: &program.workspace,
        title: &screen.title,
        spec,
        assets: &output,
        bindings: &data,
        script: &module,
        interpreter: &interpreter,
    };
    let html = page.html(&online, None)?;
    let portable = if let Some(lab) = offline_lab {
        lab
    } else {
        page.html(&offline, Some(&portable_css))?
    };
    // Project and practice back links depend on all parent routes.
    let projects = projects::publish(
        &mut output,
        &options.projects,
        options.player_wasm.as_deref(),
        spec.icon.as_deref(),
    )?;
    let practices = practice::publish(
        &mut output,
        &options.practices,
        &options.practice_recordings,
        options.session_wasm.as_deref(),
    )?;
    let report = json!({
        "directory":options.out, "workspace":program.workspace,
        "html_bytes":html.len(), "bridge_bytes":module.len(), "runtime_bytes":wasm.len(),
        "portable_bytes":portable.len(), "sources":spec.sources, "projects":projects,
        "practice":practices
    });
    output.add(document::module(spec), module)?;
    output.add("assets/playback.wasm", wasm.as_ref())?;
    output.add("index.html", html)?;
    output.add("portable/index.html", portable)?;
    output.add(
        "_headers",
        document::headers(&program.workspace.to_ascii_lowercase(), &options, spec),
    )?;
    output.publish(&options.out)?;
    Ok(report)
}
