//! Which columns of a table stand at the right. Every place that shows one
//! gets the same answer from here.
use super::Value;
use crate::runtime::calendar;

/// What a value in a column looks like.
#[derive(Clone, Copy, PartialEq)]
enum Looks {
    Number,
    /// A number and what it counts, as in 10 pieces.
    Counted,
    /// Nothing at all, or a dash where nothing is. It fits in any column.
    Blank,
    /// Two digits on both sides, as in 12:30. Next to 1:30 it is a duration,
    /// and alone it is a time of day.
    Clock,
    Words,
}

/// The places of the columns where every row has a number, an amount, a
/// percentage or nothing. One with nothing at all goes along with the columns
/// on both sides of it, as a month without any work does.
pub(super) fn right(columns: usize, rows: &[Value]) -> Vec<usize> {
    let all = |column| {
        rows.iter().fold(Looks::Blank, |all, row| {
            let found = looks(row["cells"][column].as_str().unwrap_or_default());
            // In the first column, 2 lemons is what the row is about.
            let found = match found {
                Looks::Counted if column == 0 => Looks::Words,
                Looks::Counted => Looks::Number,
                found => found,
            };
            match (all, found) {
                (Looks::Words, _) | (_, Looks::Words) => Looks::Words,
                (Looks::Number, _) | (_, Looks::Number) => Looks::Number,
                (Looks::Clock, _) | (_, Looks::Clock) => Looks::Clock,
                _ => Looks::Blank,
            }
        })
    };
    let all: Vec<_> = (0..columns).map(all).collect();
    let number = |looks: Option<&Looks>| looks == Some(&Looks::Number);
    let filled = |looks: &&Looks| **looks != Looks::Blank;
    let at_right = |column: &usize| match all[*column] {
        Looks::Blank => {
            let (before, after) = all.split_at(*column);
            number(before.iter().rfind(filled)) && number(after.iter().find(filled))
        }
        looks => looks == Looks::Number,
    };
    let mut right: Vec<_> = (0..columns).filter(at_right).collect();
    // A year for each row, say, with its amounts. The first one names the row.
    if right.len() == columns {
        right.remove(0);
    }
    right
}

fn looks(text: &str) -> Looks {
    let text = text.trim();
    if matches!(text, "" | "-" | "–" | "—") {
        return Looks::Blank;
    }
    let sign = |c: char| matches!(c, '-' | '−' | '+');
    let rest = text.strip_prefix(sign).unwrap_or(text);
    // The sign of money goes first, as in -€ 12.50, US$5 and € -12.50.
    let (money, rest) = match rest.find(|c: char| c.is_ascii_digit() || sign(c)) {
        Some(at) if at > 0 => rest.split_at(at),
        _ => ("", rest),
    };
    if !money.is_empty() && !crate::runtime::before(money.trim_end()) {
        return Looks::Words;
    }
    let rest = rest.strip_prefix(sign).unwrap_or(rest);
    let end = rest.rfind(|c: char| c.is_ascii_digit());
    let Some(end) = end else {
        return Looks::Words;
    };
    let (number, unit) = rest.split_at(end + 1);
    if !is_unit(unit.trim_start()) {
        let counted = is_number(number, text.starts_with('+')) && is_counted(unit);
        return if counted {
            Looks::Counted
        } else {
            Looks::Words
        };
    }
    if let Some((hours, minutes)) = number.split_once(':') {
        let digits = |text: &str| text.bytes().all(|c| c.is_ascii_digit());
        return match (hours.len(), minutes.len()) {
            _ if !digits(hours) || !digits(minutes) => Looks::Words,
            (1 | 3.., 2) => Looks::Number,
            (2, 2) if !hours.starts_with('0') => Looks::Clock,
            _ => Looks::Words,
        };
    }
    match is_number(number, text.starts_with('+')) {
        true => Looks::Number,
        false => Looks::Words,
    }
}

/// What comes after an amount: a percent sign, a sign of money, three capitals
/// such as EUR, or a short unit such as kg.
fn is_unit(unit: &str) -> bool {
    let letters = |least: fn(&u8) -> bool| unit.bytes().all(|c| least(&c));
    matches!(unit, "" | "%" | "‰")
        || crate::runtime::before(unit)
        || unit.len() == 3 && letters(u8::is_ascii_uppercase)
        || unit.len() < 3 && letters(u8::is_ascii_alphabetic)
}

