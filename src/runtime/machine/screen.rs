use super::{
    limits::{CHOICE, FIELD, LARGEST, PART},
    *,
};
use crate::address::{Part, address};
use crate::language::{Display, Example, Input, Order, Source, Tone, Toned};
use std::sync::Arc;

/// How much of a digest tells the choices of a page apart. An agent reads it
/// for each of them.
#[cfg(feature = "sessions")]
const SHORT: usize = 12;

/// The portable journal only stores these invocations. A recorded decision
/// must match an actual button or form at that exact checkpoint.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    pub action: String,
    #[serde(default, skip_serializing_if = "Row::is_empty")]
    pub args: Row,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Field {
    pub name: String,
    pub label: String,
    #[serde(serialize_with = "field_kind")]
    pub kind: Kind,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// What people read for some of the options.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub names: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    /// What it suggests is the day or the time, and that never stands still.
    #[serde(skip)]
    pub(crate) moves: bool,
    /// It can stay empty. That is `null`, or `""` where the type is Text.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
    /// People type 12.50 for a value of 1250.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lines: Option<u32>,
    /// The rows to pick from. The value is the ID of one of them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub choices: Option<Arc<Vec<Listed>>>,
    /// The endings of the files to choose from. The value is the text in one.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub file: Vec<String>,
    /// Texts from before, to pick from. Any other text is as good.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggest: Option<Arc<Vec<String>>>,
}

/// How many of those a field has at most, and how many letters one has. The
/// newest say most.
const TEXTS: usize = 500;
const LETTERS: usize = 100;

impl Field {
    /// What an entry stands for. A blank can arrive as `null` or as `""`, and
    /// a client can't see which of the two the type has.
    pub(crate) fn entered(&self, value: &Value) -> Value {
        match (&self.kind, value) {
            (Kind::Text, Value::Null) if self.optional => json!(""),
            (Kind::Optional(kind), Value::String(text))
                if **kind == Kind::Text && text.is_empty() =>
            {
                Value::Null
            }
            _ => value.clone(),
        }
    }

    /// The same value the way people read it, where that is something else.
    #[cfg(feature = "sessions")]
    pub(crate) fn reads(&self, value: &Value) -> Option<String> {
        if let Some(word) = value.as_str() {
            if !self.file.is_empty() {
                return length(word);
            }
            return self.names.get(word).cloned();
        }
        let number = value.as_i64()?;
        if let Some(digits) = self.decimals {
            return Some(crate::runtime::decimal(number, digits));
        }
        let row = self.choices.iter().flat_map(|list| list.iter());
        let mut row = row.filter(|row| row.value == number);
        row.next().map(|row| row.label.clone())
    }

    /// The same as one short line. None if it stayed empty.
    #[cfg(feature = "sessions")]
    pub(crate) fn says(&self, value: &Value) -> Option<String> {
        let text = match (self.reads(value), value) {
            (Some(text), _) => text,
            (_, Value::Null) => return None,
            (_, Value::Bool(yes)) => if *yes { "Yes" } else { "No" }.into(),
            (_, Value::String(text)) => match self.kind.inner() {
                Kind::DateTime => text.get(..16).unwrap_or(text).replace('T', " "),
                Kind::Named(_) => apart(text),
                _ => text.clone(),
            },
            _ => value.to_string(),
        };
        in_short(&text)
    }
}

/// What to say of a text from a file, which is too long to show.
#[cfg(feature = "sessions")]
pub(crate) fn length(text: &str) -> Option<String> {
    match text.lines().count() {
        0 => None,
        1 => Some("1 line".into()),
        count => Some(format!("{count} lines")),
    }
}

/// How much of one value a history shows.
#[cfg(feature = "sessions")]
const LONG: usize = 60;

/// A text as one short line, if it says anything. A number is there as a whole
/// or not at all.
#[cfg(feature = "sessions")]
pub(crate) fn in_short(text: &str) -> Option<String> {
    let mut line = String::new();
    for word in text.split_whitespace() {
        if line.chars().count() > LONG {
            break;
        }
        line.extend((!line.is_empty()).then_some(' '));
        line.push_str(word);
    }
    if let Some((end, _)) = line.char_indices().nth(LONG) {
        line.truncate(before_half(&line, end).unwrap_or(end));
        line.push('…');
    }
    (!line.is_empty()).then_some(line)
}

/// Where to cut instead, if this is in a number. Not every language has spaces,
/// so a letter ends a number too.
#[cfg(feature = "sessions")]
fn before_half(line: &str, end: usize) -> Option<usize> {
    let start = line[..end].trim_end_matches(in_number).len();
    let number = line[start..].split(|c| !in_number(c)).next()?;
    let half = start + number.len() > end && number.contains(|c: char| c.is_ascii_digit());
    let before = line[..start].trim_end_matches(|c: char| !c.is_alphanumeric());
    (half && !before.is_empty()).then_some(before.len())
}

#[cfg(feature = "sessions")]
fn in_number(letter: char) -> bool {
    letter != ' ' && !letter.is_alphabetic()
}

/// The letters of a reason that people get, and how many of those are its end.
#[cfg(feature = "sessions")]
const REASON: (usize, usize) = (300, 100);

/// Why something was turned away, for a page and to keep. It can quote a whole
/// file, and what is wrong with that often comes after it. So both ends stay.
/// Checking a session makes this again and compares, so it can't be cut in
/// another place later.
#[cfg(feature = "sessions")]
pub(crate) fn both_ends(reason: &str) -> String {
    let (most, last) = REASON;
    let count = reason.chars().count();
    if count <= most {
        return reason.into();
    }
    let letter = |nth| reason.char_indices().nth(nth).map_or(0, |(at, _)| at);
    let start = letter(most - last - 1);
    let start = &reason[..before_half(reason, start).unwrap_or(start)];
    let end = &reason[letter(count - last)..];
    let whole = end.trim_start_matches(in_number);
    format!("{start}…{}", if whole.is_empty() { end } else { whole })
}

/// `DvdBox` is `Dvd Box` where somebody picks it.
#[cfg(feature = "sessions")]
fn apart(word: &str) -> String {
    let mut text = String::new();
    for letter in word.chars() {
        let after = text.chars().last();
        if letter.is_ascii_uppercase() && after.is_some_and(|last| last.is_ascii_lowercase()) {
            text.push(' ');
        }
        text.push(if letter == '_' { ' ' } else { letter });
    }
    text
}

/// A row that somebody can pick, in the words that name it.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Listed {
    pub value: i64,
    pub label: String,
}

