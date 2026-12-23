//! What somebody can type into a field, and what the page would send for it.
//! This follows src/player/fields.js and src/player/files.js, with their words.
use super::find::{self, quoted};
use serde_json::{Value, json};
use shrapnel::runtime::decimal;
use std::{fs, path::Path, rc::Rc};

/// One of the words in a list, and what the control has for it.
pub struct Word {
    pub text: String,
    pub value: String,
}

/// What the page knows about a field.
#[derive(Clone)]
pub struct Field {
    pub name: String,
    pub label: String,
    pub kind: String,
    pub optional: bool,
    pub decimals: Option<u32>,
    pub lines: bool,
    /// The endings of the files that it takes.
    pub file: Vec<String>,
    default: Value,
    /// What there is to pick from.
    pub words: Option<Rc<Vec<Word>>>,
    /// Whether those are rows of a table.
    rows: bool,
    /// Texts that were there before. Another one is fine too.
    pub known: Option<Rc<Vec<Word>>>,
}

type Said<T> = Result<T, String>;

const SAFE: i64 = (1 << 53) - 1;
const SPREADSHEETS: [&str; 6] = ["xls", "xlsx", "xlsm", "xlsb", "ods", "numbers"];

impl Field {
    /// `lists` are the ones that several forms share.
    pub fn new(field: &Value, lists: &mut Lists) -> Self {
        let text = |key: &str| field[key].as_str().unwrap_or_default().to_owned();
        let kind = text("kind");
        let rows = !field["choices"].is_null();
        let words = match &*kind {
            _ if rows => Some(lists.rows(&field["choices"])),
            "Bool" => Some(words([("Yes", "true"), ("No", "false")].into_iter())),
            "Enum" => {
                let options = field["options"].as_array().into_iter().flatten();
                let options = options.filter_map(Value::as_str);
                let named = options.map(|word| match field["names"][word].as_str() {
                    Some(name) => (name.to_owned(), word),
                    None => (apart(word), word),
                });
                Some(words(named))
            }
            _ => None,
        };
        let file = field["file"].as_array().into_iter().flatten();
        Self {
            name: text("name"),
            label: text("label"),
            optional: field["optional"] == true,
            decimals: digits_of(field),
            lines: !field["lines"].is_null(),
            file: file.filter_map(Value::as_str).map(str::to_owned).collect(),
            default: field["default"].clone(),
            kind,
            words,
            rows,
            known: (!field["suggest"].is_null()).then(|| lists.rows(&field["suggest"])),
        }
    }

    /// What the control has before anybody touches it.
    pub fn first(&self) -> String {
        match &self.default {
            Value::Null => String::new(),
            Value::String(text) if self.kind == "DateTime" => {
                text.strip_suffix(":00").unwrap_or(text).to_owned()
            }
            Value::String(text) => text.clone(),
            Value::Number(number) => match (self.decimals, number.as_i64()) {
                (Some(digits), Some(number)) => decimal(number, digits).replace(',', ""),
                _ => number.to_string(),
            },
            other => other.to_string(),
        }
    }

    /// What the control has once somebody filled in this. An error is for what
    /// nobody can do there.
    pub fn fill(&self, text: &str, room: usize) -> Said<String> {
        let label = &self.label;
        if text.is_empty() {
            return Ok(String::new());
        }
        if let Some(words) = &self.words {
            return self.pick(words, text);
        }
        if self.kind == "Text" {
            if let Some(text) = text.strip_prefix("@@") {
                return Ok(format!("@{text}"));
            }
            if let Some(path) = text.strip_prefix('@') {
                return self.open(Path::new(path), room);
            }
            if !self.file.is_empty() && !self.lines {
                return Err(format!(
                    "{} takes a file. Write `fill {label}: @FILE.{}`.",
                    quoted(label),
                    self.file[0]
                ));
            }
            return Ok(text.to_owned());
        }
        if ["Date", "Time", "DateTime"].contains(&&*self.kind) {
            // The control only holds what is one.
            return match read_moment(&self.kind, text.trim()) {
                Ok(Some(moment)) => {
                    let short = moment.strip_suffix(":00").filter(|_| self.kind != "Time");
                    Ok(short.unwrap_or(&moment).to_owned())
                }
                Ok(None) => {
                    let mut said = format!("{} takes {}.", quoted(label), self.sample());
                    if self.optional {
                        said += &format!(" To leave it empty, write `fill {label}:`.");
                    }
                    Err(said)
                }
                Err(said) => Err(said),
            };
        }
        Ok(text.to_owned())
    }

