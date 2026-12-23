//! A chain of shallow helpers or parenthesized operator chains can require
//! a deep evaluation stack even when parsing each part was cheap. Check the
//! selected workflow once, before either pass over the candidate. Normal
//! execution and recovery of installed programs do not pay for this walk.
use crate::language::{Assignments, Expr, Program, Step};
use anyhow::{Result, ensure};
use std::collections::BTreeMap;

const MAX_DEPTH: usize = 64;

pub(super) fn check(program: &Program, action: &str) -> Result<()> {
    Walk {
        program,
        deepest: BTreeMap::new(),
    }
    .block(&program.actions[action].body, 1)
}

struct Walk<'a> {
    program: &'a Program,
    deepest: BTreeMap<&'a str, usize>,
}

impl<'a> Walk<'a> {
    fn call(&mut self, name: &'a str, depth: usize) -> Result<()> {
        let Some(function) = self.program.functions.get(name) else {
            return Ok(()); // A built-in provider needs no Shrapnel call frame.
        };
        // A shared helper need only be revisited when a deeper path reaches it.
        let seen = self.deepest.entry(name).or_default();
        if depth <= *seen {
            return Ok(());
        }
        *seen = depth;
        self.block(&function.body, depth)
    }

    fn args(&mut self, args: &'a Assignments, depth: usize) -> Result<()> {
        for (_, arg) in args {
            self.expr(arg, depth)?;
        }
        Ok(())
    }

    fn block(&mut self, steps: &'a [Step], depth: usize) -> Result<()> {
        ensure!(
            depth <= MAX_DEPTH,
            "Candidate evaluation exceeds {MAX_DEPTH} levels"
        );
        let next = depth + 1;
        for step in steps {
            match step {
                Step::Bind(_, e)
                | Step::Set(_, e)
                | Step::Get(_, _, e)
                | Step::Delete(_, e)
                | Step::Do(e)
                | Step::Say(e)
                | Step::Return(e) => self.expr(e, next)?,
                Step::Require(a, b) => {
                    self.expr(a, next)?;
                    self.expr(b, next)?;
                }
                Step::If(test, yes, no) => {
                    self.expr(test, next)?;
                    self.block(yes, next)?;
                    self.block(no, next)?;
                }
                Step::For(_, list, body) => {
                    self.expr(list, next)?;
                    self.block(body, next)?;
                }
                Step::ForRows(_, _, body) => self.block(body, next)?,
                Step::Each(each) => {
                    let by = each.by.iter().filter_map(|order| order.worked.as_ref());
                    for part in each.filter.iter().chain(&each.limit).chain(by) {
                        self.expr(part, next)?;
                    }
                    self.block(&each.body, next)?;
                }
                Step::Await(_, name, args) => {
                    self.args(args, next)?;
                    self.call(self.program.provider(name), next)?;
                }
                Step::Update(_, key, args) => {
                    self.expr(key, next)?;
                    self.args(args, next)?;
                }
                Step::Insert(_, args) | Step::Added(_, _, args) | Step::Emit(_, args) => {
                    self.args(args, next)?;
                }
                Step::Fuse(name, _) => self.block(&self.program.fuses[name].body, next)?,
                Step::Fail(_) | Step::Break | Step::Continue | Step::Render(_) => {}
            }
        }
        Ok(())
    }

    fn expr(&mut self, expr: &'a Expr, depth: usize) -> Result<()> {
        ensure!(
            depth <= MAX_DEPTH,
            "Candidate evaluation exceeds {MAX_DEPTH} levels"
        );
        let next = depth + 1;
        match expr {
            Expr::Value(_) | Expr::Ref(_) | Expr::Sum(..) | Expr::Count(_, None) => {}
            Expr::Not(x)
            | Expr::Len(x)
            | Expr::Grouped(x)
            | Expr::Part(x, _)
            | Expr::Named(x, _)
            | Expr::Got(_, x, _)
            | Expr::Count(_, Some((_, x))) => self.expr(x, next)?,
            Expr::Compare(a, _, b)
            | Expr::Logic(a, _, b)
            | Expr::Binary(a, _, b)
            | Expr::Dated(a, _, b)
            | Expr::Item(a, b)
            | Expr::Otherwise(a, b)
            | Expr::Range(a, b)
            | Expr::Join(a, b) => {
                self.expr(a, next)?;
                self.expr(b, next)?;
            }
            Expr::ReplaceOnce(a, b, c) => {
                self.expr(a, next)?;
                self.expr(b, next)?;
                self.expr(c, next)?;
            }
            Expr::Among(_, _, filters) | Expr::Extreme(_, _, _, filters) => {
                for filter in filters {
                    self.expr(&filter.value, next)?;
                }
            }
            Expr::List(items) | Expr::Template(items) | Expr::Call(_, items) => {
                for item in items {
                    self.expr(item, next)?;
                }
            }
            Expr::Record(args) | Expr::Insert(_, args) => self.args(args, next)?,
            Expr::Invoke(name, args) => {
                self.args(args, next)?;
                self.call(name, next)?;
            }
        }
        Ok(())
    }
}
