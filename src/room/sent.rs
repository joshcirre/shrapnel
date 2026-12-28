//! After a change, a page is mostly what it was. A browser that says which page
//! it has gets only what is different about the next one. Nothing depends on
//! that: a host that doesn't have the older page anymore sends all of it.
use super::*;
use sha2::{Digest, Sha256};
use std::{collections::VecDeque, sync::Mutex};

/// Two tabs of one person can have different pages, and a reply can get lost.
const EACH: usize = 8;
/// All of them together, in bytes.
const MOST: usize = 16 << 20;

struct Page {
    who: Actor,
    id: String,
    text: Arc<str>,
}

/// The pages that people got last, with the latest at the end.
#[derive(Default)]
pub struct Sent(Mutex<VecDeque<Page>>);

impl Sent {
    /// Make a full view as short as it can be for whoever has the page `have`.
    /// Every other reply stays as it is.
    pub fn since(&self, who: &Actor, have: &str, mut reply: Reply) -> Reply {
        if reply.body.get("elements").is_none() {
            return reply;
        }
        unnumber(&mut reply.body);
        let text = reply.body.to_string();
        let digest = Sha256::digest(text.as_bytes());
        let id: String = digest[..12].iter().map(|b| format!("{b:02x}")).collect();
        let old = self.find(who, have);
        self.keep(who, &id, &text);
        let change = old.and_then(|old| change(&old, &text));
        let change = change.filter(|change| change.len() < text.len());
        // To copy a page takes as long as to draw it, so this moves it.
        let (name, body) = match change.and_then(|it| serde_json::from_str(&it).ok()) {
            Some(change) => ("change", change),
            None => ("view", reply.body),
        };
        reply.body = json!({"id":id});
        reply.body[name] = body;
        reply
    }

    /// Only a page that this person got, so nobody learns of another one.
    fn find(&self, who: &Actor, id: &str) -> Option<Arc<str>> {
        let pages = self.0.lock().ok()?;
        let page = pages.iter().find(|page| page.id == id && page.who == *who);
        page.map(|page| page.text.clone())
    }

    fn keep(&self, who: &Actor, id: &str, text: &str) {
        let Ok(mut pages) = self.0.lock() else {
            return;
        };
        pages.retain(|page| page.id != id || page.who != *who);
        if text.len() > MOST {
            return;
        }
        if pages.iter().filter(|page| page.who == *who).count() >= EACH
            && let Some(first) = pages.iter().position(|page| page.who == *who)
        {
            pages.remove(first);
        }
        let mut size = text.len() + pages.iter().map(|page| page.text.len()).sum::<usize>();
        while size > MOST
            && let Some(page) = pages.pop_front()
        {
            size -= page.text.len();
        }
        pages.push_back(Page {
            who: who.clone(),
            id: id.to_owned(),
            text: text.into(),
        });
    }
}

/// The number of a choice is its place, so one more row would change all below
/// it. The browser can count for itself.
fn unnumber(view: &mut Value) {
    let choices = view.get_mut("choices").and_then(Value::as_array_mut);
    for choice in choices.into_iter().flatten() {
        if let Some(choice) = choice.as_object_mut() {
            choice.remove("number");
        }
    }
}

/// What makes the new one out of the old one, or nothing if they have too little
/// in common. `applyChange` in connection.js is the other half.
///
/// An object has what to `set`, the names that are `gone` and what changes `in`
/// others. A `list` is written from its start: `[from,count]` are old items,
/// `{"new":…}` is one that wasn't there, and `{"at":…,"in":…}` is an old one with
/// a change.
///
/// Both are JSON as serde_json writes it, without spaces and with sorted names. So
/// what is the same has the same text, and only what isn't is taken apart. To read
/// a large page into values would take far longer.
fn change(old: &str, new: &str) -> Option<String> {
    match (old.as_bytes().first()?, new.as_bytes().first()?) {
        (b'{', b'{') => object(&parts(old), &parts(new)),
        (b'[', b'[') => list(&parts(old), &parts(new)),
        _ => None,
    }
}