    fn pick(&self, words: &[Word], text: &str) -> Said<String> {
        let label = &self.label;
        let by_number = text.strip_prefix('#').filter(|_| self.rows);
        let exact = |word: &&Word| {
            by_number.is_some_and(|id| id == word.value) || !self.rows && word.value == text
        };
        if let Some(word) = words.iter().find(exact) {
            return Ok(word.value.clone());
        }
        if words.is_empty() {
            return Err(format!(
                "There is nothing to choose for {} yet.",
                quoted(label)
            ));
        }
        let names: Vec<_> = words.iter().map(|word| &*word.text).collect();
        let found = find::named(&names, text);
        match *found {
            [one] => Ok(words[one].value.clone()),
            [] => Err(format!(
                "{} has no {} to choose. {}",
                quoted(label),
                quoted(text),
                find::closest(text, names.into_iter())
            )),
            _ => {
                let some = found.iter().map(|at| &words[*at]);
                let some = some.map(|word| match self.rows {
                    true => format!("{} (#{})", quoted(&word.text), word.value),
                    false => quoted(&word.text),
                });
                let hint = if self.rows {
                    let first = &words[found[0]].value;
                    format!(" Write more of it, or its number, as in `fill {label}: #{first}`.")
                } else {
                    String::new()
                };
                Err(format!(
                    "{} has {} that begin with {}: {}.{hint}",
                    quoted(label),
                    found.len(),
                    quoted(text),
                    shrapnel::room::few(some.collect(), 6)
                ))
            }
        }
    }

    /// The text of a file, as the page would read it.
    fn open(&self, path: &Path, room: usize) -> Said<String> {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let name = format!("“{name}”");
        let ending = path.extension().unwrap_or_default().to_string_lossy();
        let ending = ending.to_lowercase();
        let kinds: Vec<_> = self
            .file
            .iter()
            .map(|ending| format!(".{ending}"))
            .collect();
        let kinds = match kinds.split_last() {
            Some((last, [])) => last.clone(),
            Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
            None => "CSV".into(),
        };
        let csv = self.file.is_empty() || self.file.iter().any(|ending| ending == "csv");
        let instead = format!(
            "{name} is a spreadsheet. Open it, save it as {}, and choose that file.",
            if csv { "CSV" } else { &kinds }
        );
        if SPREADSHEETS.contains(&&*ending) {
            return Err(instead);
        }
        if path.is_dir() {
            return Err(format!("{name} is a folder. Choose a file in it."));
        }
        if !self.file.is_empty() && !self.file.contains(&ending) {
            return Err(format!(
                "Choose a file that ends in {kinds}. {name} doesn’t."
            ));
        }
        let bytes = fs::read(path).map_err(|_| {
            let or = "For a text that begins with @, write @@.";
            format!("Cannot read {}. {or}", path.display())
        })?;
        if [&b"PK\x03\x04"[..], b"\xd0\xcf\x11\xe0"]
            .iter()
            .any(|start| bytes.starts_with(start))
        {
            return Err(instead);
        }
        let text = decode(&bytes).replace("\r\n", "\n").replace('\r', "\n");
        if text.contains('\0') {
            return Err(format!("There is no text in {name}. Choose another file."));
        }
        if text.trim().is_empty() {
            return Err(format!("{name} is empty. Choose another file."));
        }
        let sent = json!(text).to_string().len();
        if sent > room {
            return Err(format!(
                "{name} has {} KB, and about {} KB fits. Split it, for example by month, and send one part at a time.",
                text.len().div_ceil(1000),
                (text.len() * room / sent / 10_000 * 10).min(500)
            ));
        }
        Ok(text)
    }

