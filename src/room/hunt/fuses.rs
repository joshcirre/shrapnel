//! Explore resumable `fuse` workflows for unhandled halts, broken `always`
//! invariants, crash/replay mismatches, and two-version divergences, emitting
//! pasteable fuse drills for every finding.
use super::{
    Limits, Start,
    values::{Literals, moments},
};
use crate::{
    digest,
    language::{Definition, Fields, Kind, Names, Program},
    room::Image,
    runtime::{Answer, Call, Clock, Failure, Halt, Row, State, written},
};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, VecDeque},
    time::Instant,
};

pub(super) struct FuseReport {
    pub tried: usize,
    pub mistakes: Vec<Value>,
    pub case: Option<Value>,
}

/// Run `frag hunt` directly on a fuse-only program that has no `page`.
pub(super) fn hunt_standalone(start: &Start<'_>, image: &Image, limits: Limits) -> Result<Value> {
    let to_program = crate::language::compile(&image.source)?;
    let mut to_seed = to_program.seed(&image.seed)?;
    to_seed.limited = true;
    let to_fp = digest(&("shrapnel.fuse-hunt/1", &to_program, &to_seed, &image.grants))?;

    let (from_program, from_seed, from_grants, from_fp) = match start {
        Start::Seed(old) if *old == image => {
            (&to_program, to_seed.clone(), &image.grants, to_fp.clone())
        }
        Start::Seed(old) => {
            let p = crate::language::compile(&old.source)?;
            let mut s = p.seed(&old.seed)?;
            s.limited = true;
            let fp = digest(&("shrapnel.fuse-hunt/1", &p, &s, &old.grants))?;
            // Return owned via helper below
            return hunt_pair(
                &p,
                &s,
                &old.grants,
                &fp,
                &to_program,
                &to_seed,
                &image.grants,
                &to_fp,
                limits,
            );
        }
        Start::Session(_) => {
            anyhow::bail!("Session hunt requires an app with a page.");
        }
    };
    hunt_pair(
        from_program,
        &from_seed,
        from_grants,
        &from_fp,
        &to_program,
        &to_seed,
        &image.grants,
        &to_fp,
        limits,
    )
}

#[allow(clippy::too_many_arguments)]
fn hunt_pair(
    from_program: &Program,
    from_seed: &State,
    from_grants: &Names,
    from_fp: &str,
    to_program: &Program,
    to_seed: &State,
    to_grants: &Names,
    to_fp: &str,
    limits: Limits,
) -> Result<Value> {
    ensure!(
        from_program.workspace == to_program.workspace,
        "The new program is a different app."
    );
    let alone = from_fp == to_fp;
    let clock = (from_program.uses_clock || to_program.uses_clock).then(Clock::fixed);
    let mut from_state = from_seed.clone().at(clock.clone());
    from_state.limited = true;
    let mut to_state = to_seed.clone().at(clock);
    to_state.limited = true;

    let report = explore(
        if alone {
            None
        } else {
            Some((from_program, &from_state, from_grants))
        },
        to_program,
        &to_state,
        to_grants,
        limits,
    );
    let mut out = json!({
        "workspace": to_program.workspace,
        "from": from_fp,
        "to": to_fp,
        "start": "seed",
        "tried": report.tried,
        "situations": report.tried,
        "longest_path": 0,
        "sampled": false,
        "ran_out": false,
        "out_of_time": false,
        "out_of_room": false,
        "found": report.case.is_some() || !report.mistakes.is_empty(),
        "alone": alone,
        "mistakes": report.mistakes,
    });
    if let Some(case) = report.case {
        out["case"] = case;
    }
    Ok(out)
}

