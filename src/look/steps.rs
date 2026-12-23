//! The steps after `frag look`, and what they are about on the page.
use super::{
    find::{closest, folded, quoted},
    page::{Kind, Page, Spot},
};
use anyhow::{Result, bail, ensure};
use shrapnel::{language::is_person, room::clock};
use std::path::PathBuf;

pub enum Step {
    Open(String),
    Fill(String),
    Press(String),
    Find(String),
    Undo,
    Redo,
    Me(String),
    Now(String),
    Look,
    Picture(PathBuf),
}

const KNOWN: &str = "Steps are `open TAB`, `fill FIELD: VALUE`, `press BUTTON`, `find TEXT`, `undo`, `redo`, `me NAME`, `now 2026-07-04T14:05`, `look` and `picture NAME.png`, each in quotes";

/// Whether somebody means a step with this, and not a file.
pub fn is_step(text: &str) -> bool {
    const WORDS: [&str; 10] = [
        "open", "fill", "press", "find", "undo", "redo", "me", "now", "look", "picture",
    ];
    let first = text.split_whitespace().next().unwrap_or_default();
    WORDS.contains(&first) && !std::path::Path::new(text).exists()
}

impl Step {
    pub fn read(text: &str) -> Result<Self> {
        let trimmed = text.trim();
        let (word, rest) = trimmed
            .split_once(char::is_whitespace)
            .unwrap_or((trimmed, ""));
        let rest = rest.trim();
        // Somebody can put quotes around a name as well.
        let bare = ["\"\"", "“”", "''"].iter().find_map(|quotes| {
            let mut quotes = quotes.chars();
            let inside = rest.strip_prefix(quotes.next()?)?;
            let inside = inside.strip_suffix(quotes.next()?)?;
            (!inside.contains('"')).then_some(inside)
        });
        let named = bare.unwrap_or(rest).to_owned();
        let needs = |what: &str| -> Result<()> {
            ensure!(!rest.is_empty(), "Write `{word} {what}`.");
            Ok(())
        };
        Ok(match word {
            "open" => {
                needs("TAB")?;
                Self::Open(named)
            }
            "fill" => {
                ensure!(
                    rest.contains(':'),
                    "Write `fill FIELD: VALUE`, with a colon, in place of `{trimmed}`."
                );
                Self::Fill(rest.into())
            }
            "press" => {
                needs("BUTTON")?;
                Self::Press(named)
            }
            "find" => Self::Find(named),
            "me" => {
                ensure!(
                    is_person(&named),
                    "Write who it is as `me Maya`. A name has 1 to 60 characters."
                );
                Self::Me(named)
            }
            "now" => match moment(rest) {
                Some(moment) => Self::Now(moment),
                None => bail!("Write a moment as `now 2026-07-04T14:05`."),
            },
            "picture" => {
                needs("NAME.png")?;
                Self::Picture(png(PathBuf::from(named))?)
            }
            "undo" | "redo" | "look" => {
                ensure!(rest.is_empty(), "Write only `{word}`.");
                match word {
                    "undo" => Self::Undo,
                    "redo" => Self::Redo,
                    _ => Self::Look,
                }
            }
            _ => bail!("`{trimmed}` is no step. {KNOWN}."),
        })
    }
}

/// A page writes one as 2026-07-04 14:05, so a step can too.
pub fn moment(text: &str) -> Option<String> {
    clock::moment(&text.replacen(' ', "T", 1))
}

pub fn png(path: PathBuf) -> Result<PathBuf> {
    ensure!(
        path.extension().is_some_and(|ending| ending == "png"),
        "A picture is a .png file, as in `{}`.",
        path.with_extension("png").display()
    );
    Ok(path)
}

/// What a step can be about.
pub const PRESSES: &[Kind] = &[
    Kind::Button,
    Kind::Form,
    Kind::Copy,
    Kind::Save,
    Kind::Print,
    Kind::Approve,
];
pub const OPENS: &[Kind] = &[Kind::Tab, Kind::Details];
const FIELDS: &[Kind] = &[Kind::Field];
const SEARCHES: &[Kind] = &[Kind::Search];

/// How well these words fit a text, if they do. The best one is 0.
fn fits(text: &str, wanted: &str) -> Option<u8> {
    match folded(text) {
        text if text == wanted => Some(0),
        text if text.starts_with(wanted) => Some(1),
        text if text.contains(wanted) => Some(2),
        _ => None,
    }
}

