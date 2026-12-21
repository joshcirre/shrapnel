//! Programs that nobody wrote. Dice put them together from dates, values that
//! can be missing, loops, deletes and forms, people who don't exist decide
//! something at odd moments, and every copy has to tell the same story.
mod support;

use serde_json::{Map, Value, json};
use shrapnel::{
    language::compile,
    play::Player,
    room::{Role, storage::Database},
};
use std::{fs, path::Path};
use support::{Desk, image};

struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let n = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let n = (n ^ (n >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        n ^ (n >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn once_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
    fn pick<'a, T>(&mut self, from: &'a [T]) -> &'a T {
        &from[self.below(from.len())]
    }
    fn word<'a>(&mut self, from: &[&'a str]) -> &'a str {
        self.pick(from)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Type {
    Int,
    Text,
    Bool,
    Date,
    Time,
    DateTime,
    Kind,
}
use Type::*;

const TYPES: [Type; 7] = [Int, Text, Bool, Date, Time, DateTime, Kind];
const KINDS: [&str; 3] = ["Zed", "Apple", "Mid"];
const TEXTS: [&str; 10] = ["", "a", "B", "é", "É", "ß", "x,y,,z", "  a b ", "İ", "日本"];
/// The columns of table `a`, and whether a row can do without them.
const COLUMNS: [(&str, Type, bool); 12] = [
    ("n", Int, false),
    ("s", Text, false),
    ("b", Bool, false),
    ("d", Date, false),
    ("t", Time, false),
    ("m", DateTime, false),
    ("k", Kind, false),
    ("on", Int, true),
    ("os", Text, true),
    ("od", Date, true),
    ("om", DateTime, true),
    ("ok", Kind, true),
];

#[derive(Clone)]
struct Name {
    text: String,
    kind: Type,
    optional: bool,
    changes: bool,
}

#[derive(Clone)]
struct Function {
    name: String,
    takes: Vec<(Type, bool)>,
    gives: Type,
}

#[derive(Clone)]
struct Action {
    name: String,
    /// What comes after a number that says where on the page this was pressed,
    /// since two ways to decide the same are not allowed.
    takes: Vec<(String, Type, bool)>,
}

/// Where the lines go, and so what they may do.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    Function,
    Spark,
    Page,
}

struct Maker {
    dice: Dice,
    place: Place,
    names: Vec<Name>,
    /// Rows of `a` that a loop or a `get` has here.
    rows: Vec<String>,
    lines: Vec<String>,
    level: usize,
    made: usize,
    functions: Vec<Function>,
    /// Functions that change rows, some of which give nothing back.
    writers: Vec<(Function, bool)>,
    actions: Vec<Action>,
    /// How many values from now it forgets that one can be missing.
    careless: Option<usize>,
}

fn mark(optional: bool) -> &'static str {
    if optional { "?" } else { "" }
}

impl Maker {
    fn line(&mut self, text: String) {
        self.lines
            .push(format!("{}{text}", "    ".repeat(self.level)));
    }

    fn fresh(&mut self, letter: char) -> String {
        self.made += 1;
        format!("{letter}{}", self.made)
    }

    fn name(&mut self, text: String, kind: Type, optional: bool, changes: bool) {
        self.names.push(Name {
            text,
            kind,
            optional,
            changes,
        });
    }

    fn row(&mut self, row: &str) {
        self.rows.push(row.into());
        self.name(format!("{row}.id"), Int, false, false);
        for (column, kind, optional) in COLUMNS {
            self.name(format!("{row}.{column}"), kind, optional, false);
        }
    }

    /// Lines one step further in. What they name or check ends with them.
    fn inside(&mut self, write: impl FnOnce(&mut Self)) {
        let (names, rows) = (self.names.clone(), self.rows.clone());
        self.level += 1;
        write(self);
        self.level -= 1;
        (self.names, self.rows) = (names, rows);
    }

    fn any(&mut self, fits: impl Fn(&Name) -> bool) -> Option<Name> {
        let names: Vec<_> = self.names.iter().filter(|name| fits(name)).collect();
        (!names.is_empty()).then(|| (*self.dice.pick(&names)).clone())
    }

    /// Know that something is there while this is written.
    fn knowing<T>(&mut self, name: &str, write: impl FnOnce(&mut Self) -> T) -> T {
        let at = self.names.iter().position(|known| known.text == name);
        let at = at.unwrap();
        self.names[at].optional = false;
        let result = write(self);
        self.names[at].optional = true;
        result
    }

    fn literal(&mut self, kind: Type) -> String {
        let dice = &mut self.dice;
        match kind {
            Int => dice
                .pick(&[-3, -1, 0, 1, 2, 3, 7, 30, 31, 365, 1250])
                .to_string(),
            Text => format!("{:?}", dice.word(&TEXTS)),
            Bool => dice.word(&["true", "false"]).into(),
            Date => dice
                .word(&[
                    "2024-02-29",
                    "2026-01-31",
                    "2026-07-31",
                    "2026-12-24",
                    "2027-01-01",
                    "1999-12-31",
                ])
                .into(),
            Time => dice.word(&["00:00", "09:00", "14:05", "23:59"]).into(),
            DateTime => dice
                .word(&["2026-12-31T23:59", "2026-07-31T14:05", "2024-02-29T00:00"])
                .into(),
            Kind => format!("Kind.{}", dice.word(&KINDS)),
        }
    }

    fn leaf(&mut self, kind: Type) -> String {
        self.careless = self.careless.map(|left| left.saturating_sub(1));
        if self.careless == Some(0)
            && let Some(name) = self.any(|name| name.kind == kind && name.optional)
        {
            self.careless = Some(usize::MAX);
            return name.text;
        }
        if !self.dice.once_in(3)
            && let Some(name) = self.any(|name| name.kind == kind && !name.optional)
        {
            return name.text;
        }
        self.literal(kind)
    }

    fn same(&mut self, deep: usize) -> (String, String) {
        let kind = *self.dice.pick(&[Int, Date, Time, DateTime]);
        (self.value(kind, deep), self.value(kind, deep))
    }

