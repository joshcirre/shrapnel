//! A `table` on a page: columns with names, and a `row` with a value for each.
use super::{
    expressions::{ContextTypes, readable},
    *,
};
use crate::runtime::fits_a_name;

const EXAMPLE: &str = "as in `table \"What\", \"Price\":`";

pub(super) const BEGIN: &str = "Begin this line with `row`, and give a value for each column.";

const FILE: &str = "as in `save \"Save the list\" as \"list.csv\":`";

/// The parts of a page that are no component.
const PARTS: &str = "audience badge bar button caption code copy details evidence fact footer form grid header heading image label link metric nav notice panel print row rule save search section split stack tab table tabs text title";

/// What can stand in the block that is being read.
#[derive(Clone, Default)]
pub(super) enum Within {
    #[default]
    Page,
    /// The first part of a component decides what else it can have.
    Component(Makes),
    Tabs,
    /// Rows with a value for each of these columns. Those of a file have
    /// nothing at their end.
    Table(Vec<String>, bool),
    /// A file, with one table in it.
    File,
    /// The end of a row, where its buttons are.
    Row,
}

/// What a component puts where it is used.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Makes {
    #[default]
    Nothing,
    /// Only what can also stand at the end of a row.
    Tools,
    Parts,
    /// Rows with this many values. It is 0 while the first one is read.
    Rows(usize),
}

fn counted(count: usize) -> String {
    match count {
        1 => "1 value".into(),
        count => format!("{count} values"),
    }
}

/// Why this many values don't fit in these columns.
fn uneven(columns: &[String], count: usize) -> String {
    let names = columns.join(", ");
    let has = match columns.len() {
        1 => "1 column".into(),
        many => format!("{many} columns"),
    };
    match columns.get(count..) {
        Some(missing) if missing.iter().all(|name| name == "`\"\"`") => format!(
            "{}, and the table has {has}. Buttons and `details` of a row need no column, so leave the `\"\"` out of the names.",
            counted(count),
        ),
        Some(missing) => format!(
            "{}, and the table has {has}. Missing: {}. They go in this order: {names}. Write `\"\"` for an empty place.",
            counted(count),
            missing.join(", "),
        ),
        None => format!("{}, and the table has {has}: {names}", counted(count)),
    }
}

/// Whether what is written of a name can be in one. Where a value has something
/// else, that is left out.
fn file_name(name: &Expr) -> Result<()> {
    let parts = match name {
        Expr::Template(parts) => &parts[..],
        name => std::slice::from_ref(name),
    };
    let fixed = |part: &Expr| match part {
        Expr::Value(Value::String(text)) => Some(text.clone()),
        _ => None,
    };
    let ends = parts.last().and_then(fixed);
    ensure!(
        ends.is_some_and(|text| text.ends_with(".csv")),
        "Write the name of the file between quotes, with `.csv` at the end, {FILE}"
    );
    let mut letters = parts.iter().filter_map(fixed).collect::<String>();
    letters.retain(|letter| !fits_a_name(letter));
    ensure!(
        letters.is_empty(),
        "The name of a file can't have `{letters}` in it"
    );
    Ok(())
}

