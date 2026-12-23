//! `frag docs` prints the page for whoever makes an app, and `frag docs WORD`
//! the part of the guides that is about one thing. They are all in here, so it
//! needs no project and no network.
use anyhow::Result;
use clap::{Args, Command, CommandFactory};
use serde_json::Value;
use shrapnel::{language::habit, room::alike};
use std::collections::{BTreeMap, BTreeSet};

macro_rules! pages {
    ($($name:literal)*) => { &[$(($name, include_str!(concat!("../docs/", $name, ".md")))),*] };
}

/// In the order of docs/README.md. Of two parts that fit as well, the one of
/// the page that comes first wins.
const PAGES: &[(&str, &str)] = pages![
    "README" "start" "syntax" "look" "calls" "first-app" "desktop" "hosting" "sessions" "upgrades"
    "hunt" "screens" "customers" "workflows" "workspaces" "deploy" "browser" "trials" "recovery"
    "compare" "inspection" "alpha" "performance" "interpreter" "junior" "checks" "incident"
    "incident-design" "release"
];

/// What people call something, and where it is.
const WORDS: &str = include_str!("docs/words.txt");

/// How many letters a part can have. Of a longer one, only the lines about the
/// word are printed.
const MOST: usize = 4000;

/// Words that say nothing about what somebody looks for, among others.
const SMALL: &str = "a about an and app are as at be by can cannot could do does for from get have how i if in into is isn it its make my not of on one only or should so some something than that the them then there these this to use using want was what when where which who why will with write you your near";

#[derive(Args)]
#[command(after_help = "`frag guide` is the same.

Examples
  frag docs                        The page that is enough for most apps
  frag docs table                  A word of the language
  frag docs serve                  A command
  frag docs login                  What another language calls it
  frag docs \"group by month\"       A few words
  frag docs \"Instruction budget exhausted\"
  frag docs syntax.md              A whole page. docs/README.md lists them")]
pub struct Options {
    /// A word of the language, a command, a heading or an error message.
    /// Without one, everything that most apps need on one page
    #[arg(allow_hyphen_values = true)]
    words: Vec<String>,
}

pub fn run(options: &Options, frag: &Command) -> Result<bool> {
    let asked = options.words.join(" ");
    let (text, found) = Guides::new(frag).answer(asked.trim());
    print!("{text}");
    Ok(found)
}

/// What to add to an error that takes more than a line to explain. Most say what
/// to write there, and need nothing.
pub fn more(error: &str) -> Option<String> {
    let alone = |kind: &str| {
        let word = error.rsplit_once(kind).map(|(_, rest)| rest);
        word.is_some_and(|word| !word.contains(' '))
    };
    if error.contains("can be none. Check it first") {
        Some(" `frag docs optional` has every way to check it.".into())
    } else if error.contains("Instruction budget exhausted")
        || error.ends_with("or do less at once.")
    {
        // A list of the parts that take the most can be above it.
        let gap = if error.contains('\n') { '\n' } else { ' ' };
        let end = if error.ends_with('.') || gap == '\n' {
            ""
        } else {
            "."
        };
        Some(format!(
            "{end}{gap}`frag docs steps` says how to need fewer."
        ))
    } else if alone("Unknown type ") {
        Some(". `frag docs types` lists them.".into())
    } else if error.ends_with("and offer buttons or forms.") {
        let frag = crate::Cli::command();
        let word = unknown(error).filter(|word| Guides::new(&frag).knows(word));
        Some(match word {
            Some(word) => format!(" `frag docs {word}` says what to do."),
            None => " `frag docs page` lists what can stand there.".into(),
        })
    } else {
        None
    }
}

/// The page for whoever makes an app.
pub fn start() -> &'static str {
    page("start").unwrap_or_default()
}

fn page(name: &str) -> Option<&'static str> {
    let found = PAGES.iter().find(|(known, _)| *known == name);
    found.map(|(_, text)| *text)
}

/// A heading with what stands under it, up to the next one.
struct Part {
    page: &'static str,
    name: &'static str,
    text: &'static str,
    /// How often each word is in it.
    words: BTreeMap<String, usize>,
    /// The words of its heading.
    title: Vec<String>,
    /// The words that it explains: what a row of a table or a point begins with.
    explains: BTreeSet<String>,
}

