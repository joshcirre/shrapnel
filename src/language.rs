pub mod browser;
mod builtins;
mod bundle;
pub mod codes;
mod columns;
pub use builtins::Builtin;
use bundle::identifier_token;
use columns::Within;
mod declarations;
mod expressions;
mod fuses;
mod hints;
pub(crate) use fuses::RUN;
#[cfg(feature = "native")]
pub use hints::habit;
pub mod index;
use index::{Index, Operation};
mod layout;
mod mistakes;
pub use mistakes::Several;
use mistakes::{Open, Past, Place, Stopped};
mod name;
pub use name::Name;
#[cfg(feature = "native")]
mod notes;
mod scenarios;
mod screens;
pub use scenarios::{ScenarioStep, about_a_fuse, is_person};
mod statements;
mod tenant;
pub use screens::{Component, Display, Example, Input, Screen, Source, Tone, Toned};
#[cfg(feature = "native")]
pub(crate) use tenant::drill_body;
pub use tenant::{Tenant, starter};

use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashMap},
};

/// Site references are literals. A row, form or query cannot supply a URL.
pub fn site_path(path: &str) -> Result<String> {
    ensure!(
        path.starts_with('/')
            && !path.starts_with("//")
            && path
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"/._-".contains(&c))
            && !path.split('/').any(|part| matches!(part, "." | "..")),
        "Use a root-relative site path such as /example/ or /assets/brand.svg"
    );
    Ok(path.to_owned())
}

pub fn section_id(name: &str) -> Result<String> {
    ensure!(
        name.starts_with(|c: char| c.is_ascii_alphabetic())
            && !name.starts_with("step-")
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)),
        "Use a section name such as replay or read-code. The step- prefix is reserved."
    );
    Ok(name.to_owned())
}

pub fn site_link(path: &str) -> Result<String> {
    if let Some((page, name)) = path.split_once('#') {
        if !page.is_empty() {
            site_path(page)?;
            ensure!(
                !page.contains("//") && (page.ends_with('/') || page.ends_with(".html")),
                "Link to a section on a page such as /example/#details"
            );
        }
        if let Some(file) = name.strip_prefix("edit/") {
            // A source link names one published program on another page.
            // The editor looks up that literal in its own manifest.
            ensure!(
                !page.is_empty()
                    && file
                        .strip_suffix(".shr")
                        .is_some_and(|stem| !stem.is_empty()
                            && stem
                                .bytes()
                                .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))),
                "Use a published program name such as /lab/#edit/example.shr"
            );
        } else {
            section_id(name)?;
        }
        Ok(path.to_owned())
    } else {
        site_path(path)
    }
}

/// External links are opt-in literals. Keep ordinary paths and asset URLs
/// local, and disallow credentials, query strings or encoded delimiters.
pub fn external_link(url: &str) -> Result<String> {
    let destination = url
        .strip_prefix("https://")
        .context("Use an explicit HTTPS link")?;
    let (host, path) = destination.split_once('/').unwrap_or((destination, ""));
    ensure!(
        host.contains('.')
            && host.split('.').all(|part| !part.is_empty()
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')),
        "Invalid external host"
    );
    site_path(&format!("/{path}"))?;
    Ok(url.into())
}

impl Parser<'_> {
    fn site_path(&mut self) -> Result<String> {
        let path: String = serde_json::from_str(self.plain()?).context("Use a quoted site path")?;
        // A mistake is in the path, not in whatever comes after it.
        site_path(&path).inspect_err(|_| self.pos -= 1)
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Text,
    Int,
    Revision,
    Bool,
    Named(String),
    Vector(Box<Kind>),
    /// A day, such as 2026-07-31.
    Date,
    /// A time of day, such as 14:05.
    Time,
    /// A day and what the clock on the wall said, such as 2026-07-31T14:05:00.
    DateTime,
    /// A value that can be missing. It is `null` outside the program.
    Optional(Box<Kind>),
    /// A row of this table, as it was when somebody read it. Only a function
    /// and a component take one.
    Row(String),
    /// An item of a list with how often it is there. Only `tally` makes one,
    /// and nothing can declare or keep it.
    #[serde(skip)]
    Tally(Fields),
    /// Only `none` itself, before it is known what else could be there.
    #[serde(skip)]
    Nothing,
}

/// Error messages show a type.
impl std::fmt::Debug for Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text => f.write_str("Text"),
            Self::Int => f.write_str("Int"),
            Self::Revision => f.write_str("Revision"),
            Self::Bool => f.write_str("Bool"),
            Self::Date => f.write_str("Date"),
            Self::Time => f.write_str("Time"),
            Self::DateTime => f.write_str("DateTime"),
            Self::Named(name) | Self::Row(name) => f.write_str(name),
            Self::Vector(item) => write!(f, "Vec<{item:?}>"),
            Self::Optional(kind) => write!(f, "{kind:?}?"),
            Self::Tally(fields) => write!(f, "Tally<{:?}>", fields[0].1),
            Self::Nothing => f.write_str("none"),
        }
    }
}

impl Kind {
    /// The type of the value when it is there.
    pub fn inner(&self) -> &Self {
        match self {
            Self::Optional(kind) => kind,
            other => other,
        }
    }

    /// What stands for no value of this kind, if there is something.
    #[cfg(feature = "sessions")]
    pub(crate) fn empty(&self) -> Option<Value> {
        match self {
            Kind::Optional(_) => Some(Value::Null),
            Kind::Text => Some("".into()),
            Kind::Int => Some(0.into()),
            Kind::Bool => Some(false.into()),
            _ => None,
        }
    }

    pub fn optional(&self) -> bool {
        matches!(self, Self::Optional(_))
    }

    /// Whether a row is in it, which nobody can type.
    fn has_row(&self) -> bool {
        match self {
            Self::Row(_) => true,
            Self::Vector(kind) | Self::Optional(kind) => kind.has_row(),
            _ => false,
        }
    }