    /// The value that the page sends for what the control has, or what it says
    /// instead.
    pub fn read(&self, text: &str) -> Said<Value> {
        let about = format!(" for “{}”", self.label);
        if text.trim().is_empty() {
            if self.optional {
                let empty = self.kind == "Text";
                return Ok(if empty { json!("") } else { Value::Null });
            }
            let sample = self.sample();
            let sample = sample.split_once(',').map_or("", |(_, sample)| sample);
            return Err(match &*self.kind {
                _ if self.rows && self.words.as_ref().is_some_and(|words| words.is_empty()) => {
                    format!("There is nothing to choose{about} yet.")
                }
                _ if self.rows => format!("Choose one of the list{about}."),
                "Enum" => format!("Choose a listed option{about}."),
                "Bool" => format!("Choose yes or no{about}."),
                "Int" if self.decimals.is_some() => format!("Enter an amount{about},{sample}."),
                "Int" => format!("Enter a whole number{about}."),
                "Date" => format!("Enter a date{about},{sample}."),
                "Time" => format!("Enter a time{about},{sample}."),
                "DateTime" => format!("Enter a date and a time{about},{sample}."),
                _ if !self.file.is_empty() && !self.lines => format!("Choose a file{about}."),
                _ => format!("Enter text{about}."),
            });
        }
        if let Some(digits) = self.decimals {
            return Ok(json!(read_amount(text, digits as usize)?));
        }
        match &*self.kind {
            "Bool" => Ok(json!(text == "true")),
            // A row is known by its number.
            "Int" => match read_whole(text) {
                Some(value) => Ok(json!(value)),
                None => Err(format!("Enter a whole number{about}.")),
            },
            "Date" | "Time" | "DateTime" => match read_moment(&self.kind, text)? {
                Some(moment) => Ok(json!(moment)),
                None => Err(format!("Enter {}.", self.sample())),
            },
            _ => Ok(json!(text)),
        }
    }

    /// `a date, such as 2026-07-31`
    fn sample(&self) -> String {
        match &*self.kind {
            "Date" => "a date, such as 2026-07-31".into(),
            "Time" => "a time, such as 14:05".into(),
            "DateTime" => "a date and a time, such as 2026-07-31 14:05".into(),
            _ => format!(
                "an amount, such as {}",
                sample(self.decimals.unwrap_or(2) as usize, "12")
            ),
        }
    }

    /// What people read in the control.
    pub fn reads(&self, text: &str) -> String {
        if !self.file.is_empty() && !self.lines && !text.is_empty() {
            return length(text);
        }
        if let Some(words) = &self.words {
            return match words.iter().find(|word| word.value == text) {
                Some(word) => word.text.clone(),
                None if text.is_empty() => String::new(),
                None => format!("#{text}, which is no longer in the list"),
            };
        }
        if let Some(digits) = self.decimals
            && let Ok(value) = read_amount(text, digits as usize)
        {
            return decimal(value, digits).replace(',', "");
        }
        match &*self.kind {
            "Int" => read_whole(text).map_or(text.to_owned(), |value| value.to_string()),
            "DateTime" => text.replacen('T', " ", 1),
            _ => text.to_owned(),
        }
    }
}

/// How many digits an amount has after the point.
pub fn digits_of(part: &Value) -> Option<u32> {
    let digits = part["decimals"].as_u64().map(|digits| digits as u32);
    digits.filter(|digits| *digits > 0)
}

/// `12 lines`, for a text that is too long to show.
pub fn length(text: &str) -> String {
    match text.lines().count() {
        1 => "1 line".into(),
        count => format!("{count} lines"),
    }
}

