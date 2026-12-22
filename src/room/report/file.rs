//! A file that somebody chose, or a list they pasted, with other words in it.
//! Its lines, separators and quotes stay, so a program reads it the same way.
//! So do days and amounts, because they are usually what went wrong. Anything
//! else could say who somebody is or what they wrote. When in doubt, it goes.
use super::{Mask, filled};
use crate::{
    room::digest,
    runtime::{
        Row, calendar,
        csv::{Cell, MARKS, cells},
    },
};
use serde_json::Value;
use std::{collections::BTreeMap, ops::RangeInclusive};

/// What a program can take a cell apart at, if it doesn't know about quotes.
const APART: [char; 5] = ['"', '\n', MARKS[0], MARKS[1], MARKS[2]];
/// Tries before two numbers get the same other digits.
const TRIES: usize = 10_000;
/// Without RON and BOB, which are people too.
const MONEY: [&str; 36] = [
    "US$", "A$", "C$", "HK$", "R$", "AED", "AUD", "BRL", "CAD", "CHF", "CLP", "CNY", "CZK", "DKK",
    "EUR", "GBP", "HKD", "HUF", "IDR", "ILS", "INR", "ISK", "JPY", "KRW", "MXN", "MYR", "NOK",
    "NZD", "PHP", "PLN", "SEK", "SGD", "THB", "TRY", "USD", "ZAR",
];

impl Mask<'_> {
    /// Give the cells of a file their stand-ins. Do this before anything else,
    /// because the same text outside of the file gets the same one.
    pub(super) fn files(&mut self, owner: &str, args: &Row) {
        for (name, value) in args {
            if !self.real.contains(&format!("{owner}.{name}")) {
                self.files_in(value);
            }
        }
    }

    fn files_in(&mut self, value: &Value) {
        match value {
            Value::String(text) => self.file(text),
            Value::Array(items) => items.iter().for_each(|item| self.files_in(item)),
            Value::Object(fields) => fields.values().for_each(|item| self.files_in(item)),
            _ => {}
        }
    }

    fn file(&mut self, text: &str) {
        if self.own.texts.contains(text) || self.names.contains_key(text) {
            return;
        }
        let mut lines = vec![vec![]];
        for (cell, last) in cells(text) {
            lines.last_mut().expect("a line").push(cell.value());
            if last {
                lines.push(vec![]);
            }
        }
        let Some(width) = width(&lines) else { return };
        for day in days(&lines, width) {
            self.names.entry(day.into()).or_insert_with(|| day.into());
        }
        let mut file = String::with_capacity(text.len());
        let mut done = 0;
        for ((cell, _), value) in cells(text).zip(lines.iter().flatten()) {
            // It is a part of this text, so this is its place in it.
            let place = cell.text.as_ptr() as usize - text.as_ptr() as usize;
            file += &text[done..place];
            file += &instead(&cell, &self.cell(value));
            done = place + cell.text.len();
        }
        file += &text[done..];
        self.names.insert(text.into(), file);
    }

    fn cell(&mut self, text: &str) -> String {
        if let Some(known) = self.names.get(text) {
            return known.clone();
        }
        let stays = text.trim().is_empty()
            || self.own.texts.contains(text)
            || self.own.literals.contains(&text.to_lowercase())
            || is_day(text)
            || is_amount(text);
        let mask = if stays {
            text.into()
        } else if is_number(text) {
            self.digits(text)
        } else if text.contains(APART) {
            self.pieces(text)
        } else {
            return self.stand_in(text);
        };
        self.names.insert(text.into(), mask.clone());
        mask
    }

    fn pieces(&mut self, text: &str) -> String {
        let name = self.next();
        let pieces = text.split_inclusive(APART).map(|piece| {
            let words = piece.trim_matches(|c: char| c.is_whitespace() || APART.contains(&c));
            if words.is_empty() {
                return piece.into();
            }
            piece.replacen(words, &filled(&name, words.len()), 1)
        });
        pieces.collect()
    }

    /// As many other digits, with the same signs between them.
    fn digits(&mut self, text: &str) -> String {
        let real: String = text.chars().filter(char::is_ascii_digit).collect();
        let other = match self.numbers.get(&real) {
            Some(known) => known.clone(),
            None => self.other(&real),
        };
        let mut digits = other.chars();
        self.numbers.insert(real, other.clone());
        let text = text.chars().map(|c| match c {
            '0'..='9' => digits.next().unwrap_or(c),
            _ => c,
        });
        text.collect()
    }

    /// They are made without looking at the real ones, or somebody could try
    /// which number gives these. One that the program has means something to it.
    fn other(&mut self, real: &str) -> String {
        if real == "0" {
            return real.into();
        }
        let mut tries = 0;
        loop {
            self.drawn += 1;
            tries += 1;
            let hash = digest(&("digits", self.drawn)).unwrap_or_default();
            let digits = hash.bytes().cycle().take(real.len());
            let digits = digits.enumerate().map(|(place, byte)| match place {
                0 if real.starts_with('0') => '0',
                0 => char::from(b'1' + byte % 9),
                _ => char::from(b'0' + byte % 10),
            });
            let other: String = digits.collect();
            if other == real {
                continue;
            }
            let new = !self.own.texts.contains(&other) && self.given.insert(other.clone());
            if new || tries > TRIES {
                return other;
            }
        }
    }
}

