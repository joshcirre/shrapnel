//! Point at changed rules that a recorded history says nothing about. A replay
//! that finds no difference proves little if it never reached the new code.
mod spell;

use super::*;
use crate::{
    language::{
        Display, Expr, Step,
        index::{Declaration, outline},
    },
    runtime::{Halt, Tally},
};

struct Rule<'a> {
    step: &'a Step,
    /// The statement alone, with its place in the enclosing branches.
    shape: String,
    line: usize,
    depth: usize,
}

/// Statements of one declaration in source order, outer ones first.
struct Body<'a> {
    title: String,
    /// Where it is declared.
    line: usize,
    rules: Vec<Rule<'a>>,
}

fn bodies(display: &Display) -> Vec<(&'static str, &[Step])> {
    match display {
        Display::Audience(_, body)
        | Display::Group(_, _, body)
        | Display::Section(_, body)
        | Display::Table(_, body)
        | Display::Row(_, _, body)
        | Display::Named(_, _, body)
        | Display::Save { body, .. } => vec![("in", body)],
        Display::Copy(..)
        | Display::Link(..)
        | Display::Address(..)
        | Display::Image(..)
        | Display::Rule
        | Display::Fact(..)
        | Display::Evidence(..)
        | Display::Metric(..)
        | Display::Amount { .. }
        | Display::Bar { .. }
        | Display::Clip(..)
        | Display::Notify(_)
        | Display::Button { .. }
        | Display::Use(..) => vec![],
    }
}

/// Lines are paired with statements by their order alone, so a body that is
/// missing here would shift every later one. A new statement has to be named.
pub(super) fn nested(step: &Step) -> Vec<(&'static str, &[Step])> {
    match step {
        Step::If(_, yes, no) => vec![("then", yes), ("else", no)],
        Step::For(_, _, body) | Step::ForRows(_, _, body) => vec![("each", body)],
        Step::Each(each) => vec![("each", &each.body)],
        Step::Render(display) => bodies(display),
        Step::Bind(..)
        | Step::Set(..)
        | Step::Fail(_)
        | Step::Return(_)
        | Step::Break
        | Step::Continue
        | Step::Await(..)
        | Step::Get(..)
        | Step::Require(..)
        | Step::Update(..)
        | Step::Insert(..)
        | Step::Added(..)
        | Step::Delete(..)
        | Step::Emit(..)
        | Step::Do(_)
        | Step::Say(_)
        | Step::Fuse(..) => vec![],
    }
}

fn shape(step: &Step, place: &str) -> Result<String> {
    let own = match step {
        Step::If(condition, _, _) => json!(["if", condition]),
        Step::For(name, items, _) => json!(["for", name, items]),
        Step::ForRows(name, table, _) => json!(["rows", name, table]),
        Step::Each(it) => json!(["rows", it.name, it.table, it.filter, it.by, it.limit]),
        Step::Render(display) => match display.as_ref() {
            Display::Audience(channel, _) => json!(["audience", channel]),
            Display::Group(kind, tone, _) => json!(["group", kind, tone]),
            Display::Section(id, _) => json!(["section", id]),
            Display::Named(kind, name, _) => json!([kind, name]),
            Display::Save {
                label,
                name,
                semicolon,
                ..
            } => json!(["save", label, name, semicolon]),
            Display::Table(columns, _) => json!(["table", columns]),
            Display::Row(cells, tone, _) => json!(["row", cells, tone]),
            other => json!(other),
        },
        other => json!(other),
    };
    Ok(format!("{place}{}", serde_json::to_string(&own)?))
}

fn flatten<'a>(
    steps: &'a [Step],
    place: &str,
    depth: usize,
    lines: &mut impl Iterator<Item = usize>,
    rules: &mut Vec<Rule<'a>>,
) -> Result<()> {
    for step in steps {
        rules.push(Rule {
            step,
            shape: shape(step, place)?,
            line: lines.next().unwrap_or_default(),
            depth,
        });
        for (branch, body) in nested(step) {
            flatten(body, &format!("{place}{branch}/"), depth + 1, lines, rules)?;
        }
    }
    Ok(())
}

