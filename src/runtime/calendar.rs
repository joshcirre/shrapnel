//! Dates and times as text: 2026-07-31, 14:05 and 2026-07-31T14:05:09. Each
//! has one spelling, and their order as text is their order in time. They say
//! what the calendar and the clock on the wall said, so they read the same
//! wherever somebody opens them later.
use super::halt::Quoting;
use anyhow::{Context, Result, bail, ensure};

pub const DAY: i64 = 86_400;
const YEARS: std::ops::RangeInclusive<i64> = 1..=9999;
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

/// Whether a word is a month or a day of the week, also in three letters.
pub fn names(word: &str) -> bool {
    let mut all = MONTHS.iter().chain(&WEEKDAYS);
    all.any(|name| word.eq_ignore_ascii_case(name) || word.eq_ignore_ascii_case(&name[..3]))
}

/// Days since 1 January 1970, in the calendar that everybody uses today.
pub fn days(year: i64, month: i64, day: i64) -> Option<i64> {
    let length = length(year, month)?;
    if !(1..=length).contains(&day) {
        return None;
    }
    // Years begin in March here, so a leap day comes last.
    let year = if month > 2 { year } else { year - 1 };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    Some(era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468)
}

pub fn date(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let of_era = days.rem_euclid(146_097);
    let year = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    (year + era * 400 + i64::from(month <= 2), month, day)
}

/// How many days a month has.
pub fn length(year: i64, month: i64) -> Option<i64> {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    if !YEARS.contains(&year) {
        return None;
    }
    Some(match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 28 + i64::from(leap),
        _ => return None,
    })
}

/// Monday is 1.
pub fn weekday(days: i64) -> i64 {
    (days + 3).rem_euclid(7) + 1
}

fn number(text: &str, length: usize) -> Option<i64> {
    let digits = text.len() == length && text.bytes().all(|byte| byte.is_ascii_digit());
    digits.then(|| text.parse().ok())?
}

/// Days since the start of 1970.
pub fn read_date(text: &str) -> Option<i64> {
    let mut parts = text.splitn(3, '-');
    let mut next = |length| number(parts.next()?, length);
    days(next(4)?, next(2)?, next(2)?)
}

/// Minutes since midnight.
pub fn read_time(text: &str) -> Option<i64> {
    let (hour, minute) = text.split_once(':')?;
    let below = |text, limit| number(text, 2).filter(|part| *part < limit);
    Some(below(hour, 24)? * 60 + below(minute, 60)?)
}

/// Seconds since the start of 1970 on the same wall.
pub fn read_moment(text: &str) -> Option<i64> {
    let (date, time) = text.split_once('T')?;
    let (time, second) = time.rsplit_once(':')?;
    let second = number(second, 2).filter(|second| *second < 60)?;
    Some(read_date(date)? * DAY + read_time(time)? * 60 + second)
}

const FAR: &str = "Dates go from the year 1 to the year 9999";

pub fn show_date(days: i64) -> Result<String> {
    let (year, month, day) = date(days);
    ensure!(YEARS.contains(&year), FAR);
    Ok(format!("{year:04}-{month:02}-{day:02}"))
}

/// A date or a time the way somebody types it. Nothing for any other text.
pub fn typed(text: &str) -> Option<&str> {
    if read_moment(text).is_some() {
        return Some(text.strip_suffix(":00").unwrap_or(text));
    }
    let known = read_date(text).is_some() || read_time(text).is_some();
    known.then_some(text)
}

pub fn show_time(minutes: i64) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

pub fn show_moment(seconds: i64) -> Result<String> {
    let of_day = seconds.rem_euclid(DAY);
    let date = show_date(seconds.div_euclid(DAY))?;
    Ok(format!(
        "{date}T{}:{:02}",
        show_time(of_day / 60),
        of_day % 60
    ))
}

/// The same day some months later, or the last day of a shorter month.
pub fn add_months(days: i64, count: i64) -> Result<i64> {
    let (year, month, day) = date(days);
    let months = (year * 12 + month - 1).checked_add(count).context(FAR)?;
    let (year, month) = (months.div_euclid(12), months.rem_euclid(12) + 1);
    let length = length(year, month).context(FAR)?;
    self::days(year, month, day.min(length)).context(FAR)
}

