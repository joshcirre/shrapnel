use super::*;
use crate::{
    language::{Assignments, Definition, Kind, ScenarioStep},
    play::cells,
    runtime::{File, Files, decimal, measured, written},
};
use std::collections::BTreeSet;

/// The people in a drill. A reviewer must not be the author.
pub(super) struct Cast {
    pub human: Actor,
    pub reviewer: Actor,
    pub agent: Actor,
}

pub(super) fn cast() -> Cast {
    let actor = |id: &str, role| Actor {
        id: id.into(),
        role,
    };
    Cast {
        human: actor("Human", Role::Reviewer),
        reviewer: actor("Reviewer", Role::Reviewer),
        agent: actor("Agent", Role::Agent),
    }
}

impl Projection {
    /// What every `fact` with this label says, every column with this name, and
    /// every row of a table that begins with it.
    fn said(&self, label: &str) -> Vec<&str> {
        fn look<'a>(nodes: &'a [Value], label: &str, found: &mut Vec<&'a str>) {
            for node in nodes {
                let children = node["children"].as_array().map_or(&[][..], Vec::as_slice);
                let line = cells(node).unwrap_or_default();
                let named = line.iter().position(|name| *name == label);
                match (node["kind"].as_str(), named) {
                    (Some("fact"), _) if node["text"] == *label => {
                        found.extend(node["value"].as_str());
                    }
                    (Some("table"), Some(at)) => {
                        found.extend(children.iter().filter_map(|row| row["cells"][at].as_str()));
                    }
                    (Some("row"), Some(0)) => {
                        found.extend(line[1..].iter().filter(|text| !text.is_empty()));
                    }
                    _ => {}
                }
                look(children, label, found);
            }
        }
        let mut found = vec![];
        look(&self.elements, label, &mut found);
        found
    }

    /// How long every `bar` with this name is.
    fn lengths(&self, name: &str) -> Vec<i64> {
        fn look(nodes: &[Value], name: &str, found: &mut Vec<i64>) {
            for node in nodes {
                let ends = (node["from"].as_i64(), node["to"].as_i64());
                if let ("bar", (Some(from), Some(to))) = (node["kind"].as_str().unwrap_or(""), ends)
                    && node["text"] == *name
                {
                    found.push(to - from);
                }
                let children = node["children"].as_array();
                look(children.map_or(&[], Vec::as_slice), name, found);
            }
        }
        let mut found = vec![];
        look(&self.elements, name, &mut found);
        found
    }

    /// Everything that the page says, and which part says it.
    fn words(&self) -> Vec<(&str, String)> {
        fn look<'a>(page: &'a Projection, nodes: &'a [Value], found: &mut Vec<(&'a str, String)>) {
            for node in nodes {
                let kind = node["kind"].as_str().unwrap_or_default();
                let digits = node["decimals"].as_u64().map(|digits| digits as u32);
                let unit = node["unit"].as_str().unwrap_or_default();
                let amount = |number: i64| match digits {
                    _ if !unit.is_empty() => measured(number, digits, unit),
                    Some(digits) => decimal(number, digits),
                    None => number.to_string(),
                };
                found.extend(node["text"].as_str().map(|text| (kind, text.to_owned())));
                let part = if kind == "table" { "column" } else { kind };
                let texts = cells(node).unwrap_or_default().into_iter();
                let texts = texts.filter(|text| !text.is_empty());
                found.extend(texts.map(|text| (part, text.to_owned())));
                // What goes on the clipboard isn't on the page.
                let shown = node["value"].as_str().filter(|_| kind != "copy");
                found.extend(shown.map(|text| (kind, text.to_owned())));
                found.extend(node["value"].as_i64().map(|value| (kind, amount(value))));
                if let (Some(from), Some(to)) = (node["from"].as_i64(), node["to"].as_i64()) {
                    found.push((kind, amount(to - from)));
                }
                let choice = node["index"].as_u64();
                if let Some(choice) = choice.and_then(|index| page.choices.get(index as usize)) {
                    found.push((kind, choice.label.clone()));
                    found.extend(choice.detail.iter().map(|text| (kind, text.clone())));
                    found.extend(choice.confirm.iter().map(|text| ("question", text.clone())));
                    let fields = choice.fields.iter();
                    found.extend(fields.map(|field| ("field", field.label.clone())));
                }
                let children = node["children"].as_array();
                look(page, children.map_or(&[], Vec::as_slice), found);
            }
        }
        let mut found = vec![];
        look(self, &self.elements, &mut found);
        found
    }

    /// The names of these parts or of the columns, or how the rows begin.
    fn names(&self, wanted: &str) -> Vec<String> {
        fn look(nodes: &[Value], wanted: &str, found: &mut Vec<String>) {
            for node in nodes {
                if node["kind"] == *wanted {
                    let first = node["text"].as_str().or(node["cells"][0].as_str());
                    let columns = cells(node).filter(|_| wanted == "table");
                    for name in columns.unwrap_or_default().into_iter().chain(first) {
                        let quoted = format!("{name:?}");
                        if !name.is_empty() && !found.contains(&quoted) {
                            found.push(quoted);
                        }
                    }
                }
                let children = node["children"].as_array();
                look(children.map_or(&[], Vec::as_slice), wanted, found);
            }
        }
        let mut found = vec![];
        look(&self.elements, wanted, &mut found);
        found
    }

    /// What to read when a text isn't there: the ones most like it, or else the
    /// first ones.
    fn closest(&self, wanted: &str) -> String {
        let said = self.words();
        let mut likely: Vec<_> = said
            .iter()
            .map(|said| (alike(wanted, &said.1), said))
            .filter(|(score, _)| *score >= 30)
            .collect();
        likely.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        let near = !likely.is_empty();
        let mut texts = match near {
            true => likely.into_iter().map(|(_, said)| quoted(said)).collect(),
            false => said.iter().map(quoted).collect::<Vec<_>>(),
        };
        let mut known = BTreeSet::new();
        texts.retain(|text| known.insert(text.clone()));
        if texts.is_empty() {
            return "The page is empty.".into();
        }
        match (near, texts.len()) {
            (false, _) => format!("It says {}.", few(texts, 8)),
            (_, 1) => format!("Closest is {}.", texts[0]),
            _ => format!("Closest are {}.", few(texts, 3)),
        }
    }
}