impl Program {
    fn bodies(&self) -> Result<BTreeMap<(&'static str, String), Body<'_>>> {
        let mut found = BTreeMap::new();
        for item in outline(&self.source)? {
            let Declaration {
                kind,
                name,
                steps,
                location,
                ..
            } = item;
            let (class, layout, body) = match kind {
                "fn" => ("fn", "fn", &self.functions[&name].body),
                "component" => ("component", "component", &self.components[&name].body),
                "workflow" => {
                    let body = match self.fuses.get(&name) {
                        Some(fuse) => &fuse.body,
                        None => &self.actions[&name].body,
                    };
                    ("action", "fuse", body)
                }
                "proposal" => ("action", "draft", &self.actions[&name].body),
                "action" => ("action", "spark", &self.actions[&name].body),
                "screen" => {
                    let Some(screen) = &self.screen else {
                        continue;
                    };
                    ("screen", "page", &screen.body)
                }
                _ => continue,
            };
            let mut rules = vec![];
            let written = steps.len();
            flatten(body, "", 0, &mut steps.into_iter(), &mut rules)?;
            debug_assert_eq!(rules.len(), written, "{kind} {name} has a line too many");
            let word = if self.uses_layout { layout } else { kind };
            // There is one page. A new title is not a new page.
            let key = if class == "screen" {
                String::new()
            } else {
                name.clone()
            };
            let title = format!("{word} {name}");
            let line = location.line;
            found.insert((class, key), Body { title, line, rules });
        }
        Ok(found)
    }

    pub(super) fn cited(&self, steps: &[usize]) -> Result<Vec<Value>> {
        let stops = self.stops(steps)?.into_iter();
        Ok(stops.map(|(title, line)| self.cite(&title, line)).collect())
    }

    /// The same as lines of the whole program, the innermost first.
    pub(super) fn stops(&self, steps: &[usize]) -> Result<Vec<(String, usize)>> {
        let bodies = self.bodies()?;
        let mut lines = BTreeMap::new();
        for body in bodies.values() {
            for rule in &body.rules {
                lines.insert(std::ptr::from_ref(rule.step) as usize, (body, rule.line));
            }
        }
        let found = steps.iter().filter_map(|step| lines.get(step));
        Ok(found
            .map(|(body, line)| (body.title.clone(), *line))
            .collect())
    }

    fn line(&self, line: usize) -> String {
        self.source
            .lines()
            .nth(line.saturating_sub(1))
            .unwrap_or_default()
            .trim()
            .to_owned()
    }

    /// One line of the program for a report. A customer's version is two
    /// files, so say which one it is in.
    fn cite(&self, title: &str, line: usize) -> Value {
        let mut item = json!({"in":title,"line":line,"code":self.line(line)});
        let place = line.checked_sub(1).and_then(|at| self.lines.get(at));
        if let Some((file, original)) = place {
            item["file"] = json!(file);
            item["line"] = json!(original);
        }
        item
    }
}

impl App {
    /// Where something stopped: the statement, then one line for each call
    /// that led there.
    pub(super) fn place(&self, halt: &Halt) -> Result<Vec<Value>> {
        let mut found = self.program.cited(&halt.steps)?;
        found.dedup_by(|next, last| next["in"] == last["in"]);
        Ok(found)
    }

    /// The code of every statement it was in. Line numbers move when somebody
    /// edits the program, so this leaves them out.
    pub(super) fn trail(&self, halt: &Halt) -> Result<Vec<(Value, Value)>> {
        let each = self.program.cited(&halt.steps)?.into_iter();
        Ok(each
            .map(|mut at| (at["in"].take(), at["code"].take()))
            .collect())
    }

