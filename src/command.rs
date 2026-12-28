//! An app in a terminal. What has `pub(cli)` in the program is a command, and
//! the words after it are what it takes.
use crate::{desktop, live, project, reading, report, terminal};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use shrapnel::{
    language::{Fields, Kind, Program, is_person},
    room::{
        Actor, Image, MAX_CALL, Mutation, Operation, Reply, Request, Role, Through, instead, named,
        storage::{Database, Moved},
        upgrade::Plan,
    },
    runtime::{Clock, Row, YOU},
};
use std::{
    borrow::Cow,
    collections::VecDeque,
    ffi::OsString,
    io::{ErrorKind, IsTerminal, Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::mpsc,
    time::{Duration, SystemTime},
};

/// It was called in another way than it takes.
const WRONG: u8 = 2;

#[derive(clap::Args)]
pub struct Options {
    /// The program, then what it should do and what that takes
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    words: Vec<OsString>,
}

/// The rows of a program that somebody is still making.
struct Making {
    image: Image,
    file: PathBuf,
}

/// Marks the drills that this command saw pass. A package has its own number.
const MAKING: u64 = 1;

impl Rows for Making {
    fn open(&self, place: Option<PathBuf>) -> Result<(PathBuf, Database)> {
        let session = |place: PathBuf| match place.extension() {
            Some(end) if end == "sqlite" => place,
            _ => place.join("app.sqlite"),
        };
        let file = place.map_or_else(|| self.file.clone(), session);
        if !file.exists() {
            self.image.checked()?;
            if let Some(folder) = file.parent() {
                std::fs::create_dir_all(folder)
                    .with_context(|| format!("Cannot keep rows in {}", folder.display()))?;
            }
            desktop::begin(&file, |first| {
                drop(Database::begin(first.path(), self.image.clone(), MAKING)?);
                Ok(())
            })?;
        }
        // The program changes all the time, and the rows move along.
        if Database::read_image(&file)? != self.image {
            self.image.checked()?;
            let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?;
            let now = now.as_millis() as u64;
            let moved = Database::bring_up(&file, &self.image, &Plan::default(), now, None)?;
            if let Moved::Kept { why, .. } = moved {
                anyhow::bail!(
                    "The rows in {0} are from an earlier version of this program. {why} `frag upgrade {0}` can say what they need, or start again with --data and another folder.",
                    file.display()
                );
            }
        }
        let session = Database::reopen_in(&file, MAKING)?;
        Ok((file, session))
    }

    /// Its maker is the one who reads this.
    fn mistaken(&self, session: Option<&Path>, reply: &Value) -> String {
        let mut lines = vec![reply["error"].as_str().unwrap_or_default().to_owned()];
        lines.extend(report::places(reply));
        if let (Some(file), Some(number)) = (session, reply["attempt"].as_u64()) {
            let file = report::pasted(&file.display().to_string());
            lines.push(format!(
                "  To look at it again: frag report {file} {number}"
            ));
        }
        lines.join("\n")
    }
}

/// `frag run`, which does without packaging what the finished app does.
pub fn start(
    options: Options,
    app: Option<PathBuf>,
    db: Option<PathBuf>,
    allow: Option<Vec<String>>,
) -> Result<ExitCode> {
    let mut words = options.words;
    let named = words.first().map(|word| reading::inside(word.into()));
    let named = named.filter(|path| {
        let known = path
            .extension()
            .is_some_and(|end| end == "shr" || end == "sqlite");
        app.is_none() && (known || path.is_file())
    });
    if named.is_some() {
        words.remove(0);
    }
    let app = app.or(named).or_else(project::local_app);
    let app = app.context(
        "Name the program first, as in `frag run app.shr start acme`. `frag run app.shr --help` lists what it has.",
    )?;
    let image = live::image(&app, allow)?;
    let saved = app.extension().is_some_and(|end| end == "sqlite");
    ensure!(
        !saved || db.is_none(),
        "A session has its own rows. Leave out --db."
    );
    let file = match db.or_else(|| saved.then(|| app.clone())) {
        Some(file) => file,
        None => live::usual(&image, "session")?,
    };
    let program = image.program()?;
    let place = format!("Keep the rows somewhere else than {}", file.display());
    let tool = Tool {
        name: &format!("frag run {}", app.display()),
        image: &image,
        program: &program,
        options: &[
            ("--data DIR", &place),
            ("--me NAME", "Who does it, by the name on their key"),
        ],
        shared: true,
    };
    tool.run(
        words,
        &Making {
            image: image.clone(),
            file,
        },
    )
}

/// An app that somebody started with words after it.
pub struct Tool<'a> {
    /// What they type for it, such as `tt` or `frag run tt.shr`.
    pub name: &'a str,
    pub image: &'a Image,
    pub program: &'a Program,
    /// The lines of its help about the options that go before a command.
    pub options: &'a [(&'a str, &'a str)],
    /// Whether others use the same rows, so that somebody can say who they are.
    pub shared: bool,
}

