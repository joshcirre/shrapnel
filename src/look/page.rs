//! The page as somebody has it in front of them: the server's page, with the tab
//! that is open, what is unfolded, what is in the fields and what they look for.
use super::{
    enter::{Field, Lists, digits_of, length, sample},
    find::{Sieve, quoted},
};
use serde_json::{Value, json};
use shrapnel::runtime::{decimal, measured};
use std::collections::BTreeMap;

/// Rows of a table or things in a list. `--all` shows the rest.
const ROWS: usize = 20;
/// Words to choose from.
const WORDS: usize = 10;

/// One part of the page.
pub struct Part<'a> {
    pub node: &'a Value,
    /// Counts the parts of a page, from its top.
    pub number: usize,
    pub parts: Vec<Part<'a>>,
}

impl<'a> Part<'a> {
    fn new(node: &'a Value, count: &mut usize) -> Self {
        let number = *count;
        *count += 1;
        let parts = node["children"].as_array().into_iter().flatten();
        Self {
            node,
            number,
            parts: parts.map(|node| Self::new(node, count)).collect(),
        }
    }

    pub fn kind(&self) -> &'a str {
        self.word("kind")
    }

    pub fn text(&self) -> &'a str {
        self.word("text")
    }

    fn word(&self, key: &str) -> &'a str {
        self.node[key].as_str().unwrap_or_default()
    }

    pub fn cells(&self) -> impl Iterator<Item = &'a str> {
        let cells = self.node["cells"].as_array().into_iter().flatten();
        cells.filter_map(Value::as_str)
    }

    /// Whether other parts can be in it.
    pub fn holds(&self) -> bool {
        self.node["children"].is_array() || self.node["cells"].is_array()
    }

    pub fn is_choice(&self) -> bool {
        ["button", "form"].contains(&self.kind())
    }

    fn choices(&self) -> Vec<usize> {
        match self.node["index"].as_u64().filter(|_| self.is_choice()) {
            Some(index) => vec![index as usize],
            None => self.parts.iter().flat_map(Part::choices).collect(),
        }
    }

    /// The name of a row: the first thing in it that isn't a number.
    fn about(&self, right: &[Value]) -> &'a str {
        let mut cells = self.cells().enumerate();
        let words =
            |(at, text): &(usize, &str)| !right.contains(&json!(at)) && !text.trim().is_empty();
        let first = cells.find(words).map(|(_, text)| text);
        let first = first.or_else(|| self.cells().find(|text| !text.is_empty()));
        first.unwrap_or_default()
    }

    /// The words that belong with a button in this, nearest first.
    fn says(&self) -> Vec<String> {
        let mut said: Vec<_> = self.cells().map(str::to_owned).collect();
        for part in &self.parts {
            match part.kind() {
                "title" | "heading" | "label" | "text" | "badge" | "code" => {
                    said.push(part.text().into());
                }
                "fact" => {
                    said.push(part.word("value").into());
                    said.push(format!("{}: {}", part.text(), part.word("value")));
                }
                "tabs" | "details" | "search" => {}
                _ if part.choices().is_empty() => said.extend(part.says()),
                _ => {}
            }
        }
        said.retain(|text| !text.trim().is_empty() && text.len() < 300);
        said
    }
}

/// The first words in a block tell one row of a list from the next.
fn first_words<'a>(parts: &[Part<'a>]) -> Option<&'a str> {
    let texts = parts.iter().filter_map(|part| match part.kind() {
        "button" | "form" | "copy" | "save" | "tabs" | "details" | "search" => None,
        _ => match part.cells().find(|text| !text.is_empty()) {
            None if part.parts.is_empty() => Some(part.text()),
            None => first_words(&part.parts),
            cell => cell,
        },
    });
    let mut texts = texts.filter(|text| !text.is_empty());
    texts.next()
}

/// "Paid (3)" is the same tab once it says "Paid (4)".
fn loose(text: &str) -> String {
    let mut plain = String::new();
    for letter in text.chars() {
        match letter.is_ascii_digit() {
            true if plain.ends_with('#') => {}
            true => plain.push('#'),
            false => plain.push(letter),
        }
    }
    plain
}

/// What somebody did with the page that decides nothing. It stays when the page
/// is drawn again.
#[derive(Clone, Default)]
pub struct Hands {
    /// The tab that is open, by where its tabs are.
    tabs: BTreeMap<String, Tab>,
    folds: Vec<Fold>,
    /// By the key of the form, and the name of the field.
    pub typed: BTreeMap<(String, String), String>,
    looked: BTreeMap<String, String>,
    /// The form that they filled something in last.
    pub form: Option<String>,
    /// The `print` that they pressed last, by what it does.
    pub printed: Option<String>,
}

#[derive(Clone, PartialEq)]
struct Tab {
    name: String,
    at: usize,
    count: usize,
}

/// Something that unfolds, by its names: the place where it stands, and what it
/// decides first.
#[derive(Clone, PartialEq)]
struct Fold {
    place: String,
    decides: Option<String>,
}

/// What has to be open before somebody gets to a part.
#[derive(Clone)]
enum Door {
    Tab { block: String, tab: Tab },
    Fold(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Tab,
    Details,
    Button,
    Form,
    Field,
    Search,
    Copy,
    Save,
    Print,
    /// Of a draft that waits for somebody else.
    Approve,
}

/// Something that somebody can do something with.
pub struct Spot {
    pub kind: Kind,
    pub part: usize,
    pub name: String,
    pub detail: String,
    /// The words around it, nearest first. A field begins with the names of its
    /// form, and this is how many.
    pub around: Vec<String>,
    pub own: usize,
    doors: Vec<Door>,
    /// Whether nothing has to be opened for it.
    pub shown: bool,
    /// Whether another tab has to be opened for it.
    pub away: bool,
    /// The search that hides it.
    pub covered: Option<String>,
    /// The number of the choice or of the draft, and of the field in it.
    pub choice: usize,
    pub field: usize,
    /// The same for two that do the same.
    pub does: String,
}

impl Spot {
    /// `Lend it: Drill`, as a step has it.
    pub fn whole(&self) -> String {
        whole(&self.name, &self.detail)
    }
}

fn whole(name: &str, detail: &str) -> String {
    match detail.is_empty() {
        true => name.to_owned(),
        false => format!("{name}: {detail}"),
    }
}

pub struct Page<'a> {
    view: &'a Value,
    hands: &'a Hands,
    pub parts: Vec<Part<'a>>,
    pub spots: Vec<Spot>,
    /// The fields of each choice.
    pub fields: Vec<Vec<Field>>,
    /// What tells a form from the others, also on the next page.
    pub keys: Vec<String>,
    /// By the number of a part. A tab is open when it is the one in front.
    open: Vec<bool>,
    hidden: Vec<bool>,
    folds: BTreeMap<usize, Fold>,
    /// What is open by now, as this page calls it.
    front: BTreeMap<String, Tab>,
    unfolded: Vec<Fold>,
    /// What a search is about, with what it found.
    searches: BTreeMap<usize, (String, String, Option<Sieve>)>,
}

