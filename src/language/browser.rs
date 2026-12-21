//! Browser declarations are data, never snippets of host code. Parsing this
//! block (including in Wasm) performs no I/O. Native check and site resolve
//! the explicitly named public files.
use super::*;

#[derive(Debug, Default)]
pub struct Browser {
    pub description: Option<String>,
    pub icon: Option<String>,
    pub preview: Option<(String, String)>,
    pub styles: Vec<String>,
    pub assets: Vec<String>,
    pub pages: Vec<Page>,
    pub sources: Vec<String>,
    pub comparison: Option<Comparison>,
    pub prompt: Option<Prompt>,
    pub replay: Option<Replay>,
    pub recovery: Option<Recovery>,
    pub editor: Option<Editor>,
    pub benchmark: Option<Benchmark>,
    pub timeline: Option<Timeline>,
    pub sound: bool,
    pub history: bool,
    pub shortcuts: Vec<(String, String)>,
}

#[derive(Debug, Serialize)]
pub struct Recovery {
    pub section: String,
    pub agent: String,
    pub digest: String,
    pub omit: usize,
    /// Drop the demo instance before replaying the pinned checkpoint.
    pub simulate: bool,
    /// A public attachment filename, independent of the private input path.
    pub download: String,
}

#[derive(Debug)]
pub struct Page {
    pub route: String,
    pub file: String,
    pub description: String,
}

#[derive(Debug, Serialize)]
pub struct Timeline {
    pub section: String,
    pub rewind: Option<String>,
    pub instrument: Option<Instrument>,
}

#[derive(Debug, Serialize)]
pub struct Instrument {
    pub file: String,
    pub beats: usize,
    pub demo: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Comparison {
    pub section: String,
    pub file: String,
    pub original: String,
    pub alternative: String,
    pub metric: String,
    pub prefix: Option<String>,
    pub action: String,
    pub explanation: String,
    pub retest: Option<Retest>,
}

#[derive(Debug, Serialize)]
pub struct Retest {
    pub file: String,
    pub target: i64,
    pub action: String,
    pub explanation: String,
}

#[derive(Debug, Serialize)]
pub struct Prompt {
    pub section: String,
    pub tasks: Vec<Task>,
}

#[derive(Debug, Serialize)]
pub struct Task {
    pub label: String,
    pub text: Option<String>,
    pub files: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Benchmark {
    pub section: String,
    pub runs: Vec<usize>,
    #[serde(skip)]
    pub trial: Option<ReviewTrial>,
}

#[derive(Debug)]
pub struct ReviewTrial {
    pub edit: Change,
    pub step: Checkpoint,
}

#[derive(Debug)]
pub struct Editor {
    pub section: String,
    pub file: String,
    pub success: Option<String>,
    pub changes: Vec<Change>,
}

#[derive(Debug)]
pub struct Change {
    pub label: String,
    pub find: String,
    pub replace: String,
    pub note: String,
}

#[derive(Debug)]
pub struct Replay {
    pub section: String,
    pub file: String,
    pub model: Option<String>,
    pub original: String,
    pub restore: String,
    pub fork: Option<Fork>,
    pub change: Option<Change>,
    pub steps: Vec<Checkpoint>,
}

#[derive(Debug, Serialize)]
pub struct Fork {
    pub id: String,
    pub answer: Value,
    pub label: String,
    pub history: String,
}

#[derive(Debug)]
pub struct Checkpoint {
    pub label: String,
    pub icon: String,
    pub component: String,
    pub inputs: Vec<String>,
}

fn once<T>(slot: &mut Option<T>, value: T, name: &str) -> Result<()> {
    ensure!(slot.is_none(), "Duplicate {name}");
    *slot = Some(value);
    Ok(())
}

impl Parser<'_> {
    fn quoted(&mut self) -> Result<String> {
        let value: String = serde_json::from_str(self.plain()?).context("Expected quoted text")?;
        ensure!(!value.trim().is_empty(), "Expected nonempty text");
        Ok(value)
    }