/// `"Delete Dune?" (question)`, or only the start of a long text.
fn quoted((kind, text): &(&str, String)) -> String {
    const LONG: usize = 80;
    let mut short: String = text.chars().take(LONG).collect();
    if short.len() < text.len() {
        short.push('…');
    }
    format!("{short:?} ({kind})")
}

fn few(mut list: Vec<String>, most: usize) -> String {
    let more = list.len().saturating_sub(most);
    list.truncate(most);
    if more > 0 {
        return format!("{} and {more} more", list.join(", "));
    }
    let last = list.pop().unwrap_or_default();
    match list.is_empty() {
        true => last,
        false => format!("{} and {last}", list.join(", ")),
    }
}

/// How much two texts have in common, from 0 to 100: their shared pairs of
/// letters, whatever the capitals.
fn alike(a: &str, b: &str) -> usize {
    let pairs = |text: &str| -> BTreeSet<(char, char)> {
        let letters: Vec<_> = text.to_lowercase().chars().take(400).collect();
        letters.windows(2).map(|two| (two[0], two[1])).collect()
    };
    if a.to_lowercase() == b.to_lowercase() {
        return 100;
    }
    let (a, b) = (pairs(a), pairs(b));
    // A short text inside a long one counts as close.
    let fewest = a.len().min(b.len()).max(1);
    let shared = a.intersection(&b).count() * 100;
    (shared * 2 / (a.len() + b.len()).max(1)).max(if fewest > 3 { shared / fewest / 2 } else { 0 })
}

