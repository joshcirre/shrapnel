//! A release moves everybody's rows, whichever version they had, and what
//! people wrote stays with them when it can't.
mod support;
use serde_json::{Value, json};
use shrapnel::{
    room::{
        Image,
        storage::{Database, Moved},
        upgrade::{Fill, Plan, Release},
    },
    runtime::Clock,
};
use std::{collections::BTreeMap, path::Path};
use support::{
    lending::{LENDING, LoanDesk, changed, own},
    says,
};

/// Boxes with labels, and one column that changes from release to release.
fn boxes(enums: &str, name: &str, kind: &str) -> Image {
    own(&format!(
        r#"app Boxes

enum Room {{ Attic, Cellar }}
{enums}
table boxes {{ id: Int, room: Room, note: Text, {name}: {kind} }}

pub(web) spark put(room: Room, note: Text, {name}: {kind}):
    needs boxes.write
    boxes.insert(room: room, note: note, {name}: {name})

page "Boxes":
    needs boxes.read
    metric "Boxes" boxes.count()
    form "Put" -> put:
        field room "Room"
        field note "Note"
        field {name} "{name}"
"#
    ))
}

fn plan(fills: &[(&str, Fill)], drops: &[&str]) -> Plan {
    Plan {
        fills: (fills
            .iter()
            .map(|(key, fill)| ((*key).into(), fill.clone())))
        .collect(),
        drops: drops.iter().map(|key| (*key).into()).collect(),
        ..Plan::default()
    }
}

/// What the app's maker hears when a release does not fit these rows.
fn kept(line: &[(&Image, Plan)], rows: &[Value]) -> String {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("app.sqlite");
    let mut desk = LoanDesk::new(&file, line[0].0.clone());
    for row in rows {
        desk.done("put", row.clone());
    }
    let mut last = line[line.len() - 1].1.clone();
    last.earlier = line[..line.len() - 1]
        .iter()
        .map(|(image, plan)| Release::new(&image.compile().unwrap(), plan).unwrap())
        .collect();
    let moved = Database::bring_up(&file, line[line.len() - 1].0, &last, 9, None).unwrap();
    let Moved::Kept { why, report } = moved else {
        panic!("it fits");
    };
    format!("{why} {}", json!(report))
}

#[test]
fn a_release_that_does_not_fit_names_only_words_of_the_program() {
    let copy = |name: &str| Fill::Copy(name.into());
    let shed = "enum Old { Attic, Shed }\n";
    let typed = |tag: Value| json!({"room":"Attic","note":"Papers of Priya","tag":tag});
    let new = boxes("", "tag", "Room");
    let words = boxes(shed, "tag", "Old?");
    let label = json!({"room":"Attic","note":"Papers of Priya","label":"Attic"});
    let unknown = "boxes.tag has a value that is none of Attic, Cellar.";

    // Somebody's own words, where the fill copies words of the program.
    let text = boxes("", "tag", "Text?");
    let rows = [typed(json!("Letters of Priya")), typed(Value::Null)];
    let said = kept(
        &[
            (&text, Plan::default()),
            (&new, plan(&[("boxes.tag", copy("room"))], &[])),
        ],
        &rows,
    );
    assert_eq!(said, format!("{unknown} null"));

    // The other way round, and through a release that they skipped.
    let rows = [typed(json!("Attic")), typed(Value::Null)];
    let fill = plan(&[("boxes.tag", copy("note"))], &[]);
    let said = kept(&[(&words, Plan::default()), (&new, fill.clone())], &rows);
    assert_eq!(said, format!("{unknown} null"));
    let before = boxes(shed, "label", "Old?");
    let renamed = plan(&[("boxes.tag", copy("label"))], &["boxes.label"]);
    let mut none = label.clone();
    none["label"] = Value::Null;
    let said = kept(
        &[
            (&before, Plan::default()),
            (&words, renamed),
            (&new, fill.clone()),
        ],
        &[label, none],
    );
    assert_eq!(said, format!("{unknown} null"));

    // A word of the program helps its maker and says nothing about anybody.
    let said = kept(
        &[(&words, Plan::default()), (&new, fill)],
        &[typed(json!("Shed"))],
    );
    let known = "boxes.tag can be \"Shed\", and the new program only knows Attic, Cellar. null";
    assert_eq!(said, known);
}

