//! A fuse that somebody starts on a page. What it waits for is a table there,
//! such as `assign.approve`, and whoever answers uses an action of that name.
//! Any other fuse stays with the workspace that runs it.
use super::{
    ANSWER, Action, Contract, Definition, Fields, Fuse, Kind, Names, Parser, Program, Question,
    Step, Token, qualified,
};
use anyhow::{Result, bail, ensure};
use std::collections::BTreeMap;

/// The column that a question has for itself. No program can name it.
pub(crate) const RUN: &str = "$run";

/// The signals that each fuse waits for, by their last word.
pub(super) type Asks<'a> = BTreeMap<&'a str, BTreeMap<&'a str, Vec<String>>>;

/// The body of the fuse that is named here. `needs { … }` and `fails { … }`
/// come before it.
fn body<'w, 'a>(words: &'w [Token<'a>]) -> &'w [Token<'a>] {
    let mut start = None;
    let mut depth = 0;
    for (at, word) in words.iter().enumerate() {
        match word.1 {
            "{" => {
                let contract = at > 0 && matches!(words[at - 1].1, "needs" | "fails");
                if depth == 0 && !contract {
                    start = Some(at);
                }
                depth += 1;
            }
            "}" => {
                depth -= 1;
                if depth <= 0
                    && let Some(start) = start
                {
                    return &words[start..at];
                }
            }
            _ => {}
        }
    }
    &words[start.unwrap_or(words.len())..]
}

/// Whether `expose web, cli` comes before this `workflow`.
fn exposed(before: &[Token]) -> bool {
    let mut names = before
        .iter()
        .rev()
        .skip_while(|word| word.1 == "," || super::identifier_token(word.1) && word.1 != "expose");
    names.next().is_some_and(|word| word.1 == "expose")
}

/// The fuses that a page starts or answers, and what they wait for. That is
/// known before anything is read, since a page can come long after a fuse.
pub(super) fn on_a_page<'a>(words: &[Token<'a>]) -> Asks<'a> {
    let mut fuses = Asks::new();
    for (at, word) in words.iter().enumerate() {
        let [name, open] = [1, 2].map(|more| words.get(at + more).map_or("", |word| word.1));
        if word.1 != "workflow" || open != "(" || !exposed(&words[..at]) {
            continue;
        }
        let waits = fuses.entry(name).or_default();
        for five in body(&words[at..]).windows(5) {
            if let [(_, "await", _), root, (_, ".", _), member, (_, "(", _)] = five {
                let signal = qualified(root.1, member.1);
                let known = waits.entry(member.1).or_default();
                if !known.contains(&signal) {
                    known.push(signal);
                }
            }
        }
    }
    if fuses.is_empty() {
        return fuses;
    }
    let mut used = Names::new();
    for (at, word) in words.iter().enumerate() {
        let next = |more: usize| words.get(at + more).map_or("", |word| word.1);
        if word.1 == "->" && fuses.contains_key(next(1)) {
            let line = words[..at].iter().rev();
            let mut line = line.take_while(|word| !matches!(word.1, "{" | "}"));
            if line.any(|word| matches!(word.1, "button" | "form")) {
                used.insert(next(1).to_owned());
            }
        }
        if word.1.starts_with('"') && word.1.contains('{') {
            for (name, waits) in &fuses {
                let named = |op: &&str| word.1.contains(&qualified(name, op));
                if waits.keys().any(named) {
                    used.insert((*name).to_owned());
                }
            }
        }
        if let Some(waits) = fuses.get(word.1)
            && next(1) == "."
            && waits.contains_key(next(2))
            && !at.checked_sub(1).is_some_and(|at| words[at].1 == ".")
        {
            used.insert(word.1.to_owned());
        }
    }
    // A signal of that name was there first.
    let signal = |name: &str| {
        words
            .windows(3)
            .any(|three| three[0].1 == "effect" && three[1].1 == name && three[2].1 == ".")
    };
    fuses.retain(|name, _| used.contains(*name) && !signal(name));
    fuses
}

/// Make one word of `assign.approve`.
pub(super) fn join<'a>(words: &mut Vec<Token<'a>>, lines: &[&'a str], asks: &Asks) {
    if asks.is_empty() {
        return;
    }
    let mut kept: Vec<Token> = Vec::with_capacity(words.len());
    let mut at = 0;
    while let Some(&word) = words.get(at) {
        let (line, text, column) = word;
        let waits = asks.get(text);
        let member = words.get(at + 2).filter(|member| {
            words[at + 1].1 == "."
                && member.0 == line
                && member.2 == column + text.len() + 1
                && waits.is_some_and(|waits| waits.contains_key(member.1))
                && kept.last().is_none_or(|before| before.1 != ".")
        });
        kept.push(match member {
            Some(member) => {
                at += 2;
                let end = member.2 - 1 + member.1.len();
                (line, &lines[line - 1][column - 1..end], column)
            }
            None => word,
        });
        at += 1;
    }
    *words = kept;
}

