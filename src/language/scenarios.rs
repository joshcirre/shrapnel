//! Executable, role-aware scenarios for a shared screen. Each call is parsed
//! against the action signature and must also be visible at that checkpoint.
use super::{expressions::ContextTypes, *};
use crate::runtime::{NO_CLOCK, NOBODY, Row, State, calendar, weight, written};

#[derive(Debug, Serialize)]
pub enum ScenarioStep {
    Choose {
        agent: bool,
        action: String,
        args: Assignments,
        blocked: Option<String>,
    },
    /// Call an action by its name, as from a terminal or a device, or ask a
    /// function.
    Call {
        name: String,
        args: Assignments,
        blocked: Option<String>,
    },
    /// What the last call gave back.
    Gives(Expr),
    /// What a function gives on the rows of this moment.
    Answers {
        name: String,
        args: Assignments,
        value: Expr,
    },
    Approve,
    Reject(String),
    Pending,
    Preview {
        action: String,
        effect: String,
        args: Assignments,
    },
    Stale,
    Clear,
    Metric(String, i64),
    /// What a `fact` says.
    Fact(String, String),
    /// Whether these words are on the page.
    Says {
        text: String,
        not: bool,
    },
    /// Whether the last decision said these words to whoever made it.
    Said {
        text: String,
        not: bool,
    },
    /// Whether the page tells whoever it is for exactly this.
    Notifies {
        text: String,
        not: bool,
    },
    /// Whether the page offers a file with this name, which has this line.
    Saves {
        file: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        line: Option<String>,
        not: bool,
    },
    /// Whether the page lets a person do this.
    Offers {
        action: String,
        args: Assignments,
        not: bool,
    },
    /// What the clock on the wall says from here on, as a moment.
    Clock(String),
    /// A person presses Undo, or Redo.
    Undo,
    Redo,
    /// Start a resumable fuse (`start assign(1)` or `cli assign(1)`).
    Start {
        channel: String,
        action: String,
        args: Assignments,
    },
    /// Supply a typed reply to a waiting signal.
    Reply {
        #[serde(skip_serializing_if = "Option::is_none")]
        effect: Option<String>,
        value: Expr,
    },
    /// Assert a fuse is waiting on this signal (optionally checking args).
    Waiting {
        effect: String,
        args: Assignments,
    },
    /// Assert a fuse emitted this effect (optionally checking args).
    Emits {
        effect: String,
        args: Assignments,
    },
    /// Assert a fuse failed with this declared error variant (`Problem.NotFailed`).
    Failed(String),
    /// Assert a fuse finished without waiting or failing.
    Done,
    /// Drop execution state, replay from the initial seed + answers, and verify the same wait.
    Crash,
    /// The same, and it is refused for this reason.
    Stuck {
        redo: bool,
        reason: String,
    },
    /// Whether the page lets a person do that.
    Goes {
        redo: bool,
        not: bool,
    },
    /// Who does and sees what comes after this.
    Me(String),
    /// A row that is there at the start. What the seed has in this table is not.
    /// Without a row, the table begins empty.
    Given {
        table: String,
        row: Option<Row>,
    },
}

/// Whether people can be called this. Two that only differ in their capitals
/// are the same person.
pub fn is_person(name: &str) -> bool {
    (1..=60).contains(&name.chars().count())
        && name.trim() == name
        && !name.chars().any(char::is_control)
}

/// Whether a drill starts a fuse. Then it has no page to look at.
pub fn about_a_fuse(steps: &[(Location, ScenarioStep)]) -> bool {
    steps.iter().any(|(_, step)| step.is_fuse_step())
}

/// What a drill does, as far as it is read.
#[derive(Default)]
struct Script {
    steps: Vec<(Location, ScenarioStep)>,
    /// Which round of a loop each step is part of, up to the last one that is.
    rounds: Vec<String>,
    assertions: usize,
    /// What the last call gives back.
    gives: Option<Kind>,
    /// Whether a fuse was started.
    fuse: bool,
    /// The draft that waits.
    pending: Option<String>,
    /// Where each loop is, and whether it ever had something to go over.
    loops: BTreeMap<usize, bool>,
    /// How many rounds those had so far.
    done: usize,
}

/// What the name of a loop holds in the round that is read now.
pub(super) struct Round {
    pub name: String,
    pub value: Value,
    /// Both of them for a person, as in `hour = 20`.
    said: String,
}

impl Round {
    fn new(name: &str, value: Value) -> Self {
        let mut said = format!("{name} = {}", written(&value));
        if let Some((end, _)) = said.char_indices().nth(80) {
            said.truncate(end);
            said.push('…');
        }
        let name = name.to_owned();
        Self { name, value, said }
    }
}

/// Enough for a month with something every hour. Each step draws the page, and
/// an app that somebody opens runs its drills first.
const MOST: usize = 1000;
const TOO_LONG: &str = "The loops of a drill make 1,000 steps at most. For more rows, let one action add many of them.";

/// How much the values of all rounds can hold together.
const HELD: u64 = 16 * 1024 * 1024;