// Keep the full declared type for validation. Clients only need a control
// type and the legal wire values, even for enums defined in a module.
fn field_kind<S: serde::Serializer>(kind: &Kind, out: S) -> std::result::Result<S::Ok, S::Error> {
    match kind.inner() {
        Kind::Named(_) => out.serialize_str("Enum"),
        kind => kind.serialize(out),
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Choice {
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub decision: Decision,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<Field>,
    /// What to ask before doing it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirm: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tone: Option<Tone>,
    /// The button that matters most on the page.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub primary: bool,
    /// The arguments that ask for the time. They differ each second.
    #[serde(skip)]
    pub(crate) timed: Names,
    /// The arguments that are a day or an hour.
    #[serde(skip)]
    pub(crate) dated: Names,
    /// Whether its tone comes and goes.
    #[serde(skip)]
    pub(crate) shifts: bool,
}

impl Choice {
    /// What a page calls this choice. It is the same wherever the choice stands
    /// and whatever a form suggests. "Clock in" is also the same button a
    /// moment later, although it passes on another time.
    #[cfg(feature = "sessions")]
    pub(crate) fn offer(&self) -> Result<String> {
        if self.timed.is_empty() {
            return crate::digest(&self.decision);
        }
        let mut lasting = self.decision.clone();
        for name in &self.timed {
            lasting.args.insert(name.clone(), Value::Null);
        }
        // Without the time, only its words tell "Now" from "In an hour".
        crate::digest(&(&self.label, lasting))
    }

    /// This choice by its `offer`, its words and what its form begins with, in
    /// short. Whoever is new in a list to pick from doesn't change the form.
    #[cfg(feature = "sessions")]
    fn mark(&self, offer: &str) -> Result<String> {
        let words = crate::digest(&(&self.label, &self.detail, &self.confirm))?;
        let mut mark = format!("{}.{}", &offer[..SHORT], &words[..SHORT]);
        if !self.fields.is_empty() {
            // A list to pick from can be long.
            let fields = self.fields.iter().map(|field| Field {
                name: field.name.clone(),
                label: field.label.clone(),
                kind: field.kind.clone(),
                default: field.default.clone().filter(|_| !field.moves),
                file: field.file.clone(),
                options: vec![],
                names: BTreeMap::new(),
                choices: None,
                suggest: None,
                ..*field
            });
            let form = crate::digest(&fields.collect::<Vec<_>>())?;
            mark.push('.');
            mark.push_str(&form[..SHORT]);
        }
        Ok(mark)
    }

    /// What somebody looked at, and the day it was.
    #[cfg(feature = "sessions")]
    pub(crate) fn seen(&self, offer: &str, day: &str) -> Result<String> {
        Ok(format!("{day}.{}", self.mark(offer)?))
    }

    /// Whether this is all of what they looked at, on whatever day.
    #[cfg(feature = "sessions")]
    pub(crate) fn stays(&self, seen: &str) -> Result<bool> {
        let Some((_, mark)) = seen.split_once('.') else {
            return Ok(false);
        };
        let offer = self.offer()?;
        Ok(mark.starts_with(&offer[..SHORT]) && mark == self.mark(&offer)?)
    }

    /// Whether pressing it still means what it said when they looked. A button
    /// can count the minutes, but on another day its words have to be the same.
    /// Clients from before that send only the name of the choice, and the
    /// first ones had the time in it.
    #[cfg(feature = "sessions")]
    pub(crate) fn holds(&self, seen: &str, day: &str) -> Result<bool> {
        let name = self.offer()?;
        // Earlier versions wrote all of it down.
        let starts = |part: &str, whole: &str| part.len() >= SHORT && whole.starts_with(part);
        let Some((then, rest)) = seen.split_once('.') else {
            return Ok(seen == name || seen == crate::digest(&self.decision)?);
        };
        let mut parts = rest.split('.');
        let (choice, said) = (parts.next(), parts.next());
        if !choice.is_some_and(|part| starts(part, &name)) {
            return Ok(false);
        }
        let words = crate::digest(&(&self.label, &self.detail, &self.confirm))?;
        Ok(then == day || said.is_some_and(|part| starts(part, &words)))
    }

    /// What this choice is about, whatever the day. "Write about today" is the
    /// same one tomorrow. A form for another row is not.
    #[cfg(feature = "sessions")]
    pub(crate) fn about(&self) -> Result<String> {
        let mut lasting = self.decision.clone();
        for name in self.dated.iter().chain(&self.timed) {
            lasting.args.insert(name.clone(), Value::Null);
        }
        crate::digest(&lasting)
    }

    /// What a draft was made on. Another client to pick from doesn't change
    /// the form, and neither does the order that options are shown in, what
    /// they are called or how a button looks.
    #[cfg(feature = "sessions")]
    pub(crate) fn seal(&self) -> Result<String> {
        let mut plain = self.clone();
        for field in &mut plain.fields {
            field.options.sort();
            field.names.clear();
            field.choices = None;
            field.suggest = None;
        }
        plain.primary = false;
        if self.shifts {
            plain.tone = None;
        }
        crate::digest(&plain)
    }

    pub(crate) fn matches(&self, decision: &Decision) -> bool {
        self.decision.action == decision.action
            && self
                .decision
                .args
                .iter()
                .all(|(key, value)| decision.args.get(key) == Some(value))
            && decision.args.keys().all(|key| {
                self.decision.args.contains_key(key) || self.fields.iter().any(|f| &f.name == key)
            })
    }

    /// Whether it makes no difference which of the two somebody takes: two
    /// buttons that do the same, or a form a second time. Each of them keeps its
    /// own words. Two forms need one name, since "Settle Ana" next to "Settle
    /// Ben" means that one of them has the wrong row.
    pub(crate) fn stands_for(&self, other: &Self) -> bool {
        let known = self.fields.is_empty() || self.label == other.label;
        known && self.decision == other.decision && self.fields == other.fields
    }

    // Nobody could tell which form an entry came from. Two forms for the same
    // action must disagree on a fixed argument.
    fn overlaps(&self, other: &Self) -> bool {
        self.decision.action == other.decision.action
            && self
                .decision
                .args
                .iter()
                .all(|(key, value)| other.decision.args.get(key).is_none_or(|v| v == value))
    }

    /// Two that send the same, in the words on them. Those can hold what
    /// somebody typed, so the part that may leave the computer has none.
    fn same_as(&self, other: &Self) -> Halt {
        let action = &self.decision.action;
        let plain =
            format!("Two choices offer the same decision for {action}. Bind different arguments.");
        let named = |choice: &Self| match &choice.detail {
            Some(detail) => format!("“{} · {detail}”", choice.label),
            None => format!("“{}”", choice.label),
        };
        let (one, two) = (named(other), named(self));
        let both = if one == two {
            format!("{one} is there twice")
        } else {
            format!("{one} and {two}")
        };
        let message = format!(
            "Two choices offer the same decision for {action}: {both}. People can send anything in a field, so give each a fixed value that differs, as in `bind kind = Kind.Book`, let one call an action of its own, or leave it out."
        );
        Halt::quoting(plain, message)
    }
}

#[derive(Default, Debug, Serialize, PartialEq)]
pub struct Projection {
    pub elements: Vec<Value>,
    pub choices: Vec<Choice>,
    pub metrics: BTreeMap<String, i64>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub facts: BTreeMap<String, Vec<Value>>,
    #[serde(skip)]
    pub(crate) revisions: BTreeMap<String, i64>,
    /// Metrics that people read as 12.50.
    #[serde(skip)]
    pub(crate) decimals: BTreeMap<String, u32>,
    /// And what they count, such as EUR.
    #[serde(skip)]
    pub(crate) units: BTreeMap<String, String>,
    /// Whether it looks different tomorrow, or a minute from now.
    #[serde(skip)]
    pub(crate) daily: bool,
    #[serde(skip)]
    pub(crate) ticking: bool,
    /// Whether it can look different for somebody else on the same channel.
    #[serde(skip)]
    pub(crate) personal: bool,
    /// What a loop drew each choice for, such as a row, and empty for one that
    /// stands on its own. Nobody presses the button of another row by going on
    /// in the same place.
    #[serde(skip)]
    pub rows: Vec<String>,
    /// What each `save` offers, in the order of the page.
    #[serde(skip)]
    pub files: Vec<File>,
    /// What whoever this is for has to hear about, each once.
    #[serde(skip)]
    pub notices: Vec<String>,
    /// Which of the [`CHANNELS`] have a page that goes another way somewhere.
    /// Everybody else has this very one.
    #[serde(skip)]
    pub(crate) apart: [bool; CHANNELS.len()],
}

/// How many things one page can tell somebody at a time.
const NOTICES: usize = 20;

/// Those that a page can be for.
const CHANNELS: [&str; 3] = ["web", "agent", "observer"];

impl Projection {
    /// Whether this is the page for somebody on another channel too.
    #[cfg(feature = "sessions")]
    pub(crate) fn is_for(&self, channel: &str) -> bool {
        let all = CHANNELS.iter().zip(self.apart);
        all.into_iter()
            .any(|(reader, apart)| *reader == channel && !apart)
    }

    /// Leave only what says whose page this is, and for how long.
    #[cfg(feature = "sessions")]
    pub(crate) fn forget(&mut self) {
        *self = Self {
            daily: self.daily,
            ticking: self.ticking,
            personal: self.personal,
            apart: self.apart,
            ..Self::default()
        };
    }

    fn validate_choices(&self) -> Result<()> {
        // In small screens the direct check avoids allocating an index.
        // In a long list the common case is many buttons (or identical
        // forms) with different record IDs. Hash borrowed decisions once.
        fn unique(choice: &Choice, other: Option<&Choice>) -> Result<()> {
            match other.filter(|other| !other.stands_for(choice)) {
                Some(other) => Err(choice.same_as(other).into()),
                None => Ok(()),
            }
        }
        let choices = &self.choices;
        if choices.len() <= 12 {
            for (index, choice) in choices.iter().enumerate() {
                let mut earlier = choices[..index].iter();
                let other =
                    earlier.find(|other| other.overlaps(choice) && !other.stands_for(choice));
                unique(choice, other)?;
            }
            return Ok(());
        }
        let mut exact = std::collections::HashMap::with_capacity(choices.len());
        let forms = choices.iter().any(|c| !c.fields.is_empty());
        let mut by_action: BTreeMap<&str, Vec<Vec<&Choice>>> = BTreeMap::new();
        for choice in choices {
            if let Some(other) = exact.insert(&choice.decision, choice) {
                unique(choice, Some(other))?;
                continue;
            }
            if !forms {
                continue;
            }
            // A field is a wildcard. Only groups with different sets of
            // fixed fields can overlap without being exact duplicates.
            let groups = by_action.entry(&choice.decision.action).or_default();
            let mut matching = None;
            for (i, group) in groups.iter().enumerate() {
                if group[0]
                    .decision
                    .args
                    .keys()
                    .eq(choice.decision.args.keys())
                {
                    matching = Some(i);
                } else {
                    let mut group = group.iter().copied();
                    unique(choice, group.find(|other| other.overlaps(choice)))?;
                }
            }
            match matching {
                Some(i) => groups[i].push(choice),
                None => groups.push(vec![choice]),
            }
        }
        Ok(())
    }
}

/// The words for a value in a list of rows.
fn shown(app: &Program, value: &Value, kind: &Kind) -> Option<String> {
    if let Kind::Named(kind) = kind.inner()
        && let Some(name) = app.called(kind, value)
    {
        return Some(name.to_owned());
    }
    Some(match value {
        Value::Null => return None,
        // As `readable` has it in a text.
        Value::String(text) if *kind.inner() == Kind::DateTime => {
            text.get(..16).unwrap_or(text).replace('T', " ")
        }
        Value::String(text) => text.trim().to_owned(),
        Value::Bool(yes) => if *yes { "yes" } else { "no" }.into(),
        value => value.to_string(),
    })
}

/// What to draw of a page, besides the choices on it.
#[derive(Default)]
pub(crate) struct Drawing<'a> {
    /// The parts to look at.
    pub paint: bool,
    pub offline: bool,
    pub files: Files,
    pub trace: Option<&'a Trace>,
}

impl<'a> Machine<'a> {
    /// The choices since `start` are for this round of a loop.
    pub(super) fn belong(&mut self, start: usize, round: impl Serialize) -> Result<()> {
        let Projection { choices, rows, .. } = &mut self.projection;
        if !self.paint || start == choices.len() {
            return Ok(());
        }
        rows.resize(choices.len(), String::new());
        for row in &mut rows[start..] {
            *row = crate::digest(&(&round, &*row))?;
            row.truncate(12);
        }
        Ok(())
    }

    /// Words on the page.
    fn text(&mut self, expr: &Expr, vars: &Locals<'_, '_>) -> Result<String> {
        match self.eval(expr, vars)?.into_owned() {
            Value::String(s) => {
                self.keep(|| s.len() as u64)?;
                Ok(s)
            }
            _ => bail!("Expected text"),
        }
    }

    fn texts(&mut self, list: &[Expr], vars: &Locals<'_, '_>) -> Result<Vec<String>> {
        list.iter().map(|text| self.text(text, vars)).collect()
    }

    fn address(&mut self, to: &Expr, vars: &Locals<'_, '_>) -> Result<Option<String>> {
        let Expr::Template(pieces) = to else {
            return Ok(address(&[Part::Value(self.text(to, vars)?)]));
        };
        let mut parts = Vec::with_capacity(pieces.len());
        for piece in pieces {
            let value = self.eval(piece, vars)?.into_owned();
            self.keep(|| weight(&value))?;
            parts.push(match (piece, value) {
                (Expr::Value(Value::String(text)), _) if text.is_empty() => continue,
                (Expr::Value(Value::String(text)), _) => Part::Fixed(text.clone()),
                (_, Value::String(text)) => Part::Value(text),
                (_, value) => Part::Value(value.to_string()),
            });
        }
        Ok(address(&parts))
    }

    fn toned(&mut self, toned: &Toned, vars: &Locals<'_, '_>) -> Result<Tone> {
        Ok(match toned {
            Toned::Always(tone) => *tone,
            Toned::When(tone, condition) if *self.eval(condition, vars)? == true => *tone,
            Toned::When(..) => Tone::Normal,
        })
    }

    fn number(&mut self, expr: &Expr, vars: &Locals<'_, '_>) -> Result<i64> {
        self.eval(expr, vars)?
            .as_i64()
            .context("Expected an integer")
    }

    /// What the conditions of a list compare with.
    fn wanted(&mut self, source: &'a Source, vars: &Locals<'_, '_>) -> Result<Vec<Value>> {
        let filters = source.filters.iter();
        filters
            .map(|filter| self.eval(&filter.value, vars).map(Cow::into_owned))
            .collect()
    }

    /// The ones among these rows that are in a list, from the oldest to the newest.
    fn fitting<'r>(
        &mut self,
        source: &Source,
        wanted: &[Value],
        rows: &'r Found<'_>,
    ) -> Result<Vec<&'r Record>> {
        let trace = self.trace;
        let mut found = vec![];
        for row in rows.iter() {
            let fits = source.filters.iter().zip(wanted).map(|(filter, value)| {
                let cell = &row.fields[&filter.column];
                if let Some(trace) = trace {
                    trace.compared(cell, value);
                }
                filter.fits(cell, value)
            });
            if fits
                .collect::<Result<Vec<_>>>()?
                .into_iter()
                .all(|fits| fits)
            {
                found.push(row);
            }
        }
        self.spend(found.len())?;
        Ok(found)
    }

    /// The rows of a `from`. A page can have the same list in every row of a
    /// table, so it is made once.
    fn listed(&mut self, source: &'a Source, vars: &Locals<'_, '_>) -> Result<Arc<Vec<Listed>>> {
        let wanted = self.wanted(source, vars)?;
        if let Some(list) = made(&self.lists, source, &wanted) {
            return Ok(list);
        }
        let rows = self.filtered(&source.table, &source.filters, &wanted)?;
        let mut found = self.fitting(source, &wanted, &rows)?;
        let order: Vec<_> = source
            .show
            .iter()
            .map(|column| {
                let among = self.app.variants(&source.table, column).to_vec();
                Order::new(column.clone(), false, among)
            })
            .collect();
        self.handle(|| builtins::keys(&found, &order))?;
        builtins::sort(&mut found, &order, vec![]);
        let list = found.into_iter().map(|row| listed(self.app, source, row));
        let list = Arc::new(list.collect::<Result<Vec<_>>>()?);
        self.keep(|| words(&list) + wanted.iter().map(weight).sum::<u64>())?;
        self.lists.push((source, wanted, list.clone()));
        Ok(list)
    }

    /// The short texts of a `suggest`, each once however it was written.
    fn suggested(&mut self, source: &'a Source, vars: &Locals<'_, '_>) -> Result<Arc<Vec<String>>> {
        let wanted = self.wanted(source, vars)?;
        if let Some(list) = made(&self.texts, source, &wanted) {
            return Ok(list);
        }
        let column = &source.show[0];
        // A longer one or a second line fits in no list.
        let fits = |text: &&str| {
            let short = text.chars().take(LETTERS + 1).count() <= LETTERS;
            short && !text.is_empty() && !text.contains(['\n', '\r'])
        };
        let mut known = std::collections::HashSet::new();
        let rows = self.filtered(&source.table, &source.filters, &wanted)?;
        let found = self.fitting(source, &wanted, &rows)?.into_iter().rev();
        let texts = found.filter_map(|row| row.fields[column].as_str().map(str::trim));
        let texts = texts.filter(fits);
        let mut list: Vec<_> = texts
            .filter(|text| known.insert(text.to_lowercase()))
            .take(TEXTS)
            .map(str::to_owned)
            .collect();
        list.sort_by(|a, b| builtins::alphabetical(a, b));
        let list = Arc::new(list);
        self.keep(|| size(&list) + wanted.iter().map(weight).sum::<u64>())?;
        self.texts.push((source, wanted, list.clone()));
        Ok(list)
    }

    /// One field of a form, with what people can enter in it.
    fn field(
        &mut self,
        (name, kind, label): &'a (String, Kind, Expr),
        input: Option<&'a Input>,
        default: Option<Value>,
        vars: &Locals<'_, '_>,
    ) -> Result<Field> {
        let label = self.text(label, vars)?;
        ensure!(!label.trim().is_empty(), "Empty label for {name}");
        let mut field = Field {
            name: name.clone(),
            label,
            kind: kind.clone(),
            options: match kind.inner() {
                Kind::Named(name) => self.app.variants[name].clone(),
                _ => Vec::new(),
            },
            names: match kind.inner() {
                Kind::Named(name) => self.app.names.get(name).cloned().unwrap_or_default(),
                _ => BTreeMap::new(),
            },
            // Nothing at all is what a field shows without a default.
            default: default.filter(|value| !value.is_null()),
            moves: false,
            optional: kind.optional() || input.is_some_and(|input| input.optional),
            decimals: input.and_then(|input| input.decimals),
            lines: input.and_then(|input| input.lines),
            choices: None,
            file: input.map(|input| input.file.clone()).unwrap_or_default(),
            suggest: None,
        };
        // Each form has a copy of every value, and of what people read for it.
        self.keep(|| {
            let words = field.options.iter().chain(field.names.values());
            FIELD + words.map(|it| it.len() as u64).sum::<u64>()
        })?;
        if let Some(source) = input.and_then(|input| input.from.as_ref()) {
            let mut list = self.listed(source, vars)?;
            // An old invoice keeps its client, also after that client left
            // the list. A row that is gone can't be picked again.
            let now = field.default.as_ref().and_then(Value::as_i64);
            let gone = now.filter(|id| !list.iter().any(|row| row.value == *id));
            if let Some(id) = gone {
                match self.state[&source.table].get(&id) {
                    Some(row) => Arc::make_mut(&mut list).push(listed(self.app, source, row)?),
                    None => field.default = None,
                }
            }
            // The page has a long list once, unless this form changed it.
            if gone.is_some() || list.len() <= 8 {
                self.keep(|| words(&list))?;
            }
            field.choices = Some(list);
        }
        if let Some(source) = input.and_then(|input| input.suggest.as_ref()) {
            let list = self.suggested(source, vars)?;
            if list.len() <= 8 {
                self.keep(|| size(&list))?;
            }
            field.suggest = Some(list);
        }
        Ok(field)
    }

    /// A number in a text. In a file it is one for a spreadsheet.
    pub(super) fn figure(&self, text: String) -> String {
        match &self.sheet {
            Some(sheet) => sheet.number(&text),
            None => text,
        }
    }

    /// Whether to work out what is in the next file.
    fn asked(&self) -> bool {
        let made = &self.projection.files;
        match self.files {
            Files::None => false,
            Files::One(number) => made.len() + 1 == number,
            Files::All => {
                let texts = made.iter().flat_map(|file| &file.text);
                made.iter().map(|file| file.steps).sum::<usize>() < 10 * BUDGET
                    && texts.map(String::len).sum::<usize>() < LARGEST as usize
            }
        }
    }

    /// What is in a file. That has steps and room of its own, so a page never
    /// takes longer to open for it.
    fn file(
        &mut self,
        body: &'a [Step],
        semicolon: bool,
        vars: &mut Locals<'a, '_>,
    ) -> Result<(String, usize)> {
        let budget = std::mem::replace(&mut self.budget, BUDGET);
        let limits = self.limits.replace(Limits::new(false));
        self.sheet = Some(Sheet::new(semicolon));
        self.nested(body, vars)?;
        self.limits = limits;
        let steps = BUDGET - std::mem::replace(&mut self.budget, budget);
        let sheet = self.sheet.take();
        Ok((sheet.map(Sheet::done).unwrap_or_default(), steps))
    }

    /// Whether a part is there for who reads this page. Others can differ.
    fn shows(&mut self, to: impl Fn(&str) -> bool) -> bool {
        let here = to(self.channel);
        for (reader, apart) in CHANNELS.iter().zip(&mut self.projection.apart) {
            *apart = *apart || to(reader) != here;
        }
        here
    }

    /// `flow` is for what a `break` in a panel does to the loop around it.
    pub(super) fn render(
        &mut self,
        display: &'a Display,
        vars: &mut Locals<'a, '_>,
        flow: &mut Flow,
    ) -> Result<()> {
        // Replaying an intermediate checkpoint still evaluates expressions,
        // validates ranges and collects choices. Only the final projection
        // needs a JSON tree for the renderer.
        self.keep(|| PART)?;
        let node = match display {
            Display::Audience(channel, body) => {
                let offline = self.offline;
                if self.shows(|reader| {
                    reader == channel
                        || reader == "web"
                            && (channel == "offline" && offline || channel == "online" && !offline)
                }) {
                    *flow = self.nested(body, vars)?;
                }
                return Ok(());
            }
            Display::Section(_, body) | Display::Group(_, _, body) | Display::Named(_, _, body) => {
                let name = match display {
                    Display::Named(kind, label, _) => {
                        let text = self.text(label, vars)?;
                        ensure!(!text.trim().is_empty(), "Empty name for {kind}");
                        text
                    }
                    _ => String::new(),
                };
                let tone = match display {
                    Display::Group(_, toned, _) => self.toned(toned, vars)?,
                    _ => Tone::Normal,
                };
                let start = self.projection.elements.len();
                *flow = self.nested(body, vars)?;
                if !self.paint {
                    return Ok(());
                }
                let children = self.projection.elements.split_off(start);
                let mut node = match display {
                    Display::Section(id, _) => json!({"kind":"section","id":id}),
                    Display::Group(kind, ..) => json!({"kind":kind, "tone":tone}),
                    Display::Named(kind, ..) => json!({"kind":kind, "text":name}),
                    _ => unreachable!(),
                };
                node["children"] = Value::Array(children);
                node
            }
            Display::Table(columns, body) => {
                let columns = self.texts(columns, vars)?;
                if let Some(sheet) = &mut self.sheet {
                    sheet.line(&columns)?;
                    *flow = self.nested(body, vars)?;
                    return Ok(());
                }
                let start = self.projection.elements.len();
                *flow = self.nested(body, vars)?;
                let rows = self.projection.elements.split_off(start);
                // Without a row, only the names of the columns would be left.
                if !self.paint || rows.is_empty() {
                    return Ok(());
                }
                let right = columns::right(columns.len(), &rows);
                let mut node = json!({"kind":"table", "columns":columns});
                if !right.is_empty() {
                    node["right"] = json!(right);
                }
                node["children"] = Value::Array(rows);
                node
            }
            Display::Row(cells, tone, tools) => {
                let cells = self.texts(cells, vars)?;
                if let Some(sheet) = &mut self.sheet {
                    return sheet.line(&cells);
                }
                let tone = self.toned(tone, vars)?;
                let start = self.projection.elements.len();
                *flow = self.nested(tools, vars)?;
                if !self.paint {
                    return Ok(());
                }
                let tools = self.projection.elements.split_off(start);
                let mut node = json!({"kind":"row", "tone":tone, "cells":cells});
                if !tools.is_empty() {
                    node["children"] = Value::Array(tools);
                }
                node
            }
            Display::Copy(kind, expr, tone) => {
                let text = self.text(expr, vars)?;
                let tone = self.toned(tone, vars)?;
                if !self.paint {
                    return Ok(());
                }
                json!({"kind":kind, "tone":tone, "text":text})
            }
            Display::Clip(name, text) => {
                let name = self.text(name, vars)?;
                ensure!(!name.trim().is_empty(), "Empty name for copy");
                let text = self.text(text, vars)?;
                if !self.paint {
                    return Ok(());
                }
                json!({"kind":"copy", "text":name, "value":text})
            }
            Display::Notify(text) => {
                let text = self.text(text, vars)?;
                let text = text.trim();
                let notices = &mut self.projection.notices;
                // Nobody reads more than a few, and an empty one says nothing.
                if !text.is_empty()
                    && notices.len() < NOTICES
                    && !notices.iter().any(|known| known == text)
                {
                    notices.push(text.to_owned());
                }
                return Ok(());
            }
            Display::Save {
                label,
                name,
                semicolon,
                body,
            } => {
                let label = self.text(label, vars)?;
                ensure!(!label.trim().is_empty(), "Empty name for save");
                let mut file = File::new(label, &self.text(name, vars)?);
                if self.asked() {
                    let (text, steps) = self.file(body, *semicolon, vars)?;
                    (file.text, file.steps) = (Some(text), steps);
                }
                let files = &mut self.projection.files;
                files.push(file);
                if !self.paint {
                    return Ok(());
                }
                let file = &files[files.len() - 1];
                json!({"kind":"save", "text":file.label, "file":file.name, "number":files.len()})
            }
            Display::Link(label, path, tone) => {
                let text = self.text(label, vars)?;
                ensure!(!text.trim().is_empty(), "Include a link label.");
                let tone = self.toned(tone, vars)?;
                if !self.paint {
                    return Ok(());
                }
                json!({"kind":"link", "tone":tone, "text":text, "href":path})
            }
            Display::Address(label, to, tone) => {
                let text = self.text(label, vars)?;
                let to = self.address(to, vars)?;
                let tone = self.toned(tone, vars)?;
                // Not everybody has an email address to show.
                if !self.paint || text.trim().is_empty() {
                    return Ok(());
                }
                let mut node = json!({"kind":"link", "tone":tone, "text":text});
                // Without an address only the words are left.
                if let Some(to) = to {
                    node["href"] = json!(to);
                }
                node
            }
            Display::Image(path, alt) => {
                let text = self.text(alt, vars)?;
                if !self.paint {
                    return Ok(());
                }
                json!({"kind":"image", "text":text, "src":path})
            }
            Display::Rule if !self.paint => return Ok(()),
            Display::Rule => json!({"kind":"rule"}),
            Display::Evidence(name, expr) => {
                if self.shows(|reader| reader == "agent") {
                    let value = self.eval(expr, vars)?.into_owned();
                    self.keep(|| weight(&value))?;
                    if self.paint {
                        self.projection
                            .facts
                            .entry(name.clone())
                            .or_default()
                            .push(value);
                    }
                }
                return Ok(());
            }
            Display::Fact(label, value, tone) => {
                let text = self.text(label, vars)?;
                let value = self.text(value, vars)?;
                let tone = self.toned(tone, vars)?;
                if !self.paint {
                    return Ok(());
                }
                json!({"kind":"fact", "tone":tone, "text":text, "value":value})
            }
            Display::Metric(label, value, origin, tone)
            | Display::Amount {
                name: label,
                value,
                origin,
                tone,
                ..
            } => {
                let text = self.text(label, vars)?;
                let value = self.number(value, vars)?;
                if self
                    .projection
                    .metrics
                    .insert(text.clone(), value)
                    .is_some()
                {
                    return Err(halt::Quoting("Duplicate metric", text).into());
                }
                if let Some(origin) = origin {
                    let revision = self.number(origin, vars)?;
                    self.projection.revisions.insert(text.clone(), revision);
                }
                let tone = self.toned(tone, vars)?;
                let mut node = json!({"kind":"metric", "tone":tone, "text":text, "value":value});
                if let Display::Amount { decimals, unit, .. } = display {
                    if let Some(decimals) = decimals {
                        node["decimals"] = json!(decimals);
                        self.projection.decimals.insert(text.clone(), *decimals);
                    }
                    if let Some(unit) = unit {
                        let unit = self.text(unit, vars)?.trim().to_owned();
                        // One that is calculated can have nothing to say.
                        if !unit.is_empty() {
                            node["unit"] = json!(unit);
                            self.projection.units.insert(text, unit);
                        }
                    }
                }
                if !self.paint {
                    return Ok(());
                }
                node
            }
            Display::Bar {
                name,
                from,
                to,
                of,
                unit,
                tone,
                decimals,
            } => {
                let from = self.number(from, vars)?;
                let to = self.number(to, vars)?;
                let of = self.number(of, vars)?;
                let unit = unit
                    .as_ref()
                    .map(|u| self.text(u, vars))
                    .transpose()?
                    .unwrap_or_default();
                let text = self.text(name, vars)?;
                let tone = self.toned(tone, vars)?;
                if !self.paint {
                    return Ok(());
                }
                let mut node = json!({"kind":"bar","text":text, "tone":tone, "from":from,"to":to,"of":of,"unit":unit});
                if let Some(decimals) = decimals {
                    node["decimals"] = json!(decimals);
                }
                node
            }
            Display::Button {
                label,
                detail,
                action,
                args,
                fields,
                defaults,
                confirm,
                tone,
                primary,
                inputs,
            } => {
                let def = &self.app.actions[action];
                if !def.needs.is_subset(self.grants)
                    || !self.shows(|reader| def.channels.contains(reader))
                {
                    return Ok(());
                }
                let mut decision = Decision {
                    action: action.clone(),
                    args: Row::new(),
                };
                let mut timed = Names::new();
                let ticking = self.projection.ticking;
                for (name, value) in args {
                    self.projection.ticking = false;
                    let value = self.eval(value, vars)?.into_owned();
                    decision.args.insert(name.clone(), value);
                    if self.projection.ticking {
                        timed.insert(name.clone());
                    }
                }
                self.projection.ticking = ticking || !timed.is_empty();
                // The ones that ask for the day or the time.
                let mut moving = Names::new();
                let mut suggested = Row::new();
                for (name, value) in defaults {
                    let page = &mut self.projection;
                    let (daily, ticking) = (page.daily, page.ticking);
                    (page.daily, page.ticking) = (false, false);
                    let value = self.eval(value, vars)?.into_owned();
                    let page = &mut self.projection;
                    if page.daily || page.ticking {
                        moving.insert(name.clone());
                    }
                    (page.daily, page.ticking) = (page.daily || daily, page.ticking || ticking);
                    suggested.insert(name.clone(), value);
                }
                let mut defaults = suggested;
                let passed = decision.args.values().chain(defaults.values());
                self.keep(|| CHOICE + passed.map(weight).sum::<u64>())?;
                let dated = def
                    .params
                    .iter()
                    .filter(|(name, kind)| kind.dated() && decision.args.contains_key(name))
                    .map(|(name, _)| name.clone())
                    .collect();
                let choice = Choice {
                    label: self.text(label, vars)?,
                    detail: detail.as_ref().map(|d| self.text(d, vars)).transpose()?,
                    decision,
                    fields: fields
                        .iter()
                        .map(|field| {
                            let (name, default) = (&field.0, defaults.remove(&field.0));
                            let mut field = self.field(field, inputs.get(name), default, vars)?;
                            field.moves = moving.contains(name);
                            Ok(field)
                        })
                        .collect::<Result<_>>()?,
                    confirm: confirm.as_ref().map(|c| self.text(c, vars)).transpose()?,
                    tone: match tone {
                        Some(toned @ Toned::When(..)) => {
                            Some(self.toned(toned, vars)?).filter(|tone| *tone != Tone::Normal)
                        }
                        Some(Toned::Always(tone)) => Some(*tone),
                        None => None,
                    },
                    primary: *primary,
                    timed,
                    dated,
                    shifts: matches!(tone, Some(Toned::When(..))),
                };
                ensure!(
                    choice
                        .confirm
                        .as_ref()
                        .is_none_or(|text| !text.trim().is_empty()),
                    "Say what {action} asks before it goes ahead"
                );
                ensure!(!choice.label.trim().is_empty(), "Empty button for {action}");
                let index = self.projection.choices.len();
                let kind = if choice.fields.is_empty() {
                    "button"
                } else {
                    "form"
                };
                self.projection.choices.push(choice);
                if !self.paint {
                    return Ok(());
                }
                json!({"kind":kind, "index":index})
            }
            Display::Use(name, args) => {
                let component = &self.app.components[name];
                let mut inputs = self.inputs(&component.params, args, vars)?;
                self.block(&component.body, &mut inputs)
                    .with_context(|| format!("Rendering {name}"))?;
                return Ok(());
            }
        };
        self.projection.elements.push(node);
        Ok(())
    }
}

