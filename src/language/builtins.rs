//! Functions that come with the language. A program's own function of the same
//! name wins, so a new one here never changes a program that already runs.
use super::{expressions::ContextTypes, *};
use crate::runtime::calendar;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Builtin {
    Lower,
    Upper,
    Trim,
    Contains,
    StartsWith,
    EndsWith,
    Split,
    Replace,
    Slice,
    First,
    Last,
    Number,
    ReadDate,
    ReadTime,
    Decimal,
    Pad,
    Min,
    Max,
    Abs,
    Random,
    Today,
    Now,
    Me,
    Date,
    Time,
    Datetime,
    Year,
    Month,
    Day,
    Weekday,
    Hour,
    Minute,
    AddMonths,
    Format,
    ReadCsv,
    ReadDecimal,
    Repeat,
    PadLeft,
    PadRight,
    Sorted,
    Tally,
    Seconds,
}

use Builtin as B;

/// How to write each of them, for an error message.
const ALL: &[(&str, B, &str)] = &[
    ("lower", B::Lower, "lower(text)"),
    ("upper", B::Upper, "upper(text)"),
    ("trim", B::Trim, "trim(text)"),
    ("contains", B::Contains, "contains(text, part)"),
    ("starts_with", B::StartsWith, "starts_with(text, part)"),
    ("ends_with", B::EndsWith, "ends_with(text, part)"),
    ("split", B::Split, "split(text, separator)"),
    ("replace", B::Replace, "replace(text, old, new)"),
    ("slice", B::Slice, "slice(text or list, start, end)"),
    (
        "first",
        B::First,
        "first(list). For a text, write slice(text, 0, 1)",
    ),
    (
        "last",
        B::Last,
        "last(list). For a text, write slice(text, -1)",
    ),
    ("number", B::Number, "number(text)"),
    (
        "read_date",
        B::ReadDate,
        "read_date(text), or read_date(text, \"D-M-YYYY\") for a day in another form",
    ),
    ("read_time", B::ReadTime, "read_time(text)"),
    ("read_decimal", B::ReadDecimal, "read_decimal(text, 2)"),
    (
        "read_csv",
        B::ReadCsv,
        "read_csv(text). It finds the mark between the cells by itself",
    ),
    ("decimal", B::Decimal, "decimal(cents, 2)"),
    ("pad", B::Pad, "pad(number, 2)"),
    ("repeat", B::Repeat, "repeat(text, count)"),
    (
        "pad_left",
        B::PadLeft,
        "pad_left(text, length), which puts spaces in front of it",
    ),
    (
        "pad_right",
        B::PadRight,
        "pad_right(text, length), which puts spaces after it",
    ),
    (
        "sorted",
        B::Sorted,
        "sorted(list) for a list of numbers, texts, dates or values of an enum. sorted(list, desc) begins with the highest",
    ),
    (
        "tally",
        B::Tally,
        "tally(list) for each different item with how often it is there, as in `for one in tally(words):` with `one.item` and `one.count`",
    ),
    ("min", B::Min, "min(a, b) with two numbers, dates or times"),
    ("max", B::Max, "max(a, b) with two numbers, dates or times"),
    ("abs", B::Abs, "abs(number)"),
    ("random", B::Random, "random(lowest, highest)"),
    ("today", B::Today, "today()"),
    ("now", B::Now, "now()"),
    ("me", B::Me, "me()"),
    ("date", B::Date, "date(year, month, day) or date(moment)"),
    ("time", B::Time, "time(hour, minute) or time(moment)"),
    ("datetime", B::Datetime, "datetime(date, time)"),
    ("year", B::Year, "year(date)"),
    ("month", B::Month, "month(date)"),
    ("day", B::Day, "day(date)"),
    ("weekday", B::Weekday, "weekday(date), where Monday is 1"),
    ("hour", B::Hour, "hour(time)"),
    ("minute", B::Minute, "minute(time)"),
    (
        "seconds",
        B::Seconds,
        "seconds(from, to) for how many there are from one DateTime to another",
    ),
    ("add_months", B::AddMonths, "add_months(date, count)"),
    ("format", B::Format, "format(date, \"D MMM YYYY\")"),
];