/// Where a part stands, on the way down to it.
#[derive(Clone, Default)]
struct Place {
    trail: Vec<String>,
    around: Vec<String>,
    doors: Vec<Door>,
    folded: bool,
    away: bool,
    covered: Option<String>,
}

impl Place {
    fn below(&self, words: Vec<String>) -> Self {
        let around = words.into_iter().chain(self.around.iter().cloned());
        Self {
            around: around.collect(),
            ..self.clone()
        }
    }
}

impl<'a> Page<'a> {
    pub fn new(view: &'a Value, hands: &'a Hands) -> Self {
        let mut count = 0;
        let elements = view["elements"].as_array().into_iter().flatten();
        let parts: Vec<_> = elements.map(|node| Part::new(node, &mut count)).collect();
        let mut lists = Lists::new(view);
        let choices = view["choices"].as_array().map_or(&[][..], Vec::as_slice);
        let fields = choices.iter().map(|choice| {
            let fields = choice["fields"].as_array().into_iter().flatten();
            fields.map(|field| Field::new(field, &mut lists)).collect()
        });
        let mut page = Self {
            view,
            hands,
            fields: fields.collect(),
            keys: keys(choices),
            spots: vec![],
            open: vec![false; count],
            hidden: vec![false; count],
            folds: BTreeMap::new(),
            front: BTreeMap::new(),
            unfolded: vec![],
            searches: BTreeMap::new(),
            parts: vec![],
        };
        page.name(&parts, &[]);
        page.unfold();
        let mut place = Place::default();
        page.walk(&parts, &mut place);
        page.parts = parts;
        page.drafts();
        page
    }

    /// These stand below everything else.
    fn drafts(&mut self) {
        let drafts = self.view["reviews"].as_array().into_iter().flatten();
        for draft in drafts.filter(|draft| draft["can_approve"] == true) {
            let number = draft["id"].as_u64().unwrap_or_default();
            self.spots.push(Spot {
                kind: Kind::Approve,
                part: usize::MAX,
                name: "Approve".into(),
                detail: format!("draft {number}"),
                around: vec![word(draft, "label").into(), word(draft, "detail").into()],
                own: 0,
                doors: vec![],
                shown: true,
                away: false,
                covered: None,
                choice: number as usize,
                field: 0,
                does: format!("Approve {number}"),
            });
        }
    }