impl App {
    /// The number of the choice that makes this decision, and what goes into
    /// its fields.
    fn offers(&self, page: &Projection, wanted: &Decision) -> Result<(usize, Row)> {
        let Decision { action, args } = wanted;
        let found = page
            .choices
            .iter()
            .enumerate()
            .find(|(_, choice)| choice.matches(wanted));
        let (index, choice) = found.with_context(|| {
            let same = page
                .choices
                .iter()
                .filter(|it| it.decision.action == *action);
            let mut same: Vec<_> = same.map(|choice| self.offer(choice)).collect();
            same.dedup();
            let rest = || {
                page.choices
                    .iter()
                    .map(|choice| self.offer(choice))
                    .collect()
            };
            let has = match (same.is_empty(), page.choices.is_empty()) {
                (false, _) => format!("It offers {}", few(same, 6)),
                (_, false) => format!("It only offers {}", few(rest(), 8)),
                _ => "It has no buttons or forms".into(),
            };
            let call = self.call(action, args, &[]);
            format!("The page doesn't offer {call} at this point. {has}.")
        })?;
        self.program.validate_fields(choice, wanted)?;
        let fields = choice.fields.iter();
        let fields = fields.map(|field| (field.name.clone(), args[&field.name].clone()));
        Ok((index + 1, fields.collect()))
    }

    /// A button or a form the way a drill uses it: `pay(id: 1, cents: …)`.
    fn offer(&self, choice: &Choice) -> String {
        let open: Vec<_> = choice.fields.iter().map(|field| &*field.name).collect();
        self.call(&choice.decision.action, &choice.decision.args, &open)
    }

    fn call(&self, action: &str, args: &Row, open: &[&str]) -> String {
        let params = self.program.actions[action].params.iter();
        let params = params.filter_map(|(name, kind)| {
            if open.contains(&name.as_str()) {
                return Some(format!("{name}: …"));
            }
            let value = args.get(name)?;
            Some(match (kind.inner(), value) {
                (Kind::Named(kind), Value::String(word))
                    if matches!(self.program.types[kind], Definition::Enum(_)) =>
                {
                    format!("{name}: {kind}.{word}")
                }
                _ => format!("{name}: {}", written(value)),
            })
        });
        format!("{action}({})", params.collect::<Vec<_>>().join(", "))
    }

    /// Whether the page has a file with this name, which anybody can get, and
    /// this whole line in it.
    fn saves(&self, state: &State, name: &str, line: Option<&str>, not: bool) -> Result<()> {
        let page = self.screen(state, Role::Reviewer, false)?;
        let named = page.files.iter().enumerate();
        let named = named.filter(|(_, file)| file.name == name);
        let numbers: Vec<_> = named.map(|(at, _)| at + 1).collect();
        if numbers.is_empty() {
            // Without the file, nobody can tell what isn't in it.
            if not && line.is_none() {
                return Ok(());
            }
            let has = page.files.iter().map(|file| format!("{:?}", file.name));
            let has = match few(has.collect(), 8) {
                has if has.is_empty() => "It has no `save`".into(),
                has => format!("It has {has}"),
            };
            bail!("The page has no file {name:?}. {has}.");
        }
        ensure!(!not || line.is_some(), "The page has a file {name:?}.");
        let mut lines = vec![];
        for number in numbers {
            let made = self.files(state, Role::Reviewer, Files::One(number));
            let made = made.with_context(|| format!("{name} can't be made"))?;
            let text = made.files.iter().flat_map(File::lines);
            lines.extend(text.map(str::to_owned));
        }
        let Some(line) = line else { return Ok(()) };
        let found = lines.iter().any(|other| other == line);
        ensure!(!not || !found, "{name} has the line {line:?}.");
        if !not && !found {
            lines.sort_by_cached_key(|other| std::cmp::Reverse(alike(line, other)));
            let close = lines.iter().map(|line| format!("{line:?}"));
            bail!(
                "{name} has no line {line:?}. Closest are {}.",
                few(close.take(3).collect(), 3)
            );
        }
        Ok(())
    }

    /// Each scenario starts with its own seed and takes the public decision
    /// path, including field checks, role checks, stale detection and replay.
    pub fn scenarios(&self) -> Result<Vec<String>> {
        let mut verified = vec![];
        for title in self.program.scenarios.keys() {
            self.scenario(title)?;
            verified.push(title.clone());
        }
        Ok(verified)
    }