    fn conditions(&mut self, deep: usize) -> String {
        let mut list = vec![];
        for _ in 0..self.dice.below(3) {
            let (column, kind, optional) = *self.dice.pick(&COLUMNS);
            let ordered = matches!(kind, Int | Date | Time | DateTime);
            let value = match optional && self.dice.once_in(2) {
                true => "none".into(),
                false => self.value(kind, deep),
            };
            list.push(match self.dice.below(3) {
                0 if ordered && value != "none" => {
                    let sign = self.dice.word(&["<", "<=", ">", ">="]);
                    format!("{column} {sign} {value}")
                }
                1 => format!("{column} != {value}"),
                _ => format!("{column}: {value}"),
            });
        }
        list.join(", ")
    }

    /// An expression with this type that is always there.
    fn value(&mut self, kind: Type, deep: usize) -> String {
        if deep == 0 || self.dice.once_in(4) {
            return self.leaf(kind);
        }
        let deep = deep - 1;
        if self.dice.once_in(8) {
            let known = self.functions.iter().filter(|known| known.gives == kind);
            let known: Vec<_> = known.cloned().collect();
            if !known.is_empty() {
                let Function { name, takes, .. } = self.dice.pick(&known).clone();
                let mut given = vec![];
                for (kind, optional) in takes {
                    given.push(self.given(kind, optional, deep));
                }
                return format!("{name}({})", given.join(", "));
            }
        }
        if matches!(kind, Int | Date | Time | DateTime)
            && self.place != Place::Function
            && self.dice.once_in(12)
        {
            let columns: Vec<_> = COLUMNS.iter().filter(|column| column.1 == kind).collect();
            let (column, ..) = **self.dice.pick(&columns);
            let (which, conditions) = (self.dice.word(&["min", "max"]), self.conditions(deep));
            let more = if conditions.is_empty() { "" } else { ", " };
            return format!(
                "(a.{which}({column}{more}{conditions}) ?? {})",
                self.value(kind, deep)
            );
        }
        if self.dice.once_in(6)
            && let Some(name) = self.any(|name| name.kind == kind && name.optional)
        {
            return format!("({} ?? {})", name.text, self.value(kind, deep));
        }
        if matches!(kind, Int | Date | Time | DateTime) && self.dice.once_in(10) {
            let which = self.dice.word(&["min", "max"]);
            return format!(
                "{which}({}, {})",
                self.value(kind, deep),
                self.value(kind, deep)
            );
        }
        match kind {
            Int => self.number(deep),
            Text => self.text(deep),
            Bool => self.question(deep),
            Date => match self.dice.below(6) {
                0 | 1 => "today()".into(),
                2 => format!("({} + {})", self.value(Date, deep), self.value(Int, 0)),
                3 => format!("date({})", self.value(DateTime, deep)),
                4 => format!(
                    "add_months({}, {})",
                    self.value(Date, deep),
                    self.value(Int, 0)
                ),
                _ => format!("({} - {})", self.value(Date, deep), self.value(Int, 0)),
            },
            Time => match self.dice.below(3) {
                0 => format!("time({})", self.value(DateTime, deep)),
                1 => format!("time({}, {})", self.dice.below(24), self.dice.below(60)),
                _ => self.leaf(Time),
            },
            DateTime => match self.dice.below(4) {
                0 | 1 => "now()".into(),
                2 => format!(
                    "datetime({}, {})",
                    self.value(Date, deep),
                    self.value(Time, deep)
                ),
                _ => format!("({} + {})", self.value(DateTime, deep), self.value(Int, 0)),
            },
            Kind => self.leaf(Kind),
        }
    }

    fn number(&mut self, deep: usize) -> String {
        match self.dice.below(12) {
            0..=2 => {
                let sign = self.dice.word(&["+", "-", "*"]);
                format!(
                    "({} {sign} {})",
                    self.value(Int, deep),
                    self.value(Int, deep)
                )
            }
            3 => {
                let sign = self.dice.word(&["/", "%"]);
                let by = *self.dice.pick(&[2, 3, -7, 100]);
                format!("({} {sign} {by})", self.value(Int, deep))
            }
            4 => format!("len({})", self.value(Text, deep)),
            5 => format!("abs({})", self.value(Int, deep)),
            6 => {
                let part = self.dice.word(&["year", "month", "day", "weekday"]);
                format!("{part}({})", self.value(Date, deep))
            }
            7 => {
                let part = self.dice.word(&["hour", "minute"]);
                format!("{part}({})", self.value(Time, deep))
            }
            8 => {
                let kind = *self.dice.pick(&[Date, Time, DateTime]);
                format!("({} - {})", self.value(kind, deep), self.value(kind, deep))
            }
            9 | 10 if self.place != Place::Function => {
                let conditions = self.conditions(deep);
                if self.dice.once_in(2) {
                    return format!("a.count({conditions})");
                }
                let more = if conditions.is_empty() { "" } else { ", " };
                format!("a.sum(n{more}{conditions})")
            }
            11 if self.place == Place::Spark => {
                let low = self.dice.below(5);
                format!("random({low}, {})", low + self.dice.below(100))
            }
            _ => format!(
                "[{}, {}][{}]",
                self.value(Int, deep),
                self.value(Int, deep),
                self.dice.below(2)
            ),
        }
    }

    fn text(&mut self, deep: usize) -> String {
        match self.dice.below(13) {
            0..=3 => {
                let mut text = String::new();
                for _ in 0..=self.dice.below(3) {
                    let kind = *self.dice.pick(&TYPES);
                    let before = self.dice.word(&["", "a ", "É: ", "\\\"q\\\" ", " // "]);
                    text.push_str(&format!("{before}{{{}}}", self.value(kind, deep)));
                }
                format!("\"{text}\"")
            }
            4 | 5 => {
                let change = self.dice.word(&["lower", "upper", "trim"]);
                format!("{change}({})", self.value(Text, deep))
            }
            6 => format!(
                "replace({}, {}, {})",
                self.value(Text, deep),
                self.literal(Text).replace("\"\"", "\"a\""),
                self.literal(Text)
            ),
            7 => format!("pad({}, {})", self.value(Int, deep), 1 + self.dice.below(6)),
            8 => format!(
                "decimal({}, {})",
                self.value(Int, deep),
                1 + self.dice.below(4)
            ),
            9 => {
                let (kind, pattern) = *self.dice.pick(&[
                    (Date, "dddd, D MMMM YYYY"),
                    (Date, "DD.MM.YY"),
                    (Time, "h:mm a"),
                    (DateTime, "ddd HH:mm"),
                ]);
                format!("format({}, \"{pattern}\")", self.value(kind, deep))
            }
            10 => {
                let separator = self.dice.word(&[",", "", " "]);
                let list = format!("split({}, \"{separator}\")", self.value(Text, deep));
                match self.dice.below(3) {
                    0 => format!("join({list}, \"-\")"),
                    1 => format!("join(slice({list}, {}), \"-\")", self.value(Int, 0)),
                    _ => {
                        let which = self.dice.word(&["first", "last"]);
                        format!("({which}({list}) ?? {})", self.value(Text, 0))
                    }
                }
            }
            11 => format!(
                "slice({}, {}, {})",
                self.value(Text, deep),
                self.value(Int, 0),
                self.value(Int, 0)
            ),
            _ => format!("({} + {})", self.value(Text, deep), self.value(Text, deep)),
        }
    }

