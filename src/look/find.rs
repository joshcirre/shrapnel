//! Finding things on the page: by the start of a name, and with its search as
//! src/player/blocks.js does.
use super::{
    enter::{digits_of, with_point},
    page::Part,
};
use shrapnel::{
    room::{alike, few},
    runtime::{before, decimal, measured},
};

/// A text without what nobody looks at: capitals, spaces and curly quotes.
pub fn folded(text: &str) -> String {
    let words: Vec<_> = text.split_whitespace().collect();
    let text = words.join(" ").to_lowercase();
    text.replace(['‘', '’'], "'").replace(['“', '”'], "\"")
}

/// A name as it stands on the page. Whoever reads it writes it in a step, so
/// nothing in it is written another way.
pub fn quoted(text: &str) -> String {
    format!("\"{text}\"")
}

/// The ones with this name, or else the ones that begin with it.
pub fn named(names: &[&str], wanted: &str) -> Vec<usize> {
    let wanted = folded(wanted);
    if wanted.is_empty() {
        return vec![];
    }
    let names: Vec<_> = names.iter().map(|name| folded(name)).collect();
    let that = |fits: &dyn Fn(&String) -> bool| -> Vec<usize> {
        let found = names.iter().enumerate().filter(|(_, name)| fits(name));
        found.map(|(at, _)| at).collect()
    };
    let same = that(&|name| *name == wanted);
    match same.is_empty() {
        true => that(&|name| name.starts_with(&wanted)),
        false => same,
    }
}

/// `Closest are "Drill" and "Drill bits".`
pub fn closest<'a>(wanted: &str, names: impl Iterator<Item = &'a str>) -> String {
    let mut known: Vec<&str> = vec![];
    for name in names {
        if !known.contains(&name) {
            known.push(name);
        }
    }
    // `Water: Fern` is as close as each half of it.
    let score = |name: &str| {
        let halves = name.split(": ").chain([name]);
        halves.map(|half| alike(wanted, half)).max().unwrap_or(0)
    };
    let mut near: Vec<_> = known.iter().map(|name| (score(name), name)).collect();
    near.retain(|(score, _)| *score >= 30);
    near.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    match near.len() {
        0 if known.is_empty() => String::new(),
        0 => {
            let start = match known.len() {
                1 => "There is only",
                _ => "There are",
            };
            let names = known.iter().map(|name| quoted(name)).collect();
            format!("{start} {}.", few(names, 8))
        }
        1 => format!("Closest is {}.", quoted(near[0].1)),
        _ => {
            let names = near.iter().take(3).map(|(_, name)| quoted(name));
            format!("Closest are {}.", few(names.collect(), 3))
        }
    }
}

/// Letters as somebody types them who looks for José with jose. This knows the
/// ones of European languages.
fn plain(text: &str) -> String {
    let mut plain = String::new();
    for letter in text.to_lowercase().chars() {
        const SAME: [(&str, &str); 26] = [
            ("àáâãäåāăąǎ", "a"),
            ("çćĉċč", "c"),
            ("ďđ", "d"),
            ("èéêëēĕėęě", "e"),
            ("ĝğġģ", "g"),
            ("ĥ", "h"),
            ("ìíîïĩīĭįı", "i"),
            ("ĵ", "j"),
            ("ķ", "k"),
            ("ĺļľł", "l"),
            ("ñńņň", "n"),
            ("òóôõöøōŏőơ", "o"),
            ("ŕŗř", "r"),
            ("śŝşšș", "s"),
            ("ţťț", "t"),
            ("ùúûüũūŭůűųư", "u"),
            ("ŵ", "w"),
            ("ýÿŷ", "y"),
            ("źżž", "z"),
            ("ß", "ss"),
            ("æ", "ae"),
            ("œ", "oe"),
            ("‘’ʼ´`", "'"),
            ("ạảấầẩẫậắằẳẵặ", "a"),
            ("ẹẻẽếềểễệ", "e"),
            ("ọỏốồổỗộớờởỡợ", "o"),
        ];
        match letter {
            'a'..='z' | '0'..='9' | ' ' => plain.push(letter),
            // A mark that stands on the letter before it.
            '\u{300}'..='\u{36f}' => {}
            _ => match SAME.iter().find(|(some, _)| some.contains(letter)) {
                Some((_, same)) => plain.push_str(same),
                None => plain.push(letter),
            },
        }
    }
    // 1,250 is found with 1250, and € 12.50 with €12.50.
    let letters: Vec<_> = plain.chars().collect();
    let digit = |at: usize| letters.get(at).is_some_and(char::is_ascii_digit);
    let kept = letters.iter().enumerate().filter(|(at, letter)| {
        let after = at.checked_sub(1);
        let comma = **letter == ',' && after.is_some_and(digit) && digit(at + 1);
        let space = **letter == ' '
            && after.is_some_and(|at| before(&letters[at].to_string()))
            && digit(at + 1);
        !comma && !space
    });
    kept.map(|(_, letter)| letter).collect()
}

