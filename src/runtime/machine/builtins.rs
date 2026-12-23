//! What the built-in functions do. Their arguments were type-checked.
use super::*;
use crate::language::{Builtin, Filter, Order};
use crate::runtime::calendar::{self, DAY};
use crate::runtime::csv;
use sha2::{Digest, Sha256};
use std::cmp::Ordering;

/// The digits of a number, and where they begin in these. Every number on a
/// page comes by here, and `write!` takes several times as long.
fn spelled(mut number: u64, room: &mut [u8; 20]) -> &str {
    let mut at = room.len();
    loop {
        at -= 1;
        room[at] = b'0' + (number % 10) as u8;
        number /= 10;
        if number == 0 {
            return std::str::from_utf8(&room[at..]).unwrap_or_default();
        }
    }
}

/// A number as text has it.
pub(super) fn digits(text: &mut String, number: &serde_json::Number) -> Result<()> {
    let Some(whole) = number.as_i64() else {
        return Ok(write!(text, "{number}")?);
    };
    if whole < 0 {
        text.push('-');
    }
    text.push_str(spelled(whole.unsigned_abs(), &mut [0; 20]));
    Ok(())
}

/// With a comma between thousands.
pub(super) fn grouped(number: u64) -> String {
    let mut result = String::with_capacity(26);
    group(&mut result, number);
    result
}

fn group(text: &mut String, number: u64) {
    let room = &mut [0; 20];
    let mut rest = spelled(number, room);
    while !rest.is_empty() {
        let (some, others) = rest.split_at((rest.len() - 1) % 3 + 1);
        text.push_str(some);
        if !others.is_empty() {
            text.push(',');
        }
        rest = others;
    }
}

/// 1250 with 2 digits after the point is 12.50.
pub fn decimal(number: i64, places: u32) -> String {
    let one = 10_u64.pow(places);
    let (whole, rest) = (number.unsigned_abs() / one, number.unsigned_abs() % one);
    let mut text = String::with_capacity(32);
    if number < 0 {
        text.push('-');
    }
    group(&mut text, whole);
    text.push('.');
    let room = &mut [0; 20];
    let rest = spelled(rest, room);
    (rest.len()..places as usize).for_each(|_| text.push('0'));
    text.push_str(rest);
    text
}

/// 12.50, 12,50 and 1.247,41 in the smallest unit, or nothing if it isn't clear
/// which amount it is. The page has the same for a field, in `readAmount`. An
/// amount in a file can also have € or EUR next to it, and its sign at the end.
pub fn read_decimal(text: &str, places: u32) -> Option<i64> {
    // A Japanese keyboard writes １２.
    let narrow = |letter: char| match letter {
        '−' => '-',
        '\u{ff01}'..='\u{ff5e}' => char::from_u32(letter as u32 - 0xfee0).unwrap_or(letter),
        _ => letter,
    };
    let text: String = text.trim_matches(spaced).chars().map(narrow).collect();
    let within = |letter: char| letter.is_ascii_digit() || matches!(letter, '.' | ',');
    let (from, until) = (text.find(within)?, text.rfind(within)? + 1);
    let around = [&text[..from], &text[until..]];
    let sign = |letter: char| matches!(letter, '+' | '-');
    let unit = around.map(|part| part.trim_matches(|c: char| sign(c) || spaced(c)));
    let code = |unit: &str| unit.len() == 3 && unit.bytes().all(|b| b.is_ascii_uppercase());
    let signs = around.concat();
    let fits = match unit {
        ["", ""] => !signs.contains(spaced),
        // INR.50 is as likely to be fifty.
        [unit, ""] if code(unit) => !text.contains(&format!("{unit}.")),
        [unit, ""] | ["", unit] => before(unit) || code(unit),
        _ => false,
    };
    let mut signs = signs.chars().filter(|letter| sign(*letter));
    let minus = signs.next() == Some('-');
    let size = amount(&text[from..until], places as usize)?;
    (fits && signs.next().is_none()).then_some(if minus { -size } else { size })
}