/// Opens the rows of an app, in another place if somebody names one.
pub trait Rows {
    fn open(&self, place: Option<PathBuf>) -> Result<(PathBuf, Database)>;
    /// What to say about a mistake in the app. The session has it, if this
    /// has its file.
    fn mistaken(&self, _: Option<&Path>, reply: &Value) -> String;
}

enum Word {
    Text(String),
    /// `-`, for what is piped in.
    Input,
}

/// What somebody asked for, once the options are out of it.
#[derive(Default)]
struct Asked {
    named: Row,
    words: VecDeque<Word>,
    json: bool,
    help: bool,
    place: Option<PathBuf>,
    me: Option<String>,
    /// Also what was done on the page.
    page: bool,
}

/// They take back a decision, or do it again.
const WAYS: [&str; 2] = ["undo", "redo"];
const ALSO: &str = "Also if it was done on the page";

/// Why it can't be done like that, and what would have been right.
type Fit<T> = std::result::Result<T, String>;

impl Asked {
    fn person(&self) -> Actor {
        Actor {
            id: self.me.clone().unwrap_or_else(|| YOU.into()),
            role: Role::Reviewer,
        }
    }
}

/// Whether this is a try at a value of this kind. `fix the door` is none at a
/// time, and `3 doors` neither, so where that can be left out, it means what
/// comes next. `alone` is for the only word that is left, and `text` for one
/// that a text further on can take.
fn meant(kind: &Kind, word: &str, alone: bool, text: bool) -> bool {
    let number = word.starts_with(|c: char| c.is_ascii_digit() || "+-[{".contains(c));
    let mut parts = word.split_whitespace();
    let first = parts.next().unwrap_or_default();
    match kind.inner() {
        Kind::Text => true,
        Kind::Named(_) => !text && parts.next().is_none(),
        Kind::Date | Kind::Time | Kind::DateTime => {
            number && (first.contains(['-', ':', '/']) || alone && parts.next().is_none())
        }
        _ => number,
    }
}

/// `due_day` as `due-day`, which goes either way.
fn dashed(name: &str) -> String {
    name.replace('_', "-")
}

/// Whether something is piped in. A terminal is a person who would have to
/// type it, and `/dev/null` is nobody.
fn piped() -> bool {
    #[cfg(unix)]
    {
        use std::os::{fd::AsFd, unix::fs::FileTypeExt};
        let own = std::io::stdin().as_fd().try_clone_to_owned();
        let kind = own.and_then(|file| std::fs::File::from(file).metadata());
        kind.is_ok_and(|kind| {
            let kind = kind.file_type();
            kind.is_fifo() || kind.is_file() || kind.is_socket()
        })
    }
    #[cfg(not(unix))]
    !std::io::stdin().is_terminal()
}

/// How long to wait for something that nobody announced with `-`. A program
/// that starts another often leaves a pipe open and never writes to it.
const PATIENCE: Duration = Duration::from_secs(5);