fn digits_in(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).collect()
}

/// Where a number such as (06) 12345678 stands in a text: its parts belong
/// together, whatever is between them.
fn runs(text: &str) -> Vec<(usize, usize)> {
    let letters: Vec<(usize, char)> = text.char_indices().collect();
    let digit = |at: usize| letters.get(at).is_some_and(|(_, it)| it.is_ascii_digit());
    let between = |at: usize| {
        letters.get(at).is_some_and(|(_, it)| {
            " \u{a0}./()-".contains(*it) || ('\u{2010}'..='\u{2013}').contains(it)
        })
    };
    let place = |at: usize| letters.get(at).map_or(text.len(), |(place, _)| *place);
    let (mut found, mut at) = (vec![], 0);
    while at < letters.len() {
        let opened = letters[at].1 == '(' && digit(at + 1);
        if !digit(at) && !opened {
            at += 1;
            continue;
        }
        let start = at;
        at += usize::from(opened);
        loop {
            while digit(at) {
                at += 1;
            }
            let mut next = at;
            while between(next) {
                next += 1;
            }
            if next == at || !digit(next) {
                break;
            }
            at = next;
        }
        at += usize::from(letters.get(at).is_some_and(|(_, it)| *it == ')'));
        found.push((place(start), place(at)));
    }
    found
}

fn replaced(text: &str, change: impl Fn(&str) -> String) -> String {
    let (mut made, mut from) = (String::new(), 0);
    for (start, end) in runs(text) {
        made.push_str(&text[from..start]);
        made.push_str(&change(&text[start..end]));
        from = end;
    }
    made + &text[from..]
}

/// Long numbers without what stands between their digits. A day and an amount
/// next to one are not a part of it.
fn joined(text: &str, whole: bool) -> String {
    let day = |part: &str| shrapnel::room::clock::moment(part).is_some() && part.len() == 10;
    let amount = |part: &str| {
        let halves = part.split_once('.');
        halves.is_some_and(|(whole, rest)| {
            (1..=3).contains(&rest.len()) && digits_in(part).len() == whole.len() + rest.len()
        })
    };
    replaced(text, |run| {
        let parts = run.split([' ', '\u{a0}', '(', ')']);
        let parts = parts.filter(|part| !part.is_empty());
        let part = |part: &str| match day(part) || !whole && amount(part) {
            true => format!(" {part} "),
            false => digits_in(part),
        };
        parts.map(part).collect()
    })
}

fn holds(text: &str, word: &str) -> bool {
    let size = digits_in(word).len();
    let whole = size > 7;
    text.contains(word) || size > 4 && joined(text, whole).contains(&joined(word, whole))
}

/// Something that somebody looks for: one long number, or else these words.
struct Wanted {
    number: Option<String>,
    words: Vec<String>,
}

fn wanted(typed: &str) -> Vec<Wanted> {
    // The parts of a long number can be one number, or words of their own.
    let apart = replaced(typed, |run| match digits_in(run).len() > 4 {
        true => {
            let run = run.replace(['(', ')'], " ");
            let parts: Vec<_> = run.split_whitespace().collect();
            parts.join("\n")
        }
        false => run.to_owned(),
    });
    let spaces = |letter: char| letter != '\n' && letter.is_whitespace();
    let parts = apart.split(spaces).filter(|part| !part.trim().is_empty());
    let one = |part: &str| Wanted {
        number: part.contains('\n').then(|| digits_in(part)),
        words: part
            .split('\n')
            .map(|word| plain(&with_point(word)))
            .collect(),
    };
    parts.map(one).collect()
}

