//! Write an expression the way somebody would type it, for a report to read.
use crate::{
    language::{Assignments, Builtin, Definition, Expr, Filter, Program},
    runtime::{calendar, written},
};
use serde_json::Value;

pub(super) fn spell(program: &Program, expr: &Expr) -> String {
    let say = |expr: &Expr| spell(program, expr);
    let list = |items: &[Expr]| items.iter().map(say).collect::<Vec<_>>().join(", ");
    let among = |column: Option<&String>, filters: &[Filter]| {
        let filters = filters.iter().map(|filter| condition(program, filter));
        let parts: Vec<_> = column.into_iter().cloned().chain(filters).collect();
        parts.join(", ")
    };
    let two = |a: &Expr, op: &str, b: &Expr| {
        // A chain of one kind of operator goes from left to right.
        let own = strength(expr);
        let side = |part: &Expr, least: u8| bracketed(say(part), strength(part) < least);
        format!("{} {op} {}", side(a, own), side(b, own + 1))
    };
    match expr {
        Expr::Value(value) => literal(program, value),
        Expr::Ref(name) => match name.strip_suffix(".$revision") {
            Some(row) => format!("revision({row})"),
            None => name.to_string(),
        },
        Expr::Template(parts) => format!("\"{}\"", text(program, parts)),
        Expr::Compare(a, equal, b) => two(a, if *equal { "==" } else { "!=" }, b),
        Expr::Logic(a, and, b) => two(a, if *and { "and" } else { "or" }, b),
        // This chain goes from right to left.
        Expr::Otherwise(a, b) => {
            let own = strength(expr);
            let side = |part: &Expr, least: u8| bracketed(say(part), strength(part) < least);
            format!("{} ?? {}", side(a, own + 1), side(b, own))
        }
        Expr::Binary(zero, op, value) if op == "-" && is_zero(zero) => {
            format!("-{}", bracketed(say(value), strength(value) < ATOM))
        }
        Expr::Binary(a, op, b) | Expr::Dated(a, op, b) => two(a, op, b),
        Expr::Not(value) => {
            let wide = strength(value) < ATOM || matches!(**value, Expr::Item(..));
            format!("not {}", bracketed(say(value), wide))
        }
        Expr::Call(Builtin::Sorted, args) => match args.get(1) {
            Some(Expr::Value(Value::Bool(true))) => format!("sorted({}, desc)", say(&args[0])),
            _ => format!("sorted({})", say(&args[0])),
        },
        Expr::Call(function, args) => format!("{}({})", function.name(), list(args)),
        Expr::Range(first, last) => format!("{} to {}", say(first), say(last)),
        Expr::Item(items, at) => {
            let wide = strength(items) < ATOM || matches!(**items, Expr::Not(_));
            format!("{}[{}]", bracketed(say(items), wide), say(at))
        }
        // Only a text has this, and there it is the value between the braces.
        Expr::Named(value, _) => say(value),
        Expr::Part(value, path) => {
            let wide = strength(value) < ATOM;
            format!("{}.{path}", bracketed(say(value), wide))
        }
        Expr::Invoke(name, args) => {
            let args: Vec<_> = args.iter().map(|(_, value)| say(value)).collect();
            format!("{name}({})", args.join(", "))
        }
        Expr::Record(fields) => record(program, fields),
        Expr::List(items) => format!("[{}]", list(items)),
        Expr::Len(value) => format!("len({})", say(value)),
        Expr::Grouped(value) => format!("grouped({})", say(value)),
        Expr::Join(items, between) => format!("join({}, {})", say(items), say(between)),
        Expr::ReplaceOnce(source, old, new) => {
            format!("replace_once({}, {}, {})", say(source), say(old), say(new))
        }
        Expr::Count(table, None) => format!("{table}.count()"),
        Expr::Count(table, Some((column, value))) => {
            format!("{table}.count({column}: {})", say(value))
        }
        Expr::Sum(table, column) => format!("{table}.sum({column})"),
        Expr::Among(table, column, filters) => {
            let name = if column.is_some() { "sum" } else { "count" };
            format!("{table}.{name}({})", among(column.as_ref(), filters))
        }
        Expr::Extreme(table, id, false, filters) if id == "id" && !filters.is_empty() => {
            format!("{table}.find({})", among(None, filters))
        }
        Expr::Extreme(table, column, highest, filters) => {
            let name = if *highest { "max" } else { "min" };
            format!("{table}.{name}({})", among(Some(column), filters))
        }
        Expr::Got(table, id, column) => {
            let column = column.iter().map(|column| format!(".{column}"));
            format!("{table}.get({}){}", say(id), column.collect::<String>())
        }
        Expr::Insert(table, fields) => {
            let fields = fields.iter();
            let fields = fields.map(|(name, value)| format!("{name}: {}", say(value)));
            format!("{table}.insert({})", fields.collect::<Vec<_>>().join(", "))
        }
    }
}

/// What needs no brackets anywhere.
const ATOM: u8 = 8;

/// How tightly an expression holds its parts together, as the parser has it.
fn strength(expr: &Expr) -> u8 {
    match expr {
        Expr::Logic(_, and, _) => 1 + u8::from(*and),
        Expr::Compare(..) => 3,
        Expr::Otherwise(..) => 5,
        Expr::Binary(zero, op, _) if op == "-" && is_zero(zero) => ATOM,
        Expr::Binary(_, op, _) | Expr::Dated(_, op, _) => match op.as_str() {
            "<" | "<=" | ">" | ">=" => 4,
            "+" | "-" => 6,
            _ => 7,
        },
        _ => ATOM,
    }
}