/// The lists of rows and texts on a page. Many forms can offer the same one.
#[derive(Default)]
pub struct Lists {
    shared: Vec<Rc<Vec<Word>>>,
}

impl Lists {
    pub fn new(view: &Value) -> Self {
        let lists = view["lists"].as_array().into_iter().flatten();
        Self {
            shared: lists.map(picks).collect(),
        }
    }

    fn rows(&mut self, choices: &Value) -> Rc<Vec<Word>> {
        match choices.as_u64() {
            Some(at) => self.shared.get(at as usize).cloned().unwrap_or_default(),
            None => picks(choices),
        }
    }
}

fn picks(rows: &Value) -> Rc<Vec<Word>> {
    let rows = rows.as_array().into_iter().flatten();
    words(rows.map(|row| {
        if let Some(text) = row.as_str() {
            return (text.to_owned(), text.to_owned());
        }
        let label = row["label"].as_str().unwrap_or_default();
        (label.to_owned(), row["value"].to_string())
    }))
}

fn words(list: impl Iterator<Item = (impl Into<String>, impl Into<String>)>) -> Rc<Vec<Word>> {
    let word = |(text, value): (_, _)| Word {
        text: Into::<String>::into(text),
        value: Into::<String>::into(value),
    };
    Rc::new(list.map(word).collect())
}

/// `DvdBox` is `Dvd Box` where somebody picks it.
fn apart(word: &str) -> String {
    let mut text = String::new();
    for letter in word.chars() {
        let after = text.chars().last();
        if letter.is_ascii_uppercase() && after.is_some_and(|last| last.is_ascii_lowercase()) {
            text.push(' ');
        }
        text.push(if letter == '_' { ' ' } else { letter });
    }
    text
}

/// A mark at its start says how a file is written. Without one, plain letters in
/// UTF-16 have a NUL each, always on the same side.
fn decode(bytes: &[u8]) -> String {
    let wide = |bytes: &[u8], read: fn([u8; 2]) -> u16| {
        let pairs = bytes.as_chunks().0.iter().map(|pair| read(*pair));
        String::from_utf16_lossy(&pairs.collect::<Vec<_>>())
    };
    if let Some(rest) = bytes.strip_prefix(b"\xff\xfe") {
        return wide(rest, u16::from_le_bytes);
    }
    if let Some(rest) = bytes.strip_prefix(b"\xfe\xff") {
        return wide(rest, u16::from_be_bytes);
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let nuls = |side| {
        let every = bytes.iter().skip(side).step_by(2);
        every.filter(|byte| **byte == 0).count()
    };
    let (first, second) = (nuls(0), nuls(1));
    let most = first.max(second);
    if most * 4 > bytes.len() && first.min(second) * 10 < most {
        let read = match first < second {
            true => u16::from_le_bytes,
            false => u16::from_be_bytes,
        };
        return wide(bytes, read);
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|byte| western(*byte)).collect(),
    }
}

/// A letter of Windows-1252, which older programs write.
fn western(byte: u8) -> char {
    const MIDDLE: &str = "€\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8d}Ž\u{8f}\u{90}‘’“”•–—˜™š›œ\u{9d}žŸ";
    match byte {
        0x80..=0x9f => MIDDLE.chars().nth(byte as usize - 0x80).unwrap_or('?'),
        _ => byte.into(),
    }
}

/// A Japanese keyboard writes １２.
fn narrow(text: &str) -> String {
    let letter = |letter: char| match letter {
        '\u{ff01}'..='\u{ff5e}' => char::from_u32(letter as u32 - 0xfee0).unwrap_or(letter),
        '−' => '-',
        letter => letter,
    };
    text.trim().chars().map(letter).collect()
}

fn unsigned(text: &str) -> (&str, &str) {
    let rest = text.strip_prefix(['+', '-']).unwrap_or(text);
    text.split_at(text.len() - rest.len())
}