    pub fn choice(&self, index: usize) -> &'a Value {
        &self.view["choices"][index]
    }

    /// Give everything that unfolds or looks for something its names.
    fn name(&mut self, parts: &[Part], trail: &[String]) {
        for part in parts {
            let with = |word: &str| [trail, &[word.to_owned()]].concat();
            match part.kind() {
                "details" => {
                    let first = part.choices().first().copied();
                    let fold = Fold {
                        place: json!(with(part.text())).to_string(),
                        decides: first.map(|index| self.keys[index].clone()),
                    };
                    self.folds.insert(part.number, fold);
                    self.name(&part.parts, &with(part.text()));
                }
                "search" => {
                    let known = self.searches.values().map(|(place, ..)| place.clone());
                    let place = nth(json!(with(part.text())).to_string(), known);
                    let typed = self.hands.looked.get(&place).cloned().unwrap_or_default();
                    let sieve = (!typed.trim().is_empty()).then(|| Sieve::new(&part.parts, &typed));
                    self.searches.insert(part.number, (place, typed, sieve));
                    self.name(&part.parts, &with(part.text()));
                }
                "tab" => self.name(&part.parts, &with(part.text())),
                "tabs" => self.name(&part.parts, trail),
                "table" => {
                    let right = part.node["right"].as_array().map_or(&[][..], Vec::as_slice);
                    for row in &part.parts {
                        self.name(&row.parts, &with(row.about(right)));
                    }
                }
                _ => match first_words(&part.parts) {
                    Some(words) => self.name(&part.parts, &with(words)),
                    None => self.name(&part.parts, trail),
                },
            }
        }
    }

    /// What was open before is open again, if it is still there.
    fn unfold(&mut self) {
        let mut rest: Vec<_> = self.hands.folds.iter().collect();
        type Same = fn(&Fold, &Fold) -> bool;
        let ways: [Same; 3] = [
            |one, other| one.place == other.place && one.decides == other.decides,
            |one, other| one.decides.is_some() && one.decides == other.decides,
            |one, other| {
                let still = one.decides.is_none() || other.decides.is_none();
                still && one.place == other.place || loose(&one.place) == loose(&other.place)
            },
        ];
        for (way, same) in ways.into_iter().enumerate() {
            rest.retain(|old| {
                let found = self.folds.iter().filter(|(_, fold)| same(old, fold));
                let found: Vec<_> = found.map(|(number, _)| *number).collect();
                // Where nothing else tells them apart, nobody can say.
                let one = found.first().filter(|_| way < 2 || found.len() == 1);
                if let Some(number) = one {
                    self.open[*number] = true;
                    self.unfolded.push(self.folds[number].clone());
                }
                one.is_none()
            });
        }
        for (_, _, sieve) in self.searches.values() {
            let Some(sieve) = sieve else { continue };
            for number in &sieve.hidden {
                self.hidden[*number] = true;
            }
            for number in &sieve.open {
                self.open[*number] = true;
            }
        }
    }

    fn walk(&mut self, parts: &[Part], place: &mut Place) {
        let mut heading: Option<&str> = None;
        for part in parts {
            if ["title", "heading"].contains(&part.kind()) {
                heading = Some(part.text());
            }
            let mut place = place.clone();
            place.around.splice(0..0, heading.map(str::to_owned));
            place.covered = self.covering(part).or(place.covered);
            self.visit(part, &mut place);
        }
    }

    /// What somebody looks for that hides this.
    fn covering(&self, part: &Part) -> Option<String> {
        let mut searches = self.searches.values();
        searches.find_map(|(_, typed, sieve)| {
            let hides = sieve.as_ref()?.hidden.contains(&part.number);
            hides.then(|| typed.clone())
        })
    }

    fn spot(&mut self, kind: Kind, part: &Part, place: &Place) -> &mut Spot {
        self.spots.push(Spot {
            kind,
            part: part.number,
            name: part.text().into(),
            detail: String::new(),
            around: place.around.clone(),
            own: 0,
            doors: place.doors.clone(),
            shown: !place.folded && place.covered.is_none(),
            away: place.away,
            covered: place.covered.clone(),
            choice: 0,
            field: 0,
            does: format!("{kind:?} {}", part.number),
        });
        self.spots.last_mut().expect("one")
    }

    fn visit(&mut self, part: &Part, place: &mut Place) {
        match part.kind() {
            "tabs" => {
                let block = nth(json!(place.trail).to_string(), self.front.keys().cloned());
                let names: Vec<_> = part.parts.iter().map(Part::text).collect();
                let front = self.front(&block, &names);
                for (at, inside) in part.parts.iter().enumerate() {
                    let tab = Tab {
                        name: inside.text().into(),
                        at,
                        count: names.len(),
                    };
                    if at == front {
                        self.open[inside.number] = true;
                        self.front.insert(block.clone(), tab.clone());
                    }
                    let door = Door::Tab {
                        block: block.clone(),
                        tab,
                    };
                    let mut place = place.clone();
                    place.doors.push(door);
                    let spot = self.spot(Kind::Tab, inside, &place);
                    // What is on the tab itself is in sight.
                    spot.name = inside.text().into();
                    place.folded |= at != front;
                    place.away |= at != front;
                    place.trail.push(inside.text().into());
                    place.around.insert(0, inside.text().into());
                    self.walk(&inside.parts, &mut place);
                }
            }
            "details" => {
                place.doors.push(Door::Fold(part.number));
                self.spot(Kind::Details, part, place);
                place.folded |= !self.open[part.number];
                place.trail.push(part.text().into());
                place.around.insert(0, part.text().into());
                self.walk(&part.parts, place);
            }
            "search" => {
                self.spot(Kind::Search, part, place);
                place.trail.push(part.text().into());
                self.walk(&part.parts, place);
            }
            "print" => {
                let prints = self.spots.iter();
                let prints = prints.filter(|spot| spot.kind == Kind::Print);
                let known = prints.map(|spot| spot.does.clone());
                let does = nth(json!([place.trail, part.text()]).to_string(), known);
                self.spot(Kind::Print, part, place).does = does;
                self.walk(&part.parts, place);
            }
            "copy" => {
                self.spot(Kind::Copy, part, place);
            }
            "save" => {
                self.spot(Kind::Save, part, place);
            }
            "button" | "form" => self.decision(part, place),
            "table" => {
                let right = part.node["right"].as_array().map_or(&[][..], Vec::as_slice);
                for row in &part.parts {
                    let mut place = place.below(row.says());
                    place.trail.push(row.about(right).into());
                    place.covered = self.covering(row).or(place.covered);
                    self.walk(&row.parts, &mut place);
                }
            }
            kind => {
                let words = match ["panel", "row", "notice"].contains(&kind) {
                    true => part.says(),
                    false => vec![],
                };
                let mut place = place.below(words);
                place
                    .trail
                    .extend(first_words(&part.parts).map(str::to_owned));
                self.walk(&part.parts, &mut place);
            }
        }
    }

    fn decision(&mut self, part: &Part, place: &Place) {
        let index = part.node["index"].as_u64().unwrap_or_default() as usize;
        let choice = self.choice(index);
        let text = |key: &str| choice[key].as_str().unwrap_or_default().to_owned();
        let (label, detail) = (text("label"), text("detail"));
        let kind = match part.kind() {
            "form" => Kind::Form,
            _ => Kind::Button,
        };
        let spot = self.spot(kind, part, place);
        spot.name.clone_from(&label);
        spot.detail.clone_from(&detail);
        spot.choice = index;
        spot.does = text("form_id");
        let names: Vec<_> = self.fields[index]
            .iter()
            .map(|field| (field.label.clone(), field.name.clone()))
            .collect();
        for (at, (name, does)) in names.into_iter().enumerate() {
            let mut own = vec![whole(&label, &detail)];
            if !detail.is_empty() {
                own.extend([detail.clone(), label.clone()]);
            }
            let count = own.len();
            let place = place.below(own);
            let spot = self.spot(Kind::Field, part, &place);
            spot.own = count;
            spot.name = name;
            spot.choice = index;
            spot.field = at;
            spot.does = format!("{} {does}", text("form_id"));
        }
    }

    fn front(&self, block: &str, names: &[&str]) -> usize {
        let Some(old) = self.hands.tabs.get(block) else {
            return 0;
        };
        let here = (old.count == names.len()).then_some(old.at);
        let named = |same: &dyn Fn(&str) -> bool| {
            let found: Vec<_> = (0..names.len()).filter(|at| same(names[*at])).collect();
            // Several can be called alike.
            let there = here.filter(|at| found.contains(at));
            there.or(found.first().copied())
        };
        let same = named(&|name| name == old.name);
        let same = same.or_else(|| named(&|name| loose(name) == loose(&old.name)));
        same.or(here).unwrap_or(0)
    }

    /// What somebody calls this. If others have the same name, it takes the
    /// nearest word beside it.
    pub fn called(&self, at: usize) -> String {
        let spot = &self.spots[at];
        let other = |other: &Spot| {
            other.kind == spot.kind && other.whole() == spot.whole() && other.does != spot.does
        };
        match spot.around.first() {
            Some(word) if spot.detail.is_empty() && self.spots.iter().any(other) => {
                whole(&spot.name, word)
            }
            _ => spot.whole(),
        }
    }

    /// What a page still knows after a decision. Something that isn't on it any
    /// more starts over if it comes back.
    pub fn kept(&self) -> Hands {
        let mut hands = self.hands.clone();
        hands.tabs.clone_from(&self.front);
        hands.folds.clone_from(&self.unfolded);
        let there = |place: &String| self.searches.values().any(|(known, ..)| known == place);
        hands.looked.retain(|place, _| there(place));
        hands.typed.retain(|(form, _), _| self.keys.contains(form));
        hands
    }

    /// Whether this is a tab in front, or something that is unfolded.
    pub fn is_open(&self, spot: &Spot) -> bool {
        self.open.get(spot.part) == Some(&true)
    }

    /// Whether they filled something in there last.
    pub fn is_current(&self, spot: &Spot) -> bool {
        self.hands.form.as_ref() == Some(&self.keys[spot.choice])
    }

    /// What the control of a field has now.
    pub fn typed(&self, choice: usize, field: usize) -> (String, bool) {
        let field = &self.fields[choice][field];
        let key = (self.keys[choice].clone(), field.name.clone());
        match self.hands.typed.get(&key) {
            Some(text) => (text.clone(), true),
            None => (field.first(), false),
        }
    }

    /// Which `print` of the ones in sight goes on paper: the one that they
    /// pressed, or else the first.
    pub fn paper(&self) -> Result<usize, String> {
        let prints = (0..self.spots.len()).filter(|at| self.spots[*at].kind == Kind::Print);
        let prints: Vec<_> = prints.collect();
        let first = prints
            .first()
            .ok_or("This page has no `print`. Leave out --print.")?;
        let mut shown = prints.iter().filter(|at| self.spots[**at].shown).peekable();
        if shown.peek().is_none() {
            return Err(format!(
                "What this page prints is in another tab or folded. Press it first, as in `press {}`.",
                self.called(*first)
            ));
        }
        let pressed = |at: &usize| self.hands.printed.as_ref() == Some(&self.spots[*at].does);
        Ok(shown.position(pressed).unwrap_or(0))
    }
}

