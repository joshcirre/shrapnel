//! Things lent to friends: dates, amounts, rows that go away, and loops that
//! pick some of them.
use super::text;
use serde_json::{Value, json};
use shrapnel::{
    language::compile,
    room::{Actor, Image, Role, parse_request, storage::Database},
    runtime::Clock,
};
use std::path::{Path, PathBuf};

pub const LENDING: &str = include_str!("../fixtures/lending/lending.shr");

/// The app with some lines replaced. Each has to be there once.
pub fn changed(edits: &[(&str, &str)]) -> String {
    edits.iter().fold(LENDING.to_owned(), |source, (old, new)| {
        assert_eq!(source.matches(old).count(), 1, "{old}");
        source.replace(old, new)
    })
}

pub fn own(source: &str) -> Image {
    Image {
        source: source.into(),
        seed: "{}".into(),
        grants: compile(source).unwrap().grants(),
        tenant: None,
        drill_seed: None,
    }
}

pub fn write(dir: &Path, name: &str, source: &str) -> PathBuf {
    let file = dir.join(format!("{name}.shr"));
    std::fs::write(&file, source).unwrap();
    file
}

pub struct LoanDesk {
    pub db: Database,
    pub path: PathBuf,
    /// The moment of everything from here on.
    pub now: String,
    pub turns: usize,
}

impl LoanDesk {
    pub fn new(path: &Path, image: Image) -> Self {
        Self::with(path, Database::open(path, image).unwrap())
    }

    /// A session that is there already, whatever its program is.
    pub fn saved(path: &Path) -> Self {
        Self::with(path, Database::reopen(path).unwrap())
    }

    fn with(path: &Path, db: Database) -> Self {
        Self {
            db,
            path: path.into(),
            now: "2026-12-24T09:00:00".into(),
            turns: 0,
        }
    }

    /// What is there after an update, or after somebody else wrote to it.
    pub fn reopen(&mut self) {
        self.db = Database::reopen(&self.path).unwrap();
    }

    pub fn on(&mut self, now: &str) -> &mut Self {
        self.now = now.into();
        self
    }

    pub fn send(&mut self, body: &Value) -> (u16, Value) {
        let input = parse_request(&serde_json::to_vec(body).unwrap()).unwrap();
        let actor = Actor {
            id: "Lead".into(),
            role: Role::Reviewer,
        };
        let clock = Clock {
            now: self.now.clone(),
            seed: 7,
        };
        let reply = self.db.at(clock).dispatch(&actor, input).unwrap();
        (reply.status, reply.body)
    }

    pub fn view(&mut self) -> Value {
        self.send(&json!({"op":"view"})).1
    }

    /// Press a button or send a form, by its words or by its action.
    pub fn press(&mut self, choice: &str, fields: Value) -> (u16, Value) {
        let view = self.view();
        let choices = view["choices"].as_array().unwrap();
        let mut found = choices.iter();
        let found = found.find(|item| item["label"] == choice || item["action"] == choice);
        let number = &found.unwrap_or_else(|| panic!("{choice} in {view}"))["number"];
        self.turns += 1;
        let id = format!("{}-{}", text(&self.path).len(), self.turns);
        self.send(&json!({"op":"change","room":"main","at":view["at"],"id":id,
            "action":{"kind":"choose","choice":number,"fields":fields}}))
    }

    pub fn done(&mut self, choice: &str, fields: Value) -> Value {
        let (status, body) = self.press(choice, fields);
        assert_eq!(status, 200, "{choice}: {body}");
        body
    }

    pub fn fails(&mut self, choice: &str, fields: Value) -> Value {
        let (status, body) = self.press(choice, fields);
        assert_eq!(status, 422, "{choice}: {body}");
        body
    }

    pub fn lend(&mut self, item: &str, due: Option<&str>) -> Value {
        self.done(
            "lend",
            json!({"item":item,"kind":"Tool","friend":1,"since":"2026-12-01",
                "due":due,"note":null,"value":8900}),
        )
    }
}