#[derive(Clone, Debug)]
struct Column {
    name: &'static str,
    kind: &'static str,
    optional: bool,
    /// Makes the values of each column different.
    n: usize,
    /// What a new row starts with, if the program says so.
    start: Option<usize>,
}

const KINDS: [&str; 7] = ["Int", "Text", "Date", "Time", "DateTime", "Bool", "Hue"];

/// A value as the language has it.
fn literal(kind: &str, n: usize) -> String {
    let day = format!("2026-{:02}-{:02}", n % 12 + 1, n % 28 + 1);
    let time = format!("{:02}:{:02}", n % 24, n % 60);
    match kind {
        "Int" => n.to_string(),
        "Text" => format!("\"{day}\""),
        "Date" => day,
        "Time" => time,
        "DateTime" => format!("{day}T{time}"),
        "Bool" => n.is_multiple_of(2).to_string(),
        _ => ["Hue.Red", "Hue.Blue"][n % 2].into(),
    }
}

fn value(kind: &str, n: usize) -> Value {
    let typed = literal(kind, n);
    match (typed.strip_prefix("Hue."), Fill::read(&typed)) {
        (Some(word), _) => json!(word),
        (_, Ok(Fill::Value(value))) => value,
        (_, read) => panic!("{typed}: {read:?}"),
    }
}

/// A zoo with these columns, or with no table for it at all.
fn zoo(columns: Option<&[Column]>, release: usize, hues: &str) -> Image {
    let Some(columns) = columns else {
        return own(&format!(
            "app Zoo\n\nenum Hue {{ {hues} }}\n\ntable log {{ id: Int, hue: Hue? }}\n\npage \"Zoo {release}\":\n    needs log.read\n    text \"Closed\"\n"
        ));
    };
    let each = |write: &dyn Fn(&Column) -> String| columns.iter().map(write).collect::<String>();
    let fields = each(&|it| {
        let end = if it.optional { "?" } else { "" };
        let start = it.start.map(|n| format!(" = {}", literal(it.kind, n)));
        let start = start.unwrap_or_default();
        format!(", {}: {}{end}{start}", it.name, it.kind)
    });
    let full = each(&|it| format!(", {}: {}", it.name, literal(it.kind, it.n)));
    let bare = each(&|it| match it.optional {
        true => format!(", {}: none", it.name),
        false => format!(", {}: {}", it.name, literal(it.kind, it.n + 1)),
    });
    let shown = each(&|it| {
        let name = it.name;
        match it.optional {
            true => format!(
                "        if z.{name} == none:\n            text \"no {name}\"\n        else:\n            text \"{name} {{z.{name}}}\"\n"
            ),
            false => format!("        text \"{name} {{z.{name}}}\"\n"),
        }
    });
    own(&format!(
        r#"app Zoo

enum Hue {{ {hues} }}

table log {{ id: Int, hue: Hue? }}
table zoo {{ id: Int, name: Text{fields} }}

pub(web) spark full(name: Text):
    needs zoo.write
    zoo.insert(name: name{full})

pub(web) spark bare(name: Text):
    needs zoo.write
    zoo.insert(name: name{bare})

pub(web) spark free(id: Int):
    needs zoo.write
    zoo.delete(id)

page "Zoo {release}":
    needs zoo.read
    form "Full" -> full:
        field name "Name"
    form "Bare" -> bare:
        field name "Name"
    for z in zoo:
        button "Free {{z.id}}" -> free(z.id)
        text "{{z.id}} {{z.name}}"
{shown}"#
    ))
}

struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(1);
        (self.0 >> 33) as usize % n
    }
    fn pick<'a, T>(&mut self, from: &'a [T]) -> Option<&'a T> {
        (!from.is_empty()).then(|| &from[self.below(from.len())])
    }
}