    /// Explicit relative paths. Hidden files, traversal and absolute paths
    /// never reach the filesystem. The builder also checks canonical paths.
    fn public_file(&mut self, extensions: &[&str]) -> Result<String> {
        let file = self.quoted()?;
        site_path(&format!("/{file}"))?;
        ensure!(
            file.split('/')
                .all(|part| !part.starts_with('.') && !part.is_empty())
                && extensions.iter().any(|ext| file.ends_with(ext)),
            "Invalid public file {file}. Expected {}",
            extensions.join(", ")
        );
        Ok(file)
    }

    fn public_list(&mut self, files: &mut Vec<String>, extensions: &[&str]) -> Result<()> {
        loop {
            let name = self.public_file(extensions)?;
            ensure!(!files.contains(&name), "Duplicate public file {name}");
            files.push(name);
            if !self.eat(",") {
                return Ok(());
            }
        }
    }

    fn edit(&mut self, note: &str) -> Result<Change> {
        let label = self.quoted()?;
        self.expect("replace")?;
        let find = self.quoted()?;
        self.expect("with")?;
        let replace: String =
            serde_json::from_str(self.plain()?).context("Expected replacement text")?;
        ensure!(find != replace, "The replacement must change the source");
        self.expect(note)?;
        Ok(Change {
            label,
            find,
            replace,
            note: self.quoted()?,
        })
    }

    fn editor(&mut self, section: String) -> Result<Editor> {
        self.expect("from")?;
        let file = self.public_file(&[".shr"])?;
        let mut editor = Editor {
            section,
            file,
            success: None,
            changes: vec![],
        };
        self.expect("{")?;
        while !self.eat("}") {
            match self.identifier()? {
                "success" => once(&mut editor.success, self.quoted()?, "success message")?,
                "change" => {
                    let change = self.edit("history")?;
                    ensure!(
                        change.label != "Original"
                            && !editor.changes.iter().any(|x| x.label == change.label),
                        "Duplicate editor choice"
                    );
                    editor.changes.push(change);
                }
                _ => bail!("Expected success or change in editor"),
            }
        }
        Ok(editor)
    }

    // A fork replaces the final model result with one concrete record.
    // Playback checks its exact schema against the recorded request at build.
    fn fork_answer(&mut self, program: &Program) -> Result<Value> {
        self.expect("{")?;
        let mut fields = serde_json::Map::new();
        while !self.eat("}") {
            let name = self.name()?;
            self.expect(":")?;
            let negative = self.eat("-");
            let token = self.plain()?;
            let mut value: Value =
                serde_json::from_str(token).context("Use a literal answer field")?;
            if negative {
                value = (-value.as_i64().context("Expected an integer")?).into();
            }
            ensure!(
                value.is_boolean() || value.is_string() || Kind::Int.accepts(program, &value),
                "Use a Text, Int or Bool answer field"
            );
            ensure!(
                fields.insert(name.clone(), value).is_none(),
                "Duplicate reply field {name}"
            );
            if self.peek() != "}" {
                self.expect(",")?;
            }
        }
        ensure!(!fields.is_empty(), "Give the fork an answer");
        Ok(Value::Object(fields))
    }

    fn checkpoint(&mut self, program: &Program, comparison: bool) -> Result<Checkpoint> {
        let label = self.quoted()?;
        self.expect("icon")?;
        let icon = self.name()?;
        ensure!(
            matches!(
                icon.as_str(),
                "clock"
                    | "trace"
                    | "release"
                    | "route"
                    | "file"
                    | "check"
                    | "lock"
                    | "branch"
                    | "play"
                    | "terminal"
                    | "fork"
            ),
            "Unknown checkpoint icon {icon}"
        );
        self.expect("show")?;
        let component = self.dotted()?;
        let def = program
            .components
            .get(&component)
            .with_context(|| format!("Declare component {component} before browser"))?;
        ensure!(
            def.needs.is_empty(),
            "Checkpoint component {component} must be pure"
        );
        self.expect("(")?;
        let mut inputs = vec![];
        for (name, ty) in &def.params {
            if !inputs.is_empty() {
                self.expect(",")?;
            }
            let key = self.dotted()?;
            match key.as_str() {
                "matched" if comparison => {
                    ensure!(*ty == Kind::Bool, "Expected {name} to accept Bool")
                }
                "forked" | "approved" | "stale" if !comparison => {
                    ensure!(*ty == Kind::Bool, "Expected {name} to accept Bool")
                }
                "reused" => ensure!(*ty == Kind::Int, "Expected {name} to accept Int"),
                _ if comparison && key.starts_with("changed.") => {}
                _ => ensure!(
                    matches!(
                        key.split('.').next(),
                        Some("request" | "reply" | "review" | "original")
                    ),
                    "Unknown recording binding {key}"
                ),
            }
            inputs.push(key);
        }
        self.expect(")")?;
        Ok(Checkpoint {
            label,
            icon,
            component,
            inputs,
        })
    }