/// What stands there, as a search reads it.
fn phrase(part: &Part) -> String {
    let node = part.node;
    let value = &node["value"];
    let digits = digits_of(node);
    let unit = node["unit"].as_str().unwrap_or_default();
    let number = value.as_i64();
    let mut texts = vec![part.text().to_owned()];
    texts.extend(value.as_str().map(str::to_owned));
    texts.extend(number.map(|number| match digits {
        Some(digits) => decimal(number, digits),
        None => number.to_string(),
    }));
    texts.push(unit.to_owned());
    let money = number.filter(|_| before(unit));
    texts.extend(money.map(|number| measured(number, digits, unit)));
    texts.retain(|text| !text.is_empty());
    texts.join(" ")
}

/// What a search compares with. Captions, buttons and the names of folded parts
/// are the same for a whole list, so they would find all of it.
fn findable(part: &Part, folded: bool) -> String {
    let kind = part.kind();
    if part.is_choice() || ["caption", "badge"].contains(&kind) || !folded && kind == "details" {
        return String::new();
    }
    if !part.holds() {
        return phrase(part);
    }
    let cells = part.cells().map(str::to_owned);
    let inside = part.parts.iter().map(|part| findable(part, folded));
    cells.chain(inside).collect::<Vec<_>>().join("\n")
}

/// A badge is found by a whole word. "day" isn't looking for "2 days".
fn badges(part: &Part, found: &mut Vec<String>) {
    if part.kind() == "badge" {
        let text = plain(part.text());
        let words = text.split(|letter: char| !letter.is_alphanumeric());
        found.extend(
            words
                .filter(|word| word.chars().count() > 2)
                .map(str::to_owned),
        );
    }
    for inside in &part.parts {
        badges(inside, found);
    }
}

fn folds<'a, 'b>(part: &'b Part<'a>, found: &mut Vec<&'b Part<'a>>) {
    if part.kind() == "details" {
        found.push(part);
        return;
    }
    for inside in &part.parts {
        folds(inside, found);
    }
}

fn is_group(part: &Part) -> bool {
    match part.kind() {
        "tab" | "table" => true,
        "stack" | "split" | "grid" | "tabs" | "details" => part.parts.iter().any(is_thing),
        _ => false,
    }
}

fn is_thing(part: &Part) -> bool {
    ["panel", "row", "notice"].contains(&part.kind()) || is_group(part)
}

fn is_title(part: &Part) -> bool {
    let first = part.parts.first();
    ["title", "heading", "label", "text", "caption", "rule"].contains(&part.kind())
        || part.kind() == "row"
            && first.is_some_and(|first| first.kind() == "heading")
            && !part.parts.iter().any(Part::is_choice)
}

/// Things, and what stands above them. Without panels or rows, a heading and
/// what comes after it are one thing.
struct Section<'a, 'b> {
    above: Vec<&'b Part<'a>>,
    things: Vec<Vec<&'b Part<'a>>>,
}

fn sections<'a, 'b>(parts: &'b [Part<'a>]) -> Vec<Section<'a, 'b>> {
    let boxes = parts.iter().any(is_thing) && !parts.iter().all(is_title);
    let mut list: Vec<Section> = vec![];
    for part in parts {
        let fresh = Section {
            above: vec![],
            things: vec![],
        };
        if boxes && !is_title(part) {
            if list.is_empty() {
                list.push(fresh);
            }
            list.last_mut().expect("one").things.push(vec![part]);
            continue;
        }
        let goes_on = list.last_mut().filter(|last| match boxes {
            true => last.things.is_empty(),
            false => last.above[0].kind() == "heading" && part.kind() != "heading",
        });
        match goes_on {
            Some(last) => last.above.push(part),
            None => list.push(Section {
                above: vec![part],
                ..fresh
            }),
        }
    }
    for section in &mut list {
        if section.things.is_empty() {
            section.things.push(std::mem::take(&mut section.above));
        }
    }
    list
}