    pub fn scenario(&self, title: &str) -> Result<()> {
        self.record(title).map(|_| ())
    }

    /// Run a drill as a test. It may not count on a mistake in the app. Loading
    /// a program doesn't ask for that, so a saved session with such a drill
    /// still opens.
    #[cfg(feature = "native")]
    pub fn test(&self, title: &str) -> Result<()> {
        let journal = self.record(title)?;
        let mut tries = journal.refusals.iter();
        if let Some(fault) = tries.find(|tried| tried.code == refusals::FAULT) {
            bail!(
                "It expects {:?}. That is a mistake in the app, not a rule that blocked it.",
                fault.reason
            );
        }
        Ok(())
    }

    /// Return the verified session behind a successful regression test.
    /// Rejected attempts and assertions are not committed events.
    pub fn record(&self, title: &str) -> Result<Journal> {
        let mut clock = Clock::fixed();
        let steps = self
            .program
            .scenarios
            .get(title)
            .with_context(|| format!("Unknown scenario {title}"))?;
        if steps.iter().any(|(_, step)| step.is_fuse_step())
            && !steps.iter().any(|(_, step)| step.needs_screen())
        {
            self.program
                .run_fuse_drill(title, &self.seed, &self.grants)?;
            return Ok(Journal::new(self));
        }
        let mut journal = Journal::new(self);
        journal.limited = self.seed.limited;
        for (i, (location, step)) in steps.iter().enumerate() {
            clock.seed = i as u64 + 1;
            self.run_step(&mut journal, step, &mut clock)
                .with_context(|| {
                    let kind = self.program.wording("Scenario", "Drill");
                    format!("{kind} {title}, step {}", i + 1)
                })
                .with_context(|| location.clone())?;
        }
        journal.verify(self)?;
        Ok(journal)
    }

    fn wanted(&self, action: &str, args: &Assignments, state: &State) -> Result<Decision> {
        Ok(Decision {
            action: action.to_owned(),
            args: self.program.scenario_values(args, state, &Row::new())?,
        })
    }

