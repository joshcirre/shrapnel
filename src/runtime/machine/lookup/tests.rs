//! Run random programs over random rows, once with indexes and once without.
//! Nobody may be able to tell, except by what it cost.
use super::*;
use crate::language::compile;
use std::cell::Cell;

mod calls;

thread_local!(static PLAIN: Cell<bool> = const { Cell::new(false) });
pub(super) fn plain() -> bool {
    PLAIN.get()
}

/// Enough for most of them, and then the rest don't take long.
const STEPS: usize = 40_000;

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % sides
    }

    fn one_in(&mut self, sides: usize) -> bool {
        self.roll(sides) == 0
    }

    fn pick<'t>(&mut self, from: &[&'t str]) -> &'t str {
        from[self.roll(from.len())]
    }
}

const BEFORE: &str = r#"app Try

enum Kind { Tool, Book, Other }
struct Spot { shelf: Int, note: Text }

table rows {
    id: Int, n: Int, part: Int?, name: Text, kind: Kind, done: Bool
    due: Date?, at: DateTime, tags: Vec<Text>, spot: Spot
    left: Int = 2, word: Text = "a", day: Date? = 2026-01-02
}
table other {
    id: Int, n: Int, part: Int?, name: Text, kind: Kind, done: Bool
    due: Date?, at: DateTime, tags: Vec<Text>, spot: Spot
    left: Int = 2, word: Text = "a", day: Date? = 2026-01-02
}
table log { id: Int, n: Int }

fn twice(n: Int) -> Int:
    return n * 2

fn share(n: Int) -> Int:
    if n == 3:
        return 12 / (n - 3)
    return 12 / n

fn like(n: Int) -> Int:
    needs rows.read
    return rows.count(n: n)

fn late(day: Date) -> Bool:
    return day < today()

fn next(n: Int, part: Int?) -> Int:
    needs rows.read
    for x in rows where x.n >= n and x.part == part by n desc limit 2:
        if x.id != n:
            return x.id
    return rows.max(id, n: n) ?? n

fn near(n: Int, kind: Kind) -> Int:
    needs rows.read, other.read
    var found = 0
    for x in other where x.kind == kind and x.left == 2 limit n:
        found += rows.count(n: x.n, kind: kind)
    return found

fn r_split(row: rows) -> Int:
    return 12 / (row.n - 3)

fn o_split(row: other) -> Int:
    return 12 / (row.n - 3)

fn r_near(row: rows, n: Int) -> Bool:
    return row.n == n or row.due != none and late(row.due) or rows.count(n: row.n) > n

fn o_near(row: other, n: Int) -> Bool:
    needs rows.read
    return row.n == n or o_split(row) > n or rows.count(n: row.n) > n

pub(web) spark choose(id: Int):
    needs log.write
    log.insert(n: id)

component Card(n: Int, name: Text, kind: Kind):
    needs rows.read, log.read
    for x in rows where x.kind == kind and x.n == n by name limit 3:
        fact x.name "{x.left}" tone good if x.word == name
        caption "{rows.count(n: x.n)}"
    print "Print {name}":
        text "{log.count(n: n)}"
"#;

/// Writes one program. Some of them don't compile, such as those that do
/// something with a value that can be none.
struct Writer<'d> {
    dice: &'d mut Dice,
    code: String,
    names: usize,
    /// Only an action can write rows and roll dice.
    action: bool,
    /// Whether it hardly ever asks what day it is.
    timeless: bool,
    /// The rows that can be named here.
    around: Vec<String>,
}

const KINDS: usize = 8;