/// The same for the words around something, from 0 to 11. If two fit as well,
/// the one in sight comes first. After that it is the one with this as its own
/// detail, or as the name of the form that a field is in.
fn around(spot: &Spot, wanted: &str) -> Option<u8> {
    let wanted = folded(wanted);
    if wanted.is_empty() {
        return None;
    }
    let texts = std::iter::once(&spot.detail).chain(&spot.around);
    let hidden = u8::from(!spot.shown);
    let near = texts.enumerate().filter_map(|(at, text)| {
        let other = u8::from(at > spot.own);
        Some(fits(text, &wanted)? * 4 + hidden * 2 + other)
    });
    near.min()
}

/// How well a name in a step fits this. The whole name comes first, then the
/// name with a detail, and then the start of it.
fn score(spot: &Spot, wanted: &str) -> Option<u8> {
    let wanted = folded(wanted);
    if wanted.is_empty() {
        return None;
    }
    let name = folded(&spot.name);
    let told = |between: &str| folded(&format!("{}{between}{}", spot.name, spot.detail));
    if [name.clone(), told(": "), told(" · ")].contains(&wanted) {
        return Some(0);
    }
    let parts = wanted.match_indices(':').filter_map(|(at, _)| {
        let (label, detail) = (wanted[..at].trim(), &wanted[at + 1..]);
        let near = around(spot, detail)?;
        match () {
            _ if label == name => Some(1 + near),
            _ if name.starts_with(label) && !label.is_empty() => Some(14 + near),
            _ => None,
        }
    });
    let start = name.starts_with(&wanted) || told(": ").starts_with(&wanted);
    parts.chain(start.then_some(13)).min()
}

pub enum Miss {
    None,
    /// Which ones fit equally well.
    Many(Vec<usize>),
}

/// The one thing on the page that these words are about.
fn one(page: &Page, kinds: &[Kind], wanted: &str) -> Result<usize, Miss> {
    match exactly(page, kinds, wanted) {
        Err(Miss::None) => {}
        found => return found,
    }
    // `Fern > Done`, from the outside in.
    let mut parts: Vec<_> = wanted.split('>').map(str::trim).collect();
    let last = parts.pop().unwrap_or_default();
    if !parts.is_empty() && !last.is_empty() {
        let place = |spot: &Spot| -> Option<u8> {
            let near = parts.iter().map(|part| around(spot, part));
            near.sum()
        };
        let best = page.spots.iter().filter(|spot| kinds.contains(&spot.kind));
        let best = best.filter(|spot| score(spot, last).is_some());
        let best = best.filter_map(place).min();
        if let Some(best) = best {
            return pick(page, kinds, last, |spot| place(spot) == Some(best));
        }
    }
    // `Done #2` is the second one of those.
    if let Some((name, number)) = wanted.rsplit_once('#')
        && let Ok(number) = number.trim().parse::<usize>()
        && let Err(Miss::Many(some)) = one(page, kinds, name.trim())
        && let Some(spot) = number.checked_sub(1).and_then(|at| some.get(at))
    {
        return Ok(*spot);
    }
    Err(Miss::None)
}

fn exactly(page: &Page, kinds: &[Kind], wanted: &str) -> Result<usize, Miss> {
    pick(page, kinds, wanted, |_| true)
}

fn pick(
    page: &Page,
    kinds: &[Kind],
    wanted: &str,
    there: impl Fn(&Spot) -> bool,
) -> Result<usize, Miss> {
    let spots = page.spots.iter().enumerate();
    let spots = spots.filter(|(_, spot)| kinds.contains(&spot.kind) && there(spot));
    let scored = spots.filter_map(|(at, spot)| Some((score(spot, wanted)?, at)));
    let scored: Vec<_> = scored.collect();
    let Some(best) = scored.iter().map(|(score, _)| *score).min() else {
        return Err(Miss::None);
    };
    let best = scored.into_iter().filter(|(score, _)| *score == best);
    let mut found: Vec<_> = best.map(|(_, at)| at).collect();
    // People press what is in front of them, and fill in the form that they
    // are in.
    let mut prefer = |yes: &dyn Fn(&Spot) -> bool| {
        if found.iter().any(|at| yes(&page.spots[*at])) {
            found.retain(|at| yes(&page.spots[*at]));
        }
    };
    prefer(&|spot| spot.covered.is_none());
    prefer(&|spot| spot.shown);
    prefer(&|spot| !spot.away);
    prefer(&|spot| spot.kind == Kind::Field && page.is_current(spot));
    prefer(&|spot| !page.is_open(spot));
    // Two of the same make the same decision.
    let mut does: Vec<&str> = vec![];
    found.retain(|at| {
        let same = &page.spots[*at].does;
        let fresh = !does.contains(&same.as_str());
        does.push(same);
        fresh
    });
    match found[..] {
        [one] => Ok(one),
        _ => Err(Miss::Many(found)),
    }
}