impl Parser<'_> {
    /// Whether a `row` goes on with the values for a table. One without any is
    /// a group of parts next to each other, and that can have a tone.
    pub(super) fn has_values(&self) -> bool {
        match self.peek() {
            "{" | "}" | "<end>" => false,
            "tone" => self.next_is(","),
            _ => true,
        }
    }

    /// Whether this part can stand here, and what it makes of a component.
    pub(super) fn belongs(&mut self, cx: &ContextTypes, kind: &str, values: bool) -> Result<()> {
        let own = [self.qualify(kind), kind.to_owned()];
        let component = own.iter().find_map(|name| cx.program.components.get(name));
        let makes = match kind {
            "audience" => Makes::Nothing,
            "button" | "details" | "copy" | "link" | "save" => Makes::Tools,
            "row" if values => Makes::Rows(0),
            _ if PARTS.split(' ').any(|part| part == kind) => Makes::Parts,
            // Nobody knows this word, and the message about that says more.
            _ => component.map_or(Makes::Nothing, |component| component.makes),
        };
        match (&self.within, makes) {
            (Within::Tabs, _) | (_, Makes::Nothing) => {}
            (Within::File, _) if kind == "row" => bail!(
                "Name the columns first, as in `table \"What\", \"Price\":`, and put each `row` in that."
            ),
            (Within::File, _) if component.is_some() => bail!(
                "A `save` has the `table` itself. Write `table \"What\", \"Price\":` here. In it, {kind} can give the rows, if it has only the `for` and each `row`."
            ),
            (Within::File, _) => ensure!(
                kind == "table",
                "Only one `table` goes in a `save`. Put `{kind}` above or below the `save`."
            ),
            (Within::Table(columns, _), Makes::Rows(count)) => ensure!(
                count == 0 || count == columns.len(),
                "Each row of {kind} has {}",
                uneven(columns, count)
            ),
            (Within::Table(columns, _), _) if kind == "row" => bail!(
                "Give this `row` a value for each column: {}. Write `\"\"` for an empty place.",
                columns.join(", ")
            ),
            (Within::Table(_, true), _) => bail!(
                "Only a `row` with a value for each column goes in the `table` of a `save`. Put `{kind}` above or below the `save`."
            ),
            (Within::Table(..), Makes::Tools) => bail!(
                "Only rows go in a `table`. For a `{kind}` in one, end the `row` with `:` and indent the `{kind}` below it."
            ),
            (Within::Table(..), _) => bail!(
                "Only a `row` with a value for each column goes in a `table`. Put `{kind}` above or below the table."
            ),
            (Within::Row, Makes::Tools) | (Within::Page, Makes::Tools | Makes::Parts) => {}
            (Within::Row, _) => bail!(
                "At the end of a `row` only go buttons, `details`, `copy`, `save` and links. Put words in a column, and the rest in `details \"More\":`."
            ),
            (Within::Page, Makes::Rows(0)) => bail!(
                "A `row` with values goes in a `table` that names them, {EXAMPLE}. A `row:` without values puts parts next to each other."
            ),
            (Within::Page, Makes::Rows(_)) => {
                bail!("{kind} gives rows, so it goes in a `table`, {EXAMPLE}")
            }
            (Within::Component(before), makes) => {
                let all = match (*before, makes) {
                    (Makes::Nothing, _) => makes,
                    (Makes::Rows(count), Makes::Rows(0)) => Makes::Rows(count),
                    (Makes::Rows(above), Makes::Rows(count)) => {
                        ensure!(
                            above == count,
                            "Each row of {kind} has {}, and the one above has {above}",
                            counted(count)
                        );
                        makes
                    }
                    (Makes::Rows(_), _) | (_, Makes::Rows(_)) => bail!(
                        "A component gives either rows for a `table` or other parts of a page. Put this in another one."
                    ),
                    (Makes::Tools, Makes::Tools) => Makes::Tools,
                    _ => Makes::Parts,
                };
                self.within = Within::Component(all);
            }
        }
        Ok(())
    }

    /// Whether brackets stand around a whole list, as in `row("a", 2)`.
    fn wrapped(&self) -> bool {
        let (mut depth, mut list) = (0, false);
        for (at, (line, word, _)) in self.words.iter().enumerate().skip(self.pos) {
            match *word {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth -= 1,
                _ => list |= *word == "," && depth == 1,
            }
            if depth == 0 {
                let next = self.words.get(at + 1);
                return list
                    && next.is_none_or(|next| {
                        next.0 != *line || ["{", "}", "tone"].contains(&next.1)
                    });
            }
        }
        false
    }

    /// `table "What", "Price":`, from after its first word.
    pub(super) fn table(&mut self, cx: &ContextTypes) -> Result<Display> {
        let word = self.peek();
        ensure!(
            word != "{",
            "Name the columns, {EXAMPLE}. Each `row` below it has a value for each."
        );
        ensure!(
            !self.wrapped(),
            "Leave out the brackets around the names of the columns, {EXAMPLE}"
        );
        let known = cx.scope.contains_key(word);
        let found = match self.words.get(self.pos + 2) {
            Some((_, rows, ..)) if self.next_is("in") && identifier_token(rows) => {
                Some((word, *rows))
            }
            _ => cx
                .program
                .tables
                .contains_key(word)
                .then_some(("found", word)),
        };
        if let Some((found, rows)) = found.filter(|_| !known) {
            bail!(
                "Name the columns, {EXAMPLE}. Then go through the rows with `for {found} in {rows}:`, and write a `row` for each."
            );
        }
        ensure!(
            known || !identifier_token(word) || !self.next_is(",") && !self.next_is("{"),
            "Put the names of the columns between double quotes, {EXAMPLE}"
        );
        let (mut names, mut columns) = (vec![], vec![]);
        loop {
            let at = self.pos;
            columns.push(self.expr(cx, &Kind::Text)?);
            names.push(match self.words[at..self.pos] {
                [(_, "\"\"", _)] => "`\"\"`".into(),
                [(_, word, _)] => word.trim_matches('"').to_owned(),
                _ => format!("column {}", columns.len()),
            });
            if !self.eat(",") {
                break;
            }
        }
        ensure!(
            !self.peek().starts_with('"'),
            "Put a comma between the names of the columns, {EXAMPLE}"
        );
        ensure!(
            self.peek() != "tone",
            "A `table` has no tone. Give one to a `row`, after its values."
        );
        ensure!(
            !matches!(self.peek(), "align" | "width" | "left" | "right" | "center"),
            "A column is as wide as what is in it, and one with only numbers stands at the right. So only the names go here."
        );
        ensure!(
            self.peek() == "{",
            "End this line with `:`, and write a `row` for each line of the table below it"
        );
        let filed = matches!(self.within, Within::File);
        let body = self.inside_of(cx, Within::Table(names, filed))?;
        Ok(Display::Table(columns, body))
    }

    /// `row line.what, line.hours tone muted:`, from after its first word.
    pub(super) fn values(&mut self, cx: &ContextTypes) -> Result<Display> {
        let start = self.pos - 1;
        ensure!(
            !self.wrapped(),
            "Leave out the brackets around the values, as in `row line.what, line.price`"
        );
        let mut cells = vec![];
        loop {
            cells.push(self.cell(cx)?);
            if !self.eat(",") {
                break;
            }
            ensure!(
                self.peek() != "tone" || cx.scope.contains_key("tone"),
                "Leave out the comma before `tone`"
            );
        }
        // Between braces, the next statement can follow on the same line.
        let done = matches!(self.peek(), "{" | "}" | "tone")
            || !cx.program.uses_layout
            || self.words[self.pos].0 != self.words[self.pos - 1].0;
        if !done {
            bail!(match self.peek() {
                ":" => "Start a new line after `:`",
                "->" =>
                    "A `row` is no button. End it with `:` and indent a `button` with the `->` below it.",
                "if" =>
                    "A `row` has no `if`, only its `tone` does. Put `if …:` on the line above, and indent the `row` below it.",
                "decimals" | "unit" =>
                    "A value is the text that people see, as in `\"€ {decimal(line.price, 2)}\"`. `decimals` and `unit` are for a `metric`.",
                _ =>
                    "Put a comma between the values of a `row`. After the last one can only be a `tone`.",
            });
        }
        let end = std::mem::replace(&mut self.pos, start);
        match &mut self.within {
            Within::Table(columns, _) => ensure!(
                columns.len() == cells.len(),
                "This `row` has {}",
                uneven(columns, cells.len())
            ),
            Within::Component(makes @ Makes::Rows(0)) => *makes = Makes::Rows(cells.len()),
            Within::Component(Makes::Rows(above)) => ensure!(
                *above == cells.len(),
                "This `row` has {}, and the one above has {above}",
                counted(cells.len())
            ),
            _ => {}
        }
        self.pos = end;
        ensure!(
            !matches!(self.within, Within::Table(_, true)) || !matches!(self.peek(), "{" | "tone"),
            "A `row` in a `save` only has its values, because a file has no colors and nothing to press"
        );
        let tone = self.tone(cx)?;
        let tools = match self.peek() {
            "{" => self.inside_of(cx, Within::Row)?,
            _ => vec![],
        };
        Ok(Display::Row(cells, tone, tools))
    }

    /// One value of a row, the way a text shows it between braces.
    fn cell(&mut self, cx: &ContextTypes) -> Result<Expr> {
        let start = self.pos;
        let word = self.peek();
        if PARTS.split(' ').any(|part| part == word)
            && self
                .words
                .get(self.pos + 1)
                .is_some_and(|next| next.1.starts_with('"'))
        {
            bail!(
                "A value of a `row` is a text or a number, not a `{word}`. {}",
                match word {
                    "button" | "details" | "copy" | "link" | "save" =>
                        format!("End the `row` with `:` and indent the `{word}` below it."),
                    _ => "Write only what it shows.".into(),
                }
            );
        }
        let (value, kind) = self.infer(cx, 0)?;
        let end = std::mem::replace(&mut self.pos, start);
        ensure!(!kind.optional(), "{}", cx.maybe(&value));
        ensure!(
            kind != Kind::Nothing,
            "There is nothing to show for none. Write `\"\"` for an empty place."
        );
        ensure!(
            !matches!(kind, Kind::Vector(_)),
            "A column holds one value. Make a text of a list with `join(names, \", \")`."
        );
        if let Kind::Named(name) = &kind {
            ensure!(
                matches!(cx.program.types[name], Definition::Enum(_)),
                "{name} has no short form. Give what it holds columns of their own."
            );
        }
        self.pos = end;
        Ok(match kind {
            Kind::Text => value,
            kind => Expr::Template(vec![readable(cx.program, value, &kind)]),
        })
    }

    /// `save "For the accountant" as "2026.csv":`, from after its first word.
    pub(super) fn save(&mut self, cx: &ContextTypes) -> Result<Display> {
        ensure!(
            !matches!(self.peek(), "{" | "as"),
            "Say what the button is called, {FILE}"
        );
        let label = self.expr(cx, &Kind::Text)?;
        ensure!(
            self.eat("as"),
            "Say what the file is called with `as`, {FILE}"
        );
        let start = self.pos;
        let name = self.expr(cx, &Kind::Text)?;
        let end = std::mem::replace(&mut self.pos, start);
        file_name(&name)?;
        self.pos = end;
        let semicolon = self.eat("with");
        if semicolon {
            ensure!(
                self.eat("\";\""),
                "After `with` only comes `\";\"`. Without it, there is a comma between the columns."
            );
        }
        ensure!(
            self.peek() == "{",
            "End this line with `:` and put a `table` below it, {FILE}. Its rows are what is in the file."
        );
        // Nobody draws what is in it with the page, so it can't change that.
        let mut scope = cx.scope.as_ref().clone();
        for name in cx
            .scope
            .keys()
            .filter_map(|name| name.strip_suffix(".$var"))
        {
            scope.remove(&qualified(name, "$var"));
            scope.insert(qualified(name, "$shown"), Kind::Bool);
        }
        let cx = ContextTypes {
            program: cx.program,
            contract: cx.contract,
            scope: Cow::Owned(scope),
        };
        let looping = std::mem::replace(&mut self.looping, false);
        let body = self.inside_of(&cx, Within::File)?;
        self.looping = looping;
        let tables = body.iter().filter(
            |step| matches!(step, Step::Render(part) if matches!(**part, Display::Table(..))),
        );
        ensure!(
            tables.count() == 1,
            "A file has one `table`. Put it right below the `save`, and an `if` or a `for` inside of it. Write another `save` for another table."
        );
        Ok(Display::Save {
            label,
            name,
            semicolon,
            body,
        })
    }

    /// The block that comes now, where only some parts can stand.
    pub(super) fn inside_of(&mut self, cx: &ContextTypes, within: Within) -> Result<Vec<Step>> {
        let outer = std::mem::replace(&mut self.within, within);
        let body = self.block(cx.program, cx.contract, Cow::Borrowed(&cx.scope))?;
        self.within = outer;
        Ok(body)
    }
}
