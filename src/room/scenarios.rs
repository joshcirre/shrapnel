use super::*;
use crate::{
    language::{Assignments, Definition, Kind, ScenarioStep, about_a_fuse},
    play::{bar_text, cells},
    runtime::{Answer, Effect, Failure, File, Files, Wait, measured, written},
};
use std::collections::BTreeSet;

/// The people in a drill. A reviewer must not be the author.
pub(super) struct Cast {
    pub human: Actor,
    pub reviewer: Actor,
    pub agent: Actor,
    pub device: Actor,
}

/// When it is in a drill, and who is there.
pub(super) struct Scene {
    pub clock: Clock,
    /// Who a `me` step named last.
    pub me: Option<String>,
}

impl Scene {
    pub fn new() -> Self {
        Self {
            clock: Clock::fixed(),
            me: None,
        }
    }

    /// Whoever is there can review what somebody else wrote. The drill doesn't
    /// have to name another one for that. They also make the calls, with a key of
    /// their own.
    fn cast(&self, author: Option<&str>) -> Cast {
        let mut cast = cast();
        if let Some(me) = &self.me {
            cast.human.id.clone_from(me);
            cast.device = cast.human.clone();
            if author.is_some_and(|author| author != me) {
                cast.reviewer.id.clone_from(me);
            }
        }
        cast
    }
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
        device: actor("Device", Role::Device),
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

    /// Everything that the page says, and which part says it. A session runs
    /// its drills when it opens. So `before` has numbers as pages wrote them
    /// when they didn't say 1,500 yet, or 88 / 304 at the end of a bar.
    fn words(&self, before: bool) -> Vec<(&str, String)> {
        type Words<'a> = Vec<(&'a str, String)>;
        fn look<'a>(page: &'a Projection, nodes: &'a [Value], before: bool, found: &mut Words<'a>) {
            for node in nodes {
                let kind = node["kind"].as_str().unwrap_or_default();
                let digits = node["decimals"].as_u64().map(|digits| digits as u32);
                let unit = node["unit"].as_str().unwrap_or_default();
                let plain = digits.is_none() && unit.is_empty();
                found.extend(node["text"].as_str().map(|text| (kind, text.to_owned())));
                let part = if kind == "table" { "column" } else { kind };
                let texts = cells(node).unwrap_or_default().into_iter();
                let texts = texts.filter(|text| !text.is_empty());
                found.extend(texts.map(|text| (part, text.to_owned())));
                // What goes on the clipboard isn't on the page.
                let shown = node["value"].as_str().filter(|_| kind != "copy");
                found.extend(shown.map(|text| (kind, text.to_owned())));
                let mut number = node["value"].as_i64();
                if let (Some(from), Some(to)) = (node["from"].as_i64(), node["to"].as_i64()) {
                    found.extend((!before).then(|| (kind, bar_text(node, nodes))));
                    number = Some(to - from);
                }
                let written = number.filter(|_| !before || !plain);
                found.extend(written.map(|number| (kind, measured(number, digits, unit))));
                let digits = number.filter(|_| plain);
                found.extend(digits.map(|number| (kind, number.to_string())));
                let choice = node["index"].as_u64();
                if let Some(choice) = choice.and_then(|index| page.choices.get(index as usize)) {
                    found.push((kind, choice.label.clone()));
                    found.extend(choice.detail.iter().map(|text| (kind, text.clone())));
                    found.extend(choice.confirm.iter().map(|text| ("question", text.clone())));
                    let fields = choice.fields.iter();
                    found.extend(fields.map(|field| ("field", field.label.clone())));
                }
                let children = node["children"].as_array();
                look(page, children.map_or(&[], Vec::as_slice), before, found);
            }
        }
        let mut found = vec![];
        look(self, &self.elements, before, &mut found);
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
        let said = self.words(false);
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
    format!("{:?} ({kind})", cut(text, 80))
}

/// What a drill gave or expected, and what is there instead. That can be a whole
/// file.
fn told(text: &str) -> String {
    format!("{:?}", cut(text, LINE))
}