impl Part {
    /// How often it shows `frag` with this command.
    fn runs(&self, command: &str) -> usize {
        let code = self
            .text
            .lines()
            .flat_map(|line| line.split("frag ").skip(1));
        let words = |code: &str| {
            let code = code.split('`').next().unwrap_or_default();
            code.split_whitespace().any(|word| word == command)
        };
        code.filter(|code| words(code)).count()
    }
}

/// One entry of words.txt.
struct Entry {
    /// What somebody can call it, and the words of each.
    names: Vec<&'static str>,
    words: Vec<Vec<String>>,
    says: String,
    /// The number of a part, and the words of the lines that matter there.
    parts: Vec<(usize, Vec<String>)>,
}

/// What somebody asks for, taken apart.
struct Question<'q> {
    asked: &'q str,
    words: Vec<String>,
    /// The words that say what it is about, and how much each of them says.
    telling: Vec<(String, f64)>,
    command: Option<&'q Command>,
}

/// An entry that the question has a name of.
struct Known<'q> {
    entry: &'q Entry,
    /// It asks for nothing else, as `desktop app` is about `desktop`.
    whole: bool,
    weight: f64,
}

/// How well a part fits.
struct Fit {
    at: usize,
    /// From the words that are in it.
    score: f64,
    /// Above zero for a heading, a command or a name from words.txt.
    sure: f64,
    /// The share of the question that is in it.
    there: f64,
}

struct Guides<'a> {
    frag: &'a Command,
    parts: Vec<Part>,
    entries: Vec<Entry>,
}

/// A line of a table, a point of a list, a paragraph or a program.
struct Block<'t> {
    /// The names of the columns, for a line of a table.
    above: &'t str,
    text: &'t str,
}

/// The words of a text, each without its ending. `??` alone is a word too.
fn words(text: &str) -> Vec<String> {
    let text = text.to_lowercase();
    let letter = |c: char| c.is_alphanumeric() || c == '_';
    if !text.chars().any(letter) {
        let sign = text.trim_matches(['`', '"', ' ']);
        return Vec::from_iter((!sign.is_empty()).then(|| sign.to_owned()));
    }
    let words = text.split(|c: char| !letter(c));
    words.filter(|word| !word.is_empty()).map(stem).collect()
}

/// `forms` is about the same as `form`, `sorting` as `sort`, and `updated` as
/// `update`.
fn stem(word: &str) -> String {
    let ended = |ending: &str| {
        let short = word.strip_suffix(ending)?;
        let fits = match ending {
            "es" => short.ends_with(['s', 'x', 'h']),
            "s" => !short.ends_with('s'),
            _ => true,
        };
        (short.len() > 2 && fits).then_some(short)
    };
    let ending = ["ing", "ed", "es", "s"].into_iter().find_map(|ending| {
        let short = ended(ending)?;
        let twice = short.as_bytes().windows(2).last().is_some_and(|two| {
            two[0] == two[1] && b"bdgmnprt".contains(&two[1]) && ending.len() > 1
        });
        Some(&short[..short.len() - usize::from(twice)])
    });
    let short = ending.unwrap_or(word);
    match short.strip_suffix('e') {
        Some(root) if root.len() > 3 => root.to_owned(),
        _ => short.to_owned(),
    }
}

fn has(words: &[String], phrase: &[String]) -> bool {
    !phrase.is_empty() && words.windows(phrase.len()).any(|some| some == phrase)
}

/// The headings of a page and what is under each, with the lines of programs
/// left alone.
fn parts(page: &'static str, text: &'static str) -> Vec<Part> {
    let (mut starts, mut at, mut code) = (vec![], 0, false);
    for line in text.split_inclusive('\n') {
        code ^= line.starts_with("```") || line.starts_with("~~~");
        if !code && line.starts_with('#') {
            starts.push(at);
        }
        at += line.len();
    }
    let ends = starts.iter().skip(1).copied().chain([at]);
    let parts = starts.iter().zip(ends).map(|(start, end)| {
        let text = text[*start..end].trim_end();
        let name = text.lines().next().unwrap_or_default();
        let name = name.trim_start_matches('#').trim();
        let mut counts = BTreeMap::new();
        for word in words(text) {
            *counts.entry(word).or_insert(0) += 1;
        }
        let explains = blocks(text)
            .into_iter()
            .flat_map(|block| begins(block.text));
        Part {
            page,
            name,
            text,
            title: words(name),
            explains: explains.collect(),
            words: counts,
        }
    });
    parts.collect()
}

