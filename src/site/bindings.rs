//! Resolve the typed part of a browser declaration against the exact public
//! sources. A browser replays actual requests in Wasm. The labels and copy
//! it paints for each reachable outcome are projections of .shr components.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use shrapnel::{
    language::{
        Program,
        browser::{Change, Checkpoint, Editor, Replay, ReviewTrial},
        compile,
    },
    playback::{Playback, Request},
    runtime::Row,
};
use std::collections::BTreeMap;

pub(super) type Files = BTreeMap<String, String>;

fn change(source: &str, edit: &Change) -> Result<String> {
    ensure!(
        source.matches(&edit.find).count() == 1,
        "Change '{}' must match exactly once",
        edit.label
    );
    Ok(source.replacen(&edit.find, &edit.replace, 1))
}

pub(super) fn editor(spec: &Editor, files: &Files) -> Result<Value> {
    let source = &files[&spec.file];
    compile(source).with_context(|| format!("Checking {}", spec.file))?;
    let mut choices = vec![json!({"label":"Original","history":"Restored compiler example"})];
    for edit in &spec.changes {
        let changed = change(source, edit)?;
        ensure!(changed != *source, "The example did not change");
        choices.push(json!({"label":edit.label, "history":edit.note, "source":changed}));
    }
    Ok(json!({"section":spec.section, "file":spec.file, "success":spec.success, "choices":choices}))
}

fn player(source: &str, seed: &str, recording: &str) -> Result<Playback> {
    let program = compile(source)?;
    let grants = program.grants();
    let state = program.seed(seed)?;
    Playback::new(program, state, grants, serde_json::from_str(recording)?)
}

fn elements(program: &Program, step: &Checkpoint, inputs: &Value) -> Result<Vec<Value>> {
    let component = &program.components[&step.component];
    let mut args = Row::new();
    for ((name, kind), key) in component.params.iter().zip(&step.inputs) {
        let value = key
            .split('.')
            .try_fold(inputs, |v, part| v.get(part))
            .with_context(|| format!("Missing {key} in step {}", step.label))?;
        ensure!(
            kind.accepts(program, value),
            "Step {} binds {key} to {}.{name}, expected {kind:?}",
            step.label,
            step.component
        );
        args.insert(name.clone(), value.clone());
    }
    Ok(program.present(&step.component, args)?.elements)
}

fn project(program: &Program, step: &Checkpoint, inputs: &Value) -> Result<Value> {
    let mut view = serde_json::Map::new();
    for node in elements(program, step, inputs)? {
        let kind = node["kind"].as_str().context("Expected a text element")?;
        ensure!(
            matches!(kind, "heading" | "label" | "text" | "caption"),
            "Use heading, text, caption and label in {}",
            step.component
        );
        ensure!(
            view.insert(kind.to_owned(), node["text"].clone()).is_none(),
            "Duplicate {kind} in {}",
            step.component
        );
        if kind == "caption" {
            view.insert("tone".into(), node["tone"].clone());
        }
    }
    ensure!(
        view.contains_key("heading"),
        "Missing heading in {}",
        step.component
    );
    Ok(Value::Object(view))
}

// Default frames make a replay useful without custom components. Applications
// can choose their own fields, labels and review states with 'step ... show'.
fn frame(
    program: &Program,
    spec: &Replay,
    recording: &Value,
    index: usize,
    result: &Value,
    forked: bool,
) -> Result<Value> {
    let total = recording["answers"]
        .as_array()
        .context("Missing answers")?
        .len();
    let final_step = index == total;
    let answer = index.checked_sub(1).map(|i| &recording["answers"][i]);
    let mut inputs =
        json!({"forked":forked, "approved":false, "stale":false, "reused":result["reused"]});
    if let Some(answer) = answer {
        inputs["request"] = answer["request"]["args"].clone();
        inputs["reply"] = if forked {
            spec.fork.as_ref().context("Missing fork")?.answer.clone()
        } else {
            answer["value"].clone()
        };
    }
    if final_step {
        inputs["review"] = result["wait"]["args"].clone();
        inputs["original"] = recording["wait"]["args"].clone();
    }

    if let Some(step) = spec.steps.get(index) {
        let mut output =
            json!({"name":step.label, "icon":step.icon, "view":project(program,step,&inputs)?});
        if final_step {
            inputs["approved"] = true.into();
            output["approved"] = project(program, step, &inputs)?;
            if spec.fork.is_some() {
                inputs["approved"] = false.into();
                inputs["stale"] = true.into();
                output["stale"] = project(program, step, &inputs)?;
            }
        }
        return Ok(output);
    }
    let name = result["wait"]["effect"]
        .as_str()
        .context("Expected a pending request")?;
    let detail = serde_json::to_string(&result["wait"]["args"])?;
    let view = |note: &str| json!({"heading":name, "text":detail,"caption":note,"label":name});
    Ok(json!({
        "name":name, "icon":if final_step {"lock"} else {"clock"},
        "view":view(if final_step {"Waiting for review."} else {"Waiting for a model reply."}),
        "approved":view("Approved in preview. No external write was made."),
        "stale":view("The prior approval was rejected. Review this request again.")
    }))
}