impl Writer<'_> {
    fn line(&mut self, depth: usize, text: &str) {
        self.code += &"    ".repeat(depth);
        self.code += text;
        self.code.push('\n');
    }

    fn column(kind: usize) -> &'static str {
        [
            "n",
            "part",
            "name",
            "kind",
            "done",
            "due",
            "at",
            "spot.shelf",
        ][kind]
    }

    /// A value of one of the types, which can be a cell of a row around it.
    fn value(&mut self, kind: usize, row: Option<&str>) -> String {
        let cell = self.around.len() > 1 || row.is_some();
        if cell && self.dice.one_in(3) {
            let of = match row.filter(|_| self.around.is_empty() || self.dice.one_in(4)) {
                Some(row) => row.to_owned(),
                None => self.around[self.dice.roll(self.around.len())].clone(),
            };
            // The same for every row of a loop, unless it is that row.
            if kind == 0 && self.dice.one_in(8) {
                return format!("{}_split({of})", &of[..1]);
            }
            // This one only fails the second or the third time around.
            if kind == 0 && self.dice.one_in(6) {
                return format!("6 / ({of}.n - 2)");
            }
            let other = match kind {
                1 => " ?? k",
                5 => " ?? today()",
                _ => "",
            };
            let other = if self.dice.one_in(3) { other } else { "" };
            return format!("{of}.{}{other}", Self::column(kind));
        }
        let own: &[&str] = match kind {
            0 | 1 | 7 => &[
                "1",
                "rows.max(n) ?? 0",
                "rows.min(part, n: v) ?? k",
                "next(v, k)",
                "near(v, q)",
                "len(l)",
                "(rows.max(due) ?? d) - d",
                "2",
                "3",
                "k",
                "v",
                "k",
                "v",
                "k + 1",
                "v - 1",
                "6 / (k - 2)",
                "6 / v",
                "twice(k)",
                "share(v)",
                "like(k)",
                "rows.count(n: v)",
                "log.count()",
                "len(w)",
                "number(\"2\")",
                "min(k, v)",
                "number(w) ?? k",
                "len(slice(w, 0, k))",
                "first(slice([v, 2], k - 2)) ?? k",
                "number(\"2\") ?? 6 / (k - 2)",
            ],
            2 => &[
                "\"a\"",
                "\"text 1\"",
                "w",
                "w",
                "w + \"\"",
                "\"{w}\"",
                "lower(w)",
                "trim(w)",
                "replace(w, \"a\", \"b\")",
                "slice(w, 0, k)",
                "last(split(w, \"\")) ?? w",
                "join(first(read_csv(w)) ?? l, \"\")",
                "first(l) ?? w",
                "join(l, \"\")",
                "slice(join(l, w), v)",
                "format(d, \"D MMM\")",
            ],
            3 => &["Kind.Tool", "Kind.Book", "q", "q"],
            4 => &["true", "false", "f", "f"],
            5 => &[
                "2026-01-01",
                "today()",
                "today() + 1",
                "d",
                "d",
                "d + k",
                "add_months(d, v)",
                "none",
                "date(2026, v, 1)",
                "rows.min(due)",
                "rows.max(due, n: v) ?? d",
            ],
            _ => &[
                "other.max(at)",
                "now()",
                "now()",
                "2026-01-01T09:00",
                "now() - 60",
            ],
        };
        let chosen = self.dice.pick(own);
        let asks = chosen.contains("today") || chosen.contains("now");
        if self.timeless && asks && !self.dice.one_in(6) {
            return own
                .last()
                .unwrap()
                .replace("now() - 60", "2026-01-01T08:00");
        }
        if self.action && matches!(kind, 0 | 1) && self.dice.one_in(12) {
            return "random(1, 3)".into();
        }
        chosen.into()
    }

    fn part(&mut self, row: &str) -> String {
        let kind = self.dice.roll(KINDS);
        let column = format!("{row}.{}", Self::column(kind));
        match self.dice.roll(16) {
            0..=6 => format!("{column} == {}", self.value(kind, Some(row))),
            7 => format!("{} == {column}", self.value(kind, Some(row))),
            8 => format!("{column} != {}", self.value(kind, Some(row))),
            9 => self
                .dice
                .pick(&["{}.done", "not {}.done"])
                .replace("{}", row),
            10 => {
                let op = self.dice.pick(&["<", "<=", ">", ">="]);
                format!("{row}.n {op} {}", self.value(0, Some(row)))
            }
            11 => {
                let op = self.dice.pick(&["<", ">="]);
                let day = self.value(5, None);
                let then = ["", "and month({}.due) == 1", "and late({}.due)"];
                let then = then[self.dice.roll(if self.timeless { 2 } else { 3 })];
                format!("{row}.due != none and {row}.due {op} {day} {then}").replace("{}", row)
            }
            12 => self
                .dice
                .pick(&[
                    "6 / {}.n == 2",
                    "twice({}.n) == 4",
                    "share({}.n) > 2",
                    "like({}.n) == k",
                    "other.count(n: {}.n) > 1",
                    "{}.n - 1 == v",
                    "{}.part ?? k == 2",
                    "{}.part ?? 6 / {}.n > 2",
                    "{}.left == v",
                    "{}.day == {}.due",
                    "{}.word == {}.name",
                    "next({}.n, {}.part) == {}.id",
                    "near({}.n, {}.kind) > 1",
                    "{}.n == (other.max(n) ?? k)",
                    "{}.n >= (rows.min(n, kind: {}.kind) ?? v)",
                    "@_split({}) > 1",
                    "@_near({}, k)",
                    "@_near({}, v)",
                ])
                .replace('@', &row[..1])
                .replace("{}", row),
            13 => self
                .dice
                .pick(&[
                    "starts_with({}.name, w)",
                    "contains({}.tags, w)",
                    "{}.tags == [\"a\"]",
                    "{}.tags == [w, \"text 2\"]",
                    "{}.spot == Spot { shelf: k, note: w }",
                    "{}.name == {}.spot.note",
                    "len({}.tags) == 1",
                    "{}.id == k",
                    "contains(l, {}.name)",
                    "slice({}.tags, 0, v) == l",
                    "{}.due ?? d == d",
                    "{}.due == rows.min(due)",
                ])
                .replace("{}", row),
            14 => format!("({} or {})", self.part(row), self.part(row)),
            _ => format!("({} and {})", self.part(row), self.part(row)),
        }
    }

    fn test(&mut self, row: &str) -> String {
        let count = 1 + self.dice.roll(4);
        let parts: Vec<_> = (0..count).map(|_| self.part(row)).collect();
        parts.join(if self.dice.one_in(12) {
            " or "
        } else {
            " and "
        })
    }

    fn filters(&mut self) -> String {
        let count = 1 + self.dice.roll(3);
        let filters: Vec<_> = (0..count)
            .map(|_| {
                let kind = self.dice.roll(KINDS - 1);
                let op = match self.dice.roll(6) {
                    0 => " !=",
                    1 if matches!(kind, 0 | 1 | 5 | 6) => " <",
                    2 if matches!(kind, 0 | 1 | 5 | 6) => " >=",
                    _ => ":",
                };
                format!("{}{op} {}", Self::column(kind), self.value(kind, None))
            })
            .collect();
        filters.join(", ")
    }

    fn table(&mut self) -> &'static str {
        self.dice.pick(&["rows", "rows", "rows", "other"])
    }

    fn say(&mut self, depth: usize, value: &str) {
        if self.action {
            self.line(depth, &format!("log.insert(n: {value})"));
        } else {
            self.line(depth, &format!("text \"{{{value}}}\""));
        }
    }

    fn steps(&mut self, depth: usize, deepest: usize) {
        for _ in 0..1 + self.dice.roll(3) {
            self.step(depth, deepest);
        }
    }

    fn step(&mut self, depth: usize, deepest: usize) {
        let table = self.table();
        if depth < deepest && self.dice.one_in(20) {
            self.names += 1;
            let (from, to) = (self.value(0, None), self.value(0, None));
            self.line(depth, &format!("for i{} in {from} to {to}:", self.names));
            return self.steps(depth + 1, deepest);
        }
        if depth < deepest && self.dice.one_in(24) {
            self.names += 1;
            let items = self
                .dice
                .pick(&["l", "split(w + \"ab\", \"\")", "slice(l, 0, v)"]);
            let name = self.names;
            self.line(depth, &format!("for t{name} in {items}:"));
            let found = format!("rows.count(name: t{name}, n: v)");
            self.say(depth + 1, &found);
            return self.steps(depth + 1, deepest);
        }
        if self.dice.one_in(6) {
            if !self.action {
                return self.part_of_page(depth, deepest);
            }
            let word = self.value(2, None);
            return self.line(depth, &format!("say {word}"));
        }
        if !self.around.is_empty() && self.dice.one_in(12) {
            let test = match self.around.last().cloned() {
                Some(row) if self.dice.one_in(2) => self.part(&row),
                _ => "v == k".into(),
            };
            self.line(depth, &format!("if {test}:"));
            let word = self.dice.pick(&["break", "continue"]);
            return self.line(depth + 1, word);
        }
        match self.dice.roll(if self.action { 12 } else { 9 }) {
            0 => {
                let filters = self.filters();
                self.say(depth, &format!("{table}.count({filters})"));
            }
            1 => {
                let total = match self.dice.roll(6) {
                    0 => format!("{table}.sum(n)"),
                    4 => format!("{table}.min(part) ?? 0"),
                    5 => format!("{table}.max(n, {}) ?? 0", self.filters()),
                    1 => format!("{table}.count(n < {})", self.value(0, None)),
                    _ => format!("{table}.sum(n, {})", self.filters()),
                };
                self.say(depth, &total);
            }
            2 => {
                let change = self.change();
                self.line(depth, change);
            }
            3 if !self.action => {
                let filters = self.filters();
                self.line(depth, "form \"Pick\" -> choose:");
                let field = format!("field id \"Row\" from {table}({filters}) show name, kind");
                self.line(depth + 1, &field);
            }
            3 => self.line(depth, "require k != 9 else \"No\""),
            4..=6 if depth < deepest => self.repeat(depth, deepest, table),
            4..=8 => {
                let of = self.around.last().cloned();
                self.say(depth, &of.map_or("v".into(), |row| format!("{row}.id")));
            }
            9 => {
                let (n, name) = (self.value(0, None), self.value(2, None));
                let row = format!(
                    "{table}.insert(n: {n}, name: {name}, kind: q, done: f, at: now(), tags: [w], spot: Spot {{ shelf: 1, note: w }})"
                );
                self.line(depth, &row);
            }
            _ => {
                let Some(row) = self.around.last().cloned() else {
                    return;
                };
                let table = if row.starts_with('r') {
                    "rows"
                } else {
                    "other"
                };
                let change = match self.dice.roll(4) {
                    0 => format!("{table}.delete({row}.id)"),
                    1 => format!("{table}.update({row}.id, n: {row}.n + 1, done: not {row}.done)"),
                    2 => format!("{table}.update({row}.id, name: w, due: d)"),
                    _ => format!("{table}.update({row}.id, kind: q, part: none)"),
                };
                self.line(depth, &change);
            }
        }
    }

    fn change(&mut self) -> &'static str {
        self.dice.pick(&[
            "v += 1",
            "v = k",
            "v = v * 2",
            "v -= len(l)",
            "l += [w]",
            "l = slice(l, 1)",
            "l = split(w, \"\")",
        ])
    }

    /// Something for the page that only the page has.
    fn part_of_page(&mut self, depth: usize, deepest: usize) {
        self.names += 1;
        let name = self.names;
        let (n, kind) = (self.value(0, None), self.value(3, None));
        let word = self.value(2, None);
        let tone = match self.dice.roll(3) {
            0 => "",
            1 => " tone danger if v > k",
            _ => " tone good if rows.count(n: v) > 1",
        };
        match self.dice.roll(8) {
            0 => self.line(depth, &format!("Card({n}, {word}, {kind})")),
            1 => self.line(depth, &format!("metric \"{name} {{v}}\" {n} unit w{tone}")),
            2 => self.line(
                depth,
                &format!("bar \"B\" from 0 to min(max({n}, 0), 10) of 10{tone}"),
            ),
            3 => self.line(depth, &format!("copy \"Copy\" {word}")),
            4 => self.line(
                depth,
                &format!("link \"To\" to \"mailto:{{{word}}}\"{tone}"),
            ),
            5 => {
                let id = self
                    .around
                    .last()
                    .map_or("k".into(), |row| format!("{row}.id"));
                let button = format!("button \"Pick\" detail {word}{tone} -> choose({id})");
                self.line(depth, &button);
            }
            at if depth < deepest => {
                let head = ["print \"Paper\":", "details w + \"!\":"][at - 6];
                self.line(depth, head);
                self.steps(depth + 1, deepest);
            }
            _ => self.line(depth, &format!("fact {word} {word}{tone}")),
        }
    }

    fn repeat(&mut self, depth: usize, deepest: usize, table: &str) {
        self.names += 1;
        let row = format!("{}{}", &table[..1], self.names);
        let mut inner = depth + 1;
        match self.dice.roll(5) {
            0 => self.line(depth, &format!("for {row} in {table}:")),
            1 | 2 => {
                let test = match self.dice.one_in(8) {
                    true => String::new(),
                    false => format!(" where {}", self.test(&row)),
                };
                let by = self.dice.pick(&[
                    "",
                    " by n",
                    " by name, n desc",
                    " by kind desc",
                    " by id desc, n",
                ]);
                let limit = self.dice.pick(&[
                    "",
                    "",
                    " limit 2",
                    " limit k + v",
                    " limit v - 1",
                    " limit 6 / (k - 2)",
                    " limit like(v)",
                ]);
                self.line(depth, &format!("for {row} in {table}{test}{by}{limit}:"));
            }
            _ => {
                let turns = self.dice.one_in(3);
                let test = match turns {
                    true => format!("{row}.n == v"),
                    false => self.test(&row),
                };
                self.line(depth, &format!("for {row} in {table}:"));
                self.line(depth + 1, &format!("if {test}:"));
                inner += 1;
                if turns {
                    let change = self.dice.pick(&["v += 1", "v = v % 3 + 1"]);
                    self.line(inner, change);
                }
            }
        }
        self.around.push(row);
        self.steps(inner, deepest.max(inner));
        if inner > depth + 1 && self.dice.one_in(6) {
            self.line(depth + 1, "else:");
            self.say(inner, "v");
        }
        if !self.action && self.dice.one_in(3) {
            self.line(inner, "row:");
            let change = self.change();
            self.line(inner + 1, change);
        }
        self.around.pop();
    }

    /// Ask a few times with another value, as a page does for every habit.
    fn body(&mut self, short: bool) {
        let start = [
            "let k = 2",
            "var v = 1",
            "let w = \"a\"",
            "let q = Kind.Book",
            "let f = true",
            "let d = 2026-01-02",
            "var l = [\"a\", \"text 2\"]",
        ];
        for line in start {
            self.line(1, line);
        }
        if short {
            // What one loop does is easily lost in a long program.
            self.line(1, "for o in other:");
            self.around.push("o".into());
            self.repeat(2, 2, "rows");
            self.around.pop();
            return;
        }
        for _ in 0..1 + self.dice.roll(2) {
            self.names += 1;
            let name = format!("o{}", self.names);
            self.line(1, &format!("for {name} in other:"));
            self.around.push(name);
            self.steps(2, 4);
            self.around.pop();
        }
        self.steps(1, 3);
    }
}