    fn question(&mut self, deep: usize) -> String {
        match self.dice.below(9) {
            0..=2 => {
                let sign = self.dice.word(&["<", "<=", ">", ">=", "==", "!="]);
                let (a, b) = self.same(deep);
                format!("({a} {sign} {b})")
            }
            3 => {
                let kind = *self.dice.pick(&TYPES);
                format!("({} == {})", self.value(kind, deep), self.value(kind, deep))
            }
            4 => {
                let how = self.dice.word(&["contains", "starts_with", "ends_with"]);
                format!("{how}({}, {})", self.value(Text, deep), self.value(Text, 0))
            }
            5 => {
                let sign = self.dice.word(&["and", "or"]);
                format!(
                    "({} {sign} {})",
                    self.value(Bool, deep),
                    self.value(Bool, deep)
                )
            }
            6 => format!("not {}", self.value(Bool, deep)),
            7 if self.careless.is_some() => match self.any(|name| name.optional) {
                Some(name) => format!("({} {} none)", name.text, self.dice.word(&["==", "!="])),
                None => self.leaf(Bool),
            },
            _ => {
                let Some(name) = self.any(|name| name.optional) else {
                    return self.leaf(Bool);
                };
                let name = (name.text, name.changes);
                let sign = self.dice.word(&["== none or", "!= none and"]);
                let rest = match name.1 {
                    true => self.value(Bool, deep),
                    false => self.knowing(&name.0, |maker| maker.value(Bool, deep)),
                };
                format!("({} {sign} {rest})", name.0)
            }
        }
    }

    /// A value for something that can be missing.
    fn maybe(&mut self, kind: Type, deep: usize) -> String {
        match self.dice.below(3) {
            0 => "none".into(),
            1 => match self.any(|name| name.kind == kind && name.optional) {
                Some(name) => name.text,
                None => self.value(kind, deep),
            },
            _ => self.value(kind, deep),
        }
    }

    fn given(&mut self, kind: Type, optional: bool, deep: usize) -> String {
        match optional {
            true => self.maybe(kind, deep),
            false => self.value(kind, deep),
        }
    }

    fn define(&mut self) {
        let (kind, optional) = (*self.dice.pick(&TYPES), self.dice.once_in(3));
        let changes = self.dice.once_in(2);
        let name = self.fresh('v');
        let value = self.given(kind, optional, 3);
        let word = if changes { "var" } else { "let" };
        self.line(format!(
            "{word} {name}: {kind:?}{} = {value}",
            mark(optional)
        ));
        self.name(name, kind, optional, changes);
    }

    fn change(&mut self) {
        let Some(name) = self.any(|name| name.changes) else {
            return self.define();
        };
        let adds = !name.optional && matches!(name.kind, Int | Text | Date | DateTime);
        if adds && self.dice.once_in(2) {
            let kind = if name.kind == Text { Text } else { Int };
            let value = self.value(kind, 1);
            return self.line(format!("{} += {value}", name.text));
        }
        let value = self.given(name.kind, name.optional, 2);
        self.line(format!("{} = {value}", name.text));
    }

    fn branch(&mut self, write: &dyn Fn(&mut Self)) {
        let name = self.any(|name| name.optional && !name.changes);
        if let Some(name) = name.filter(|_| self.dice.once_in(2)) {
            let more = match self.dice.once_in(2) {
                true => {
                    let more = self.knowing(&name.text, |maker| maker.value(Bool, 1));
                    format!(" and {more}")
                }
                false => String::new(),
            };
            self.line(format!("if {} != none{more}:", name.text));
            self.knowing(&name.text, |maker| maker.inside(write));
        } else {
            let question = self.value(Bool, 2);
            self.line(format!("if {question}:"));
            self.inside(write);
        }
        if self.dice.once_in(2) {
            self.line("else:".into());
            self.inside(write);
        }
    }

    fn each(&mut self, write: &dyn Fn(&mut Self)) {
        // What is in there can't be pressed, since it would be the same twice.
        if self.place == Place::Spark && self.dice.once_in(4) {
            let (kind, name) = (*self.dice.pick(&[Int, Date]), self.fresh('v'));
            let (first, far) = (self.value(kind, 1), self.dice.below(3));
            self.line(format!("for {name} in {first} to {first} + {far}:"));
            return self.inside(|maker| {
                maker.name(name, kind, false, false);
                write(maker);
            });
        }
        let row = self.fresh('r');
        let mut head = format!("for {row} in a");
        self.inside(|maker| {
            maker.row(&row);
            if maker.dice.once_in(2) {
                let question = maker.value(Bool, 2);
                head.push_str(&format!(" where {question}"));
            }
        });
        let mut by: Vec<String> = vec![];
        for _ in 0..self.dice.below(3) {
            let (column, ..) = *self.dice.pick(&COLUMNS);
            if by
                .iter()
                .any(|known| known.split(' ').next() == Some(column))
            {
                continue;
            }
            let desc = if self.dice.once_in(2) { " desc" } else { "" };
            by.push(format!("{column}{desc}"));
        }
        if !by.is_empty() {
            head.push_str(&format!(" by {}", by.join(", ")));
        }
        if self.dice.once_in(4) {
            head.push_str(&format!(" limit abs({})", self.value(Int, 1)));
        }
        self.line(format!("{head}:"));
        self.inside(|maker| {
            maker.row(&row);
            write(maker);
        });
    }