/// Functions from before these, and whether they take one value.
const OLDER: [(&str, bool); 4] = [
    ("len", true),
    ("grouped", true),
    ("join", false),
    ("replace_once", false),
];

/// A question with a random number in it would never be the same again.
pub(super) const AGAIN: &str = "A fuse on a page begins again after each reply, so it can't use random. Roll in a spark and store the result.";

impl Builtin {
    pub fn named(name: &str) -> Option<Self> {
        ALL.iter()
            .find(|entry| entry.0 == name)
            .map(|entry| entry.1)
    }

    pub fn names<'n>() -> impl Iterator<Item = &'n str> {
        let first = OLDER.iter().map(|entry| entry.0);
        first.chain(ALL.iter().map(|entry| entry.0))
    }

    pub fn name(self) -> &'static str {
        self.entry().0
    }

    /// How to call the function with this name on a value, written before a
    /// dot in other languages.
    pub fn on(name: &str, value: &str) -> Option<String> {
        let older = OLDER.iter().find(|entry| entry.0 == name);
        let one = match older {
            Some(entry) => entry.1,
            None => Self::named(name)?.takes_one(),
        };
        let rest = if one { "" } else { ", …" };
        Some(format!("{name} is a function. Write {name}({value}{rest})"))
    }

    /// Whether it is complete with the value it is about.
    pub fn takes_one(self) -> bool {
        !self.entry().2.contains(", ")
            || matches!(
                self,
                B::Date
                    | B::Time
                    | B::Weekday
                    | B::First
                    | B::Last
                    | B::ReadDate
                    | B::Sorted
                    | B::Tally
            )
    }

    fn entry(self) -> &'static (&'static str, Self, &'static str) {
        ALL.iter()
            .find(|entry| entry.1 == self)
            .expect("in the list")
    }

    /// The type of the result, or nothing if it doesn't take these.
    fn output(self, args: &[Kind]) -> Option<Kind> {
        use Kind::*;
        let text = || Some(Text);
        Some(match (self, args) {
            (B::Lower | B::Upper | B::Trim, [Text]) => Text,
            (B::Contains | B::StartsWith | B::EndsWith, [Text, Text]) => Bool,
            (B::Contains, [Vector(of), item]) if **of == *item => Bool,
            (B::Split, [Text, Text]) => Vector(text()?.into()),
            (B::Replace, [Text, Text, Text]) => Text,
            (
                B::Slice,
                [kind @ (Text | Vector(_)), Int] | [kind @ (Text | Vector(_)), Int, Int],
            ) => kind.clone(),
            (B::First | B::Last, [Vector(of)]) if of.optional() => (**of).clone(),
            (B::First | B::Last, [Vector(of)]) => Optional(of.clone()),
            (B::Number, [Text]) => Optional(Int.into()),
            (B::ReadDate, [Text] | [Text, Text]) => Optional(Date.into()),
            (B::ReadDecimal, [Text, Int]) => Optional(Int.into()),
            (B::ReadCsv, [Text]) => Vector(Vector(Text.into()).into()),
            (B::ReadTime, [Text]) => Optional(Time.into()),
            (B::Decimal | B::Pad, [Int, Int]) => Text,
            (B::Repeat, [Text, Int]) => Text,
            (B::PadLeft | B::PadRight, [Text | Int, Int]) => Text,
            (B::Sorted, [Vector(of)]) if !matches!(**of, Vector(_) | Tally(_)) => {
                Vector(of.clone())
            }
            (B::Tally, [Vector(of)]) if !matches!(**of, Vector(_) | Tally(_)) => {
                let fields = vec![("item".into(), (**of).clone()), ("count".into(), Int)];
                Vector(Tally(fields).into())
            }
            (B::Min | B::Max, [a, b]) if a == b && a.counts() => a.clone(),
            (B::Abs, [Int]) | (B::Random, [Int, Int]) => Int,
            (B::Today, []) | (B::Date, [Int, Int, Int] | [DateTime]) => Date,
            (B::Now, []) | (B::Datetime, [Date, Time]) => DateTime,
            (B::Me, []) => Text,
            (B::Time, [Int, Int] | [DateTime]) => Time,
            (B::Year | B::Month | B::Day | B::Weekday, [Date | DateTime]) => Int,
            (B::Hour | B::Minute, [Time | DateTime]) => Int,
            (B::Seconds, [DateTime, DateTime]) => Int,
            (B::AddMonths, [kind @ (Date | DateTime), Int]) => kind.clone(),
            (B::Format, [Date | Time | DateTime, Text]) => Text,
            _ => return None,
        })
    }
}

