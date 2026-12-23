//! The words somebody writes for a value in a terminal or an address, and the
//! words they read for one. JSON says the same without any doubt.
use super::*;
#[cfg(feature = "native")]
use crate::language::index::{Declaration, outline};
use crate::{
    language::{Definition, Kind},
    runtime::calendar,
};

/// What the index of a program says for what can be called.
#[cfg(feature = "native")]
const CALLED: [&str; 2] = ["action", "fn"];

/// A cell of a table in plain text stays on its line.
fn on_a_line(text: &str) -> String {
    text.split(['\n', '\r', '\t']).collect::<Vec<_>>().join(" ")
}

/// Lines with a cell under each other. Numbers stand to the right.
fn lined_up(rows: &[Vec<String>], numbers: &[bool]) -> Vec<String> {
    let wide = |text: &String| text.chars().count();
    let widths: Vec<_> = (0..numbers.len())
        .map(|at| rows.iter().map(|row| wide(&row[at])).max().unwrap_or(0))
        .collect();
    let line = |row: &Vec<String>| {
        let cells = row.iter().zip(&widths).zip(numbers);
        let cells = cells.map(|((text, width), number)| {
            let gap = " ".repeat(width - wide(text));
            match number {
                true => format!("{gap}{text}"),
                false => format!("{text}{gap}"),
            }
        });
        cells.collect::<Vec<_>>().join("  ").trim_end().to_owned()
    };
    rows.iter().map(line).collect()
}

fn number(kind: &Kind) -> bool {
    *kind.inner() == Kind::Int
}

impl Program {
    /// What somebody means by this, if it fits. `now` is their moment. What
    /// stands in JSON is looked at by `complete`, which can say where it is
    /// wrong.
    pub fn read(&self, kind: &Kind, text: &str, now: &Clock) -> Option<Value> {
        let word = text.trim();
        let small = word.to_lowercase();
        let day = |word: &str| {
            let away = match word.to_lowercase().as_str() {
                "today" => 0,
                "tomorrow" => 1,
                "yesterday" => -1,
                _ => return calendar::show_date(calendar::read_date(word)?).ok(),
            };
            calendar::shift(now.day(), away).ok()
        };
        // 9:05 is as good as 09:05.
        let time = |word: &str| {
            let minutes = calendar::read_time(word);
            let minutes = minutes.or_else(|| calendar::read_time(&format!("0{word}")));
            minutes.map(calendar::show_time)
        };
        let value = match kind {
            Kind::Optional(kind) if **kind == Kind::Text => match text {
                "" => Value::Null,
                text => text.into(),
            },
            Kind::Optional(_) if matches!(&*small, "" | "none") => Value::Null,
            Kind::Optional(kind) => return self.read(kind, text, now),
            Kind::Text => text.into(),
            Kind::Int | Kind::Revision => word.parse::<i64>().ok()?.into(),
            Kind::Bool => match &*small {
                "true" | "yes" | "on" => true.into(),
                "false" | "no" | "off" => false.into(),
                _ => return None,
            },
            Kind::Date => day(word)?.into(),
            Kind::Time => time(word)?.into(),
            Kind::DateTime => {
                let parts = word.split_once([' ', 'T']);
                // A time alone is one of today.
                let (date, at) = parts.unwrap_or(("today", word));
                let (at, seconds) = match at.rsplit_once(':') {
                    Some((at, seconds)) if at.contains(':') => (at, seconds),
                    _ => (at, "00"),
                };
                format!("{}T{}:{seconds}", day(date)?, time(at.trim())?).into()
            }
            Kind::Named(name) if self.variants.contains_key(name) => {
                let plain = |word: &str| {
                    let letters = word.chars().filter(|c| c.is_alphanumeric());
                    letters.collect::<String>().to_lowercase()
                };
                let names = self.names.get(name);
                let wanted = plain(word);
                let mut words = self.variants[name].iter();
                let found = words.find(|word| {
                    let shown = names.and_then(|names| names.get(*word));
                    plain(word) == wanted || shown.is_some_and(|shown| plain(shown) == wanted)
                });
                found?.as_str().into()
            }
            Kind::Vector(each) if !word.starts_with('[') => {
                vec![self.read(each, text, now)?].into()
            }
            Kind::Named(_) | Kind::Vector(_) => return serde_json::from_str(word).ok(),
            Kind::Row(_) | Kind::Tally(_) | Kind::Nothing => return None,
        };
        kind.accepts(self, &value).then_some(value)
    }

