//! Every mistake in a program at once. The parser stops at the first one. So
//! this reads the program again and passes over the part with that mistake,
//! until nothing is wrong anymore. What only fails because of an earlier
//! mistake isn't one, so when in doubt this says nothing.
use super::{
    layout::{follows, goes_on},
    *,
};

/// Where a part begins: its line and its column.
pub(super) type Place = (usize, usize);

/// How many mistakes to say, and how often to read a program for them.
const MOST: usize = 20;
const READINGS: usize = 100;

/// Parts of a page that hold any others, so those can be read without them.
const HOLDERS: &[&str] = &[
    "stack", "panel", "notice", "header", "nav", "footer", "grid", "split", "section", "details",
    "search",
];

/// More than one mistake, in the order of the file.
#[derive(Debug)]
pub struct Several(pub Vec<anyhow::Error>);

impl std::fmt::Display for Several {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (at, error) in self.0.iter().enumerate() {
            let line = if at == 0 { "" } else { "\n" };
            write!(f, "{line}{error:#}")?;
        }
        Ok(())
    }
}
impl std::error::Error for Several {}

/// A statement, a column, a step of a drill or a declaration that isn't
/// finished yet.
#[derive(Clone)]
pub(super) struct Open {
    at: Place,
    /// Whether something in it was passed over.
    holes: bool,
}

/// What to pass over, and where the parser stopped.
#[derive(Default)]
pub(super) struct Past<'a> {
    pub on: bool,
    pub parts: BTreeSet<Place>,
    /// Lines that nobody can tell what they belong to.
    pub lines: BTreeSet<usize>,
    /// The first line doesn't name the app.
    pub nameless: bool,
    pub stopped: Option<Stopped<'a>>,
    /// Names that only a part with a mistake could explain, each with the line
    /// of the declaration that knows it, or 0 if all of them do.
    names: BTreeSet<(usize, String)>,
    /// The declarations that lost a line which could have checked for none.
    unchecked: BTreeSet<usize>,
}

pub(super) enum Stopped<'a> {
    /// Before there were any statements, at this line.
    Line(usize),
    Part(Vec<Open>, Vec<Token<'a>>),
}

/// Where the part ends that begins here. In a `list` a comma ends it too, and
/// what is too much at the end of a line goes no further than that.
pub(super) fn end(words: &[Token], start: usize, list: bool) -> usize {
    let (first, _, column) = words[start];
    let before = words[start.saturating_sub(1)];
    let rest = before.0 == first && !matches!(before.1, "{" | "}" | ",");
    let mut depth = 0;
    for (at, &(line, word, here)) in words.iter().enumerate().skip(start) {
        match word {
            "<end>" => return at,
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" if depth == 0 => return at,
            ")" | "]" | "}" => depth -= 1,
            "," if list && depth == 0 => return at + 1,
            _ if depth > 0 || word == "else" || goes_on(words[at - usize::from(at > start)].1) => {}
            _ if line > first && here > column && follows(word) => {}
            _ if line > first && (here == column || rest) => return at,
            _ => {}
        }
    }
    words.len() - 1
}

fn names(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|name| identifier_token(name))
}

/// The names that this part gives to the lines after it.
fn bound<'w, 'a>(words: &'w [Token<'a>]) -> &'w [Token<'a>] {
    let word = |at: usize| words.get(at).map_or("", |word| word.1);
    let one = words.len().min(2);
    match word(0) {
        "let" | "var" => &words[1..one],
        // A second name is a mistake, and then nobody knows either of them.
        "for" => &words[1..words.iter().position(|word| word.1 == "in").unwrap_or(one)],
        _ if (word(1), word(2)) == ("<", "-") => &words[..1],
        _ => &[],
    }
}

/// The names that other declarations know this part by.
fn declared<'a>(words: &[Token<'a>]) -> Vec<&'a str> {
    let word = |at: usize| words.get(at).map_or("", |word| word.1);
    if word(1) == ":" {
        let columns = words.windows(2).filter(|pair| pair[1].1 == ":");
        return columns.map(|pair| pair[0].1).collect();
    }
    let known =
        "table struct enum fn component layer effect signal expose pub open spark draft fuse";
    if !known.split(' ').any(|known| known == word(0)) {
        return vec![];
    }
    // `pub(web) spark add(` is `expose web action add (` after the layout.
    let words = match words.iter().position(|word| word.1 == ")") {
        Some(close) if word(0) == "pub" => &words[close..],
        _ => words,
    };
    let ends = |word: &Token| matches!(word.1, "(" | "{" | "=" | ":");
    let end = words.iter().position(ends).unwrap_or(words.len());
    let last = words[..end].last().map(|word| word.1);
    last.filter(|last| identifier_token(last))
        .into_iter()
        .collect()
}

