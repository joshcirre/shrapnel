//! A checkpoint can contain private data. Publishing requires an explicit
//! file argument and its independent digest in the program. The browser
//! receives only the damaged copy, never a fallback with the missing block.
use super::{Output, Root, bridge, document, prepare};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use shrapnel::{
    language::{browser::Recovery, compile_file},
    recovery::Checkpoint,
};
use std::{fs, path::Path};

pub(super) fn publish(
    output: &mut Output,
    data: &mut Value,
    config: &Recovery,
    file: &Path,
    checks: Option<&Path>,
) -> Result<()> {
    let name = file
        .file_name()
        .and_then(|s| s.to_str())
        .context("Expected a public .shrun file")?;
    ensure!(
        name.ends_with(".shrun"),
        "Only publish an explicit .shrun file"
    );
    let raw = Root::new(file)?.text(name)?;
    let original: Checkpoint = serde_json::from_str(&raw)?;
    ensure!(
        (2..=64).contains(&original.count()) && config.omit < original.count(),
        "A public replay needs 2 to 64 blocks and a valid omitted index"
    );
    let broken = original.without_block(config.omit)?;
    let restored = broken.recover(Some(&config.digest), None)?;
    let preview = restored.preview()?;
    if config.simulate {
        ensure!(
            data["recovery"]["saved"] == preview["reused"],
            "The progress labels must match the saved replies plus one next step"
        );
    }
    data["recovery"]["steps"] = preview["reused"].clone();
    ensure!(
        preview["wait"]["provider"] == "approval"
            && preview["reused"]
                .as_u64()
                .is_some_and(|n| (1..=16).contains(&n)),
        "Show a review with 1 to 16 recorded model replies"
    );
    if let Some(dir) = checks {
        data["checks"] = test_files(output, dir, &preview)?;
    }
    // The direct URL and the browser's offline download must use the same
    // object ordering. Both serialize the value embedded in the public page.
    data["checkpoint"] = json!(broken);
    output.add(&config.download, serde_json::to_vec(&data["checkpoint"])?)?;
    output.add("agent.shr.txt", restored.source().as_bytes())?;
    Ok(())
}

// The operator must supply reviewed source for both versions and an
// unchanged test module. Never turn checkpoint data into executable code.
fn test_files(output: &mut Output, dir: &Path, preview: &Value) -> Result<Value> {
    let input = &preview["call"]["args"];
    let original = &preview["state"]["files"];
    let proposed = &preview["preview"]["state"]["files"];
    let file = |arg: &str| -> Result<String> {
        let index = input[arg]
            .as_i64()
            .context("Expected source_id and test_id")?
            .to_string();
        let name = original[&index]["fields"]["path"]
            .as_str()
            .context("Missing path")?;
        ensure!(
            name.ends_with(".mjs")
                && !name.starts_with('.')
                && !name.contains('/')
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                && proposed[&index]["fields"]["path"] == name,
            "Use a reviewed .mjs file name"
        );
        Ok(name.into())
    };
    let source = file("source_id")?;
    let test = file("test_id")?;
    ensure!(
        source != test && preview["preview"]["wait"].is_null(),
        "Expected a complete two-file example"
    );
    let root = Root::new(&dir.join(&source))?;
    for (version, files) in [("before", original), ("after", proposed)] {
        for (key, name) in [("source_id", &source), ("test_id", &test)] {
            let path = if key == "source_id" && version == "after" {
                format!("expected/{name}")
            } else {
                name.clone()
            };
            let bytes = fs::read(root.path(&path)?)?;
            let field = &files[input[key].to_string()]["fields"]["content"];
            ensure!(
                field.as_str().is_some_and(|s| s.as_bytes() == bytes),
                "The reviewed test fixture {path} differs from the {version} copy"
            );
            output.add(&format!("checks/{version}/{name}"), bytes)?;
        }
    }
    Ok(json!({"test":test, "source":source}))
}

pub(super) fn lab(
    output: &mut Output,
    home: &mut Value,
    path: &Path,
    interpreter: &document::Interpreter<'_>,
) -> Result<String> {
    let program = compile_file(path)?;
    let spec = program
        .browser
        .as_ref()
        .context("Expected an interactive lab")?;
    ensure!(
        spec.recovery.is_none(),
        "The lab must use a separate browser program"
    );
    let site = prepare(path, &program, spec)?;
    // The offline editor can only open a source explicitly published by
    // both programs. The output merge below rejects conflicting bytes.
    if spec.editor.is_some() {
        home["editable"] = json!(
            spec.sources
                .iter()
                .filter(|file| file.ends_with(".shr") && home["files"].get(*file).is_some())
                .collect::<Vec<_>>()
        );
    }
    let module = bridge::emit(spec, interpreter)?;
    let page = document::Page {
        workspace: &program.workspace,
        title: &program.screen.as_ref().context("Missing lab screen")?.title,
        spec,
        assets: &site.output,
        bindings: &site.data,
        script: &module,
        interpreter,
    };
    let html = page.html(&site.online, None)?;
    let offline = page.html(&site.offline, Some(&site.portable_css))?;
    for (name, bytes) in site.output.0 {
        if output.0.get(&name) != Some(&bytes) {
            output.add(&name, bytes)?;
        }
    }
    output.add("lab/index.html", html)?;
    output.add("assets/lab.js", module)?;
    Ok(offline)
}
