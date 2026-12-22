//! What is probably a mistake in a program that compiles. A program from before
//! keeps its meaning, so this can only be something to read.
use super::{Builtin, Location, Names, Program, bundle::ident, lex};

impl Program {
    /// Every `total // 2`, which leaves only the total. Where nothing but a
    /// value comes after the sign, it is hardly a remark for people.
    pub fn notes(&self) -> Vec<String> {
        let names = Known::of(self);
        let lines = self.source.lines().enumerate();
        let notes = lines.filter_map(|(at, line)| {
            let mut words = vec![];
            lex(&mut words, at, line, 0).ok()?;
            let end = words.last().map(|(_, word, from)| from - 1 + word.len())?;
            let remark = line[end..].trim_start();
            let after = remark.strip_prefix("//")?;
            let words: Vec<_> = words.iter().map(|word| word.1).collect();
            let mut left = vec![];
            lex(&mut left, at, after, 0).ok()?;
            let whole = names.value(&left).is_some_and(<[_]>::is_empty);
            (names.ends(&words) && whole).then(|| {
                let place = self.place(at, line[..line.len() - remark.len()].chars().count() + 1);
                format!(
                    "{place}: `{}` is a comment, so it does nothing here. One `/` divides, and rounds toward zero.",
                    remark.trim_end()
                )
            })
        });
        notes.collect()
    }

    /// A place in the whole source, as one in the file it came from.
    pub(crate) fn place(&self, at: usize, column: usize) -> Location {
        let from = self.lines.get(at);
        Location {
            file: from.map(|(file, _)| file.clone()),
            line: from.map_or(at + 1, |(_, line)| *line),
            column,
        }
    }
}

type Words<'w, 'a> = &'w [(usize, &'a str, usize)];

/// The names that a value can have somewhere in the program.
struct Known {
    values: Names,
    functions: Names,
}

impl Known {
    fn of(program: &Program) -> Self {
        let mut values = Names::new();
        for line in program.source.lines() {
            let mut words = vec![];
            let _ = lex(&mut words, 0, line, 0);
            for group in words.windows(3) {
                match [group[0].1, group[1].1] {
                    ["let" | "var" | "for", name] => values.insert(name.into()),
                    // Nothing comes after the colon of `else:`.
                    [name, ":"] if ident(name) => values.insert(name.into()),
                    _ => false,
                };
            }
        }
        let own = program.functions.keys().map(String::as_str);
        let functions = own.chain(Builtin::names()).map(str::to_owned).collect();
        Self { values, functions }
    }

    /// Whether a number or the name of a value ends a line of code.
    fn ends(&self, words: &[&str]) -> bool {
        let Some((last, before)) = words.split_last() else {
            return false;
        };
        if matches!(*last, ")" | "]") || number(last) {
            return true;
        }
        let mut name = *last;
        let mut before = before;
        while let [rest @ .., of, "."] = before {
            (name, before) = (of, rest);
        }
        self.values.contains(name)
    }

    /// What is left after a value such as `2`, `row.count + 1` or `len(names)`.
    fn value<'w, 'a>(&self, words: Words<'w, 'a>) -> Option<Words<'w, 'a>> {
        let mut rest = self.part(words)?;
        // `1-7` and `2026-07-31` are something to read.
        while let [(_, sign @ ("+" | "-" | "*" | "/" | "%"), at), next, ..] = rest
            && at + sign.len() < next.2
        {
            rest = self.part(&rest[1..])?;
        }
        Some(rest)
    }

    fn part<'w, 'a>(&self, words: Words<'w, 'a>) -> Option<Words<'w, 'a>> {
        match words {
            [(_, word, _), rest @ ..] if number(word) => Some(rest),
            [(_, "(", _), rest @ ..] => match self.value(rest)? {
                [(_, ")", _), rest @ ..] => Some(rest),
                _ => None,
            },
            [(_, word, _), (_, "(", _), rest @ ..] if self.functions.contains(*word) => {
                let mut rest = rest;
                while !matches!(rest.first(), Some((_, ")", _))) {
                    rest = self.value(rest)?;
                    if let [(_, ",", _), more @ ..] = rest {
                        rest = more;
                    }
                }
                Some(&rest[1..])
            }
            [(_, word, _), rest @ ..] if self.values.contains(*word) => {
                let mut rest = rest;
                while let [(_, ".", _), (_, field, _), more @ ..] = rest
                    && ident(field)
                {
                    rest = more;
                }
                Some(rest)
            }
            _ => None,
        }
    }
}

fn number(word: &str) -> bool {
    word.bytes().all(|c| c.is_ascii_digit())
}