/// The columns of the next release, with what somebody says about each change.
fn change(was: &[Column], release: usize, dice: &mut Dice, plan: &mut Plan) -> Vec<Column> {
    let key = |name: &str| format!("zoo.{name}");
    if let [a, b] = was
        && a.kind == b.kind
        && a.optional == b.optional
        && dice.below(2) == 0
    {
        // The old name goes to the other column, or each gets the other's.
        plan.drops.extend([key(a.name), key(b.name)]);
        plan.fills.insert(key(a.name), Fill::Copy(b.name.into()));
        if dice.below(2) == 0 {
            return vec![a.clone()];
        }
        plan.fills.insert(key(b.name), Fill::Copy(a.name.into()));
        return was.to_vec();
    }
    let mut next: Vec<Column> = vec![];
    for column in was {
        let mut column = column.clone();
        let names = ["a", "b", "c", "d"];
        let taken = |name: &&str| was.iter().chain(&next).any(|it| it.name == *name);
        let free: Vec<_> = names.into_iter().filter(|name| !taken(name)).collect();
        let twins = was.iter().filter(|it| it.name != column.name);
        let twins = twins.filter(|it| it.kind == column.kind && !it.optional);
        let twins: Vec<_> = twins.map(|it| it.name).collect();
        match dice.below(16) {
            0 => {
                plan.drops.insert(key(column.name));
                continue;
            }
            1..4 => {
                if let Some(name) = dice.pick(&free) {
                    plan.drops.insert(key(column.name));
                    plan.fills.insert(key(name), Fill::Copy(column.name.into()));
                    column.name = name;
                    column.optional |= dice.below(3) == 0;
                }
            }
            4..10 if column.optional => {
                let given = match dice.pick(&twins).filter(|_| release.is_multiple_of(2)) {
                    Some(name) => Fill::Copy((*name).into()),
                    None => Fill::Value(value(column.kind, release * 10)),
                };
                plan.fills.insert(key(column.name), given);
                column.optional = false;
            }
            4..8 => column.optional = true,
            11 => column.start = (dice.below(2) == 0).then_some(release * 10 + 3),
            10 => {
                let old = column.kind;
                column.start = None;
                column.kind = KINDS[dice.below(KINDS.len())];
                // What people wrote here as text is a date all along.
                let alike = [old, column.kind] == ["Text", "Date"];
                if old != column.kind && !(alike && dice.below(2) == 0) {
                    plan.drops.insert(key(column.name));
                    let given = Fill::Value(value(column.kind, release * 10 + 1));
                    plan.fills.insert(key(column.name), given);
                }
            }
            _ => {}
        }
        next.push(column);
    }
    for name in ["a", "b", "c", "d"] {
        if was.iter().chain(&next).any(|it| it.name == name) || dice.below(6) > 0 {
            continue;
        }
        let column = Column {
            name,
            kind: KINDS[dice.below(KINDS.len())],
            optional: dice.below(2) == 0,
            n: release * 10 + 2,
            start: (dice.below(3) == 0).then_some(release * 10 + 4),
        };
        // One that is gone could be this one under an old name.
        if plan.drops.is_empty() && (column.optional || column.start.is_some()) {
            next.push(column);
            continue;
        }
        let twins = was.iter().filter(|it| it.kind == column.kind);
        let twins = twins.filter(|it| column.optional || !it.optional);
        let twins: Vec<_> = twins.map(|it| it.name).collect();
        let given = match dice.pick(&twins).filter(|_| release % 2 == 1) {
            Some(name) => Fill::Copy((*name).into()),
            None if column.optional => Fill::Value(Value::Null),
            None => Fill::Value(value(column.kind, column.n + 1)),
        };
        plan.fills.insert(key(name), given);
        next.push(column);
    }
    next
}

struct Step {
    columns: Option<Vec<Column>>,
    image: Image,
    plan: Plan,
}