    /// What somebody reads for a value: a text as it is, a list line by line,
    /// and structs in columns that line up. Nothing for none.
    pub fn plain(&self, kind: &Kind, value: &Value) -> String {
        match (kind, value) {
            (Kind::Optional(kind), value) => match value.is_null() {
                true => String::new(),
                false => self.plain(kind, value),
            },
            (Kind::Vector(kind), Value::Array(items)) => {
                let lines = match self.fields(kind) {
                    None => items.iter().map(|item| self.plain(kind, item)).collect(),
                    Some(fields) => {
                        let cells = |item: &Value| {
                            let cells = fields.iter();
                            let cells = cells.map(|(name, kind)| self.cell(kind, &item[name]));
                            cells.collect::<Vec<_>>()
                        };
                        let rows: Vec<_> = items.iter().map(cells).collect();
                        let numbers: Vec<_> = fields.iter().map(|(_, kind)| number(kind)).collect();
                        lined_up(&rows, &numbers)
                    }
                };
                lines.join("\n")
            }
            (Kind::Named(name), value) => match &self.types[name] {
                Definition::Enum(_) => {
                    let word = value.as_str().unwrap_or_default();
                    self.called(name, value).unwrap_or(word).to_owned()
                }
                Definition::Struct(fields) => self.sheet(fields, value),
            },
            (Kind::DateTime, Value::String(text)) => {
                text.get(..16).unwrap_or(text).replace('T', " ")
            }
            (_, Value::String(text)) => text.clone(),
            (_, Value::Null) => String::new(),
            (_, value) => value.to_string(),
        }
    }

    fn cell(&self, kind: &Kind, value: &Value) -> String {
        match (kind.inner(), value) {
            (Kind::Vector(kind), Value::Array(items)) => {
                let items = items.iter().map(|item| self.cell(kind, item));
                items.collect::<Vec<_>>().join(", ")
            }
            (kind, value) => on_a_line(&self.plain(kind, value)),
        }
    }

    /// One struct: each field with its name before it. A list in it stands
    /// below its name.
    fn sheet(&self, fields: &crate::language::Fields, value: &Value) -> String {
        let mut lines = vec![];
        let mut rows = vec![];
        let mut numbers = true;
        let flush = |rows: &mut Vec<Vec<String>>, numbers: bool, lines: &mut Vec<String>| {
            lines.extend(lined_up(&std::mem::take(rows), &[false, numbers]));
        };
        for (name, kind) in fields {
            let label = name.replace('_', " ");
            if matches!(kind.inner(), Kind::Vector(_)) {
                flush(&mut rows, numbers, &mut lines);
                numbers = true;
                lines.push(label);
                let items = self.plain(kind.inner(), &value[name]);
                lines.extend(items.lines().map(|line| format!("  {line}")));
            } else {
                numbers &= number(kind);
                rows.push(vec![label, self.cell(kind, &value[name])]);
            }
        }
        flush(&mut rows, numbers, &mut lines);
        lines.join("\n")
    }

    /// What a call said and gave back, for somebody who reads it.
    pub fn told(&self, name: &str, said: &[String], gives: Option<&Value>) -> String {
        let action = self.actions.get(name).map(|action| &action.output);
        let output = action.or_else(|| Some(&self.functions.get(name)?.output));
        let mut parts = said.to_vec();
        if let (Some(Some(kind)), Some(gives)) = (output, gives)
            && !(gives.is_null() || gives.as_array().is_some_and(Vec::is_empty))
        {
            parts.push(self.plain(kind, gives));
        }
        parts.join("\n")
    }

    /// What somebody can call from there, in the order of the program.
    #[cfg(feature = "native")]
    pub fn commands(&self, through: Through) -> Vec<&String> {
        let mut names: Vec<_> = self.calls(through.channel()).collect();
        let known = outline(&self.source).unwrap_or_default();
        names.sort_by_key(|name| {
            known
                .iter()
                .position(|it| CALLED.contains(&it.kind) && it.name == **name)
        });
        names
    }