/// What JavaScript takes for a space, so that a field reads the same.
fn spaced(letter: char) -> bool {
    letter == '\u{feff}' || letter.is_whitespace() && letter != '\u{85}'
}

/// The same without a sign.
fn amount(text: &str, places: usize) -> Option<i64> {
    let digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    let whole = |groups: &[&str]| match groups {
        [first, threes @ ..] if !threes.is_empty() => {
            let sizes = (1..=3).contains(&first.len()) && threes.iter().all(|it| it.len() == 3);
            sizes && groups.iter().all(|group| digits(group))
        }
        groups => groups.iter().all(|group| digits(group)),
    };
    // A spreadsheet can have 1 234,50, with spaces of any width.
    let (start, rest) = text.split_at(text.find(['.', ',']).unwrap_or(text.len()));
    let groups: Vec<_> = start.split(spaced).collect();
    if !whole(&groups) {
        return None;
    }
    let text = groups.concat() + rest;
    // A comma is the point where nothing else can be meant: it is the only one,
    // without three digits after it.
    let text = match text.split_once(',') {
        Some((start, rest))
            if !matches!(rest.len(), 0 | 3)
                && digits(rest)
                && whole(&start.split('.').collect::<Vec<_>>()) =>
        {
            format!("{}.{rest}", start.replace('.', ""))
        }
        _ => text,
    };
    let (start, rest) = match text.split_once('.') {
        Some((_, "")) => return None,
        Some(parts) => parts,
        // With three digits, 1,234 is as likely to be one and a bit.
        None if places > 2 && text.matches(',').count() == 1 => return None,
        None => (text.as_str(), ""),
    };
    let groups: Vec<_> = start.split(',').collect();
    // Nobody writes a thousand as 0,005.
    let clear = groups.len() == 1 || !start.starts_with('0');
    let fits = clear && whole(&groups) && digits(rest) && rest.len() <= places;
    let number = groups.concat();
    fits.then(|| format!("{number}{rest:0<places$}").parse().ok())?
}

/// Whether it goes before the number, as € and US$ do.
pub fn before(unit: &str) -> bool {
    let sign = |c| matches!(c, '$' | '£' | '¥' | '฿' | '\u{20a0}'..='\u{20cf}');
    unit.strip_suffix(sign)
        .is_some_and(|land| land.len() <= 3 && land.bytes().all(|b| b.is_ascii_uppercase()))
}

/// A number with what it counts: 1,250 kg, 12.50 EUR, -€ 12.50 or $12.50. The
/// page has the same in `measured`.
pub fn measured(number: i64, places: Option<u32>, unit: &str) -> String {
    let digits = match places {
        Some(places) => decimal(number, places),
        None => grouped(number.unsigned_abs()),
    };
    let digits = digits.trim_start_matches('-');
    let minus = if number < 0 { "-" } else { "" };
    if !before(unit) {
        return format!("{minus}{digits} {unit}").trim_end().to_owned();
    }
    let space = if unit.ends_with(['$', '£', '¥']) {
        ""
    } else {
        " "
    };
    format!("{minus}{unit}{space}{digits}")
}

fn text(value: &Value) -> Result<&str> {
    value.as_str().context("Expected Text")
}

fn int(value: &Value) -> Result<i64> {
    value.as_i64().context("Expected an integer")
}

/// The day of a date or a moment, and the minute of a time or a moment.
fn day(value: &Value) -> Result<i64> {
    let value = text(value)?;
    let date = value.split_once('T').map_or(value, |(date, _)| date);
    calendar::read_date(date).context("Expected a date")
}

fn minute(value: &Value) -> Result<i64> {
    let value = text(value)?;
    let time = value.split_once('T').map_or(value, |(_, time)| &time[..5]);
    calendar::read_time(time).context("Expected a time")
}

/// Which of two values of one type comes first.
pub(super) fn compare(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::String(a), Value::String(b)) => a.cmp(b),
        (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
        _ => a.as_i64().cmp(&b.as_i64()),
    }
}