/// Explore every `fuse` declared in `program` (optionally comparing against `old`).
pub(super) fn explore(
    old: Option<(&Program, &State, &Names)>,
    program: &Program,
    state: &State,
    grants: &Names,
    limits: Limits,
) -> FuseReport {
    let mut literals = Literals::default();
    if let Ok(code) = serde_json::to_value(&program.actions) {
        literals.read(&code, true);
    }
    if let Ok(code) = serde_json::to_value(&program.functions) {
        literals.read(&code, true);
    }
    literals.ints.insert(0);

    let began = Instant::now();
    let mut tried = 0usize;
    let mut seen_mistakes = BTreeSet::new();
    let mut mistakes = vec![];
    let mut diff_case: Option<Value> = None;

    for (name, action) in &program.actions {
        if !action.workflow {
            continue;
        }
        let channel = if action.channels.contains("cli") {
            "cli".to_owned()
        } else {
            action
                .channels
                .iter()
                .next()
                .cloned()
                .unwrap_or_else(|| "cli".to_owned())
        };
        let arg_rows = field_combinations(program, &action.params, &literals, state, 16);
        let mut queue: VecDeque<(Call, Vec<Answer>)> = arg_rows
            .into_iter()
            .map(|args| {
                (
                    Call {
                        channel: channel.clone(),
                        action: name.clone(),
                        args,
                    },
                    vec![],
                )
            })
            .collect();

        while let Some((call, answers)) = queue.pop_front() {
            if tried >= limits.tries || began.elapsed() >= limits.time {
                break;
            }
            tried += 1;

            let outcome = program.execute(state, 1, call.clone(), grants, &answers);
            match outcome {
                Ok(exec) => {
                    if let Some(wait) = exec.wait {
                        // Crash/replay stability check at every wait boundary.
                        match program.execute(state, 1, call.clone(), grants, &answers) {
                            Ok(rebuilt)
                                if rebuilt.wait.as_ref() == Some(&wait)
                                    && rebuilt.entry.effects == exec.entry.effects => {}
                            other => {
                                let msg = match other {
                                    Ok(_) => {
                                        "Fuse wait or effects changed after crash and replay".into()
                                    }
                                    Err(e) => format!("Fuse failed after crash and replay: {e:#}"),
                                };
                                let key = format!("crash:{name}:{msg}");
                                if seen_mistakes.insert(key) {
                                    mistakes.push(json!({
                                        "error": msg,
                                        "fuse": name,
                                        "drill": format_fuse_drill(program, &call, &answers, true),
                                    }));
                                }
                                continue;
                            }
                        }

                        // Compare against older version if doing a two-version hunt.
                        if diff_case.is_none()
                            && let Some((old_p, old_s, old_g)) = old
                            && old_p.actions.contains_key(&call.action)
                        {
                            let old_res = old_p.execute(old_s, 1, call.clone(), old_g, &answers);
                            let differs = match &old_res {
                                Ok(old_exec) => {
                                    old_exec.wait.as_ref().map(|w| (&w.effect, &w.args))
                                        != Some((&wait.effect, &wait.args))
                                }
                                Err(_) => true,
                            };
                            if differs {
                                diff_case = Some(json!({
                                    "class": "outcome",
                                    "fuse": name,
                                    "old": describe_outcome(&old_res),
                                    "new": json!({"result": "waiting", "effect": wait.effect, "args": wait.args}),
                                    "drill": format_fuse_drill(program, &call, &answers, false),
                                }));
                            }
                        }

                        if answers.len() >= limits.steps {
                            continue;
                        }
                        let candidates = if wait.provider == "approval" {
                            vec![Value::Bool(true), Value::Bool(false)]
                        } else if let Some(output) = program.outputs.get(&wait.effect) {
                            kind_candidates(program, output, &literals, state, 8)
                        } else {
                            vec![]
                        };
                        for val in candidates {
                            let mut next_answers = answers.clone();
                            next_answers.push(Answer {
                                request: wait.clone(),
                                value: val,
                            });
                            queue.push_back((call.clone(), next_answers));
                        }
                    } else {
                        // Fuse completed: check app-wide `always` invariants!
                        if let Err(err) = program.check_invariants(&exec.state) {
                            let msg = format!("{err:#}");
                            let key = format!("inv:{name}:{msg}");
                            if seen_mistakes.insert(key) {
                                mistakes.push(json!({
                                    "error": msg,
                                    "fuse": name,
                                    "drill": format_fuse_drill(program, &call, &answers, false),
                                }));
                            }
                        }
                        // Compare completion against older version if doing a two-version hunt.
                        if diff_case.is_none()
                            && let Some((old_p, old_s, old_g)) = old
                            && old_p.actions.contains_key(&call.action)
                        {
                            let old_res = old_p.execute(old_s, 1, call.clone(), old_g, &answers);
                            let differs = match &old_res {
                                Ok(old_exec) => {
                                    old_exec.wait.is_some()
                                        || old_exec.entry.effects != exec.entry.effects
                                }
                                Err(_) => true,
                            };
                            if differs {
                                diff_case = Some(json!({
                                    "class": "outcome",
                                    "fuse": name,
                                    "old": describe_outcome(&old_res),
                                    "new": json!({"result": "done", "effects": exec.entry.effects}),
                                    "drill": format_fuse_drill(program, &call, &answers, false),
                                }));
                            }
                        }
                    }
                }
                Err(err) => {
                    if err.downcast_ref::<Failure>().is_some() {
                        // Declared business failure (`fail Problem.X`), not an app bug.
                        continue;
                    }
                    let is_rule = err.downcast_ref::<Halt>().is_some_and(|h| h.rule);
                    if !is_rule {
                        let msg = format!("{err:#}");
                        let key = format!("fault:{name}:{msg}");
                        if seen_mistakes.insert(key) {
                            mistakes.push(json!({
                                "error": msg,
                                "fuse": name,
                                "drill": format_fuse_drill(program, &call, &answers, false),
                            }));
                        }
                    }
                }
            }
        }
    }

    FuseReport {
        tried,
        mistakes,
        case: diff_case,
    }
}

fn describe_outcome(res: &Result<crate::runtime::Execution>) -> Value {
    match res {
        Ok(exec) => match &exec.wait {
            Some(w) => json!({"result": "waiting", "effect": w.effect, "args": w.args}),
            None => json!({"result": "done", "effects": exec.entry.effects}),
        },
        Err(e) => {
            if let Some(f) = e.downcast_ref::<Failure>() {
                json!({"result": "failed", "failure": f.0})
            } else {
                json!({"result": "fails", "error": format!("{e:#}")})
            }
        }
    }
}