fn verify_preview(engine: &Playback, args: Value, request: &Value) -> Result<()> {
    ensure!(
        request["provider"] == "approval",
        "A replay must stop at a review"
    );
    let mut options = args;
    options["approval"] = request.clone();
    let reviewed = engine.run(serde_json::from_value(options)?)?;
    ensure!(
        reviewed["wait"].is_null(),
        "The review must complete the workflow in preview"
    );
    Ok(())
}

// Check both programs at build time. At runtime the browser must reproduce
// the full review before it may show the corresponding component.
fn review_trial(
    program: &Program,
    trial: &ReviewTrial,
    engine: &Playback,
    source: &str,
    answer: &Value,
) -> Result<Value> {
    let altered = change(source, &trial.edit)?;
    let changed = engine.compare_review(&compile(&altered)?)?;
    let original = engine.compare_review(&compile(source)?)?;
    let render = |result: &Value, matched: bool| -> Result<Value> {
        ensure!(
            result["matches"] == matched,
            "The code change must produce a different review"
        );
        let inputs = json!({
            "matched":matched, "reused":result["reused"],
            "request":answer["request"]["args"], "reply":answer["value"],
            "changed":changed["wait"]["args"],
            "original":result["original"]["args"], "review":result["wait"]["args"],
        });
        let view = elements(program, &trial.step, &inputs)?;
        ensure!(
            view.iter()
                .all(|item| matches!(item["kind"].as_str(), Some("fact" | "badge" | "caption")))
                && view.iter().any(|item| item["kind"] == "fact")
                && view.iter().filter(|item| item["kind"] == "badge").count() == 1,
            "Use facts, one badge and optional captions in {}",
            trial.step.component
        );
        Ok(json!({"wait":result["wait"], "view":view}))
    };
    Ok(json!({
        "label":trial.step.label, "icon":trial.step.icon, "source":altered,
        "originalCode":trial.edit.find, "changedCode":trial.edit.replace,
        "restore":trial.edit.note, "change":trial.edit.label,
        "changed":render(&changed, false)?, "original":render(&original, true)?
    }))
}

pub(super) fn replay(
    program: &Program,
    spec: &Replay,
    files: &Files,
    trial: Option<&ReviewTrial>,
) -> Result<Value> {
    let stem = spec
        .file
        .strip_suffix(".shr")
        .context("Expected a .shr source")?;
    let seed_file = format!("{stem}.seed.json");
    let run_file = format!("{stem}.run.json");
    let (source, seed, saved) = (&files[&spec.file], &files[&seed_file], &files[&run_file]);
    let engine = player(source, seed, saved).with_context(|| format!("Checking {run_file}"))?;
    let recording: Value = serde_json::from_str(saved)?;
    let total = recording["answers"]
        .as_array()
        .context("Missing answers")?
        .len();
    ensure!(
        (1..=63).contains(&total),
        "Use a recording with 1–63 replies"
    );
    ensure!(
        spec.steps.is_empty() || spec.steps.len() == total + 1,
        "Expected {} steps, including the starting point",
        total + 1
    );
    let mut steps = vec![];
    for index in 0..=total {
        let result = engine.run(Request {
            through: Some(index),
            ..Request::default()
        })?;
        ensure!(
            result["effects"] == json!([]),
            "A public replay must not write before review"
        );
        steps.push(frame(program, spec, &recording, index, &result, false)?);
    }
    verify_preview(&engine, json!({}), &recording["wait"])?;
    let mut fork = Value::Null;
    if let Some(branch) = &spec.fork {
        let args = json!({"through":total-1, "answer":branch.answer});
        let result = engine
            .run(serde_json::from_value(args.clone())?)
            .with_context(|| format!("Checking fork {}", branch.id))?;
        ensure!(
            result["effects"] == json!([]) && result["wait"] != recording["wait"],
            "A fork must produce a different review without a write"
        );
        verify_preview(&engine, args.clone(), &result["wait"])?;
        let mut stale = args;
        stale["approval"] = recording["wait"].clone();
        ensure!(
            engine.run(serde_json::from_value(stale)?).is_err(),
            "Unexpected approval transfer"
        );
        fork = serde_json::to_value(branch)?;
        fork["frame"] = frame(program, spec, &recording, total, &result, true)?;
        fork["wait"] = result["wait"].clone();
    }
    let mut changed = Value::Null;
    if let Some(edit) = &spec.change {
        let altered = change(seed, edit)?;
        compile(source)?
            .seed(&altered)
            .context("The changed seed must still be valid")?;
        ensure!(
            player(source, &altered, saved).is_err(),
            "The changed input still accepts the saved answers"
        );
        let line = seed[..seed.find(&edit.find).context("Missing original text")?]
            .bytes()
            .filter(|&b| b == b'\n')
            .count()
            + 1;
        changed = json!({"label":edit.label, "note":edit.note, "seed":altered, "line":line});
    }
    let trial = trial
        .map(|spec| {
            review_trial(
                program,
                spec,
                &engine,
                source,
                &recording["answers"][total - 1],
            )
        })
        .transpose()?;
    Ok(json!({
        "section":spec.section, "file":spec.file, "seed":seed_file, "recording":run_file,
        "model":spec.model, "original":spec.original, "restore":spec.restore, "steps":steps,
        "fork":fork, "change":changed, "trial":trial
    }))
}