/// The words that a line of a table or a point of a list begins with.
fn begins(line: &str) -> Vec<String> {
    let first = match line.strip_prefix("| ") {
        Some(row) => row.split(" | ").next(),
        None => line
            .strip_prefix("- ")
            .and_then(|point| match point.strip_prefix("**") {
                Some(bold) => bold.split("**").next(),
                None => point.strip_prefix('`')?.split('`').next(),
            }),
    };
    first.map(words).unwrap_or_default()
}

fn blocks(text: &str) -> Vec<Block<'_>> {
    let (mut blocks, mut above, mut start, mut at, mut code) = (vec![], "", 0, 0, false);
    let mut lines = text.split_inclusive('\n').peekable();
    while let Some(line) = lines.next() {
        code ^= line.starts_with("```") || line.starts_with("~~~");
        at += line.len();
        let next = lines.peek().copied().unwrap_or_default();
        let row = !code && line.starts_with('|');
        // The names of the columns go with the line below them.
        if row && above.is_empty() {
            let rule = lines.next().unwrap_or_default();
            at += rule.len();
            (above, start) = (&text[start..at], at);
            continue;
        }
        let ends = row || next.trim().is_empty() || next.starts_with("- ") || next.is_empty();
        if ends && !code {
            let block = &text[start..at];
            if !block.trim().is_empty() {
                blocks.push(Block { above, text: block });
            }
            start = at;
        }
        if !next.starts_with('|') {
            above = "";
        }
    }
    blocks
}

/// A text as a terminal shows it. A link to another page is only its words,
/// because `frag docs` finds that page by them.
fn plain(text: &str) -> String {
    let (mut said, mut rest, mut code) = (String::new(), text, false);
    while let Some(at) = rest.find(['`', '[']) {
        let (before, here) = rest.split_at(at);
        said += before;
        if here.starts_with('`') {
            let ticks = here.len() - here.trim_start_matches('`').len();
            code ^= true;
            said += &here[..ticks];
            rest = &here[ticks..];
            continue;
        }
        let link = here
            .find("](")
            .and_then(|end| Some((end, end + here[end..].find(')')?)));
        match link {
            Some((words, end))
                if !code
                    && !here[1..words].contains(['[', '\n'])
                    && !here[words + 2..].starts_with("http") =>
            {
                // It can have code of its own.
                said += &here[1..words];
                rest = &here[end + 1..];
            }
            _ => {
                said.push('[');
                rest = &here[1..];
            }
        }
    }
    said + rest
}

/// What went wrong, without the JSON around it and the place in the file.
fn message(asked: &str) -> String {
    let said = serde_json::from_str::<Value>(asked).ok();
    let said = said.and_then(|said| Some(said["error"].as_str()?.to_owned()));
    let said = said.unwrap_or_else(|| asked.to_owned());
    let mut rest = said.as_str();
    while let Some((place, after)) = rest.split_once(": ")
        && (place.starts_with("Near `")
            || !place.contains(' ') && (place.contains(".shr") || place == "error"))
    {
        rest = after;
    }
    rest.to_owned()
}

/// The word that the compiler doesn't know, if that is what it says.
fn unknown(message: &str) -> Option<&str> {
    let kinds = [
        "Unknown element ",
        "Unknown value ",
        "Unknown type ",
        "Unknown statement or table ",
    ];
    let mut found = kinds.iter().filter_map(|kind| message.split_once(kind));
    let (_, rest) = found.next()?;
    let rest = rest.trim_start_matches('`');
    let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '_'));
    let (word, after) = rest.split_at(end.unwrap_or(rest.len()));
    // Of `jobs.insert` it knows the first word.
    let more = after.strip_prefix('.');
    let more = more.is_some_and(|after| after.starts_with(char::is_alphanumeric));
    (!more).then_some(word)
}

impl<'a> Guides<'a> {
    fn new(frag: &'a Command) -> Self {
        // The map and the page for beginners say what is elsewhere.
        let pages = PAGES
            .iter()
            .filter(|(page, _)| !["README", "start"].contains(page));
        let parts: Vec<_> = pages.flat_map(|(page, text)| parts(page, text)).collect();
        let entries = WORDS.split("\n\n").filter_map(|entry| {
            let mut lines = entry.lines().filter(|line| !line.starts_with("//"));
            let known = lines.next()?;
            let (places, says): (Vec<_>, Vec<_>) = lines.partition(|line| line.starts_with("> "));
            let places = places.iter().filter_map(|place| {
                let (page, name) = place[2..].split_once(": ")?;
                let (name, about) = match name.split_once(" (") {
                    Some((name, about)) => (name, words(about)),
                    None => (name, vec![]),
                };
                let fits = |part: &Part| part.page == page && part.name == name;
                Some((parts.iter().position(fits)?, about))
            });
            Some(Entry {
                names: known.split(", ").collect(),
                words: known.split(", ").map(words).collect(),
                says: says.join("\n"),
                parts: places.collect(),
            })
        });
        let entries = entries.collect();
        Self {
            frag,
            parts,
            entries,
        }
    }