pub(super) fn less_or_more(op: &str, a: &Value, b: &Value) -> Result<bool> {
    let found = compare(a, b);
    // The compiler turns bytes into numbers, and text into calls.
    Ok(match op.as_bytes() {
        b"<" => found.is_lt(),
        b">" => found.is_gt(),
        b"<=" => found.is_le(),
        b">=" => found.is_ge(),
        _ => bail!("Unknown operator {op}"),
    })
}

/// Where a part is from its start up to its end, out of so many. Below zero
/// counts from the end, and what isn't there is left out.
fn part(count: usize, ends: &[&Value]) -> Result<std::ops::Range<usize>> {
    let place = |at: &Value| -> Result<usize> {
        let (at, count) = (int(at)?, count as i64);
        let at = if at < 0 { at + count } else { at };
        Ok(at.clamp(0, count) as usize)
    };
    let start = place(ends[0])?;
    let end = ends.get(1).map_or(Ok(count), |end| place(end))?;
    Ok(start..end.max(start))
}

impl Filter {
    /// A missing value is neither less nor more than anything.
    pub(super) fn fits(&self, cell: &Value, value: &Value) -> Result<bool> {
        match self.op.as_bytes() {
            b"==" => Ok(cell == value),
            b"!=" => Ok(cell != value),
            _ if cell.is_null() => Ok(false),
            _ => less_or_more(&self.op, cell, value),
        }
    }
}

/// The Latin letters with something on, under or through them, from À to ɏ and
/// from Ḁ to ỿ, without it. A digit stands for two letters, and a dot for none
/// of this. Every host has to sort the same way, so nobody else is asked.
const LATIN: [(u32, &[u8]); 2] = [
    (
        0xC0,
        b"aaaaaa0ceeeeiiiidnooooo.ouuuuy32aaaaaa0ceeeeiiiidnooooo.ouuuuy3y\
          aaaaaaccccccccddddeeeeeeeeeegggggggghhhhiiiiiiiiii44jjkkklllllll\
          lllnnnnnnnnnoooooo11rrrrrrssssssssttttttuuuuuuuuuuuuwwyyyzzzzzzs\
          bb.....ccdddd....ffg...ikkl..nnooo..pp.....ttttuu.vyyzz.........\
          ....555666777aaiioouuuuuuuuuu.aaaa00ggggkkoooo..j555gg..nnaa00oo\
          aaaaeeeeiiiioooorrrruuuusstt..hhnd..zzaaeeooooooooyylntj..acclts\
          z..bu.eejjqqrryy",
    ),
    (
        0x1E00,
        b"aabbbbbbccddddddddddeeeeeeeeeeffgghhhhhhhhhhiiiikkkkkkllllllllmm\
          mmmmnnnnnnnnoooooooopppprrrrrrrrssssssssssttttttttuuuuuuuuuuvvvv\
          wwwwwwwwwwxxxxyyzzzzzzhtwy.s..2.aaaaaaaaaaaaaaaaaaaaaaaaeeeeeeee\
          eeeeeeeeiiiioooooooooooooooooooooooouuuuuuuuuuuuuuyyyyyyyy......",
    ),
];
const PAIRS: [[char; 2]; 8] = [
    ['a', 'e'],
    ['o', 'e'],
    ['s', 's'],
    ['t', 'h'],
    ['i', 'j'],
    ['d', 'z'],
    ['l', 'j'],
    ['n', 'j'],
];

/// What a letter counts as in a list: a small one without an accent.
fn plain(letter: char) -> [Option<char>; 2] {
    let code = u32::from(letter);
    if letter.is_ascii() {
        return [Some(letter.to_ascii_lowercase()), None];
    }
    // An accent can be a character of its own, after the letter.
    if (0x300..0x370).contains(&code) {
        return [None, None];
    }
    let mut tables = LATIN.iter();
    let known =
        tables.find_map(|(from, letters)| letters.get(code.checked_sub(*from)? as usize).copied());
    match known {
        Some(pair @ b'0'..=b'7') => PAIRS[usize::from(pair - b'0')].map(Some),
        Some(letter @ b'a'..=b'z') => [Some(letter.into()), None],
        _ => {
            let mut small = letter.to_lowercase();
            [small.next(), small.next()]
        }
    }
}

