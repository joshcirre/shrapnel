//! Optional, source-mapped references from the same parser that type-checks
//! the workspace. No source metadata becomes part of a program fingerprint.
use super::{Bundle, Location, Parser, Program, SourceKind, parse};
use anyhow::Result;
use serde::Serialize;

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Operation {
    Get,
    Count,
    Sum,
    Min,
    Max,
    Find,
    Scan,
    Insert,
    Update,
    Delete,
    Await,
    Emit,
    Call,
    Render,
    Offer,
    Choose,
}

#[derive(Debug, Serialize)]
pub struct Reference {
    pub op: Operation,
    pub target: String,
    pub location: Location,
}

#[derive(Debug, Serialize)]
pub struct Declaration {
    pub kind: &'static str,
    pub name: String,
    pub location: Location,
    pub references: Vec<Reference>,
    /// The line of every statement in the body, outer ones first.
    #[serde(skip)]
    pub steps: Vec<usize>,
}

#[derive(Default)]
pub(super) struct Index {
    items: Vec<Declaration>,
    sites: Vec<(usize, Reference)>,
    steps: Vec<(usize, usize)>,
}

impl Bundle {
    /// Return executable declarations and their resolved references in source order.
    pub fn index(&self) -> Result<(Program, Vec<Declaration>)> {
        let mut index = Index::default();
        let program = parse(
            self.source(),
            self.origin(),
            SourceKind::Application,
            Some(&mut index),
        )?;
        Ok((program, index.items))
    }
}

/// Declarations of an expanded program, such as one stored in a session.
#[cfg(feature = "native")]
pub(crate) fn outline(source: &str) -> Result<Vec<Declaration>> {
    let mut index = Index::default();
    parse(
        source,
        (&[], None),
        SourceKind::Application,
        Some(&mut index),
    )?;
    Ok(index.items)
}

impl Index {
    pub(super) fn remap(&mut self, locate: impl Fn(usize, usize) -> Location) {
        for item in &mut self.items {
            for location in std::iter::once(&mut item.location)
                .chain(item.references.iter_mut().map(|site| &mut site.location))
            {
                *location = locate(location.line, location.column);
            }
        }
    }
}

impl Parser<'_> {
    pub(super) fn site(&mut self, start: usize, op: Operation, target: &str) {
        if let Some(index) = &mut self.index {
            let (line, _, column) = self.words[start];
            index.sites.push((
                self.inside.unwrap_or(start),
                Reference {
                    op,
                    target: target.to_owned(),
                    location: Location {
                        file: None,
                        line,
                        column,
                    },
                },
            ));
        }
    }

    /// How many places there are by now, to go back to with `forget`.
    pub(super) fn sites(&self) -> usize {
        self.index.as_ref().map_or(0, |index| index.sites.len())
    }

    pub(super) fn forget(&mut self, sites: usize) {
        if let Some(index) = &mut self.index {
            index.sites.truncate(sites);
        }
    }

    pub(super) fn statement(&mut self, start: usize) {
        if let Some(index) = &mut self.index {
            index.steps.push((start, self.words[start].0));
        }
    }

    // Called once at the end of a complete body. Nested calls can finish
    // before their enclosing expression, so restore lexical order here.
    pub(super) fn declaration(&mut self, start: usize, kind: &'static str, name: &str) {
        if let Some(index) = &mut self.index {
            let (line, _, column) = self.words[start];
            index.sites.sort_by_key(|(position, _)| *position);
            let references = index
                .sites
                .drain(..)
                .filter_map(|(position, site)| (position >= start).then_some(site))
                .collect();
            let steps = index
                .steps
                .drain(..)
                .filter_map(|(position, line)| (position >= start).then_some(line))
                .collect();
            index.items.push(Declaration {
                steps,
                kind,
                name: name.to_owned(),
                location: Location {
                    file: None,
                    line,
                    column,
                },
                references,
            });
        }
    }
}