fn program(dice: &mut Dice) -> String {
    let short = dice.one_in(2);
    let timeless = !short && !dice.one_in(3);
    let mut write = |head: &str, action| {
        let mut writer = Writer {
            dice: &mut *dice,
            code: head.into(),
            names: 0,
            action,
            timeless,
            around: vec![],
        };
        writer.body(short);
        writer.code
    };
    let needs = "    needs rows.write, other.write, log.write\n";
    let spark = write(&format!("\npub(web) spark work():\n{needs}"), true);
    let needs = "    needs rows.read, other.read, log.read\n";
    let page = write(&format!("\npage \"Try\":\n{needs}"), false);
    format!("{BEFORE}{spark}{page}")
}

fn rows(dice: &mut Dice, count: usize, numbers: usize) -> Value {
    let rows = (0..count).map(|id| {
        let mut maybe = |value: Value| if dice.one_in(3) { Value::Null } else { value };
        let part = maybe(json!(id % 4));
        let due = maybe(json!(format!("2026-01-0{}", id % 4 + 1)));
        let names = ["a", "b", "A", "text 1", "text 2", ""];
        let name = dice.pick(&names);
        json!({
            "id": id * 2 + 1, "part": part, "due": due, "name": name,
            // A row with nothing to divide by is rare enough to come late.
            "n": if dice.one_in(40) { 0 } else { 1 + dice.roll(numbers) },
            "kind": dice.pick(&["Tool", "Book", "Other"]),
            "done": dice.one_in(2),
            "at": dice.pick(&["2026-01-01T09:00:00", "2026-01-01T08:00:00"]),
            "tags": if dice.one_in(2) { json!(["a"]) } else { json!([name, "text 2"]) },
            "spot": {"shelf": dice.roll(3), "note": dice.pick(&names)},
        })
    });
    rows.collect()
}