const LINE: usize = 300;

/// The same, from where it begins to be another text than this one.
fn beside(text: &str, other: &str) -> String {
    let shared = text.chars().zip(other.chars());
    let shared = shared.take_while(|(a, b)| a == b).count();
    if shared < LINE {
        return told(text);
    }
    let rest: String = text.chars().skip(shared - 40).collect();
    told(&format!("…{rest}"))
}

fn cut(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// `a, b and 3 more`.
pub fn few(mut list: Vec<String>, most: usize) -> String {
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
pub fn alike(a: &str, b: &str) -> usize {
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

/// What a drill did, for somebody who looks at the page after it.
pub struct Rehearsal {
    pub journal: Journal,
    /// The moment that it got to.
    #[cfg(feature = "native")]
    pub now: String,
    /// Who was there last.
    #[cfg(feature = "native")]
    pub me: String,
    /// Why it went no further.
    pub failed: Option<anyhow::Error>,
}

#[cfg(feature = "native")]
impl Image {
    /// The names of the drills, and how many steps each has.
    pub fn drills(&self) -> Result<Vec<(String, usize)>> {
        let drills = self.program()?.scenarios.into_iter();
        Ok(drills.map(|(name, steps)| (name, steps.len())).collect())
    }

    /// Do the first `most` steps of one drill, whatever the others do.
    pub fn rehearse(&self, title: &str, most: usize) -> Result<Rehearsal> {
        self.still()?.rehearse(title, most)
    }

    /// With the rows that this drill begins with as its own, so that what the
    /// drill did can be kept.
    pub fn begun(mut self, title: &str) -> Result<Self> {
        // Those are the rows that every drill was written for.
        let drills = self.drill_seed.take().unwrap_or(self.seed);
        self.seed = drills.clone();
        if let Some(app) = self.still()?.begun(title)? {
            self.seed = serde_json::to_string(&report::listed(&app.seed))?;
            self.drill_seed = Some(drills);
        }
        Ok(self)
    }
}

impl Cast {
    /// Who calls something. Without a name it is the person at the terminal, or
    /// a device.
    pub fn caller(&self, through: Through) -> &Actor {
        match through {
            Through::Cli => &self.human,
            Through::Http | Through::Answer => &self.device,
        }
    }
}

/// What something gave, next to what it should give. Of a long text it is the
/// first line that differs.
fn other_than(what: &str, gives: &Value, expected: &Value) -> String {
    let short = |value: &Value| cut(&written(value), LINE);
    if let (Some(got), Some(want)) = (gives.as_str(), expected.as_str())
        && (got.contains('\n') || want.contains('\n'))
    {
        let line = |text: &str, at: usize| match text.split('\n').nth(at) {
            Some(line) => short(&line.into()),
            None => "missing".into(),
        };
        let same = got.split('\n').zip(want.split('\n'));
        let at = same.take_while(|(a, b)| a == b).count();
        return format!(
            "Line {} of what {what} gives is {}, and not {}. All of it is {}.",
            at + 1,
            line(got, at),
            line(want, at),
            short(gives)
        );
    }
    format!(
        "{what} gives {}, and not {}.",
        short(gives),
        short(expected)
    )
}

impl App {
    /// What a function gives on these rows.
    fn answers(&self, name: &str, args: &Row, state: &State) -> Result<Value> {
        let mut grants = Cow::Borrowed(&self.grants);
        let from = match self.program.asks(name) {
            true => self.program.drilled_from(name).channel(),
            false => {
                // Perhaps only this drill asks it, so the app has no use for
                // what it needs.
                let needs = self.program.functions.get(name).map(|it| &it.needs);
                grants.to_mut().extend(needs.into_iter().flatten().cloned());
                Role::Reviewer.channel()
            }
        };
        let trace = self.trace.as_ref();
        let answer = (self.program).answer(name, args, state, (&grants, from), trace);
        let answer = answer.with_context(|| format!("{} stopped", self.call(name, args, &[])));
        Ok(answer?.0)
    }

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
        let params = match self.program.actions.get(action) {
            Some(action) => &action.params,
            None => &self.program.functions[action].params,
        };
        let params = params.iter();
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
                _ => format!("{name}: {}", cut(&written(value), LINE)),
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
        ensure!(!not || !found, "{name} has the line {}.", told(line));
        if !not && !found {
            lines.sort_by_cached_key(|other| std::cmp::Reverse(alike(line, other)));
            let close = lines.iter().map(|other| beside(other, line));
            bail!(
                "{name} has no line {}. Closest are {}.",
                lines
                    .first()
                    .map_or(told(line), |other| beside(line, other)),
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

    /// What is wrong with each drill that fails, in the order of the file.
    #[cfg(feature = "native")]
    pub fn failing(program: Program, grants: Names, seed: &str) -> Result<Vec<anyhow::Error>> {
        let mut rows = program.seed(seed)?;
        rows.limited = true;
        let app = Self::for_drills(program, rows, grants)?;
        let titles = app.program.scenarios.keys();
        let mut errors: Vec<_> = titles
            .filter_map(|title| app.scenario(title).err())
            .collect();
        errors.sort_by_key(|error| {
            let place = error.downcast_ref::<crate::language::Location>();
            place.map(|place| (place.file.clone(), place.line))
        });
        Ok(errors)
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
        self.on_its_rows(title, |app| {
            let played = app.play(title, usize::MAX)?;
            if let Some(error) = played.failed {
                return Err(error);
            }
            played.journal.verify(app)?;
            Ok(played.journal)
        })
    }

    /// The same app with the rows that a drill begins with, if it names some.
    pub(super) fn begun(&self, title: &str) -> Result<Option<Self>> {
        let mut given: BTreeMap<&str, Vec<Row>> = BTreeMap::new();
        let mut first = None;
        let mut clock = Clock::fixed();
        for (place, step) in self.steps(title)? {
            match step {
                ScenarioStep::Clock(now) => clock.now.clone_from(now),
                ScenarioStep::Given { table, row } => {
                    first.get_or_insert(place);
                    let rows = given.entry(table).or_default();
                    let Some(mut row) = row.clone() else { continue };
                    let last = rows.iter().filter_map(|row| row["id"].as_i64()).max();
                    row.entry("id".into())
                        .or_insert_with(|| last.map_or(1, |last| last.saturating_add(1)).into());
                    rows.push(row);
                }
                _ => {}
            }
        }
        let Some(first) = first else { return Ok(None) };
        let made = || -> Result<Self> {
            let mut rows = self.program.seed(&serde_json::to_string(&given)?)?;
            let mut seed = self.seed.clone();
            for table in given.keys() {
                let own = rows.get_mut(*table).context("Missing table")?;
                seed.insert((*table).to_owned(), std::mem::take(own));
            }
            self.program.check_invariants(&seed.at(Some(clock)))?;
            let fingerprint = digest(&(FORMAT, &*self.program, &seed, &self.grants))?;
            Ok(Self {
                program: self.program.clone(),
                seed,
                grants: self.grants.clone(),
                fingerprint,
                trace: None,
                moment: self.moment.clone(),
                pages: Arc::default(),
                #[cfg(feature = "native")]
                effort: Default::default(),
                signed: self.signed.clone(),
            })
        };
        made()
            .context("The rows that this drill begins with can't be there")
            .with_context(|| first.clone())
            .map(Some)
    }

    /// Do this with the app as a drill begins with it.
    pub(super) fn on_its_rows<T>(
        &self,
        title: &str,
        work: impl FnOnce(&Self) -> Result<T>,
    ) -> Result<T> {
        let Some(app) = self.begun(title)? else {
            return work(self);
        };
        // What its actions take counts for the app like that of any drill.
        #[cfg(feature = "native")]
        let swap = || {
            if let (Ok(mut own), Ok(mut other)) = (self.effort.lock(), app.effort.lock()) {
                std::mem::swap(&mut *own, &mut *other);
            }
        };
        #[cfg(feature = "native")]
        swap();
        let done = work(&app);
        #[cfg(feature = "native")]
        swap();
        done
    }

    fn steps(&self, title: &str) -> Result<&[(crate::language::Location, ScenarioStep)]> {
        let steps = self.program.scenarios.get(title);
        steps
            .map(Vec::as_slice)
            .with_context(|| format!("Unknown scenario {title}"))
    }

    #[cfg(feature = "native")]
    pub(super) fn rehearse(&self, title: &str, most: usize) -> Result<Rehearsal> {
        self.on_its_rows(title, |app| app.play(title, most))
    }

    /// As much of a drill as goes well, and no more than its first `most` steps.
    fn play(&self, title: &str, most: usize) -> Result<Rehearsal> {
        let steps = self.steps(title)?;
        let mut journal = Journal::new(self);
        journal.limited = self.seed.limited;
        let mut scene = Scene::new();
        let mut failed = None;
        // It runs beside the rooms, so it leaves no steps behind.
        let fuse = about_a_fuse(steps);
        let mut running = Running::new(&self.seed);
        #[cfg(feature = "native")]
        self.within_drill(Some(title));
        for (i, (location, step)) in steps.iter().enumerate().take(most) {
            scene.clock.seed = i as u64 + 1;
            let done = match fuse {
                true => self.fuse_step(&mut running, step, &mut scene),
                false => self.run_step(&mut journal, step, &mut scene),
            };
            let done = done
                .with_context(|| {
                    let kind = self.program.wording("Scenario", "Drill");
                    let round = self.program.rounds.get(title).and_then(|it| it.get(i));
                    let round = round.filter(|round| !round.is_empty());
                    let round = round.map_or(String::new(), |round| format!(" with {round}"));
                    format!("{kind} {title}, step {}{round}", i + 1)
                })
                .with_context(|| location.clone());
            if let Err(error) = done {
                failed = Some(error);
                break;
            }
        }
        #[cfg(feature = "native")]
        self.within_drill(None);
        if fuse && failed.is_none() && most >= steps.len() {
            failed = running.unexpected().err();
        }
        Ok(Rehearsal {
            journal,
            #[cfg(feature = "native")]
            me: scene.cast(None).human.id,
            #[cfg(feature = "native")]
            now: scene.clock.now,
            failed,
        })
    }

    /// The arguments of a decision can ask for the day, also if the app doesn't.
    fn wanted(
        &self,
        action: &str,
        args: &Assignments,
        state: &State,
        clock: &Clock,
    ) -> Result<Decision> {
        let state = state.at(Some(clock.clone()));
        Ok(Decision {
            action: action.to_owned(),
            args: self.program.scenario_values(args, &state, &Row::new())?,
        })
    }

    pub(super) fn run_step(
        &self,
        journal: &mut Journal,
        step: &ScenarioStep,
        scene: &mut Scene,
    ) -> Result<()> {
        let now = self.when(Some(&scene.clock))?;
        let room = journal.room("main")?;
        let at = room.revision();
        let base = room.snapshot(at)?;
        let author = base.pending.first().map(|draft| draft.author.id.as_str());
        let cast = &scene.cast(author);
        let Cast {
            human,
            reviewer,
            agent,
            ..
        } = cast;
        // The drill can say `me()` itself, also about an app that doesn't ask.
        let me = match step {
            ScenarioStep::Choose { agent: true, .. } => agent,
            ScenarioStep::Call { name, .. } => self.caller(cast, name),
            ScenarioStep::Answers { name, .. } if self.program.asks(name) => {
                self.caller(cast, name)
            }
            _ => human,
        };
        let me = Me::from(me.id.as_str());
        let mut base = base.at(now.as_ref(), Some(me)).into_owned();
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
        let (actor, action) = match step {
            ScenarioStep::Choose {
                agent: as_agent,
                action,
                args,
                blocked,
            } => {
                let actor = if *as_agent { agent } else { human };
                let page = self.screen(&base.state, actor.role, false)?;
                let wanted = self.wanted(action, args, &base.state, &scene.clock)?;
                let found = self.offers(&page, &wanted);
                let (number, fields) = found.map_err(|error| match blocked {
                    Some(_) if !as_agent => anyhow::anyhow!(
                        "{error:#} If that is how it should be, write `expect not {}`.",
                        self.call(action, &wanted.args, &[])
                    ),
                    _ => error,
                })?;
                (
                    actor,
                    Operation::Choose {
                        choice: Pick::Number(number),
                        fields,
                    },
                )
            }
            ScenarioStep::Call {
                name,
                args,
                blocked,
            } => {
                let request = Request::Call {
                    room: main_room(),
                    action: name.clone(),
                    args: self.wanted(name, args, &base.state, &scene.clock)?.args,
                    id: None,
                    through: self.program.drilled_from(name),
                };
                let caller = self.caller(cast, name);
                let result = journal.at(now).dispatch(self, caller, request, |_| Ok(()));
                if let Some(refusal) = journal.refused.take() {
                    journal.keep(self, refusal)?;
                }
                self.went(&result, blocked.as_ref(), false)?;
                return self.holds(journal, scene);
            }
            ScenarioStep::Gives(value) => {
                let value = self.program.scenario_value(value, &base.state)?;
                let gives = journal.gives.as_ref().context("Nothing was called yet")?;
                ensure!(*gives == value, other_than("the call", gives, &value));
                return Ok(());
            }
            ScenarioStep::Answers { name, args, value } => {
                let args = self.wanted(name, args, &base.state, &scene.clock)?.args;
                let value = self.program.scenario_value(value, &base.state)?;
                let gives = self.answers(name, &args, &base.state)?;
                let call = self.call(name, &args, &[]);
                ensure!(gives == value, other_than(&call, &gives, &value));
                return Ok(());
            }
            ScenarioStep::Offers { action, args, not } => {
                let page = self.screen(&base.state, human.role, false)?;
                let wanted = self.wanted(action, args, &base.state, &scene.clock)?;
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
                let words = page.words(*not && !text.contains(" / "));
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
                    let heard = heard.iter().any(|said| said.contains(text.as_str()));
                    let instead = match heard {
                        true => {
                            format!("The last decision did. Write `expect says {}`.", told(text))
                        }
                        false => page.closest(text),
                    };
                    bail!("The page doesn't say {}. {instead}", told(text));
                }
                return Ok(());
            }
            ScenarioStep::Said { text, not } => {
                let found = heard.iter().any(|said| said.contains(text.as_str()));
                let all = heard.iter().map(|text| told(text)).collect();
                let all = match heard.is_empty() {
                    true => "nothing".into(),
                    false => few(all, 10),
                };
                ensure!(
                    found != *not,
                    "The last decision {} {}. It said {all}.",
                    if *not { "shouldn't say" } else { "doesn't say" },
                    told(text)
                );
                return Ok(());
            }
            ScenarioStep::Notifies { text, not } => {
                let page = self.screen(&base.state, Role::Reviewer, false)?;
                let found = page.notices.iter().any(|told| told == text.trim());
                let all = page.notices.iter().map(|text| told(text)).collect();
                let all = match page.notices.is_empty() {
                    true => "nothing".into(),
                    false => few(all, 10),
                };
                ensure!(
                    found != *not,
                    "The page {} {}. It notifies of {all}.",
                    if *not {
                        "shouldn't notify of"
                    } else {
                        "doesn't notify of"
                    },
                    told(text)
                );
                return Ok(());
            }
            ScenarioStep::Saves { file, line, not } => {
                return self.saves(&base.state, file, line.as_deref(), *not);
            }
            ScenarioStep::Approve => (
                reviewer,
                Operation::Approve {
                    proposal: draft()?.id,
                },
            ),
            ScenarioStep::Reject(reason) => (
                reviewer,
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
                    .dispatch(self, reviewer, request, |_| bail!("Unexpected commit"));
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
                    "Expected {label} == {}, got {}",
                    beside(expected, found[0]),
                    few(found.iter().map(|text| beside(text, expected)).collect(), 8)
                );
                return Ok(());
            }
            ScenarioStep::Undo | ScenarioStep::Redo => {
                let (word, found) = match step {
                    ScenarioStep::Undo => ("undo", base.way.back(human)),
                    _ => ("redo", base.way.forth(human)),
                };
                let (to, _) = found.with_context(|| {
                    if base.way.ended() {
                        return decisions::ENDED.to_owned();
                    }
                    format!(
                        "There is nothing to {word} at this point. A person can {word} their own latest decisions, if they changed a row."
                    )
                })?;
                (human, Operation::Undo { to })
            }
            ScenarioStep::Stuck { redo, .. } => {
                let found = match redo {
                    true => base.way.forth(human),
                    false => base.way.back(human),
                };
                // Their page has no button for it, and this is what it would say.
                let to = found.map_or(at.saturating_sub(1), |(to, _)| to);
                (human, Operation::Undo { to })
            }
            ScenarioStep::Goes { redo, not } => {
                let (word, found) = match redo {
                    true => ("redo", base.way.forth(human)),
                    false => ("undo", base.way.back(human)),
                };
                match found {
                    Some((_, mark)) if *not => bail!("{} can {word} {:?}.", human.id, mark.label),
                    None if !not => bail!("{} has nothing to {word} here.", human.id),
                    _ => return Ok(()),
                }
            }
            ScenarioStep::Clock(now) => {
                scene.clock.now.clone_from(now);
                return Ok(());
            }
            // The app has them from the start.
            ScenarioStep::Given { .. } => return Ok(()),
            ScenarioStep::Me(name) => {
                scene.me = Some(name.clone());
                return Ok(());
            }
            ScenarioStep::Start { .. }
            | ScenarioStep::Reply { .. }
            | ScenarioStep::Waiting { .. }
            | ScenarioStep::Emits { .. }
            | ScenarioStep::Failed(_)
            | ScenarioStep::Done
            | ScenarioStep::Crash => bail!("{APART}"),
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
        let blocked = match step {
            ScenarioStep::Choose { blocked, .. } => blocked.as_ref(),
            ScenarioStep::Stuck { reason, .. } => Some(reason),
            _ => None,
        };
        let undo = matches!(step, ScenarioStep::Stuck { .. });
        self.went(&result, blocked, undo)?;
        ensure!(
            blocked.is_none() || journal.room("main")?.revision() == at,
            "Blocked decision changed the room"
        );
        self.holds(journal, scene)
    }

    /// What is `always` true still is, after a step that can change something.
    fn holds(&self, journal: &Journal, scene: &Scene) -> Result<()> {
        if self.program.invariants.is_empty() {
            return Ok(());
        }
        let room = journal.room("main")?;
        let state = &room.snapshot(room.revision())?.state;
        let state = state.at(Some(scene.clock.clone()));
        self.program.check_invariants(&state)
    }

    fn caller<'a>(&self, cast: &'a Cast, name: &str) -> &'a Actor {
        cast.caller(self.program.drilled_from(name))
    }

    /// Whether a decision or a call went through, or else was blocked with
    /// these words. An undo has more reasons not to than the rules of the app.
    fn went(&self, result: &Reply, blocked: Option<&String>, undo: bool) -> Result<()> {
        if let Some(reason) = blocked {
            let ruled = result.status == 422 || undo && result.status != 200;
            ensure!(
                ruled && result.body["error"] == *reason,
                "Expected the decision to be blocked with {reason:?}, got {}",
                result.body
            );
            return Ok(());
        }
        #[cfg(feature = "native")]
        let far = self.too_far();
        #[cfg(not(feature = "native"))]
        let far: Option<String> = None;
        ensure!(
            result.status == 200,
            "{}{}",
            result.body["error"].as_str().unwrap_or("This was refused."),
            far.map_or(String::new(), |far| format!(". {far}"))
        );
        Ok(())
    }
}

const APART: &str = "A drill that starts a fuse has no page. Write what somebody presses or reads there in a drill of its own.";

/// The fuse of a drill, and the rows that it works on.
struct Running {
    state: State,
    fuse: Option<Fuse>,
}

struct Fuse {
    before: State,
    call: Call,
    answers: Vec<Answer>,
    wait: Option<Wait>,
    effects: Vec<Effect>,
    failed: Option<String>,
}

impl Running {
    fn new(seed: &State) -> Self {
        Self {
            state: seed.clone(),
            fuse: None,
        }
    }

    fn fuse(&mut self) -> Result<&mut Fuse> {
        (self.fuse.as_mut()).context("No active fuse. Start one first, as in `start assign(1)`.")
    }

    /// It stops with a mistake that the drill doesn't expect.
    fn unexpected(&self) -> Result<()> {
        if let Some(code) = self.fuse.as_ref().and_then(|fuse| fuse.failed.as_ref()) {
            let expected = match code.as_str() {
                "Approval.Denied" => "denied".to_owned(),
                _ => format!("failed {code}"),
            };
            bail!(
                "Fuse failed with {code}. If that is how it should be, write `expect {expected}`."
            );
        }
        Ok(())
    }
}

impl App {
    /// Go on with the fuse, from its start and with every answer so far.
    fn advance(&self, running: &mut Running) -> Result<()> {
        let fuse = running.fuse()?;
        let (call, answers) = (fuse.call.clone(), &fuse.answers);
        let done = (self.program).execute(&fuse.before, 1, call, &self.grants, answers);
        match done {
            Ok(done) => {
                fuse.wait = done.wait;
                fuse.effects = done.entry.effects;
                fuse.failed = None;
                if fuse.wait.is_none() {
                    self.program.check_invariants(&done.state)?;
                    running.state = done.state;
                }
            }
            Err(error) => {
                let Some(failure) = error.downcast_ref::<Failure>() else {
                    return Err(error);
                };
                fuse.wait = None;
                fuse.effects.clear();
                fuse.failed = Some(failure.0.clone());
            }
        }
        Ok(())
    }

    fn fuse_step(
        &self,
        running: &mut Running,
        step: &ScenarioStep,
        scene: &mut Scene,
    ) -> Result<()> {
        if !matches!(step, ScenarioStep::Failed(_)) {
            running.unexpected()?;
        }
        let now = self.when(Some(&scene.clock))?;
        let mut current = running.state.at(now);
        current.me = Some(Me::from(scene.cast(None).human.id.as_str()));
        let values = |args: &Assignments| {
            let state = running.state.at(Some(scene.clock.clone()));
            self.program.scenario_values(args, &state, &Row::new())
        };
        match step {
            ScenarioStep::Clock(now) => scene.clock.now.clone_from(now),
            ScenarioStep::Me(name) => scene.me = Some(name.clone()),
            ScenarioStep::Given { .. } => {}
            ScenarioStep::Start {
                channel,
                action,
                args,
            } => {
                let call = Call {
                    channel: channel.clone(),
                    action: action.clone(),
                    args: values(args)?,
                };
                running.fuse = Some(Fuse {
                    before: current,
                    call,
                    answers: vec![],
                    wait: None,
                    effects: vec![],
                    failed: None,
                });
                self.advance(running)?;
            }
            ScenarioStep::Reply { effect, value } => {
                let value = self.program.scenario_value(value, &current)?;
                let fuse = running.fuse()?;
                let wait = fuse
                    .wait
                    .clone()
                    .context("The fuse is not waiting for a reply.")?;
                let waits = &wait.effect;
                if let Some(expected) = effect {
                    ensure!(
                        waits == expected,
                        "Expected fuse to wait on {expected}, but it is waiting on {waits}"
                    );
                }
                let output = self.program.outputs.get(waits);
                let output = output.with_context(|| format!("{waits} has no reply type"))?;
                ensure!(
                    output.accepts(&self.program, &value),
                    "{waits} can't give {}. It has another type of reply.",
                    written(&value)
                );
                fuse.answers.push(Answer {
                    request: wait,
                    value,
                });
                self.advance(running)?;
            }
            ScenarioStep::Approve | ScenarioStep::Reject(_) => {
                let fuse = running.fuse()?;
                let wait = fuse
                    .wait
                    .clone()
                    .context("The fuse is not waiting for approval.")?;
                ensure!(
                    wait.provider == "approval",
                    "The fuse waits for {} from {}, and not for an approval. Write `reply` for that.",
                    wait.effect,
                    wait.provider
                );
                fuse.answers.push(Answer {
                    request: wait,
                    value: matches!(step, ScenarioStep::Approve).into(),
                });
                self.advance(running)?;
            }
            ScenarioStep::Crash => {
                let fuse = running.fuse()?;
                let wait = fuse.wait.as_ref();
                let wait = wait.context("`crash` requires the fuse to be paused at a wait.")?;
                let (call, answers) = (fuse.call.clone(), &fuse.answers);
                let again = (self.program).execute(&fuse.before, 1, call, &self.grants, answers)?;
                ensure!(
                    again.wait.as_ref() == Some(wait),
                    "After crash and replay, the fuse waits for something else than {}",
                    wait.effect
                );
                ensure!(
                    again.entry.effects == fuse.effects,
                    "After crash and replay, emitted effects changed"
                );
            }
            ScenarioStep::Waiting { effect, args } => {
                let expected = values(args)?;
                let fuse = running.fuse()?;
                let wait = fuse.wait.as_ref();
                let wait = wait.with_context(|| {
                    format!("Expected fuse to wait on {effect}, but it finished.")
                })?;
                ensure!(
                    wait.effect == *effect,
                    "Expected fuse to wait on {effect}, got {}",
                    wait.effect
                );
                for (key, value) in expected {
                    let got = wait.args.get(&key);
                    ensure!(
                        got == Some(&value),
                        "Signal {effect} differs at `{key}`: expected {}, got {}",
                        written(&value),
                        got.map_or("none".into(), written)
                    );
                }
            }
            ScenarioStep::Emits { effect, args } => {
                let expected = values(args)?;
                let sent = &running.fuse()?.effects;
                let fits = |it: &&Effect| {
                    it.effect == *effect && expected.iter().all(|(k, v)| it.args.get(k) == Some(v))
                };
                if !sent.iter().any(|it| fits(&it)) {
                    let sent = sent.iter().map(|it| self.call(&it.effect, &it.args, &[]));
                    let sent: Vec<_> = sent.collect();
                    bail!(
                        "Expected fuse to emit {}, got {}",
                        self.call(effect, &expected, &[]),
                        match sent.is_empty() {
                            true => "nothing".into(),
                            false => few(sent, 8),
                        }
                    );
                }
            }
            ScenarioStep::Failed(expected) => {
                let failed = running.fuse()?.failed.take();
                let failed = failed.with_context(|| {
                    format!("Expected fuse to fail with {expected}, but it did not fail.")
                })?;
                ensure!(
                    failed == *expected,
                    "Expected fuse to fail with {expected}, got {failed}"
                );
            }
            ScenarioStep::Done => {
                if let Some(wait) = &running.fuse()?.wait {
                    bail!(
                        "Expected fuse to be done, but it is still waiting on {}",
                        wait.effect
                    );
                }
            }
            // What the rows are now that it is done.
            ScenarioStep::Answers { name, args, value } => {
                let args = values(args)?;
                let value = self.program.scenario_value(value, &current)?;
                let gives = self.answers(name, &args, &current)?;
                let call = self.call(name, &args, &[]);
                ensure!(gives == value, other_than(&call, &gives, &value));
            }
            _ => bail!("{APART}"),
        }
        Ok(())
    }
}