    pub(super) fn run_step(
        &self,
        journal: &mut Journal,
        step: &ScenarioStep,
        clock: &mut Clock,
    ) -> Result<()> {
        let now = self.when(Some(clock))?;
        let room = journal.room("main")?;
        let at = room.revision();
        let mut base = room.snapshot(at)?.at(now.as_ref()).into_owned();
        base.state.limited = journal.limited;
        let draft = || -> Result<&Proposal> {
            ensure!(
                base.pending.len() == 1,
                "Expected one draft, found {}",
                base.pending.len()
            );
            Ok(&base.pending[0])
        };
        let heard = match base.stamp.as_ref().is_some_and(Stamp::drafted) {
            true => &[],
            false => journal.said.as_slice(),
        };
        let Cast {
            human,
            reviewer,
            agent,
        } = cast();
        let (actor, action) = match step {
            ScenarioStep::Choose {
                agent: as_agent,
                action,
                args,
                ..
            } => {
                let actor = if *as_agent { &agent } else { &human };
                let page = self.screen(&base.state, actor.role, false)?;
                let wanted = self.wanted(action, args, &base.state)?;
                let (number, fields) = self.offers(&page, &wanted)?;
                (
                    actor,
                    Operation::Choose {
                        choice: Pick::Number(number),
                        fields,
                    },
                )
            }
            ScenarioStep::Offers { action, args, not } => {
                let page = self.screen(&base.state, human.role, false)?;
                let wanted = self.wanted(action, args, &base.state)?;
                let offered = self.offers(&page, &wanted);
                if !not {
                    return offered.map(|_| ());
                }
                if let Ok((number, _)) = offered {
                    let choice = &page.choices[number - 1];
                    let detail = choice.detail.iter().map(|text| format!(" ({text})"));
                    bail!(
                        "The page offers {}, with {:?}{}.",
                        self.call(action, &wanted.args, &[]),
                        choice.label,
                        detail.collect::<String>()
                    );
                }
                return Ok(());
            }
            ScenarioStep::Says { text, not } => {
                let page = self.screen(&base.state, Role::Reviewer, true)?;
                let words = page.words();
                let found = words.iter().filter_map(|(kind, said)| {
                    let at = said.find(text.as_str())?;
                    let around = said[..at].char_indices().rev().nth(30);
                    let from = around.map_or(0, |(from, _)| from);
                    let start = if from > 0 { "…" } else { "" };
                    Some(quoted(&(kind, format!("{start}{}", &said[from..]))))
                });
                let found: Vec<_> = found.collect();
                if *not {
                    ensure!(found.is_empty(), "The page says {}.", few(found, 4));
                } else if found.is_empty() {
                    let told = heard.iter().any(|said| said.contains(text.as_str()));
                    let instead = match told {
                        true => format!("The last decision did. Write `expect says {text:?}`."),
                        false => page.closest(text),
                    };
                    bail!("The page doesn't say {text:?}. {instead}");
                }
                return Ok(());
            }
            ScenarioStep::Said { text, not } => {
                let found = heard.iter().any(|said| said.contains(text.as_str()));
                let all = heard.iter().map(|text| format!("{text:?}")).collect();
                let all = match heard.is_empty() {
                    true => "nothing".into(),
                    false => few(all, 10),
                };
                ensure!(
                    found != *not,
                    "The last decision {} {text:?}. It said {all}.",
                    if *not { "shouldn't say" } else { "doesn't say" }
                );
                return Ok(());
            }
            ScenarioStep::Saves { file, line, not } => {
                return self.saves(&base.state, file, line.as_deref(), *not);
            }
            ScenarioStep::Approve => (
                &reviewer,
                Operation::Approve {
                    proposal: draft()?.id,
                },
            ),
            ScenarioStep::Reject(reason) => (
                &reviewer,
                Operation::Reject {
                    proposal: draft()?.id,
                    reason: reason.clone(),
                },
            ),
            ScenarioStep::Pending => {
                self.recheck(draft()?, &base.state)
                    .context("Expected a reviewable proposal")?;
                return Ok(());
            }
            ScenarioStep::Preview {
                action,
                effect,
                args,
            } => {
                let pending = draft()?;
                ensure!(
                    &pending.entry.call.action == action,
                    "Expected a draft of {action}"
                );
                self.recheck(pending, &base.state)
                    .context("Expected a reviewable proposal")?;
                let mut previews = pending
                    .entry
                    .effects
                    .iter()
                    .filter(|item| item.preview && &item.effect == effect);
                let actual = previews
                    .next()
                    .with_context(|| format!("Missing preview of {effect}"))?;
                ensure!(
                    previews.next().is_none(),
                    "Expected just one preview of {effect}"
                );
                // Bind the actual submitted values, including those from an
                // external responder. Never substitute the reference answer.
                let vars = pending
                    .entry
                    .call
                    .args
                    .iter()
                    .map(|(key, value)| (format!("draft.{key}"), value.clone()))
                    .collect();
                let expected = self.program.scenario_values(args, &base.state, &vars)?;
                for (key, value) in expected {
                    ensure!(
                        actual.args.get(&key) == Some(&value),
                        "Preview of {effect} differs at {key}"
                    );
                }
                return Ok(());
            }
            ScenarioStep::Stale => {
                let input = Mutation {
                    room: main_room(),
                    at,
                    id: "stale-check".into(),
                    offer: None,
                    action: Operation::Approve {
                        proposal: draft()?.id,
                    },
                };
                let request = Request::Change(input);
                let result = journal
                    .at(now)
                    .dispatch(self, &reviewer, request, |_| bail!("Unexpected commit"));
                if let Some(refusal) = journal.refused.take() {
                    journal.keep(self, refusal)?;
                }
                ensure!(
                    result.body["code"] == "stale_proposal",
                    "Expected approval to be stale"
                );
                return Ok(());
            }
            ScenarioStep::Clear => {
                ensure!(base.pending.is_empty(), "A proposal is still pending");
                return Ok(());
            }
            ScenarioStep::Metric(label, expected) => {
                let view = self.screen(&base.state, Role::Reviewer, false)?;
                let found = match view.metrics.get(label) {
                    Some(value) => vec![*value],
                    None => {
                        let page = self.screen(&base.state, Role::Reviewer, true)?;
                        let found = page.lengths(label);
                        if found.is_empty() {
                            let names = view.metrics.keys().map(|name| format!("{name:?}"));
                            let names = few(names.collect(), 8);
                            let mut has = match names.is_empty() {
                                true => ", and no other one.".to_owned(),
                                false => format!(". It has {names}."),
                            };
                            let bars = page.names("bar");
                            if !bars.is_empty() {
                                has += &format!(" Bars are {}.", few(bars, 8));
                            }
                            bail!("The page has no metric {label:?}{has}");
                        }
                        found
                    }
                };
                ensure!(
                    found.contains(expected),
                    "Expected {label} == {expected}, got {}",
                    few(found.iter().map(i64::to_string).collect(), 8)
                );
                return Ok(());
            }
            ScenarioStep::Fact(label, expected) => {
                let view = self.screen(&base.state, Role::Reviewer, true)?;
                let mut found = view.said(label);
                found.dedup();
                let number = view.metrics.get(label).copied();
                let number = number.or(view.lengths(label).first().copied());
                if let Some(number) = number.filter(|_| found.is_empty()) {
                    bail!("{label} is a number here. Leave out the quotes, as in `== {number}`.");
                }
                if found.is_empty() {
                    let mut has = String::new();
                    for (words, kind) in [
                        ("It has", "fact"),
                        ("Columns are", "table"),
                        ("Rows begin with", "row"),
                    ] {
                        let names = view.names(kind);
                        if !names.is_empty() {
                            has += &format!(" {words} {}.", few(names, 8));
                        }
                    }
                    if has.is_empty() {
                        has = format!(" {}", view.closest(label));
                    }
                    bail!("The page has no fact {label:?}.{has}");
                }
                ensure!(
                    found.contains(&expected.as_str()),
                    "Expected {label} == {expected:?}, got {}",
                    few(found.iter().map(|text| format!("{text:?}")).collect(), 8)
                );
                return Ok(());
            }
            ScenarioStep::Undo | ScenarioStep::Redo => {
                let (word, found) = match step {
                    ScenarioStep::Undo => ("undo", base.way.back(&human)),
                    _ => ("redo", base.way.forth(&human)),
                };
                let (to, _) = found.with_context(|| {
                    format!(
                        "There is nothing to {word} at this point. A person can {word} their own latest decisions, if they changed a row."
                    )
                })?;
                (&human, Operation::Undo { to })
            }
            ScenarioStep::Clock(now) => {
                clock.now.clone_from(now);
                return Ok(());
            }
            ScenarioStep::Start { .. }
            | ScenarioStep::Reply { .. }
            | ScenarioStep::Waiting { .. }
            | ScenarioStep::Emits { .. }
            | ScenarioStep::Failed(_)
            | ScenarioStep::Done
            | ScenarioStep::Crash => {
                bail!(
                    "Fuse drill steps cannot be mixed with screen steps in the same drill yet. Write a separate drill for the fuse."
                );
            }
        };
        let input = Mutation {
            room: main_room(),
            at,
            id: format!("step-{at}"),
            action,
            offer: None,
        };
        let request = Request::Change(input);
        let result = journal.at(now).dispatch(self, actor, request, |_| Ok(()));
        if let Some(refusal) = journal.refused.take() {
            journal.keep(self, refusal)?;
        }
        if let ScenarioStep::Choose {
            blocked: Some(reason),
            ..
        } = step
        {
            ensure!(
                result.status == 422 && result.body["error"] == *reason,
                "Expected the decision to be blocked with {reason:?}, got {}",
                result.body
            );
            ensure!(
                journal.room("main")?.revision() == at,
                "Blocked decision changed the room"
            );
        } else {
            ensure!(
                result.status == 200,
                "{}",
                result.body["error"].as_str().unwrap_or("This was refused.")
            );
            let after = journal.room("main")?.revision();
            let committed = &journal.room("main")?.snapshot(after)?.state;
            self.program.check_invariants(committed)?;
        }
        Ok(())
    }
}