/// `due + 14`, `now() - started` and their like. A date counts in days. A
/// time of day and a moment count in minutes.
pub fn shift(value: &str, count: i64) -> Result<String> {
    if let Some(days) = read_date(value) {
        return show_date(days.checked_add(count).context(FAR)?);
    }
    if let Some(minutes) = read_time(value) {
        let sum = minutes.checked_add(count);
        let sum = sum.filter(|sum| (0..DAY / 60).contains(sum));
        let sum = sum.context("That goes past midnight. Use a DateTime to go on to another day")?;
        return Ok(show_time(sum));
    }
    let seconds = read_moment(value).context("Expected a date or a time")?;
    let sum = count.checked_mul(60).and_then(|n| seconds.checked_add(n));
    show_moment(sum.context(FAR)?)
}

pub fn between(later: &str, earlier: &str) -> Result<i64> {
    for (read, unit) in [
        (read_date as fn(&str) -> Option<i64>, 1),
        (read_time, 1),
        (read_moment, 60),
    ] {
        if let (Some(later), Some(earlier)) = (read(later), read(earlier)) {
            return Ok((later - earlier) / unit);
        }
    }
    bail!("Expected two dates or two times")
}

/// The letters of a pattern, and what stands between them.
fn tokens(pattern: &str) -> impl Iterator<Item = &str> {
    let mut rest = pattern;
    std::iter::from_fn(move || {
        let first = rest.chars().next()?;
        let run = rest.len() - rest.trim_start_matches(first).len();
        let (token, tail) = rest.split_at(run);
        rest = tail;
        Some(token)
    })
}

/// Say what is wrong with a pattern before anybody sees a page with it.
pub fn check(pattern: &str, dated: bool, timed: bool) -> Result<()> {
    const DATED: &[&str] = &[
        "YYYY", "YY", "MMMM", "MMM", "MM", "M", "DD", "D", "dddd", "ddd", "DDDD", "DDD",
    ];
    const TIMED: &[&str] = &["HH", "H", "hh", "h", "mm", "ss", "a", "A"];
    for token in tokens(pattern) {
        if !token.starts_with(char::is_alphabetic) {
            continue;
        }
        let (in_date, in_time) = (DATED.contains(&token), TIMED.contains(&token));
        ensure!(!in_date || dated, "A time has no `{token}`");
        ensure!(!in_time || timed, "A date has no `{token}`");
        ensure!(
            in_date || in_time,
            "Unknown `{token}` in a pattern. Use D DD, M MM MMM MMMM, YY YYYY, ddd dddd for a date and H HH, h hh, mm, ss, a for a time. Write other words outside of it."
        );
    }
    Ok(())
}

/// The same for a pattern to read a day with. It never leaves two readings.
pub fn check_day(pattern: &str) -> Result<()> {
    let known: Vec<_> = tokens(pattern).collect();
    for token in &known {
        ensure!(
            !matches!(*token, "MMM" | "MMMM"),
            "`read_date` reads no names of months. Write `M` for a month in digits."
        );
        ensure!(
            !matches!(*token, "HH" | "H" | "hh" | "h"),
            "`read_date` reads no time. Cut the day out first, as in `read_date(split(text, \" \")[0], \"D-M-YYYY\")`."
        );
        ensure!(
            matches!(*token, "D" | "DD" | "M" | "MM" | "YY" | "YYYY")
                || !token.starts_with(char::is_alphanumeric),
            "Unknown `{token}` in a pattern to read a day. Use D or DD, M or MM, and YYYY or YY, with anything but letters and digits between them."
        );
    }
    for one in ["D", "M", "Y"] {
        ensure!(
            known.iter().filter(|token| token.starts_with(one)).count() == 1,
            "A pattern to read a day has the day, the month and the year once, as in `D-M-YYYY`"
        );
    }
    let letters = |token: &&str| token.starts_with(char::is_alphabetic);
    for pair in known.windows(2).filter(|pair| pair.iter().all(letters)) {
        ensure!(
            !pair.contains(&"D") && !pair.contains(&"M"),
            "With nothing between them, write `DD` and `MM`, as in `YYYYMMDD`. `D` and `M` take one or two digits, so it isn't clear where they end."
        );
    }
    Ok(())
}