/// What a search leaves of the parts below it.
#[derive(Default)]
pub struct Sieve {
    /// What it hides, by the number of the part.
    pub hidden: Vec<usize>,
    /// What it unfolds, because something in it matches.
    pub open: Vec<usize>,
    /// How many things match in a tab.
    pub tabs: Vec<(usize, usize)>,
    pub left: usize,
    pub all: usize,
}

struct Found<'a, 'b> {
    thing: Vec<&'b Part<'a>>,
    words: Vec<String>,
}

impl Sieve {
    pub fn new(parts: &[Part], typed: &str) -> Self {
        let mut sieve = Self::default();
        let looked = wanted(typed.trim());
        let mut found = vec![];
        (sieve.left, sieve.all) = sieve.sift(parts, &looked, &mut found);
        // Where only a folded part of a thing has a word, it opens too. In a
        // long list that would be in the way.
        if sieve.left < 4 {
            for Found { thing, words } in found {
                sieve.look(&thing, &words);
            }
        }
        sieve
    }

    fn sift<'a, 'b>(
        &mut self,
        parts: &'b [Part<'a>],
        looked: &[Wanted],
        found: &mut Vec<Found<'a, 'b>>,
    ) -> (usize, usize) {
        let (mut left, mut all) = (0, 0);
        for Section { above, things } in sections(parts) {
            let mut some = 0;
            for thing in things {
                let part = thing[0];
                let fold = part.kind() == "details" && thing.len() == 1;
                let (yes, count) = if fold || is_group(part) {
                    let (mut yes, mut count) = (0, 0);
                    let each = match part.kind() {
                        "tabs" => &part.parts[..],
                        _ => std::slice::from_ref(part),
                    };
                    for inside in each {
                        let (one, of) = self.sift(&inside.parts, looked, found);
                        self.tabs.push((inside.number, one));
                        yes += one;
                        count += of;
                    }
                    (yes, count)
                } else if part.is_choice() {
                    (0, 0)
                } else {
                    let words = matches(&thing, looked);
                    let yes = words.is_some();
                    found.extend(words.map(|words| Found {
                        thing: thing.clone(),
                        words,
                    }));
                    (yes.into(), 1)
                };
                if fold && yes > 0 {
                    self.open.push(part.number);
                }
                if yes == 0 {
                    self.hidden.extend(thing.iter().map(|part| part.number));
                }
                some += yes;
                all += count;
            }
            if some == 0 {
                self.hidden.extend(above.iter().map(|part| part.number));
            }
            left += some;
        }
        (left, all)
    }

    fn look(&mut self, parts: &[&Part], words: &[String]) {
        let missing = |word: &&String| {
            let here = |part: &&Part| holds(&plain(&findable(part, false)), word);
            !parts.iter().any(here)
        };
        let missing: Vec<_> = words.iter().filter(missing).cloned().collect();
        let mut inside = vec![];
        for part in parts {
            folds(part, &mut inside);
        }
        for fold in inside {
            let here = missing.iter().filter(|word| has(fold, word)).cloned();
            let here: Vec<_> = here.collect();
            if !here.is_empty() {
                self.open.push(fold.number);
                self.look(&fold.parts.iter().collect::<Vec<_>>(), &here);
            }
        }
    }
}

fn has(part: &Part, word: &str) -> bool {
    let mut words = vec![];
    badges(part, &mut words);
    holds(&plain(&findable(part, true)), word) || words.iter().any(|other| other == word)
}

/// The words that this has, if it has all of them.
fn matches(thing: &[&Part], looked: &[Wanted]) -> Option<Vec<String>> {
    let within = |word: &String| thing.iter().any(|part| has(part, word));
    let words = looked.iter().flat_map(|one| match &one.number {
        Some(number) if within(number) => vec![number.clone()],
        _ => one.words.clone(),
    });
    let words: Vec<_> = words.collect();
    words.iter().all(within).then_some(words)
}
