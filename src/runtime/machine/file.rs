//! What a `save` on a page gives: a file with one table, for a spreadsheet.
use super::{limits::LARGEST, *};

const ENDING: &str = ".csv";
/// How long the name of a file gets, in bytes and with its ending.
const LONGEST: usize = 100;

/// A file that a page offers. What is in it is only there for who asked.
#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub label: String,
    pub name: String,
    pub text: Option<String>,
    /// How many steps that took, apart from the page.
    pub steps: usize,
}

/// Which files to work out while a page is drawn.
#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) enum Files {
    /// Whoever looks at the page only sees their names.
    #[default]
    None,
    /// The one with this number, counted from 1.
    One(usize),
    /// All of them, as long as that takes no more than a few pages would.
    All,
}

impl File {
    pub(super) fn new(label: String, name: &str) -> Self {
        let name = name.strip_suffix(ENDING).unwrap_or(name);
        let names = [name, &label, "file"].map(cleaned);
        let name = names.into_iter().find(|name| !name.is_empty());
        Self {
            name: name.unwrap_or_default() + ENDING,
            label,
            text: None,
            steps: 0,
        }
    }

    /// What it says, a line of the file at a time.
    #[cfg(feature = "sessions")]
    pub(crate) fn lines(&self) -> impl Iterator<Item = &str> {
        let text = self.text.as_deref().unwrap_or_default();
        text.trim_start_matches(MARK).split_terminator("\r\n")
    }
}

