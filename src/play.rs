//! A player is an isolated fork of a trusted seed. The only portable input
//! is a list of decisions. Never accept saved rows, scores or rendered HTML.
#[cfg(feature = "native")]
use crate::runtime::{Act, Again, Call, Halt};
use crate::{
    language::{Kind, Names, Program},
    runtime::{
        Choice, Clock, Decision, Drawing, Field, Files, Listed, Projection, Row, State, YOU, saying,
    },
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[cfg(any(feature = "native", feature = "realtime"))]
pub mod realtime;

const FORMAT: u32 = 1;
pub const MAX_STEPS: usize = 128;
pub const MAX_RUN_BYTES: usize = 256 * 1024;
pub const TOO_LARGE: &str = "A run holds up to 256 KB, and this is more.";

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Run {
    pub format: u32,
    pub workspace: String,
    pub fingerprint: String,
    pub steps: Vec<Decision>,
    /// When it began, for a program that asks for the date or rolls dice. All
    /// of a run happens at that moment, so it ends the same way every time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<Clock>,
    /// Two buttons can do the same. For a step where it wasn't the first of
    /// them, how many stand before the one that somebody pressed.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub others: BTreeMap<usize, usize>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Request {
    pub run: Option<Run>,
    pub at: Option<usize>,
    pub choose: Vec<Decision>,
    pub picks: Vec<usize>,
    /// Values for editable fields of the last numbered choice, if it is a form.
    pub fields: Option<Row>,
    /// Batched mode. One object per new pick, including {} for a button.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub submissions: Vec<Row>,
    /// The moment of a run that begins with this.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clock: Option<Clock>,
}

#[derive(Debug)]
pub struct FieldError {
    pub field: String,
    message: String,
}

impl std::fmt::Display for FieldError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for FieldError {}

#[derive(Debug, Serialize, PartialEq)]
pub struct Frame {
    pub title: String,
    pub run: Run,
    pub history: Vec<String>,
    /// What the last decision says to whoever made it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub said: Vec<String>,
    /// Form labels as they appeared when each decision was made.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub inputs: BTreeMap<usize, Vec<Field>>,
    /// For each linked metric, the checkpoint immediately before its cited write.
    pub origins: BTreeMap<String, usize>,
    /// What a loop drew each choice for. Only the page in a browser needs it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<String>,
    #[serde(flatten)]
    pub projection: Projection,
}

pub struct Player {
    app: Program,
    seed: State,
    fingerprint: String,
    grants: Names,
}

impl Projection {
    /// Visible evidence without any layout instructions or hidden rows.
    pub fn evidence(&self) -> Vec<String> {
        fn collect(nodes: &[Value], lines: &mut Vec<String>) {
            for part in nodes {
                if let Some(line) = cells(part) {
                    lines.push(line.join(" | "));
                }
                if let Some(children) = part["children"].as_array() {
                    if matches!(part["kind"].as_str(), Some("tab" | "details")) {
                        lines.extend(part["text"].as_str().map(str::to_owned));
                    }
                    collect(children, lines);
                    continue;
                }
                let Some(text) = part["text"].as_str() else {
                    continue;
                };
                let line = match part["kind"].as_str() {
                    Some("metric") => continue,
                    Some("fact") => {
                        format!("{text} · {}", part["value"].as_str().unwrap_or_default())
                    }
                    Some("bar") => {
                        let unit = part["unit"].as_str().unwrap_or_default();
                        let digits = part["decimals"].as_u64().map(|digits| digits as u32);
                        let money = crate::runtime::before(unit);
                        let [from, to, of] = ["from", "to", "of"].map(|end| {
                            let number = part[end].as_i64().unwrap_or_default();
                            match digits {
                                _ if money => crate::runtime::measured(number, digits, unit),
                                Some(digits) => crate::runtime::decimal(number, digits),
                                None => number.to_string(),
                            }
                        });
                        let after = if money { "" } else { &format!(" {unit}") };
                        format!("{text} · {from}–{to} / {of}{after}")
                    }
                    Some("save") => {
                        format!("{text} · {}", part["file"].as_str().unwrap_or_default())
                    }
                    _ => text.to_owned(),
                };
                lines.push(line);
            }
        }
        let mut evidence = vec![];
        collect(&self.elements, &mut evidence);
        evidence
    }

    /// The files that somebody can ask for, by their number.
    pub(crate) fn saves(&self) -> Value {
        let files = self.files.iter().enumerate();
        let files =
            files.map(|(at, file)| json!({"number":at + 1,"label":file.label,"file":file.name}));
        files.collect()
    }
}

/// What the page says at the end of a bar that stands among these parts. From 0
/// that is how much of how much. Bars next to each other with one whole are a
/// chart, where only their own number says something. As `barText` in the page.
pub fn bar_text(bar: &Value, among: &[Value]) -> String {
    let number = |name: &str| bar[name].as_i64().unwrap_or_default();
    let (from, to, of) = (number("from"), number("to"), number("of"));
    let unit = bar["unit"].as_str().unwrap_or_default();
    let digits = bar["decimals"].as_u64().map(|digits| digits as u32);
    let said = |value: i64, unit: &str| crate::runtime::measured(value, digits, unit);
    let bars = among.iter().filter(|part| part["kind"] == "bar");
    let chart = bars.clone().count() > 1 && bars.clone().all(|other| other["of"] == bar["of"]);
    // Its unit or its name can say of how much already.
    let bare = |text: &str| text.trim_matches(['.', ',']).replace(',', "");
    let name = bar["text"].as_str().unwrap_or_default();
    let mut names = name.split(|c: char| !c.is_ascii_digit() && !",.".contains(c));
    let worded = ["of ", "/ "].iter().any(|word| unit.starts_with(word))
        || names.any(|name| bare(name) == bare(&said(of, "")));
    if chart || from != 0 || of <= 0 || unit == "%" || worded {
        return said(to.saturating_sub(from), unit);
    }
    let money = crate::runtime::before(unit);
    format!(
        "{} / {}",
        said(to, if money { unit } else { "" }),
        said(of, unit)
    )
}

/// The names of the columns of a `table`, or the values of one of its rows.
pub fn cells(part: &Value) -> Option<Vec<&str>> {
    let line = part["columns"].as_array().or(part["cells"].as_array())?;
    Some(line.iter().filter_map(Value::as_str).collect())
}

impl Frame {
    /// Choice numbers are ephemeral. Saved steps remain typed.
    pub fn brief(&self) -> Value {
        let evidence = self.projection.evidence();
        let choices:Vec<_> = self.projection.choices.iter().enumerate().map(|(i,c)| {
            let mut option = json!({"number":i+1,"label":c.label,"detail":c.detail.as_deref().unwrap_or_default()});
            if let Some(confirm) = &c.confirm {
                option["confirm"] = json!(confirm);
            }
            if !c.fields.is_empty() {
                option["fields"] = json!(c.fields);
            }
            option
        }).collect();
        let mut brief = json!({"title":self.title,"evidence":evidence,"choices":choices,"history":self.history,
            "metrics":self.projection.metrics,"origins":self.origins,"run":self.run});
        if !self.projection.files.is_empty() {
            brief["files"] = self.projection.saves();
        }
        if !self.projection.notices.is_empty() {
            brief["notices"] = json!(self.projection.notices);
        }
        if !self.projection.facts.is_empty() {
            brief["facts"] = json!(self.projection.facts);
        }
        if !self.projection.decimals.is_empty() {
            brief["decimals"] = json!(self.projection.decimals);
        }
        if !self.projection.units.is_empty() {
            brief["units"] = json!(self.projection.units);
        }
        saying(brief, &self.said)
    }
}

impl Program {
    pub(crate) fn validate_fields(&self, choice: &Choice, decision: &Decision) -> Result<()> {
        for field in &choice.fields {
            let valid = decision.args.get(&field.name).is_some_and(|value| {
                let blank = value.as_str().is_some_and(|text| text.trim().is_empty());
                let listed = |list: &Vec<Listed>| list.iter().any(|row| *value == row.value);
                field.kind.accepts(self, value)
                    && (field.optional || !blank)
                    && (value.is_null() || field.choices.as_ref().is_none_or(|list| listed(list)))
            });
            if !valid {
                let label = &field.label;
                let message = match field.kind.inner() {
                    _ if field.optional && !decision.args.contains_key(&field.name) => {
                        format!("“{label}” can stay empty. Send null for it.")
                    }
                    _ if field.choices.is_some() => {
                        format!("Choose one of the list for “{label}”.")
                    }
                    Kind::Int if field.decimals.is_some() => {
                        format!("Enter an amount for “{label}”.")
                    }
                    Kind::Int => format!("Enter a whole number for “{label}”."),
                    Kind::Bool => format!("Choose yes or no for “{label}”."),
                    Kind::Named(_) => format!("Choose a listed option for “{label}”."),
                    Kind::Date => format!("Enter a date for “{label}”, such as 2026-07-31."),
                    Kind::Time => format!("Enter a time for “{label}”, such as 14:05."),
                    Kind::DateTime => {
                        format!(
                            "Enter a date and a time for “{label}”, such as 2026-07-31T14:05:00."
                        )
                    }
                    _ if !field.file.is_empty() => {
                        format!("Give the text of a file for “{label}”.")
                    }
                    _ => format!("Enter text for “{label}”."),
                };
                return Err(FieldError {
                    field: field.name.clone(),
                    message,
                }
                .into());
            }
        }
        Ok(())
    }
}
impl Player {
    pub fn new(app: Program, mut seed: State, grants: Names) -> Result<Self> {
        seed.clock = app.uses_clock.then(Clock::fixed);
        seed.me = app.uses_me.then(|| YOU.into());
        ensure!(
            !app.actions.values().any(|a| a.proposal),
            "Proposals require a shared session. Use serve."
        );
        ensure!(
            app.screen.is_some(),
            "{} has no page to play. Add one, or use `frag run` for what has `pub(cli)`.",
            app.workspace
        );
        // Pin semantics, including seeds and access, rather than formatting or file paths.
        let fingerprint = crate::digest(&(FORMAT, &app, &seed, &grants))?;
        Ok(Self {
            app,
            seed,
            fingerprint,
            grants,
        })
    }

    pub fn examples(&self) -> Result<BTreeMap<String, Run>> {
        self.app
            .examples
            .keys()
            .map(|name| Ok((name.clone(), self.example(name)?)))
            .collect()
    }
    pub fn example(&self, name: &str) -> Result<Run> {
        let example = self
            .app
            .examples
            .get(name)
            .with_context(|| format!("Unknown example {name}"))?;
        let (choose, expected) = self.app.example_inputs(example, &self.seed)?;
        let mut step = None;
        let (frame, _) = self
            .play_tracked(
                Request {
                    choose,
                    ..Default::default()
                },
                "web",
                &mut step,
            )
            .with_context(|| format!("In example {name}"))
            .with_context(|| {
                step.map_or_else(
                    || example.location.clone(),
                    |i| example.choices[i].0.clone(),
                )
            })?;
        if !frame.projection.choices.is_empty() {
            return Err(anyhow::anyhow!(
                "Example {name} ends before the last decision"
            ))
            .with_context(|| example.location.clone());
        }
        for (metric, target) in expected {
            let location = || example.expected[&metric].0.clone();
            let actual = frame
                .projection
                .metrics
                .get(&metric)
                .with_context(|| format!("Example {name} did not show metric {metric}"))
                .with_context(location)?;
            if *actual != target {
                return Err(anyhow::anyhow!(
                    "Example {name} expected {metric} == {target}, got {actual}"
                ))
                .with_context(location);
            }
        }
        Ok(frame.run)
    }

    pub fn play(&self, request: Request, channel: &str) -> Result<Frame> {
        Ok(self.play_tracked(request, channel, &mut None)?.0)
    }

    /// The same for a person, with what is in these files on the page.
    fn with_files(&self, request: Request, files: Files) -> Result<Frame> {
        let (mut frame, state) = self.play_tracked(request, "web", &mut None)?;
        if !frame.projection.files.is_empty() {
            let drawing = Drawing {
                paint: files == Files::All,
                files,
                ..Drawing::default()
            };
            frame.projection = (self.app).project_target(&state, &self.grants, "web", drawing)?;
        }
        Ok(frame)
    }

    /// A page that nobody can ask for a file later, so it has all of them.
    pub fn still(&self, request: Request) -> Result<Frame> {
        self.with_files(request, Files::All)
    }

    /// What is in the file with this number.
    pub fn file(&self, request: Request, number: usize) -> Result<Value> {
        let page = self.with_files(request, Files::One(number))?.projection;
        let file = page.files.into_iter().find(|file| file.text.is_some());
        let file = file.with_context(|| format!("There is no file {number} on this page"))?;
        Ok(json!({"file":file.name,"text":file.text}))
    }

    /// The error of a step that takes too much, with the line that does.
    #[cfg(feature = "native")]
    fn blamed(
        &self,
        error: anyhow::Error,
        before: State,
        version: i64,
        decision: &Decision,
        channel: &str,
    ) -> anyhow::Error {
        let error = Halt::repeats(error, || Again {
            state: before,
            channel: channel.into(),
            far: false,
            act: Some(Act {
                version,
                call: Call {
                    channel: channel.into(),
                    action: decision.action.clone(),
                    args: decision.args.clone(),
                },
                answers: vec![],
            }),
        });
        self.app.blamed(error, &self.grants)
    }

    /// The page, which only gets a layout if somebody looks at it.
    fn shown(&self, state: &State, channel: &str, last: bool) -> Result<Projection> {
        let page = self.app.project_frame(state, &self.grants, channel, last);
        #[cfg(feature = "native")]
        let page = page.map_err(|error| self.app.blamed(error, &self.grants));
        page
    }

    /// Why somebody who plays in a terminal misses what is on the page.
    fn not_here(&self, state: &State, channel: &str, offered: usize, name: Option<&str>) -> String {
        let elsewhere = |name: &str| {
            let action = self.app.actions.get(name);
            action.is_some_and(|action| !action.channels.contains(channel))
        };
        let page = self.app.project_frame(state, &self.grants, "web", true);
        let mut names: Vec<_> = page.iter().flat_map(|page| &page.choices).collect();
        names.retain(|choice| {
            let action = &choice.decision.action;
            elsewhere(action) && name.is_none_or(|name| name == action)
        });
        let mut names: Vec<_> = names.iter().map(|it| &*it.decision.action).collect();
        names.sort_unstable();
        names.dedup();
        match &names[..] {
            [one, ..] if channel != "web" && offered == 0 => {
                let here = match channel {
                    "agent" => "an agent",
                    _ => "`frag play`",
                };
                let mut channels: Vec<_> = self.app.actions[*one].channels.iter().collect();
                channels.sort_by_key(|it| *it != "web");
                let channels: String = channels.iter().map(|it| format!("{it}, ")).collect();
                format!(
                    ". The page has {}, but not for {here}. Write `pub({channels}{channel}) spark {one}` to play it here too.",
                    names.join(", ")
                )
            }
            _ => String::new(),
        }
    }

    fn play_tracked(
        &self,
        request: Request,
        channel: &str,
        step: &mut Option<usize>,
    ) -> Result<(Frame, State)> {
        ensure!(
            matches!(channel, "cli" | "agent" | "web"),
            "Unknown channel"
        );
        let mut run = request.run.unwrap_or_else(|| Run {
            format: FORMAT,
            workspace: self.app.workspace.clone(),
            fingerprint: self.fingerprint.clone(),
            steps: vec![],
            clock: request.clock,
            others: BTreeMap::new(),
        });
        // Whoever opens somebody's run sees their moment.
        run.clock = match self.seed.clock.clone() {
            Some(fixed) => run.clock.or(Some(fixed)),
            None => None,
        };
        ensure!(run.format == FORMAT, "Unsupported run format");
        ensure!(
            run.workspace == self.app.workspace && run.fingerprint == self.fingerprint,
            "This run belongs to a different workspace, version, seed or grant set. Open the original player."
        );
        ensure!(run.steps.len() <= MAX_STEPS, "Run too long");
        if let Some(at) = request.at {
            ensure!(at <= run.steps.len(), "No checkpoint {at} in this run");
            run.steps.truncate(at);
            run.others.retain(|step, _| *step < at);
        }
        ensure!(
            request.choose.is_empty() || request.picks.is_empty(),
            "Use all numbered choices or all named actions"
        );
        ensure!(
            request.fields.is_none() || !request.picks.is_empty(),
            "Supply a numbered choice with form fields"
        );
        ensure!(
            request.submissions.is_empty()
                || (request.fields.is_none() && request.submissions.len() == request.picks.len()),
            "Provide one submission per pick, or fields for the final pick only"
        );
        let known = run.steps.len();
        run.steps.extend(request.choose);
        let count = run.steps.len() + request.picks.len();
        ensure!(
            count <= MAX_STEPS,
            "A portable run can contain at most {MAX_STEPS} decisions"
        );
        if !run.steps.is_empty() {
            ensure!(serde_json::to_vec(&run)?.len() <= MAX_RUN_BYTES, TOO_LARGE);
        }

        let mut state = self.seed.at(run.clock.clone());
        // A run can be from before there were limits. What somebody does with
        // it now may take only so much memory.
        state.limited |= count == 0;
        let mut history = Vec::with_capacity(count);
        run.steps.reserve(request.picks.len());
        let mut inputs = BTreeMap::new();
        let mut said = vec![];
        let mut projection = self.shown(&state, channel, count == 0)?;
        let prefix = run.steps.len();
        for i in 0..count {
            *step = Some(i);
            state.limited |= i >= known;
            if i >= prefix {
                let n = request.picks[i - prefix];
                let choice = n
                    .checked_sub(1)
                    .and_then(|index| projection.choices.get(index))
                    .with_context(|| {
                        let offered = projection.choices.len();
                        let why = self.not_here(&state, channel, offered, None);
                        format!("Choice {n} is unavailable at checkpoint {i}{why}")
                    })?;
                let mut decision = choice.decision.clone();
                let fields = if !request.submissions.is_empty() {
                    request.submissions.get(i - prefix)
                } else if i + 1 == count {
                    request.fields.as_ref()
                } else {
                    None
                };
                if let Some(fields) = fields {
                    for (key, value) in fields {
                        let field = choice.fields.iter().find(|f| &f.name == key);
                        let field = field.with_context(|| {
                            format!("{key} is not an editable field of choice {n}")
                        })?;
                        decision.args.insert(key.clone(), field.entered(value));
                    }
                }
                let mut same = projection.choices.iter().filter(|c| c.matches(&decision));
                let place = same.position(|other| other == choice);
                if let Some(place @ 1..) = place {
                    run.others.insert(i, place);
                }
                run.steps.push(decision);
            }
            let decision = &run.steps[i];
            let choice = projection
                .choices
                .iter()
                .filter(|c| c.matches(decision))
                .nth(run.others.get(&i).copied().unwrap_or_default())
                .with_context(|| {
                    let action = &decision.action;
                    let why = self.not_here(&state, channel, 0, Some(action));
                    format!("{action} is not offered with those arguments at checkpoint {i}{why}")
                })?;
            self.app.validate_fields(choice, decision)?;
            history.push(choice.label.clone());
            if !choice.fields.is_empty() {
                inputs.insert(i, choice.fields.clone());
            }
            // Dice fall differently each time, and the same way for everybody
            // who plays this run again.
            if let Some(clock) = &mut state.clock {
                clock.seed = clock.seed.wrapping_add(1);
            }
            // Seed rows have version 1. Steps are numbered from 1 in the UI.
            let version = i as i64 + 2;
            // Only the last one can take too much, or this had stopped before.
            #[cfg(feature = "native")]
            let before = (i + 1 == count).then(|| state.clone());
            let done = (self.app).play_step(state, version, decision, channel, &self.grants);
            #[cfg(feature = "native")]
            let done = done.map_err(|error| match before {
                Some(before) => self.blamed(error, before, version, decision, channel),
                None => error,
            });
            (state, said) =
                done.with_context(|| format!("Performing {} at checkpoint {i}", decision.action))?;
            projection = self.shown(&state, channel, i + 1 == count)?;
        }
        if !request.picks.is_empty() || run.steps.is_empty() {
            ensure!(serde_json::to_vec(&run)?.len() <= MAX_RUN_BYTES, TOO_LARGE);
        }
        let mut origins = BTreeMap::new();
        for (name, revision) in &projection.revisions {
            ensure!(
                (1..=run.steps.len() as i64 + 1).contains(revision),
                "Metric {name} refers to a revision outside this run"
            );
            if *revision > 1 {
                origins.insert(name.clone(), *revision as usize - 2);
            }
        }
        let frame = Frame {
            title: self.app.screen.as_ref().unwrap().title.clone(),
            origins,
            rows: vec![],
            run,
            inputs,
            history,
            said,
            projection,
        };
        Ok((frame, state))
    }
}