fn words(list: &[Listed]) -> u64 {
    list.iter().map(|row| FIELD + row.label.len() as u64).sum()
}

fn size(list: &[String]) -> u64 {
    list.iter().map(|text| FIELD + text.len() as u64).sum()
}

/// The list that an earlier form on this page has from the same rows.
fn made<T>(lists: &[Offer<T>], source: &Source, wanted: &[Value]) -> Option<Arc<Vec<T>>> {
    let same = |(from, values, _): &&Offer<T>| std::ptr::eq(*from, source) && values == wanted;
    lists.iter().find(same).map(|(.., list)| list.clone())
}

fn listed(app: &Program, source: &Source, row: &Record) -> Result<Listed> {
    let shows = |column: &String| {
        let mut fields = app.tables[&source.table].iter();
        let (_, kind) = fields.find(|(name, _)| name == column)?;
        shown(app, &row.fields[column], kind)
    };
    let words = source.show.iter().filter_map(shows);
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    let value = row.fields["id"].as_i64().context("Invalid row ID")?;
    Ok(Listed {
        value,
        label: if words.is_empty() {
            format!("#{value}")
        } else {
            words.join(" · ")
        },
    })
}

impl Program {
    /// What people read for this value of an enum, if that is another word.
    pub(crate) fn called(&self, kind: &str, value: &Value) -> Option<&str> {
        let name = self.names.get(kind)?.get(value.as_str()?)?;
        Some(name)
    }