/// What is piped in. Nothing if none of it came in time.
fn input(patience: Option<Duration>) -> Fit<Option<String>> {
    let most = MAX_CALL as u64;
    let (tell, heard) = mpsc::channel();
    std::thread::spawn(move || {
        let mut first = [0];
        let mut stdin = std::io::stdin().lock();
        let read = stdin.read_exact(&mut first);
        let _ = tell.send(Ok(vec![]));
        let _ = tell.send(match read {
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => Ok(vec![]),
            Err(error) => Err(error),
            Ok(()) => {
                let mut bytes = first.to_vec();
                stdin.take(most).read_to_end(&mut bytes).map(|_| bytes)
            }
        });
    });
    let first = match patience {
        Some(patience) => heard.recv_timeout(patience).ok(),
        None => heard.recv().ok(),
    };
    if first.is_none() {
        return Ok(None);
    }
    let read = heard.recv().unwrap_or(Ok(vec![]));
    let bytes = read.map_err(|error| format!("What is piped in can't be read. {error}"))?;
    if bytes.len() as u64 > most {
        return Err(format!(
            "More is piped in than fits in one go, which is {} MB.",
            most >> 20
        ));
    }
    let text = String::from_utf8(bytes);
    text.map(Some)
        .map_err(|_| "What is piped in isn't text in UTF-8.".into())
}

/// What `-` stands for.
fn whole() -> Fit<String> {
    Ok(input(None)?.unwrap_or_default())
}