/// The items of a list, or the entries of an object.
fn parts(text: &str) -> Vec<&str> {
    let mut parts = vec![];
    let (mut deep, mut start, mut at) = (0, 1, 0);
    let bytes = text.as_bytes();
    while at < bytes.len() {
        match bytes[at] {
            b'"' => at = string_end(bytes, at),
            b'[' | b'{' => deep += 1,
            b']' | b'}' => deep -= 1,
            b',' if deep == 1 => {
                parts.push(&text[start..at]);
                start = at + 1;
            }
            _ => {}
        }
        at += 1;
    }
    if start + 1 < text.len() {
        parts.push(&text[start..text.len() - 1]);
    }
    parts
}

/// Where the string that begins here has its last quote.
fn string_end(bytes: &[u8], start: usize) -> usize {
    let mut at = start + 1;
    while bytes[at] != b'"' {
        at += if bytes[at] == b'\\' { 2 } else { 1 };
    }
    at
}

fn object(old: &[&str], new: &[&str]) -> Option<String> {
    // The name keeps its quotes.
    fn entry<'a>(part: &&'a str) -> (&'a str, &'a str) {
        let end = string_end(part.as_bytes(), 0) + 1;
        (&part[..end], &part[end + 1..])
    }
    let before: BTreeMap<&str, &str> = old.iter().map(entry).collect();
    let after: BTreeMap<&str, &str> = new.iter().map(entry).collect();
    let (mut set, mut within) = (vec![], vec![]);
    for (name, value) in &after {
        match before.get(name) {
            Some(old) if old == value => {}
            Some(old) if let Some(change) = change(old, value) => {
                within.push(format!("{name}:{change}"));
            }
            _ => set.push(format!("{name}:{value}")),
        }
    }
    if set.len() == after.len() && !after.is_empty() {
        return None;
    }
    let gone = before.keys().filter(|name| !after.contains_key(*name));
    let gone: Vec<_> = gone.copied().collect();
    let mut change = vec![];
    if !set.is_empty() {
        change.push(format!(r#""set":{{{}}}"#, set.join(",")));
    }
    if !within.is_empty() {
        change.push(format!(r#""in":{{{}}}"#, within.join(",")));
    }
    if !gone.is_empty() {
        change.push(format!(r#""gone":[{}]"#, gone.join(",")));
    }
    Some(format!("{{{}}}", change.join(",")))
}

fn list(old: &[&str], new: &[&str]) -> Option<String> {
    let from = places(old, new);
    let mut used = vec![false; old.len()];
    for at in from.iter().flatten() {
        used[*at] = true;
    }
    let mut steps: Vec<String> = vec![];
    let copy = |(from, count): (usize, usize)| format!("[{from},{count}]");
    // The old items that the last step copies, and the place after the last one
    // that was of any use.
    let (mut run, mut next): (Option<(usize, usize)>, usize) = (None, 0);
    let mut common = false;
    for (value, from) in new.iter().zip(from) {
        if let Some(at) = from {
            common = true;
            next = at + 1;
            match &mut run {
                Some((start, count)) if *start + *count == at => *count += 1,
                _ => {
                    steps.extend(run.map(copy));
                    run = Some((at, 1));
                }
            }
            continue;
        }
        steps.extend(run.take().map(copy));
        // One that changed is mostly still between the same two others.
        let before = old.get(next).filter(|_| !used[next]);
        if let Some(change) = before.and_then(|old| change(old, value)) {
            steps.push(format!(r#"{{"at":{next},"in":{change}}}"#));
            common = true;
            next += 1;
        } else {
            steps.push(format!(r#"{{"new":{value}}}"#));
        }
    }
    steps.extend(run.map(copy));
    (common || new.is_empty()).then(|| format!(r#"{{"list":[{}]}}"#, steps.join(",")))
}

/// Where each item was before, if it is still the same.
fn places(old: &[&str], new: &[&str]) -> Vec<Option<usize>> {
    let same = |(a, b): &(&&str, &&str)| a == b;
    let start = old.iter().zip(new).take_while(same).count();
    let (rest, others) = (&old[start..], &new[start..]);
    let end = rest.iter().rev().zip(others.iter().rev());
    let end = end.take_while(same).count();
    let mut known: BTreeMap<&str, VecDeque<usize>> = BTreeMap::new();
    for (at, value) in rest[..rest.len() - end].iter().enumerate() {
        known.entry(value).or_default().push_back(start + at);
    }
    let middle = others[..others.len() - end].iter();
    let middle = middle.map(|value| known.get_mut(value)?.pop_front());
    let middle: Vec<_> = middle.collect();
    (0..start)
        .map(Some)
        .chain(middle)
        .chain((old.len() - end..old.len()).map(Some))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(old: &Value, new: &Value) -> Option<Value> {
        let change = super::change(&old.to_string(), &new.to_string())?;
        Some(serde_json::from_str(&change).unwrap())
    }

    /// As the browser does it.
    fn apply(old: &Value, change: &Value) -> Value {
        if let Some(steps) = change.get("list") {
            let old = old.as_array().unwrap();
            let mut made = vec![];
            for step in steps.as_array().unwrap() {
                if let Some(run) = step.as_array() {
                    let [from, count] = [0, 1].map(|at| run[at].as_u64().unwrap() as usize);
                    made.extend_from_slice(&old[from..from + count]);
                } else if let Some(value) = step.get("new") {
                    made.push(value.clone());
                } else {
                    let at = step["at"].as_u64().unwrap() as usize;
                    made.push(apply(&old[at], &step["in"]));
                }
            }
            return Value::Array(made);
        }
        let mut made = old.as_object().unwrap().clone();
        for (key, value) in change["set"].as_object().into_iter().flatten() {
            made.insert(key.clone(), value.clone());
        }
        for (key, change) in change["in"].as_object().into_iter().flatten() {
            made[key] = apply(&old[key], change);
        }
        for key in change["gone"].as_array().into_iter().flatten() {
            made.remove(key.as_str().unwrap());
        }
        Value::Object(made)
    }

    #[test]
    fn a_change_says_only_what_is_different() {
        let rows = |names: &[&str]| {
            json!(
                names
                    .iter()
                    .map(|it| json!({"name":it,"of":[1,2]}))
                    .collect::<Vec<_>>()
            )
        };
        let old = rows(&["a", "b", "c", "d"]);
        for (new, expected) in [
            (rows(&["a", "b", "c", "d"]), json!([[0, 4]])),
            (rows(&["b", "c", "d"]), json!([[1, 3]])),
            (rows(&["b", "c", "d", "a"]), json!([[1, 3], [0, 1]])),
            (
                rows(&["a", "x", "c", "d"]),
                json!([[0, 1], {"at":1,"in":{"set":{"name":"x"}}}, [2, 2]]),
            ),
            (
                rows(&["x", "a", "b", "c", "d"]),
                json!([{"new":{"name":"x","of":[1,2]}}, [0, 4]]),
            ),
            (json!([]), json!([])),
        ] {
            let change = change(&old, &new).unwrap();
            assert_eq!(change, json!({"list":expected}));
            assert_eq!(apply(&old, &change), new);
        }
        assert_eq!(change(&json!({"a":1}), &json!({"a":[1]})), None);
        assert_eq!(change(&json!(["a"]), &json!(["b"])), None);
        assert_eq!(
            change(&json!({"a":1}), &json!({})),
            Some(json!({"gone":["a"]}))
        );
        // What an app shows can look like a step itself.
        let old = json!({"list":[[0,1],{"new":1}],"set":{"in":1}});
        let new = json!({"list":[{"new":1},{"at":0,"in":{}},[0,1]],"set":{"in":null},"gone":null});
        assert_eq!(apply(&old, &change(&old, &new).unwrap()), new);
    }

    #[test]
    fn any_change_leads_to_the_new_one() {
        // The same numbers each time, without anything to add for it.
        fn next(seed: &mut u64) -> u64 {
            *seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            *seed >> 33
        }
        fn value(seed: &mut u64, deep: u32) -> Value {
            match next(seed) % if deep == 0 { 4 } else { 8 } {
                0 => Value::Null,
                1 => json!(next(seed) < 1 << 30),
                2 => json!(next(seed) % 3),
                3 => json!(["", "é\n\"", "\\", "]},{[:"][next(seed) as usize % 4]),
                4 | 5 => (0..next(seed) % 6).map(|_| value(seed, deep - 1)).collect(),
                _ => {
                    let mut made = json!({});
                    for _ in 0..next(seed) % 5 {
                        let key =
                            ["set", "in", "gone", "list", "a\"b\\", "x:,"][next(seed) as usize % 6];
                        made[key] = value(seed, deep - 1);
                    }
                    made
                }
            }
        }
        /// Turn some of it into something else, and move items about.
        fn edit(seed: &mut u64, old: &mut Value) {
            if next(seed) % 6 < 1 {
                *old = value(seed, 2);
            }
            match old {
                Value::Array(items) => {
                    items.iter_mut().for_each(|item| edit(seed, item));
                    if !items.is_empty() {
                        let at = next(seed) as usize % items.len();
                        match next(seed) % 4 {
                            0 => items.rotate_left(at),
                            1 => drop(items.remove(at)),
                            2 => items.insert(at, value(seed, 2)),
                            _ => {}
                        }
                    }
                }
                Value::Object(items) => items.values_mut().for_each(|item| edit(seed, item)),
                _ => {}
            }
        }
        let (mut seed, mut changes) = (7, 0);
        for _ in 0..20_000 {
            let old = value(&mut seed, 4);
            let mut new = old.clone();
            edit(&mut seed, &mut new);
            if let Some(change) = change(&old, &new) {
                assert_eq!(apply(&old, &change), new, "{old} {change}");
                changes += 1;
            }
        }
        assert!(changes > 5000, "{changes}");
    }

    #[test]
    fn only_whoever_got_a_page_gets_what_changed_about_it() {
        let who = |id: &str, role| Actor {
            id: id.into(),
            role,
        };
        let page = |text: &str| {
            Reply::ok(
                json!({"at":1,"elements":[{"text":"The same for everybody"},{"text":text}],
                "choices":[{"number":1,"label":"Go"}]}),
            )
        };
        let sent = Sent::default();
        let ana = who("Ana", Role::Reviewer);
        let first = sent.since(&ana, "", page("One")).body;
        assert_eq!(first["view"]["elements"], page("One").body["elements"]);
        assert_eq!(first["view"]["choices"], json!([{"label":"Go"}]));
        let id = first["id"].as_str().unwrap();
        for other in [who("Ben", Role::Reviewer), who("Ana", Role::Observer)] {
            assert!(sent.since(&other, id, page("Two")).body["view"].is_object());
        }
        let second = sent.since(&ana, id, page("Two")).body;
        let steps = json!([[0, 1], {"new":{"text":"Two"}}]);
        assert_eq!(second["change"], json!({"in":{"elements":{"list":steps}}}));
        assert_eq!(sent.since(&ana, id, page("One")).body["change"], json!({}));
        // It keeps the latest few of each person, and nothing is wrong without one.
        for at in 0..EACH {
            sent.since(&ana, "", page(&at.to_string()));
        }
        assert!(sent.since(&ana, id, page("Two")).body["view"].is_object());
        assert_eq!(
            sent.0
                .lock()
                .unwrap()
                .iter()
                .filter(|it| it.who == ana)
                .count(),
            EACH
        );
        // A refusal is no page.
        let refused = sent.since(&ana, id, Reply::error(409, "stale", "Look again."));
        assert_eq!(refused.body["code"], "stale");
        let huge = "x".repeat(MOST / 3);
        for at in 0..5 {
            sent.since(&ana, "", page(&format!("{at}{huge}")));
        }
        let size = |sent: &Sent| {
            sent.0
                .lock()
                .unwrap()
                .iter()
                .map(|it| it.text.len())
                .sum::<usize>()
        };
        assert!(size(&sent) <= MOST);
        assert!(sent.since(&ana, "", page(&huge.repeat(4))).body["view"].is_object());
        assert!(size(&sent) <= MOST);
    }
}