/// A name for a place on this page and the next. If two have the same, the second
/// one gets a number.
fn nth(name: String, known: impl Iterator<Item = String>) -> String {
    let name = loose(&name);
    let start = format!("{name}#");
    let before = known
        .filter(|other| *other == name || other.starts_with(&start))
        .count();
    match before {
        0 => name,
        _ => format!("{start}{}", before + 1),
    }
}

/// What the page calls each choice, as `choiceKeys` does.
fn keys(choices: &[Value]) -> Vec<String> {
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    let mut made = vec![];
    for choice in choices {
        let id = word(choice, "form_id");
        let count = seen.entry(id).or_default();
        *count += 1;
        made.push(match *count {
            1 => id.to_owned(),
            count => format!("{id}#{count}"),
        });
    }
    made
}

/// What a step changes about the page itself.
pub enum Change {
    /// Everything that has to be open for this spot.
    Reach(usize),
    Type {
        spot: usize,
        text: String,
    },
    Look {
        spot: usize,
        text: String,
    },
    Print(usize),
}

impl Page<'_> {
    /// What the page is like after this.
    pub fn after(&self, change: Change) -> Hands {
        let mut new = self.hands.clone();
        let (Change::Reach(spot)
        | Change::Print(spot)
        | Change::Type { spot, .. }
        | Change::Look { spot, .. }) = change;
        let at = &self.spots[spot];
        for door in &at.doors {
            match door {
                Door::Tab { block, tab } => {
                    new.tabs.insert(block.clone(), tab.clone());
                }
                Door::Fold(number) => {
                    let fold = &self.folds[number];
                    if !new.folds.contains(fold) {
                        new.folds.push(fold.clone());
                    }
                }
            }
        }
        match change {
            Change::Reach(_) => {}
            Change::Print(_) => new.printed = Some(at.does.clone()),
            Change::Type { text, .. } => {
                let key = self.keys[at.choice].clone();
                let name = self.fields[at.choice][at.field].name.clone();
                new.form = Some(key.clone());
                new.typed.insert((key, name), text);
            }
            Change::Look { text, .. } => {
                let place = self.searches[&at.part].0.clone();
                new.looked.insert(place, text);
            }
        }
        new
    }

    /// A form that went through starts over. What stands around it folds, once
    /// the form is gone or says what they made of it.
    pub fn sent(&self, choice: usize, texts: &[String], next: &Value) -> Hands {
        let key = &self.keys[choice];
        let spot = self.spots.iter();
        let mut spot = spot.filter(|spot| spot.kind == Kind::Form && spot.choice == choice);
        let spot = spot.next().map(|spot| spot.doors.clone());
        let mut new = self.hands.clone();
        new.typed.retain(|(form, _), _| form != key);
        let choices = next["choices"].as_array().map_or(&[][..], Vec::as_slice);
        let there = keys(choices).iter().position(|other| other == key);
        let mut lists = Lists::new(next);
        let done = there.is_none_or(|at| {
            let fields = choices[at]["fields"].as_array().into_iter().flatten();
            let now = fields.map(|field| Field::new(field, &mut lists).first());
            now.eq(texts.iter().cloned())
        });
        if done && let Some(Door::Fold(number)) = spot.iter().flatten().last() {
            let fold = &self.folds[number];
            new.folds.retain(|other| other != fold);
        }
        new
    }

    /// What a browser has to do to have the same page: the names and the numbers
    /// of what to open, in order, and what goes into which control.
    pub fn moves(&self) -> Value {
        let mut moves = vec![];
        let mut seen: BTreeMap<(&str, String), usize> = BTreeMap::new();
        let mut each = vec![];
        fn drawn<'b, 'a>(page: &Page, parts: &'b [Part<'a>], found: &mut Vec<&'b Part<'a>>) {
            for part in parts {
                found.push(part);
                if part.kind() != "details" || page.open[part.number] {
                    drawn(page, &part.parts, found);
                }
            }
        }
        drawn(self, &self.parts, &mut each);
        for part in each {
            let kind = part.kind();
            let name = match kind {
                "tabs" => {
                    let names: Vec<_> = part.parts.iter().map(Part::text).collect();
                    names.join("|")
                }
                "details" | "search" => part.text().to_owned(),
                _ => continue,
            };
            let at = seen.entry((kind, name.clone())).or_default();
            let mut step = json!({"kind":kind,"name":name,"at":*at});
            *at += 1;
            match kind {
                "tabs" => {
                    let open = part.parts.iter().position(|tab| self.open[tab.number]);
                    let Some(open) = open.filter(|open| *open > 0) else {
                        continue;
                    };
                    step["open"] = json!(open);
                }
                "search" => {
                    let (_, typed, _) = &self.searches[&part.number];
                    if typed.is_empty() {
                        continue;
                    }
                    step["text"] = json!(typed);
                }
                _ if !self.open[part.number] => continue,
                _ => {}
            }
            moves.push(step);
        }
        // A search can fold and unfold, so it comes after what they opened.
        moves.sort_by_key(|step| step["kind"] == "search");
        for ((form, name), text) in &self.hands.typed {
            if self.keys.contains(form) {
                let key = json!([form, name]).to_string();
                moves.push(json!({"kind":"field","key":key,"text":text}));
            }
        }
        json!(moves)
    }

    /// What somebody sees, as data. `all` leaves nothing out.
    pub fn seen(&self, all: bool) -> Value {
        json!(self.each(&self.parts, all))
    }

    fn each(&self, parts: &[Part], all: bool) -> Vec<Value> {
        let shown = parts.iter().filter(|part| !self.hidden[part.number]);
        let mut seen: Vec<Value> = vec![];
        let mut run = 0;
        let mut kind = "";
        let mut more = 0;
        let rest = |seen: &mut Vec<Value>, more: &mut usize, kind: &str| {
            if *more > 0 {
                seen.push(json!({"kind":"more","of":kind,"more":*more}));
            }
            *more = 0;
        };
        for part in shown {
            if part.kind() != kind {
                rest(&mut seen, &mut more, kind);
                (kind, run) = (part.kind(), 0);
            }
            run += 1;
            if run > ROWS && !all {
                more += 1;
                continue;
            }
            seen.extend(self.one(part, all));
        }
        rest(&mut seen, &mut more, kind);
        // Two or three parts for each row of a long list.
        let most = 5 * ROWS;
        if seen.len() > most && !all {
            let more = seen.len() - most;
            seen.truncate(most);
            seen.push(json!({"kind":"more","of":"part","more":more}));
        }
        seen
    }

    fn one(&self, part: &Part, all: bool) -> Vec<Value> {
        let (kind, text) = (part.kind(), part.text());
        let mut item = json!({"kind":kind});
        if let Some(tone) = part.node["tone"].as_str().filter(|tone| matters(tone)) {
            item["tone"] = json!(tone);
        }
        let inside = |parts: &[Part]| json!(self.each(parts, all));
        match kind {
            // It only says where parts belong.
            "section" | "stack" | "header" | "nav" | "footer" => {
                return self.each(&part.parts, all);
            }
            "row" | "grid" | "split" | "panel" | "notice" => {
                if part.parts.is_empty() {
                    return vec![];
                }
                item["parts"] = inside(&part.parts);
            }
            "tabs" => {
                let tabs = part.parts.iter().map(|tab| {
                    let mut seen = json!({"name":tab.text(),"open":self.open[tab.number]});
                    let mut found = self.searches.values().filter_map(|(_, _, sieve)| {
                        let mut tabs = sieve.as_ref()?.tabs.iter();
                        tabs.find(|(number, _)| *number == tab.number)
                    });
                    if let Some((_, found)) = found.next_back() {
                        seen["found"] = json!(found);
                    }
                    if self.open[tab.number] {
                        seen["parts"] = inside(&tab.parts);
                    }
                    seen
                });
                item["tabs"] = tabs.collect();
            }
            "details" => {
                item["name"] = json!(text);
                item["open"] = json!(self.open[part.number]);
                if self.open[part.number] {
                    item["parts"] = inside(&part.parts);
                }
            }
            "search" => {
                let (_, typed, sieve) = &self.searches[&part.number];
                // Without anything to look through it isn't there.
                if part.parts.is_empty() && typed.is_empty() {
                    return vec![];
                }
                item["label"] = json!(text);
                item["text"] = json!(typed);
                if let Some(Sieve { left, all, .. }) = sieve {
                    item["found"] = json!(left);
                    item["of"] = json!(all);
                }
                item["parts"] = inside(&part.parts);
            }
            "print" => {
                item["label"] = json!(text);
                item["parts"] = inside(&part.parts);
            }
            "table" => {
                let rows = part.parts.iter().filter(|row| !self.hidden[row.number]);
                let rows: Vec<_> = rows.collect();
                let most = if all {
                    rows.len()
                } else {
                    rows.len().min(ROWS)
                };
                item["columns"] = part.node["columns"].clone();
                if !part.node["right"].is_null() {
                    item["right"] = part.node["right"].clone();
                }
                let seen = rows[..most].iter().map(|row| {
                    let mut seen = json!({"cells":row.node["cells"]});
                    if let Some(tone) = row.node["tone"].as_str().filter(|tone| matters(tone)) {
                        seen["tone"] = json!(tone);
                    }
                    if !row.parts.is_empty() {
                        seen["parts"] = inside(&row.parts);
                    }
                    seen
                });
                item["rows"] = seen.collect();
                if rows.len() > most {
                    item["more"] = json!(rows.len() - most);
                }
            }
            "button" | "form" => {
                let index = part.node["index"].as_u64().unwrap_or_default() as usize;
                self.offer(&mut item, index, all);
            }
            "copy" => {
                item["label"] = json!(text);
                item["text"] = part.node["value"].clone();
            }
            "save" => {
                item["label"] = json!(text);
                item["file"] = part.node["file"].clone();
            }
            "link" => {
                item["text"] = json!(text);
                if let Some(to) = part.node["href"].as_str() {
                    item["to"] = json!(to);
                }
            }
            "fact" => {
                item["label"] = json!(text);
                item["says"] = part.node["value"].clone();
            }
            "metric" | "bar" => amount(&mut item, part),
            "rule" => {}
            _ if text.trim().is_empty() => return vec![],
            _ => item["text"] = json!(text),
        }
        vec![item]
    }

    fn offer(&self, item: &mut Value, index: usize, all: bool) {
        let choice = self.choice(index);
        let text = |key: &str| choice[key].as_str().unwrap_or_default();
        item["press"] = json!(whole(text("label"), text("detail")));
        if let Some(asks) = choice["confirm"].as_str() {
            item["asks"] = json!(asks);
        }
        if let Some(tone) = choice["tone"].as_str().filter(|tone| matters(tone)) {
            item["tone"] = json!(tone);
        }
        if choice["mode"] == "propose" {
            item["draft"] = json!(true);
        }
        if choice["primary"] == true {
            item["primary"] = json!(true);
        }
        let fields = self.fields[index].iter().enumerate();
        let fields: Vec<_> = fields
            .map(|(at, field)| {
                let (typed, filled) = self.typed(index, at);
                let mut seen = json!({"label":field.label,"kind":field.kind,
                    "value":field.reads(&typed)});
                if filled {
                    seen["filled"] = json!(true);
                }
                if field.optional {
                    seen["optional"] = json!(true);
                }
                if field.lines {
                    seen["lines"] = json!(true);
                }
                if let Some(digits) = field.decimals {
                    seen["decimals"] = json!(digits);
                }
                if !field.file.is_empty() {
                    seen["file"] = json!(field.file);
                }
                let picks = field.words.as_ref().filter(|_| field.kind != "Bool");
                let known = field.known.as_ref().filter(|known| !known.is_empty());
                if let Some(words) = picks.or(known) {
                    let most = if all || words.len() <= WORDS + 2 {
                        words.len()
                    } else {
                        WORDS
                    };
                    let some = words.iter().take(most).map(|word| &word.text);
                    let key = if picks.is_some() { "one_of" } else { "suggest" };
                    seen[key] = json!(some.collect::<Vec<_>>());
                    if words.len() > most {
                        seen["more"] = json!(words.len() - most);
                    }
                }
                seen
            })
            .collect();
        if !fields.is_empty() {
            item["fields"] = json!(fields);
        }
    }
}

