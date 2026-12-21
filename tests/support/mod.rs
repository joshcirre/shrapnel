//! Small refund desks on disk, and the `frag` commands that change them.
// Each test program uses a different part of this.
#![allow(dead_code)]
use serde_json::{Value, json};
use shrapnel::{
    language::{Bundle, read_drill_seed, read_seed},
    room::{Actor, Image, Role, parse_request, storage::Database},
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub const SECOND: &str = "A second person must approve this refund. Request it instead.";

pub fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples/refunds")
        .join(name)
}

pub fn image(app: &Path) -> Image {
    let bundle = Bundle::read(app).unwrap();
    let program = bundle.compile().unwrap();
    Image {
        grants: program.grants(),
        source: program.source,
        seed: read_seed(app).unwrap(),
        tenant: bundle.tenant,
        drill_seed: read_drill_seed(app).unwrap(),
    }
}

pub struct Session {
    pub db: Database,
    pub at: usize,
}

impl Session {
    pub fn new(file: &Path, app: &Path) -> Self {
        Self {
            db: Database::open(file, image(app)).unwrap(),
            at: 0,
        }
    }

    pub fn send(&mut self, who: &str, role: Role, body: &Value) -> Result<Value, Value> {
        let request = parse_request(&serde_json::to_vec(body).unwrap()).unwrap();
        let actor = Actor {
            id: who.into(),
            role,
        };
        let reply = self.db.dispatch(&actor, request).unwrap();
        if reply.status == 200 {
            Ok(reply.body)
        } else {
            Err(reply.body)
        }
    }

    pub fn act(&mut self, who: &str, action: &Value) -> Result<Value, Value> {
        let id = format!("{who}-{}", self.at);
        let body = json!({"op":"change","room":"main","at":self.at,"id":id,"action":action});
        let reply = self.send(who, Role::Reviewer, &body)?;
        self.at += 1;
        Ok(reply)
    }

    /// Orders come in threes of buttons: the refund form, then the request.
    pub fn choose(&mut self, who: &str, choice: usize, dollars: i64) -> Result<Value, Value> {
        self.act(
            who,
            &json!({"kind":"choose","choice":choice,"fields":{"dollars":dollars}}),
        )
    }

    pub fn refund(&mut self, who: &str, order: usize, dollars: i64) -> Result<Value, Value> {
        self.choose(who, order * 2 - 1, dollars)
    }

    pub fn request(&mut self, who: &str, order: usize, dollars: i64) {
        self.choose(who, order * 2, dollars).unwrap();
    }

    pub fn approve(&mut self, who: &str) {
        let proposal = self.at;
        self.act(who, &json!({"kind":"approve","proposal":proposal}))
            .unwrap();
    }

    pub fn view(&mut self, who: &str, role: Role) -> Value {
        self.send(who, role, &json!({"op":"view"})).unwrap()
    }
}

pub fn frag(args: &[&str]) -> (bool, Value) {
    let output = Command::new(env!("CARGO_BIN_EXE_frag"))
        .args(args)
        .output()
        .unwrap();
    let text = if output.stdout.is_empty() {
        output.stderr
    } else {
        output.stdout
    };
    let text = String::from_utf8(text).unwrap();
    let value = serde_json::from_str(&text).unwrap_or(Value::String(text));
    (output.status.success(), value)
}

pub fn fails(args: &[&str], reason: &str) {
    let (ok, report) = frag(args);
    let text = report["error"].as_str().unwrap_or_default();
    assert!(!ok && text.contains(reason), "{args:?}\n{report}");
}

/// Preview, then repeat the command with the code it gave.
pub fn approve(args: &[&str]) -> Value {
    let (_, preview) = frag(args);
    let code = preview["approve"]
        .as_str()
        .unwrap_or_else(|| panic!("{preview}"));
    let (_, report) = frag(&[args, &["--approve", &code[..12]]].concat());
    report
}

pub fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

/// Write two versions of an app with the same starting rows.
pub fn pair(dir: &Path, old: &str, new: &str, seed: &str) -> (PathBuf, PathBuf) {
    let [a, b] = [("old", old), ("new", new)].map(|(name, source)| {
        let file = dir.join(format!("{name}.shr"));
        fs::write(&file, source).unwrap();
        fs::write(dir.join(format!("{name}.seed.json")), seed).unwrap();
        file
    });
    (a, b)
}

pub fn hunt(new: &Path, old: &Path) -> Value {
    let (ok, report) = frag(&["--app", text(new), "hunt", text(old)]);
    assert!(ok, "{report}");
    report
}

pub fn undrilled(source: &str) -> String {
    let start = source.find("open drill").unwrap();
    let end = source.find("page ").unwrap();
    format!("{}{}", &source[..start], &source[end..])
}

/// Write a changed refund app beside its starting rows.
pub fn variant(dir: &Path, name: &str, change: impl Fn(String) -> String) -> PathBuf {
    let source = change(fs::read_to_string(example("refunds.shr")).unwrap());
    let file = dir.join(format!("{name}.shr"));
    fs::write(&file, source).unwrap();
    fs::copy(
        example("refunds.seed.json"),
        dir.join(format!("{name}.seed.json")),
    )
    .unwrap();
    file
}