    fn columns(&mut self, all: bool) -> String {
        let mut list = vec![];
        for (column, kind, optional) in COLUMNS {
            if all && !optional || self.dice.once_in(4) {
                list.push(format!("{column}: {}", self.given(kind, optional, 2)));
            }
        }
        if list.is_empty() {
            list.push(format!("n: {}", self.value(Int, 2)));
        }
        list.join(", ")
    }

    /// One thing that an action does.
    fn step(&mut self, deep: usize) {
        let row = self.rows.last().cloned();
        match (self.dice.below(13), row) {
            (0 | 1, _) => self.define(),
            (12, _) => self.call(),
            (2 | 3, _) => self.change(),
            (4 | 5, _) if deep > 0 => self.branch(&|maker| maker.steps(deep - 1)),
            (6, _) if deep > 0 => self.each(&|maker| maker.steps(deep - 1)),
            (7, _) if self.careless.is_some() => {
                let question = self.value(Bool, 2);
                self.line(format!("require {question} else \"No.\""));
            }
            (7, _) => {
                let question = self.value(Bool, 2);
                self.line(format!(
                    "require {question} or a.count() < 9 else \"Not {{a.count()}} of them.\""
                ));
            }
            (8 | 9, Some(row)) => {
                let columns = self.columns(false);
                self.line(format!("a.update({row}.id, {columns})"));
            }
            (10, Some(row)) => self.line(format!("a.delete({row}.id)")),
            _ => {
                let (columns, name) = (self.columns(true), self.fresh('i'));
                self.line("if a.count() < 12:".into());
                self.inside(|maker| {
                    maker.line(format!("let {name} = a.insert({columns})"));
                    maker.line(format!("a.update({name}, on: {name})"));
                });
            }
        }
    }

    fn steps(&mut self, deep: usize) {
        for _ in 0..=self.dice.below(3) {
            self.step(deep);
        }
    }

    fn function(&mut self) {
        self.place = Place::Function;
        let (name, gives) = (self.fresh('f'), *self.dice.pick(&TYPES));
        let (mut takes, mut list) = (vec![], vec![]);
        for _ in 0..self.dice.below(4) {
            let (part, kind) = (self.fresh('p'), *self.dice.pick(&TYPES));
            let optional = self.dice.once_in(3);
            list.push(format!("{part}: {kind:?}{}", mark(optional)));
            takes.push((kind, optional));
            self.name(part, kind, optional, false);
        }
        self.line(format!("fn {name}({}) -> {gives:?}:", list.join(", ")));
        self.inside(|maker| {
            for _ in 0..=maker.dice.below(3) {
                maker.think(gives, 2);
            }
            let result = maker.value(gives, 3);
            maker.line(format!("return {result}"));
        });
        self.names.clear();
        self.functions.push(Function { name, takes, gives });
    }

    /// A function that changes rows, which can call the ones before it.
    fn writer(&mut self) {
        self.place = Place::Spark;
        let (name, gives) = (self.fresh('w'), *self.dice.pick(&TYPES));
        let answers = self.dice.once_in(2);
        let (mut takes, mut list) = (vec![], vec![]);
        for _ in 0..self.dice.below(4) {
            let (part, kind) = (self.fresh('p'), *self.dice.pick(&TYPES));
            let optional = self.dice.once_in(3);
            list.push(format!("{part}: {kind:?}{}", mark(optional)));
            takes.push((kind, optional));
            self.name(part, kind, optional, false);
        }
        let arrow = match answers {
            true => format!(" -> {gives:?}"),
            false => String::new(),
        };
        self.line(format!("fn {name}({}){arrow}:", list.join(", ")));
        self.inside(|maker| {
            maker.line("needs a.write".into());
            maker.steps(1);
            let question = maker.value(Bool, 1);
            let words = maker.value(Text, 2);
            maker.line(format!("say {words}"));
            maker.line(format!("if {question} or a.count() > 11:"));
            let result = |maker: &mut Self| match answers {
                true => format!("return {}", maker.value(gives, 2)),
                false => "return".into(),
            };
            let early = result(maker);
            maker.inside(|maker| maker.line(early));
            let insert = format!("a.insert({})", maker.columns(true));
            if answers && gives == Int && maker.dice.once_in(2) {
                return maker.line(format!("return {insert}"));
            }
            maker.line(insert);
            let last = result(maker);
            if answers {
                maker.line(last);
            }
        });
        self.names.clear();
        self.writers
            .push((Function { name, takes, gives }, answers));
    }

    fn call(&mut self) {
        if self.writers.is_empty() {
            return self.define();
        }
        let (Function { name, takes, gives }, answers) = self.dice.pick(&self.writers).clone();
        let given: Vec<_> = takes
            .iter()
            .map(|(kind, optional)| self.given(*kind, *optional, 1))
            .collect();
        let call = format!("{name}({})", given.join(", "));
        let into = self.any(|name| name.changes && name.kind == gives);
        match (into, self.dice.below(3)) {
            (Some(into), 0 | 1) if answers => {
                self.line(format!("{} = {call}", into.text));
            }
            (_, 1 | 2) if answers => {
                let result = self.fresh('v');
                self.line(format!("let {result} = {call}"));
                self.name(result, gives, false, false);
            }
            _ => self.line(call),
        }
    }

    /// One thing that a function does before it has its answer.
    fn think(&mut self, gives: Type, deep: usize) {
        match self.dice.below(5) {
            0 | 1 => self.define(),
            2 => self.change(),
            3 if deep > 0 => self.branch(&|maker| maker.think(gives, deep - 1)),
            _ => {
                let question = self.value(Bool, 2);
                self.line(format!("if {question}:"));
                self.inside(|maker| {
                    let early = maker.value(gives, 2);
                    maker.line(format!("return {early}"));
                });
            }
        }
    }