/// One word after a space, which can end as in m². A month or a day of the week
/// makes a date of it.
fn is_counted(unit: &str) -> bool {
    let word = unit.trim_start();
    let letters = word.trim_end_matches(['²', '³']);
    word.len() < unit.len()
        && !letters.is_empty()
        && letters.chars().all(char::is_alphabetic)
        && !calendar::names(word)
}

/// Digits, in groups or with a point, also the way another country writes them.
/// A number that begins with 0 is the name of something, and so is a long one
/// with a plus, which is a phone.
fn is_number(text: &str, plus: bool) -> bool {
    let parts: Vec<_> = text
        .split([',', '.', '\'', '’', '\u{a0}', '\u{202f}'])
        .collect();
    let digits = |part: &&str| !part.is_empty() && part.bytes().all(|c| c.is_ascii_digit());
    let [first, rest @ ..] = parts.as_slice() else {
        return false;
    };
    let (_, middle) = rest.split_last().unwrap_or((first, &[]));
    parts.iter().all(digits)
        && middle.iter().all(|part| part.len() == 3)
        && (middle.is_empty() || first.len() < 4)
        && (first.len() == 1 || !first.starts_with('0'))
        && !(plus && text.len() > 8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn places(rows: &[&[&str]]) -> Vec<usize> {
        let rows: Vec<_> = rows.iter().map(|cells| json!({"cells":cells})).collect();
        right(rows[0]["cells"].as_array().unwrap().len(), &rows)
    }

    #[test]
    fn amounts_stand_at_the_right_and_names_do_not() {
        for text in [
            "0",
            "12",
            "-5",
            "−5",
            "1,250.00",
            "1.250,00",
            "1'250",
            "1\u{a0}250",
            "12.5",
            "21%",
            "21 %",
            "€ 1,250.00",
            "-€ 13.66",
            "€ -13.66",
            "$12.50",
            "US$5",
            "12.50 EUR",
            "12,50 €",
            "5 kg",
            "3 h",
            "0:30",
            "7:05",
            "112:30",
            "+3",
            " 8 ",
            "10 pieces",
            "1 piece",
            "3 days",
            "1,500 Stück",
            "2.5\u{a0}hours",
            "€ 5 each",
            "100 m²",
            "3 marches",
        ] {
            assert_eq!(places(&[&["Ana", text]]), [1], "{text}");
        }
        for text in [
            "Ana",
            "",
            "-",
            "free",
            "2026-07-31",
            "2027-068",
            "14:05",
            "09:05",
            "0612345678",
            "+31612345678",
            "06 1234 5678",
            "007",
            "1.2.3",
            "12 March",
            "12 Mar",
            "5 May",
            "2 Mon",
            "5 of 8",
            "3 small eggs",
            "10pieces",
            "9:30 sharp",
            "06 pieces",
            "3 half-days",
            "1 250",
            "A4",
            "€",
            "% 5",
            "v 2",
            "12:3",
            "1:2:3",
            "NL 5",
            "1..2",
            "5.",
        ] {
            assert_eq!(places(&[&["Ana", text]]), [0_usize; 0], "{text}");
        }
    }

    #[test]
    fn all_rows_decide_together() {
        let rows: [&[&str]; 4] = [
            &["Design", "3", "80.00", "21%", "1:30", "2"],
            &["Travel", "–", "free", "9%", "12:15", ""],
            &["2", "1.5", "5.00", "", "0:45", "14:05"],
            &["Together", "", "", "", "14:30", "—"],
        ];
        assert_eq!(places(&rows), [1, 3, 4, 5]);
        // A month without work is as empty as a date that isn't there yet.
        let rows: [&[&str]; 2] = [
            &["Ana", "", "12", "", "-", "8", "", "Note", "", "3", "-"],
            &["Bo", "", "7", "", "", "0", "", "", "", "1", ""],
        ];
        assert_eq!(places(&rows), [2, 3, 4, 5, 9]);
        // What somebody has so much of, and how much of something.
        let rows: [&[&str]; 2] = [
            &["2 lemons", "10 pieces", "3 days"],
            &["6 eggs", "100 g", "free"],
        ];
        assert_eq!(places(&rows), [1]);
        // A place in a list is a number. With nothing but numbers, the first
        // one names the row.
        assert_eq!(places(&[&["1", "Ana", "12"]]), [0, 2]);
        assert_eq!(places(&[&["2026", "12", "€ 80.00"]]), [1, 2]);
        assert_eq!(places(&[&["12"]]), [0_usize; 0]);
    }
}