/// Accents only matter when the letters are the same, and capitals only when
/// the accents are too.
pub(super) fn alphabetical(a: &str, b: &str) -> Ordering {
    fn letters(text: &str) -> impl Iterator<Item = char> {
        text.chars().flat_map(plain).flatten()
    }
    fn small(text: &str) -> impl Iterator<Item = char> {
        text.chars().flat_map(char::to_lowercase)
    }
    if a == b {
        return Ordering::Equal;
    }
    letters(a)
        .cmp(letters(b))
        .then_with(|| small(a).cmp(small(b)))
        .then_with(|| a.cmp(b))
}

pub(crate) const NO_CLOCK: &str = "This program needs a clock, and there is none here";
pub(crate) const NOBODY: &str = "This program asks who is there, and nobody said";

/// To look at each letter, or for its other form, takes far longer than a copy.
pub(super) const LETTERS: u64 = 8;

/// What it takes to sort these.
pub(super) fn keys(rows: &[&Record], by: &[Order]) -> u64 {
    let columns = by
        .iter()
        .filter(|order| order.among.is_empty() && order.worked.is_none());
    let sizes = columns.flat_map(|order| rows.iter().map(|row| weight(&row.fields[&order.column])));
    LETTERS * sizes.sum::<u64>()
}

/// Rows without a value come last either way. What was worked out for a row is
/// at the same place in `worked`, a value for each part of the order that is.
pub(super) fn sort(rows: &mut Vec<&Record>, by: &[Order], mut worked: Vec<Vec<Value>>) {
    if by.last().is_some_and(|order| order.desc) {
        rows.reverse();
        worked.reverse();
    }
    // Finding a column by its name takes longer than comparing what is in it.
    let mut columns: Vec<_> = by.iter().map(|order| Column::new(&order.column)).collect();
    let mut known = Vec::with_capacity(rows.len());
    for (at, row) in rows.drain(..).enumerate() {
        let mut worked = worked.get(at).into_iter().flatten();
        let cells = by.iter().zip(&mut columns);
        let cells = cells.map(|(order, column)| match order.worked {
            Some(_) => worked.next().unwrap_or(&Value::Null),
            None => column.of(&row.fields),
        });
        known.push((cells.collect::<Vec<_>>(), row));
    }
    known.sort_by(|(a, _), (b, _)| {
        for ((order, a), b) in by.iter().zip(a).zip(b) {
            let found = match (a, b) {
                (Value::Null, Value::Null) => continue,
                (Value::Null, _) => return Ordering::Greater,
                (_, Value::Null) => return Ordering::Less,
                _ if !order.among.is_empty() => order.place(a).cmp(&order.place(b)),
                (Value::String(a), Value::String(b)) => alphabetical(a, b),
                _ => compare(a, b),
            };
            if found.is_ne() {
                return if order.desc { found.reverse() } else { found };
            }
        }
        Ordering::Equal
    });
    rows.extend(known.into_iter().map(|(_, row)| row));
}