    fn action(&mut self, drafts: bool) {
        self.place = Place::Spark;
        let name = self.fresh('s');
        let draft = drafts && self.dice.once_in(3);
        let takes: Vec<_> = (0..self.dice.below(5))
            .map(|_| {
                (
                    self.fresh('p'),
                    *self.dice.pick(&TYPES),
                    self.dice.once_in(3),
                )
            })
            .collect();
        let list: Vec<_> = takes
            .iter()
            .map(|(name, kind, optional)| format!(", {name}: {kind:?}{}", mark(*optional)))
            .collect();
        let word = if draft { "draft" } else { "spark" };
        self.line(format!(
            "pub(web) {word} {name}(where: Int{}):",
            list.concat()
        ));
        self.inside(|maker| {
            maker.line("needs a.write".into());
            maker.line("if a.count() > 9:".into());
            maker.inside(|maker| {
                maker.line("for old in a where old.id > 2:".into());
                maker.inside(|maker| maker.line("a.delete(old.id)".into()));
            });
            for (name, kind, optional) in &takes {
                maker.name(name.clone(), *kind, *optional, false);
            }
            if maker.dice.once_in(2) {
                let row = maker.fresh('r');
                maker.line(format!("let {row} = a.get(where % 100)"));
                maker.row(&row);
            }
            maker.steps(2);
            let columns = maker.columns(true);
            maker.line(format!("a.insert({columns})"));
        });
        self.actions.push(Action { name, takes });
    }

    fn press(&mut self) {
        self.offer(false);
    }

    fn offer(&mut self, button: bool) {
        let Action { name, takes } = self.dice.pick(&self.actions).clone();
        self.made += 1;
        let last = match self.rows.is_empty() {
            true => *self.dice.pick(&[1, 2]),
            false => 0,
        };
        let mut place = (self.made * 10_000 + last).to_string();
        for (row, by) in self.rows.iter().zip([1, 100]) {
            place.push_str(&format!(" + {row}.id * {by}"));
        }
        if button || takes.is_empty() || self.dice.once_in(2) {
            let mut given = vec![place];
            for (_, kind, optional) in takes {
                given.push(self.given(kind, optional, 1));
            }
            let detail = self.value(Text, 1);
            let more = self.dice.word(&["", " confirm \"Sure?\"", " tone danger"]);
            let given = given.join(", ");
            return self.line(format!(
                "button \"Press\" detail {detail}{more} -> {name}({given})"
            ));
        }
        self.line(format!("form \"Fill\" -> {name}:"));
        self.inside(|maker| {
            maker.line(format!("bind where = {place}"));
            for (at, (name, kind, optional)) in takes.into_iter().enumerate() {
                if at > 0 && maker.dice.once_in(4) {
                    let value = maker.given(kind, optional, 1);
                    maker.line(format!("bind {name} = {value}"));
                } else {
                    let more = maker.field(kind, optional);
                    maker.line(format!("field {name} \"Field {name}\"{more}"));
                }
            }
        });
    }

    fn field(&mut self, kind: Type, optional: bool) -> String {
        if kind == Int && self.dice.once_in(3) {
            return match self.conditions(1) {
                all if all.is_empty() => " from a show s, d".into(),
                some => format!(" from a({some}) show s, d"),
            };
        }
        if self.dice.once_in(2) {
            return format!(" default {}", self.given(kind, true, 2));
        }
        match kind {
            Text if !optional => " optional lines 3".into(),
            Int => " decimals 2".into(),
            _ => String::new(),
        }
    }

    /// One thing that a page shows.
    fn part(&mut self, deep: usize) {
        match self.dice.below(13) {
            0 | 1 => {
                let text = self.value(Text, 3);
                self.line(format!("text {text}"));
            }
            12 => self.table(),
            2 if self.rows.is_empty() => {
                // After the name, a minus would take something away from it.
                let (name, number) = (self.fresh('M'), self.value(Int, 3));
                let euros = " decimals 2 unit \"€\" tone danger if a.count() > 2";
                let more = self.dice.word(&["", " decimals 2", " tone good", euros]);
                self.line(format!("metric \"{name}\" ({number}){more}"));
            }
            3 => {
                let text = self.value(Text, 3);
                self.line(format!("fact \"Fact\" {text}"));
            }
            4 => self.define(),
            5 => self.change(),
            6 if deep > 0 => self.branch(&|maker| maker.parts(deep - 1)),
            7 | 8 if deep > 0 => self.each(&|maker| maker.parts(deep - 1)),
            9 if deep > 0 => {
                let block = self
                    .dice
                    .word(&["details \"More\":", "search \"Find\":", "panel:"]);
                self.line(block.into());
                self.inside(|maker| maker.parts(deep - 1));
            }
            _ => self.press(),
        }
    }

    /// Rows with two values, some with buttons at the end.
    fn table(&mut self) {
        self.line("table \"One\", \"Two\":".into());
        self.inside(|maker| {
            maker.lined();
            if maker.rows.len() < 2 {
                maker.each(&|maker| maker.lined());
            }
            maker.branch(&|maker| maker.lined());
        });
    }

    fn lined(&mut self) {
        let [one, two] = [0, 1].map(|_| {
            let kind = *self
                .dice
                .pick(&[Int, Text, Bool, Date, Time, DateTime, Kind]);
            self.value(kind, 2)
        });
        let tone = self
            .dice
            .word(&["", " tone muted", " tone good if a.count() > 2"]);
        if self.dice.once_in(2) {
            return self.line(format!("row {one}, {two}{tone}"));
        }
        self.line(format!("row {one}, {two}{tone}:"));
        self.inside(|maker| {
            maker.offer(true);
            maker.line("details \"More\":".into());
            maker.inside(|maker| maker.parts(0));
        });
    }

    fn parts(&mut self, deep: usize) {
        for _ in 0..=self.dice.below(3) {
            self.part(deep);
        }
        let text = self.value(Text, 1);
        self.line(format!("text {text}"));
    }