/// Five releases after each other, each with the answers it was packaged with.
fn line(dice: &mut Dice) -> Vec<Step> {
    let column = |name, n, dice: &mut Dice| Column {
        name,
        kind: KINDS[dice.below(KINDS.len())],
        optional: dice.below(2) == 0,
        n,
        start: None,
    };
    let mut columns = Some(vec![column("a", 1, dice), column("b", 2, dice)]);
    let mut hues = "Red, Blue".to_owned();
    let mut line = vec![Step {
        image: zoo(columns.as_deref(), 0, &hues),
        plan: Plan::default(),
        columns: columns.clone(),
    }];
    let mut earlier: Vec<Release> = vec![];
    for release in 1..5 {
        let Step { image, plan, .. } = &line[release - 1];
        earlier.push(Release::new(&image.compile().unwrap(), plan).unwrap());
        let mut plan = Plan {
            earlier: earlier.clone(),
            ..Plan::default()
        };
        if release == 3 {
            hues += ", Green";
        }
        columns = match &columns {
            None => Some(vec![column("a", release * 10, dice)]),
            Some(_) if dice.below(16) == 0 => {
                plan.drops.insert("zoo".into());
                None
            }
            Some(was) => Some(change(was, release, dice, &mut plan)),
        };
        let image = zoo(columns.as_deref(), release, &hues);
        let covered = plan.fits(&image);
        let covered = covered.and_then(|()| plan.covers(&image.compile().unwrap()));
        covered.unwrap_or_else(|error| panic!("release {release}: {error:#}\n{}", image.source));
        line.push(Step {
            columns: columns.clone(),
            image,
            plan,
        });
    }
    line
}

/// What the page has to say about the two rows that were there from `from` on,
/// worked out from what each release said.
fn expected(line: &[Step], from: usize) -> Vec<String> {
    let Some(columns) = &line[from].columns else {
        return vec![];
    };
    let row = |bare: usize| -> BTreeMap<&str, Value> {
        let values = columns.iter().map(|it| match it.optional && bare == 1 {
            true => (it.name, Value::Null),
            false => (it.name, value(it.kind, it.n + bare)),
        });
        values.collect()
    };
    let mut rows = [row(0), row(1)];
    for step in &line[from + 1..] {
        let Some(columns) = &step.columns else {
            return vec![];
        };
        rows = rows.map(|old| {
            let next = columns.iter().map(|it| {
                let key = format!("zoo.{}", it.name);
                let mut own = old.get(it.name).filter(|value| !value.is_null());
                own = own.filter(|_| !step.plan.drops.contains(&key));
                let given = || match step.plan.fills.get(&key) {
                    Some(Fill::Value(value)) => value.clone(),
                    Some(Fill::Copy(name)) => old[name.as_str()].clone(),
                    _ if old.contains_key(it.name) => Value::Null,
                    _ => it.start.map_or(Value::Null, |n| value(it.kind, n)),
                };
                (it.name, own.cloned().unwrap_or_else(given))
            });
            next.collect()
        });
    }
    let columns = line[line.len() - 1].columns.iter().flatten();
    let columns: Vec<_> = columns.collect();
    let said = |(n, name): (usize, &str)| {
        let said = columns.iter().map(|it| match &rows[n][it.name] {
            Value::Null => format!("no {}", it.name),
            Value::String(text) if it.kind == "DateTime" => {
                format!("{} {}", it.name, text[..16].replace('T', " "))
            }
            Value::String(text) => format!("{} {text}", it.name),
            value => format!("{} {value}", it.name),
        });
        let mut said: Vec<_> = said.collect();
        said.insert(0, format!("{} {name}", n + 1));
        said
    };
    ["Ana", "Ben"]
        .into_iter()
        .enumerate()
        .flat_map(said)
        .collect()
}

/// What the page says at the end for somebody who opened these releases.
fn open(dir: &Path, line: &[Step], from: usize, stops: &[usize]) -> Vec<String> {
    let file = dir.join(format!("{from}{stops:?}.sqlite"));
    let mut desk = LoanDesk::new(&file, line[from].image.clone());
    if line[from].columns.is_some() {
        for (name, form) in [("Ana", "Full"), ("Ben", "Bare"), ("Cas", "Bare")] {
            desk.done(form, json!({"name":name}));
        }
        desk.done("Free 3", json!({}));
    }
    for (n, stop) in stops.iter().enumerate() {
        let Step { image, plan, .. } = &line[*stop];
        let moved = Database::bring_up(&file, image, plan, n as u64 + 1, None).unwrap();
        if let Moved::Kept { why, .. } = moved {
            return vec![format!("Kept at {stop}: {why}")];
        }
    }
    desk.reopen();
    if line[line.len() - 1].columns.is_some() {
        // No row gets the ID of one that is gone.
        desk.done("Full", json!({"name":"Dot"}));
    }
    Database::verify(&file).unwrap();
    says(&desk.view())
}