impl Parser<'_> {
    /// Give a fuse that is on a page a table for each signal it waits for. It
    /// can look at those itself.
    pub(super) fn asks_on_a_page(
        &self,
        p: &mut Program,
        name: &str,
        params: &Fields,
    ) -> Result<BTreeMap<String, Question>> {
        let mut questions = BTreeMap::new();
        for (op, signals) in &self.asks[name] {
            let table = qualified(name, op);
            if let [one, other, ..] = signals.as_slice() {
                bail!(
                    "{one} and {other} would both be `{table}` on the page. Give one of the signals another last word."
                );
            }
            let signal = &signals[0];
            let (Some(args), Some(output)) = (p.effects.get(signal), p.outputs.get(signal)) else {
                // The line that waits for it says what is wrong.
                continue;
            };
            let mut columns: Fields = vec![("id".into(), Kind::Int)];
            for (column, kind) in args {
                ensure!(
                    column != "id",
                    "Call the `id` of {signal} something else, such as `task_id`. On the page, `id` is that of the question."
                );
                columns.push((column.clone(), kind.clone()));
            }
            for (column, kind) in params {
                ensure!(
                    column != "id",
                    "Call the `id` of {name} something else, such as `task_id`. On the page, `id` is that of what it waits for."
                );
                if !args.iter().any(|(own, _)| own == column) {
                    columns.push((column.clone(), kind.clone()));
                }
            }
            columns.push((RUN.into(), Kind::Text));
            let fields = match output {
                Kind::Named(of) => match p.types.get(of) {
                    Some(Definition::Struct(fields)) => Some(fields),
                    _ => None,
                },
                _ => None,
            };
            let fields = fields.filter(|fields| !fields.iter().any(|(own, _)| own == "id"));
            let mut takes: Fields = vec![("id".into(), Kind::Int)];
            match fields {
                Some(fields) => takes.extend(fields.iter().cloned()),
                None => takes.push(("reply".into(), output.clone())),
            }
            let question = Question {
                signal: signal.clone(),
                parts: fields.is_some(),
                takes,
            };
            ensure!(
                p.tables.insert(table.clone(), columns).is_none(),
                "Duplicate table {table}"
            );
            questions.insert((*op).to_owned(), question);
        }
        Ok(questions)
    }
}

/// Turn what was read into actions that a session can run. The fuse itself
/// goes on from its first line each time.
pub(super) fn split(
    p: &mut Program,
    name: &str,
    mut start: Action,
    questions: BTreeMap<String, Question>,
) -> Result<Action> {
    for op in questions.keys() {
        let table = qualified(name, op);
        start.needs.remove(&qualified(&table, "read"));
        start.needs.insert(qualified(&table, "write"));
    }
    for (op, question) in &questions {
        let action = Action {
            channels: Names::new(),
            params: question.takes.clone(),
            output: None,
            needs: start.needs.clone(),
            fails: start.fails.clone(),
            workflow: false,
            proposal: false,
            last: false,
            body: vec![Step::Fuse(name.to_owned(), Some(op.clone()))],
        };
        let full = qualified(name, op);
        ensure!(
            p.actions.insert(full.clone(), action).is_none(),
            "Duplicate action {full}"
        );
    }
    let body = std::mem::replace(&mut start.body, vec![Step::Fuse(name.to_owned(), None)]);
    start.workflow = false;
    p.fuses.insert(name.to_owned(), Fuse { body, questions });
    Ok(start)
}

/// A person answers for a person. What a model or a service has to say comes
/// from the host or a script, unless the page has a form for it. A `wire` can
/// come after the fuse, so this is looked at again in the end.
pub(super) fn who_answers(p: &mut Program) {
    let mut all = vec![];
    for (name, fuse) in &p.fuses {
        let Some(start) = p.actions.get(name) else {
            continue;
        };
        for (op, question) in &fuse.questions {
            let signal = &question.signal;
            let person = matches!(p.provider(signal), "manual" | "approval");
            let mut channels = start.channels.clone();
            channels.remove("agent");
            channels.insert("web".into());
            if person && !p.model_prompts.contains_key(signal) {
                channels.remove("http");
            } else {
                channels.insert(ANSWER.into());
            }
            all.push((qualified(name, op), channels));
        }
    }
    for (name, channels) in all {
        let action = p.actions.get_mut(&name).expect("an action for a question");
        action.channels = channels;
    }
}

impl Contract {
    /// What a fuse on a page can't do, because it begins again after each reply.
    pub(super) fn begins_again(&mut self) {
        self.random = false;
        self.again = true;
    }
}