struct ActiveFuse {
    start_state: State,
    call: Call,
    answers: Vec<crate::runtime::Answer>,
    wait: Option<crate::runtime::Wait>,
    effects: Vec<crate::runtime::Effect>,
    failed: Option<String>,
}

impl Program {
    /// Run a fuse drill in memory against a fresh seed, verifying waits, typed
    /// replies, approvals, failures, emitted effects, and crash/replay stability.
    pub fn run_fuse_drill(&self, title: &str, seed: &State, grants: &Names) -> Result<State> {
        let steps = self
            .scenarios
            .get(title)
            .with_context(|| format!("Unknown scenario {title}"))?;
        let mut state = seed.clone();
        let mut clock = Clock::fixed();
        let mut active: Option<ActiveFuse> = None;

        for (i, (location, step)) in steps.iter().enumerate() {
            clock.seed = i as u64 + 1;
            self.run_fuse_step(&mut state, &mut clock, &mut active, step, grants)
                .with_context(|| {
                    let kind = self.wording("Scenario", "Drill");
                    format!("{kind} {title}, step {}", i + 1)
                })
                .with_context(|| location.clone())?;
        }
        if let Some(ref run) = active
            && let Some(ref code) = run.failed
        {
            bail!("Fuse failed with {code} (add `expect failed {code}` if expected)");
        }
        Ok(state)
    }

