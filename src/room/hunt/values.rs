//! Values worth typing into a form, taken from the code and the rows.
use crate::{
    language::Kind,
    runtime::{Clock, Field, Row, State, calendar},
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
    /// message, a label or the pattern of a date is never a useful value.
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
                        ("Call", Value::Array(call))
                            if call[0] == "format" || call[0] == "read_date" =>
                        {
                            self.read(&call[1][0], compared);
                        }
                        ("Compare" | "Dated" | "Among" | "Call", _) => self.read(inner, true),
                        _ => self.read(inner, compared),
                    }
                }
            }
            _ => {}
        }
    }
}

/// Today, and the days or minutes around it.
pub(super) fn moments(kind: &Kind, clock: Option<&Clock>) -> Vec<Value> {
    let now = clock.cloned().unwrap_or_else(Clock::fixed).now;
    let Some((day, time)) = now.split_once('T') else {
        return vec![];
    };
    let (start, steps) = match kind {
        Kind::Date => (day, [0, 1, -1, 30, -30]),
        Kind::Time => (&time[..5], [0, 1, -1, 60, -60]),
        _ => (now.as_str(), [0, 1, -1, 1440, -1440]),
    };
    let moved = steps
        .iter()
        .filter_map(|step| calendar::shift(start, *step).ok());
    moved.map(Value::from).collect()
}

/// How a file goes wrong on its way: cut short, or with a line or a cell that
/// isn't there.
fn damaged(text: &str) -> Vec<String> {
    let lines: Vec<_> = text.lines().collect();
    let middle = text.char_indices().nth(text.chars().count() / 2);
    let cells = |line: &&&str| line.contains([';', ',', '\t']);
    let without = lines.iter().rfind(cells).map(|line| {
        let end = line.rfind([';', ',', '\t']).unwrap_or_default();
        text.replacen(*line, &line[..end], 1)
    });
    let mut found = vec![
        lines[..lines.len().saturating_sub(1)].join("\n"),
        text[..middle.map_or(0, |(at, _)| at)].to_owned(),
        lines.join("\n\n"),
    ];
    found.extend(without);
    found
}

/// Put likely values first. `wide` adds everything else worth a try.
pub(super) fn candidates(
    field: &Field,
    near: &Literals,
    far: &Literals,
    files: &[String],
    state: &State,
    wide: bool,
) -> Vec<Value> {
    let mut list: Vec<Value> = field.default.iter().cloned().collect();
    match field.kind.inner() {
        _ if let Some(rows) = &field.choices => {
            list.extend(rows.iter().map(|row| json!(row.value)));
        }
        kind if kind.dated() => {
            let fits = |value: &Value| {
                value.as_str().is_some_and(|text| match kind {
                    Kind::Date => calendar::read_date(text).is_some(),
                    Kind::Time => calendar::read_time(text).is_some(),
                    _ => calendar::read_moment(text).is_some(),
                })
            };
            let texts = near.texts.iter().chain(far.texts.iter().filter(|_| wide));
            list.extend(texts.map(|text| json!(text)).filter(fits));
            list.extend(moments(kind, state.clock.as_ref()));
            if wide {
                let cells = state.values().flat_map(|rows| rows.values().take(6));
                list.extend(cells.flat_map(|row| row.fields.values().filter(|v| fits(v)).cloned()));
            }
        }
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
            // A field that has to be filled in takes no blanks.
            let blank = |value: &Value| value.as_str().is_some_and(|text| text.trim().is_empty());
            let takes = |value: &Value| field.optional || !blank(value);
            list.extend(files.iter().map(|text| json!(text)));
            list.extend(files.iter().flat_map(|text| damaged(text)).map(Value::from));
            list.extend(near.texts.iter().map(|text| json!(text)));
            list.retain(takes);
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
            list.retain(takes);
        }
        _ => list.extend(field.options.iter().map(|name| json!(name))),
    }
    if field.optional {
        let none = match field.kind {
            Kind::Text => json!(""),
            _ => Value::Null,
        };
        // Nobody can enter an empty text where a blank means none.
        list.retain(|value| none == "" || value != "");
        list.insert(list.len().min(1), none);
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
