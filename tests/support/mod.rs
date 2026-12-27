//! Small refund desks on disk, and the `frag` commands that change them.
// Each test program uses a different part of this.
#![allow(dead_code)]
pub mod lending;
use serde_json::{Value, json};
use shrapnel::{
    language::{Bundle, read_drill_seed, read_seed},
    room::{Access, Actor, Image, Reply, Role, parse_request, storage::Database},
    runtime::Clock,
};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    path::{Path, PathBuf},
    process::{Command, Stdio},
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
    read(Command::new(env!("CARGO_BIN_EXE_frag")).args(args))
}

/// The same on a computer whose clock says this.
pub fn frag_at(now: &str, args: &[&str]) -> (bool, Value) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_frag"));
    read(command.env("SHRAPNEL_NOW", now).args(args))
}

fn read(command: &mut Command) -> (bool, Value) {
    let output = command.output().unwrap();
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

/// A session whose people decide at moments that the test chooses.
pub struct Desk {
    pub db: Database,
    pub now: String,
    pub seed: u64,
    asked: usize,
}

impl Desk {
    fn with(db: Database, now: &str) -> Self {
        Self {
            db,
            now: now.into(),
            seed: 7,
            asked: 0,
        }
    }

    pub fn new(file: &Path, app: &Path, now: &str) -> Self {
        Self::with(Database::open(file, image(app)).unwrap(), now)
    }

    /// The same file in what could be another process on another day.
    pub fn again(file: &Path, now: &str) -> Self {
        Self::with(Database::reopen(file).unwrap(), now)
    }

    pub fn ask(&mut self, who: &str, role: Role, body: &Value) -> Reply {
        let body = serde_json::to_vec(body).unwrap();
        let actor = Actor {
            id: who.into(),
            role,
        };
        let most = self.db.max_request();
        let request = match Access::local_demo().request(&actor, &body, most) {
            Ok(request) => request,
            Err(reply) => return reply,
        };
        self.seed += 1;
        let clock = Clock {
            now: self.now.clone(),
            seed: self.seed,
        };
        self.db.at(clock).dispatch(&actor, request).unwrap()
    }

    pub fn view(&mut self) -> Value {
        let reply = self.ask("Ana", Role::Reviewer, &json!({"op":"view"}));
        assert_eq!(reply.status, 200, "{}", reply.body);
        reply.body
    }

    /// The decision that the button or form with this label offers now. A
    /// label can have a detail after a slash.
    pub fn offer(&mut self, label: &str, fields: Value) -> Value {
        let view = self.view();
        let (label, detail) = label.split_once('/').unwrap_or((label, ""));
        let choice = view["choices"]
            .as_array()
            .unwrap()
            .iter()
            .find(|choice| {
                choice["label"] == label && (detail.is_empty() || choice["detail"] == detail)
            })
            .unwrap_or_else(|| panic!("No {label} in {view}"));
        self.asked += 1;
        let mut body = json!({"op":"change","room":"main","at":view["at"],
            "id":format!("{}-{}", view["at"], self.asked),
            "action":{"kind":"choose","choice":choice["number"],"fields":fields}});
        if view.get("now").is_some() {
            body["offer"] = choice["offer"].clone();
        }
        body
    }

    pub fn press(&mut self, label: &str, fields: Value) -> Reply {
        let body = self.offer(label, fields);
        self.ask("Ana", Role::Reviewer, &body)
    }

    pub fn does(&mut self, label: &str, fields: Value) -> Value {
        let reply = self.press(label, fields);
        assert_eq!(reply.status, 200, "{label}: {}", reply.body);
        reply.body
    }

    pub fn refuses(&mut self, label: &str, fields: Value, reason: &str) {
        let reply = self.press(label, fields);
        let text = reply.body["error"].as_str().unwrap_or_default();
        assert!(
            reply.status != 200 && text.contains(reason),
            "{label}: {}",
            reply.body
        );
    }

    /// Approve or reject the draft that was decision `proposal`.
    pub fn review(&mut self, who: &str, kind: &str, proposal: usize) -> Reply {
        self.asked += 1;
        let at = self.view()["at"].clone();
        let mut body = json!({"op":"change","room":"main","at":at,"id":format!("{at}-{}", self.asked),
            "action":{"kind":kind,"proposal":proposal}});
        if kind == "reject" {
            body["action"]["reason"] = json!("Not now");
        }
        self.ask(who, Role::Reviewer, &body)
    }

    pub fn verify(&mut self) -> Value {
        let reply = self.ask("Ana", Role::Reviewer, &json!({"op":"verify"}));
        assert_eq!(reply.status, 200, "{}", reply.body);
        reply.body
    }

    /// Everything that was decided, as `Export session` downloads it.
    pub fn recording(&mut self) -> Value {
        let proof = self.verify();
        let through = proof["events"].clone();
        let body = json!({"op":"recording","after":0,"through":through,"digest":proof["digest"]});
        let reply = self.ask("Ana", Role::Reviewer, &body);
        assert_eq!(reply.status, 200, "{}", reply.body);
        reply.body
    }
}

/// What a page says, without its buttons.
pub fn says(view: &Value) -> Vec<String> {
    fn collect(parts: &Value, lines: &mut Vec<String>) {
        for part in parts.as_array().into_iter().flatten() {
            if let Some(text) = part["text"].as_str() {
                let value = match &part["value"] {
                    Value::Null => String::new(),
                    Value::String(value) => format!(": {value}"),
                    value => format!(": {value}"),
                };
                lines.push(format!("{text}{value}"));
            }
            collect(&part["children"], lines);
        }
    }
    let mut lines = vec![];
    collect(&view["elements"], &mut lines);
    lines
}

/// `frag serve --demo` in its own process. It stops with the test.
pub struct Host {
    child: std::process::Child,
    port: u16,
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Host {
    pub fn start(app: &Path, file: &Path, now: Option<&str>) -> Result<Self, String> {
        Self::with(app, file, now, &[])
    }

    pub fn with(app: &Path, file: &Path, now: Option<&str>, more: &[&str]) -> Result<Self, String> {
        let mut command = Command::new(env!("CARGO_BIN_EXE_frag"));
        command
            .args(["--app", text(app), "--db", text(file)])
            .args(["serve", "--demo", "--port", "0"])
            .args(more)
            .env_remove("SHRAPNEL_NOW")
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        if let Some(now) = now {
            command.env("SHRAPNEL_NOW", now);
        }
        let mut child = command.spawn().unwrap();
        let mut said = String::new();
        let mut lines = BufReader::new(child.stderr.take().unwrap());
        while lines.read_line(&mut said).unwrap() > 0 {
            if let Some((_, port)) = said.trim_end().rsplit_once("ready at http://127.0.0.1:") {
                let port = port.parse().unwrap();
                return Ok(Self { child, port });
            }
        }
        child.wait().unwrap();
        Err(said)
    }

    /// Ask as somebody whose browser sends these headers.
    pub fn post(&self, headers: &str, body: &Value) -> (u16, Value) {
        let body = body.to_string();
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        write!(
            stream,
            "POST /api HTTP/1.1\r\nhost: 127.0.0.1:{}\r\nauthorization: Demo lead\r\n\
             content-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n{headers}\r\n{body}",
            self.port,
            body.len()
        )
        .unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).unwrap();
        let (head, body) = reply.split_once("\r\n\r\n").unwrap();
        let status = head.split(' ').nth(1).unwrap().parse().unwrap();
        (status, serde_json::from_str(body).unwrap_or_default())
    }
}