    /// What to print, and whether there was anything about it.
    fn answer(&self, asked: &str) -> (String, bool) {
        if asked.is_empty() {
            return (start().into(), true);
        }
        let file = asked.strip_prefix("docs/").unwrap_or(asked);
        if let Some(text) = file.strip_suffix(".md").and_then(page) {
            return (text.into(), true);
        }
        let said = message(asked);
        // `Missing jobs #7` has the name of a table and an ID.
        let gone = |rest: &str| {
            rest.split_once(" #")
                .is_some_and(|(table, _)| !table.contains(' '))
        };
        if said.strip_prefix("Missing ").is_some_and(gone) {
            return self.about("missing row");
        }
        let word = unknown(&said).filter(|word| self.knows(word));
        self.about(word.unwrap_or(&said))
    }

    /// Whether this one word leads somewhere.
    fn knows(&self, word: &str) -> bool {
        let words = words(word);
        habit(word).is_some()
            || self
                .entries
                .iter()
                .any(|entry| entry.words.contains(&words))
            || self
                .parts
                .iter()
                .any(|part| part.explains.contains(&words[0]))
    }

    /// How much it says about a part that it has this word.
    fn weight(&self, word: &str) -> f64 {
        let with = |part: &&Part| part.words.contains_key(word);
        let with = self.parts.iter().filter(with).count() as f64;
        (1.0 + self.parts.len() as f64 / (1.0 + with)).ln()
    }

    fn question<'q>(&'q self, asked: &'q str) -> Question<'q> {
        let command = |name: &str| self.frag.find_subcommand(name);
        let asked = match asked.strip_prefix("frag ") {
            Some(name) if command(name).is_some() => name,
            _ => asked,
        };
        let (all, small) = (words(asked), words(SMALL));
        let telling = all.iter().filter(|word| !small.contains(word));
        let mut telling: BTreeSet<_> = telling.cloned().collect();
        // `for` and `if` are small words, until somebody asks for them.
        if telling.is_empty() {
            telling = all.iter().cloned().collect();
        }
        let telling = telling.into_iter().map(|word| {
            let weight = self.weight(&word);
            (word, weight)
        });
        Question {
            asked,
            telling: telling.collect(),
            command: command(asked),
            words: all,
        }
    }