    /// Whether one value of it can be less than another.
    pub fn counts(&self) -> bool {
        matches!(self, Self::Int) || self.dated()
    }

    pub fn dated(&self) -> bool {
        matches!(self, Self::Date | Self::Time | Self::DateTime)
    }

    /// Whether a value of another type can go here.
    fn takes(&self, other: &Self) -> bool {
        self == other
            || matches!(self, Self::Optional(kind) if **kind == *other || *other == Self::Nothing)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Definition {
    Struct(Fields),
    Enum(Names),
}

#[derive(Debug, Serialize)]
pub struct Function {
    pub params: Fields,
    /// Nothing for one that is only there for what it does.
    pub output: Option<Kind>,
    pub needs: Names,
    pub fails: Names,
    pub body: Vec<Step>,
    /// Whether it or a function it calls changes rows or says something.
    #[serde(skip)]
    pub writes: bool,
    /// Whether it or a function it calls rolls dice.
    #[serde(skip)]
    random: bool,
    /// How it can move a date or a time too far, if it can.
    #[serde(skip)]
    strays: Option<&'static str>,
}

impl Function {
    /// Whether the same arguments always lead to the same result, as long as
    /// no row changes, and it changes none itself.
    pub(crate) fn steady(&self) -> bool {
        !self.random && self.needs.iter().all(|need| need.ends_with(".read"))
    }
}

impl Function {
    /// Why a page can't call it, and why not everything can be done with its
    /// result at once.
    fn does(&self) -> &'static str {
        let rows = self.needs.iter().any(|need| need.ends_with(".write"));
        if rows {
            "changes rows"
        } else {
            "says something"
        }
    }
}

#[derive(Default)]
struct Contract {
    /// What somebody wrote down after `needs`.
    needs: Names,
    /// The tables that it reads, also through what it calls. Nobody has to
    /// write those down.
    reads: RefCell<Names>,
    /// Whether it can read tables. Not what a drill gives, and not a default.
    looks: bool,
    fails: Names,
    returns: Option<Kind>,
    function: bool,
    workflow: bool,
    rendering: bool,
    /// Whether it can change rows. Not a page, and not what a drill expects.
    writes: bool,
    /// Whether `random` can be used. Only where a result is written down.
    random: bool,
    /// Whether it begins again after each reply, as a fuse on a page does.
    again: bool,
    /// Inside an `always` invariant block (`expect <cond>` is allowed).
    invariant: bool,
}

impl Contract {
    /// A row that is passed on counts as reading its table.
    fn takes(&mut self, params: &Fields) {
        for (_, kind) in params {
            if let Kind::Row(table) = kind {
                self.needs.insert(qualified(table, "read"));
            }
        }
    }

    /// Write down that it reads this table.
    fn read(&self, table: &str) -> Result<()> {
        ensure!(
            self.looks,
            "Only an action, a function, a component and the page read {table}. Write the value itself here."
        );
        self.reads.borrow_mut().insert(table.to_owned());
        Ok(())
    }

    /// Everything that it uses. A table that it can write is not there twice,
    /// so a program is stored the same whoever wrote down what it reads.
    fn uses(&mut self) -> Names {
        let mut needs = std::mem::take(&mut self.needs);
        for table in self.reads.take() {
            if !needs.contains(&qualified(&table, "write")) {
                needs.insert(qualified(&table, "read"));
            }
        }
        needs
    }
}

pub type Fields = Vec<(String, Kind)>;
/// One fixed value for some of the columns of a table.
pub type Defaults = BTreeMap<String, Value>;
pub type Names = BTreeSet<String>;
type Scope = BTreeMap<String, Kind>;

#[derive(Debug, Default, Serialize)]
pub struct Program {
    #[serde(skip)]
    pub source: String,
    /// Where each line came from, when more than one file made this program.
    #[serde(skip)]
    pub lines: Vec<(String, usize)>,
    // The source travels with a checkpoint. Its spelling is a reader
    // requirement, never part of the executable program's fingerprint.
    #[serde(skip)]
    pub uses_layout: bool,
    /// Whether it asks for the date, the time or a random number. Then its
    /// host writes down a clock with every decision.
    #[serde(skip)]
    pub uses_clock: bool,
    /// Whether it asks who is acting. Then a page is only for one person.
    #[serde(skip)]
    pub uses_me: bool,
    /// Whether a page of it has something to `notify` people of.
    #[serde(skip)]
    pub notifies: bool,
    /// Inputs that a form takes as 12.50, such as `pay.cents`, with their
    /// digits. Any other form for the same action can do that too.
    #[serde(skip)]
    pub amounts: BTreeMap<String, u32>,
    /// Inputs that a form takes from a file, such as `add_file.content`. The
    /// hosts of a program with one have more room for a request.
    #[serde(skip)]
    pub files: Names,
    /// The values of each enum in the order they were written.
    #[serde(skip)]
    pub variants: BTreeMap<String, Vec<String>>,
    pub workspace: String,
    pub tables: BTreeMap<String, Fields>,
    /// What a new row has in a column that nobody named.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub defaults: BTreeMap<String, Defaults>,
    pub effects: BTreeMap<String, Fields>,
    pub actions: BTreeMap<String, Action>,
    /// The fuses that a page starts or answers. Their actions begin them.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub fuses: BTreeMap<String, Fuse>,
    pub view: Option<View>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub types: BTreeMap<String, Definition>,
    /// What people read for the values of an enum, if that isn't the word
    /// itself. A row always keeps the word.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub names: BTreeMap<String, BTreeMap<String, String>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub functions: BTreeMap<String, Function>,
    /// The functions that somebody can ask by their name, and from where.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub questions: BTreeMap<String, Names>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub outputs: BTreeMap<String, Kind>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub layers: BTreeMap<String, Names>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub providers: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub model_prompts: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub read_bindings: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub components: BTreeMap<String, Component>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen: Option<Screen>,
    // Packaging hints never grant access to files or affect durable decisions.
    #[serde(skip)]
    pub browser: Option<browser::Browser>,
    // Teaching examples do not alter a decision's executable identity.
    #[serde(skip)]
    pub examples: BTreeMap<String, Example>,
    #[serde(skip)]
    pub scenarios: BTreeMap<String, Vec<(Location, ScenarioStep)>>,
    // App-wide test/verification invariants (`always "..."`). Excluded from the
    // program fingerprint so adding invariants never invalidates saved runs.
    #[serde(skip)]
    pub invariants: BTreeMap<String, Vec<Step>>,
    /// Which round of a loop each step of a drill is part of.
    #[serde(skip)]
    pub rounds: BTreeMap<String, Vec<String>>,
    // What a customer's version may replace. A promise about future source,
    // not a difference in what this program does.
    #[serde(skip)]
    pub open: Names,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum InputDefault {
    Literal(String),
    Column { from: String },
}

#[derive(Debug, Serialize)]
pub struct View {
    pub name: String,
    pub table: String,
    pub title: String,
    pub subtitle: String,
    pub show: Vec<String>,
    pub labels: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub defaults: BTreeMap<String, InputDefault>,
    pub flags: BTreeMap<String, [String; 2]>,
    pub create: Option<String>,
    pub actions: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Action {
    #[serde(skip_serializing_if = "Names::is_empty")]
    pub fails: Names,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub workflow: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub proposal: bool,
    /// Nobody can take this back, nor what the same person did before it.
    #[serde(rename = "final", skip_serializing_if = "std::ops::Not::not")]
    pub last: bool,
    pub channels: Names,
    pub params: Fields,
    /// What it gives back to whoever calls it by its name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<Kind>,
    pub needs: Names,
    pub body: Vec<Step>,
}

/// Where somebody can call an action or a function by its name: in a terminal,
/// or with a request, as devices and scripts do.
pub const CALLED: [&str; 3] = ["cli", "http", ANSWER];

/// How the host itself gives a fuse what a model or a service said. No program
/// writes this, and no request can say that it comes from there.
pub const ANSWER: &str = "answer";

impl Program {
    /// Whether anything in it can be called by its name.
    pub fn callable(&self) -> bool {
        CALLED
            .iter()
            .any(|channel| self.calls(channel).next().is_some())
    }