    /// The values of an enum column in the order they were written.
    pub(crate) fn variants(&self, table: &str, column: &str) -> &[String] {
        let mut fields = self.tables[table].iter();
        match fields
            .find(|(name, _)| name == column)
            .map(|(_, kind)| kind.inner())
        {
            Some(Kind::Named(name)) => self.variants.get(name).map_or(&[], Vec::as_slice),
            _ => &[],
        }
    }

    /// Typed, pure components for a public recording. No table access or
    /// action invocation is granted to presentation code by the site builder.
    #[cfg(feature = "native")]
    pub fn present(&self, name: &str, args: Row) -> Result<Projection> {
        let component = self
            .components
            .get(name)
            .with_context(|| format!("Unknown component {name}"))?;
        ensure!(
            component.needs.is_empty(),
            "Presentation component {name} must be pure"
        );
        self.validate(&component.params, &args)?;
        let state = State::new();
        let grants = Names::new();
        let mut m = Machine::new(self, Cow::Borrowed(&state), 0, &[], &grants, "web");
        m.block(&component.body, &mut Locals::with_args(&args))?;
        ensure!(
            m.projection.choices.is_empty(),
            "Presentation component {name} cannot contain actions"
        );
        Ok(m.projection)
    }

    /// The page of a site, where nobody can ask for a file later.
    #[cfg(feature = "native")]
    pub fn online_screen(&self, state: &State, grants: &Names) -> Result<Projection> {
        self.still_screen(state, grants, false)
    }