    fn run_fuse_step(
        &self,
        state: &mut State,
        clock: &mut Clock,
        active: &mut Option<ActiveFuse>,
        step: &ScenarioStep,
        grants: &Names,
    ) -> Result<()> {
        if !matches!(step, ScenarioStep::Failed(_))
            && let Some(run) = active.as_ref()
            && let Some(code) = run.failed.as_deref()
        {
            bail!("Fuse failed with {code} (add `expect failed {code}` before continuing)");
        }

        let eval_state = || {
            let mut s = state.clone();
            if self.uses_clock {
                s.clock = Some(clock.clone());
            }
            s
        };

        let run_and_update = |run: &mut ActiveFuse, state: &mut State| -> Result<()> {
            match self.execute(&run.start_state, 1, run.call.clone(), grants, &run.answers) {
                Ok(exec) => {
                    run.wait = exec.wait;
                    run.effects = exec.entry.effects;
                    run.failed = None;
                    if run.wait.is_none() {
                        self.check_invariants(&exec.state)?;
                        *state = exec.state;
                    }
                    Ok(())
                }
                Err(error) => {
                    if let Some(failure) = error.downcast_ref::<crate::runtime::Failure>() {
                        run.wait = None;
                        run.effects.clear();
                        run.failed = Some(failure.0.clone());
                        Ok(())
                    } else {
                        Err(error)
                    }
                }
            }
        };

        match step {
            ScenarioStep::Clock(now) => {
                clock.now.clone_from(now);
            }
            ScenarioStep::Start {
                channel,
                action,
                args,
            } => {
                let current = eval_state();
                let args = self.scenario_values(args, &current, &Row::new())?;
                let call = Call {
                    channel: channel.clone(),
                    action: action.clone(),
                    args,
                };
                let mut run = ActiveFuse {
                    start_state: current,
                    call,
                    answers: vec![],
                    wait: None,
                    effects: vec![],
                    failed: None,
                };
                run_and_update(&mut run, state)?;
                *active = Some(run);
            }
            ScenarioStep::Reply { effect, value } => {
                let run = active
                    .as_mut()
                    .context("No active fuse to reply to. Start one with `start` or `cli`.")?;
                let wait = run
                    .wait
                    .clone()
                    .context("The fuse is not waiting for a reply.")?;
                if let Some(expected) = effect {
                    ensure!(
                        wait.effect == *expected,
                        "Expected fuse to wait on {expected}, but it is waiting on {}",
                        wait.effect
                    );
                }
                let current = eval_state();
                let val = self.scenario_value(value, &current)?;
                let output = self
                    .outputs
                    .get(&wait.effect)
                    .with_context(|| format!("{} has no reply type", wait.effect))?;
                ensure!(
                    output.accepts(self, &val),
                    "Reply for {} does not match expected type {:?}",
                    wait.effect,
                    output
                );
                run.answers.push(crate::runtime::Answer {
                    request: wait,
                    value: val,
                });
                run_and_update(run, state)?;
            }
            ScenarioStep::Approve | ScenarioStep::Reject(_) => {
                let run = active
                    .as_mut()
                    .context("No active fuse to review. Start one with `start` or `cli`.")?;
                let wait = run
                    .wait
                    .clone()
                    .context("The fuse is not waiting for approval.")?;
                ensure!(
                    wait.provider == "approval",
                    "The fuse is waiting on {} ({}), not an approval signal.",
                    wait.effect,
                    wait.provider
                );
                run.answers.push(crate::runtime::Answer {
                    request: wait,
                    value: Value::Bool(matches!(step, ScenarioStep::Approve)),
                });
                run_and_update(run, state)?;
            }
            ScenarioStep::Crash => {
                let run = active
                    .as_ref()
                    .context("No active fuse to crash. Start one with `start` or `cli`.")?;
                let expected = run
                    .wait
                    .as_ref()
                    .context("`crash` requires the fuse to be paused at a wait.")?;
                let rebuilt =
                    self.execute(&run.start_state, 1, run.call.clone(), grants, &run.answers)?;
                ensure!(
                    rebuilt.wait.as_ref() == Some(expected),
                    "After crash and replay, fuse wait changed from {:?} to {:?}",
                    expected,
                    rebuilt.wait
                );
                ensure!(
                    rebuilt.entry.effects == run.effects,
                    "After crash and replay, emitted effects changed"
                );
            }
            ScenarioStep::Waiting { effect, args } => {
                let run = active
                    .as_ref()
                    .context("No active fuse. Start one with `start` or `cli`.")?;
                let wait = run.wait.as_ref().with_context(|| {
                    format!("Expected fuse to wait on {effect}, but it finished.")
                })?;
                ensure!(
                    wait.effect == *effect,
                    "Expected fuse to wait on {effect}, got {}",
                    wait.effect
                );
                let current = eval_state();
                let expected = self.scenario_values(args, &current, &Row::new())?;
                for (key, value) in expected {
                    ensure!(
                        wait.args.get(&key) == Some(&value),
                        "Signal {effect} differs at `{key}`: expected {}, got {}",
                        written(&value),
                        wait.args
                            .get(&key)
                            .map(written)
                            .unwrap_or_else(|| "none".into())
                    );
                }
            }
            ScenarioStep::Emits { effect, args } => {
                let run = active
                    .as_ref()
                    .context("No active fuse. Start one with `start` or `cli`.")?;
                let current = eval_state();
                let expected = self.scenario_values(args, &current, &Row::new())?;
                let matched = run.effects.iter().any(|emitted| {
                    emitted.effect == *effect
                        && expected.iter().all(|(k, v)| emitted.args.get(k) == Some(v))
                });
                ensure!(
                    matched,
                    "Expected fuse to emit {effect} with {:?}, got {:?}",
                    expected,
                    run.effects
                );
            }
            ScenarioStep::Failed(expected) => {
                let run = active
                    .as_mut()
                    .context("No active fuse. Start one with `start` or `cli`.")?;
                let actual = run.failed.take().with_context(|| {
                    format!("Expected fuse to fail with {expected}, but it did not fail.")
                })?;
                ensure!(
                    actual == *expected,
                    "Expected fuse to fail with {expected}, got {actual}"
                );
            }
            ScenarioStep::Done => {
                let run = active
                    .as_ref()
                    .context("No active fuse. Start one with `start` or `cli`.")?;
                ensure!(
                    run.wait.is_none(),
                    "Expected fuse to be done, but it is still waiting on {}",
                    run.wait.as_ref().unwrap().effect
                );
            }
            other => bail!("Step {other:?} requires a page"),
        }
        Ok(())
    }
}