    /// The names of all that somebody can call.
    pub fn callables(&self) -> std::collections::BTreeSet<&String> {
        CALLED.iter().flat_map(|from| self.calls(from)).collect()
    }

    /// The names that somebody can call from there. A workflow waits for
    /// answers, which only a workspace keeps.
    pub fn calls<'a>(&'a self, channel: &'a str) -> impl Iterator<Item = &'a String> {
        let actions = self.actions.iter().filter(move |(_, action)| {
            action.channels.contains(channel) && !action.workflow && !action.proposal
        });
        let questions = self.questions.iter();
        let questions = questions.filter(move |(_, channels)| channels.contains(channel));
        let names = actions.map(|(name, _)| name);
        names.chain(questions.map(|(name, _)| name))
    }
}

/// A fuse in a session, and what it can wait for by the last word of its
/// signal.
#[derive(Debug, Serialize)]
pub struct Fuse {
    pub body: Vec<Step>,
    pub questions: BTreeMap<String, Question>,
}

#[derive(Debug, Serialize)]
pub struct Question {
    pub signal: String,
    /// Whether an answer has each field of the reply on its own.
    pub parts: bool,
    #[serde(skip)]
    takes: Fields,
}

#[derive(Debug, Serialize)]
pub enum Step {
    Bind(String, Expr),
    /// A new value for a `var`.
    Set(String, Expr),
    Fail(String),
    If(Expr, Vec<Step>, Vec<Step>),
    For(String, Expr, Vec<Step>),
    ForRows(String, String, Vec<Step>),
    /// Some of the rows, or in another order than that of their IDs.
    Each(Box<Each>),
    Return(Expr),
    /// Leave the loop around it, or go on with its next round.
    Break,
    Continue,
    Await(String, String, Assignments),
    Get(String, String, Expr),
    Require(Expr, Expr),
    Update(String, Expr, Assignments),
    /// Without an `id` the row gets the next one.
    Insert(String, Assignments),
    /// The same, and keep its ID under a name.
    Added(String, String, Assignments),
    Delete(String, Expr),
    Emit(String, Assignments),
    Render(Box<Display>),
    /// Call a function for what it does.
    Do(Expr),
    /// A sentence for the person who just did this. The record doesn't have it.
    Say(Expr),
    /// Begin a fuse of a session, or go on with it after a reply.
    Fuse(String, Option<String>),
}

pub type Assignments = Vec<(String, Expr)>;

#[derive(Debug, Serialize)]
pub struct Each {
    pub name: String,
    pub table: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<Expr>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub by: Vec<Order>,
    /// How many rows at most.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<Expr>,
    pub body: Vec<Step>,
}

#[derive(Debug, Serialize)]
pub struct Order {
    pub column: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub desc: bool,
    /// The values of an enum, which sort in the order they were written.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub among: Vec<String>,
    /// Where each of them is. There can be thousands.
    #[serde(skip)]
    places: HashMap<String, usize>,
    /// What is worked out for each row, instead of a column.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worked: Option<Expr>,
}

impl Order {
    pub(crate) fn new(column: String, desc: bool, among: Vec<String>) -> Self {
        let places = among.iter().cloned().zip(0..).collect();
        Self {
            column,
            desc,
            among,
            places,
            worked: None,
        }
    }