fn kind_candidates(
    program: &Program,
    kind: &Kind,
    literals: &Literals,
    state: &State,
    limit: usize,
) -> Vec<Value> {
    let mut out = vec![];
    match kind {
        Kind::Bool => out.extend([Value::Bool(true), Value::Bool(false)]),
        Kind::Int => {
            // Pull existing row IDs first so `table.get(id)` hits real rows!
            for rows in state.values() {
                for &id in rows.keys().take(4) {
                    out.push(json!(id));
                }
            }
            for &n in literals.ints.iter().take(6) {
                out.extend([json!(n), json!(n + 1), json!(n - 1)]);
            }
            out.extend([json!(1), json!(0), json!(-1)]);
        }
        Kind::Text => {
            for s in literals.texts.iter().take(4) {
                out.push(json!(s));
            }
            out.extend([json!("sample"), json!("")]);
        }
        Kind::Date | Kind::Time | Kind::DateTime => {
            out.extend(moments(kind, state.clock.as_ref()));
        }
        Kind::Optional(inner) => {
            out.push(Value::Null);
            out.extend(kind_candidates(
                program,
                inner,
                literals,
                state,
                limit.saturating_sub(1),
            ));
        }
        Kind::Vector(inner) => {
            out.push(json!([]));
            if let Some(first) = kind_candidates(program, inner, literals, state, 1)
                .into_iter()
                .next()
            {
                out.push(json!([first]));
            }
        }
        Kind::Named(name) => match program.types.get(name) {
            Some(Definition::Enum(_)) => {
                if let Some(variants) = program.variants.get(name) {
                    out.extend(variants.iter().map(|v| json!(v)));
                }
            }
            Some(Definition::Struct(fields)) => {
                for row in field_combinations(program, fields, literals, state, limit) {
                    let map: serde_json::Map<String, Value> = row.into_iter().collect();
                    out.push(Value::Object(map));
                }
            }
            None => {}
        },
        Kind::Revision | Kind::Row(_) | Kind::Tally(_) | Kind::Nothing => {
            out.push(Value::Null);
        }
    }
    let mut seen = BTreeSet::new();
    out.retain(|v| seen.insert(v.to_string()));
    out.truncate(limit);
    out
}

fn field_combinations(
    program: &Program,
    fields: &Fields,
    literals: &Literals,
    state: &State,
    limit: usize,
) -> Vec<Row> {
    let mut rows = vec![Row::new()];
    for (name, kind) in fields {
        let vals = kind_candidates(program, kind, literals, state, 4);
        let vals = if vals.is_empty() {
            vec![Value::Null]
        } else {
            vals
        };
        let mut next = vec![];
        'outer: for row in &rows {
            for val in &vals {
                let mut r = row.clone();
                r.insert(name.clone(), val.clone());
                next.push(r);
                if next.len() >= limit {
                    break 'outer;
                }
            }
        }
        rows = next;
    }
    rows
}

fn format_typed_value(program: &Program, kind: &Kind, value: &Value) -> String {
    match (kind.inner(), value) {
        (_, Value::Null) => "none".into(),
        (Kind::Named(name), Value::String(variant))
            if matches!(program.types.get(name), Some(Definition::Enum(_))) =>
        {
            format!("{name}.{variant}")
        }
        (Kind::Named(name), Value::Object(map))
            if matches!(program.types.get(name), Some(Definition::Struct(_))) =>
        {
            if let Some(Definition::Struct(fields)) = program.types.get(name) {
                let parts: Vec<String> = fields
                    .iter()
                    .filter_map(|(k, ty)| {
                        let v = map.get(k)?;
                        Some(format!("{k}: {}", format_typed_value(program, ty, v)))
                    })
                    .collect();
                format!("{name} {{ {} }}", parts.join(", "))
            } else {
                written(value)
            }
        }
        (Kind::Vector(inner), Value::Array(items)) => {
            let parts: Vec<String> = items
                .iter()
                .map(|item| format_typed_value(program, inner, item))
                .collect();
            format!("[{}]", parts.join(", "))
        }
        _ => written(value),
    }
}

fn format_fuse_drill(program: &Program, call: &Call, answers: &[Answer], crash: bool) -> String {
    let mut lines = vec![format!("drill \"Hunt found {}\":", call.action)];
    let args: Vec<String> = program.actions[&call.action]
        .params
        .iter()
        .filter_map(|(k, ty)| {
            let v = call.args.get(k)?;
            Some(format_typed_value(program, ty, v))
        })
        .collect();
    lines.push(format!("    start {}({})", call.action, args.join(", ")));
    for ans in answers {
        if ans.request.provider == "approval" {
            if ans.value == Value::Bool(true) {
                lines.push("    approve".into());
            } else {
                lines.push("    reject".into());
            }
        } else if let Some(ty) = program.outputs.get(&ans.request.effect) {
            lines.push(format!(
                "    reply {} {}",
                ans.request.effect,
                format_typed_value(program, ty, &ans.value)
            ));
        }
    }
    if crash {
        lines.push("    crash".into());
    } else {
        lines.push("    expect done".into());
    }
    lines.join("\n")
}