impl Script {
    fn add(&mut self, location: Location, step: ScenarioStep, rounds: &[Round]) {
        self.steps.push((location, step));
        if !rounds.is_empty() {
            self.rounds.resize(self.steps.len() - 1, String::new());
            let rounds: Vec<_> = rounds.iter().map(|round| round.said.as_str()).collect();
            self.rounds.push(rounds.join(", "));
        }
    }
}

impl ScenarioStep {
    /// Whether it is about a fuse that was started in the drill.
    pub fn is_fuse_step(&self) -> bool {
        matches!(
            self,
            Self::Start { .. }
                | Self::Reply { .. }
                | Self::Waiting { .. }
                | Self::Emits { .. }
                | Self::Failed(_)
                | Self::Done
                | Self::Crash
        )
    }

    /// Whether it takes a page, where somebody presses or reads something.
    pub(super) fn looks(&self) -> bool {
        !matches!(
            self,
            Self::Call { .. }
                | Self::Gives(_)
                | Self::Answers { .. }
                | Self::Said { .. }
                | Self::Clock(_)
                | Self::Undo
                | Self::Redo
                | Self::Stuck { .. }
                | Self::Goes { .. }
                | Self::Me(_)
                | Self::Given { .. }
                | Self::Start { .. }
                | Self::Reply { .. }
                | Self::Waiting { .. }
                | Self::Emits { .. }
                | Self::Failed(_)
                | Self::Done
                | Self::Crash
        )
    }
}