fn digits(text: &str) -> bool {
    text.bytes().all(|byte| byte.is_ascii_digit())
}

/// Whether this is 1,234 or 1,234,567 with these between the digits.
fn grouped(text: &str, between: fn(char) -> bool) -> bool {
    let mut groups = text.split(between);
    let first = groups
        .next()
        .is_some_and(|first| (1..=3).contains(&first.len()) && digits(first));
    let mut rest = groups.peekable();
    first && rest.peek().is_some() && rest.all(|group| group.len() == 3 && digits(group))
}

/// Half of the world writes 1.234,50 for 1,234.50. A comma is the point where
/// nothing else can be meant: it is the only one, without three digits after it.
pub fn with_point(typed: &str) -> String {
    let (sign, rest) = unsigned(typed);
    let Some((whole, part)) = rest.split_once(',') else {
        return typed.to_owned();
    };
    let whole_fits = digits(whole) || grouped(whole, |letter| letter == '.');
    if whole_fits && digits(part) && !matches!(part.len(), 0 | 3) {
        return format!("{sign}{}.{part}", whole.replace('.', ""));
    }
    typed.to_owned()
}

/// `12.50`, with as many digits after the point.
pub fn sample(digits: usize, whole: &str) -> String {
    format!("{whole}.{}", &format!("50{}", "0".repeat(digits))[..digits])
}

/// Never guess at somebody's money. 1.234 could be a thousand or a slip.
fn read_amount(text: &str, most: usize) -> Said<i64> {
    let mut typed = narrow(text);
    // A spreadsheet can have 1 234,50, with spaces of any width.
    let start = typed.find(['.', ',']).unwrap_or(typed.len());
    let followed = typed[start..].chars().nth(1);
    if (start == typed.len() || followed.is_some_and(|next| next.is_ascii_digit()))
        && grouped(unsigned(&typed[..start]).1, char::is_whitespace)
    {
        let whole = typed[..start].replace(char::is_whitespace, "");
        typed.replace_range(..start, &whole);
    }
    let pointed = with_point(&typed);
    let (sign, number) = unsigned(&pointed);
    let (whole, rest) = match number.split_once('.') {
        Some((whole, rest)) => (whole, Some(rest)),
        None => (number, None),
    };
    let fits = (digits(whole) || grouped(whole, |letter| letter == ','))
        && rest.is_none_or(|rest| !rest.is_empty() && digits(rest))
        && !(whole.is_empty() && rest.is_none());
    let commas = whole.matches(',').count();
    // Nobody writes a thousand as 0,005.
    let unclear = fits
        && (whole.starts_with('0') && commas > 0
            || match most > 2 {
                true => rest.is_none() && commas == 1,
                false => {
                    commas == 0
                        && (1..=3).contains(&whole.len())
                        && !whole.starts_with('0')
                        && rest.is_some_and(|rest| rest.len() == 3)
                }
            });
    if !fits || unclear {
        let first = typed.find(|letter: char| letter.is_ascii_digit());
        let mut parts = typed[first.unwrap_or(typed.len())..].split(',').skip(1);
        let comma = parts.any(|part| part.starts_with(|next: char| next.is_ascii_digit()));
        return Err(match unclear || comma {
            true => format!(
                "It isn’t clear which amount this is. Write it as {} or {}.",
                sample(most, "1234"),
                sample(most, "1,234")
            ),
            false => format!("Write only an amount, such as {}.", sample(most, "12")),
        });
    }
    let rest = rest.unwrap_or_default();
    if rest.len() > most {
        let digits = if most == 1 { "digit" } else { "digits" };
        return Err(format!("Use at most {most} {digits} after the point."));
    }
    let whole = whole.replace(',', "");
    let value = format!("{sign}{whole}{rest:0<most$}").parse::<i64>().ok();
    let value = value.filter(|value| value.abs() <= SAFE);
    value.ok_or_else(|| "This amount is too large.".into())
}