    fn browser_replay(&mut self, program: &Program, section: String) -> Result<Replay> {
        self.expect("from")?;
        let file = self.public_file(&[".shr"])?;
        let mut replay = Replay {
            section,
            file,
            model: None,
            original: "original".into(),
            restore: "Restored original".into(),
            fork: None,
            change: None,
            steps: vec![],
        };
        let mut has_original = false;
        self.expect("{")?;
        while !self.eat("}") {
            match self.identifier()? {
                "model" => once(&mut replay.model, self.quoted()?, "model label")?,
                "original" => {
                    ensure!(!has_original, "Duplicate original");
                    has_original = true;
                    replay.original = section_id(&self.quoted()?)?;
                    self.expect("history")?;
                    replay.restore = self.quoted()?;
                }
                "fork" => {
                    let id = section_id(&self.quoted()?)?;
                    self.expect("answer")?;
                    let answer = self.fork_answer(program)?;
                    self.expect("label")?;
                    let label = self.quoted()?;
                    self.expect("history")?;
                    let history = self.quoted()?;
                    once(
                        &mut replay.fork,
                        Fork {
                            id,
                            answer,
                            label,
                            history,
                        },
                        "fork",
                    )?;
                }
                "change" => once(&mut replay.change, self.edit("explain")?, "input change")?,
                "step" => replay.steps.push(self.checkpoint(program, false)?),
                _ => bail!("Expected model, original, fork, step or change in replay"),
            }
        }
        ensure!(
            replay.fork.as_ref().is_none_or(|f| f.id != replay.original),
            "The fork and original need different names"
        );
        Ok(replay)
    }

    fn comparison(&mut self, section: String) -> Result<Comparison> {
        self.expect("from")?;
        let file = self.public_file(&[".shr"])?;
        self.expect("{")?;
        self.expect("original")?;
        let original = self.quoted()?;
        self.expect("alternative")?;
        let alternative = self.quoted()?;
        ensure!(
            original != alternative,
            "Choose two different examples to compare"
        );
        self.expect("metric")?;
        let metric = self.quoted()?;
        let prefix = self.eat("prefix").then(|| self.quoted()).transpose()?;
        self.expect("action")?;
        let action = self.quoted()?;
        self.expect("explain")?;
        let explanation = self.quoted()?;
        let retest = if self.eat("retest") {
            let candidate = self.public_file(&[".shr"])?;
            ensure!(file != candidate, "Retest with a different program");
            self.expect("expect")?;
            let sign = if self.eat("-") { "-" } else { "" };
            let target = format!("{sign}{}", self.take()?)
                .parse()
                .context("Expected an Int target")?;
            self.expect("action")?;
            let action = self.quoted()?;
            self.expect("explain")?;
            Some(Retest {
                file: candidate,
                target,
                action,
                explanation: self.quoted()?,
            })
        } else {
            None
        };
        self.expect("}")?;
        Ok(Comparison {
            section,
            file,
            original,
            alternative,
            metric,
            prefix,
            action,
            explanation,
            retest,
        })
    }

    fn prompt(&mut self, section: String) -> Result<Prompt> {
        self.expect("{")?;
        let mut tasks = vec![];
        let mut labels = Names::new();
        while !self.eat("}") {
            self.expect("task")?;
            let label = self.quoted()?;
            ensure!(
                labels.insert(label.clone()),
                "Duplicate prompt label {label}"
            );
            // The first task is also the static fallback for script-free pages.
            let text = if tasks.is_empty() {
                self.expect("from")?;
                self.expect("panel")?;
                None
            } else {
                self.expect("text")?;
                Some(self.quoted()?)
            };
            let mut files = vec![];
            if self.eat("include") {
                self.public_list(&mut files, &[".shr", ".seed.json", ".run.json", ".txt"])?;
            }
            tasks.push(Task { label, text, files });
        }
        ensure!(!tasks.is_empty(), "Give the prompt a task");
        Ok(Prompt { section, tasks })
    }

