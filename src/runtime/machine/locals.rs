//! A stack of immutable bindings. Names are borrowed from the compiled
//! program. Popping a scope never clones the values in its parent.
use super::{Name, Record, Row, Value, json, same, tag};
use anyhow::{Context, Result};
use std::{borrow::Cow, collections::HashMap};

/// A row binding holds the exact version seen by `get`. It shares fields
/// with the table until a write, even when only one column is read.
pub(in crate::runtime) enum Local {
    Value(Value),
    Record(Record),
}

struct Binding<'program> {
    /// Nothing once there is an index.
    tag: u64,
    name: &'program str,
    local: Local,
    /// What its value weighs, once more was put at the end of it.
    weight: u64,
}

#[derive(Default)]
pub(in crate::runtime) struct Locals<'program, 'input> {
    args: Option<&'input Row>,
    bindings: Vec<Binding<'program>>,
    index: Option<HashMap<&'program str, usize>>,
}

impl<'program, 'input> Locals<'program, 'input> {
    pub(super) fn with_args(args: &'input Row) -> Self {
        Self {
            args: Some(args),
            ..Default::default()
        }
    }

    /// For a function or a component that takes so many.
    pub(super) fn with_room(count: usize) -> Self {
        Self {
            bindings: Vec::with_capacity(count + 4),
            ..Default::default()
        }
    }

    pub(super) fn len(&self) -> usize {
        self.bindings.len()
    }

    pub(super) fn bind(&mut self, name: &'program str, local: Local) {
        // Most scopes have only a few locals. Build an index once for large
        // generated programs so repeated reads don't scan an unbounded stack.
        const LINEAR_LIMIT: usize = 64;
        let slot = self.bindings.len();
        if slot == LINEAR_LIMIT && self.index.is_none() {
            self.index = Some(
                self.bindings
                    .iter()
                    .enumerate()
                    .map(|(n, binding)| (binding.name, n))
                    .collect(),
            );
        }
        let tag = match &mut self.index {
            Some(index) => {
                index.insert(name, slot);
                0
            }
            None => tag(name),
        };
        self.bindings.push(Binding {
            tag,
            name,
            local,
            weight: 0,
        });
    }

    /// Give a `var` another value, in whichever block it was declared.
    pub(super) fn set(&mut self, name: &str, value: Value) -> Result<()> {
        let slot = self.slot((tag(name), name));
        let slot = slot.with_context(|| format!("Missing {name}"))?;
        let binding = &mut self.bindings[slot];
        (binding.local, binding.weight) = (Local::Value(value), 0);
        Ok(())
    }

    /// The text or the list that a `var` holds, to put more at its end.
    pub(super) fn end(&mut self, name: &str) -> Option<(&mut Value, &mut u64)> {
        let slot = self.slot((tag(name), name))?;
        let binding = &mut self.bindings[slot];
        match &mut binding.local {
            Local::Value(value @ (Value::String(_) | Value::Array(_))) => {
                Some((value, &mut binding.weight))
            }
            _ => None,
        }
    }

    pub(super) fn truncate(&mut self, mark: usize) {
        if let Some(index) = &mut self.index {
            for binding in &self.bindings[mark..] {
                index.remove(binding.name);
            }
        }
        self.bindings.truncate(mark);
    }

    /// Where a name is, next to its tag.
    fn slot(&self, name: (u64, &str)) -> Option<usize> {
        if let Some(index) = &self.index {
            return index.get(name.1).copied();
        }
        let mut bindings = self.bindings.iter();
        bindings.rposition(|binding| same((binding.tag, binding.name), name))
    }

    /// The value that was bound when there were this many.
    pub(super) fn value(&self, slot: usize) -> Option<&Value> {
        match &self.bindings.get(slot)?.local {
            Local::Value(value) => Some(value),
            Local::Record(_) => None,
        }
    }

    fn find(&self, name: (u64, &str)) -> Option<&Local> {
        self.slot(name).map(|slot| &self.bindings[slot].local)
    }

    /// The row with this name, to pass it on as it is.
    pub(super) fn row(&self, name: &Name) -> Option<&Record> {
        match self.find(name.root()) {
            Some(Local::Record(record)) if name.column().is_none() => Some(record),
            _ => None,
        }
    }

    /// Everything in scope by name, to show next to an error.
    pub(in crate::runtime) fn all(&self) -> Row {
        self.named(|record| json!(record.fields))
    }

    /// What a function got to work with, to ask it again later.
    pub(super) fn passed(&self) -> Row {
        self.named(|record| {
            let mut fields = json!(record.fields);
            fields["$revision"] = record.version.into();
            fields
        })
    }

    fn named(&self, row: impl Fn(&Record) -> Value) -> Row {
        let mut found = self.args.cloned().unwrap_or_default();
        for Binding { name, local, .. } in &self.bindings {
            let value = match local {
                Local::Value(value) => value.clone(),
                Local::Record(record) => row(record),
            };
            found.insert((*name).to_owned(), value);
        }
        found
    }

    /// Without a copy, since a list can be long.
    pub(super) fn borrow(&self, name: &Name) -> Result<Cow<'_, Value>> {
        let missing = || format!("Missing {name}");
        match self.find(name.root()) {
            Some(Local::Value(value)) => within(value, name.after(1)),
            Some(Local::Record(record)) => {
                let (tag, column) = name.column().with_context(missing)?;
                if column == "$revision" {
                    return Ok(Cow::Owned(record.version.into()));
                }
                let cell = record.fields.find(tag, column).with_context(missing)?;
                within(cell, name.after(2))
            }
            None => {
                // A scenario can bind a whole path such as "draft.name".
                // Find the longest argument prefix before walking into it.
                let args = self.args.with_context(missing)?;
                let mut prefix: &str = name;
                loop {
                    if let Some(value) = args.get(prefix) {
                        return within(value, name.get(prefix.len() + 1..));
                    }
                    prefix = prefix.rsplit_once('.').with_context(missing)?.0;
                }
            }
        }
    }
}

fn within<'v>(value: &'v Value, path: Option<&str>) -> Result<Cow<'v, Value>> {
    let Some(path) = path else {
        return Ok(Cow::Borrowed(value));
    };
    let mut names = path.split('.');
    let part = names.try_fold(value, |part, name| part.get(name));
    part.map(Cow::Borrowed).context("Missing field")
}