    /// The comment that stands right above this, or above the name of the app.
    #[cfg(feature = "native")]
    pub fn about(&self, name: Option<&str>) -> Option<String> {
        let lines: Vec<_> = self.source.lines().collect();
        let at = match name {
            Some(name) => {
                let mut found = outline(&self.source).ok()?.into_iter();
                let own = |it: &Declaration| CALLED.contains(&it.kind) && it.name == name;
                found.find(own)?.location.line.checked_sub(1)?
            }
            None => (lines.iter()).position(|line| {
                let mut words = line.split_whitespace();
                matches!(words.next(), Some("app" | "workspace"))
            })?,
        };
        let above = lines.get(..at)?.iter().rev();
        let mut comment: Vec<_> = above
            .map_while(|line| line.trim().strip_prefix("//"))
            .map(|line| line.trim_start_matches('/').trim())
            .collect();
        comment.reverse();
        let comment = comment.join("\n").trim().to_owned();
        (!comment.is_empty()).then_some(comment)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LANG: &str = r#"// Lends things to friends.
// It keeps who has what.
app Lend

enum Kind { Book, DvdBox "DVD box" }
struct Line { item: Text, cents: Int, on: Date?, kind: Kind }
struct Sum { all: Int, late: Int, by_name: Vec<Line> }

table loans { id: Int, item: Text }

fn hidden(item: Text) -> Int:
    return len(item)

// Something above, but not right above.

// What somebody lends
pub(cli) spark lend(item: Text, kind: Kind, on: Date?):
    needs loans.write
    loans.insert(item: item)

pub(cli) fn lines() -> Vec<Line>:
    return []

pub(cli) fn sum() -> Sum:
    return Sum { all: 0, late: 0, by_name: [] }
"#;

    fn program() -> Program {
        crate::language::compile(LANG).unwrap()
    }

    #[test]
    fn a_word_becomes_the_value_that_somebody_means() {
        let program = program();
        let now = Clock::fixed();
        let day = now.day().to_owned();
        let kind = Kind::Named("Kind".into());
        let read = |kind: &Kind, text: &str| program.read(kind, text, &now);
        let maybe = |kind: Kind| Kind::Optional(Box::new(kind));
        for (kind, text, value) in [
            (Kind::Text, " as it is\n", json!(" as it is\n")),
            (Kind::Text, "", json!("")),
            (maybe(Kind::Text), "", Value::Null),
            (maybe(Kind::Text), "none", json!("none")),
            (maybe(Kind::Date), "none", Value::Null),
            (maybe(Kind::Date), "2026-02-28", json!("2026-02-28")),
            (Kind::Int, "-5", json!(-5)),
            (Kind::Int, "0042", json!(42)),
            (Kind::Bool, "Yes", json!(true)),
            (Kind::Bool, "off", json!(false)),
            (Kind::Date, "Today", json!(day)),
            (Kind::Time, "9:05", json!("09:05")),
            (Kind::DateTime, "10:00", json!(format!("{day}T10:00:00"))),
            (
                Kind::DateTime,
                "2026-02-28 9:05",
                json!("2026-02-28T09:05:00"),
            ),
            (
                Kind::DateTime,
                "2026-02-28T09:05:30",
                json!("2026-02-28T09:05:30"),
            ),
            (kind.clone(), "book", json!("Book")),
            (kind.clone(), "dvd BOX", json!("DvdBox")),
            (kind.clone(), "dvd-box", json!("DvdBox")),
            (Kind::Vector(Box::new(Kind::Int)), "[1, 2]", json!([1, 2])),
            (Kind::Vector(Box::new(Kind::Int)), "3", json!([3])),
            (
                maybe(Kind::Named("Line".into())),
                "{\"item\":\"Dune\"}",
                json!({"item":"Dune"}),
            ),
        ] {
            assert_eq!(read(&kind, text), Some(value), "{kind:?} {text}");
        }
        for (kind, text) in [
            (Kind::Int, "12.50"),
            (Kind::Int, ""),
            (Kind::Int, "99999999999999999999"),
            (Kind::Date, "2026-02-30"),
            (Kind::Time, "25:00"),
            (Kind::Bool, "maybe"),
            (Kind::DateTime, "2026-02-28"),
            (kind, "film"),
            (Kind::Vector(Box::new(Kind::Int)), "a"),
            (Kind::Vector(Box::new(Kind::Int)), "[1, 2"),
        ] {
            assert_eq!(read(&kind, text), None, "{kind:?} {text}");
        }
    }

    #[test]
    fn a_value_reads_as_plain_text() {
        let program = program();
        let line = |item: &str, cents: i64, on: Value, kind: &str| json!({"item":item,"cents":cents,"on":on,"kind":kind});
        let lines = json!([
            line("Dune", 1250, Value::Null, "DvdBox"),
            line("A long\nname", 5, json!("2026-02-28"), "Book")
        ]);
        let list = "Dune         1250              DVD box\nA long name     5  2026-02-28  Book";
        assert_eq!(program.told("lines", &[], Some(&lines)), list);
        assert_eq!(
            program.told("lines", &["Hm.".into()], Some(&json!([]))),
            "Hm."
        );
        let sum = json!({"all":12,"late":3,"by_name":[line("Dune", 1, Value::Null, "Book")]});
        assert_eq!(
            program.told("sum", &[], Some(&sum)),
            "all   12\nlate   3\nby name\n  Dune  1    Book"
        );
        let kind = Kind::Vector(Box::new(Kind::Text));
        assert_eq!(program.plain(&kind, &json!(["a", "b"])), "a\nb");
        assert_eq!(
            program.plain(&Kind::DateTime, &json!("2026-02-28T09:05:30")),
            "2026-02-28 09:05"
        );
    }

    #[test]
    fn a_program_lists_its_commands_as_they_stand_in_it() {
        let program = program();
        assert_eq!(program.commands(Through::Cli), ["lend", "lines", "sum"]);
        assert!(program.commands(Through::Http).is_empty());
    }

    #[test]
    fn the_comment_right_above_says_what_it_does() {
        let program = program();
        let about = |name| program.about(name);
        assert_eq!(
            about(None).unwrap(),
            "Lends things to friends.\nIt keeps who has what."
        );
        assert_eq!(about(Some("lend")).unwrap(), "What somebody lends");
        assert_eq!(about(Some("lines")), None);
    }
}