    fn instrument(&mut self) -> Result<Instrument> {
        let file = self.public_file(&[".shr"])?;
        self.expect("beats")?;
        let beats = self
            .take()?
            .parse::<usize>()
            .context("Expected an instrument length")?;
        ensure!((2..=16).contains(&beats), "Use 2 to 16 beats");
        let demo = self.eat("demo").then(|| self.quoted()).transpose()?;
        Ok(Instrument { file, beats, demo })
    }

    pub(super) fn browser(&mut self, program: &Program) -> Result<Browser> {
        self.expect("browser")?;
        self.expect("{")?;
        let mut browser = Browser::default();
        let mut sections = Names::new();
        let mut routes = Names::new();
        while !self.eat("}") {
            let item = self.identifier()?;
            match item {
                "description" => once(&mut browser.description, self.quoted()?, item)?,
                "icon" => once(
                    &mut browser.icon,
                    self.public_file(&[".svg", ".png"])?,
                    item,
                )?,
                "preview" => {
                    let url = self.quoted()?;
                    ensure!(
                        url.starts_with("https://")
                            && url
                                .bytes()
                                .all(|c| c.is_ascii_alphanumeric() || b":/._-".contains(&c)),
                        "Use a public https image URL"
                    );
                    self.expect("alt")?;
                    once(&mut browser.preview, (url, self.quoted()?), item)?;
                }
                "styles" => self.public_list(&mut browser.styles, &[".css"])?,
                "assets" => self.public_list(
                    &mut browser.assets,
                    &[".png", ".svg", ".woff2", ".jpg", ".webp", ".txt"],
                )?,
                "sources" => self.public_list(
                    &mut browser.sources,
                    &[".shr", ".ts", ".run.json", ".seed.json", ".txt"],
                )?,
                "page" => {
                    let route = self.site_path()?;
                    ensure!(
                        !matches!(
                            route.as_str(),
                            "/" | "/index.html" | "/portable/" | "/portable/index.html"
                        ) && !route.contains("//")
                            && (route.ends_with('/') || route.ends_with(".html")),
                        "Use a public page path such as /example/"
                    );
                    ensure!(routes.insert(route.clone()), "Duplicate page {route}");
                    self.expect("from")?;
                    let file = self.public_file(&[".shr"])?;
                    self.expect("description")?;
                    browser.pages.push(Page {
                        route,
                        file,
                        description: self.quoted()?,
                    });
                }
                "sound" => {
                    ensure!(!browser.sound, "Duplicate sound");
                    browser.sound = true;
                }
                "history" => {
                    ensure!(!browser.history, "Duplicate history");
                    browser.history = true;
                }
                "shortcut" => browser.shortcuts.push((self.quoted()?, self.quoted()?)),
                "editor" | "replay" | "recovery" | "benchmark" | "timeline" | "compare"
                | "prompt" => {
                    let section = section_id(&self.quoted()?)?;
                    ensure!(
                        sections.insert(section.clone()),
                        "Duplicate browser section {section}"
                    );
                    match item {
                        "recovery" => {
                            self.expect("agent")?;
                            let agent = self.quoted()?;
                            self.expect("digest")?;
                            let digest = self.quoted()?;
                            ensure!(
                                digest.len() == 64
                                    && digest
                                        .bytes()
                                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
                                "Expected the lowercase SHA-256 of the public checkpoint"
                            );
                            self.expect("omit")?;
                            let omit = self
                                .take()?
                                .parse()
                                .context("Expected a zero-based block index")?;
                            let simulate = self.eat("simulate");
                            let download = if self.eat("download") {
                                let name = self.quoted()?;
                                let stem = name.strip_suffix(".shrun").unwrap_or_default();
                                ensure!(
                                    (1..=64).contains(&stem.len())
                                        && stem.bytes().all(
                                            |b| b.is_ascii_alphanumeric() || b"_-".contains(&b)
                                        ),
                                    "Use a simple .shrun download name"
                                );
                                name
                            } else {
                                "example.shrun".to_owned()
                            };
                            once(
                                &mut browser.recovery,
                                Recovery {
                                    section,
                                    agent,
                                    digest,
                                    omit,
                                    simulate,
                                    download,
                                },
                                item,
                            )?;
                        }
                        "compare" => {
                            once(&mut browser.comparison, self.comparison(section)?, item)?
                        }
                        "prompt" => {
                            once(&mut browser.prompt, self.prompt(section)?, item)?;
                        }
                        "editor" => once(&mut browser.editor, self.editor(section)?, item)?,
                        "replay" => once(
                            &mut browser.replay,
                            self.browser_replay(program, section)?,
                            item,
                        )?,
                        "timeline" => {
                            self.expect("voxels")?;
                            let rewind = self.eat("rewind").then(|| self.quoted()).transpose()?;
                            let instrument = self
                                .eat("instrument")
                                .then(|| self.instrument())
                                .transpose()?;
                            once(
                                &mut browser.timeline,
                                Timeline {
                                    section,
                                    rewind,
                                    instrument,
                                },
                                item,
                            )?;
                        }
                        _ => {
                            self.expect("runs")?;
                            let mut runs = vec![];
                            loop {
                                let n = self
                                    .take()?
                                    .parse::<usize>()
                                    .context("Expected replay count")?;
                                ensure!(
                                    (10..=10_000).contains(&n) && n.is_multiple_of(10),
                                    "Use a multiple of 10 between 10 and 10000 runs"
                                );
                                ensure!(!runs.contains(&n), "Duplicate replay count {n}");
                                runs.push(n);
                                if !self.eat(",") {
                                    break;
                                }
                            }
                            let trial = if self.eat("{") {
                                self.expect("change")?;
                                let edit = self.edit("restore")?;
                                self.expect("step")?;
                                let step = self.checkpoint(program, true)?;
                                self.expect("}")?;
                                Some(ReviewTrial { edit, step })
                            } else {
                                None
                            };
                            once(
                                &mut browser.benchmark,
                                Benchmark {
                                    section,
                                    runs,
                                    trial,
                                },
                                item,
                            )?;
                        }
                    }
                }
                _ => bail!("Unknown browser declaration {item}"),
            }
        }
        let instrument = browser
            .timeline
            .as_ref()
            .and_then(|t| t.instrument.as_ref());
        ensure!(
            browser.recovery.is_some()
                || browser.editor.is_some()
                || browser.replay.is_some()
                || browser.comparison.is_some()
                || instrument.is_some(),
            "Add an editor, comparison, instrument or replay, or use page for static HTML"
        );
        if browser.recovery.is_some() {
            ensure!(
                sections.len() == 1
                    && !browser.history
                    && !browser.sound
                    && browser.shortcuts.is_empty(),
                "A recovery screen has its own controls"
            );
        }
        ensure!(
            instrument.is_none() || browser.sound,
            "Enable sound for a block instrument"
        );
        ensure!(
            browser.replay.is_some()
                || (browser.timeline.is_none() || instrument.is_some())
                    && browser.benchmark.is_none(),
            "A timeline or benchmark needs a replay"
        );
        let published = |name: &str| {
            ensure!(
                browser.sources.iter().any(|n| n == name),
                "List {name} in browser sources to make it public"
            );
            Ok::<_, anyhow::Error>(())
        };
        if let Some(editor) = &browser.editor {
            published(&editor.file)?;
        }
        if let Some(prompt) = &browser.prompt {
            for file in prompt.tasks.iter().flat_map(|task| &task.files) {
                published(file)?;
            }
        }
        if let Some(comparison) = &browser.comparison {
            published(&comparison.file)?;
            if let Some(retest) = &comparison.retest {
                published(&retest.file)?;
            }
        }
        if let Some(instrument) = instrument {
            published(&instrument.file)?;
        }
        if let Some(replay) = &browser.replay {
            published(&replay.file)?;
            let stem = replay
                .file
                .strip_suffix(".shr")
                .context("Expected a .shr source")?;
            published(&format!("{stem}.run.json"))?;
            published(&format!("{stem}.seed.json"))?;
        }
        Ok(browser)
    }
}