fn matters(tone: &str) -> bool {
    ["danger", "warning"].contains(&tone)
}

/// A number with what it counts, and how far it goes.
fn amount(item: &mut Value, part: &Part) {
    let node = part.node;
    let number = |key: &str| node[key].as_i64().unwrap_or_default();
    let unit = part.word("unit");
    item["label"] = json!(part.text());
    if part.kind() == "metric" {
        let value = number("value");
        item["says"] = json!(match digits_of(node) {
            digits if !unit.is_empty() => measured(value, digits, unit),
            Some(digits) => decimal(value, digits),
            None => value.to_string(),
        });
        item["value"] = node["value"].clone();
        return;
    }
    let says = |number: i64| measured(number, digits_of(node), unit);
    item["says"] = json!(says(number("to") - number("from")));
    // With `unit "of 1500"` it says so itself.
    let bare = |text: &str| text.replace(',', "");
    let whole = bare(&measured(number("of"), digits_of(node), ""));
    if !unit.split(' ').any(|word| bare(word) == whole) {
        item["of"] = json!(says(number("of")));
    }
    if number("from") != 0 {
        item["from"] = json!(says(number("from")));
        item["to"] = json!(says(number("to")));
    }
}

/// The parts of a page as lines of text.
pub struct Lines {
    pub text: Vec<String>,
    /// Forms that were there already, with what somebody can choose in them.
    known: Vec<String>,
}