/// The shortest name that is only about this one.
fn spell(page: &Page, kinds: &[Kind], at: usize, wanted: &str) -> String {
    let spot = &page.spots[at];
    let whole = spot.whole();
    let words = spot.around.iter().filter(|text| {
        let long = text.chars().count() > 60 || text.contains(['\n', '>']);
        !long && !text.trim().is_empty()
    });
    let words: Vec<_> = words.take(12).collect();
    let mut names = vec![whole.clone()];
    if spot.kind != Kind::Field {
        names.extend(words.iter().map(|word| format!("{}: {word}", spot.name)));
    }
    names.extend(words.iter().map(|word| format!("{word} > {whole}")));
    let that = |name: &String| matches!(one(page, kinds, name), Ok(found) if found == at);
    if let Some(name) = names.into_iter().find(that) {
        return name;
    }
    let place = match one(page, kinds, wanted) {
        Err(Miss::Many(some)) => some.iter().position(|other| *other == at),
        _ => None,
    };
    format!("{wanted} #{}", place.unwrap_or(0) + 1)
}

fn listed(
    page: &Page,
    kinds: &[Kind],
    some: &[usize],
    wanted: &str,
    step: &str,
    end: &str,
) -> String {
    const MOST: usize = 8;
    let count = some.len();
    let mut text = format!("{count} fit {}. Write which one you mean:", quoted(wanted));
    // A tab and something that is folded can have one name.
    let tab = |at: &usize| page.spots[*at].kind == Kind::Tab;
    let mixed = some.iter().any(tab) && !some.iter().all(tab);
    for at in some.iter().take(MOST) {
        let name = spell(page, kinds, *at, wanted);
        let what = match (mixed, tab(at)) {
            (false, _) => "",
            (_, true) => "  (the tab)",
            _ => "  (folded)",
        };
        text += &format!("\n  {step} {name}{end}{what}");
    }
    if some.len() > MOST {
        text += &format!("\n  … and {} more", some.len() - MOST);
    }
    text
}

fn names<'p>(page: &'p Page, kinds: &'p [Kind]) -> Vec<String> {
    let spots = page.spots.iter();
    let spots = spots.filter(|spot| kinds.contains(&spot.kind));
    spots.map(Spot::whole).collect()
}

fn near(page: &Page, kinds: &[Kind], wanted: &str) -> String {
    closest(wanted, names(page, kinds).iter().map(String::as_str))
}

/// Whether the search leaves it in sight.
fn uncovered(page: &Page, at: usize) -> Result<usize, String> {
    match &page.spots[at].covered {
        None => Ok(at),
        Some(typed) => Err(format!(
            "The search for {} hides {}. `find` without a text shows everything again.",
            quoted(typed),
            quoted(&page.spots[at].whole())
        )),
    }
}

pub fn to_press(page: &Page, wanted: &str) -> Result<usize, String> {
    match one(page, PRESSES, wanted) {
        Ok(at) => return uncovered(page, at),
        Err(Miss::Many(some)) => return Err(listed(page, PRESSES, &some, wanted, "press", "")),
        Err(Miss::None) => {}
    }
    // Somebody clicks on a tab as well.
    if let Ok(at) = one(page, OPENS, wanted) {
        return uncovered(page, at);
    }
    let named = |kinds| {
        one(page, kinds, wanted)
            .ok()
            .map(|at| page.spots[at].whole())
    };
    let instead = match (named(FIELDS), named(SEARCHES)) {
        (Some(name), _) => {
            let told = quoted(&name);
            format!("{told} is a field. Write `fill {name}: VALUE`.")
        }
        (_, Some(name)) => format!("{} is a search. Write `find TEXT`.", quoted(&name)),
        _ if names(page, PRESSES).is_empty() => "The page has no buttons now.".into(),
        _ => near(page, PRESSES, wanted),
    };
    let wanted = quoted(wanted);
    Err(format!("There is no button {wanted}. {instead}"))
}