    fn worked(self, worked: Option<Expr>) -> Self {
        Self { worked, ..self }
    }

    pub(crate) fn place(&self, value: &Value) -> Option<usize> {
        self.places.get(value.as_str()?).copied()
    }
}

/// `paid: false` or `due < today()` between the brackets of `count` or `sum`.
#[derive(Debug, Serialize)]
pub struct Filter {
    pub column: String,
    pub op: String,
    pub value: Expr,
}

#[derive(Debug, Serialize)]
pub enum Expr {
    Value(Value),
    Ref(Name),
    Template(Vec<Expr>),
    Compare(Box<Expr>, bool, Box<Expr>),
    Not(Box<Expr>),
    Logic(Box<Expr>, bool, Box<Expr>),
    /// `a ?? b`, where the second is for when the first is none.
    Otherwise(Box<Expr>, Box<Expr>),
    Binary(Box<Expr>, String, Box<Expr>),
    /// The same with a date or a time on the left.
    Dated(Box<Expr>, String, Box<Expr>),
    Call(Builtin, Vec<Expr>),
    /// `a to b` after `for x in`, with both ends. It is nowhere else.
    Range(Box<Expr>, Box<Expr>),
    /// One item of a list, counted from 0.
    Item(Box<Expr>, Box<Expr>),
    /// `cents` in `lines[0].cents`, or a longer path. A name has its own path.
    Part(Box<Expr>, String),
    /// A value of this enum, in the words that people read.
    Named(Box<Expr>, String),
    Invoke(String, Assignments),
    Record(Assignments),
    List(Vec<Expr>),
    Len(Box<Expr>),
    Grouped(Box<Expr>),
    Join(Box<Expr>, Box<Expr>),
    ReplaceOnce(Box<Expr>, Box<Expr>, Box<Expr>),
    Count(String, Option<(String, Box<Expr>)>),
    Sum(String, String),
    /// How many rows fit all of these, or the sum of one column over them.
    Among(String, Option<String>, Vec<Filter>),
    /// The lowest value of a column over the rows that fit, or the highest.
    Extreme(String, String, bool, Vec<Filter>),
    /// Add a row, where its new ID goes to a `var` or out of a function.
    Insert(String, Assignments),
    /// `name` in `clients.get(id).name`. Without a column it is the whole row,
    /// for a function or a component that takes one.
    Got(String, Box<Expr>, Option<String>),
}

type Token<'a> = (usize, &'a str, usize);

struct Parser<'a> {
    words: Vec<Token<'a>>,
    lines: &'a [&'a str],
    index: Option<&'a mut Index>,
    pos: usize,
    /// The text whose braces hold the words that are being read.
    inside: Option<usize>,
    module: String,
    source_kind: SourceKind,
    nesting: usize,
    /// How deep the values go that were read since this was last 0.
    tall: usize,
    strays: Option<&'static str>,
    /// Whether 2026-07-31 is a date here.
    dates: bool,
    /// The fuses on the page, with what they wait for.
    asks: fuses::Asks<'a>,
    /// Whether what was read so far needs a clock, asks who is there, or rolls
    /// dice.
    clock: bool,
    me: bool,
    notifies: bool,
    random: bool,
    /// Whether it changes rows or says something.
    writes: bool,
    /// Where the whole value of a statement begins. Only there can a function
    /// be called that changes rows, so that nobody has to wonder when it does.
    whole: Option<usize>,
    amounts: BTreeMap<String, u32>,
    files: Names,
    within: Within,
    /// Whether a row can be a parameter here.
    rows: bool,
    /// Whether a loop is around this line.
    looping: bool,
    /// The names that have one value each in this round of a drill's loop.
    rounds: Vec<scenarios::Round>,
    /// How much those have put into the steps so far.
    held: u64,
    /// The parts with a mistake that was found before.
    passed: BTreeSet<Place>,
    /// The parts around this word, with the smallest one last.
    open: Vec<Open>,
}

// Applying candidate limits to the installed program would also change
// which historical checkpoints can be opened by an upgraded runtime.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SourceKind {
    Application,
    Candidate,
}

const MAX_NESTING: usize = 48;
/// For every program, so that none passes a check and then uses up the stack
/// of the thread that runs it. Far beyond what anybody writes.
const DEEPEST: usize = 200;
/// How deep the tree of one value goes. A chain of signs is one, too.
const TALLEST: usize = 500;

#[derive(Debug, Clone, Default, Serialize)]
pub struct Location {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    pub line: usize,
    pub column: usize,
}

impl std::fmt::Display for Location {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.file {
            Some(file) => write!(f, "{file}:{}:{}", self.line, self.column),
            None => write!(f, "Line {}, column {}", self.line, self.column),
        }
    }
}

pub fn compile(source: &str) -> Result<Program> {
    compile_mapped(source, &[], SourceKind::Application)
}

#[cfg(any(feature = "native", feature = "playback"))]
pub(crate) fn compile_candidate(source: &str) -> Result<Program> {
    compile_mapped(source, &[], SourceKind::Candidate)
}

fn qualified(name: &str, field: &str) -> String {
    let mut path = String::with_capacity(name.len() + 1 + field.len());
    path.push_str(name);
    path.push('.');
    path.push_str(field);
    path
}

// Most token boundaries have zero or one ASCII spaces. Preserve the full
// Unicode whitespace rules, including vertical tab (outside trim_ascii_start).
fn skip_space(input: &str) -> &str {
    let rest = input.trim_ascii_start();
    if matches!(rest.as_bytes().first(), Some(11 | 128..=255)) {
        rest.trim_start()
    } else {
        rest
    }
}

/// Where a string ends, given what follows its opening quote.
fn closing(text: &[u8]) -> Option<usize> {
    let mut escaped = false;
    text.iter().position(|&c| {
        let closes = !escaped && c == b'"';
        escaped = !escaped && c == b'\\';
        closes
    })
}