const WIDE: usize = 100;
/// Before the names of what is folded.
const CLOSED: &str = "Closed: ";

fn word<'v>(item: &'v Value, key: &str) -> &'v str {
    item[key].as_str().unwrap_or_default()
}

fn list<'v>(item: &'v Value, key: &str) -> &'v [Value] {
    item[key].as_array().map_or(&[], Vec::as_slice)
}

fn toned(item: &Value) -> String {
    let tone = item["tone"].as_str().map(|tone| format!(" ({tone})"));
    tone.unwrap_or_default()
}

/// Something that somebody can press, with what the button says.
fn pressed(item: &Value) -> String {
    let mut text = format!("[{}]{}", one_line(word(item, "press")), toned(item));
    if item["primary"] == true {
        text += " (primary)";
    }
    if let Some(asks) = item["asks"].as_str() {
        text += &format!(" asks {}", quoted(&one_line(asks)));
    }
    text
}

pub fn one_line(text: &str) -> String {
    let words: Vec<_> = text.lines().map(str::trim).collect();
    words.join(" / ")
}

/// A part that takes no line of its own, if it is one.
fn inline(item: &Value) -> Option<String> {
    let label = || one_line(word(item, "label"));
    Some(match word(item, "kind") {
        "text" | "caption" | "label" | "code" | "title" | "heading"
            if !word(item, "text").contains('\n') =>
        {
            one_line(word(item, "text")) + &toned(item)
        }
        "badge" => match item["tone"].as_str() {
            Some(tone) => format!("({}, {tone})", one_line(word(item, "text"))),
            None => format!("({})", one_line(word(item, "text"))),
        },
        "fact" | "metric" if !word(item, "says").contains('\n') => {
            format!(
                "{}: {}{}",
                label(),
                one_line(word(item, "says")),
                toned(item)
            )
        }
        "bar" => {
            let from = match item["from"].as_str() {
                Some(from) => format!(", from {from} to {}", word(item, "to")),
                None => String::new(),
            };
            let of = item["of"].as_str().map(|of| format!(" of {of}"));
            format!(
                "{}: {}{}{from}{}",
                label(),
                word(item, "says"),
                of.unwrap_or_default(),
                toned(item)
            )
        }
        "button" => pressed(item),
        "copy" => {
            let text = one_line(word(item, "text"));
            let short: String = text.chars().take(60).collect();
            let more = if short.len() < text.len() { "…" } else { "" };
            format!("[{}] copies {}", label(), quoted(&(short + more)))
        }
        "save" => format!("[{}] saves {}", label(), word(item, "file")),
        "link" => match item["to"].as_str() {
            Some(to) => format!("{} <{to}>{}", one_line(word(item, "text")), toned(item)),
            None => one_line(word(item, "text")) + &toned(item),
        },
        "details" if item["open"] == false => {
            format!("{CLOSED}{}", one_line(word(item, "name")))
        }
        "image" => format!("(picture: {})", one_line(word(item, "text"))),
        "row" => {
            let parts = list(item, "parts").iter().map(inline);
            let parts: Vec<_> = parts.collect::<Option<_>>()?;
            parts.join(" · ") + &toned(item)
        }
        _ => return None,
    })
}

