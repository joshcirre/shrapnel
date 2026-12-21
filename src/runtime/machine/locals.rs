//! A stack of immutable bindings. Names are borrowed from the compiled
//! program. Popping a scope never clones the values in its parent.
use super::{Record, Row, Value};
use anyhow::{Context, Result};
use std::collections::HashMap;

/// A row binding holds the exact version seen by `get`. It shares fields
/// with the table until a write, even when only one column is read.
pub(in crate::runtime) enum Local {
    Value(Value),
    Record(Record),
}

#[derive(Default)]
pub(in crate::runtime) struct Locals<'program, 'input> {
    args: Option<&'input Row>,
    bindings: Vec<(&'program str, Local)>,
    index: Option<HashMap<&'program str, usize>>,
}

impl<'program, 'input> Locals<'program, 'input> {
    pub(super) fn with_args(args: &'input Row) -> Self {
        Self {
            args: Some(args),
            ..Default::default()
        }
    }

    pub(super) fn len(&self) -> usize {
        self.bindings.len()
    }

    pub(super) fn bind(&mut self, name: &'program str, value: Local) {
        // Most scopes have only a few locals. Build an index once for large
        // generated programs so repeated reads don't scan an unbounded stack.
        const LINEAR_LIMIT: usize = 64;
        let slot = self.bindings.len();
        if slot == LINEAR_LIMIT && self.index.is_none() {
            self.index = Some(
                self.bindings
                    .iter()
                    .enumerate()
                    .map(|(n, (key, _))| (*key, n))
                    .collect(),
            );
        }
        if let Some(index) = &mut self.index {
            index.insert(name, slot);
        }
        self.bindings.push((name, value));
    }

    pub(super) fn truncate(&mut self, mark: usize) {
        if let Some(index) = &mut self.index {
            for (name, _) in &self.bindings[mark..] {
                index.remove(name);
            }
        }
        self.bindings.truncate(mark);
    }

    fn find(&self, name: &str) -> Option<&Local> {
        if let Some(index) = &self.index {
            return index.get(name).map(|&slot| &self.bindings[slot].1);
        }
        self.bindings
            .iter()
            .rev()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value)
    }

    /// Everything in scope by name, to show next to an error.
    pub(in crate::runtime) fn all(&self) -> Row {
        let mut found = self.args.cloned().unwrap_or_default();
        for (name, local) in &self.bindings {
            let value = match local {
                Local::Value(value) => value.clone(),
                Local::Record(record) => serde_json::json!(record.fields),
            };
            found.insert((*name).to_owned(), value);
        }
        found
    }

    pub(super) fn read(&self, key: &str) -> Result<Value> {
        let mut path = key.split('.');
        let root = path.next().context("Missing name")?;
        let mut value = match self.find(root) {
            Some(Local::Value(value)) => value,
            Some(Local::Record(record)) => {
                let field = path.next().with_context(|| format!("Missing {key}"))?;
                if field == "$revision" {
                    return Ok(record.version.into());
                }
                record
                    .fields
                    .get(field)
                    .with_context(|| format!("Missing {key}"))?
            }
            None => {
                // A scenario can bind a whole path such as "draft.name".
                // Find the longest argument prefix before walking into it.
                let args = self.args.with_context(|| format!("Missing {key}"))?;
                let mut prefix = key;
                loop {
                    if let Some(value) = args.get(prefix) {
                        if prefix.len() == key.len() {
                            return Ok(value.clone());
                        }
                        path = key[prefix.len() + 1..].split('.');
                        break value;
                    }
                    prefix = prefix
                        .rsplit_once('.')
                        .with_context(|| format!("Missing {key}"))?
                        .0;
                }
            }
        };
        for part in path {
            value = value.get(part).context("Missing field")?;
        }
        Ok(value.clone())
    }
}