/// 12, 1,234 and 1 234. Not 12,5 or 1.234.
fn read_whole(text: &str) -> Option<i64> {
    let typed = narrow(text);
    let (sign, number) = unsigned(&typed);
    let known = !number.is_empty() && digits(number)
        || grouped(number, |letter| letter == ',')
        || grouped(number, char::is_whitespace);
    let number = number.replace(|letter: char| !letter.is_ascii_digit(), "");
    let value = format!("{sign}{number}").parse::<i64>().ok();
    value.filter(|value| known && value.abs() <= SAFE)
}

fn read_day(text: &str) -> Said<Option<String>> {
    let parts: Vec<_> = text.split('-').collect();
    let [year, month, day] = parts[..] else {
        return Ok(None);
    };
    let short = |part: &str| (1..=2).contains(&part.len()) && digits(part);
    if !(1..=4).contains(&year.len()) || !digits(year) || !short(month) || !short(day) {
        return Ok(None);
    }
    if year.len() < 4 || year.starts_with('0') {
        return Err("Write the year in full, such as 2026.".into());
    }
    let day = format!("{year}-{month:0>2}-{day:0>2}");
    let known = shrapnel::room::clock::moment(&day).is_some();
    Ok(known.then_some(day))
}

/// With its seconds.
fn read_hour(text: &str) -> Option<String> {
    let mut parts = text.splitn(3, ':');
    let (hour, minute) = (parts.next()?, parts.next()?);
    let second = parts.next().unwrap_or("00");
    let second = second.split_once('.').map_or(second, |(second, _)| second);
    let fits = |part: &str, size: std::ops::RangeInclusive<usize>, most: u8| {
        let known = size.contains(&part.len()) && digits(part);
        known && part.parse::<u8>().is_ok_and(|number| number < most)
    };
    let known = fits(hour, 1..=2, 24) && fits(minute, 2..=2, 60) && fits(second, 2..=2, 60);
    known.then(|| format!("{hour:0>2}:{minute}:{second}"))
}