/// The same where a value between braces can have quotes of its own, for what
/// follows a `"` or a `{`. Nothing if they don't pair up, as in plain text.
fn pair(open: u8, text: &[u8]) -> Option<usize> {
    let mut inside = vec![open];
    let mut at = 0;
    loop {
        match (*inside.last()?, *text.get(at)?) {
            (b'"', b'"') | (b'{', b'}') if inside.len() == 1 => return Some(at),
            (b'"', b'"') | (b'{', b'}') => drop(inside.pop()),
            (b'"', b'\\') => at += 1,
            (b'{', b'\\') => return None,
            (b'{', b'"') if text[..at].trim_ascii_end().ends_with(b"raw") => {
                at += closing(&text[at + 1..])? + 1;
            }
            (_, b'{') => inside.push(b'{'),
            (b'{', b'"') => inside.push(b'"'),
            _ => {}
        }
        at += 1;
    }
}

/// Add the words of a line from one byte on. An error is the column of a
/// string that doesn't end.
fn lex<'a>(
    words: &mut Vec<Token<'a>>,
    line: usize,
    s: &'a str,
    from: usize,
) -> std::result::Result<(), usize> {
    let mut rest = skip_space(&s[from..]);
    // Once braces don't pair up, the rest of the line is only read once.
    let mut paired = true;
    while !rest.is_empty() && !rest.starts_with("//") {
        let column = s.len() - rest.len() + 1;
        // All delimiters are ASCII, so a quote or backslash can never
        // be part of a multibyte scalar. JSON validates escapes later.
        let end = match rest.as_bytes() {
            [b'"', text @ ..] => {
                let end = closing(text);
                let raw = words.last().is_some_and(|word| word.1 == "raw");
                let braces = end.is_some_and(|end| text[..end].contains(&b'{'));
                let whole = (paired && braces && !raw).then(|| pair(b'"', text));
                paired &= whole != Some(None);
                whole.flatten().or(end).ok_or(column)? + 2
            }
            [b'=' | b'!' | b'>' | b'<' | b'+' | b'-', b'=', ..]
            | [b'-', b'>', ..]
            | [b'?', b'?', ..] => 2,
            [first, tail @ ..] if first.is_ascii_alphanumeric() || *first == b'_' => {
                1 + tail
                    .iter()
                    .take_while(|c| c.is_ascii_alphanumeric() || **c == b'_')
                    .count()
            }
            [first, ..] if first.is_ascii() => 1,
            _ => rest.chars().next().unwrap().len_utf8(),
        };
        words.push((line, &rest[..end], column));
        rest = skip_space(&rest[end..]);
    }
    Ok(())
}

/// Make one word of a date or a time of day, such as 2026-07-31 or 09:30. Only
/// in a program that has dates, since the first used to be a subtraction.
fn dates<'a>(words: &mut Vec<Token<'a>>, lines: &[&'a str]) -> bool {
    const SIGNS: &[&str] = &["Date", "Time", "DateTime", "today", "now"];
    let dated = words
        .iter()
        .any(|&(line, word, column)| match word.as_bytes() {
            // A page can ask for the date between braces and nowhere else.
            [b'"', ..] => word.contains('{') && (word.contains("today(") || word.contains("now(")),
            // Nothing else was ever written like a time.
            [b'0'..=b'9', ..] => {
                written(&lines[line - 1][column - 1..]).is_some_and(|end| end != 10)
            }
            _ => SIGNS.contains(&word),
        });
    if dated {
        join_dates(words, lines);
    }
    dated
}

/// How much of the text is a date, a time or both.
fn written(text: &str) -> Option<usize> {
    let fits = |at: usize, pattern: &str| {
        let text = text.as_bytes().get(at..at + pattern.len())?;
        let fits = text.iter().zip(pattern.bytes()).all(|(have, want)| {
            if want == b'0' {
                have.is_ascii_digit()
            } else {
                *have == want
            }
        });
        fits.then_some(at + pattern.len())
    };
    let end = match fits(0, "0000-00-00") {
        Some(end) => ["T00:00:00", "T00:00"]
            .into_iter()
            .find_map(|time| fits(end, time))
            .unwrap_or(end),
        None => fits(0, "00:00")?,
    };
    let more = text.as_bytes().get(end);
    (!more.is_some_and(u8::is_ascii_alphanumeric)).then_some(end)
}

fn join_dates<'a>(words: &mut Vec<Token<'a>>, lines: &[&'a str]) {
    let mut kept: Vec<Token> = Vec::with_capacity(words.len());
    let mut covered = (0, 0);
    for &word in words.iter() {
        let (line, text, column) = word;
        if line == covered.0 && column < covered.1 {
            continue;
        }
        if text.starts_with(|c: char| c.is_ascii_digit())
            && matches!(text.len(), 2 | 4)
            && let rest = &lines[line - 1][column - 1..]
            && let Some(end) = written(rest)
        {
            covered = (line, column + end);
            kept.push((line, &rest[..end], column));
        } else {
            kept.push(word);
        }
    }
    *words = kept;
}

fn compile_mapped(
    source: &str,
    lines: &[(String, usize)],
    source_kind: SourceKind,
) -> Result<Program> {
    parse(source, (lines, None), source_kind, None)
}

/// `customer` is the file whose functions replace some of the app's. The first
/// line of each has an `open` in front that nobody wrote there.
fn parse(
    source: &str,
    origin: (&[(String, usize)], Option<&str>),
    source_kind: SourceKind,
    index: Option<&mut Index>,
) -> Result<Program> {
    parse_past(source, origin, source_kind, index, &mut Past::default())
}