/// How another text has to stand in the place of this cell.
fn instead(cell: &Cell, text: &str) -> String {
    if !cell.quoted {
        return text.into();
    }
    let mut ends = ["\r\n", "\r"].into_iter();
    let end = ends.find(|end| cell.text.contains(end)).unwrap_or("\n");
    text.replace('"', "\"\"").replace('\n', end)
}

/// How many cells most lines have, if this is a file at all.
fn width(lines: &[Vec<String>]) -> Option<usize> {
    let mut counts = BTreeMap::new();
    let full = lines
        .iter()
        .filter(|line| line.iter().any(|it| !it.is_empty()));
    for line in full.filter(|line| line.len() > 1) {
        *counts.entry(line.len()).or_insert(0) += 1;
    }
    let (width, times) = counts.into_iter().max_by_key(|(_, times)| *times)?;
    (times > 1).then_some(width)
}

/// The cells that are only days because of the column they are in.
fn days(lines: &[Vec<String>], width: usize) -> Vec<&str> {
    let mut columns = vec![vec![]; width];
    for line in lines.iter().filter(|line| line.len() == width) {
        for (cell, column) in line.iter().zip(&mut columns) {
            column.extend(unsure(cell));
        }
    }
    let columns: Vec<_> = columns.iter().map(|column| all_days(column)).collect();
    let cells = lines.iter().flat_map(|line| line.iter().zip(&columns));
    let days = cells.filter(|(cell, column)| {
        let Some((order, around)) = column else {
            return false;
        };
        let day = unsure(cell).and_then(|days| days[*order]);
        day.is_some_and(|day| around.contains(&day))
    });
    days.map(|(cell, _)| cell.as_str()).collect()
}

/// The order that makes all of these a day, and the time they are from. A line
/// with more or fewer cells can have an account number in this place, but not
/// one that looks like a day from then. Your own is the same in every line.
fn all_days(column: &[[Option<i64>; 3]]) -> Option<(usize, RangeInclusive<i64>)> {
    (0..3).find_map(|order| {
        let days: Option<Vec<_>> = column.iter().map(|days| days[order]).collect();
        let days = days?;
        let (first, last) = (days.iter().min()?, days.iter().max()?);
        (days.len() > 2 && first < last).then_some((order, first - 31..=last + 31))
    })
}