/// All that a run leaves behind, and the steps it had left.
#[derive(Debug, PartialEq)]
struct Ran {
    said: String,
    noted: String,
}

fn run(app: &Program, state: &State, action: bool, traced: bool) -> (Ran, usize, bool) {
    let trace = Trace::all(app.functions.keys().cloned().collect());
    let grants = app.grants();
    let mut machine = Machine::new(app, Cow::Borrowed(state), 2, &[], &grants, "web");
    machine.trace = traced.then_some(&trace);
    (machine.budget, machine.notes) = (STEPS, STEPS);
    let ended = if action {
        machine.capture = Capture::Journal;
        machine.action("work", &Row::new()).map(|_| ())
    } else {
        let body = &app.screen.as_ref().unwrap().body;
        let drawn = machine.block(body, &mut Locals::default());
        drawn.map(|_| ())
    };
    let indexed = machine.indexes.iter().any(|index| index.paid);
    for rows in machine.state.values().chain(state.values()) {
        assert!(rows.well_filed(), "an index is off");
    }
    let budget = machine.budget;
    let left = format!("{budget} {} {:?}", machine.notes, machine.limits);
    let shown;
    let said = match ended {
        Ok(()) => {
            let page = &machine.projection;
            let seen = (json!(page), page.daily, page.ticking, &page.decimals);
            let seen = format!("{seen:?} {} {:?}", machine.draws, machine.effects);
            let seen = format!("{seen} {:?}", machine.said);
            // An older version of this machine doesn't say who else it is for.
            let all = format!("{page:?}");
            shown = match all.rsplit_once(", apart: ") {
                Some((own, _)) => format!("{own} }}"),
                None => all,
            };
            let records = Reads::collect(machine.seen, state, &machine.state, 2);
            format!("{seen} {records:?} {}", json!(*machine.state))
        }
        Err(error) => {
            let mut halt = Halt::from(error);
            let said = format!("{halt:?}");
            halt.steps = vec![halt.steps.len()];
            shown = format!("{halt:?}");
            said
        }
    };
    if std::env::var_os("SHRAPNEL_SHOW").is_some() {
        let rows = if shown.starts_with("Halt") { "" } else { &said };
        let all = crate::digest(&(shown, rows, trace.counts())).unwrap();
        println!("{action} {traced} {left} {all}");
    }
    let noted = format!("{:?}", trace.noted());
    (Ran { said, noted }, budget, indexed)
}