/// The line of the declaration around this one.
fn around(source: &[&str], line: usize) -> usize {
    let begins = |line: &usize| source[line - 1].starts_with(|c: char| c.is_alphabetic());
    (1..=line).rev().find(begins).unwrap_or(1)
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

impl<'a> Past<'a> {
    fn gone<'n>(&mut self, line: usize, names: impl IntoIterator<Item = &'n str>) {
        let names = names.into_iter().map(|name| (line, name.to_owned()));
        self.names.extend(names);
    }

    fn pass(&mut self, source: &[&str], words: &[Token]) {
        self.gone(0, declared(words));
        if let Some((line, ..)) = words.first() {
            let own = bound(words).iter().map(|word| word.1);
            self.gone(around(source, *line), own);
        }
        let first = words.first().filter(|first| {
            matches!(first.1, "if" | "require") || words.iter().any(|word| word.1 == "none")
        });
        if let Some((line, ..)) = first {
            self.unchecked.insert(around(source, *line));
        }
    }

    /// Pass over what the parser stopped at. Says where that is, and whether it
    /// is a mistake of its own. None if there is no going on.
    fn learn(&mut self, source: &[&'a str], error: &str) -> Option<(Place, bool)> {
        match self.stopped.take()? {
            Stopped::Line(line) => self.learn_line(source, line),
            Stopped::Part(open, words) => {
                let part = open.last()?;
                let start = words
                    .iter()
                    .position(|word| (word.0, word.2) == part.at && word.1 != "}")?;
                // In a table the next column can stand on the same line.
                let list = words[start + 1].1 == ":";
                let end = end(&words, start, list);
                let last = words[end.max(start + 1) - 1].0;
                // What is in its blocks are parts of their own.
                let mut inside = vec![];
                let own = words[start..end].iter().filter(|word| {
                    match word.1 {
                        "{" => inside.push(opens(source, **word)),
                        "}" => drop(inside.pop()),
                        _ => {}
                    }
                    !inside.contains(&true)
                });
                let own: &Vec<_> = &own.copied().collect();
                let above = open.len().checked_sub(2).map(|at| &open[at]);
                let after = above.is_some_and(|above| above.holes);
                let declaration = around(source, part.at.0);
                let gone = |line, name: &str| self.names.contains(&(line, name.to_owned()));
                let mut known = own.iter().flat_map(|word| names(word.1));
                let doubt = part.holes
                    || self.lines.range(part.at.0..=last).next().is_some()
                    || known.any(|name| gone(0, name) || gone(declaration, name))
                    || self.unchecked.contains(&declaration) && error.contains("none")
                    || after && own.iter().any(|word| word.1 == "preview");
                self.pass(source, own);
                self.parts.insert(part.at).then_some((part.at, !doubt))
            }
        }
    }

    /// The layout can't follow this line. What it belongs to is the line above
    /// it, if that is where the mistake is.
    fn learn_line(&mut self, source: &[&'a str], line: usize) -> Option<(Place, bool)> {
        let filled = |line: &usize| {
            let text = source[line - 1].trim_start();
            !text.is_empty() && !text.starts_with("//")
        };
        let above = |line: usize| {
            let mut lines = (1..line).rev();
            lines.find(|line| filled(line) && !self.lines.contains(line))
        };
        let Some(before) = above(line) else {
            let first = !std::mem::replace(&mut self.nameless, true);
            return first.then_some(((line, 1), true));
        };
        let (here, there) = (source[line - 1], source[before - 1]);
        let deeper = indent(here) > indent(there);
        // The colon can be in a remark.
        let mut words = vec![];
        let _ = lex(&mut words, before, there, 0);
        let unfinished = words.last().is_some_and(|word| word.1 == ":");
        let first = match deeper != unfinished && above(before).is_some() {
            true => before,
            false => line,
        };
        let text = source[first - 1];
        // What is gone above a declaration doesn't explain a mistake in it.
        let declares = first == line && text.starts_with(|c: char| c.is_ascii_alphabetic());
        let gone = self.lines.range(before..line).next().is_some();
        let doubt = gone && !declares;
        let mut words = vec![];
        let _ = lex(&mut words, first, text, 0);
        self.pass(source, &words);
        if source[around(source, first) - 1].starts_with("enum") {
            self.gone(0, names(text));
        } else if words.get(1).is_some_and(|word| word.1 == ":") {
            // More columns can come after what the lexer stopped at.
            let columns = text.split(':').filter_map(|part| names(part).last());
            self.gone(0, columns);
        }
        // An `else` goes with its `if`.
        let more = |line: &usize| {
            let next = source[line - 1];
            !filled(line)
                || indent(next) > indent(text)
                || indent(next) == indent(text) && next.trim_start().starts_with("else")
        };
        let rest = (first + 1..=source.len()).take_while(more);
        let known = self.lines.len();
        self.lines.extend(std::iter::once(first).chain(rest));
        (self.lines.len() > known).then_some(((first, 1), !doubt))
    }
}

/// Whether a block begins here. The layout puts a brace in the place of a `:`.
fn opens(source: &[&str], (line, word, column): Token) -> bool {
    let code = source.get(line - 1).and_then(|code| code.get(column - 1..));
    word == "{" && code.is_some_and(|code| code.starts_with(':'))
}

impl Parser<'_> {
    /// Begin a part that stands on its own, below the first `depth` that are
    /// open. Says whether it has a mistake that was found before.
    pub(super) fn begins(&mut self, depth: usize) -> bool {
        let (line, _, column) = self.words[self.pos];
        let at = (line, column);
        self.open.truncate(depth);
        let passed = self.passed.contains(&at);
        if passed {
            self.open.iter_mut().for_each(|part| part.holes = true);
        } else {
            self.open.push(Open { at, holes: false });
        }
        passed
    }

    /// What stands in for a statement with a mistake. Another one can be in
    /// the lines below it.
    pub(super) fn instead(&mut self, cx: &expressions::ContextTypes) -> Result<Step> {
        let start = self.pos;
        let end = end(&self.words, start, false);
        let first = self.words[start].1;
        let anywhere = matches!(self.within, Within::Page | Within::Component(_));
        let holds = matches!(first, "if" | "for")
            || cx.contract.rendering && anywhere && HOLDERS.contains(&first);
        let block = |at: &usize| opens(self.lines, self.words[*at]);
        if let Some(block) = (start..end).find(block).filter(|_| holds) {
            self.pos = block;
            let scope = || Cow::Borrowed(cx.scope.as_ref());
            let yes = match first {
                "for" => self.round(cx.program, cx.contract, scope())?,
                _ => self.block(cx.program, cx.contract, scope())?,
            };
            let other = first == "if" && self.peek() == "else" && !self.next_is("if");
            let no = match other && self.eat("else") {
                true => self.block(cx.program, cx.contract, scope())?,
                false => vec![],
            };
            self.pos = end;
            return Ok(Step::If(Expr::Value(Value::Null), yes, no));
        }
        self.pos = end;
        let words = &self.words[start..end];
        let has = |known: &[&str]| words.iter().any(|word| known.contains(&word.1));
        self.writes |= has(&["insert", "update", "delete", "say"]);
        Ok(match has(&["return", "fail", "break", "continue"]) {
            true => Step::Fail(String::new()),
            false => Step::Do(Expr::Value(Value::Null)),
        })
    }
}

/// All mistakes in a program that has at least this one.
pub(super) fn all(
    source: &str,
    origin: (&[(String, usize)], Option<&str>),
    kind: SourceKind,
    first: anyhow::Error,
) -> anyhow::Error {
    let lines: Vec<_> = source.lines().collect();
    let mut past = Past {
        on: true,
        ..Past::default()
    };
    // Each with the lines that say exactly the same.
    let mut found: BTreeMap<Place, (Location, String, Vec<usize>)> = BTreeMap::new();
    for _ in 0..READINGS {
        let Err(error) = parse_past(source, origin, kind, None, &mut past) else {
            break;
        };
        let Some(place) = error.downcast_ref::<Location>().cloned() else {
            break;
        };
        let text = format!("{error:#}");
        let text = text.strip_prefix(&format!("{place}: ")).unwrap_or(&text);
        let Some((at, new)) = past.learn(&lines, text) else {
            break;
        };
        if !new {
            continue;
        }
        let mut others = found.values_mut();
        let same = others.find(|(other, said, _)| said == text && other.file == place.file);
        if let Some((_, _, lines)) = same {
            lines.push(place.line);
        } else if found.len() < MOST {
            found.insert(at, (place, text.to_owned(), vec![]));
        } else {
            break;
        }
    }
    let error = |(place, text, mut lines): (Location, String, Vec<usize>)| {
        lines.retain(|line| *line != place.line);
        lines.sort();
        lines.dedup();
        let lines: Vec<_> = lines.iter().map(usize::to_string).collect();
        let more = match lines.as_slice() {
            [] => String::new(),
            [one] => format!(" The same goes for line {one}."),
            [most @ .., last] => {
                format!(" The same goes for lines {} and {last}.", most.join(", "))
            }
        };
        let end = if more.is_empty() || text.ends_with(['.', '?', '!']) {
            ""
        } else {
            "."
        };
        anyhow::anyhow!("{text}{end}{more}").context(place)
    };
    let mut errors: Vec<_> = found.into_values().map(error).collect();
    match errors.len() {
        0 => first,
        1 => errors.remove(0),
        _ => Several(errors).into(),
    }
}