    fn program(mut self, drafts: bool) -> (String, Dice) {
        for _ in 0..3 {
            self.function();
        }
        for _ in 0..self.dice.below(4) {
            self.writer();
        }
        for _ in 0..4 {
            self.action(drafts);
        }
        self.place = Place::Page;
        self.line("page \"Made up\":".into());
        self.inside(|maker| {
            maker.line("needs a.read".into());
            maker.parts(2);
            maker.parts(2);
            for _ in 0..3 {
                maker.press();
            }
            // None of this works with nothing.
            let all = "{abs(r.n)} {len(r.s)} {not r.b} {day(r.d)} {hour(r.t)} {date(r.m)} {r.k}";
            maker.line("for r in a:".into());
            maker.inside(|maker| maker.line(format!("text \"{all}\"")));
        });
        let columns: Vec<_> = COLUMNS
            .iter()
            .map(|(name, kind, optional)| format!("{name}: {kind:?}{}", mark(*optional)))
            .collect();
        let head = format!(
            "app Made\n\nenum Kind {{ {} }}\ntable a {{ id: Int, {} }}\n\n",
            KINDS.join(", "),
            columns.join(", ")
        );
        (head + &self.lines.join("\n") + "\n", self.dice)
    }
}

fn made(number: u64, drafts: bool, careless: bool) -> (String, Dice) {
    let mut dice = Dice(number);
    let careless = careless.then(|| dice.below(300));
    let maker = Maker {
        dice,
        place: Place::Function,
        names: vec![],
        rows: vec![],
        lines: vec![],
        level: 0,
        made: 0,
        functions: vec![],
        writers: vec![],
        actions: vec![],
        careless,
    };
    maker.program(drafts)
}

fn rows() -> String {
    json!({"a":[
        {"id":1,"n":5,"s":"b","b":true,"d":"2026-03-01","t":"09:30","m":"2026-03-01T10:00:00","k":"Mid",
         "on":null,"os":"é","od":null,"om":"2026-02-28T23:59:00","ok":null},
        {"id":2,"n":-3,"s":"B","b":false,"d":"2025-12-31","t":"00:00","m":"2026-12-31T23:59:00","k":"Zed",
         "on":4,"os":null,"od":"2026-07-31","om":null,"ok":"Apple"},
        {"id":7,"n":5,"s":"x,y","b":true,"d":"2026-03-01","t":"23:59","m":"2024-02-29T00:00:00","k":"Apple",
         "on":0,"os":null,"od":"2026-07-30","om":null,"ok":"Zed"},
    ]})
    .to_string()
}

/// Some moment of this year or the next, in the first half of a minute.
fn moment(dice: &mut Dice) -> String {
    let (year, month, day) = (2026 + dice.below(2), 1 + dice.below(12), 1 + dice.below(28));
    format!(
        "{year}-{month:02}-{day:02}T{:02}:{:02}:{:02}",
        dice.below(24),
        dice.below(60),
        dice.below(30)
    )
}

/// What somebody could type in each field, and now and then can't.
fn filled(dice: &mut Dice, view: &Value, choice: &Value) -> Map<String, Value> {
    let mut fields = Map::new();
    for field in choice["fields"].as_array().into_iter().flatten() {
        let list = match &field["choices"] {
            Value::Number(at) => &view["lists"][at.as_u64().unwrap() as usize],
            list => list,
        };
        let value = match field["kind"].as_str().unwrap() {
            _ if dice.once_in(40) => json!(["?"]),
            _ if field["default"] != Value::Null && dice.once_in(2) => field["default"].clone(),
            _ if field["optional"] == true && field["kind"] != "Text" && dice.once_in(3) => {
                Value::Null
            }
            _ if list.is_array() => match list.as_array().unwrap() {
                list if list.is_empty() => json!(1),
                list => dice.pick(list)["value"].clone(),
            },
            "Int" => json!(dice.below(50) as i64 - 10),
            "Text" => json!(dice.word(&TEXTS[1..])),
            "Bool" => json!(dice.once_in(2)),
            "Enum" => json!(dice.word(&KINDS)),
            "Date" => json!(&moment(dice)[..10]),
            "Time" => json!(&moment(dice)[11..16]),
            _ => json!(moment(dice)),
        };
        fields.insert(field["name"].as_str().unwrap().into(), value);
    }
    fields
}

/// Only the page right after a decision says which rows that put in.
fn known(part: &Map<String, Value>) -> impl Iterator<Item = &String> {
    part.keys().filter(|key| *key != "added")
}

/// Where two answers are not the same, if anywhere.
fn differs(a: &Value, b: &Value) -> Option<String> {
    match (a, b) {
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            (a.iter().zip(b)).find_map(|(a, b)| differs(a, b))
        }
        (Value::Object(a), Value::Object(b)) if known(a).eq(known(b)) => known(a)
            .find_map(|key| differs(&a[key], &b[key]).map(|found| format!("{key}: {found}"))),
        _ => (a != b).then(|| format!("{a} is not {b}")),
    }
}

/// Both pages show the same, or neither shows anything.
fn same(what: &str, a: &Option<Value>, b: &Option<Value>) {
    let seen = |view: &Value| json!([view["elements"], view["choices"], view["metrics"]]);
    let found = match (a, b) {
        (Some(a), Some(b)) => differs(&seen(a), &seen(b)),
        _ => (a.is_some() != b.is_some()).then(|| format!("{a:?} is not {b:?}")),
    };
    assert_eq!(found, None, "{what}");
}

/// Show the program that broke something.
struct Reader<'a>(u64, &'a str);

impl Drop for Reader<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            println!("Program {}:\n{}", self.0, self.1);
        }
    }
}

#[derive(Default, Debug)]
struct Count {
    decided: usize,
    reviewed: usize,
    refused: usize,
    played: usize,
}

fn look(desk: &mut Desk, at: Option<u64>) -> Option<Value> {
    let reply = desk.ask("Ana", Role::Reviewer, &json!({"op":"view","at":at}));
    assert!(matches!(reply.status, 200 | 422), "{}", reply.body);
    plain(&reply.body["error"]);
    (reply.status == 200).then_some(reply.body)
}

/// No page goes out of date within a minute.
const LATE: &str = "The page changed with the time. Look at it again first.";

/// The compiler knows what every value is. So a mistake can be in what is
/// there, and not in its type.
fn plain(error: &Value) {
    assert!(!error.to_string().contains("Expected"), "{error}");
}

