//! The cells of a file from a bank or a spreadsheet, or of a list that somebody
//! pasted. It has a line for each row, and a mark between two cells.
use std::iter;

/// The marks, in the order in which they count.
pub const MARKS: [char; 3] = ['\t', ';', ','];

/// What a cell holds, without the spaces and the quotes around it.
pub struct Cell<'t> {
    pub text: &'t str,
    pub quoted: bool,
}

impl Cell<'_> {
    pub fn value(&self) -> String {
        if !self.quoted {
            return self.text.to_owned();
        }
        let text = self.text.replace("\"\"", "\"");
        text.replace("\r\n", "\n").replace('\r', "\n")
    }
}

/// Each cell, and whether it is the last one of its line.
pub fn cells(text: &str) -> impl Iterator<Item = (Cell<'_>, bool)> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mark = mark(text);
    let mut rest = Some(text);
    iter::from_fn(move || {
        let (cell, end) = cell(rest?, &[mark]);
        let next = end.strip_prefix(mark);
        let last = next.is_none();
        rest = next.or_else(|| {
            let line = end.strip_prefix("\r\n");
            line.or_else(|| end.strip_prefix(['\r', '\n']))
        });
        Some((cell, last))
    })
}

/// The one that counts first of the marks in the first line that has any.
fn mark(mut text: &str) -> char {
    let mut first = MARKS.len();
    loop {
        text = cell(text, &MARKS).1;
        let Some(end) = text.chars().next() else {
            break;
        };
        // A mark and a line end are one byte.
        text = &text[1..];
        match MARKS.iter().position(|mark| *mark == end) {
            Some(place) => first = first.min(place),
            None if first < MARKS.len() => break,
            None => {}
        }
    }
    MARKS.get(first).copied().unwrap_or(',')
}

/// The cell that a text begins with, and the text from the end of that cell.
fn cell<'t>(text: &'t str, marks: &[char]) -> (Cell<'t>, &'t str) {
    let ends = |letter: char| matches!(letter, '\n' | '\r') || marks.contains(&letter);
    let space = |letter: char| letter.is_whitespace() && !ends(letter);
    let quote = text.trim_start_matches(space).strip_prefix('"');
    if let Some(inside) = quote
        && let Some(closing) = closing(inside)
        && let rest = inside[closing + 1..].trim_start_matches(space)
        && (rest.is_empty() || rest.starts_with(ends))
    {
        let text = &inside[..closing];
        return (Cell { text, quoted: true }, rest);
    }
    let (text, rest) = text.split_at(text.find(ends).unwrap_or(text.len()));
    let text = text.trim();
    (
        Cell {
            text,
            quoted: false,
        },
        rest,
    )
}

/// Where the first quote is that isn't one of two. If no cell ends there, the
/// one before it was a letter. Nothing goes on looking behind it, so a file
/// full of such quotes takes no longer.
fn closing(text: &str) -> Option<usize> {
    let mut from = 0;
    loop {
        let at = from + text[from..].find('"')?;
        if !text[at + 1..].starts_with('"') {
            return Some(at);
        }
        from = at + 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Vec<Vec<String>> {
        let (mut lines, mut line) = (vec![], vec![]);
        for (cell, last) in cells(text) {
            line.push(cell.value());
            if last {
                lines.push(std::mem::take(&mut line));
            }
        }
        lines
    }

    #[test]
    fn what_is_in_quotes_comes_back_as_it_was() {
        let mut seed = 7_usize;
        let mut roll = |most: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) % most
        };
        let parts = ["a", " ", "\"", "\"\"", ",", ";", "\t", "\n", "é"];
        for round in 0..3_000 {
            let mark = MARKS[round % 3].to_string();
            let mut cell = || (0..roll(6)).map(|_| parts[roll(parts.len())]).collect();
            let lines: Vec<Vec<String>> = (0..4).map(|_| vec![cell(), cell(), cell()]).collect();
            let quoted = |cell: &String| format!(" \"{}\" ", cell.replace('"', "\"\""));
            let line = |cells: &Vec<String>| {
                let cells: Vec<_> = cells.iter().map(quoted).collect();
                cells.join(&mark)
            };
            for end in ["\n", "\r\n", "\r"] {
                let text = lines.iter().map(line).collect::<Vec<_>>().join(end);
                assert_eq!(read(&text), lines, "{text:?}");
            }
        }
    }

    /// Going back over the rest for each of these would take minutes.
    #[test]
    fn quotes_that_never_close_take_no_time() {
        for part in [
            "\"a,", "\"a\n", "\"\"a,", "\"\"\"a,", "a\",", "\" \"", ",\"",
        ] {
            let text = part.repeat(400_000 / part.len());
            let size: usize = read(&text).iter().map(Vec::len).sum();
            assert!(size > 0, "{part:?}");
        }
    }
}