fn read_moment(kind: &str, text: &str) -> Said<Option<String>> {
    match kind {
        "Date" => read_day(text),
        "Time" => {
            let hour = read_hour(text);
            Ok(hour.and_then(|hour| hour.strip_suffix(":00").map(str::to_owned)))
        }
        _ => {
            let Some((day, hour)) = text.split_once(['T', ' ']) else {
                return Ok(None);
            };
            let day = read_day(day)?;
            let hour = read_hour(hour.trim_start_matches(['T', ' ']));
            Ok(day.zip(hour).map(|(day, hour)| format!("{day}T{hour}")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn takes(field: Value) -> Field {
        Field::new(&field, &mut Lists::default())
    }

    #[test]
    fn a_file_is_read_however_it_was_saved() {
        let text = "Café;12,50 €";
        let wide = |read: fn(u16) -> [u8; 2]| -> Vec<u8> {
            let some = text.replace('€', "e");
            some.encode_utf16().flat_map(read).collect()
        };
        let marked = |mark: &[u8], bytes: &[u8]| decode(&[mark, bytes].concat());
        let plain = text.replace('€', "e");
        assert_eq!(decode(text.as_bytes()), text);
        assert_eq!(marked(b"\xef\xbb\xbf", text.as_bytes()), text);
        assert_eq!(decode(b"Caf\xe9;12,50 \x80"), text);
        for (mark, write) in [
            (b"\xff\xfe", u16::to_le_bytes as fn(u16) -> [u8; 2]),
            (b"\xfe\xff", u16::to_be_bytes),
        ] {
            assert_eq!(marked(mark, &wide(write)), plain);
            assert_eq!(decode(&wide(write)), plain);
        }
    }

    #[test]
    fn a_file_that_the_page_refuses_is_refused_with_its_words() {
        let dir = tempfile::tempdir().unwrap();
        let field = takes(json!({"name":"list","label":"List","kind":"Text","file":["csv","txt"]}));
        let open = |name: &str, bytes: &[u8]| {
            let file = dir.path().join(name);
            fs::write(&file, bytes).unwrap();
            field.fill(&format!("@{}", file.display()), 100)
        };
        assert_eq!(open("a.CSV", b"a\r\nb\rc").unwrap(), "a\nb\nc");
        for (name, bytes, why) in [
            (
                "a.png",
                &b"x"[..],
                "Choose a file that ends in .csv or .txt. “a.png” doesn’t.",
            ),
            (
                "a.xlsx",
                b"x",
                "“a.xlsx” is a spreadsheet. Open it, save it as CSV, and choose that file.",
            ),
            (
                "b.csv",
                b"PK\x03\x04x",
                "“b.csv” is a spreadsheet. Open it, save it as CSV, and choose that file.",
            ),
            ("c.csv", b" \n", "“c.csv” is empty. Choose another file."),
            (
                "d.txt",
                b"a\0\0\0b",
                "There is no text in “d.txt”. Choose another file.",
            ),
            (
                "e.csv",
                &[b'x'; 2000],
                "“e.csv” has 2 KB, and about 0 KB fits.",
            ),
        ] {
            let said = open(name, bytes).unwrap_err();
            assert!(said.starts_with(why), "{said}");
        }
        let said = field.fill("a,b", 100).unwrap_err();
        assert_eq!(said, "\"List\" takes a file. Write `fill List: @FILE.csv`.");
        // One with lines can be typed as well.
        let both =
            takes(json!({"name":"list","label":"List","kind":"Text","file":["csv"],"lines":3}));
        assert_eq!(both.fill("a,b", 100).unwrap(), "a,b");
        assert_eq!(both.fill("@@a", 100).unwrap(), "@a");
        assert_eq!(both.reads("a,b"), "a,b");
    }

    #[test]
    fn an_amount_reads_as_its_control_shows_it() {
        let paid = takes(json!({"name":"paid","label":"Paid","kind":"Int","decimals":2}));
        assert_eq!(paid.reads(&paid.fill("1,250", 100).unwrap()), "1250.00");
        assert_eq!(paid.reads("about ten"), "about ten");
    }

    #[test]
    fn the_words_of_a_list_stand_for_their_values() {
        let size = json!({"name":"size","label":"Size","kind":"Enum","options":["Small","VeryLarge"],
            "names":{"Small":"A small one"}});
        let size = takes(size);
        for (text, value) in [
            ("a small one", "Small"),
            ("a", "Small"),
            ("very large", "VeryLarge"),
            ("VeryLarge", "VeryLarge"),
        ] {
            assert_eq!(size.fill(text, 100).unwrap(), value);
        }
        assert_eq!(size.reads("VeryLarge"), "Very Large");
        let sure = takes(json!({"name":"sure","label":"Sure","kind":"Bool","optional":true}));
        assert_eq!(sure.read(&sure.fill("no", 100).unwrap()), Ok(json!(false)));
        assert_eq!(sure.read(&sure.fill("", 100).unwrap()), Ok(Value::Null));
        // Two people can have the same name, and then the number says who.
        let who = json!({"name":"who","label":"Who","kind":"Int","choices":[
            {"value":7,"label":"Ana"},{"value":12,"label":"Ana"}]});
        let who = takes(who);
        assert_eq!(who.fill("#12", 100).unwrap(), "12");
        let said = who.fill("Ana", 100).unwrap_err();
        assert!(said.contains("\"Ana\" (#7) and \"Ana\" (#12)"), "{said}");
        // The page keeps a row that is gone until somebody chooses again.
        assert_eq!(who.reads("7"), "Ana");
        assert_eq!(who.reads("9"), "#9, which is no longer in the list");
        assert_eq!(who.reads(""), "");
    }
}