    /// The downloadable site is a web projection with offline copy and links.
    #[cfg(feature = "native")]
    pub fn offline_screen(&self, state: &State, grants: &Names) -> Result<Projection> {
        self.still_screen(state, grants, true)
    }

    #[cfg(feature = "native")]
    fn still_screen(&self, state: &State, grants: &Names, offline: bool) -> Result<Projection> {
        let drawing = Drawing {
            paint: true,
            offline,
            files: Files::All,
            ..Drawing::default()
        };
        self.project_target(state, grants, "web", drawing)
    }
    pub(crate) fn scenario_values(
        &self,
        expressions: &Assignments,
        state: &State,
        vars: &Row,
    ) -> Result<Row> {
        let grants = Names::new();
        Machine::new(self, Cow::Borrowed(state), 0, &[], &grants, "web")
            .values(expressions, &Locals::with_args(vars))
    }
    #[cfg(feature = "sessions")]
    pub(crate) fn scenario_value(&self, expression: &Expr, state: &State) -> Result<Value> {
        let grants = Names::new();
        let mut m = Machine::new(self, Cow::Borrowed(state), 0, &[], &grants, "web");
        Ok(m.eval(expression, &Locals::default())?.into_owned())
    }
    // Example arguments have an empty capability set. Only pure expressions
    // can produce inputs and expected numbers.
    pub(crate) fn example_inputs(
        &self,
        example: &Example,
        state: &State,
    ) -> Result<(Vec<Decision>, BTreeMap<String, i64>)> {
        let grants = Names::new();
        let mut m = Machine::new(self, Cow::Borrowed(state), 0, &[], &grants, "web");
        let vars = Locals::default();
        let choices = example
            .choices
            .iter()
            .map(|(location, action, params)| {
                Ok(Decision {
                    action: action.clone(),
                    args: m.values(params, &vars).with_context(|| location.clone())?,
                })
            })
            .collect::<Result<_>>()?;
        let targets = example
            .expected
            .iter()
            .map(|(name, (location, v))| {
                Ok((
                    name.clone(),
                    m.number(v, &vars).with_context(|| location.clone())?,
                ))
            })
            .collect::<Result<_>>()?;
        Ok((choices, targets))
    }