impl Parser<'_> {
    /// `send(1)`, as somebody in that role could choose it.
    fn chosen(&mut self, cx: &ContextTypes, role: &str) -> Result<(String, Assignments)> {
        let p = cx.program;
        let action = self.name()?;
        self.site(self.pos - 1, Operation::Choose, &action);
        let Some(def) = p.actions.get(&action) else {
            self.pos -= 1;
            bail!("{}", self.unknown_action(p, &action));
        };
        let channel = if role == "human" { "web" } else { "agent" };
        if role == "human"
            && p.calls("cli")
                .chain(p.calls("http"))
                .any(|name| *name == action)
        {
            ensure!(
                def.channels.contains(channel),
                "{action} is not available to human in a {}, because no page can offer it. Call it by its name, as in `call {action}(…)`.",
                p.wording("scenario", "drill")
            );
        }
        ensure!(
            def.channels.contains(channel) && !def.workflow,
            "{action} is not available to {role} in a {}",
            p.wording("scenario", "drill")
        );
        let args = self.args(cx, &def.params)?;
        Ok((action, args))
    }

    /// `expect blocked "Why not."` after what somebody does.
    fn blocked(&mut self, cx: &ContextTypes, location: &mut Location) -> Result<Option<String>> {
        if self.peek() != "expect" || !self.next_is("blocked") {
            return Ok(None);
        }
        *location = self.position();
        self.expect("expect")?;
        self.expect("blocked")?;
        let reason = self
            .words(cx)
            .context("Give the exact rejection message after expect blocked")?;
        ensure!(
            !reason.trim().is_empty(),
            "Expected a nonempty rejection message"
        );
        Ok(Some(reason))
    }

    /// `start("acme", none)`, as somebody could call it from a terminal or a
    /// device. The kind is that of what it gives back.
    fn by_name(
        &mut self,
        cx: &ContextTypes,
        location: &mut Location,
    ) -> Result<(ScenarioStep, Option<Kind>)> {
        let p = cx.program;
        let start = self.pos;
        let name = self.name()?;
        let callable = p.callables().contains(&name);
        let (args, output) = match (p.actions.get(&name), p.functions.get(&name)) {
            (Some(action), _) if callable => {
                self.site(start, Operation::Choose, &name);
                (self.args(cx, &action.params)?, action.output.clone())
            }
            (_, Some(function)) if callable => {
                self.site(start, Operation::Call, &name);
                (self.args(cx, &function.params)?, function.output.clone())
            }
            (Some(_), _) => {
                self.pos = start;
                bail!(
                    "Nobody can call {name} by its name yet. Write `pub(web, cli) spark {name}`, or `http` for a device. For a button on the page, write `human {name}(…)`."
                );
            }
            (_, Some(_)) => {
                self.pos = start;
                bail!(
                    "Nobody can call {name} by its name yet. Write `pub(cli) fn {name}`, or `expect {name}(…) == …` to see what it gives."
                );
            }
            _ => {
                self.pos = start;
                bail!("{}", self.unknown_action(p, &name));
            }
        };
        let step = ScenarioStep::Call {
            name,
            args,
            blocked: self.blocked(cx, location)?,
        };
        Ok((step, output))
    }

    /// The function whose name begins here, before its brackets.
    fn asks<'p>(&self, p: &'p Program) -> Option<(String, &'p Function)> {
        let word = |at: usize| self.words.get(self.pos + at).map_or("", |word| word.1);
        let name = match (word(1), word(3)) {
            ("(", _) => word(0).to_owned(),
            (".", "(") => format!("{}.{}", word(0), word(2)),
            _ => return None,
        };
        let known = p.functions.get(&name)?;
        (!p.actions.contains_key(&name)).then_some((name, known))
    }

    /// `balance(none) == "Nobody owes anything."`
    fn answers(&mut self, cx: &ContextTypes, not: bool) -> Result<Option<ScenarioStep>> {
        let Some((name, function)) = self.asks(cx.program) else {
            return Ok(None);
        };
        let start = self.pos;
        let output = function.output.as_ref().filter(|_| !function.writes);
        let output = output
            .with_context(|| format!("{name} changes something. Test the `spark` that uses it."))?;
        ensure!(
            !function.params.iter().any(|(_, kind)| kind.has_row()),
            "{name} takes a row, which a drill can't write down. Test what the page or a `spark` does with it."
        );
        self.pos += if self.next_is("(") { 1 } else { 3 };
        self.site(self.pos - 1, Operation::Call, &name);
        let args = self.args(cx, &function.params)?;
        if not || self.peek() != "==" {
            self.pos = start;
            bail!(
                "Say what {name} gives, as in `expect {name}(…) == {}`",
                match output {
                    Kind::Bool if not => "false",
                    Kind::Bool => "true",
                    Kind::Int => "1",
                    _ => "\"…\"",
                }
            );
        }
        self.take()?;
        let value = self.expr(cx, output)?;
        Ok(Some(ScenarioStep::Answers { name, args, value }))
    }

    /// What follows `expect`, where it isn't a word such as `pending`.
    fn expected(
        &mut self,
        cx: &ContextTypes,
        gives: Option<&Kind>,
    ) -> Result<Option<ScenarioStep>> {
        let not = self.eat("not");
        if let Some(step) = self.answers(cx, not)? {
            return Ok(Some(step));
        }
        if self.peek() == "gives" && !self.next_is("(") {
            ensure!(
                !not,
                "Say what it gives instead, as in `expect gives false`"
            );
            let kind = gives.context(
                "`expect gives` stands behind the call of a `spark` or `fn` that gives something back, as in `call check(\"1234\") expect gives true`",
            )?;
            self.pos += 1;
            return Ok(Some(ScenarioStep::Gives(self.expr(cx, kind)?)));
        }
        if self.next_is("(") && identifier_token(self.peek()) {
            let (action, args) = self.chosen(cx, "human")?;
            return Ok(Some(ScenarioStep::Offers { action, args, not }));
        }
        if let word @ ("undo" | "redo") = self.peek() {
            let redo = word == "redo";
            self.pos += 1;
            return Ok(Some(ScenarioStep::Goes { redo, not }));
        }
        let next = self.words.get(self.pos + 1).map_or("", |next| next.1);
        if self.peek() == "says"
            && (next.starts_with('"') || !cx.program.actions.contains_key("says"))
        {
            self.pos += 1;
            let text = self
                .words(cx)
                .context("Say which words, as in `expect says \"Saved.\"`")?;
            ensure!(!text.trim().is_empty(), "Give some text to look for");
            return Ok(Some(ScenarioStep::Said { text, not }));
        }
        if self.peek() == "notifies"
            && (next.starts_with('"') || !cx.program.actions.contains_key("notifies"))
        {
            self.pos += 1;
            let text = self.words(cx).context(
                "Say what somebody hears, as in `expect notifies \"The tea is ready.\"`",
            )?;
            ensure!(!text.trim().is_empty(), "Give some text to look for");
            return Ok(Some(ScenarioStep::Notifies { text, not }));
        }
        if self.peek() == "saves"
            && (next.starts_with('"') || !cx.program.actions.contains_key("saves"))
        {
            self.pos += 1;
            let file = self
                .words(cx)
                .context("Say which file, as in `expect saves \"payments.csv\"`")?;
            let line = self.eat("with").then(|| {
                self.words(cx).context(
                    "Give a whole line of the file after `with`, as in `with \"Tea,4.50\"`",
                )
            });
            let line = line.transpose()?;
            return Ok(Some(ScenarioStep::Saves { file, line, not }));
        }
        if !self.peek().starts_with('"') {
            let word = self.peek();
            // An action can have the name of one of these. Then they still win,
            // because they meant this before an action could stand here.
            let state = [
                "pending", "preview", "stale", "clear", "blocked", "waiting", "asks", "emits",
                "failed", "fails", "denied", "done",
            ]
            .contains(&word);
            ensure!(
                state && !not || !cx.program.actions.contains_key(word),
                "Say with which values, as in `expect {}{word}(1)`",
                if not { "not " } else { "" }
            );
            ensure!(
                !not,
                "After `expect not` comes a text in quotes or an action, such as `send(1)`"
            );
            return Ok(None);
        }
        let here = self.pos;
        let text = self
            .words(cx)
            .context("Give the text that is on the page")?;
        if text.trim().is_empty() {
            self.pos = here;
            bail!("Give some text to look for");
        }
        if !self.eat("==") {
            const STEPS: &str = "agent human call approve reject me today now for expect }";
            ensure!(
                self.position().line > self.words[here].0
                    || STEPS.split(' ').any(|step| step == self.peek()),
                "Compare a metric or a fact with `==`. To look for a text, write only `expect {text:?}`"
            );
            return Ok(Some(ScenarioStep::Says { text, not }));
        }
        if not {
            let other = self.peek().to_owned();
            self.pos = here - 1;
            if other.starts_with('"') {
                bail!(
                    "Write `expect not {other}` if the page shouldn't say that anywhere, or say what it is instead, as in `expect {text:?} == \"…\"`"
                );
            }
            bail!("Say what it is instead, as in `expect {text:?} == 1`");
        }
        if !self.rounds.is_empty() {
            let start = self.pos;
            let (value, kind) = self.infer(cx, 0)?;
            if !matches!(kind, Kind::Int | Kind::Text) {
                self.pos = start;
                bail!(match kind.optional() {
                    true => cx.maybe(&value),
                    false => format!(
                        "Write it the way the page shows it, as in `== \"{{{}}}\"`",
                        self.peek()
                    ),
                });
            }
            let value = self.settled(cx, start, value)?;
            return Ok(Some(match value.as_i64() {
                Some(number) => ScenarioStep::Metric(text, number),
                None => ScenarioStep::Fact(text, value.as_str().unwrap_or_default().to_owned()),
            }));
        }
        if self.peek().starts_with('"') {
            let value = self.words(cx).context("Give the exact text of the fact")?;
            return Ok(Some(ScenarioStep::Fact(text, value)));
        }
        let negative = self.eat("-");
        let number = self
            .take()?
            .parse::<i64>()
            .ok()
            .context("Say which number or which text it is, as in `== 3` or `== \"Paid\"`")?;
        ensure!(
            self.peek() != ".",
            "Give the whole number that is stored, as in `== 1250` for 12.50"
        );
        let value = if negative { -number } else { number };
        ensure!(
            Kind::Int.accepts(cx.program, &value.into()),
            "Metric out of range"
        );
        Ok(Some(ScenarioStep::Metric(text, value)))
    }

    /// The steps up to the end of a drill, or of a loop in one.
    fn script(&mut self, cx: &ContextTypes, title: &str, script: &mut Script) -> Result<()> {
        let p = cx.program;
        let depth = self.open.len();
        while !self.eat("}") {
            if self.begins(depth) {
                self.pos = mistakes::end(&self.words, self.pos, false);
                continue;
            }
            let mut location = self.position();
            let step = match self.identifier()? {
                // Start a resumable fuse (`start assign(1)` or `cli assign(1)`).
                word @ ("start" | "cli") => {
                    let action = self.name()?;
                    self.site(self.pos - 1, Operation::Choose, &action);
                    let Some(def) = p.actions.get(&action) else {
                        self.pos -= 1;
                        bail!("{}", self.unknown_action(p, &action));
                    };
                    ensure!(
                        !p.fuses.contains_key(&action),
                        "{action} is on the page, so a drill presses its button, as in `human {action}(…)`. What it waits for is answered there too, or with `call` if that is a model."
                    );
                    ensure!(
                        def.workflow,
                        "{action} is not a {}. Use `human` or `agent` instead of `{word}`.",
                        p.wording("workflow", "fuse")
                    );
                    let channel = if word == "cli" {
                        ensure!(
                            def.channels.contains("cli"),
                            "{action} is not exposed to cli"
                        );
                        "cli".to_owned()
                    } else if def.channels.contains("cli") {
                        "cli".to_owned()
                    } else {
                        def.channels
                            .iter()
                            .next()
                            .cloned()
                            .unwrap_or_else(|| "cli".to_owned())
                    };
                    let args = self.args(cx, &def.params)?;
                    script.fuse = true;
                    ScenarioStep::Start {
                        channel,
                        action,
                        args,
                    }
                }
                "reply" => {
                    ensure!(
                        script.fuse,
                        "Place `reply` after starting a {} with `start` or `cli`",
                        p.wording("workflow", "fuse")
                    );
                    let effect = if self.next_is(".") {
                        let start_pos = self.pos;
                        let candidate = self.path()?;
                        if p.effects.contains_key(&candidate) {
                            Some(candidate)
                        } else {
                            self.pos = start_pos;
                            None
                        }
                    } else {
                        None
                    };
                    let value = if let Some(ref eff) = effect {
                        let output = p
                            .outputs
                            .get(eff)
                            .with_context(|| format!("{eff} does not return a reply"))?;
                        self.expr(cx, output)?
                    } else {
                        let (expr, _) = self.infer(cx, 0)?;
                        expr
                    };
                    ScenarioStep::Reply { effect, value }
                }
                "crash" => {
                    ensure!(
                        script.fuse,
                        "Place `crash` after starting a {} with `start` or `cli`",
                        p.wording("workflow", "fuse")
                    );
                    script.assertions += 1;
                    ScenarioStep::Crash
                }
                // An action with one of these names always has its brackets.
                role @ ("agent" | "human")
                    if ["undo", "redo"].contains(&self.peek()) && !self.next_is("(") =>
                {
                    let word = self.peek();
                    ensure!(
                        role == "human",
                        "An agent has nothing to {word}, because its decisions are drafts. Only a person does, as in `human {word}`"
                    );
                    let redo = self.take()? == "redo";
                    match self.blocked(cx, &mut location)? {
                        Some(reason) => {
                            script.assertions += 1;
                            ScenarioStep::Stuck { redo, reason }
                        }
                        None if redo => ScenarioStep::Redo,
                        None => ScenarioStep::Undo,
                    }
                }
                role @ ("agent" | "human") if self.peek().starts_with('"') => {
                    bail!(
                        "Say who it is on a line before this one, as in `me {}`, and then `{role} …`",
                        self.peek()
                    )
                }
                role @ ("agent" | "human") => {
                    let (action, args) = self.chosen(cx, role)?;
                    let blocked = self.blocked(cx, &mut location)?;
                    script.assertions += usize::from(blocked.is_some());
                    script.gives = None;
                    let proposal = p.actions[&action].proposal;
                    if blocked.is_none() && (role == "agent" || proposal) {
                        script.pending = Some(action.clone());
                    }
                    ScenarioStep::Choose {
                        agent: role == "agent",
                        action,
                        args,
                        blocked,
                    }
                }
                "call" => {
                    let (step, output) = self.by_name(cx, &mut location)?;
                    let stops = matches!(
                        step,
                        ScenarioStep::Call {
                            blocked: Some(_),
                            ..
                        }
                    );
                    script.assertions += usize::from(stops);
                    script.gives = output.filter(|_| !stops);
                    step
                }
                "for" => {
                    self.rounds(cx, title, script)?;
                    continue;
                }
                "approve" => ScenarioStep::Approve,
                "given" => self.begins_with(cx, script)?,
                "me" => {
                    let here = self.pos;
                    let name = self.words(cx).ok().filter(|name| is_person(name));
                    ScenarioStep::Me(name.with_context(|| {
                        self.pos = here;
                        "Say who it is, as in `me \"Maya\"`. A name has 1 to 60 characters, with no spaces around them"
                    })?)
                }
                word @ ("today" | "now") => {
                    let (kind, how) = match word {
                        "today" => (Kind::Date, "Say which day it is, as in `today 2026-07-31`"),
                        _ => (
                            Kind::DateTime,
                            "Say when it is, as in `now 2026-07-31T14:05`",
                        ),
                    };
                    let here = self.pos;
                    let value = self.expr(cx, &kind);
                    let value = value.and_then(|value| self.settled(cx, here, value));
                    let value = value.context(how)?;
                    let value = value.as_str().context(how)?;
                    ScenarioStep::Clock(match word {
                        "today" => format!("{value}T09:00:00"),
                        _ => value.to_owned(),
                    })
                }
                "reject" => {
                    if script.fuse && !self.peek().starts_with('"') {
                        ScenarioStep::Reject(String::new())
                    } else {
                        let reason = self.words(cx).context("Give a reason for rejection")?;
                        ScenarioStep::Reject(reason)
                    }
                }
                "expect" => {
                    script.assertions += 1;
                    if let Some(step) = self.expected(cx, script.gives.as_ref())? {
                        script.add(location, step, &self.rounds);
                        continue;
                    }
                    match self.take()? {
                        "waiting" | "asks" => {
                            let effect = self.path()?;
                            let signature = p
                                .effects
                                .get(&effect)
                                .with_context(|| format!("Unknown signal {effect}"))?;
                            let args = if self.peek() == "(" {
                                self.partial_args(cx, signature)?
                            } else {
                                vec![]
                            };
                            ScenarioStep::Waiting { effect, args }
                        }
                        "emits" => {
                            let effect = self.path()?;
                            let signature = p
                                .effects
                                .get(&effect)
                                .with_context(|| format!("Unknown signal {effect}"))?;
                            let args = if self.peek() == "(" {
                                self.partial_args(cx, signature)?
                            } else {
                                vec![]
                            };
                            ScenarioStep::Emits { effect, args }
                        }
                        "denied" => ScenarioStep::Failed("Approval.Denied".into()),
                        "failed" | "fails" => {
                            let ty = self.name()?;
                            self.expect(".")?;
                            let variant = self.name()?;
                            if ty == "Approval" && variant == "Denied" {
                                ScenarioStep::Failed("Approval.Denied".into())
                            } else {
                                match p.types.get(&ty) {
                                    Some(Definition::Enum(variants))
                                        if variants.contains(&variant) =>
                                    {
                                        ScenarioStep::Failed(format!("{ty}.{variant}"))
                                    }
                                    Some(Definition::Enum(_)) => {
                                        let known = p.variants[&ty].iter().map(String::as_str);
                                        bail!(
                                            "{ty} has no `{variant}`.{}",
                                            hints::choose(&variant, known)
                                        );
                                    }
                                    _ => bail!("Unknown failure enum {ty}"),
                                }
                            }
                        }
                        "done" => ScenarioStep::Done,
                        "pending" => ScenarioStep::Pending,
                        "preview" => {
                            let action = script.pending.as_ref().context(
                                "Place expect preview after a draft and before its review",
                            )?;
                            let effect = self.dotted()?;
                            let signature = p
                                .effects
                                .get(&effect)
                                .with_context(|| format!("Unknown effect {effect}"))?;
                            let scope = p.actions[action]
                                .params
                                .iter()
                                .map(|(key, kind)| (format!("draft.{key}"), kind.clone()))
                                .collect();
                            let preview = ContextTypes {
                                program: p,
                                contract: cx.contract,
                                scope: Cow::Owned(scope),
                            };
                            ScenarioStep::Preview {
                                action: action.clone(),
                                effect,
                                args: self.args(&preview, signature)?,
                            }
                        }
                        "stale" => ScenarioStep::Stale,
                        "clear" => ScenarioStep::Clear,
                        "blocked" => bail!(
                            "Place expect blocked immediately after an agent or human decision"
                        ),
                        _ => {
                            self.pos -= 1;
                            bail!(
                                "After `expect` comes a text in quotes, an action such as `send(1)`, a function such as `total(1) == 5`, `says \"Saved.\"` for what the last decision said, `saves \"payments.csv\"` for a file, `notifies \"Water the fern.\"` for a `notify`, waiting, emits, failed, denied or done for a fuse, or pending, preview, stale or clear. On the line of a decision it can be `blocked \"Why not.\"`, and behind a call `gives true`"
                            )
                        }
                    }
                }
                word => {
                    self.pos -= 1;
                    let fuses = script.fuse || p.actions.values().any(|action| action.workflow);
                    let starters = match fuses {
                        true => {
                            "human, agent, call, start, reply, crash, approve, reject, me, today, now, given, for or expect"
                        }
                        false => {
                            "human, agent, call, approve, reject, me, today, now, given, for or expect"
                        }
                    };
                    bail!(
                        "A step in {title} begins with {starters}.{}",
                        match p.actions.contains_key(word) {
                            true if !p.actions[word].channels.contains("web") && p.callable() => {
                                format!(" To call it by its name, write `call {word}(…)`.")
                            }
                            true if p.actions[word].workflow => {
                                format!(" Write `start {word}(…)`.")
                            }
                            true => format!(" Say who does it, as in `human {word}(…)`."),
                            false if ["undo", "redo"].contains(&word) =>
                                format!(" Say who does it, as in `human {word}`."),
                            false
                                if ["as", "user", "actor", "person", "login", "sign_in"]
                                    .contains(&word) =>
                            {
                                " Write `me \"Maya\"` for who does and sees what comes after it."
                                    .into()
                            }
                            false if word == "assert" => {
                                " Write `expect \"Late\" == 0`, with the name of a metric.".into()
                            }
                            false if ["if", "break", "continue"].contains(&word) =>
                                " It does the same every time, so write a drill for each case."
                                    .into(),
                            false
                                if [
                                    "seed", "insert", "setup", "fixture", "rows", "with", "table"
                                ]
                                .contains(&word) =>
                            {
                                match p.tables.iter().next() {
                                    Some((table, fields)) => format!(
                                        " For a row that is there from the start, write `given {table}({}: …)`.",
                                        fields
                                            .iter()
                                            .find(|(name, _)| name != "id")
                                            .map_or("id", |(name, _)| name)
                                    ),
                                    None => String::new(),
                                }
                            }
                            false if p.tables.contains_key(word) => format!(
                                " For a row that is there from the start, write `given {word}(…)`."
                            ),
                            false if word == "repeat" => " Write `for n in 1 to 5:`.".into(),
                            false if ["at", "set", "wait", "sleep", "advance"].contains(&word) =>
                                " Write `now 2026-07-31T14:05` or `today 2026-07-31`.".into(),
                            false => hints::instead(word),
                        }
                    )
                }
            };
            if matches!(step, ScenarioStep::Approve | ScenarioStep::Reject(_)) {
                script.pending = None;
            }
            script.add(location, step, &self.rounds);
        }
        self.open.truncate(depth);
        Ok(())
    }

    /// `given loans(id: 1, item: "Dune")` or `given no loans`. Only what the
    /// row is about has to stand there.
    fn begins_with(&mut self, cx: &ContextTypes, script: &Script) -> Result<ScenarioStep> {
        let p = cx.program;
        if script.steps.iter().any(|(_, step)| {
            !matches!(
                step,
                ScenarioStep::Given { .. } | ScenarioStep::Clock(_) | ScenarioStep::Me(_)
            )
        }) {
            self.pos -= 1;
            bail!(
                "A drill begins with its rows. Put `given` above what somebody does or expects, or let somebody add the row, as in `human add(…)`"
            );
        }
        let none = self.peek() == "no" && !self.next_is("(");
        self.pos += usize::from(none);
        let here = self.pos;
        let table = self.name()?;
        let Some(fields) = p.tables.get(&table) else {
            self.pos = here;
            bail!(
                "There is no table `{table}`.{}",
                hints::choose(&table, p.tables.keys().map(String::as_str))
            );
        };
        let named = fields.iter().find(|(name, _)| name != "id");
        let column = named.map_or("id", |(name, _)| name);
        if none {
            return Ok(ScenarioStep::Given { table, row: None });
        }
        ensure!(
            self.peek() == "(",
            "Name the columns of the row, as in `given {table}({}: …)`, or write `given no {table}`",
            column
        );
        self.expect("(")?;
        let mut row = Row::new();
        while self.peek() != ")" {
            let start = self.pos;
            ensure!(
                self.next_is(":"),
                "Name each column, as in `given {table}({}: …)`",
                column
            );
            let column = self.identifier()?.to_owned();
            let Some((_, kind)) = fields.iter().find(|(name, _)| *name == column) else {
                self.pos = start;
                bail!(
                    "{table} has no column `{column}`.{}",
                    hints::choose(&column, fields.iter().map(|(name, _)| name.as_str()))
                );
            };
            self.expect(":")?;
            let here = self.pos;
            let value = self.expr(cx, kind)?;
            let value = self.settled(cx, here, value)?;
            if row.insert(column.clone(), value).is_some() {
                self.pos = start;
                bail!("{column} is there twice");
            }
            if !self.eat(",") {
                break;
            }
        }
        self.closes(")")?;
        let has = p.defaults.get(&table);
        let missing = fields.iter().filter(|(name, kind)| {
            let filled = name == "id" || kind.optional() || row.contains_key(name);
            !filled && has.is_none_or(|has| !has.contains_key(name))
        });
        let missing: Vec<_> = missing.map(|(name, _)| name.as_str()).collect();
        if !missing.is_empty() {
            self.pos = here;
            bail!("This row of {table} has no {}", missing.join(" and no "));
        }
        let row = Some(row);
        Ok(ScenarioStep::Given { table, row })
    }

    /// What this is before a drill runs, without any rows, a clock or anybody
    /// there. It began at `start`.
    fn settled(&mut self, cx: &ContextTypes, start: usize, value: Expr) -> Result<Value> {
        let mut state = State::new();
        state.limited = true;
        let value = vec![(String::new(), value)];
        let found = cx.program.scenario_values(&value, &state, &Row::new());
        let found = found.and_then(|found| {
            let value = found.into_values().next().unwrap_or_default();
            self.holds(&value).map(|()| value)
        });
        found.map_err(|error| {
            self.pos = start;
            match error.root_cause().to_string().as_str() {
                NO_CLOCK => anyhow!("This is worked out before the drill runs, so it can't ask for the day. Write the day itself, as in `2026-07-31`"),
                NOBODY => anyhow!("This is worked out before the drill runs, so it can't ask who is there. Write the name itself, as in `\"Maya\"`"),
                _ => error,
            }
        })
    }

    /// Count what a round keeps. A long value would otherwise be there a
    /// thousand times.
    pub(super) fn holds(&mut self, value: &Value) -> Result<()> {
        self.held += weight(value);
        ensure!(
            self.held <= HELD,
            "The loops of a drill hold more than 16 MB of text. Use shorter ones, or fewer rounds."
        );
        Ok(())
    }

    /// The values of `first to last`, with both ends.
    fn span(&mut self, cx: &ContextTypes, start: usize, range: Expr) -> Result<Vec<Value>> {
        let Expr::Range(first, last) = range else {
            bail!("Expected a range");
        };
        let ends = [
            self.settled(cx, start, *first)?,
            self.settled(cx, start, *last)?,
        ];
        let days = ends
            .each_ref()
            .map(|end| end.as_str().and_then(calendar::read_date));
        let (first, last) = match (&ends, days) {
            (_, [Some(first), Some(last)]) => (first, last),
            ([Value::Number(first), Value::Number(last)], _) => (
                first.as_i64().unwrap_or_default(),
                last.as_i64().unwrap_or_default(),
            ),
            _ => bail!("Expected two numbers or two dates"),
        };
        if last.saturating_sub(first) >= MOST as i64 {
            self.pos = start;
            bail!(TOO_LONG);
        }
        let values = (first..=last).map(|at| match days {
            [Some(_), _] => calendar::show_date(at).map(Value::from),
            _ => Ok(at.into()),
        });
        values.collect()
    }

    /// A text that says what is expected. In a loop it can have its value.
    fn words(&mut self, cx: &ContextTypes) -> Result<String> {
        if self.rounds.is_empty() {
            return Ok(serde_json::from_str(self.plain()?)?);
        }
        let start = self.pos;
        let (text, _) = self.atom(cx)?;
        let text = self.settled(cx, start, text)?;
        Ok(text.as_str().unwrap_or_default().to_owned())
    }

    /// A loop in a drill is its steps once for each value. So whatever goes by
    /// the steps of a drill needs to know nothing about loops.
    fn rounds(&mut self, cx: &ContextTypes, title: &str, script: &mut Script) -> Result<()> {
        let name = self.name()?;
        ensure!(
            !cx.scope.contains_key(&name),
            "There is a `{name}` here already. Choose another name"
        );
        ensure!(
            self.peek() != ",",
            "A `for` takes one name. Go over numbers, and take the rest from a list, as in `[\"Ana\", \"Bea\"][{name}]`"
        );
        self.expect("in")?;
        let start = self.pos;
        ensure!(
            !cx.program.tables.contains_key(self.peek()),
            "A drill presses buttons, and those are for one row. Go over their IDs, as in `for {name} in 1 to 4:`."
        );
        let (items, kind) = self.infer(cx, 0)?;
        let (values, kind) = if self.peek() == "to" {
            let (range, kind) = self.range(cx, (items, kind))?;
            (self.span(cx, start, range)?, kind)
        } else if let Kind::Vector(kind) = kind {
            let Value::Array(values) = self.settled(cx, start, items)? else {
                bail!("Expected a list");
            };
            (values, *kind)
        } else {
            bail!("Say where it ends, as in `for {name} in 0 to 23:`");
        };
        self.expect("{")?;
        *script.loops.entry(start).or_default() |= !values.is_empty();
        if values.is_empty() {
            return self.skip();
        }
        let mut inner = cx.scope.as_ref().clone();
        inner.insert(name.clone(), kind);
        let nested = ContextTypes {
            program: cx.program,
            contract: cx.contract,
            scope: Cow::Owned(inner),
        };
        let body = self.pos;
        let mut index = None;
        for value in values {
            if script.steps.len().max(script.done) >= MOST {
                self.pos = start;
                bail!(TOO_LONG);
            }
            script.done += 1;
            self.pos = body;
            self.rounds.push(Round::new(&name, value));
            self.script(&nested, title, script)?;
            self.rounds.pop();
            // One place in the program is one place, however often it is read.
            index = index.or(self.index.take());
        }
        self.index = index;
        Ok(())
    }

    /// Go past the rest of a block.
    fn skip(&mut self) -> Result<()> {
        let mut depth = 1;
        while depth > 0 {
            match self.take()? {
                "{" => depth += 1,
                "}" => depth -= 1,
                _ => {}
            }
        }
        Ok(())
    }

    pub(super) fn scenario(&mut self, p: &mut Program) -> Result<()> {
        self.expect("scenario")?;
        let start = self.pos;
        let kind = p.wording("scenario", "drill");
        let title: String = serde_json::from_str(self.plain()?)
            .with_context(|| format!("Give the {kind} a quoted name"))?;
        ensure!(!title.trim().is_empty(), "Empty {kind} name");
        let contract = Contract::default();
        let cx = ContextTypes {
            program: p,
            contract: &contract,
            scope: Cow::Owned(Scope::new()),
        };
        let mut script = Script::default();
        let (clock, me) = (self.clock, self.me);
        self.expect("{")?;
        self.script(&cx, &title, &mut script)?;
        // In one round of another loop there can be nothing to do, as for the
        // last team in `for away in home + 1 to 4`.
        if let Some((at, _)) = script.loops.iter().find(|(_, had)| !**had) {
            self.pos = *at;
            bail!("There is nothing to go over here. Put the lowest first, as in `0 to 23`.");
        }
        if script.assertions == 0 {
            self.pos = start;
            bail!(
                "{} {title} needs an expectation",
                p.wording("Scenario", "Drill")
            );
        }
        // A date or a name in a drill doesn't make the app itself ask for one.
        (self.clock, self.me) = (clock, me);
        self.declaration(start, "scenario", &title);
        ensure!(
            p.scenarios.insert(title.clone(), script.steps).is_none(),
            "Duplicate {kind} {title}"
        );
        if !script.rounds.is_empty() {
            p.rounds.insert(title, script.rounds);
        }
        Ok(())
    }

    /// Parse full positional/named args or a named subset for `expect waiting` / `expect emits`.
    fn partial_args(&mut self, cx: &ContextTypes, signature: &Fields) -> Result<Assignments> {
        let start = self.pos;
        if let Ok(full) = self.args(cx, signature) {
            return Ok(full);
        }
        self.pos = start;
        self.expect("(")?;
        let mut out = vec![];
        while !self.eat(")") {
            let field = self.name()?;
            let Some((_, ty)) = signature.iter().find(|(k, _)| k == &field) else {
                self.pos -= 1;
                bail!(
                    "Unknown argument `{field}`. Expected one of {}.",
                    signature
                        .iter()
                        .map(|(k, _)| k.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            };
            ensure!(
                !out.iter().any(|(k, _)| k == &field),
                "Duplicate argument {field}"
            );
            self.expect(":")?;
            out.push((field, self.expr(cx, ty)?));
            if !self.eat(",") {
                self.expect(")")?;
                break;
            }
        }
        Ok(out)
    }
}