/// `-n` is stored as `0 - n`.
fn is_zero(expr: &Expr) -> bool {
    matches!(expr, Expr::Value(value) if value.as_i64() == Some(0))
}

fn bracketed(text: String, wide: bool) -> String {
    if wide { format!("({text})") } else { text }
}

/// A date, one of the names of an enum, or text that was marked as `raw`.
fn literal(program: &Program, value: &Value) -> String {
    let text = match value {
        Value::String(text) if calendar::typed(text).is_none() => text,
        value => return written(value),
    };
    let enums = program.types.iter().filter(
        |(_, definition)| matches!(definition, Definition::Enum(names) if names.contains(text)),
    );
    let enums: Vec<_> = enums.map(|(name, _)| name).collect();
    match enums[..] {
        [] => format!("raw {value}"),
        [name] => format!("{name}.{text}"),
        // Two enums have it, and this doesn't say which one it is.
        _ => text.into(),
    }
}

/// What stands between the quotes, with values between braces.
fn text(program: &Program, parts: &[Expr]) -> String {
    let parts = parts.iter().map(|part| match part {
        Expr::Value(value @ Value::String(_)) => {
            let quoted = value.to_string();
            quoted[1..quoted.len() - 1].to_owned()
        }
        // The parser writes this pattern for a moment that has none.
        Expr::Call(Builtin::Format, args) if matches!(args[1], Expr::Value(_)) => {
            format!("{{{}}}", spell(program, &args[0]))
        }
        part => format!("{{{}}}", spell(program, part)),
    });
    parts.collect()
}

fn record(program: &Program, fields: &Assignments) -> String {
    let mut types = program.types.iter();
    let name = types.find_map(|(name, definition)| match definition {
        Definition::Struct(known) => {
            let has = |(key, _): &(String, _)| fields.iter().any(|(field, _)| field == key);
            (known.len() == fields.len() && known.iter().all(has)).then_some(name)
        }
        Definition::Enum(_) => None,
    });
    let fields = fields.iter();
    let fields = fields.map(|(name, value)| format!("{name}: {}", spell(program, value)));
    let fields = fields.collect::<Vec<_>>().join(", ");
    format!("{} {{ {fields} }}", name.map_or("", String::as_str))
}

/// One condition between the brackets of `count` or `sum`.
fn condition(program: &Program, filter: &Filter) -> String {
    let value = spell(program, &filter.value);
    match filter.op.as_str() {
        "==" => format!("{}: {value}", filter.column),
        op => format!("{} {op} {value}", filter.column),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::{Step, compile};

    #[test]
    fn a_condition_reads_the_way_it_was_typed() {
        for typed in [
            "loan.due == none or loan.due >= today()",
            "loan.due != none and loan.due < 2026-07-31",
            "(a > 1 or b > 2) and not (a == b)",
            "a - (b - 1) < a * (b + 2) % 7",
            "a - b - 1 > -2",
            "-(a + b) < 0",
            "not contains(lower(loan.item), \"drill {a}\")",
            "loans.count(kind: Kind.Tool, value > 5, due < today() + 7) < 3",
            "loans.sum(value, returned: none) <= loans.sum(value)",
            "loans.count() > loans.count(value: 9)",
            "loans.max(value) ?? 0 > 5 and loans.min(due, kind: Kind.Book, value < 9) == none",
            "split(\"{a}/{b}\", \"/\")[0] != \"4\"",
            "[Size { wide: a, high: b }][0].wide > 3 and twice(a).high == 2",
            "now() > 2026-07-31T14:05 and time(a, b) < 14:05",
            "hour(now()) >= 9 and weekday(today()) != 7",
            "len([a, b, 3]) == 3",
            "(loan.due ?? loan.returned ?? today()) - 1 < today()",
            "(loan.due ?? loan.returned) ?? today() + a * 2 < today()",
            "\"{format(today(), \"D MMM\")} or {now()}\" != \"\"",
            "Kind.Book == loan.kind",
            "replace(loan.item, \" \", \"\") != raw \"a\\nb\"",
            "late(loan.due, 3)",
            "revision(loan) == revision(loan)",
            "Size { wide: a, high: b } == Size { wide: 1, high: 2 }",
        ] {
            let source = format!(
                r#"app Words

enum Kind {{ Tool, Book }}
struct Size {{ wide: Int, high: Int }}
table loans {{ id: Int, item: Text, kind: Kind, due: Date?, returned: Date?, value: Int }}

fn twice(n: Int) -> Size:
    return Size {{ wide: n, high: n * 2 }}
fn late(due: Date?, days: Int) -> Bool:
    return due != none and due + days < 2026-01-01

pub(web) spark look(id: Int, a: Int, b: Int):
    needs loans.read
    let loan = loans.get(id)
    require {typed} else "No."

page "Words":
    text "Hi"
"#
            );
            let program = compile(&source).unwrap_or_else(|error| panic!("{typed}: {error:#}"));
            let found = program.actions["look"]
                .body
                .iter()
                .find_map(|step| match step {
                    Step::Require(condition, _) => Some(spell(&program, condition)),
                    _ => None,
                });
            assert_eq!(found.unwrap(), typed);
        }
    }
}