/// Such as SHRAPNEL_ROUNDS=1000-9000, for more than fits in every test run.
/// With SHRAPNEL_SHOW it prints what each run came to and what it had left, to
/// compare with another version of this machine.
fn rounds() -> Option<std::ops::Range<u64>> {
    let rounds = std::env::var("SHRAPNEL_ROUNDS").ok()?;
    let (from, to) = rounds.split_once('-')?;
    Some(from.parse().ok()?..to.parse().ok()?)
}

#[test]
fn random_programs_do_the_same_with_and_without_indexes() {
    let rounds = rounds().unwrap_or(0..60);
    let (mut compiled, mut indexed, mut cheaper, mut failed, mut spent) = (0_u64, 0_u64, 0, 0, 0);
    for round in rounds.clone() {
        let mut dice = Dice(0x9e37_79b9_7f4a_7c15 ^ ((round + 1) * 0x1234_5677));
        dice.roll(2);
        let source = program(&mut dice);
        let Ok(app) = compile(&source) else { continue };
        compiled += 1;
        for size in [dice.roll(SMALL), SMALL + dice.roll(30), 60 + dice.roll(80)] {
            let (count, seed) = (dice.roll(24), dice.roll(99) as u64);
            let data =
                json!({"rows": rows(&mut dice, size, 4), "other": rows(&mut dice, count, 8)});
            let mut state = app.seed(&data.to_string()).unwrap();
            state.limited = round % 2 == 0;
            let now = "2026-01-01T09:00:00".into();
            state.clock = Some(Clock { now, seed });
            for (action, traced) in [(false, false), (false, true), (true, false), (true, true)] {
                PLAIN.set(true);
                let (plain, before, _) = run(&app, &state, action, traced);
                PLAIN.set(false);
                let (quick, after, used) = run(&app, &state, action, traced);
                let context = || format!("round {round}, {size} rows, {action} {traced}\n{source}");
                // Only a run that had too much to do can come further now.
                if plain.said.contains(halt::EXHAUSTED) {
                    spent += 1;
                    continue;
                }
                assert!(
                    plain.said == quick.said,
                    "{}\n{}\n{}",
                    context(),
                    plain.said,
                    quick.said
                );
                assert!(
                    plain.noted == quick.noted || !traced,
                    "notes of {}",
                    context()
                );
                assert!(after >= before, "{after} < {before} in {}", context());
                indexed += u64::from(used);
                cheaper += usize::from(after > before);
                failed += usize::from(plain.said.starts_with("Halt"));
            }
        }
    }
    let total = rounds.end - rounds.start;
    println!(
        "{compiled} of {total} compiled, {indexed} runs had an index, {cheaper} were cheaper, \
         {failed} failed, {spent} had too much to do"
    );
    assert!(compiled * 4 > total, "{compiled} of {total}");
    assert!(indexed > compiled && failed > 0);
}

