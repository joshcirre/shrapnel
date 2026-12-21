pub mod browser;
mod bundle;
use bundle::identifier_token;
mod declarations;
mod expressions;
pub mod index;
use index::{Index, Operation};
mod layout;
mod scenarios;
mod screens;
pub use scenarios::ScenarioStep;
mod statements;
mod tenant;
pub use screens::{Component, Display, Example, Screen, Tone};
#[cfg(feature = "native")]
pub(crate) use tenant::drill_body;
pub use tenant::{Tenant, starter};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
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
        let path: String = serde_json::from_str(self.take()?).context("Use a quoted site path")?;
        site_path(&path)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Text,
    Int,
    Revision,
    Bool,
    Named(String),
    Vector(Box<Kind>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Definition {
    Struct(Fields),
    Enum(Names),
}

#[derive(Debug, Serialize)]
pub struct Function {
    pub params: Fields,
    pub output: Kind,
    pub needs: Names,
    pub fails: Names,
    pub body: Vec<Step>,
}

#[derive(Default)]
struct Contract {
    needs: Names,
    fails: Names,
    returns: Option<Kind>,
    workflow: bool,
    rendering: bool,
}

pub type Fields = Vec<(String, Kind)>;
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
    pub workspace: String,
    pub tables: BTreeMap<String, Fields>,
    pub effects: BTreeMap<String, Fields>,
    pub actions: BTreeMap<String, Action>,
    pub view: Option<View>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub types: BTreeMap<String, Definition>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub functions: BTreeMap<String, Function>,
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
    pub channels: Names,
    pub params: Fields,
    pub needs: Names,
    pub body: Vec<Step>,
}

#[derive(Debug, Serialize)]
pub enum Step {
    Bind(String, Expr),
    Fail(String),
    If(Expr, Vec<Step>, Vec<Step>),
    For(String, Expr, Vec<Step>),
    ForRows(String, String, Vec<Step>),
    Return(Expr),
    Await(String, String, Assignments),
    Get(String, String, Expr),
    Require(Expr, Expr),
    Update(String, Expr, Assignments),
    Insert(String, Assignments),
    Emit(String, Assignments),
    Render(Box<Display>),
}

pub type Assignments = Vec<(String, Expr)>;

#[derive(Debug, Serialize)]
pub enum Expr {
    Value(Value),
    Ref(String),
    Template(Vec<Expr>),
    Compare(Box<Expr>, bool, Box<Expr>),
    Not(Box<Expr>),
    Logic(Box<Expr>, bool, Box<Expr>),
    Binary(Box<Expr>, String, Box<Expr>),
    Invoke(String, Assignments),
    Record(Assignments),
    List(Vec<Expr>),
    Len(Box<Expr>),
    Grouped(Box<Expr>),
    Join(Box<Expr>, Box<Expr>),
    ReplaceOnce(Box<Expr>, Box<Expr>, Box<Expr>),
    Count(String, Option<(String, Box<Expr>)>),
    Sum(String, String),
}

type Token<'a> = (usize, &'a str, usize);

struct Parser<'a> {
    words: Vec<Token<'a>>,
    index: Option<&'a mut Index>,
    pos: usize,
    module: String,
    source_kind: SourceKind,
    nesting: usize,
}

// Applying candidate limits to the installed program would also change
// which historical checkpoints can be opened by an upgraded runtime.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SourceKind {
    Application,
    Candidate,
}

const MAX_NESTING: usize = 48;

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

fn compile_mapped(
    source: &str,
    lines: &[(String, usize)],
    source_kind: SourceKind,
) -> Result<Program> {
    parse(source, lines, source_kind, None)
}

fn parse(
    source: &str,
    lines: &[(String, usize)],
    source_kind: SourceKind,
    index: Option<&mut Index>,
) -> Result<Program> {
    let source_lines: Vec<_> = source.lines().collect();
    let locate = |line: usize, byte: usize| {
        let code = source_lines.get(line - 1).copied().unwrap_or_default();
        let column = code[..byte - 1].chars().count() + 1;
        match lines.get(line - 1) {
            Some((file, original)) => Location {
                file: Some(file.clone()),
                line: *original,
                column,
            },
            None => Location {
                file: None,
                line,
                column,
            },
        }
    };
    let mut words = Vec::with_capacity(source.len() / 6);
    for (line, s) in source_lines.iter().enumerate() {
        let mut rest = skip_space(s);
        while !rest.is_empty() && !rest.starts_with("//") {
            let column = s.len() - rest.len() + 1;
            // All delimiters are ASCII, so a quote or backslash can never
            // be part of a multibyte scalar. JSON validates escapes later.
            let end = match rest.as_bytes() {
                [b'"', text @ ..] => {
                    let mut escaped = false;
                    let end = text
                        .iter()
                        .position(|&c| {
                            let closes = !escaped && c == b'"';
                            escaped = !escaped && c == b'\\';
                            closes
                        })
                        .context("Unterminated string")
                        .with_context(|| locate(line + 1, column))?;
                    end + 2
                }
                [b'=' | b'!' | b'>' | b'<', b'=', ..] | [b'-', b'>', ..] => 2,
                [first, tail @ ..] if first.is_ascii_alphanumeric() || *first == b'_' => {
                    1 + tail
                        .iter()
                        .take_while(|c| c.is_ascii_alphanumeric() || **c == b'_')
                        .count()
                }
                [first, ..] if first.is_ascii() => 1,
                _ => rest.chars().next().unwrap().len_utf8(),
            };
            words.push((line + 1, &rest[..end], column));
            rest = skip_space(&rest[end..]);
        }
    }
    let end = (
        source_lines.len().max(1),
        "<end>",
        source_lines.last().copied().unwrap_or_default().len() + 1,
    );
    let uses_layout = words.first().is_some_and(|word| word.1 == "app");
    if uses_layout {
        words = layout::expand(&words, end, &source_lines, &locate)?;
    }
    words.push(end);
    let mut parser = Parser {
        words,
        index,
        pos: 0,
        module: String::new(),
        source_kind,
        nesting: 0,
    };
    let mut program = parser
        .program()
        .with_context(|| format!("Near `{}`", parser.peek()))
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
    Ok(program)
}

impl<'source> Parser<'source> {
    fn nested<T>(&mut self, parse: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.source_kind == SourceKind::Application {
            return parse(self);
        }
        ensure!(
            self.nesting < MAX_NESTING,
            "Syntax nesting exceeds {MAX_NESTING} levels. Split this into smaller expressions or functions."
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
        ensure!(identifier_token(self.peek()), "Expected an identifier");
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
                let yes: String = serde_json::from_str(self.take()?)?;
                let no: String = serde_json::from_str(self.take()?)?;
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
                let text: String = serde_json::from_str(self.take()?)?;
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
                            serde_json::from_str(self.take()?)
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
            kind: SourceKind::Application,
        })
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn compile(&self) -> Result<Program> {
        compile_mapped(&self.source, &self.lines, self.kind)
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