/// The same without the parts that have a mistake already.
fn parse_past<'a>(
    source: &'a str,
    (lines, customer): (&[(String, usize)], Option<&str>),
    source_kind: SourceKind,
    index: Option<&mut Index>,
    past: &mut Past<'a>,
) -> Result<Program> {
    let source_lines: Vec<_> = source.lines().collect();
    let locate = |line: usize, byte: usize| {
        let code = source_lines.get(line - 1).copied().unwrap_or_default();
        let column = code[..byte - 1].chars().count() + 1;
        match lines.get(line - 1) {
            Some((file, original)) => {
                let added = customer == Some(file) && code.starts_with(tenant::OPEN);
                let added = if added { tenant::OPEN.len() } else { 0 };
                Location {
                    file: Some(file.clone()),
                    line: *original,
                    column: column.saturating_sub(added).max(1),
                }
            }
            None => Location {
                file: None,
                line,
                column,
            },
        }
    };
    // The layout only knows where a mistake is in the file it came from.
    let failed = std::cell::Cell::new(0);
    let locate = |line: usize, byte: usize| {
        failed.set(line);
        locate(line, byte)
    };
    let mut words = Vec::with_capacity(source.len() / 6);
    for (line, s) in source_lines.iter().enumerate() {
        if past.lines.contains(&(line + 1)) {
            continue;
        }
        lex(&mut words, line + 1, s, 0).map_err(|column| {
            past.stopped = Some(Stopped::Line(line + 1));
            anyhow::anyhow!("Unterminated string").context(locate(line + 1, column))
        })?;
    }
    let dates = dates(&mut words, &source_lines);
    let end = (
        source_lines.len().max(1),
        "<end>",
        source_lines.last().copied().unwrap_or_default().len() + 1,
    );
    let uses_layout = words.first().is_some_and(|word| word.1 == "app");
    if uses_layout {
        if past.nameless {
            let app = words[0];
            let first = words.partition_point(|word| word.0 == app.0);
            words.splice(1..first, [(app.0, "App", app.2)]);
        }
        words = layout::expand(&words, end, &source_lines, &locate, past.on)
            .inspect_err(|_| past.stopped = Some(Stopped::Line(failed.get())))?;
    }
    let asks = match uses_layout {
        true => fuses::on_a_page(&words),
        false => fuses::Asks::new(),
    };
    fuses::join(&mut words, &source_lines, &asks);
    words.push(end);
    let all = (past.on && uses_layout).then(|| words.clone());
    let mut parser = Parser {
        words,
        lines: &source_lines,
        index,
        pos: 0,
        inside: None,
        module: String::new(),
        source_kind,
        nesting: 0,
        tall: 0,
        strays: None,
        dates,
        asks,
        clock: false,
        me: false,
        notifies: false,
        random: false,
        writes: false,
        whole: None,
        amounts: BTreeMap::new(),
        files: Names::new(),
        within: Within::Page,
        rows: false,
        looping: false,
        rounds: vec![],
        held: 0,
        passed: std::mem::take(&mut past.parts),
        open: vec![],
    };
    let program = parser.program();
    past.parts = std::mem::take(&mut parser.passed);
    past.stopped = all.map(|words| Stopped::Part(std::mem::take(&mut parser.open), words));
    let mut program = program
        .map_err(|error| parser.retell(error))
        .with_context(|| match (parser.seen(), parser.inside) {
            // The end of what stands between braces is not that of the file.
            ("<end>", Some(_)) => "Near `}`".into(),
            ("" | "<end>", _) => "Near the end".into(),
            (word, _) => format!("Near `{word}`"),
        })
        .with_context(|| {
            let (line, _, column) = parser.words[parser.pos];
            locate(line, column)
        })?;
    for example in program.examples.values_mut() {
        example.location = locate(example.location.line, example.location.column);
        for (location, _, _) in &mut example.choices {
            *location = locate(location.line, location.column);
        }
        for (location, _) in example.expected.values_mut() {
            *location = locate(location.line, location.column);
        }
    }
    for steps in program.scenarios.values_mut() {
        for (location, _) in steps {
            *location = locate(location.line, location.column);
        }
    }
    if let Some(index) = parser.index {
        index.remap(locate);
    }
    program.source = source.to_owned();
    program.lines = lines.to_vec();
    program.uses_clock = parser.clock;
    program.uses_me = parser.me;
    program.notifies = parser.notifies;
    program.amounts = parser.amounts;
    program.files = parser.files;
    Ok(program)
}

impl<'source> Parser<'source> {
    fn nested<T>(&mut self, parse: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let most = match self.source_kind {
            SourceKind::Application => DEEPEST,
            SourceKind::Candidate => MAX_NESTING,
        };
        ensure!(
            self.nesting < most,
            "Syntax nesting exceeds {most} levels. Split this into smaller expressions or functions."
        );
        self.nesting += 1;
        let result = parse(self);
        self.nesting -= 1;
        result
    }