/// Days since the start of 1970, for a day written the way the pattern shows.
pub fn read_day(text: &str, pattern: &str) -> Option<i64> {
    let (mut year, mut month, mut day) = (0, 0, 0);
    let mut rest = text;
    for token in tokens(pattern) {
        let length = match token {
            "D" | "M" => {
                let digit = |byte: &u8| byte.is_ascii_digit();
                rest.bytes().take(2).take_while(digit).count()
            }
            "DD" | "MM" | "YY" | "YYYY" => token.len(),
            between => {
                rest = rest.strip_prefix(between)?;
                continue;
            }
        };
        let (digits, tail) = rest.split_at_checked(length)?;
        let part = number(digits, length)?;
        rest = tail;
        match token {
            "D" | "DD" => day = part,
            "M" | "MM" => month = part,
            "YY" => year = 2000 + part,
            _ => year = part,
        }
    }
    days(year, month, day).filter(|_| rest.is_empty())
}

/// Write a date or a time the way the pattern shows it.
pub fn format(value: &str, pattern: &str) -> Result<String> {
    let moment = read_moment(value);
    let date = moment.map(|seconds| seconds.div_euclid(DAY));
    let date = date.or_else(|| read_date(value));
    let of_day = moment.map(|seconds| seconds.rem_euclid(DAY));
    let of_day = of_day.or_else(|| Some(read_time(value)? * 60));
    ensure!(
        date.is_some() || of_day.is_some(),
        "Expected a date or a time"
    );
    check(pattern, date.is_some(), of_day.is_some()).map_err(|error| {
        // The pattern can be something that somebody wrote.
        Quoting("This pattern does not fit.", format!("{error:#}"))
    })?;
    let days = date.unwrap_or(0);
    let (year, month, day) = self::date(days);
    let month_name = MONTHS[month as usize - 1];
    let day_name = WEEKDAYS[weekday(days) as usize - 1];
    let of_day = of_day.unwrap_or(0);
    let (hour, minute, second) = (of_day / 3_600, of_day / 60 % 60, of_day % 60);
    let half = (hour + 11) % 12 + 1;
    let mut out = String::new();
    for token in tokens(pattern) {
        match token {
            "YYYY" => out += &format!("{year:04}"),
            "YY" => out += &format!("{:02}", year % 100),
            "MMMM" => out += month_name,
            "MMM" => out += &month_name[..3],
            "MM" => out += &format!("{month:02}"),
            "M" => out += &month.to_string(),
            "dddd" | "DDDD" => out += day_name,
            "ddd" | "DDD" => out += &day_name[..3],
            "DD" => out += &format!("{day:02}"),
            "D" => out += &day.to_string(),
            "HH" => out += &format!("{hour:02}"),
            "H" => out += &hour.to_string(),
            "hh" => out += &format!("{half:02}"),
            "h" => out += &half.to_string(),
            "mm" => out += &format!("{minute:02}"),
            "ss" => out += &format!("{second:02}"),
            "a" => out += if hour < 12 { "am" } else { "pm" },
            "A" => out += if hour < 12 { "AM" } else { "PM" },
            other => out += other,
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_day_has_one_spelling_and_the_next_weekday() {
        let first = days(1, 1, 1).unwrap();
        let last = days(9999, 12, 31).unwrap();
        let (mut year, mut month, mut day) = (1, 1, 1);
        let mut weekday_before = weekday(first - 1);
        for number in first..=last {
            assert_eq!(date(number), (year, month, day));
            assert_eq!(days(year, month, day), Some(number));
            assert_eq!(weekday(number), weekday_before % 7 + 1);
            weekday_before = weekday(number);
            day += 1;
            if day > length(year, month).unwrap() {
                (month, day) = (month + 1, 1);
            }
            if month > 12 {
                (year, month) = (year + 1, 1);
            }
        }
        assert_eq!((year, month, day), (10_000, 1, 1));
    }

    #[test]
    fn known_days() {
        assert_eq!(days(1970, 1, 1), Some(0));
        assert_eq!(weekday(0), 4);
        assert_eq!(weekday(read_date("2026-12-18").unwrap()), 5);
        assert_eq!(read_date("2000-02-29"), Some(11_016));
        assert_eq!(read_moment("2001-09-09T01:46:40"), Some(1_000_000_000));
        assert_eq!(show_moment(1_000_000_000).unwrap(), "2001-09-09T01:46:40");
        assert_eq!(show_moment(-1).unwrap(), "1969-12-31T23:59:59");
        for minutes in 0..24 * 60 {
            assert_eq!(read_time(&show_time(minutes)), Some(minutes));
        }
    }

    #[test]
    fn only_real_dates_in_one_spelling() {
        for text in [
            "",
            "2026",
            "2026-02-29",
            "1900-02-29",
            "2026-13-01",
            "2026-00-10",
            "2026-01-00",
            "2026-1-01",
            "26-01-01",
            "2026-01-01 ",
            " 2026-01-01",
            "+026-01-01",
            "2026-01-1é",
            "2026-01-01T00:00:00",
            "0000-01-01",
            "2026-01-01-01",
        ] {
            assert_eq!(read_date(text), None, "{text:?}");
        }
        for text in [
            "2026-01-01",
            "2026-01-01T24:00:00",
            "2026-01-01T00:60:00",
            "2026-01-01T00:00:60",
            "2026-01-01T00:00",
            "2026-01-01T00:00:00Z",
            "2026-01-01t00:00:00",
            "T00:00:00",
        ] {
            assert_eq!(read_moment(text), None, "{text:?}");
        }
        for text in ["", "9:30", "24:00", "09:60", "09:30:00", "09-30", "+9:30"] {
            assert_eq!(read_time(text), None, "{text:?}");
        }
        assert!(show_date(days(9999, 12, 31).unwrap() + 1).is_err());
        assert!(show_date(days(1, 1, 1).unwrap() - 1).is_err());
    }

    #[test]
    fn a_month_later_stays_in_that_month() {
        let add =
            |text, count| show_date(add_months(read_date(text).unwrap(), count).unwrap()).unwrap();
        assert_eq!(add("2026-01-31", 1), "2026-02-28");
        assert_eq!(add("2024-01-31", 1), "2024-02-29");
        assert_eq!(add("2026-01-31", -2), "2025-11-30");
        assert_eq!(add("2026-12-18", 12), "2027-12-18");
        assert!(add_months(0, i64::MAX).is_err());
        assert!(add_months(0, 12 * 9_000).is_err());
    }

    #[test]
    fn counting() {
        let shifted = |text, count| shift(text, count).unwrap();
        assert_eq!(shifted("2026-12-31", 1), "2027-01-01");
        assert_eq!(shifted("2026-03-01", -1), "2026-02-28");
        assert_eq!(shifted("09:30", 45), "10:15");
        assert_eq!(shifted("2026-12-31T23:50:09", 20), "2027-01-01T00:10:09");
        assert!(shift("23:30", 30).is_err());
        assert!(shift("00:10", -11).is_err());
        assert!(shift("9999-12-31", 1).is_err());
        assert!(shift("2026-12-31", i64::MAX).is_err());
        assert!(shift("2026-12-31T00:00:00", i64::MAX).is_err());
        assert!(shift("soon", 1).is_err());
        assert_eq!(between("2027-01-01", "2026-12-18").unwrap(), 14);
        assert_eq!(between("09:30", "10:15").unwrap(), -45);
        let (start, end) = ("2026-12-31T23:50:30", "2027-01-01T00:10:29");
        assert_eq!(between(end, start).unwrap(), 19);
        assert_eq!(between(start, end).unwrap(), -19);
        assert!(between("2027-01-01", "09:30").is_err());
    }

    #[test]
    fn patterns() {
        let shown = |value, pattern| format(value, pattern).unwrap();
        assert_eq!(shown("2026-07-05", "D MMM YYYY"), "5 Jul 2026");
        assert_eq!(shown("2026-07-05", "dddd, DD.MM.YY"), "Sunday, 05.07.26");
        assert_eq!(shown("00:00", "h:mm a"), "12:00 am");
        assert_eq!(shown("13:05", "h:mm A"), "1:05 PM");
        let moment = "2026-07-05T13:05:09";
        assert_eq!(shown(moment, "ddd D MMM, HH:mm:ss"), "Sun 5 Jul, 13:05:09");
        for (value, pattern) in [
            ("2026-07-05", "HH:mm"),
            ("13:05", "D MMM"),
            ("13:05", "EEE"),
            ("2026-07-05", "d MMM yyyy"),
            ("soon", "D"),
        ] {
            assert!(format(value, pattern).is_err(), "{value} {pattern}");
        }
    }
}