    /// The entries that the question has a name of, the best one first. In more
    /// words it says more.
    fn known(&self, question: &Question) -> Vec<Known<'_>> {
        let small = words(SMALL);
        let known = self.entries.iter().filter_map(|entry| {
            let whole = |phrase: &Vec<String>| {
                let mut telling = question.telling.iter();
                telling.all(|(word, _)| phrase.contains(word))
            };
            let phrases = entry.words.iter();
            let phrases = phrases.filter(|phrase| has(&question.words, phrase));
            let phrase = phrases.max_by_key(|phrase| (whole(phrase), phrase.len()))?;
            let whole = whole(phrase);
            if !whole && phrase.iter().all(|word| small.contains(word)) {
                return None;
            }
            let weight: f64 = phrase.iter().map(|word| self.weight(word)).sum();
            let weight = weight * phrase.len() as f64;
            Some(Known {
                entry,
                whole,
                weight,
            })
        });
        let mut known: Vec<_> = known.collect();
        known.sort_by(|a, b| {
            let whole = b.whole.cmp(&a.whole);
            whole.then(b.weight.total_cmp(&a.weight))
        });
        known
    }

    fn fit(&self, at: usize, question: &Question, known: &[Known]) -> Fit {
        let part = &self.parts[at];
        let (mut score, mut there, mut total) = (0.0, 0.0, 0.0);
        for (word, weight) in &question.telling {
            total += weight;
            let Some(count) = part.words.get(word) else {
                continue;
            };
            there += weight;
            let named = f64::from(part.title.contains(word));
            let explained = f64::from(part.explains.contains(word));
            let often = (*count as f64).ln() / 2.0;
            score += weight * (1.0 + often + 3.0 * named + 2.0 * explained);
        }
        there /= total;
        let page = PAGES.iter().position(|(page, _)| *page == part.page);
        let page = page.unwrap_or(PAGES.len()) as f64;
        let long = part.text.len() as f64;
        score *= there / (1.0 + long / 10000.0) / (1.0 + page / 20.0);
        // It has a word of almost everything.
        if part.name == "Common mistakes" {
            score /= 4.0;
        }

        // Somebody asks for this heading, also as `More` writes it.
        let called = [words(part.page), part.title.clone()].concat();
        let mut sure: f64 = match () {
            _ if part.title == question.words => 300.0,
            _ if called == question.words => 1000.0,
            _ => 0.0,
        };
        if let Some(command) = question.command {
            let times = part.runs(command.get_name());
            sure = sure.max((times.min(1) * 50 + times) as f64);
        }
        for Known {
            entry,
            whole,
            weight,
        } in known
        {
            let place = entry.parts.iter().position(|(part, _)| *part == at);
            let Some(place) = place else {
                continue;
            };
            let exactly = |name: &&str| name.eq_ignore_ascii_case(question.asked);
            sure = sure.max(match (whole, place) {
                (true, 0) if entry.names.iter().any(exactly) => 600.0,
                (true, 0) if entry.words.contains(&question.words) => 500.0,
                // Less than a heading in the same words.
                (true, 0) => 250.0,
                (true, place) => 100.0 - place as f64,
                (false, place) => 4.0 * weight / (1.0 + place as f64),
            });
        }
        Fit {
            at,
            score,
            sure,
            there,
        }
    }

    fn about(&self, asked: &str) -> (String, bool) {
        let question = self.question(asked);
        let known = self.known(&question);
        let parts = 0..self.parts.len();
        let mut fits: Vec<_> = parts.map(|at| self.fit(at, &question, &known)).collect();
        fits.sort_by(|a, b| (b.score + b.sure).total_cmp(&(a.score + a.sure)));
        let best = &fits[0];
        let place = |entry: &&Entry| entry.parts.iter().any(|(part, _)| *part == best.at);
        // In a long message, a single word can be about anything.
        let short = question.telling.len() < 6;
        let phrase = |entry: &&Entry| {
            let mut phrases = entry.words.iter().filter(|phrase| phrase.len() > 1);
            short || phrases.any(|phrase| has(&question.words, phrase))
        };
        let entry = known
            .first()
            .filter(|known| known.whole || place(&known.entry) && phrase(&known.entry));
        let entry = entry.map(|known| known.entry);

        let mut said = self.first(&question, entry);
        if best.sure == 0.0 && (best.score == 0.0 || best.there < 0.5) {
            return match said.is_empty() {
                true => (self.nothing(question.asked), false),
                false => (said, true),
            };
        }
        let part = &self.parts[best.at];
        let command = question.command.map(|command| {
            let (name, about) = (command.get_name(), command.get_about());
            let about = about.map(ToString::to_string).unwrap_or_default();
            let line = format!("`frag {name}`: {about}. `frag {name} --help` has its options.\n");
            // `search` is a part of a page first, and also a command.
            (part.runs(name) > 0, line)
        });
        if let Some((true, line)) = &command {
            said += &format!("{line}\n");
        }
        said += &format!("From docs/{}.md\n\n", part.page);
        let lines = entry.and_then(|entry| {
            let mut parts = entry.parts.iter();
            parts.find(|(part, about)| *part == best.at && !about.is_empty())
        });
        if let Some((_, about)) = lines {
            said += &some(part.text, about);
        } else if part.text.len() <= MOST {
            said += &format!("{}\n", plain(part.text));
        } else {
            let telling = question.telling.iter().map(|(word, _)| word);
            let about = telling.filter(|word| !part.title.contains(word));
            said += &some(part.text, &about.cloned().collect::<Vec<_>>());
        }
        let others = fits[1..]
            .iter()
            .filter(|fit| fit.sure > 0.0 || best.score > 0.0 && fit.score > best.score * 0.4);
        let others: Vec<_> = others.take(5).map(|fit| self.command(fit.at)).collect();
        if !others.is_empty() {
            said += &format!("\nMore:\n  {}\n", others.join("\n  "));
        }
        if let Some((false, line)) = command {
            said += &format!("\n{line}");
        }
        (said, true)
    }

    /// What comes before the part: what isn't there and what to do then, or what
    /// to write in place of it.
    fn first(&self, question: &Question, entry: Option<&Entry>) -> String {
        let says = entry.map(|entry| entry.says.clone());
        let says = says.filter(|says| !says.is_empty());
        let says = says
            .or_else(|| self.mistake(&question.words))
            .or_else(|| habit(question.asked).map(str::to_owned));
        says.map(|says| says + "\n\n").unwrap_or_default()
    }

    /// What the table of mistakes says about this one word.
    fn mistake(&self, asked: &[String]) -> Option<String> {
        let [word] = asked else {
            return None;
        };
        let part = self.parts.iter();
        let part = part.clone().find(|part| part.name == "Common mistakes")?;
        // Only what is written wrong there, and not the words around it.
        let wrong = |row: &Block| {
            let first = row.text.split(" | ").next().unwrap_or_default();
            let code = first.split('`').skip(1).step_by(2);
            code.flat_map(words).any(|known| known == *word)
        };
        let rows = blocks(part.text).into_iter();
        let rows = rows.filter(|row| !row.above.is_empty() && wrong(row));
        let rows: Vec<_> = rows.collect();
        let [row] = &rows[..] else {
            return None;
        };
        let (wrong, right) = row.text.trim().trim_matches('|').trim().split_once(" | ")?;
        let end = if right.ends_with('.') { "" } else { "." };
        Some(plain(&format!("Instead of {wrong}, write {right}{end}")).replace("\\|", "|"))
    }

    /// What to type for this part.
    fn command(&self, at: usize) -> String {
        let part = &self.parts[at];
        let same = |other: &&Part| other.title == part.title;
        let called = |entry: &Entry| entry.words.contains(&part.title);
        let alone = self.parts.iter().filter(same).count() == 1;
        let name = match alone && !self.entries.iter().any(called) {
            true => part.name.to_owned(),
            false => format!("{} {}", part.page, part.name),
        };
        let name = name.replace('`', "").replace('"', "\\\"");
        format!("frag docs \"{name}\"")
    }

    /// The words that are closest to one that nothing is about.
    fn nothing(&self, asked: &str) -> String {
        let names = self.entries.iter().flat_map(|entry| entry.names.clone());
        let names = names.chain(self.parts.iter().map(|part| part.name));
        let names = names.chain(self.frag.get_subcommands().map(Command::get_name));
        let mut near: Vec<_> = names.map(|name| (alike(asked, name), name)).collect();
        near.retain(|(score, _)| *score >= 30);
        near.sort_by_key(|(score, name)| (std::cmp::Reverse(*score), *name));
        near.dedup();
        let mut said = format!("Nothing in the docs is about \"{asked}\".\n");
        if !near.is_empty() {
            said += "The nearest words:\n";
            for (_, name) in near.iter().take(5) {
                said += &format!("  frag docs \"{name}\"\n");
            }
        }
        said + "`frag docs` alone has what most apps need.\n"
    }
}