    /// Only the visible tree and bound decisions cross the player boundary.
    pub fn project(&self, state: &State, grants: &Names, channel: &str) -> Result<Projection> {
        self.project_frame(state, grants, channel, true)
    }

    pub(crate) fn project_frame(
        &self,
        state: &State,
        grants: &Names,
        channel: &str,
        paint: bool,
    ) -> Result<Projection> {
        let drawing = Drawing {
            paint,
            ..Drawing::default()
        };
        self.project_target(state, grants, channel, drawing)
    }

    pub(crate) fn project_target(
        &self,
        state: &State,
        grants: &Names,
        channel: &str,
        drawing: Drawing,
    ) -> Result<Projection> {
        // An app for a terminal or for devices can do without one.
        let Some(screen) = &self.screen else {
            let mut names = crate::language::CALLED
                .iter()
                .flat_map(|from| self.calls(from));
            names
                .next()
                .context("Add a screen to play this workspace")?;
            let text = "This app has no page. Programs and devices call it.";
            return Ok(Projection {
                elements: vec![json!({"kind":"text", "tone":"plain", "text":text})],
                ..Projection::default()
            });
        };
        if let Some(need) = screen.needs.difference(grants).next() {
            bail!("Missing grant {need} for screen");
        }
        let state = match &state.clock {
            Some(clock) => Cow::Owned(state.at(Some(clock.minute()))),
            None => Cow::Borrowed(state),
        };
        let mut m = Machine::new(self, state, 0, &[], grants, channel);
        m.paint = drawing.paint;
        m.offline = drawing.offline;
        m.files = drawing.files;
        m.trace = drawing.trace;
        let drawn = m.block(&screen.body, &mut Locals::default());
        drawn
            .with_context(|| format!("Rendering {}", screen.title))
            .and_then(|_| m.projection.validate_choices())
            .map_err(|error| {
                let mut halt = Halt::from(error);
                // A page can look at all of what it may read.
                let tables = screen.needs.iter();
                halt.reads = tables
                    .filter_map(|need| Some((need.strip_suffix(".read")?.to_owned(), None)))
                    .collect();
                #[cfg(feature = "native")]
                return Halt::repeats(halt.into(), || Again {
                    state: m.state.clone().into_owned(),
                    channel: channel.into(),
                    far: false,
                    act: None,
                });
                #[cfg(not(feature = "native"))]
                halt
            })?;
        Ok(m.projection)
    }