    fn position(&self) -> Location {
        let (line, _, column) = self.words[self.pos];
        Location {
            line,
            column,
            file: None,
        }
    }
    fn peek(&self) -> &str {
        self.words[self.pos].1
    }
    /// The next word as the file has it. An indented block ends without a `}`,
    /// and `page` has another name in here.
    fn seen(&self) -> &str {
        let (line, word, column) = self.words[self.pos];
        let code = self
            .lines
            .get(line - 1)
            .and_then(|line| line.get(column - 1..));
        match code {
            Some(code) if !code.starts_with(word) => {
                let more = |c: char| c.is_alphanumeric() || c == '_';
                let end = code.find(|c| !more(c)).unwrap_or(code.len());
                let first = code.chars().next().map_or(0, char::len_utf8);
                &code[..end.max(first)]
            }
            _ => word,
        }
    }
    fn next_is(&self, word: &str) -> bool {
        self.words
            .get(self.pos + 1)
            .is_some_and(|token| token.1 == word)
    }
    // Punctuation, keywords, numeric literals and JSON string tokens need
    // no owned copy. Only names that survive parsing enter the program.
    fn take(&mut self) -> Result<&'source str> {
        ensure!(self.peek() != "<end>", "Unexpected end of source");
        self.pos += 1;
        Ok(self.words[self.pos - 1].1)
    }
    /// Take a text that has no values between its braces. The lexer can't tell,
    /// so it may have read on from a `{` in this one to a `}` in the next.
    fn plain(&mut self) -> Result<&'source str> {
        let (line, word, column) = self.words[self.pos];
        if word.starts_with('"')
            && let Some(end) = closing(&word.as_bytes()[1..]).map(|end| end + 2)
            && end < word.len()
        {
            let code = &self.lines[line - 1][..column - 1 + word.len()];
            let mut words = vec![(line, &word[..end], column)];
            let from = column - 1 + end;
            lex(&mut words, line, code, from)
                .map_err(|_| anyhow::anyhow!("Unterminated string"))?;
            fuses::join(&mut words, self.lines, &self.asks);
            let last = words[words.len() - 1];
            let read = last.2 - 1 + last.1.len();
            let mut until = self.pos + 1;
            if !skip_space(&code[read..]).is_empty() {
                // The text went on into a comment, and so does what follows.
                let more = |&(at, word, from): &Token| {
                    at == line
                        && from > column
                        && self.lines[line - 1][from - 1..].starts_with(word)
                };
                while more(&self.words[until]) {
                    until += 1;
                }
            }
            self.words.splice(self.pos..until, words);
        }
        let word = self.take()?;
        if word.starts_with('"') {
            expressions::quoted(word)?;
        }
        Ok(word)
    }
    fn eat(&mut self, token: &str) -> bool {
        if self.peek() != token {
            return false;
        }
        self.pos += 1;
        true
    }
    fn expect(&mut self, token: &str) -> Result<()> {
        ensure!(self.eat(token), "Expected `{token}`");
        Ok(())
    }
    fn identifier(&mut self) -> Result<&'source str> {
        ensure!(
            identifier_token(self.peek()),
            "Expected an identifier{}",
            match hints::instead(self.peek()) {
                advice if advice.is_empty() => advice,
                advice => format!(".{advice}"),
            }
        );
        self.take()
    }
    fn name(&mut self) -> Result<String> {
        self.identifier().map(str::to_owned)
    }
    fn path(&mut self) -> Result<String> {
        let root = self.identifier()?;
        self.expect(".")?;
        Ok(qualified(root, self.identifier()?))
    }
    fn list(&mut self, paths: bool) -> Result<Vec<String>> {
        let mut result = Vec::new();
        loop {
            let n = if paths { self.path()? } else { self.name()? };
            ensure!(!result.contains(&n), "Duplicate name {n}");
            result.push(n);
            if !self.eat(",") {
                return Ok(result);
            }
        }
    }
    /// The values of an enum, and what people read for them.
    fn variants(&mut self) -> Result<(Vec<String>, BTreeMap<String, String>)> {
        let (mut words, mut names) = (vec![], BTreeMap::new());
        let mut shown = HashMap::new();
        loop {
            let word = self.name()?;
            if words.contains(&word) {
                self.pos -= 1;
                bail!("Duplicate name {word}");
            }
            if self.peek().starts_with('"') {
                let name: String = serde_json::from_str(self.plain()?)?;
                let name = name.trim();
                if name.is_empty() || name.contains('{') {
                    self.pos -= 1;
                    bail!(
                        "Write what people read for {word}. It is always the same, so it has no values in braces."
                    );
                }
                names.insert(word.clone(), name.to_owned());
            }
            let name = names.get(&word).unwrap_or(&word).clone();
            if let Some(other) = shown.insert(name.clone(), word.clone()) {
                self.pos -= 1;
                bail!("People can't tell {other} from {word}. Both are “{name}”.");
            }
            words.push(word);
            let below = self.words[self.pos].0 > self.words[self.pos - 1].0;
            if !self.eat(",") && !(below && identifier_token(self.peek())) || self.peek() == "}" {
                return Ok((words, names));
            }
        }
    }
    fn view(&mut self, p: &Program) -> Result<View> {
        let start = self.pos;
        let name = self.name()?;
        self.expect("from")?;
        let table = self.name()?;
        self.site(self.pos - 1, Operation::Scan, &table);
        let columns = p
            .tables
            .get(&table)
            .with_context(|| format!("Unknown table {table}"))?;
        self.expect("{")?;
        self.expect("title")?;
        let title = self.name()?;
        self.expect("subtitle")?;
        let subtitle = self.name()?;
        self.expect("show")?;
        let show = self.list(false)?;
        for field in [&title, &subtitle].into_iter().chain(&show) {
            ensure!(
                columns.iter().any(|(n, _)| n == field),
                "Unknown {table} field {field}"
            );
        }
        let create = if self.eat("create") {
            let action = self.name()?;
            self.site(self.pos - 1, Operation::Offer, &action);
            Some(action)
        } else {
            None
        };
        self.expect("actions")?;
        let actions_start = self.pos;
        let actions = self.list(false)?;
        for (i, action) in actions.iter().enumerate() {
            self.site(actions_start + i * 2, Operation::Offer, action);
        }
        for item in actions.iter().chain(&create) {
            let def = p
                .actions
                .get(item)
                .with_context(|| format!("Unknown action {item}"))?;
            ensure!(def.channels.contains("web"), "{item} must expose web");
            if actions.contains(item) {
                ensure!(
                    def.params.contains(&("id".into(), Kind::Int)),
                    "{item} needs id: Int for row selection"
                );
            }
        }
        let mut labels = BTreeMap::new();
        let mut defaults = BTreeMap::new();
        let mut flags = BTreeMap::new();
        while matches!(self.peek(), "flag" | "label") {
            if self.eat("flag") {
                let field = self.name()?;
                ensure!(
                    columns.contains(&(field.clone(), Kind::Bool)) && show.contains(&field),
                    "Expected a visible Bool field"
                );
                let usage = "Give two texts, as in `flag paid \"Paid\" \"Open\"`";
                let yes: String = serde_json::from_str(self.plain()?).context(usage)?;
                let no: String = serde_json::from_str(self.plain()?).context(usage)?;
                ensure!(flags.insert(field, [yes, no]).is_none(), "Duplicate flag");
            } else {
                self.expect("label")?;
                let key = self.path()?;
                let (action, arg) = key.split_once('.').unwrap();
                ensure!(
                    actions.iter().chain(&create).any(|n| n == action)
                        && p.actions[action].params.iter().any(|(n, _)| n == arg),
                    "Unknown input {key}"
                );
                let text: String =
                    serde_json::from_str(self.plain()?).context("Put the label in quotes")?;
                if self.eat("default") {
                    ensure!(
                        p.actions[action]
                            .params
                            .contains(&(arg.to_owned(), Kind::Text)),
                        "A view default requires a Text field"
                    );
                    let initial = if self.eat("from") {
                        let from = self.name()?;
                        ensure!(
                            actions.iter().any(|a| a == action)
                                && create.as_deref() != Some(action)
                                && columns.contains(&(from.clone(), Kind::Text)),
                            "Use a Text column from {table} on an existing row"
                        );
                        InputDefault::Column { from }
                    } else {
                        InputDefault::Literal(
                            serde_json::from_str(self.plain()?)
                                .context("Use a quoted default or default from a Text column")?,
                        )
                    };
                    defaults.insert(key.clone(), initial);
                }
                ensure!(labels.insert(key, text).is_none(), "Duplicate input label");
            }
        }
        self.expect("}")?;
        self.declaration(start, "view", &name);
        Ok(View {
            labels,
            defaults,
            flags,
            name,
            table,
            title,
            subtitle,
            show,
            create,
            actions,
        })
    }
}