/// Somebody decides something at some moment, if the page opens then. Gives
/// the page that follows.
fn decide(desk: &mut Desk, dice: &mut Dice, count: &mut Count, turn: usize) -> Option<Value> {
    desk.now = moment(dice);
    desk.seed = dice.next() >> 32;
    let view = look(desk, None)?;
    // They look for a while, and decide before the minute is over.
    desk.now.replace_range(17.., "45");
    let mut body = json!({"op":"change","room":"main","at":view["at"],"id":format!("r{turn}")});
    let reviews = view["reviews"].as_array().unwrap();
    let mut who = "Ana";
    if !reviews.is_empty() && dice.once_in(2) {
        count.reviewed += 1;
        who = "Bo";
        body["action"] = json!({"kind":"approve","proposal":dice.pick(reviews)["id"]});
        if dice.once_in(3) {
            body["action"]["kind"] = json!("reject");
            body["action"]["reason"] = json!("No");
        }
    } else {
        let choice = dice.pick(view["choices"].as_array().unwrap());
        let fields = filled(dice, &view, choice);
        body["action"] = json!({"kind":"choose","choice":choice["number"],"fields":fields});
        if view.get("now").is_some() {
            body["offer"] = choice["offer"].clone();
        }
    }
    let reply = desk.ask(who, Role::Reviewer, &body);
    if reply.status != 200 {
        plain(&reply.body);
        let stale = reply.status == 409 && reply.body["error"] != LATE;
        assert!(stale || reply.status == 422, "{}", reply.body);
        count.refused += 1;
        return None;
    }
    count.decided += 1;
    Some(look(desk, None).unwrap())
}

/// The last second in which a page still has to look like this.
fn last(page: &Value) -> String {
    let now = page["now"].as_str().unwrap_or("2031-01-01T01:01:01");
    match page["lasts"].as_u64() {
        Some(61..) => format!("{}T23:59:59", &now[..10]),
        Some(_) => format!("{}:59", &now[..16]),
        None => "2031-01-01T01:01:01".into(),
    }
}

/// A session, its earlier pages, a new process, its recording and the session
/// that comes out of that again.
fn shared(dir: &Path, app: &Path, dice: &mut Dice, count: &mut Count) {
    let file = dir.join("made.sqlite");
    // Somewhere on the page may be a day after the year 9999.
    if Database::open(&file, image(app)).is_err() {
        return;
    }
    let mut desk = Desk::again(&file, "2026-06-01T12:00:00");
    let turns = (0..10).map(|turn| decide(&mut desk, dice, count, turn));
    let earlier: Vec<_> = turns.collect::<Vec<_>>().into_iter().flatten().collect();
    let (proof, now) = (desk.verify(), desk.now.clone());
    let page = look(&mut desk, None);
    let Some((_, earlier)) = earlier.split_last() else {
        return;
    };
    for view in earlier {
        let again = look(&mut desk, view["at"].as_u64());
        same("An earlier page", &again, &Some(view.clone()));
    }
    let recording = dir.join("made.json");
    fs::write(&recording, desk.recording().to_string()).unwrap();
    if let Some(view) = &page {
        desk.now = last(view);
        same(
            &format!("{now} and {}", desk.now),
            &look(&mut desk, None),
            &page,
        );
    }
    drop(desk);

    let copy = dir.join("copy.sqlite");
    let digest = proof["digest"].as_str();
    let restored = Database::restore_recording(&recording, &copy, image(app), digest);
    assert_eq!(restored.unwrap(), proof);
    for file in [&file, &copy] {
        assert_eq!(Database::verify(file).unwrap(), proof);
        let mut desk = Desk::again(file, &now);
        same("A copy", &look(&mut desk, None), &page);
    }
}

/// The same program in a player, and the run that it saves.
fn alone(source: &str, dice: &mut Dice, count: &mut Count) {
    let program = compile(source).unwrap();
    let (seed, grants) = (program.seed(&rows()).unwrap(), program.grants());
    let player = Player::new(program, seed, grants).unwrap();
    let ask = |request: Value| {
        let request = serde_json::from_str(&request.to_string()).unwrap();
        let frame = player.play(request, "web");
        let frame = frame.inspect_err(|error| plain(&json!(format!("{error:#}"))));
        frame.ok().map(|frame| serde_json::to_value(frame).unwrap())
    };
    let clock = json!({"now":moment(dice),"seed":dice.next() >> 32});
    let Some(mut frame) = ask(json!({"clock":clock})) else {
        return;
    };
    for _ in 0..6 {
        let choices = frame["choices"].as_array().unwrap();
        let at = dice.below(choices.len());
        let mut request = json!({"run":frame["run"],"picks":[at + 1]});
        if choices[at]["fields"].is_array() {
            request["fields"] = filled(dice, &frame, &choices[at]).into();
        }
        if let Some(next) = ask(request) {
            count.played += 1;
            frame = next;
        }
    }
    let again = ask(json!({"run":frame["run"]})).unwrap();
    assert_eq!(differs(&frame, &again), None);
}

/// Which programs to make. `MADE_UP=1000..2000` tries others.
fn numbers() -> std::ops::Range<u64> {
    let Ok(chosen) = std::env::var("MADE_UP") else {
        return 0..60;
    };
    let (from, to) = chosen.split_once("..").unwrap();
    from.parse().unwrap()..to.parse().unwrap()
}

/// A check that isn't needed is a mistake, and dice don't know that.
fn needless(error: &str) -> bool {
    error.contains("so it is never none") || error.contains("The left side is always there")
}

#[test]
fn every_copy_tells_the_same_story() {
    let mut count = Count::default();
    let mut unread = vec![];
    let numbers = numbers();
    let all = (numbers.end - numbers.start) as usize;
    for number in numbers {
        let drafts = number % 2 == 0;
        let (source, mut dice) = made(number, drafts, false);
        let _reader = Reader(number, &source);
        if let Err(error) = compile(&source) {
            unread.push(format!("{error:#}"));
            continue;
        }
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("made.shr");
        fs::write(&app, &source).unwrap();
        fs::write(dir.path().join("made.seed.json"), rows()).unwrap();
        shared(dir.path(), &app, &mut dice, &mut count);
        if !drafts {
            alone(&source, &mut dice, &mut count);
        }
    }
    // All else that they write has to be fine.
    assert!(unread.iter().all(|error| needless(error)), "{unread:#?}");
    assert!(unread.len() * 4 <= all, "{unread:#?}");
    assert!(count.decided > all * 5 && count.played > all, "{count:?}");
}