pub fn to_open(page: &Page, wanted: &str) -> Result<usize, String> {
    match one(page, OPENS, wanted) {
        Ok(at) => return uncovered(page, at),
        Err(Miss::Many(some)) => return Err(listed(page, OPENS, &some, wanted, "open", "")),
        Err(Miss::None) => {}
    }
    let instead = match one(page, PRESSES, wanted) {
        Ok(at) => {
            let name = page.spots[at].whole();
            format!("{} is a button. Write `press {name}`.", quoted(&name))
        }
        _ if names(page, OPENS).is_empty() => "The page has no tabs and nothing folded.".into(),
        _ => near(page, OPENS, wanted),
    };
    let wanted = quoted(wanted);
    Err(format!("There is no tab {wanted} to open. {instead}"))
}

/// The search, and what to look for in it.
pub fn to_find<'w>(page: &Page, wanted: &'w str) -> Result<(usize, &'w str), String> {
    let of = |miss, name: &str, text: &str| match miss {
        Miss::Many(some) => listed(page, SEARCHES, &some, name, "find", &format!(" > {text}")),
        Miss::None => "The page has no search.".into(),
    };
    if let Some((name, text)) = wanted.split_once('>')
        && let Ok(at) = one(page, SEARCHES, name.trim())
    {
        return Ok((uncovered(page, at)?, text.trim()));
    }
    // Any of them, or else the one in sight.
    let all: Vec<_> = page.spots.iter().enumerate().collect();
    let all: Vec<_> = all
        .into_iter()
        .filter(|(_, spot)| spot.kind == Kind::Search)
        .collect();
    let shown: Vec<_> = all.iter().filter(|(_, spot)| spot.shown).collect();
    match (&all[..], &shown[..]) {
        ([(at, _)], _) | (_, [(at, _)]) => Ok((*at, wanted)),
        ([], _) => Err(of(Miss::None, "", "")),
        _ => {
            let some = if shown.is_empty() {
                all.iter().map(|(at, _)| *at).collect()
            } else {
                shown.iter().map(|(at, _)| *at).collect()
            };
            Err(of(Miss::Many(some), "the search", wanted))
        }
    }
}

/// The field, and what goes into it. Both can have a colon.
pub fn to_fill<'w>(page: &Page, wanted: &'w str) -> Result<(usize, &'w str), String> {
    let halves = wanted
        .match_indices(':')
        // Somebody can put quotes around the name.
        .map(|(at, _)| {
            (
                wanted[..at].trim().trim_matches('"'),
                wanted[at + 1..].trim(),
            )
        });
    let mut many = None;
    let mut found = vec![];
    for (name, text) in halves {
        match one(page, FIELDS, name) {
            Ok(at) => found.push((at, name, text)),
            Err(Miss::Many(some)) => many = many.or(Some((some, name, text))),
            Err(Miss::None) => {}
        }
    }
    let exact = |(at, name, _): &&(usize, &str, &str)| {
        let last = name.rsplit('>').next().unwrap_or_default();
        folded(&page.spots[*at].name) == folded(last)
    };
    if let Some((at, _, text)) = found.iter().find(exact).or(found.first()) {
        return Ok((uncovered(page, *at)?, text));
    }
    if let Some((some, name, text)) = many {
        return Err(listed(
            page,
            FIELDS,
            &some,
            name,
            "fill",
            &format!(": {text}"),
        ));
    }
    let (name, text) = wanted.split_once(':').unwrap_or((wanted, ""));
    let instead = match () {
        _ if one(page, SEARCHES, name).is_ok() => {
            let told = quoted(name);
            format!("{told} is a search. Write `find {}`.", text.trim())
        }
        _ if names(page, FIELDS).is_empty() => "The page has nothing to fill in now.".into(),
        _ => near(page, FIELDS, name),
    };
    let name = quoted(name);
    Err(format!("There is no field {name}. {instead}"))
}