    /// How much of what a page may do it takes to open this one, and how long
    /// it is. Both grow with the rows, so it is good to know before it stops.
    /// A page that takes too much has no length, but goes on here for a while,
    /// to see what takes so much.
    #[cfg(feature = "native")]
    pub(crate) fn page_size(
        &self,
        state: &State,
        grants: &Names,
        channel: &str,
        meter: Meter,
    ) -> Result<(Value, Meter)> {
        let page = match self.project(state, grants, channel) {
            Ok(page) => Some(page),
            Err(error) if format!("{error:#}").ends_with(halt::EXHAUSTED) => None,
            Err(error) => return Err(error),
        };
        let now = state.clock.as_ref().map(Clock::minute);
        let mut state = state.at(now);
        // It may take more steps here, but not more memory.
        state.limited |= page.is_none();
        let mut machine = Machine::new(self, Cow::Owned(state), 0, &[], grants, channel);
        let all = if page.is_some() { BUDGET } else { BUDGET * 10 };
        machine.budget = all;
        machine.meter = Some(meter);
        machine.paint = page.is_some();
        if let Some(screen) = &self.screen {
            let drawn = machine.block(&screen.body, &mut Locals::default());
            if page.is_some() {
                drawn?;
            }
        }
        let mut size = json!({"steps":all - machine.budget,"limit":BUDGET});
        if let Some(page) = page {
            size["bytes"] = json!(serde_json::to_vec(&page)?.len());
        }
        Ok((size, machine.meter.unwrap_or_default()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A faster index cannot weaken the invariant that any complete submission
    // maps back to exactly one label. Compare with the pairwise definition on
    // both sides of the threshold, across buttons and partial forms.
    #[test]
    fn indexed_choices_agree_with_pairwise_overlap_checks() {
        let mut checked = 0;
        for size in [2, 12, 13, 27, 100] {
            for variation in 0..41 {
                let mut projection = Projection::default();
                for i in 0..size {
                    let mut args = Row::new();
                    let mut fields = vec![];
                    for (number, name) in ["id", "value", "count"].into_iter().enumerate() {
                        let fixed = variation % 5 == 0 || (i + variation + number) % 3 != 0;
                        if fixed {
                            let v = if i == size - 1 && variation % 4 == 0 {
                                0
                            } else {
                                i
                            };
                            args.insert(name.into(), json!(v));
                        } else {
                            fields.push(Field {
                                name: name.into(),
                                label: name.into(),
                                kind: Kind::Int,
                                options: Vec::new(),
                                names: BTreeMap::new(),
                                default: None,
                                moves: false,
                                optional: false,
                                decimals: None,
                                lines: None,
                                choices: None,
                                file: vec![],
                                suggest: None,
                            });
                        }
                    }
                    projection.choices.push(Choice {
                        label: format!("Test {i}"),
                        detail: None,
                        confirm: None,
                        tone: None,
                        primary: false,
                        timed: Names::new(),
                        dated: Names::new(),
                        shifts: false,
                        fields,
                        decision: Decision {
                            action: format!("act{}", i % (variation % 3 + 1)),
                            args,
                        },
                    });
                }
                let expected = projection.choices.iter().enumerate().all(|(i, choice)| {
                    !projection.choices[..i]
                        .iter()
                        .any(|earlier| earlier.overlaps(choice) && !earlier.stands_for(choice))
                });
                assert_eq!(
                    projection.validate_choices().is_ok(),
                    expected,
                    "size {size}, variation {variation}"
                );
                checked += 1;
            }
        }
        assert_eq!(checked, 205);
    }

    #[cfg(feature = "sessions")]
    #[test]
    fn a_long_reason_keeps_both_ends() {
        use crate::runtime::{HEAVY, too_much};
        let most = "é".repeat(300);
        assert_eq!(both_ends(&most), most);
        let ends = [199, 100].map(|count| "é".repeat(count));
        assert_eq!(both_ends(&(most.clone() + "é")), ends.join("…"));
        for (long, start, end) in [
            (format!("“{most}” is no day."), "“éé", "é” is no day."),
            // A number is there as a whole, or not at all.
            (
                format!("“Rent {}” is no day.", "12,50;".repeat(90)),
                "“Rent…",
                "… is no day.",
            ),
            ("1".repeat(301), "111", "1…111"),
            (format!("“{most}” {HEAVY}"), "“éé", HEAVY),
        ] {
            let short = both_ends(&long);
            assert!(short.chars().count() <= 300, "{short}");
            assert!(short.starts_with(start) && short.contains(end), "{short}");
            assert_eq!(both_ends(&short), short);
            assert_eq!(too_much(&short), too_much(&long));
        }
    }
}