/// The text of a string without braces.
pub(super) fn literal(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Template(parts) => match parts.as_slice() {
            [Expr::Value(Value::String(text))] => Some(text),
            _ => None,
        },
        Expr::Value(Value::String(text)) => Some(text),
        _ => None,
    }
}

/// How far a date that people use can move without leaving the calendar.
pub(super) const DAYS: i64 = 100_000;
const MONTHS: i64 = 3_000;

fn whole(expr: &Expr) -> Option<i64> {
    match expr {
        Expr::Value(value) => value.as_i64(),
        _ => None,
    }
}

/// How far from zero a number can be: one in the code, or a part of a date.
fn most(expr: &Expr) -> Option<i64> {
    match expr {
        Expr::Value(value) => value.as_i64()?.checked_abs(),
        Expr::Call(B::Month | B::Day | B::Weekday | B::Hour | B::Minute, _) => Some(59),
        Expr::Grouped(inner) => most(inner),
        Expr::Binary(a, op, b) => match op.as_str() {
            "+" | "-" => most(a)?.checked_add(most(b)?),
            "*" => most(a)?.checked_mul(most(b)?),
            _ => None,
        },
        _ => None,
    }
}

impl Parser<'_> {
    /// Remember when a date or a time moves by a number that nothing limits.
    pub(super) fn moves(&mut self, kind: &Kind, op: &str, other: &Kind, by: &Expr, far: i64) {
        if *other != Kind::Int || !matches!(op, "+" | "-") {
            return;
        }
        if *kind == Kind::Time {
            self.strays = Some("moves a time, which can pass midnight");
        } else if most(by).is_none_or(|most| most > far) {
            self.strays = Some("moves a date by a number that can be too large");
        }
    }

    /// The built-in function that is called here, if it is one. Values can
    /// stand side by side, so a name in scope with a space before the bracket
    /// is that value.
    pub(super) fn builtin(&self, cx: &ContextTypes, key: &str, start: usize) -> Option<Builtin> {
        let found = Builtin::named(key).filter(|_| self.peek() == "(")?;
        let functions = &cx.program.functions;
        if functions.contains_key(key) || functions.contains_key(&self.qualify(key)) {
            return None;
        }
        let (name, bracket) = (self.words[start], self.words[self.pos]);
        let adjacent = name.0 == bracket.0 && name.2 + name.1.len() == bracket.2;
        (adjacent || !cx.scope.contains_key(key)).then_some(found)
    }

    pub(super) fn call(
        &mut self,
        cx: &ContextTypes,
        function: Builtin,
        start: usize,
    ) -> Result<(Expr, Kind)> {
        self.expect("(")?;
        let (mut args, mut kinds) = (vec![], vec![]);
        let mut desc = false;
        while self.peek() != ")" {
            if function == B::Sorted && !args.is_empty() {
                desc = self.eat("desc");
                break;
            }
            let (arg, kind) = self.infer(cx, 0)?;
            ensure!(!kind.optional(), "{}", cx.maybe(&arg));
            args.push(arg);
            kinds.push(kind);
            if !self.eat(",") {
                break;
            }
        }
        let (name, _, usage) = function.entry();
        ensure!(function != B::Sorted || self.peek() == ")", "Use {usage}");
        self.expect(")")?;
        let end = std::mem::replace(&mut self.pos, start);
        let output = function.output(&kinds).with_context(|| {
            if let (B::Date | B::Time, [text], [Kind::Text]) = (function, &args[..], &kinds[..]) {
                let kind = match function {
                    B::Date => Kind::Date,
                    _ => Kind::Time,
                };
                return hints::mismatch(cx.program, &kind, (text, &Kind::Text));
            }
            let given: Vec<_> = kinds.iter().map(|kind| format!("{kind:?}")).collect();
            match given.as_slice() {
                [] => format!("Use {usage}"),
                given => {
                    let mut args = args.iter().filter(|_| !self.dates);
                    let advice = match (function, &kinds[..]) {
                        (B::Decimal, [Kind::Text, ..]) => {
                            ". `read_decimal(text, 2)` reads an amount from a text.".into()
                        }
                        _ => args.find_map(hints::subtracts).unwrap_or_default(),
                    };
                    format!("Use {usage}. This gives it {}{advice}", given.join(", "))
                }
            }
        })?;
        match function {
            B::Today | B::Now => self.clock = true,
            B::Me => self.me = true,
            B::Random => {
                ensure!(
                    cx.contract.random,
                    "{}",
                    if cx.contract.again {
                        AGAIN
                    } else if cx.contract.rendering {
                        "A page can't use random. It would change every time somebody looks. Roll in a spark and store the result."
                    } else {
                        "random only works in a spark, a draft or a fuse, or in a function that those call"
                    }
                );
                self.clock = true;
                self.random = true;
                let range = whole(&args[0]).zip(whole(&args[1]));
                ensure!(range.is_none_or(|(low, high)| low <= high), "Use {usage}");
            }
            B::Decimal | B::ReadDecimal | B::Pad => {
                let most = if function == B::Pad { 18 } else { 6 };
                ensure!(
                    whole(&args[1]).is_some_and(|digits| (1..=most).contains(&digits)),
                    "Write how many digits, from 1 to {most}, as in {usage}"
                );
            }
            B::Replace => {
                ensure!(
                    literal(&args[1]) != Some(""),
                    "{name} needs a text to look for"
                );
            }
            B::Sorted => {
                let among = cx.order(&kinds[0]).with_context(|| {
                    self.pos = start;
                    format!("{:?} has no order", kinds[0])
                })?;
                if desc || !among.is_empty() {
                    args.push(Expr::Value(desc.into()));
                }
                if !among.is_empty() {
                    args.push(Expr::Value(among.into()));
                }
            }
            B::AddMonths => self.moves(&kinds[0], "+", &kinds[1], &args[1], MONTHS),
            B::Date if args.len() == 3 => {
                if let [Some(year), Some(month), Some(day)] =
                    [whole(&args[0]), whole(&args[1]), whole(&args[2])]
                {
                    ensure!(
                        calendar::days(year, month, day).is_some(),
                        "There is no such date"
                    );
                }
            }
            B::Time if args.len() == 2 => {
                if let [Some(hour), Some(minute)] = [whole(&args[0]), whole(&args[1])] {
                    ensure!(
                        (0..24).contains(&hour) && (0..60).contains(&minute),
                        "There is no such time"
                    );
                }
            }
            B::ReadDate if args.len() == 2 => {
                let pattern = literal(&args[1]).context(
                    "Write the pattern between quotes right here, as in read_date(text, \"D-M-YYYY\")",
                )?;
                calendar::check_day(pattern)?;
            }
            B::Format => {
                if let Some(pattern) = literal(&args[1]) {
                    calendar::check(pattern, kinds[0] != Kind::Time, kinds[0] != Kind::Date)?;
                }
            }
            _ => {}
        }
        self.pos = end;
        Ok((Expr::Call(function, args), output))
    }
}