/// What somebody can write into a field.
fn takes(field: &Value) -> String {
    let empty = word(field, "value").is_empty();
    let such = |what: &str, sample: &str| match empty {
        true => format!("{what} such as {sample}"),
        false => what.to_owned(),
    };
    let words = |key| {
        let words = list(field, key).iter().filter_map(Value::as_str);
        let words: Vec<_> = words.map(one_line).collect();
        let more = field["more"].as_u64();
        let more = more.map(|more| format!(" and {more} more"));
        words.join(", ") + &more.unwrap_or_default()
    };
    let mut text = match word(field, "kind") {
        _ if field["one_of"].is_array() => match list(field, "one_of") {
            [] => "nothing to choose yet".into(),
            _ => format!("one of {}", words("one_of")),
        },
        _ if field["suggest"].is_array() => format!("text, or one of {}", words("suggest")),
        "Bool" => "yes or no".into(),
        "Int" if field["decimals"].is_null() => "whole number".into(),
        "Int" => {
            let digits = field["decimals"].as_u64().unwrap_or(2) as usize;
            such("amount", &sample(digits, "12"))
        }
        "Date" => such("date", "2026-07-31"),
        "Time" => such("time", "14:05"),
        "DateTime" => such("date and time", "2026-07-31 14:05"),
        _ => {
            let endings = list(field, "file").iter().filter_map(Value::as_str);
            let endings: Vec<_> = endings.map(|ending| format!("@FILE.{ending}")).collect();
            match (endings.is_empty(), field["lines"] == true) {
                (true, true) => "text of some lines".into(),
                (true, false) => "text".into(),
                (false, true) => format!("text, or {}", endings.join(" or ")),
                (false, false) => endings.join(" or "),
            }
        }
    };
    if field["optional"] == true {
        text += ", optional";
    }
    text
}

fn holds(field: &Value) -> String {
    let value = word(field, "value");
    let first = one_line(value.lines().next().unwrap_or_default());
    match value.lines().count() {
        0 => "(empty)".into(),
        1 => first,
        _ => format!("{first} … ({})", length(value)),
    }
}

impl Lines {
    pub fn new(parts: &[Value]) -> Self {
        let mut lines = Self {
            text: vec![],
            known: vec![],
        };
        lines.put(parts, 0);
        lines
    }

    fn add(&mut self, deep: usize, text: &str) {
        for line in text.split('\n') {
            let line = format!("{:deep$}{line}", "");
            self.text.push(line.trim_end().into());
        }
    }

    fn gap(&mut self) {
        let last = self.text.last().is_some_and(|line| !line.is_empty());
        if last {
            self.text.push(String::new());
        }
    }

    /// Short things of one kind share a line.
    fn put(&mut self, parts: &[Value], deep: usize) {
        let group = |item: &Value| match word(item, "kind") {
            "fact" | "metric" => 1,
            "button" | "copy" | "save" | "link" => 2,
            "badge" => 3,
            "details" => 4,
            _ => 0,
        };
        let mut line = (0, String::new());
        for item in parts {
            let kind = group(item);
            let text = inline(item).filter(|_| kind > 0);
            let fits = text.as_ref().is_some_and(|text| {
                let long = line.1.chars().count() + text.chars().count();
                line.0 == kind && deep + long < WIDE
            });
            if !fits && !line.1.is_empty() {
                self.add(deep, &std::mem::take(&mut line.1));
            }
            let Some(text) = text else {
                self.one(item, deep);
                continue;
            };
            line = match (line.1.is_empty(), kind) {
                (true, _) => (kind, text),
                (_, 1) => (kind, line.1 + " · " + &text),
                (_, 4) => (kind, line.1 + " | " + text.trim_start_matches(CLOSED)),
                _ => (kind, line.1 + "  " + &text),
            };
        }
        if !line.1.is_empty() {
            self.add(deep, &line.1);
        }
    }

    /// The first line of what is in a box begins with a mark, so that everybody
    /// sees where the next one starts.
    fn boxed(&mut self, item: &Value, deep: usize, mark: &str) {
        let start = self.text.len();
        self.put(list(item, "parts"), deep + 2);
        // The heading of a box needs no room above it, and no other mark.
        while self.text.get(start).is_some_and(String::is_empty) {
            self.text.remove(start);
        }
        if let Some(first) = self.text.get_mut(start) {
            if first[deep + 2..].starts_with("## ") {
                first.replace_range(deep + 2..deep + 5, "");
            }
            first.replace_range(deep..deep + 2, mark);
            first.push_str(&toned(item));
        }
    }