/// The heading and the lines about these words, or the beginning if there are
/// none.
fn some(text: &str, about: &[String]) -> String {
    let blocks = blocks(text);
    let fits = |block: &Block| {
        let (known, first) = (words(block.text), begins(block.text));
        let of = |words: &[String]| about.iter().filter(|word| words.contains(word)).count();
        of(&known) + 3 * of(&first)
    };
    let mut order: Vec<_> = blocks.iter().map(fits).enumerate().skip(1).collect();
    let none = order.iter().all(|(_, fit)| *fit == 0);
    if !none {
        order.retain(|(_, fit)| *fit > 0);
        order.sort_by_key(|(_, fit)| std::cmp::Reverse(*fit));
    }
    let (mut room, mut kept) = (MOST, BTreeSet::from([0]));
    for (at, _) in order {
        match room.checked_sub(blocks[at].text.len()) {
            Some(rest) => room = rest,
            // The beginning goes on until there is no room.
            None if none => break,
            None => continue,
        }
        kept.insert(at);
    }
    let (mut said, mut above) = (String::new(), "");
    for block in kept.iter().map(|at| &blocks[*at]) {
        // The lines of one table stay together, below the names of its columns.
        if block.above.is_empty() || block.above != above {
            said = format!("{}\n\n{}", said.trim_end(), block.above.trim_start());
        }
        above = block.above;
        said += block.text.trim_start();
        if !said.ends_with('\n') {
            said.push('\n');
        }
    }
    let said = plain(said.trim_start());
    if none && kept.len() < blocks.len() {
        return said
            + "\nThat is the beginning of it. Ask for one word to see the lines about that.\n";
    }
    said
}

#[cfg(test)]
mod tests;