#[test]
fn an_update_says_when_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("app.sqlite");
    let mut desk = LoanDesk::new(&file, own(LENDING));
    desk.done("befriend", json!({"name":"Sam"}));
    let next = own(&changed(&[("title \"Lent out\"", "title \"Lent\"")]));
    let now = || Clock::local(None).unwrap().now;
    let before = now();
    let moved = Database::bring_up(&file, &next, &Plan::default(), 1, None).unwrap();
    assert!(matches!(moved, Moved::Updated));
    let after = now();
    desk.reopen();
    let history = &desk.view()["history"];
    let when = history[1]["when"].as_str().unwrap().to_owned();
    assert!(
        (&before..=&after).contains(&&when),
        "{before} {when} {after}"
    );
    Database::verify(&file).unwrap();
}

/// A drill that fails by now shows whether anybody still runs it.
#[test]
fn a_package_with_other_comments_opens_as_quickly_the_next_time() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("app.sqlite");
    let source = "app Notes

table notes { id: Int, what: Text }

pub(web) spark add(what: Text):
    needs notes.write
    notes.insert(what: what)

drill \"One more\":
    human add(\"Tea\")
    expect \"Notes\" == 1

page \"Notes\":
    needs notes.read
    metric \"Notes\" notes.count()
    form \"Add\" -> add:
        field what \"What\"
";
    LoanDesk::new(&file, own(source));
    let mut noted = own(&format!("// What to remember.\n{source}"));
    let open = |image: &Image| Database::bring_up(&file, image, &Plan::default(), 1, None);
    assert!(matches!(open(&noted).unwrap(), Moved::Same));
    let (right, wrong) = ("\"Notes\" == 1", "\"Notes\" == 2");
    noted.source = noted.source.replace(right, wrong);
    assert!(open(&noted).is_err());
    let db = rusqlite::Connection::open(&file).unwrap();
    let edit = "UPDATE texts SET source=replace(source,?1,?2)";
    assert_eq!(db.execute(edit, [right, wrong]).unwrap(), 1);
    assert!(matches!(open(&noted).unwrap(), Moved::Same));
}

/// The order of a list to pick from is no part of the fingerprint, and people
/// see it.
#[test]
fn another_order_of_choices_is_an_update() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("app.sqlite");
    LoanDesk::new(&file, own(LENDING));
    let next = own(&changed(&[("Tool, Book, Other }", "Book, Tool, Other }")]));
    let moved = Database::bring_up(&file, &next, &Plan::default(), 1, None).unwrap();
    assert!(matches!(moved, Moved::Updated));
    let view = LoanDesk::saved(&file).view();
    assert!(
        view.to_string().contains(r#"["Book","Tool","Other"]"#),
        "{view}"
    );
}

#[test]
fn skipping_releases_ends_where_opening_each_one_does() {
    let tried = |seed: u64| {
        let mut dice = Dice(seed * 0x9e37_79b9);
        let line = line(&mut dice);
        let dir = tempfile::tempdir().unwrap();
        let last = line.len() - 1;
        for from in 0..last {
            let all: Vec<_> = (from + 1..=last).collect();
            let each = open(dir.path(), &line, from, &all);
            let kept = expected(&line, from);
            assert!(
                each.starts_with(&kept),
                "line {seed}, {from}: {each:?}\n{kept:?}"
            );
            let mut some = all.clone();
            some.retain(|it| *it == last || dice.below(2) == 0);
            let mut ways = vec![vec![last], some];
            ways.dedup();
            for stops in ways.iter().filter(|stops| **stops != all) {
                let found = open(dir.path(), &line, from, stops);
                let story: Vec<_> = (line[from..].iter())
                    .map(|Step { columns, plan, .. }| {
                        format!("{columns:?} {:?} {:?}", plan.fills, plan.drops)
                    })
                    .collect();
                let story = story.join("\n");
                assert_eq!(found, each, "line {seed}, {from} to {stops:?}\n{story}");
            }
        }
    };
    std::thread::scope(|scope| {
        for part in 0..4 {
            scope.spawn(move || (0..12).for_each(|n| tried(n * 4 + part)));
        }
    });
}
