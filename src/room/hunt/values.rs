//! Values worth typing into a form, taken from the code and the rows.
use crate::{
    language::Kind,
    runtime::{Field, Row, State},
};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashSet};

#[derive(Default)]
pub(super) struct Literals {
    pub(super) ints: BTreeSet<i64>,
    pub(super) texts: BTreeSet<String>,
}

impl Literals {
    /// Numbers anywhere and text that is compared with something. A refusal
    /// message or a label is never a useful value.
    pub(super) fn read(&mut self, code: &Value, compared: bool) {
        match code {
            Value::Array(items) => items.iter().for_each(|item| self.read(item, compared)),
            Value::Object(map) => {
                for (key, inner) in map {
                    match (key.as_str(), inner) {
                        ("Value", Value::Number(number)) => self.ints.extend(number.as_i64()),
                        ("Value", Value::String(text)) if compared => {
                            self.texts.insert(text.clone());
                        }
                        ("Require", Value::Array(parts)) => {
                            parts.first().into_iter().for_each(|c| self.read(c, false));
                        }
                        ("Compare", _) => self.read(inner, true),
                        _ => self.read(inner, compared),
                    }
                }
            }
            _ => {}
        }
    }
}

/// Put likely values first. `wide` adds everything else worth a try.
pub(super) fn candidates(
    field: &Field,
    near: &Literals,
    far: &Literals,
    state: &State,
    wide: bool,
) -> Vec<Value> {
    let mut list: Vec<Value> = field.default.iter().cloned().collect();
    match &field.kind {
        Kind::Int => {
            let default = field.default.as_ref().and_then(Value::as_i64);
            let mut ints = vec![];
            if default.is_none() {
                ints.push(1);
            }
            for n in &near.ints {
                ints.extend([n + 1, *n, n - 1]);
            }
            ints.extend(default.iter().flat_map(|n| [n + 1, n - 1]));
            if wide {
                ints.extend([0, 1, -1]);
                for n in &far.ints {
                    ints.extend([*n, n + 1, n - 1]);
                }
                let cells = state.values().flat_map(|rows| rows.values().take(6));
                ints.extend(
                    cells
                        .flat_map(|row| row.fields.values().filter_map(Value::as_i64))
                        .flat_map(|n| [n, n + 1]),
                );
            }
            list.extend(ints.into_iter().map(Value::from));
        }
        Kind::Bool => list.extend([Value::Bool(true), Value::Bool(false)]),
        Kind::Text => {
            list.extend(near.texts.iter().map(|text| json!(text)));
            if wide || list.is_empty() {
                list.extend(far.texts.iter().map(|text| json!(text)));
                list.push(json!("A note"));
            }
            if wide {
                // A code or a name that a row already holds.
                let cells = state.values().flat_map(|rows| rows.values().take(6));
                let text = |cell: &&Value| cell.is_string();
                list.extend(cells.flat_map(|row| row.fields.values().filter(text).cloned()));
            }
        }
        _ => list.extend(field.options.iter().map(|name| json!(name))),
    }
    let mut seen = HashSet::new();
    list.retain(|value| seen.insert(value.to_string()));
    list.truncate(if wide { 40 } else { 12 });
    list
}

/// Combine fields, nearest to the first suggestion of each one first.
pub(super) fn combine(fields: &[Field], options: &[Vec<Value>], most: usize) -> Vec<(usize, Row)> {
    let furthest = options
        .iter()
        .map(|list| list.len().saturating_sub(1))
        .sum();
    let mut rows = vec![];
    for distance in 0..=furthest {
        let mut partial = vec![(0, Row::new())];
        for (index, (field, list)) in fields.iter().zip(options).enumerate() {
            let last = index + 1 == fields.len();
            partial = partial
                .iter()
                .flat_map(|(used, row)| {
                    list.iter()
                        .enumerate()
                        .filter(move |(i, _)| {
                            used + i <= distance && (!last || used + i == distance)
                        })
                        .map(move |(i, value)| {
                            let mut row = row.clone();
                            row.insert(field.name.clone(), value.clone());
                            (used + i, row)
                        })
                })
                .take(most * 4)
                .collect();
        }
        rows.extend(partial.into_iter().map(|(_, row)| (distance, row)));
        if rows.len() >= most || fields.is_empty() {
            break;
        }
    }
    rows.truncate(most);
    rows
}