impl Tool<'_> {
    fn commands(&self) -> Vec<&String> {
        self.program.commands(Through::Cli)
    }

    /// What fits, also in the short ways that a terminal takes.
    fn expects(&self, kind: &Kind) -> String {
        let mut text = self.program.expects(kind);
        match kind.inner() {
            Kind::Date => text += ", or today, tomorrow or yesterday",
            Kind::DateTime => {
                text =
                    "is a day and a time, such as 2026-07-31 14:05, or only 14:05 for today".into();
            }
            _ => {}
        }
        text
    }

    /// The one that this program is there for, so nobody has to name it.
    fn only(&self) -> Option<&String> {
        match &self.commands()[..] {
            [only] if self.program.screen.is_none() => Some(only),
            _ => None,
        }
    }

    /// Whether there is anything to take back.
    fn stores(&self) -> bool {
        let mut actions = self.program.actions.values();
        actions.any(|action| !action.workflow)
    }

    /// Whether this goes back or forward, and is no action of the program.
    fn takes_back(&self, name: &str) -> bool {
        WAYS.contains(&name) && self.program.takes(Through::Cli, name).is_none()
    }

    /// The words that every app with a history knows, unless it has its own.
    fn common(&self) -> Vec<(&'static str, &'static str)> {
        let all = [
            ("undo", "Take back what was done last in a terminal"),
            ("redo", "Do it again"),
            ("history", "What happened so far"),
        ];
        let known = |name: &str| self.program.takes(Through::Cli, name).is_some();
        let all = all.into_iter().filter(|(name, _)| !known(name));
        all.filter(|_| self.stores()).collect()
    }

    /// `start PROJECT [AT] [NOTE…]`
    fn usage(&self, name: &str, params: &Fields) -> String {
        let mut text = match self.only() {
            Some(_) => String::new(),
            None => dashed(name),
        };
        for (param, kind) in params {
            let word = dashed(param).to_uppercase();
            let more = match last(params) == Some(param) && takes_rest(kind) {
                true => "…",
                false => "",
            };
            let word = match (kind.inner(), kind.optional()) {
                (Kind::Bool, _) => format!("[--{}]", dashed(param)),
                (_, true) => format!("[{word}{more}]"),
                (_, false) => format!("{word}{more}"),
            };
            text += &format!(" {word}");
        }
        text.trim().to_owned()
    }

    fn wrong(&self, name: &str, params: &Fields, why: &str) -> String {
        let usage = self.usage(name, params);
        format!("{why}\nWrite it as {} {usage}", self.name)
    }

    /// Everything it can do, for `--help`.
    pub fn help(&self) -> String {
        let mut text = self.program.about(None).unwrap_or_else(|| {
            let commands = self.commands().len();
            let what = if commands == 1 { "one thing" } else { "these" };
            format!("{} does {what} in a terminal", self.program.workspace)
        });
        if let Some(only) = self.only() {
            text = self.help_with(only);
        } else {
            let known = self.commands().into_iter().map(|name| {
                let params = self.program.takes(Through::Cli, name);
                let about = self.program.about(Some(name)).unwrap_or_default();
                let about = about.lines().next().unwrap_or_default().to_owned();
                (self.usage(name, params.unwrap_or(&vec![])), about)
            });
            text += &format!("\n\n{}", listed(known.collect()));
        }
        let own = |(name, about): (&str, &str)| (name.to_owned(), about.to_owned());
        let common: Vec<_> = self.common().into_iter().map(own).collect();
        if !common.is_empty() {
            text += &format!("\n\n{}", listed(common));
        }
        let mut options: Vec<_> = vec![own(("--json", "Print the answer as JSON"))];
        options.extend(self.options.iter().copied().map(own));
        text += &format!("\n\n{}", listed(options));
        if self.only().is_none() && !self.commands().is_empty() {
            text += &format!("\n\n{} COMMAND --help says more about one", self.name);
        }
        text
    }

    fn help_with(&self, name: &str) -> String {
        let none = vec![];
        let params = self.program.takes(Through::Cli, name).unwrap_or(&none);
        let mut text = self.program.about(Some(name)).unwrap_or_default();
        text += &format!("\n\n  {} {}", self.name, self.usage(name, params));
        let rest = last(params);
        let each = params.iter().map(|(param, kind)| {
            let mut about = self.expects(kind).trim_start_matches("is ").to_owned();
            if rest == Some(param) && takes_rest(kind) {
                about += ". Takes the rest of the words";
            }
            if *kind.inner() == Kind::Text {
                about += ". - reads it from what is piped in";
            }
            if kind.optional() {
                about += ". Can be left out";
            }
            (format!("--{}", dashed(param)), about)
        });
        let each: Vec<_> = each.collect();
        if !each.is_empty() {
            text += &format!("\n\n{}", listed(each));
        }
        text.trim().to_owned()
    }

    /// Take the options out of the words.
    fn sorted(&self, name: &str, params: &Fields, words: Vec<String>) -> Fit<Asked> {
        let mut asked = Asked::default();
        let mut words = words.into_iter();
        while let Some(word) = words.next() {
            if word == "--" {
                asked.words.extend(words.by_ref().map(Word::Text));
                break;
            }
            let short = word.strip_prefix('-');
            let Some(option) = word.strip_prefix("--") else {
                match short {
                    Some("") => asked.words.push_back(Word::Input),
                    Some("h") => asked.help = true,
                    // A number can be below zero.
                    Some(rest) if !rest.starts_with(|c: char| c.is_ascii_digit()) => {
                        return Err(self.wrong(
                            name,
                            params,
                            &format!("There is no {word}. For a word that begins with a dash, write -- before it."),
                        ));
                    }
                    _ => asked.words.push_back(Word::Text(word)),
                }
                continue;
            };
            let (key, own) = match option.split_once('=') {
                Some((key, value)) => (key, Some(value.to_owned())),
                None => (option, None),
            };
            let named = |key: &str| {
                let mut params = params.iter();
                params.find(|(param, _)| dashed(param) == dashed(key))
            };
            let value = |words: &mut std::vec::IntoIter<String>| {
                let value = own.clone().or_else(|| words.next());
                let need = || format!("Say it right after --{key}, as in --{key}=…");
                value.ok_or_else(|| self.wrong(name, params, &need()))
            };
            let not = key.strip_prefix("no-").and_then(named);
            match (named(key), not) {
                (Some((param, kind)), _) if *kind.inner() == Kind::Bool && own.is_none() => {
                    asked.named.insert(param.clone(), true.into());
                }
                (Some((param, kind)), _) => {
                    let text = match value(&mut words)? {
                        text if text == "-" && *kind.inner() == Kind::Text => whole()?,
                        text => text,
                    };
                    let value = self.value(param, kind, &text);
                    let value = value.map_err(|why| self.wrong(name, params, &why))?;
                    match (asked.named.get_mut(param), value) {
                        // `--tag a --tag b`
                        (Some(Value::Array(all)), Value::Array(more)) => all.extend(more),
                        (_, value) => {
                            asked.named.insert(param.clone(), value);
                        }
                    }
                }
                (_, Some((param, kind))) if *kind.inner() == Kind::Bool && own.is_none() => {
                    asked.named.insert(param.clone(), false.into());
                }
                _ if key == "json" => asked.json = true,
                _ if key == "help" => asked.help = true,
                _ if key == "page" && self.takes_back(name) => {
                    asked.page = true;
                }
                _ if key == "data" => asked.place = Some(value(&mut words)?.into()),
                _ if key == "me" && self.shared => {
                    let me = value(&mut words)?;
                    let odd = "Write who it is as --me Maya. A name has 1 to 60 characters.";
                    if !is_person(&me) {
                        return Err(self.wrong(name, params, odd));
                    }
                    asked.me = Some(me);
                }
                _ => {
                    let each = params.iter();
                    let each = each.map(|(param, _)| format!("--{}", dashed(param)));
                    let known = each.chain(["--json".into(), "--data".into()]);
                    let known: Vec<_> = known.chain(self.shared.then(|| "--me".into())).collect();
                    return Err(self.wrong(
                        name,
                        params,
                        &format!("There is no --{key}, only {}.", known.join(", ")),
                    ));
                }
            }
        }
        Ok(asked)
    }

    fn value(&self, param: &str, kind: &Kind, text: &str) -> Fit<Value> {
        let now = Clock::local(None).map_err(|error| format!("{error:#}"))?;
        let value = self.program.read(kind, text, &now);
        let why = || {
            let (param, expects) = (dashed(param), self.expects(kind));
            format!("{param} {expects}{}.", instead(kind, &text.into()))
        };
        value.ok_or_else(why)
    }

    /// Give the words to the parameters in their order.
    fn filled(&self, params: &Fields, asked: &mut Asked) -> Fit<Row> {
        let mut args = std::mem::take(&mut asked.named);
        let words = &mut asked.words;
        let flag = |kind: &Kind| *kind.inner() == Kind::Bool;
        let open = params.iter();
        let open = open.filter(|(param, kind)| !args.contains_key(param) && !flag(kind));
        let open: Vec<_> = open.collect();
        let last = open.last().filter(|(_, kind)| *kind == Kind::Text);
        let piped = last.is_some() && piped();
        let mut skipped = None;
        for (at, (param, kind)) in open.iter().enumerate() {
            let after = &open[at + 1..];
            let rest = after.is_empty();
            let text = *kind.inner() == Kind::Text;
            // What comes after it and has to be there goes first.
            let needed = after.iter().filter(|(_, kind)| !kind.optional()).count();
            let spare = words.len() > needed - usize::from(piped && !rest);
            let value = match words.front() {
                None if kind.optional() => continue,
                Some(_) if kind.optional() && !spare => continue,
                None if rest && piped => {
                    let text = input(Some(PATIENCE))?;
                    let missing = || {
                        let param = dashed(param);
                        format!(
                            "{param} is missing, and nothing was piped in. Write - to wait for it."
                        )
                    };
                    text.ok_or_else(missing)?.into()
                }
                None => return Err(format!("{} is missing.", dashed(param))),
                Some(Word::Input) if text => {
                    words.pop_front();
                    whole()?.into()
                }
                Some(Word::Input) if kind.optional() => continue,
                Some(Word::Input) => {
                    let expects = self.expects(kind);
                    return Err(format!(
                        "{} {expects}, and - is only for a text.",
                        dashed(param)
                    ));
                }
                Some(Word::Text(word)) => match kind.inner() {
                    Kind::Text if rest => {
                        let all = words.drain(..).map(|word| match word {
                            Word::Text(text) => text,
                            Word::Input => "-".into(),
                        });
                        Value::from(all.collect::<Vec<_>>().join(" "))
                    }
                    Kind::Vector(each) if rest && !word.starts_with('[') => {
                        let all = words.drain(..).map(|word| match word {
                            Word::Text(text) => self.value(param, each, &text),
                            Word::Input => Err("- is only for a text.".into()),
                        });
                        all.collect::<Fit<Vec<_>>>()?.into()
                    }
                    _ => match self.value(param, kind, word) {
                        Ok(value) => {
                            words.pop_front();
                            value
                        }
                        // The word can be for what comes next.
                        Err(why) => {
                            let mut next = after.iter();
                            let next = next.any(|(_, kind)| *kind.inner() == Kind::Text);
                            let alone = words.len() == 1;
                            if !kind.optional() || meant(kind, word, alone, next) {
                                return Err(why);
                            }
                            skipped.get_or_insert(why);
                            continue;
                        }
                    },
                },
            };
            args.insert((*param).clone(), value);
        }
        if let Some(word) = words.front() {
            let word = match word {
                Word::Text(text) => text,
                Word::Input => "-",
            };
            return Err(skipped.unwrap_or_else(|| {
                let mut flags = params.iter().filter(|(_, kind)| flag(kind));
                match flags.next() {
                    Some((param, _)) => {
                        format!(
                            "{word:?} is one too many. Write --{} for yes.",
                            dashed(param)
                        )
                    }
                    None => format!("{word:?} is one too many."),
                }
            }));
        }
        for (param, kind) in params.iter().filter(|(_, kind)| flag(kind)) {
            if !kind.optional() {
                args.entry(param.clone()).or_insert(false.into());
            }
        }
        Ok(args)
    }

    /// The command that this word means, if the program has one like that.
    fn called(&self, word: &str) -> Option<&String> {
        let mut commands = self.commands().into_iter();
        commands.find(|name| dashed(name) == dashed(word))
    }

    fn unknown(&self, word: &str) -> String {
        let common = self.common().into_iter().map(|(name, _)| name.to_owned());
        let names = self.commands().into_iter().map(|name| dashed(name));
        let names: Vec<_> = names.chain(common).collect();
        let names = named(&names);
        let own = |name: &String| dashed(name) == dashed(word);
        let mut fuses = self.program.actions.iter().filter(|it| it.1.workflow);
        if let Some((fuse, _)) = fuses.find(|it| own(it.0)) {
            return format!(
                "{fuse} is a fuse, which can wait for an answer. Start it with `frag --app {} --db work.sqlite call {fuse} '{{…}}'`, with its values in JSON.",
                self.name.trim_start_matches("frag run ")
            );
        }
        let mut all = (self.program.actions.keys()).chain(self.program.functions.keys());
        let why = match all.any(own) {
            true => format!("{word} has no `pub(cli)`, so a terminal can't call it."),
            false => format!("There is no {word}."),
        };
        format!("{why} It has {names}. {} --help says more.", self.name)
    }

    /// Do what these words say.
    pub fn run(&self, words: Vec<OsString>, rows: &dyn Rows) -> Result<ExitCode> {
        let json = words.iter().any(|word| word == "--json");
        let mut texts = vec![];
        for word in words {
            let Ok(text) = word.into_string() else {
                return fail(json, WRONG, "One of these words isn't text in UTF-8.");
            };
            texts.push(text);
        }
        // Options can come first, too. Then they are never for the command.
        let ahead = |word: &String| word.starts_with('-') && word != "-" && word != "--";
        let mut before = vec![];
        while texts.first().is_some_and(ahead) {
            let word = texts.remove(0);
            let value = ["--data", "--me"].contains(&&*word) && !texts.is_empty();
            before.push(word);
            if value {
                before.push(texts.remove(0));
            }
        }
        let first = texts.first().map(String::as_str);
        let help = before.iter().any(|word| word == "--help" || word == "-h");
        if first == Some("help") && self.called("help").is_none() {
            let about = texts.get(1).and_then(|word| self.called(word));
            let text = about.map_or_else(|| self.help(), |name| self.help_with(name));
            return done(&text);
        }
        let common = self.common();
        let common = common.iter().find(|(name, _)| first == Some(name));
        let own = first.and_then(|word| self.called(word));
        let named = own.is_some();
        let name = match (own, common, self.only()) {
            (Some(name), ..) => {
                texts.remove(0);
                name.clone()
            }
            (None, Some((name, _)), _) => {
                texts.remove(0);
                return self.look_after(name, [before, texts].concat(), rows);
            }
            // The words are for the only thing it does.
            (None, None, Some(only)) => only.clone(),
            (None, None, None) if first.is_none() && help => return done(&self.help()),
            (None, None, None) => {
                let ours = |word: &&String| {
                    !["--json", "--data", "--me"]
                        .iter()
                        .any(|own| word.starts_with(own))
                };
                let odd = before.iter().find(|word| ahead(word) && ours(word));
                let why = match (first, odd) {
                    (Some(word), _) => self.unknown(word),
                    (None, Some(option)) => {
                        format!(
                            "There is no {option}. {} --help says what there is.",
                            self.name
                        )
                    }
                    (None, None) => format!("Say what it should do.\n\n{}", self.help()),
                };
                return fail(json, WRONG, &why);
            }
        };
        let params = self.program.takes(Through::Cli, &name);
        let params = params.context("Expected a command")?;
        let none = vec![];
        let (ahead, words) = match named {
            true => (before, texts),
            false => (vec![], [before, texts].concat()),
        };
        let ahead = self.sorted(&name, &none, ahead);
        let asked = ahead.and_then(|ahead| {
            let mut asked = self.sorted(&name, params, words)?;
            asked.json |= ahead.json;
            asked.help |= ahead.help;
            asked.place = asked.place.or(ahead.place);
            asked.me = asked.me.or(ahead.me);
            Ok(asked)
        });
        let mut asked = match asked {
            Ok(asked) => asked,
            Err(why) => return fail(json, WRONG, &why),
        };
        if asked.help {
            return done(&match self.only() {
                Some(_) => self.help(),
                None => self.help_with(&name),
            });
        }
        let args = match self.filled(params, &mut asked) {
            Ok(args) => args,
            Err(why) => return fail(json, WRONG, &self.wrong(&name, params, &why)),
        };
        let request = Request::Call {
            room: "main".into(),
            action: name.clone(),
            args,
            id: None,
            through: Through::Cli,
        };
        let (clock, person) = (Clock::local(None)?, asked.person());
        // To ask an app that keeps nothing takes no file.
        if asked.place.is_none() && self.program.tables.is_empty() {
            let reply = self.image.asks(&person, &name, request.clone(), &clock)?;
            if let Some(mut reply) = reply {
                if reply.body["code"] == "app_fault" {
                    reply.body["error"] = json!(rows.mistaken(None, &reply.body));
                }
                return self.answer(&name, asked.json, reply, self.program);
            }
        }
        let (file, mut session) = rows.open(asked.place)?;
        let mut reply = session.at(clock).dispatch(&person, request)?;
        if reply.body["code"] == "app_fault" {
            let kept = session.kept().then_some(&*file);
            reply.body["error"] = json!(rows.mistaken(kept, &reply.body));
        }
        self.answer(&name, asked.json, reply, session.program())
    }

    /// Print what came of a call.
    fn answer(&self, name: &str, json: bool, reply: Reply, program: &Program) -> Result<ExitCode> {
        let mut body = reply.body;
        if reply.status != 200 {
            let code = if reply.status == 400 { WRONG } else { 1 };
            let error = body["error"].as_str();
            return fail(json, code, error.context("Expected an answer")?);
        }
        if json {
            let mut answer = json!({"ok":true,"said":body["said"].take()});
            if let Some(gives) = body.get_mut("gives") {
                answer["gives"] = gives.take();
            }
            return done(&answer.to_string());
        }
        let said = body["said"].as_array().into_iter().flatten();
        let said: Vec<_> = said
            .filter_map(|it| Some(it.as_str()?.to_owned()))
            .collect();
        let text = program.told(name, &said, body.get("gives"));
        match text.is_empty() {
            true => Ok(ExitCode::SUCCESS),
            false => done(&text),
        }
    }

    /// `undo`, `redo` and `history`.
    fn look_after(&self, name: &str, words: Vec<String>, rows: &dyn Rows) -> Result<ExitCode> {
        let json = words.iter().any(|word| word == "--json");
        let none = vec![];
        let asked = match self.sorted(name, &none, words) {
            Ok(asked) => asked,
            Err(why) => return fail(json, WRONG, &why),
        };
        if asked.help {
            let common = self.common();
            let about = common.iter().find(|(known, _)| *known == name);
            let about = about.map_or("", |(_, about)| about);
            let mut text = format!("{about}\n\n  {} {name}", self.name);
            if self.takes_back(name) {
                let page = ("--page".to_owned(), ALSO.to_owned());
                text += &format!("\n\n{}", listed(vec![page]));
            }
            return done(&text);
        }
        if !asked.words.is_empty() {
            let why = self.wrong(name, &none, &format!("{name} takes nothing after it."));
            return fail(json, WRONG, &why);
        }
        if name == "history" && asked.me.is_some() {
            let why = "The history has what everybody did. Leave out --me.";
            return fail(json, WRONG, &self.wrong(name, &none, why));
        }
        let person = asked.person();
        let (file, mut session) = rows.open(asked.place)?;
        if name == "history" {
            drop(session);
            reading::history(&file, json)?;
            return Ok(ExitCode::SUCCESS);
        }
        // Somebody at the page can be faster, and then there is another step.
        for turn in 0.. {
            let view = Request::View {
                room: "main".into(),
                at: None,
                since: None,
                brief: false,
                have: None,
            };
            let view = session.at(Clock::local(None)?).dispatch(&person, view)?;
            if view.status != 200 {
                return self.answer(name, json, view, self.program);
            }
            let step = &view.body[name];
            let (Some(to), Some(at)) = (step["to"].as_u64(), view.body["at"].as_u64()) else {
                let nothing = match name {
                    "undo" => "There is nothing to take back.",
                    _ => "There is nothing to do again.",
                };
                return fail(json, 1, nothing);
            };
            let what = ["label", "detail", "filled"].iter();
            let what = what.filter_map(|key| step[key].as_str());
            let what = what.collect::<Vec<_>>().join(" · ");
            if step["from"] != "cli" && !asked.page {
                let why = format!(
                    "The last one was done on the page: {what}. {} {name} --page does it anyway.",
                    self.name
                );
                return fail(json, 1, &why);
            }
            let change = Request::Change(Mutation {
                room: "main".into(),
                at: at as usize,
                // Another one that starts now means the step after this one.
                id: format!("{name}-{at}-{to}-{}", std::process::id()),
                action: Operation::Undo { to: to as usize },
                offer: None,
            });
            let reply = session.at(Clock::local(None)?).dispatch(&person, change)?;
            if reply.body["code"] == "stale_checkpoint" && turn < 20 {
                continue;
            }
            if reply.status != 200 {
                return self.answer(name, json, reply, self.program);
            }
            let said = match name {
                "undo" => format!("Took back: {what}"),
                _ => format!("Did again: {what}"),
            };
            return done(&match json {
                true => json!({"ok":true,"said":[said]}).to_string(),
                false => said,
            });
        }
        unreachable!()
    }
}