    fn one(&mut self, item: &Value, deep: usize) {
        let text = word(item, "text");
        match word(item, "kind") {
            "title" => {
                self.gap();
                self.add(deep, &format!("# {}", one_line(text)));
            }
            "heading" => {
                self.gap();
                self.add(deep, &format!("## {}{}", one_line(text), toned(item)));
            }
            "row" => {
                let parts = list(item, "parts");
                let heading = parts
                    .first()
                    .is_some_and(|it| word(it, "kind") == "heading");
                match inline(item) {
                    Some(line) if heading && deep == 0 => {
                        self.gap();
                        self.add(deep, &format!("## {line}"));
                    }
                    Some(line) => self.add(deep, &line),
                    None => self.boxed(item, deep, "- "),
                }
            }
            "panel" => self.boxed(item, deep, "- "),
            "notice" => self.boxed(item, deep, "! "),
            "grid" | "split" => self.put(list(item, "parts"), deep),
            "rule" => self.add(deep, "---"),
            "more" => {
                let count = item["more"].as_u64().unwrap_or_default();
                let what = match word(item, "of") {
                    "part" => "more".into(),
                    kind if count == 1 => format!("more {kind}"),
                    kind => format!("more {}", plural(kind)),
                };
                self.add(deep, &format!("… and {count} {what}. Use --all for all."));
            }
            "tabs" => self.tabs(item, deep),
            "details" => {
                self.add(deep, &format!("Open: {}", one_line(word(item, "name"))));
                self.put(list(item, "parts"), deep + 2);
            }
            "search" => {
                let label = one_line(word(item, "label"));
                let typed = word(item, "text");
                let state = match item["found"].as_u64() {
                    None => "(empty)".into(),
                    Some(0) => format!("{}, which nothing matches", quoted(typed)),
                    Some(found) => {
                        format!("{}, {found} of {} shown", quoted(typed), item["of"])
                    }
                };
                self.add(deep, &format!("Search {}: {state}", quoted(&label)));
                self.put(list(item, "parts"), deep);
            }
            "print" => {
                self.put(list(item, "parts"), deep);
                let label = one_line(word(item, "label"));
                self.add(deep, &format!("[{label}] puts this on paper"));
            }
            "table" => self.table(item, deep),
            "form" => self.form(item, deep),
            "fact" | "metric" => {
                self.add(
                    deep,
                    &format!("{}:{}", one_line(word(item, "label")), toned(item)),
                );
                self.add(deep + 2, word(item, "says"));
            }
            _ => match inline(item) {
                Some(line) => self.add(deep, &line),
                None => self.add(deep, &format!("{text}{}", toned(item))),
            },
        }
    }

    fn tabs(&mut self, item: &Value, deep: usize) {
        let tabs = list(item, "tabs");
        let names = tabs.iter().map(|tab| {
            let mut name = one_line(word(tab, "name"));
            if tab["open"] == true {
                name += " (open)";
            }
            if let Some(found) = tab["found"].as_u64() {
                name += &format!(" ({found} found)");
            }
            name
        });
        let names: Vec<_> = names.collect();
        self.gap();
        self.add(deep, &format!("Tabs: {}", names.join(" | ")));
        for tab in tabs.iter().filter(|tab| tab["open"] == true) {
            match list(tab, "parts") {
                [] => self.add(deep + 2, "Nothing here yet."),
                parts => self.put(parts, deep + 2),
            }
        }
    }

    fn table(&mut self, item: &Value, deep: usize) {
        /// A longer text goes on where the next column was.
        const MOST: usize = 40;
        let columns = list(item, "columns");
        let right = list(item, "right");
        let names = columns.iter().filter_map(Value::as_str).map(one_line);
        let mut lines = vec![names.collect::<Vec<_>>()];
        let rows = list(item, "rows");
        lines.extend(rows.iter().map(|row| {
            let cells = list(row, "cells").iter().filter_map(Value::as_str);
            cells.map(one_line).collect()
        }));
        let width = |column: usize| {
            let sizes = lines.iter().map(|line| line[column].chars().count());
            sizes.filter(|size| *size <= MOST).max().unwrap_or(0)
        };
        let widths: Vec<_> = (0..columns.len()).map(width).collect();
        for (at, line) in lines.iter().enumerate() {
            let mut text = String::new();
            for (column, cell) in line.iter().enumerate() {
                let gap = widths[column].saturating_sub(cell.chars().count());
                let (before, after) = match right.contains(&json!(column)) {
                    true => (gap, 0),
                    false => (0, gap),
                };
                text += &format!("{:before$}{cell}{:after$}  ", "", "");
            }
            let Some(row) = at.checked_sub(1).map(|at| &rows[at]) else {
                self.add(deep, &text);
                continue;
            };
            if !toned(row).is_empty() {
                text += toned(row).trim();
                text += "  ";
            }
            let (short, long): (Vec<_>, Vec<_>) = list(row, "parts")
                .iter()
                .partition(|part| inline(part).is_some());
            // They go on in the same line.
            let start = self.text.len();
            let short: Vec<_> = short.into_iter().cloned().collect();
            self.put(&short, 0);
            let tools = self.text.split_off(start).join("  ");
            self.add(deep, &(text + &tools));
            for part in long {
                self.one(part, deep + 4);
            }
        }
        if let Some(more) = item["more"].as_u64() {
            let rows = if more == 1 { "row" } else { "rows" };
            self.add(
                deep,
                &format!("… and {more} more {rows}. Use --all for all."),
            );
        }
    }

    /// The same form in every row only says once what its fields take.
    fn form(&mut self, item: &Value, deep: usize) {
        let fields = list(item, "fields");
        let alike: Vec<_> = fields
            .iter()
            .map(|field| {
                let same = ["label", "one_of", "suggest", "kind"];
                json!(same.map(|key| &field[key])).to_string()
            })
            .collect();
        let alike = alike.join("\n");
        if self.known.contains(&alike) {
            let fields = fields.iter().map(|field| {
                let filled = if field["filled"] == true {
                    " (filled in)"
                } else {
                    ""
                };
                format!(
                    "{}: {}{filled}",
                    one_line(word(field, "label")),
                    holds(field)
                )
            });
            let fields: Vec<_> = fields.collect();
            self.add(
                deep,
                &format!("Form {} with {}", pressed(item), fields.join(" · ")),
            );
            return;
        }
        self.known.push(alike);
        self.add(deep, &format!("Form {}", pressed(item)));
        for field in fields {
            let filled = if field["filled"] == true {
                ", filled in"
            } else {
                ""
            };
            self.add(
                deep + 2,
                &format!(
                    "{}: {} · {}{filled}",
                    one_line(word(field, "label")),
                    holds(field),
                    takes(field)
                ),
            );
        }
    }
}

fn plural(kind: &str) -> String {
    match kind {
        "details" => "of these to open".into(),
        "code" | "text" | "row" => format!("{kind} parts"),
        kind => format!("{kind}s"),
    }
}