impl Machine<'_> {
    pub(super) fn clock(&self) -> Result<&Clock> {
        self.state.clock.as_ref().context(NO_CLOCK)
    }

    /// The next number of the sequence that this decision was given. Each
    /// host has to find the same one, so this can never change.
    fn random(&mut self, low: i64, high: i64) -> Result<i64> {
        ensure!(
            low <= high,
            "There is nothing between {low} and {high} for random to pick"
        );
        let seed = self.clock()?.seed;
        let count = low.abs_diff(high) + 1;
        loop {
            self.tick()?;
            let mut hash = Sha256::new();
            hash.update(seed.to_be_bytes());
            hash.update(self.draws.to_be_bytes());
            self.draws += 1;
            let digest = hash.finalize();
            let drawn = digest[..8]
                .iter()
                .fold(0, |n, byte| n << 8 | u64::from(*byte));
            // The last numbers would make some results likelier than others.
            let fair = u64::MAX - u64::MAX % count;
            if drawn < fair {
                return Ok(low.saturating_add_unsigned(drawn % count));
            }
        }
    }

    /// Other letters can take more bytes, so a text can grow here as well.
    fn limited(&self, text: String) -> Result<Value> {
        ensure!(text.len() <= self.longest(), "Text limit exceeded");
        Ok(text.into())
    }

    pub(super) fn dated(&mut self, op: &str, left: &Value, right: &Value) -> Result<Value> {
        let moment = text(left)?;
        Ok(match (op, right) {
            ("+", Value::Number(_)) => calendar::shift(moment, int(right)?)?.into(),
            ("-", Value::Number(_)) => calendar::shift(moment, -int(right)?)?.into(),
            ("-", _) => calendar::between(moment, text(right)?)?.into(),
            _ => less_or_more(op, left, right)?.into(),
        })
    }

    pub(super) fn call(&mut self, function: Builtin, args: &[&Value]) -> Result<Value> {
        use Builtin::*;
        if let (Some(trace), [a, b, ..]) = (self.trace, args)
            && matches!(function, Contains | StartsWith | EndsWith | Split | Replace)
        {
            trace.compared(a, b);
        }
        if let (Lower | Upper | ReadCsv | ReadDecimal | Sorted | Tally, [a, ..]) = (function, args)
        {
            self.handle(|| LETTERS * weight(a))?;
        }
        let number = |n: i64| {
            let n: Value = n.into();
            ensure!(Kind::Int.accepts(self.app, &n), "Integer out of range");
            Ok(n)
        };
        Ok(match (function, args) {
            (Lower, [a]) => self.limited(text(a)?.to_lowercase())?,
            (Upper, [a]) => self.limited(text(a)?.to_uppercase())?,
            (Trim, [a]) => text(a)?.trim().into(),
            (Contains, [Value::Array(items), item]) => items.contains(item).into(),
            (Contains, [a, b]) => text(a)?.contains(text(b)?).into(),
            (StartsWith, [a, b]) => text(a)?.starts_with(text(b)?).into(),
            (EndsWith, [a, b]) => text(a)?.ends_with(text(b)?).into(),
            (Split, [a, b]) => {
                let separator = text(b)?;
                let mut parts = vec![];
                if separator.is_empty() {
                    for letter in text(a)?.chars() {
                        self.tick()?;
                        parts.push(letter.to_string().into());
                    }
                    return Ok(Value::Array(parts));
                }
                for part in text(a)?.split(separator) {
                    self.tick()?;
                    // Text from Windows ends its lines with two characters.
                    let part = match separator {
                        "\n" => part.strip_suffix('\r').unwrap_or(part),
                        _ => part,
                    };
                    parts.push(part.into());
                }
                Value::Array(parts)
            }
            (Replace, [a, b, c]) => {
                let (source, old, new) = (text(a)?, text(b)?, text(c)?);
                ensure!(!old.is_empty(), "replace needs a text to look for");
                // The result can be too long to count in a browser.
                let count = source.matches(old).count() as u64;
                let rest = source.len() as u64 - count * old.len() as u64;
                let length = rest + count * new.len() as u64;
                ensure!(length <= self.longest() as u64, "Text limit exceeded");
                source.replace(old, new).into()
            }
            (Slice, [Value::Array(items), ends @ ..]) => {
                let found = &items[part(items.len(), ends)?];
                self.spend(found.len() / 4)?;
                found.into()
            }
            (Slice, [a, ends @ ..]) => {
                self.took("length", a);
                let letters = text(a)?.chars();
                let found = part(letters.clone().count(), ends)?;
                let letters = letters.skip(found.start).take(found.len());
                letters.collect::<String>().into()
            }
            (Repeat, [a, b]) => {
                self.took("length", b);
                let (part, count) = (text(a)?, usize::try_from(int(b)?).unwrap_or(0));
                let length = part.len().saturating_mul(count);
                ensure!(length <= self.longest(), "Text limit exceeded");
                part.repeat(count).into()
            }
            (PadLeft | PadRight, [a, b]) => {
                let whole = match a {
                    Value::String(text) => text.clone(),
                    number => number.to_string(),
                };
                self.took("length", a);
                let wanted = usize::try_from(int(b)?).unwrap_or(0);
                let spaces = wanted.saturating_sub(whole.chars().count());
                ensure!(
                    whole.len().saturating_add(spaces) <= self.longest(),
                    "Text limit exceeded"
                );
                let spaces = " ".repeat(spaces);
                let whole = match function {
                    PadLeft => spaces + &whole,
                    _ => whole + &spaces,
                };
                whole.into()
            }
            (Sorted, [Value::Array(items), how @ ..]) => {
                self.spend(items.len())?;
                let desc = how.first().is_some_and(|desc| **desc == true);
                let among = how.get(1).and_then(|among| among.as_array());
                let among = among.into_iter().flatten();
                let among = among.filter_map(|one| Some(one.as_str()?.to_owned()));
                let order = Order::new(String::new(), desc, among.collect());
                let mut sorted: Vec<_> = items.iter().collect();
                sorted.sort_by(|a, b| {
                    let found = match (a, b) {
                        // What isn't there comes last either way.
                        (Value::Null, _) | (_, Value::Null) => {
                            return a.is_null().cmp(&b.is_null());
                        }
                        _ if !order.among.is_empty() => order.place(a).cmp(&order.place(b)),
                        (Value::String(a), Value::String(b)) => alphabetical(a, b),
                        _ => compare(a, b),
                    };
                    if desc { found.reverse() } else { found }
                });
                if sorted.len() > 1 && order.among.is_empty() {
                    items.iter().for_each(|item| self.took("order", item));
                }
                Value::Array(sorted.into_iter().cloned().collect())
            }
            (Tally, [Value::Array(items)]) => {
                self.spend(items.len())?;
                let mut places = HashMap::new();
                let mut found: Vec<(&Value, i64)> = vec![];
                for item in items {
                    let at = *places.entry(item).or_insert(found.len());
                    match found.get_mut(at) {
                        Some((_, count)) => *count += 1,
                        None => found.push((item, 1)),
                    }
                }
                // Those that are there as often stay in the order of the list.
                found.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
                let found = found.into_iter();
                let found = found.map(|(item, count)| json!({"item":item,"count":count}));
                Value::Array(found.collect())
            }
            (First, [Value::Array(items)]) => items.first().cloned().unwrap_or_default(),
            (Last, [Value::Array(items)]) => items.last().cloned().unwrap_or_default(),
            (Number, [a]) => {
                self.took("number", a);
                let digits = text(a)?.trim();
                let plain = digits.strip_prefix('-').unwrap_or(digits);
                let plain = plain.bytes().all(|byte| byte.is_ascii_digit());
                let found = digits.parse::<i64>().ok().filter(|_| plain);
                found.and_then(|n| number(n).ok()).unwrap_or_default()
            }
            (ReadDate, [a]) => {
                self.took("date", a);
                let found = Some(text(a)?.trim()).filter(|it| calendar::read_date(it).is_some());
                found.into()
            }
            (ReadTime, [a]) => {
                self.took("time", a);
                let found = Some(text(a)?.trim()).filter(|it| calendar::read_time(it).is_some());
                found.into()
            }
            (ReadDate, [a, b]) => {
                self.took("date", a);
                let found = calendar::read_day(text(a)?.trim(), text(b)?.trim());
                found.map(calendar::show_date).transpose()?.into()
            }
            (ReadDecimal, [a, b]) => {
                self.took("number", a);
                let found = read_decimal(text(a)?, u32::try_from(int(b)?)?);
                found.and_then(|n| number(n).ok()).unwrap_or_default()
            }
            (ReadCsv, [a]) => {
                let file = text(a)?;
                // A report keeps the cells of a file, but not those of one line.
                if !file.contains(['\n', '\r']) {
                    self.took("cells", a);
                }
                let (mut lines, mut line) = (vec![], vec![]);
                for (cell, last) in csv::cells(file) {
                    self.tick()?;
                    line.push(Value::from(cell.value()));
                    if last {
                        let cells = std::mem::take(&mut line);
                        if cells.iter().any(|cell| cell != "") {
                            lines.push(cells.into());
                        }
                    }
                }
                Value::Array(lines)
            }
            (Decimal, [a, b]) => {
                let text = decimal(int(a)?, u32::try_from(int(b)?)?);
                self.figure(text).into()
            }
            (Pad, [a, b]) => {
                let (n, digits) = (int(a)?, int(b)? as usize);
                let sign = if n < 0 { "-" } else { "" };
                format!("{sign}{:0digits$}", n.unsigned_abs()).into()
            }
            (Min, [a, b]) => (*if compare(b, a).is_lt() { b } else { a }).clone(),
            (Max, [a, b]) => (*if compare(b, a).is_gt() { b } else { a }).clone(),
            (Abs, [a]) => number(int(a)?.abs())?,
            (Random, [a, b]) => self.random(int(a)?, int(b)?)?.into(),
            (Today, []) => {
                self.projection.daily = true;
                let now = &self.clock()?.now;
                now.split_once('T').context("Expected a moment")?.0.into()
            }
            (Now, []) => {
                self.projection.ticking = true;
                self.clock()?.now.clone().into()
            }
            (Me, []) => {
                self.projection.personal = true;
                let me = self.state.me.as_deref();
                let me = me.context(NOBODY)?;
                me.into()
            }
            (Date, [a]) => calendar::show_date(day(a)?)?.into(),
            (Date, [a, b, c]) => {
                let (year, month, day) = (int(a)?, int(b)?, int(c)?);
                let days = calendar::days(year, month, day);
                let days = days.with_context(|| {
                    format!("There is no day {day} in month {month} of the year {year}")
                })?;
                calendar::show_date(days)?.into()
            }
            (Time, [a]) => calendar::show_time(minute(a)?).into(),
            (Time, [a, b]) => {
                let (hour, minute) = (int(a)?, int(b)?);
                ensure!(
                    (0..24).contains(&hour) && (0..60).contains(&minute),
                    "There is no time of {hour} hours and {minute} minutes"
                );
                calendar::show_time(hour * 60 + minute).into()
            }
            (Datetime, [a, b]) => calendar::show_moment(day(a)? * DAY + minute(b)? * 60)?.into(),
            (Year, [a]) => calendar::date(day(a)?).0.into(),
            (Month, [a]) => calendar::date(day(a)?).1.into(),
            (Day, [a]) => calendar::date(day(a)?).2.into(),
            (Weekday, [a]) => calendar::weekday(day(a)?).into(),
            (Seconds, [a, b]) => {
                let at = |moment| calendar::read_moment(text(moment)?).context("Expected a moment");
                (at(b)? - at(a)?).into()
            }
            (Hour, [a]) => (minute(a)? / 60).into(),
            (Minute, [a]) => (minute(a)? % 60).into(),
            (AddMonths, [a, b]) => {
                let moved = calendar::add_months(day(a)?, int(b)?)?;
                let moved = calendar::show_date(moved)?;
                match text(a)?.split_once('T') {
                    Some((_, time)) => format!("{moved}T{time}").into(),
                    None => moved.into(),
                }
            }
            (Format, [a, b]) => calendar::format(text(a)?, text(b)?)?.into(),
            _ => bail!("{} got something it can't use", function.name()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_the_way_rust_writes_them() {
        for number in [
            0_i64,
            7,
            10,
            999,
            1_000,
            12_345,
            1_000_000,
            9_007_199_254_740_991,
        ] {
            for number in [number, -number] {
                let mut text = String::new();
                digits(&mut text, &number.into()).unwrap();
                assert_eq!(text, number.to_string());
                let whole = grouped(number.unsigned_abs());
                assert_eq!(whole.replace(',', ""), number.unsigned_abs().to_string());
                assert!(whole.split(',').skip(1).all(|three| three.len() == 3));
            }
        }
        for (number, places, text) in [
            (1250, 2, "12.50"),
            (-5, 2, "-0.05"),
            (123_456_789, 3, "123,456.789"),
            (7, 0, "7.0"),
            (0, 4, "0.0000"),
        ] {
            assert_eq!(decimal(number, places), text);
        }
        assert_eq!(grouped(u64::MAX), "18,446,744,073,709,551,615");
    }
}