/// `20260731` can be an account, and `20-07-26` the branch of a bank. This has
/// the day if the year is first, if the day is, and if the month is. A cell
/// with other digits is no day at all, and then its column has none.
fn unsure(text: &str) -> Option<[Option<i64>; 3]> {
    if !text.contains(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let recent = |day: Option<i64>| day.filter(|day| calendar::date(*day).0 >= 1990);
    let parts: Vec<_> = text.split('-').collect();
    let whole = parts.iter().all(|part| is_digits(part));
    Some(match parts[..] {
        [all] if whole && all.len() == 8 => [
            recent(day(&all[..4], &all[4..6], &all[6..])),
            recent(day(&all[4..], &all[2..4], &all[..2])),
            recent(day(&all[4..], &all[..2], &all[2..4])),
        ],
        [a, b, year] if whole && parts.iter().all(|part| part.len() == 2) => {
            let year = format!("20{year}");
            [None, day(&year, b, a), day(&year, a, b)]
        }
        _ => [None; 3],
    })
}

fn day(year: &str, month: &str, day: &str) -> Option<i64> {
    let year = year.parse().ok().filter(|it| (1900..=2099).contains(it))?;
    calendar::days(year, month.parse().ok()?, day.parse().ok()?)
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// `31-07-2026`, `2026-07-31` or `31.07.26`, also with a time after it.
fn is_day(text: &str) -> bool {
    let mut parts = text.splitn(2, [' ', 'T']);
    let (date, time) = (parts.next().unwrap_or_default(), parts.next());
    let Some(mark) = date.chars().find(|c| "-./".contains(*c)) else {
        return false;
    };
    let parts: Vec<_> = date.split(mark).collect();
    let [a, b, c] = parts[..] else {
        return false;
    };
    let whole = parts.iter().all(|part| is_digits(part));
    let known = match (a.len(), b.len(), c.len()) {
        (4, 1..=2, 1..=2) => day(a, b, c).is_some(),
        (1..=2, 1..=2, 4) => day(c, b, a).or(day(c, a, b)).is_some(),
        // Only its column can tell.
        (2, 2, 2) if mark == '-' && time.is_none() => false,
        (1..=2, 1..=2, 2) => {
            let year = format!("20{c}");
            day(&year, b, a).or(day(&year, a, b)).is_some()
        }
        _ => false,
    };
    whole && known && time.is_none_or(is_time)
}

/// `14:05`, `2:05:09 PM`, or what a program writes, such as `14:05:09.120Z` or
/// `14:05:09+02:00`.
fn is_time(text: &str) -> bool {
    let mut ends = ["Z", "AM", "PM", "am", "pm"].iter();
    let text = ends.find_map(|end| text.strip_suffix(end)).unwrap_or(text);
    let (text, zone) = text.split_once(['+', '-']).unwrap_or((text, "00"));
    let text = text.trim_end();
    let (text, rest) = text.split_once('.').unwrap_or((text, "0"));
    let parts: Vec<_> = text.split(':').collect();
    let below = |part: &str, limit| {
        let short = is_digits(part) && part.len() <= 2;
        short && part.parse::<u8>().is_ok_and(|n| n < limit)
    };
    is_zone(zone)
        && matches!(parts.len(), 2 | 3)
        && below(parts[0], 24)
        && parts[1..].iter().all(|part| below(part, 60))
        && is_digits(rest)
        && rest.len() <= 6
}

/// `02:00`, `0530` or `02`. No other minutes exist.
fn is_zone(text: &str) -> bool {
    let text = text.replace(':', "");
    let (hour, minute) = text.split_at_checked(2).unwrap_or_default();
    is_digits(hour) && hour <= "14" && ["", "00", "30", "45"].contains(&minute)
}

/// Without its sign, and without the euros or dollars that it is in.
fn unsigned(text: &str) -> Option<&str> {
    let (mut signs, mut units) = (0, 0);
    let mut rest = text.trim();
    let sign = ['-', '+', '−'];
    let symbol = |c| matches!(c, '$' | '£' | '¥' | '฿' | '\u{20a0}'..='\u{20cf}');
    loop {
        let codes = MONEY.iter();
        let mut codes = codes.map(|code| rest.strip_prefix(code).or(rest.strip_suffix(code)));
        let less = codes.find_map(|less| less);
        let less = less.or(rest.strip_prefix(symbol).or(rest.strip_suffix(symbol)));
        if let Some(less) = less {
            units += 1;
            rest = less.trim();
        } else if let Some(less) = rest.strip_prefix(sign).or(rest.strip_suffix(sign)) {
            signs += 1;
            rest = less.trim();
        } else {
            return (signs < 2 && units < 2).then_some(rest);
        }
    }
}

/// `-1.247,41`, `1,247.41` or `€ 12,5`. A spreadsheet can write an account as
/// 12345678.0 or 1,234,567,890.00, so one with that many digits is in doubt.
fn is_amount(text: &str) -> bool {
    let Some(text) = unsigned(text) else {
        return false;
    };
    let Some((whole, cents)) = text.rsplit_once(['.', ',']) else {
        return false;
    };
    let mut parts = whole.split(|c: char| !c.is_ascii_digit());
    let first = parts.next().unwrap_or_default().len();
    let mut marks = whole.chars().filter(|c| !c.is_ascii_digit());
    let mark = marks.next();
    let grouped = match mark {
        None => true,
        Some(mark) => {
            (mark.is_whitespace() || ".,'’".contains(mark))
                && !text[whole.len()..].starts_with(mark)
                && marks.all(|other| other == mark)
                && (1..=3).contains(&first)
                && parts.all(|part| part.len() == 3)
        }
    };
    let round = mark.is_none() && cents.bytes().all(|byte| byte == b'0');
    let digits = whole.bytes().filter(u8::is_ascii_digit).count();
    let most = match whole.starts_with('0') {
        true => 1,
        // 1012.0 is a place or a number that a program made a fraction of.
        false if round => cents.len() + 2,
        false => 7,
    };
    grouped && is_digits(cents) && cents.len() <= 2 && digits <= most
}

/// Any other number, such as `1.234`, `+31 6 12345678` or `€ 50`.
fn is_number(text: &str) -> bool {
    let inside = |c: char| c.is_ascii_digit() || c.is_whitespace() || ".,'’".contains(c);
    unsigned(text).is_some_and(|text| {
        let ends = |c: char| c.is_ascii_digit();
        text.starts_with(ends) && text.ends_with(ends) && text.chars().all(inside)
    })
}

#[cfg(test)]
mod tests {
    use super::super::{App, Own};
    use super::*;
    use crate::language::{Names, compile};

    const APP: &str = "app Bank\n\npage \"Bank\":\n    text \"Out\"\n";

    /// What a report has for this file, and for each text in it elsewhere.
    fn sent<'a>(file: &str, more: &[&'a str]) -> (String, BTreeMap<&'a str, String>) {
        let program = compile(APP).unwrap();
        let (rows, grants) = (program.seed("{}").unwrap(), program.grants());
        let app = App::new(program, rows, grants).unwrap();
        let (mut own, none) = (Own::default(), Names::new());
        own.texts.insert("Out".into());
        own.literals.insert("amount".into());
        own.texts.extend((1..=7).map(|kind| kind.to_string()));
        let mut mask = Mask::new(&app, &own, &none);
        mask.files("add", &Row::from([("list".into(), file.into())]));
        let file = mask.stand_in(file);
        let more = more.iter().map(|text| (*text, mask.stand_in(text)));
        (file, more.collect())
    }

    /// One cell with an ordinary line around it.
    fn cell(text: &str) -> String {
        let quoted = format!("\"{}\"", text.replace('"', "\"\""));
        let (file, _) = sent(&format!("a;b;c\n1;{quoted};1\n"), &[]);
        let line = file.lines().nth(1).unwrap();
        line[2..line.len() - 2].trim_matches('"').into()
    }

    #[test]
    fn days_and_amounts_stay_and_the_rest_goes() {
        for stays in [
            "31-07-2026",
            "2026-07-31",
            "31.07.26",
            "7/3/2026",
            "07/31/2026",
            "7-3-26",
            "2026-10-19 19:41:44",
            "2026-10-19T19:41:44.120Z",
            "31-07-2026 9:05",
            "31-07-26 09:05",
            "7/31/2026 2:05 PM",
            "7/31/2026 2:05:09pm",
            "2026-07-31T14:05:09+02:00",
            "2026-07-31 14:05 -0330",
            "7,21",
            "-7,21",
            "1.247,41",
            "+1,247.41",
            "12,5",
            "0,00",
            ",50",
            "12,50-",
            "−3.04",
            "€ 1.250,00",
            "-€3.04",
            "$12.50",
            "US$ 12.50",
            "12,50 US$",
            "24-12-1983",
            "12,50 EUR",
            "USD -4.39",
            "1 234,50",
            "1'234.50",
            "9999.00",
            "950.0",
            "1234567.89",
            "1,000,000.00",
            "Out",
            "Amount",
            "0",
        ] {
            assert_eq!(cell(stays), stays);
        }
        for goes in [
            "NL91 ABNA 0417 1643 00",
            "NL91ABNA0417164300",
            "4111 1111 1111 1111",
            "4111111111111111",
            "4111-1111-1111-1111",
            "+31 6 12345678",
            "06-12345678",
            "0612345678",
            "(020) 123-4567",
            "12345678",
            "20261025",
            "20-12-34",
            "123456",
            "1234",
            "007",
            "1.234",
            "1,234",
            "1.234.567",
            // How a spreadsheet writes an account, a phone or a place.
            "612345678.0",
            "12345678.00",
            "94107.0",
            "1012.0",
            "31,612,345,678.00",
            "0612.34",
            "52.3702",
            "123-45-6789",
            "311290-1234",
            "85.07.30-033.28",
            "12.345.678-9",
            "1234.56.78901",
            "31-02-2026",
            "31-07-1826",
            "2026-07-31 99:00",
            "2026-07-31 14:05 -4821",
            "2026-07-31 14:05 +31612345678",
            "2026-07-31 14:05 +0201",
            "2026-07-31 Ann",
            "Ann 2026-07-31",
            "14:05",
            "12/26",
            "12%",
            "BOB 12.50",
            "JAN 12.50",
            "€€ 12.50",
            "12.50 for Ann",
            "--5.00",
            "Bakker Jansen",
            "ann@example.com",
            "Kerkstraat 12",
            "1234 AB",
            "1012 AB Utrecht",
            "Out Ann",
        ] {
            let now = cell(goes);
            assert!(now != goes, "{goes} stays");
            for part in goes
                .split(|c: char| !c.is_alphanumeric())
                .filter(|it| it.len() > 2)
            {
                assert!(!now.contains(part), "{part} of {goes} is in {now}");
            }
            // A number stays one of the same size, and a word is a stand-in.
            let digits = |text: &str| text.bytes().filter(u8::is_ascii_digit).count();
            let zero = |text: &str| text.trim_start_matches(['+', '€', ' ']).starts_with('0');
            let known = (digits(&now), zero(&now)) == (digits(goes), zero(goes));
            assert_eq!(known, is_number(goes), "{goes} is {now}");
            assert_eq!(!known, now.starts_with("text "), "{goes} is {now}");
        }
    }

    #[test]
    fn eight_digits_are_days_if_the_whole_column_is() {
        let column = |cells: &[&str]| {
            let lines = cells.iter().map(|cell| format!("{cell},\"a, b\",x\n"));
            let (file, _) = sent(
                &format!("Day,Name,Note\n{}", lines.collect::<String>()),
                &[],
            );
            let now = file.lines().skip(1).zip(cells);
            now.map(|(line, cell)| line.starts_with(&format!("{cell},")))
                .collect::<Vec<_>>()
        };
        let all = |cells: &[&str]| {
            let stays = column(cells);
            assert!(
                stays.iter().all(|it| *it == stays[0]),
                "{cells:?}: {stays:?}"
            );
            stays[0]
        };
        assert!(all(&["20261025", "20261019", "20260924"]));
        assert!(all(&["25102026", "19102026", "24092026"]));
        assert!(all(&["25-10-26", "19-10-26", "24-09-26"]));
        for doubt in [
            &["20261025", "20261019"][..],
            &["20261025", "20261019", "20261340"],
            &["20261025", "20261019", "20260924", "1234567"],
            &["20261025", "20261019", "20260924", "12 34 56 78"],
            &["20261025", "20261019", "20260924", "REF 9912"],
            &["20261025", "25102026", "19102026"],
            &["19871025", "19871019", "19870924"],
            &["25-10-26", "19-10-26", "40-47-84"],
            // Somebody's own account, in every line.
            &["20121990", "20121990", "20121990"],
            &["20-12-34", "20-12-34", "20-12-34"],
        ] {
            assert!(!all(doubt), "{doubt:?}");
        }

        // A line that isn't whole is often why it fails. One above the names of
        // the columns can have an account in it.
        let days = "20261025;Ann;1,00\n20261019;Bo;2,00\n20260924;Cy;3,00\n";
        let (file, _) = sent(&format!("20121990\n20121991;Ann\n{days}20260920;Di\n"), &[]);
        assert!(file.contains("\n20260920;text"), "{file}");
        assert!(!file.contains("2012199"), "{file}");
    }

    #[test]
    fn the_same_text_has_the_same_stand_in_everywhere() {
        let file = "\u{feff}Name;Account;Note\r\n\
            \"Fiets; Kees\";12345678; \"a \"\"b\"\"\r\nc\" \r\n\r\n;;\r\n\
            CAFE \"DE KROON\";\"12345678\";\"Ann \n\
            Ann;12.345.678;ann";
        let texts = [
            "Fiets; Kees",
            "a \"b\"\nc",
            "12345678",
            "12.345.678",
            "Ann",
            "ann",
            "Bo",
        ];
        let (now, more) = sent(file, &texts);
        let number = &more["12345678"];
        assert_eq!(
            now,
            format!(
                "\u{feff}text 1;text 2;text 3\r\n\
                \"text 4; text 4\";{number}; \"text 5 \"\"text 5\"\"\r\ntext 5\" \r\n\r\n;;\r\n\
                text 6 \"text 6\";\"{number}\";\"text 7 \n\
                text 8;{};text 9 (text 8 with other capitals or spaces)",
                more["12.345.678"]
            )
        );
        assert_eq!(more["12.345.678"].replace('.', ""), *number);
        assert_eq!(more["Fiets; Kees"], "text 4; text 4");
        assert_eq!(more["a \"b\"\nc"], "text 5 \"text 5\"\ntext 5");
        assert_eq!(more["Ann"], "text 8");
        assert_eq!(more["Bo"], "text 10");
    }

    /// Or a program would take one kind of payment for another.
    #[test]
    fn no_number_becomes_one_that_the_program_has() {
        let (file, _) = sent("Kind;Name\n9;a\n1;b\n10;c\n", &[]);
        assert!(
            file.contains("\n8;text") && file.contains("\n1;text"),
            "{file}"
        );
    }

    #[test]
    fn only_a_file_keeps_its_lines() {
        for text in [
            "Dear Ann,",
            "One\nTwo\nThree",
            "a;b\nc",
            "a,b\n\n;;;",
            "\"a\nb\",\"c\nd\"",
            "",
        ] {
            assert_eq!(sent(text, &[]).0, "text 1", "{text}");
        }
    }

    /// Whatever somebody wrote, a program finds as many lines and cells, with
    /// the stand-in of what it found before, and nothing that they wrote.
    #[test]
    fn a_made_up_file_keeps_its_cells_and_loses_its_words() {
        let parts = [
            "Quokka",
            "Zebra",
            "4155550123",
            "NL91ABNA0417",
            "\"",
            "\"\"",
            "\"",
            ";",
            ";",
            ",",
            "\t",
            "\n",
            "\n",
            "\r\n",
            "\r",
            " ",
            "\u{a0}",
            "12,50",
            "31-07-2026",
            "Wombat 77",
            "é",
        ];
        let mut seed = 7_u64;
        let mut roll = |below: usize| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % below
        };
        let mut files = 0;
        for _ in 0..6_000 {
            let file: String = (0..5 + roll(40))
                .map(|_| parts[roll(parts.len())])
                .collect();
            let read = |file: &str| -> Vec<(String, bool)> {
                cells(file)
                    .map(|(cell, last)| (cell.value(), last))
                    .collect()
            };
            let found = read(&file);
            let texts = found.iter().map(|(text, _)| text.as_str());
            let texts: Vec<_> = texts.filter(|text| !text.is_empty()).collect();
            let (now, more) = sent(&file, &texts);
            for word in ["Quokka", "Zebra", "Wombat", "4155550123", "NL9", "é"] {
                assert!(!now.contains(word), "{word} of {file:?} is in {now:?}");
            }
            if !now.contains('\n') && !now.contains('\r') {
                continue;
            }
            files += 1;
            let instead = |text: &String| more.get(text.as_str()).cloned().unwrap_or_default();
            let expected = found.iter().map(|(text, last)| (instead(text), *last));
            assert_eq!(
                read(&now),
                expected.collect::<Vec<_>>(),
                "{file:?} is {now:?}"
            );
        }
        assert!(files > 1_500, "{files}");
    }
}