/// These forget once, somewhere, that a value can be missing. Where nobody
/// checked, the compiler says so. All that it lets through has to work.
#[test]
fn a_value_that_can_be_missing_never_gets_through() {
    let mut count = Count::default();
    let mut caught = 0;
    let numbers = numbers();
    let all = (numbers.end - numbers.start) as usize * 20;
    for number in numbers.start * 20..numbers.end * 20 {
        let (source, mut dice) = made(number, false, true);
        let _reader = Reader(number, &source);
        match compile(&source) {
            Ok(_) => alone(&source, &mut dice, &mut count),
            Err(error) => {
                let error = format!("{error:#}");
                caught += usize::from(error.contains(" can be none"));
                assert!(
                    needless(&error) || error.contains(" can be none"),
                    "{error}"
                );
            }
        }
    }
    assert!(
        caught * 5 > all && count.played > all,
        "{caught}, {count:?}"
    );
}

/// A function that checks for none in all kinds of ways, and uses the same
/// values wherever it likes.
struct Daring {
    dice: Dice,
    names: Vec<&'static str>,
    lines: Vec<String>,
    made: usize,
}

impl Daring {
    fn line(&mut self, level: usize, text: &str) {
        self.lines.push(format!("{}{text}", "    ".repeat(level)));
    }

    fn question(&mut self, deep: usize) -> String {
        let name = self.dice.word(&self.names.clone());
        if deep > 0 && self.dice.once_in(2) {
            let (a, b) = (self.question(deep - 1), self.question(deep - 1));
            return match self.dice.below(5) {
                0 | 1 => format!("({a} and {b})"),
                2 | 3 => format!("({a} or {b})"),
                _ => format!("not {a}"),
            };
        }
        match self.dice.below(15) {
            0..=3 => format!("({name} == none)"),
            4..=7 => format!("({name} != none)"),
            8 => format!("(none != {name})"),
            9 => format!("({name} == {})", self.dice.word(&self.names.clone())),
            10 => format!("({name} == 1)"),
            11 | 12 => format!("({name} + 1 > 2)"),
            13 => format!(
                "(({name} ?? {}) == none)",
                self.dice.word(&self.names.clone())
            ),
            _ => "b".into(),
        }
    }

    fn steps(&mut self, level: usize, deep: usize) {
        for _ in 0..=self.dice.below(3) {
            self.step(level, deep);
        }
    }

    fn step(&mut self, level: usize, deep: usize) {
        let name = self.dice.word(&self.names.clone());
        match self.dice.below(12) {
            0..=3 if deep > 0 => {
                let question = self.question(2);
                self.line(level, &format!("if {question}:"));
                self.steps(level + 1, deep - 1);
                if self.dice.once_in(3) {
                    let question = self.question(1);
                    self.line(level, &format!("else if {question}:"));
                    self.steps(level + 1, deep - 1);
                }
                if self.dice.once_in(2) {
                    self.line(level, "else:");
                    self.steps(level + 1, deep - 1);
                }
            }
            4 | 5 => {
                let question = self.question(2);
                self.line(level, &format!("if {question}:"));
                self.line(level + 1, "return sum");
            }
            6 if deep > 0 => {
                self.made += 1;
                self.line(level, &format!("for i{} in [1, 2]:", self.made));
                self.steps(level + 1, deep - 1);
            }
            7 => {
                let value = self
                    .dice
                    .word(&["none", "1", name, "x ?? y", "two.x ?? later"]);
                self.line(level, &format!("later = {value}"));
            }
            8 => {
                let (x, y) = (
                    self.dice.word(&["none", name]),
                    self.dice.word(&["none", name]),
                );
                self.line(level, &format!("two = Two {{ x: {x}, y: {y} }}"));
            }
            9 => self.line(level, &format!("sum = plain({name})")),
            10 => {
                self.made += 1;
                let fresh = format!("kept{}", self.made);
                self.line(level, &format!("let {fresh}: Int? = {name}"));
                self.line(level, &format!("if {fresh} != none:"));
                self.line(level + 1, &format!("sum += {fresh}"));
            }
            _ => self.line(level, &format!("sum += {name}")),
        }
    }
}

/// Call it with everything there and not there. Nothing can go wrong in it but
/// a none that somebody calculates with.
#[test]
fn no_check_is_trusted_too_far() {
    let numbers = numbers();
    let (mut caught, mut fine) = (0, 0);
    for number in numbers.start * 200..numbers.end * 200 {
        let mut dice = Dice(number);
        let all = ["x", "y", "later", "pair.x", "pair.y", "two.x", "two.y"];
        let mut daring = Daring {
            names: vec![dice.word(&all), dice.word(&all)],
            dice,
            lines: vec![],
            made: 0,
        };
        daring.steps(1, 2);
        let mut source = format!(
            "app Daring\n\nstruct Two {{ x: Int?, y: Int? }}\nfn plain(n: Int) -> Int:\n    return n + 0\n\
             fn dare(x: Int?, y: Int?, b: Bool) -> Int:\n    var sum = 0\n    var later = x\n    \
             let pair = Two {{ x: y, y: x }}\n    var two = pair\n{}\n    return sum\n\npage \"Daring\":\n",
            daring.lines.join("\n")
        );
        for x in ["none", "1", "2"] {
            for y in ["none", "2"] {
                for b in ["true", "false"] {
                    source.push_str(&format!("    text \"{{dare({x}, {y}, {b})}}\"\n"));
                }
            }
        }
        let _reader = Reader(number, &source);
        let program = match compile(&source) {
            Ok(program) => program,
            Err(error) => {
                let error = format!("{error:#}");
                assert!(
                    needless(&error) || error.contains(" can be none"),
                    "{error}"
                );
                caught += usize::from(!needless(&error));
                continue;
            }
        };
        fine += 1;
        let grants = program.grants();
        let player = Player::new(program, Default::default(), grants).unwrap();
        player.play(Default::default(), "web").unwrap();
    }
    let all = (numbers.end - numbers.start) as usize * 200;
    assert!(fine * 8 > all && caught * 3 > all, "{fine}, {caught}");
}