const SMALL_APP: &str = r#"app Try

table rows { id: Int, n: Int, kind: Int, day: Date }
table log { id: Int, n: Int }

pub(web) spark work():
    needs rows.write, log.write
    BODY

page "Try":
    needs rows.read, log.read
    BODY
"#;

/// Run one of the two with 100 rows. Row 7 is the only one of kind 7, and
/// row 50 has nothing to divide by.
fn small(action: &str, page: &str, look: impl Fn(Machine<'_>, Result<()>)) {
    let [head, middle, tail] = SMALL_APP.split("BODY").collect::<Vec<_>>()[..] else {
        unreachable!()
    };
    let or = |code: &str, other: &str| if code.is_empty() { other } else { code }.trim().to_owned();
    let (spark, screen) = (or(action, "log.insert(n: 0)"), or(page, "rule"));
    let app = compile(&[head, &spark, middle, &screen, tail].concat()).unwrap();
    let rows: Vec<_> = (1..=100)
        .map(|id| {
            let kind = if id == 7 { 7 } else { id % 5 };
            json!({"id": id, "n": i32::from(id != 50), "kind": kind, "day": "2026-01-01"})
        })
        .collect();
    let mut state = app.seed(&json!({ "rows": rows }).to_string()).unwrap();
    state.clock = Some(Clock::fixed());
    let grants = app.grants();
    let mut machine = Machine::new(&app, Cow::Borrowed(&state), 2, &[], &grants, "web");
    let ended = if page.is_empty() {
        machine.capture = Capture::Journal;
        machine.action("work", &Row::new()).map(|_| ())
    } else {
        let body = &app.screen.as_ref().unwrap().body;
        let drawn = machine.block(body, &mut Locals::default());
        drawn.map(|_| ())
    };
    look(machine, ended);
}

const ASK_TWICE: &str = "\n    let a = rows.count(kind: 7)\n    let b = rows.count(kind: 7)\n";

#[test]
fn a_row_that_is_left_out_still_fails_where_it_did() {
    for (test, why) in [
        ("1 / x.n == 1 and x.kind == 7", "Division by zero"),
        (
            "x.id != 7 and x.n == 1 / (c - 1) and x.kind == 7",
            "Division by zero",
        ),
        (
            "x.day == add_months(today(), c - 1) and x.kind == 1 / (c - 1)",
            "Division by zero",
        ),
        ("x.kind == 7 and 1 / x.n == 1", ""),
        ("x.n != 0 and 1 / x.n == 1 and x.kind == 7", ""),
    ] {
        for lines in [
            format!("for x in rows where {test}:\n            text \"{{x.id}}\""),
            format!("for x in rows:\n            if {test}:\n                text \"{{x.id}}\""),
        ] {
            // The third time around is the one with an index.
            let page = format!("{ASK_TWICE}    for c in [3, 2, 1]:\n        {lines}");
            small("", &page, |machine, ended| {
                assert!(machine.indexes[0].places.is_some());
                let error = ended.map_err(|error| format!("{error:#}")).err();
                assert_eq!(error.unwrap_or_default(), why, "{test}");
            });
        }
    }
}

#[test]
fn a_lookup_reads_the_whole_table_as_far_as_a_draft_is_concerned() {
    let spark =
        "let a = rows.count(kind: 1)\n    let b = rows.count(kind: 2)\n    log.insert(n: b)";
    small(spark, "", |machine, ended| {
        ended.unwrap();
        assert!(machine.indexes[0].places.is_some());
        assert!(machine.seen["rows"].all && !machine.seen["log"].all);
    });
}

/// What a lot of them cost, after the first two.
fn cost(lookups: &str) -> usize {
    let found = Cell::new(0);
    small(
        &format!("{ASK_TWICE}    {lookups}"),
        "",
        |machine, ended| {
            ended.unwrap();
            found.set(BUDGET - machine.budget - 206);
        },
    );
    found.get()
}

#[test]
fn only_rows_that_fit_cost_anything() {
    assert_eq!(cost(""), 0);
    assert_eq!(cost("let c = rows.count(kind: 7)"), 3 + 1);
    assert_eq!(cost("let c = rows.count(kind: 8)"), 3);
    assert_eq!(cost("let c = rows.count(kind: 1)"), 3 + 20);
    // Two conditions together only need the rows of the smaller side.
    assert_eq!(cost("let c = rows.count(kind: 7, n: 1)"), 4 + 1);
    assert_eq!(cost("let c = rows.count(kind: 7, n < 2)"), 4 + 1);
    assert_eq!(cost("let c = rows.count(n < 2)"), 3 + 100);
    // Again and again, they only need the rows that fit both: 20 rows for each
    // of the first 5 turns, and 1 from then on.
    let turns = |many| {
        cost(&format!(
            "for c in 1 to {many}:\n        let d = rows.count(kind: 0, n: 0)"
        ))
    };
    assert_eq!(turns(5) - turns(4), 20 + 5);
    assert_eq!(turns(6) - turns(5), 1 + 5);
    assert_eq!(turns(60) - turns(6), 54 * 6);
    assert_eq!(cost("let c = rows.count()"), 2);
    // Without an index it takes every row, but not for every turn of a loop.
    let turns = "for c in [1, 2, 3, 4]:\n        let d = rows.sum(n)";
    assert_eq!(cost(turns), 6 + 4 + 8 + 100);
    let turns = "for c in [1, 2, 2, 1]:\n        let d = rows.count(n < c)";
    assert_eq!(cost(turns), 6 + 4 + 12 + 200);
    // A limit leaves the other rows alone.
    let some = |rest: &str| cost(&format!("for x in rows {rest}:\n        let d = x.id"));
    assert_eq!(some("limit 3"), 2 + 3 + 6);
    assert_eq!(some("by id desc limit 3"), 2 + 3 + 6);
    assert_eq!(some("by n limit 3"), 2 + 100 + 100 + 6);
    assert_eq!(some("where x.n > 0 limit 3"), 2 + 100 + 9 + 6);
    assert_eq!(some("limit 0"), 2);
    assert_eq!(some("where x.kind == 1 limit 3"), 2 + 20 + 9 + 6);
}

#[test]
fn what_is_the_same_for_every_row_is_worked_out_once() {
    let some = |test: &str| {
        cost(&format!(
            "for x in rows where {test}:\n        let d = x.id"
        ))
    };
    // It looks for one sum over every row, and not for a hundred.
    let sum = "rows.sum(n) - 92";
    assert_eq!(some(&format!("x.kind == {sum}")), 1 + 102 + 1 + 3 + 2);
    assert_eq!(some(&format!("x.id == {sum}")), 1 + 102 + 100 + 300 + 2);
    // Something short is never more work than asking for it at each row.
    assert_eq!(some("x.day == today()"), 1 + 100 + 300 + 200);
    // Only the last row gets to the second part, or no row does.
    let last = |sum: &str| some(&format!("x.id > 99 and x.n + 99 > {sum}"));
    assert_eq!(last(sum), 1 + 100 + 400 + 4 + 103 + 2);
    assert_eq!(some("x.id > 100 and x.n == 1 / 0"), 1 + 100 + 400);
    // With an index there is nobody to ask, and it still has to be a number.
    for (test, why) in [
        ("x.kind == 1 / 0", "Division by zero"),
        ("x.kind == 8 and x.n == 1 / 0", ""),
        ("x.kind == 7 and x.n == 1 / 0", "Division by zero"),
    ] {
        let page = format!("{ASK_TWICE}    for x in rows where {test}:\n        text \"{{x.id}}\"");
        small("", &page, |_, ended| {
            let error = ended.map_err(|error| format!("{error:#}")).err();
            assert_eq!(error.unwrap_or_default(), why, "{test}");
        });
    }
    small(
        "",
        "for x in log where x.n == 1 / 0:\n        text \"{x.id}\"",
        |_, ended| {
            ended.unwrap();
        },
    );
}

#[test]
fn writing_a_row_keeps_the_index_right() {
    let spark = "
    let a = rows.count(kind: 8)
    let b = rows.count(kind: 8)
    for word in split(\"a b c d e f g h i j\", \" \"):
        if rows.count(kind: 8) < 3:
            rows.insert(n: 1, kind: 8, day: today())
    rows.update(7, kind: 8)
    rows.delete(8)
    rows.update(102, kind: 9, n: 5)
    log.insert(n: rows.count(kind: 8) * 100 + rows.count(kind: 7) * 10 + rows.count(kind: 3))";
    small(spark, "", |machine, ended| {
        ended.unwrap();
        // It has 103 rows at the end. Ten times all of them would be more.
        assert_eq!(machine.state["log"][&1].fields["n"], 300 + 19);
        assert!(BUDGET - machine.budget < 500);
    });
}

#[test]
fn a_page_for_today_says_so_even_when_no_row_got_that_far() {
    let nobody = "let a = 1\n    for k in [8, 8, 8, 8]:\n        for x in rows where x.kind == k and x.day == today():\n            text \"{x.id}\"";
    small("", nobody, |machine, ended| {
        ended.unwrap();
        assert!(machine.indexes[0].places.is_some() && !machine.projection.daily);
    });
    // Kind 7 is there, but not on that day. The index on the day is empty.
    let somebody = nobody
        .replace("today()", "today() + 1")
        .replace("8, 8]", "8, 7]");
    small("", &somebody, |machine, ended| {
        ended.unwrap();
        assert!(machine.projection.daily);
    });
}

#[test]
fn totals_for_long_texts_do_not_pile_up() {
    let app = compile(
        r#"app Try

table rows { id: Int, name: Text }

pub(web) spark work():
    needs rows.write
    var text = "0123456789abcdef"
    for i in 1 to 14:
        text += text
    var all = 0
    for i in 1 to 200:
        all = rows.count(name != "{i}{text}")
    rows.insert(name: "{all}")
"#,
    )
    .unwrap();
    let rows: Vec<_> = (1..=20).map(|id| json!({"id": id, "name": ""})).collect();
    let mut state = app.seed(&json!({ "rows": rows }).to_string()).unwrap();
    for limited in [true, false] {
        state.limited = limited;
        let grants = app.grants();
        let mut machine = Machine::new(&app, Cow::Borrowed(&state), 2, &[], &grants, "web");
        let body = &app.actions["work"].body;
        // Up to the insert, which lets go of all of them.
        let mut vars = Locals::default();
        machine.block(&body[..body.len() - 1], &mut vars).unwrap();
        let held = machine.totals.keys().flat_map(|(_, values)| values);
        let held: u64 = held.map(weight).sum();
        assert_eq!(held < 9 << 20, limited, "{held}");
    }
}