/// Whether every computer takes this letter in the name of a file. Some marks
/// turn the rest of a name around, so that it seems to end in something else.
pub fn fits_a_name(letter: char) -> bool {
    !letter.is_control()
        && !r#"/\:*?"<>|"#.contains(letter)
        && !matches!(letter, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Whether nobody sees this letter, so that a text can seem to begin after it.
fn unseen(letter: char) -> bool {
    letter.is_whitespace()
        || letter.is_control()
        || matches!(letter, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

/// A name without its ending, for a file on any computer. It can be empty.
fn cleaned(name: &str) -> String {
    let letters = name.chars().filter_map(|letter| match letter {
        _ if fits_a_name(letter) => Some(letter),
        _ if letter.is_whitespace() || letter.is_ascii_graphic() => Some(' '),
        _ => None,
    });
    let letters: String = letters.collect();
    let words: Vec<_> = letters.split_whitespace().collect();
    if letters.chars().all(unseen) {
        return String::new();
    }
    let ends = ['.', ' '];
    let mut name = words.join(" ").trim_matches(ends).to_owned();
    if belongs_to_windows(&name) {
        name.insert(0, '_');
    }
    name.truncate(name.floor_char_boundary(LONGEST - ENDING.len()));
    name.truncate(name.trim_end_matches(ends).len());
    name
}

/// Windows has no files that begin with one of these words and a point.
fn belongs_to_windows(name: &str) -> bool {
    let word = name.split('.').next().unwrap_or_default();
    let word = word.trim_end().to_ascii_uppercase();
    let port = word.strip_prefix("COM").or(word.strip_prefix("LPT"));
    let mut number = port.unwrap_or_default().chars();
    ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&&*word)
        || number.next().is_some_and(|it| it.is_numeric()) && number.next().is_none()
}

/// A spreadsheet takes a file for UTF-8 if it begins with this.
const MARK: char = '\u{feff}';
/// The comma in 1250,00 until that is written. This is no letter, so a function
/// that takes out commas or writes other ones leaves it where it is.
const CENTS: &str = "\u{fdd0}";

/// The text of a file, while it is written.
pub(super) struct Sheet {
    text: String,
    semicolon: bool,
}

impl Sheet {
    pub(super) fn new(semicolon: bool) -> Self {
        Self {
            text: MARK.into(),
            semicolon,
        }
    }

    pub(super) fn done(self) -> String {
        self.text
    }

    /// 1,250.00 the way a spreadsheet reads it: 1250.00, or 1250,00 between
    /// semicolons.
    pub(super) fn number(&self, text: &str) -> String {
        let text = text.replace(',', "");
        match self.semicolon {
            true => text.replace('.', CENTS),
            false => text,
        }
    }

    pub(super) fn line(&mut self, cells: &[String]) -> Result<()> {
        let between = if self.semicolon { ';' } else { ',' };
        for (at, cell) in cells.iter().enumerate() {
            if at > 0 {
                self.text.push(between);
            }
            let cell = match self.semicolon {
                true => &cell.replace(CENTS, ","),
                false => cell,
            };
            let first = if is_formula(cell) { "'" } else { "" };
            // Who reads it takes a tab or a `;` sooner for what stands between
            // the cells than a comma, and an empty line for no row.
            let alone = cells.len() == 1 && (cell.is_empty() || cell.contains(','));
            let quotes = cell.contains([between, ';', '\t', '"', '\r', '\n'])
                || cell.trim() != cell
                || alone;
            match quotes {
                true => write!(self.text, "\"{first}{}\"", cell.replace('"', "\"\""))?,
                false => write!(self.text, "{first}{cell}")?,
            }
        }
        self.text.push_str("\r\n");
        ensure!(
            self.text.len() as u64 <= LARGEST,
            "A file can have 8 MiB of text, and this one has more. Save fewer rows at once."
        );
        Ok(())
    }
}

/// Whether a spreadsheet would work this out instead of showing it. It takes a
/// `+` or a `-` in front of anything but a number for a formula, too. The
/// letters of a phone number can do no harm. Some of them look past what nobody
/// sees at the start, and take the wide letters of Japanese for the same.
fn is_formula(cell: &str) -> bool {
    let narrow = |letter| match letter {
        '！'..='～' => char::from_u32(u32::from(letter) - 0xfee0).unwrap_or(letter),
        _ => letter,
    };
    let mut rest = cell
        .chars()
        .skip_while(|&letter| unseen(letter))
        .map(narrow);
    let marks = match rest.next() {
        _ if cell.starts_with(['\t', '\r', '\n']) => return true,
        Some('=' | '@') => return true,
        Some('-') => " .,%",
        Some('+') => " .,%()-/",
        _ => return false,
    };
    !rest.all(|letter| letter.is_ascii_digit() || marks.contains(letter))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_fits_on_every_computer() {
        let long = "é".repeat(60);
        for (name, clean) in [
            ("payments-2026", "payments-2026"),
            ("Bakker & Zn. BV", "Bakker & Zn. BV"),
            ("茶 ☕️", "茶 ☕️"),
            ("../../etc/passwd", "etc passwd"),
            (r"C:\Users\me", "C Users me"),
            ("a/b", "a b"),
            ("12:30?", "12 30"),
            ("<b>\"x\"|*", "b x"),
            ("a\0b\u{7}c\u{85}d", "abc d"),
            ("two\r\nlines\tand more", "two lines and more"),
            ("gpj\u{202e}exe\u{2066}\u{200f}", "gpjexe"),
            (". .hidden. .", "hidden"),
            ("con", "_con"),
            ("Aux.backup", "_Aux.backup"),
            ("nul .x", "_nul .x"),
            ("com1", "_com1"),
            ("LPT²", "_LPT²"),
            ("com12", "com12"),
            ("console", "console"),
            ("Contact", "Contact"),
            ("...", ""),
            ("???", ""),
            ("\u{202e}", ""),
            ("\u{200b}\u{feff}", ""),
            ("\u{200b}a", "\u{200b}a"),
            (&long, &long[..96]),
            (&format!("{} . {long}", "x".repeat(94)), &"x".repeat(94)),
        ] {
            assert_eq!(cleaned(name), clean, "{name:?}");
            assert_eq!(cleaned(clean), clean, "{name:?}");
        }
        let named = |label: &str, name: &str| File::new(label.into(), name).name;
        assert_eq!(named("For Ana", "2026.csv"), "2026.csv");
        assert_eq!(named("For Ana", "?.csv"), "For Ana.csv");
        assert_eq!(named("???", ".csv"), "file.csv");
        assert_eq!(named("x", &format!("{long}.csv")).len(), LONGEST);
    }

    #[test]
    fn a_spreadsheet_shows_a_cell_and_never_runs_it() {
        for cell in [
            "=1+1",
            "@SUM(A1)",
            "\t=1",
            "\r=1",
            "\n=1",
            "+cmd|x",
            "-x",
            "- tea",
            "-1+1",
            "+A1",
            "-2-3",
            "-€ 1",
            // Some look past spaces and what nobody sees.
            " =1",
            " \u{a0} @x",
            "\u{3000}+A1",
            "\u{feff}=1",
            "\u{200b}\u{202e}-x",
            "\0=1",
            // A Japanese one takes these for the same.
            "＝1",
            "＠x",
            "＋A1",
            "－1＋1",
        ] {
            assert!(is_formula(cell), "{cell:?}");
        }
        for cell in [
            "",
            "-",
            "-4.39",
            "-1250,00",
            "- 5",
            "-5%",
            "+31 (0)20-123 45 67",
            "+3",
            "x=1",
            "'=1",
            "2026-12-20",
            "a@b.nl",
            " -4.39",
            "－５",
            " tea = 1",
            "\u{feff}",
        ] {
            assert!(!is_formula(cell), "{cell:?}");
        }
    }

    fn line(semicolon: bool, cells: &[&str]) -> String {
        let mut sheet = Sheet::new(semicolon);
        let cells: Vec<_> = cells.iter().map(|&cell| cell.to_owned()).collect();
        sheet.line(&cells).unwrap();
        sheet.done()
    }

    /// Whoever reads it has to find out what stands between the cells.
    #[test]
    fn no_cell_looks_like_two_or_like_none() {
        for semicolon in [false, true] {
            for cell in ["a;b", "a,b", "a\tb", "\u{a0}a", "a\t", "\u{2003}"] {
                let text = line(semicolon, &[cell]);
                assert_eq!(text, format!("\u{feff}\"{cell}\"\r\n"), "{cell:?}");
                if cell.contains(',') {
                    continue;
                }
                let end = if semicolon { ";b\r\n" } else { ",b\r\n" };
                let text = line(semicolon, &[cell, "b"]);
                assert_eq!(text, format!("\u{feff}\"{cell}\"{end}"), "{cell:?}");
            }
            // An empty line is no row for most of them.
            assert_eq!(line(semicolon, &[""]), "\u{feff}\"\"\r\n");
        }
    }

    #[test]
    fn quotes_only_stand_where_they_have_to() {
        let cells = [
            "a",
            "b,c",
            "d;e",
            "say \"hi\"",
            "two\nlines",
            " x",
            "",
            "=1,2",
        ];
        assert_eq!(
            line(false, &cells),
            "\u{feff}a,\"b,c\",\"d;e\",\"say \"\"hi\"\"\",\"two\nlines\",\" x\",,\"'=1,2\"\r\n"
        );
        assert_eq!(
            line(true, &cells),
            "\u{feff}a;b,c;\"d;e\";\"say \"\"hi\"\"\";\"two\nlines\";\" x\";;'=1,2\r\n"
        );
    }
}
