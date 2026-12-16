//! A comparison and an instrument both run ordinary Shrapnel programs.
//! Build the same runs with the native player before publishing a browser.
use super::bindings::Files;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use shrapnel::{
    language::{
        Kind,
        browser::{Comparison, Instrument},
        compile,
    },
    play::{Frame, Player, Request},
    runtime::{Decision, Row},
};

fn seed<'a>(file: &str, files: &'a Files) -> Result<&'a str> {
    let stem = file
        .strip_suffix(".shr")
        .context("Expected a .shr program")?;
    Ok(files
        .get(&format!("{stem}.seed.json"))
        .map_or("{}", String::as_str))
}

fn load(file: &str, files: &Files) -> Result<Player> {
    let program = compile(&files[file]).with_context(|| format!("Checking {file}"))?;
    let state = program.seed(seed(file, files)?)?;
    let grants = program.grants();
    Player::new(program, state, grants)
}

fn outcome(player: &Player, choices: &[Decision], metric: &str) -> Result<(String, i64)> {
    let project = |channel| -> Result<(String, i64)> {
        let frame = player
            .play(
                Request {
                    choose: choices.to_vec(),
                    ..Default::default()
                },
                channel,
            )
            .with_context(|| format!("The same decision must work for {channel}"))?;
        ensure!(
            frame.projection.choices.is_empty(),
            "The {channel} result still requires a choice"
        );
        let label = frame.history.last().context("Missing choice label")?;
        let value = frame
            .projection
            .metrics
            .get(metric)
            .with_context(|| format!("Missing {metric} in the {channel} result"))?;
        Ok((label.clone(), *value))
    };
    let web = project("web")?;
    let agent = project("agent")?;
    ensure!(web.1 == agent.1, "The web and agent results disagree");
    Ok(web)
}

pub(super) fn comparison(spec: &Comparison, files: &Files) -> Result<Value> {
    let player = load(&spec.file, files)?;
    let original = player.example(&spec.original)?;
    let alternative = player.example(&spec.alternative)?;
    let (before, prefix) = original
        .steps
        .split_last()
        .context("An example needs a decision")?;
    let (after, other) = alternative
        .steps
        .split_last()
        .context("An example needs a decision")?;
    ensure!(
        before != after && prefix == other,
        "Compare two examples that differ only in their final choice"
    );
    let (_, first) = outcome(&player, &original.steps, &spec.metric)?;
    let (label, second) = outcome(&player, &alternative.steps, &spec.metric)?;
    if let Some(retest) = &spec.retest {
        let initial = |file| -> Result<Value> { Ok(serde_json::from_str(seed(file, files)?)?) };
        ensure!(
            initial(&spec.file)? == initial(&retest.file)?,
            "Retest both programs with the same seed"
        );
        let candidate = load(&retest.file, files)?;
        candidate.examples()?;
        // Reapply only the typed decisions to the new program's own state.
        // An old run's fingerprint cannot authorize an updated program.
        for path in [&original, &alternative] {
            let (_, value) = outcome(&candidate, &path.steps, &spec.metric)?;
            ensure!(
                value == retest.target,
                "Retest expected {} == {}, got {}",
                spec.metric,
                retest.target,
                value
            );
        }
    }
    let mut config = serde_json::to_value(spec)?;
    // The browser replays these choices and checks its work against native results.
    config["before"] = json!(original.steps);
    config["after"] = json!(after);
    config["next"] = json!(label);
    config["expected"] = json!([first, second]);
    Ok(config)
}

// Every partial score is playable. Check the whole sequence, since an app
// could accidentally remove, reorder or rewrite earlier Note evidence.
fn check_notes(frame: &Frame) -> Result<()> {
    let notes = frame
        .projection
        .facts
        .get("Note")
        .map_or(&[][..], Vec::as_slice);
    ensure!(
        notes.len() == frame.run.steps.len()
            && notes.iter().zip(&frame.run.steps).all(|(note, step)| {
                step.args
                    .get("block")
                    .is_some_and(|block| note["block"] == *block)
                    && note["pitch"]
                        .as_u64()
                        .is_some_and(|v| (21..=108).contains(&v))
            }),
        "Return the chosen block and a MIDI pitch from 21 to 108 for each Note"
    );
    Ok(())
}

pub(super) fn instrument(spec: &Instrument, files: &Files) -> Result<Value> {
    let player = load(&spec.file, files)?;
    let examples = player.examples()?;
    let mut current = player.play(Request::default(), "agent")?;
    check_notes(&current)?;
    for step in 1..=spec.beats {
        let forms = &current.projection.choices;
        ensure!(
            forms.len() == 1
                && forms[0].fields.len() == 1
                && forms[0].fields[0].name == "block"
                && forms[0].fields[0].kind == Kind::Int,
            "An instrument needs one form with an Int field named block at beat {step}"
        );
        // Exercise both ends of the 9 × 9 × 9 grid.
        let block = if step == spec.beats { 729 } else { step };
        current = player.play(
            Request {
                run: Some(current.run),
                picks: vec![1],
                fields: Some(Row::from([("block".into(), json!(block))])),
                ..Default::default()
            },
            "agent",
        )?;
        check_notes(&current)?;
    }
    ensure!(
        current.projection.choices.is_empty(),
        "The score must finish after {} beats",
        spec.beats
    );
    let Some(name) = &spec.demo else {
        return Ok(Value::Null);
    };
    let demo = examples
        .get(name)
        .with_context(|| format!("Unknown example {name}"))?;
    ensure!(
        demo.steps.len() == spec.beats,
        "The demo must fill the score"
    );
    let mut blocks = std::collections::BTreeSet::new();
    for (index, step) in demo.steps.iter().enumerate() {
        ensure!(
            step.args
                .get("block")
                .and_then(Value::as_u64)
                .is_some_and(|block| (1..=729).contains(&block) && blocks.insert(block)),
            "Play distinct blocks from 1 through 729 in the demo"
        );
        // Examples test the web view. The instrument consumes the agent
        // projection at every beat, including intermediate demo frames.
        let part = player.play(
            Request {
                run: Some(demo.clone()),
                at: Some(index + 1),
                ..Default::default()
            },
            "agent",
        )?;
        check_notes(&part)?;
    }
    Ok(json!(demo.steps))
}