/// The last one that takes a word. A Bool is only there or not.
fn last(params: &Fields) -> Option<&String> {
    let mut params = params.iter().rev();
    params
        .find(|(_, kind)| *kind.inner() != Kind::Bool)
        .map(|(param, _)| param)
}

fn takes_rest(kind: &Kind) -> bool {
    matches!(kind.inner(), Kind::Text | Kind::Vector(_))
}

/// Two columns, the first as wide as it needs to be.
fn listed(lines: Vec<(String, String)>) -> String {
    let wide = lines.iter().map(|(name, _)| name.chars().count()).max();
    let wide = wide.unwrap_or_default().min(32);
    let line = |(name, about): &(String, String)| {
        let gap = " ".repeat(wide.saturating_sub(name.chars().count()));
        format!("  {name}{gap}  {about}").trim_end().to_owned()
    };
    lines.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// What somebody else stored can't move the cursor of whoever reads it here, or
/// write over the lines above. Another program gets it as it is.
fn seen(text: &str, reader: bool) -> Cow<'_, str> {
    let moves = |c: char| c.is_control() && !matches!(c, '\n' | '\t');
    match reader && text.contains(moves) {
        true => text.replace(moves, " ").into(),
        false => text.into(),
    }
}

fn done(text: &str) -> Result<ExitCode> {
    let text = seen(text, std::io::stdout().is_terminal());
    let end = if text.ends_with('\n') { "" } else { "\n" };
    terminal::write(format!("{text}{end}").as_bytes())?;
    Ok(ExitCode::SUCCESS)
}

fn fail(json: bool, code: u8, why: &str) -> Result<ExitCode> {
    if json {
        let _ = done(&json!({"ok":false,"error":why}).to_string())?;
    }
    // How it ends says enough if nobody reads this.
    let mut to = std::io::stderr();
    let why = seen(why, to.is_terminal());
    let _ = writeln!(to, "{why}");
    Ok(code.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_text_moves_no_cursor() {
        let text = "a\tb\n\x1b[2Jc\r\u{9b}1Ad\x07 é";
        assert_eq!(seen(text, true), "a\tb\n [2Jc  1Ad  é");
        assert_eq!(seen(text, false), text);
    }
}