// Imports are a build-time operation. Store the expanded program so replay never
// reads modules from a different checkout or needs access to the filesystem.
pub fn compile_file(path: &std::path::Path) -> Result<Program> {
    Bundle::read(path)?.compile()
}

/// A program with its imports expanded, and where each line came from.
pub struct Bundle {
    source: String,
    lines: Vec<(String, usize)>,
    /// Set when this is a customer's version of another app.
    pub tenant: Option<Tenant>,
    /// The file that it comes from.
    customer: Option<String>,
    kind: SourceKind,
}

impl Bundle {
    /// Freeze imports and diagnostic paths together. A test fingerprint and
    /// a later compilation must see the same bytes, even during an edit.
    pub fn read(path: &std::path::Path) -> Result<Self> {
        #[cfg(feature = "embed")]
        if path == std::path::Path::new("@embedded") {
            return Ok(Self {
                source: include_str!(concat!(env!("OUT_DIR"), "/embedded.shr")).into(),
                lines: vec![],
                tenant: None,
                customer: None,
                kind: SourceKind::Application,
            });
        }
        let text = std::fs::read_to_string(path)?;
        if let Some(header) = tenant::header(&text) {
            let (_, base) = tenant::names(header).with_context(|| path.display().to_string())?;
            let base = Self::app(&path.with_file_name(format!("{base}.shr")))
                .with_context(|| format!("Cannot load the base app {base}.shr"))?;
            let file = path.display().to_string();
            let bundle = tenant::apply(&text, &file, &base)?;
            if let Some(tenant) = &bundle.tenant {
                tenant.no_copies().with_context(|| file)?;
            }
            return Ok(bundle);
        }
        Self::app(path)
    }

    fn app(path: &std::path::Path) -> Result<Self> {
        let bundle::Files { source, lines } = bundle::read(path)?;
        Ok(Self {
            source,
            lines,
            tenant: None,
            customer: None,
            kind: SourceKind::Application,
        })
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn compile(&self) -> Result<Program> {
        parse(&self.source, self.origin(), self.kind, None)
    }

    /// The same, but an error is about every mistake that can be found.
    pub fn check(&self) -> Result<Program> {
        self.compile()
            .map_err(|first| mistakes::all(&self.source, self.origin(), self.kind, first))
    }

    /// Where each line came from.
    fn origin(&self) -> (&[(String, usize)], Option<&str>) {
        (&self.lines, self.customer.as_deref())
    }
}

#[cfg(feature = "native")]
pub fn read_seed(path: &std::path::Path) -> Result<String> {
    Ok(optional_seed(path)?.unwrap_or_else(|| "{}".into()))
}

/// The rows that drills and examples begin with, when a customer's file has
/// starting rows of its own. They were written for the base app's rows.
#[cfg(feature = "native")]
pub fn read_drill_seed(path: &std::path::Path) -> Result<Option<String>> {
    let own = path.with_extension("seed.json").try_exists()?;
    match tenant::base_path(path) {
        Some(base) if own => Ok(Some(read_seed(&base)?)),
        _ => Ok(None),
    }
}

#[cfg(feature = "native")]
pub fn optional_seed(path: &std::path::Path) -> Result<Option<String>> {
    if path == std::path::Path::new("@embedded") {
        #[cfg(feature = "embed")]
        return Ok(Some(
            include_str!(concat!(env!("OUT_DIR"), "/embedded.seed.json")).into(),
        ));
        #[cfg(not(feature = "embed"))]
        bail!("Build with --features embed to include an application.");
    }
    let seed = path.with_extension("seed.json");
    if seed.try_exists()? {
        Ok(Some(std::fs::read_to_string(seed)?))
    } else if let Some(base) = tenant::base_path(path) {
        optional_seed(&base)
    } else {
        Ok(None)
    }
}