    fn tally(&self, step: &Step) -> Tally {
        self.trace
            .as_ref()
            .map(|trace| trace.step(step))
            .unwrap_or_default()
    }
}

/// Statements present on the right but not the left, by longest common order.
fn added(left: &[Rule<'_>], right: &[Rule<'_>]) -> Vec<usize> {
    let mut best = vec![vec![0_u32; right.len() + 1]; left.len() + 1];
    for (i, a) in left.iter().enumerate().rev() {
        for (j, b) in right.iter().enumerate().rev() {
            best[i][j] = if a.shape == b.shape {
                best[i + 1][j + 1] + 1
            } else {
                best[i + 1][j].max(best[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut fresh = vec![];
    while j < right.len() {
        if i < left.len() && left[i].shape == right[j].shape {
            i += 1;
            j += 1;
        } else if i < left.len() && best[i + 1][j] >= best[i][j + 1] {
            i += 1;
        } else {
            fresh.push(j);
            j += 1;
        }
    }
    fresh
}

fn condition(step: &Step) -> Option<&Expr> {
    match step {
        Step::Require(condition, _) | Step::If(condition, _, _) => Some(condition),
        Step::Each(each) => each.filter.as_ref(),
        _ => None,
    }
}

/// The parts joined by `and` and `or`, in reading order.
fn parts(condition: &Expr) -> Vec<&Expr> {
    match condition {
        Expr::Logic(left, _, right) => [parts(left), parts(right)].concat(),
        other => vec![other],
    }
}

fn one_way(step: &Step, tally: Tally) -> Option<&'static str> {
    if tally.runs == 0 {
        return Some("never ran");
    }
    condition(step)?;
    let (no, yes) = match step {
        Step::Require(..) => ("always refused", "never refused anyone"),
        Step::Each(_) => ("never found a row", "never left a row out"),
        _ => ("always false", "always true"),
    };
    match (tally.yes, tally.no) {
        (0, _) => Some(no),
        (_, 0) => Some(yes),
        _ => None,
    }
}

fn same(left: &Body<'_>, right: &Body<'_>) -> bool {
    left.rules
        .iter()
        .map(|rule| &rule.shape)
        .eq(right.rules.iter().map(|rule| &rule.shape))
}

/// What a change could affect, for a search to begin with.
pub(super) struct Changes {
    /// Every statement that is new or gone.
    pub code: Vec<Value>,
    actions: Names,
}

impl Changes {
    /// Whether this action changed or uses a function that did.
    pub fn touches(&self, action: &str) -> bool {
        self.actions.contains(action)
    }
}

pub(super) fn calls(code: &Value, found: &mut Names) {
    match code {
        Value::Array(items) => items.iter().for_each(|item| calls(item, found)),
        Value::Object(map) => {
            for (key, inner) in map {
                if key == "Invoke" {
                    found.extend(inner[0].as_str().map(str::to_owned));
                }
                calls(inner, found);
            }
        }
        _ => {}
    }
}

/// Every statement of a program, with any nested ones inside it.
pub(super) fn every_statement(app: &App) -> Result<Vec<Value>> {
    let bodies = app.program.bodies()?;
    let rules = bodies.values().flat_map(|body| &body.rules);
    Ok(rules.map(|rule| json!(rule.step)).collect())
}

/// Add whatever uses one of these, also by way of another function.
fn callers(bodies: &[&BTreeMap<(&'static str, String), Body<'_>>], reached: &mut Names) {
    loop {
        let known = reached.len();
        for (key, body) in bodies.iter().copied().flatten() {
            let mut used = Names::new();
            for rule in &body.rules {
                calls(&json!(rule.step), &mut used);
            }
            if !used.is_disjoint(reached) {
                reached.insert(key.1.clone());
            }
        }
        if reached.len() == known {
            return;
        }
    }
}

/// Actions and functions that do something else for somebody else.
pub(super) fn personal(app: &App) -> Result<Names> {
    let bodies = app.program.bodies()?;
    let asks = |rule: &Rule<'_>| json!(rule.step).to_string().contains(ASKS);
    let asking = bodies
        .iter()
        .filter(|(_, body)| body.rules.iter().any(asks));
    let mut found = asking.map(|(key, _)| key.1.clone()).collect();
    callers(&[&bodies], &mut found);
    Ok(found)
}

/// `me()` in the code that `every_statement` gives.
const ASKS: &str = r#"{"Call":["me",[]]}"#;

pub(super) fn changes(from: &App, to: &App) -> Result<Changes> {
    let (old, new) = (from.program.bodies()?, to.program.bodies()?);
    let mut code = vec![];
    let mut reached = Names::new();
    for key in old
        .keys()
        .chain(new.keys())
        .collect::<std::collections::BTreeSet<_>>()
    {
        let side = |bodies: &'_ BTreeMap<_, Body<'_>>| -> Vec<String> {
            let body: Option<&Body<'_>> = bodies.get(key);
            body.map(|body| body.rules.iter().map(|rule| rule.shape.clone()).collect())
                .unwrap_or_default()
        };
        if side(&old) == side(&new) {
            continue;
        }
        reached.insert(key.1.clone());
        let before = old.get(key).map_or(&[][..], |body| &body.rules);
        let after = new.get(key).map_or(&[][..], |body| &body.rules);
        code.extend(
            added(before, after)
                .into_iter()
                .map(|i| json!(after[i].step)),
        );
        code.extend(
            added(after, before)
                .into_iter()
                .map(|i| json!(before[i].step)),
        );
    }
    // A caller of a changed function can change without a new line of its own.
    callers(&[&old, &new], &mut reached);
    Ok(Changes {
        code,
        actions: reached,
    })
}

/// Functions in both programs whose body changed. Their inputs and result must
/// match, so that one set of recorded arguments can be put to both. The rows
/// are those of the new program, so the old one has to find its columns there.
pub(super) fn changed_functions(from: &App, to: &App) -> Result<Names> {
    let (old, new) = (from.program.bodies()?, to.program.bodies()?);
    let reads = |need: &String| {
        let table = need.rsplit_once('.').map_or("", |(table, _)| table);
        let now = to.program.tables.get(table);
        let was = from.program.tables.get(table).into_iter().flatten();
        was.into_iter()
            .all(|it| now.is_some_and(|now| now.contains(it)))
    };
    Ok(new
        .iter()
        .filter(|((class, name), body)| {
            *class == "fn"
                && old
                    .get(&("fn", name.clone()))
                    .is_some_and(|before| !same(before, body))
                && {
                    let (a, b) = (&from.program.functions[name], &to.program.functions[name]);
                    a.params == b.params && a.output == b.output && a.needs.iter().all(reads)
                }
        })
        .map(|((_, name), _)| name.clone())
        .collect())
}

/// Whether a function left the same rows behind in both programs.
fn alike(a: &State, b: &State) -> bool {
    let same = |a: &Table, b: &Table| {
        let mut both = a.values().zip(b.values());
        a.ptr_eq(b) || a.size() == b.size() && both.all(|(a, b)| a.fields == b.fields)
    };
    let mut tables = a.iter();
    tables.all(|(name, rows)| b.get(name).is_some_and(|other| same(rows, other)))
}

/// Changed code the replay never reached, or only ever saw go one way.
pub(super) fn untested(from: &App, to: &App) -> Result<Vec<Value>> {
    let (old, new) = (from.program.bodies()?, to.program.bodies()?);
    let mut gaps = vec![];
    for (key, body) in &new {
        let before = old.get(key).map_or(&[][..], |body| &body.rules);
        let fresh = added(before, &body.rules);
        // Put every recorded call to both versions. Code that ran and still
        // gave the same answer each time has not been tried either.
        if key.0 == "fn"
            && let Some(trace) = to.trace.as_ref()
        {
            let calls = trace.calls(&key.1);
            let differ = calls.iter().any(|call| {
                let ask = |app: &App| {
                    app.program
                        .answer(&key.1, &call.args, &call.state, (&app.grants, "web"), None)
                        .map_err(|error| format!("{error:#}"))
                };
                match (ask(from), ask(to)) {
                    (Ok((a, before, says)), Ok((b, after, said))) => {
                        a != b || says != said || !alike(&before, &after)
                    }
                    (a, b) => a.err() != b.err(),
                }
            });
            if !calls.is_empty() && !differ {
                let line = fresh
                    .first()
                    .map_or(body.line, |index| body.rules[*index].line);
                let mut gap = to.program.cite(&body.title, line);
                gap["seen"] = json!(match to.program.functions[&key.1].writes {
                    true => "did the same as before every time",
                    false => "same answer as before every time",
                });
                gap["calls"] = json!(calls.len());
                gaps.push(gap);
                continue;
            }
        }
        let Some(first) = fresh.first() else { continue };
        if body.rules.iter().all(|rule| to.tally(rule.step).runs == 0) {
            let mut gap = to.program.cite(&body.title, body.rules[*first].line);
            gap["seen"] = json!("never ran");
            gap["changes"] = json!(fresh.len());
            gaps.push(gap);
            continue;
        }
        let known: std::collections::BTreeSet<_> = before
            .iter()
            .filter_map(|rule| condition(rule.step))
            .flat_map(parts)
            .filter_map(|part| serde_json::to_string(part).ok())
            .collect();
        // A statement inside a reported branch adds nothing to the report.
        let mut covered: Option<usize> = None;
        for (index, rule) in body.rules.iter().enumerate() {
            if covered.is_some_and(|depth| rule.depth > depth) {
                continue;
            }
            covered = None;
            if !fresh.contains(&index) {
                continue;
            }
            let mut report = |seen: String| {
                let mut gap = to.program.cite(&body.title, rule.line);
                gap["seen"] = json!(seen);
                gaps.push(gap);
            };
            if let Some(seen) = one_way(rule.step, to.tally(rule.step)) {
                covered = Some(rule.depth);
                report(seen.into());
                continue;
            }
            let Some(parts) = condition(rule.step)
                .map(parts)
                .filter(|parts| parts.len() > 1)
            else {
                continue;
            };
            for part in parts {
                if known.contains(&serde_json::to_string(part)?) {
                    continue;
                }
                let tally = to
                    .trace
                    .as_ref()
                    .map(|trace| trace.part(part))
                    .unwrap_or_default();
                let seen = match (tally.runs, tally.yes, tally.no) {
                    (0, _, _) => "never checked",
                    (_, 0, _) => "always false",
                    (_, _, 0) => "always true",
                    _ => continue,
                };
                report(format!("`{}` was {seen}", spell::spell(&to.program, part)));
            }
        }
    }
    Ok(gaps)
}

/// Rules and branches in a single program that `hunt` never reached or only saw go one way.
pub(super) fn untested_alone(app: &App) -> Result<Vec<Value>> {
    let bodies = app.program.bodies()?;
    let mut gaps = vec![];
    for body in bodies.values() {
        for rule in &body.rules {
            if matches!(rule.step, Step::Require(..) | Step::Fail(_)) {
                let tally = app.tally(rule.step);
                if let Some(seen) = one_way(rule.step, tally) {
                    let mut gap = app.program.cite(&body.title, rule.line);
                    gap["seen"] = json!(seen);
                    gaps.push(gap);
                }
            }
        }
    }
    Ok(gaps)
}

/// Guards the new program no longer has, and how often each one refused.
pub(super) fn removed(from: &App, to: &App) -> Result<Vec<Value>> {
    let (old, new) = (from.program.bodies()?, to.program.bodies()?);
    let mut gone = vec![];
    for (key, body) in &old {
        let after = new.get(key).map_or(&[][..], |body| &body.rules);
        for index in added(after, &body.rules) {
            let rule = &body.rules[index];
            if matches!(rule.step, Step::Require(..) | Step::Fail(_)) {
                let tally = from.tally(rule.step);
                let refused = match rule.step {
                    Step::Fail(_) => tally.runs,
                    _ => tally.no,
                };
                let mut item = from.program.cite(&body.title, rule.line);
                item["refused"] = json!(refused);
                gone.push(item);
            }
        }
    }
    Ok(gone)
}

/// Who may act, who must review and who answers. None of these are
/// statements, so a replay of past decisions can miss them.
pub(super) fn authority(from: &App, to: &App) -> Vec<Value> {
    let mut changes = vec![];
    let mut note = |name: &str, what: &str, was: Value, now: Value| {
        if was != now {
            changes.push(json!({"name":name,"change":what,"was":was,"now":now}));
        }
    };
    for (name, old) in &from.program.actions {
        let Some(new) = to.program.actions.get(name) else {
            note(name, "offered", json!(true), json!(false));
            continue;
        };
        note(name, "review", json!(old.proposal), json!(new.proposal));
        note(name, "open_to", json!(old.channels), json!(new.channels));
    }
    // A function reads rows for whoever may ask it.
    let (old, new) = (&from.program.questions, &to.program.questions);
    for name in old
        .keys()
        .chain(new.keys().filter(|name| !old.contains_key(*name)))
    {
        let open =
            |all: &BTreeMap<String, Names>| json!(all.get(name).cloned().unwrap_or_default());
        note(name, "open_to", open(old), open(new));
    }
    for name in from.program.effects.keys() {
        if to.program.effects.contains_key(name) {
            note(
                name,
                "answered_by",
                json!(from.program.provider(name)),
                json!(to.program.provider(name)),
            );
        }
    }
    changes
}
