//! `frag serve --answer COMMAND`. Each question of a fuse to a model or a service
//! goes to a command of whoever runs this, one process for each. The page never
//! waits for it, and a reply that doesn't fit comes back to it with the reason.
use super::*;
use serde_json::from_slice;
use shrapnel::{
    room::{Asked, Request as Input, Through},
    runtime::Row,
};
use std::{
    collections::HashMap,
    io::{Read, Write},
    process::{Command, Stdio},
    time::Instant,
};
use tokio::sync::Semaphore;

const AT_ONCE: usize = 4;
const LONGEST: Duration = Duration::from_secs(300);
const LARGEST: u64 = 1024 * 1024;
/// How long to wait after each time that it didn't work.
const AGAIN: [u64; 4] = [1, 10, 60, 600];

type Key = (String, String, i64);

/// How often a question was tried, and when it is its turn again.
#[derive(Default)]
struct Tried {
    times: usize,
    next: Option<Instant>,
    /// Somebody is at it.
    busy: bool,
    problem: Option<String>,
    /// Whether a rule of the app said that, so it is in words for people.
    ruled: bool,
}

impl Tried {
    /// Nothing tries it again until somebody asks for that.
    fn given_up(&self) -> bool {
        !self.busy && self.times > AGAIN.len()
    }
}

/// The app itself turned a reply away.
#[derive(Debug)]
struct Ruled(String);

impl std::fmt::Display for Ruled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Ruled {}

#[derive(Default)]
pub(super) struct Desk(Mutex<HashMap<Key, Tried>>);

/// Run the command with one line, and take what it prints.
pub(super) fn run(command: &str, option: &str, line: &Value) -> Result<Vec<u8>> {
    let (shell, flag) = match cfg!(windows) {
        true => ("cmd", "/C"),
        false => ("sh", "-c"),
    };
    let mut child = Command::new(shell)
        .args([flag, command])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .with_context(|| format!("The command of {option} did not start."))?;
    let (mut into, out) = (child.stdin.take(), child.stdout.take());
    let line = format!("{line}\n");
    // It can end without reading that, and it can print a lot first.
    std::thread::spawn(move || {
        if let Some(mut into) = into.take() {
            let _ = into.write_all(line.as_bytes());
        }
    });
    let (sender, printed) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut text = vec![];
        let read = out.map(|out| out.take(LARGEST + 1).read_to_end(&mut text));
        let _ = sender.send(read.is_some_and(|read| read.is_ok()).then_some(text));
    });
    let text = printed.recv_timeout(LONGEST);
    let text = match text {
        Ok(Some(text)) if text.len() as u64 <= LARGEST => text,
        other => {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!(match other {
                Ok(Some(_)) => "It printed more than 1 MB.",
                Ok(None) => "What it printed can't be read.",
                Err(_) => "It took more than five minutes.",
            });
        }
    };
    let status = child.wait()?;
    ensure!(status.success(), "It ended with {status}.");
    Ok(text)
}

/// Enough of a text for one line on a page.
fn short(text: &str) -> String {
    text.trim().chars().take(300).collect()
}

fn ask(command: &str, question: &Value) -> Result<Value> {
    let text = run(command, "--answer", question)?;
    from_slice(&text).context("It has to print one JSON value and nothing else.")
}

impl Host {
    /// Put the reply where a form on the page would.
    fn reply(&self, asked: &Asked, reply: Value) -> Result<()> {
        let mut session = self.locked()?;
        let takes = session.program().takes(Through::Answer, &asked.name);
        let whole = takes.is_some_and(|takes| takes.iter().any(|(name, _)| name == "reply"));
        let mut args = match reply {
            reply if whole => Row::from([("reply".to_owned(), reply)]),
            Value::Object(fields) => fields.into_iter().collect(),
            _ => anyhow::bail!("It has to print a JSON object with what the schema says."),
        };
        ensure!(whole || !args.contains_key("id"), "The reply has no `id`.");
        args.insert("id".into(), asked.id.into());
        let input = Input::Call {
            room: asked.room.clone(),
            action: asked.name.clone(),
            args,
            id: None,
            through: Through::Answer,
        };
        let actor = Actor::model();
        let clock = self.clock(None)?;
        let access = self.access();
        let reply = self.dispatch(&mut session, (&access, &actor), input, clock)?;
        let reason = reply.body["error"]
            .as_str()
            .unwrap_or("The app refused it.");
        if reply.body["code"] == "invalid_choice" && reply.body["field"].is_null() {
            return Err(Ruled(reason.to_owned()).into());
        }
        ensure!(reply.status == 200, "{reason}");
        Ok(())
    }

    fn questions(&self) -> Vec<Asked> {
        self.locked()
            .map(|session| session.asked())
            .unwrap_or_default()
    }
}

impl Desk {
    /// Take the questions whose turn it is, and forget those that are gone.
    fn turns(&self, open: Vec<Asked>) -> Vec<(Asked, Option<String>)> {
        let mut desk = self.0.lock().unwrap();
        let key = |asked: &Asked| (asked.room.clone(), asked.name.clone(), asked.id);
        let known: std::collections::HashSet<_> = open.iter().map(key).collect();
        desk.retain(|key, tried| tried.busy || known.contains(key));
        let now = Instant::now();
        let mut turns = vec![];
        for asked in open {
            let tried = desk.entry(key(&asked)).or_default();
            let ready = tried.next.is_none_or(|next| next <= now);
            if !tried.busy && tried.times <= AGAIN.len() && ready {
                tried.busy = true;
                turns.push((asked, tried.problem.clone()));
            }
        }
        turns
    }

    fn done(&self, asked: &Asked, result: Result<()>) {
        let mut desk = self.0.lock().unwrap();
        let key = (asked.room.clone(), asked.name.clone(), asked.id);
        let Err(error) = result else {
            // Whoever looked just before this can still have it as open.
            let tried = desk.entry(key).or_default();
            (tried.busy, tried.times) = (false, AGAIN.len() + 1);
            return;
        };
        let tried = desk.entry(key).or_default();
        tried.busy = false;
        let wait = AGAIN.get(tried.times);
        tried.times += 1;
        tried.next = wait.map(|wait| Instant::now() + Duration::from_secs(*wait));
        let then = match wait {
            Some(wait) => format!("It goes again in {wait} s."),
            None => "It stays open. A form on the page can still answer it.".into(),
        };
        eprintln!(
            "No answer to {} #{}: {error:#} {then}",
            asked.name, asked.id
        );
        tried.problem = Some(format!("{error:#}"));
        tried.ruled = error.is::<Ruled>();
    }

    /// What a page says about the questions that this person waits for. In an
    /// app where people have their own rows, only who asked hears of it.
    pub(super) fn waits(&self, open: &[Asked], room: &str, person: &str) -> Vec<Value> {
        let desk = self.0.lock().unwrap();
        let own = |asked: &&Asked| {
            asked.room == room && asked.by.as_deref().is_none_or(|by| by == person)
        };
        let told = |asked: &Asked| {
            let key = (asked.room.clone(), asked.name.clone(), asked.id);
            let mut told = json!({"name":asked.name,"id":asked.id});
            let Some(tried) = desk.get(&key).filter(|tried| tried.problem.is_some()) else {
                return told;
            };
            let args = asked.request["args"].as_object().into_iter().flatten();
            let mut about = args.filter_map(|(_, value)| value.as_str());
            if let Some(about) = about.find(|text| !text.trim().is_empty()) {
                told["about"] = short(about).into();
            }
            told["failed"] = json!(true);
            if tried.given_up() {
                told["given_up"] = json!(true);
            }
            if tried.ruled
                && let Some(problem) = &tried.problem
            {
                told["reason"] = short(problem).into();
            }
            told
        };
        open.iter().filter(own).map(told).collect()
    }

    /// Begin again with what nothing tries anymore.
    pub(super) fn again(&self, open: &[Asked], room: &str, person: &str) {
        let mut desk = self.0.lock().unwrap();
        for asked in open {
            let own = asked.by.as_deref().is_none_or(|by| by == person);
            let key = (asked.room.clone(), asked.name.clone(), asked.id);
            if asked.room == room
                && own
                && let Some(tried) = desk.get_mut(&key).filter(|tried| tried.given_up())
            {
                (tried.times, tried.next) = (0, None);
            }
        }
    }
}

pub(super) async fn follow(host: Arc<Host>, command: String) {
    let mut steps = host.updates.listen();
    let desk = host.desk.clone();
    let room = Arc::new(Semaphore::new(AT_ONCE));
    loop {
        let look = host.clone();
        let open = tokio::task::spawn_blocking(move || look.questions()).await;
        for (asked, problem) in desk.turns(open.unwrap_or_default()) {
            let (host, desk, room) = (host.clone(), desk.clone(), room.clone());
            let command = command.clone();
            tokio::spawn(async move {
                let Ok(_place) = room.acquire_owned().await else {
                    return;
                };
                let mut question = asked.request.clone();
                if let Some(problem) = problem {
                    question["problem"] = problem.into();
                }
                // The pool of the host is for people, and this can take minutes.
                let (sender, replied) = tokio::sync::oneshot::channel();
                std::thread::spawn(move || {
                    let _ = sender.send(ask(&command, &question));
                });
                let reply = replied
                    .await
                    .unwrap_or_else(|_| anyhow::bail!("It stopped."));
                let done = tokio::task::spawn_blocking(move || {
                    let result = reply.and_then(|reply| host.reply(&asked, reply));
                    desk.done(&asked, result);
                });
                let _ = done.await;
            });
        }
        // Another try can be due without anybody doing something.
        let _ = tokio::time::timeout(Duration::from_secs(1), steps.changed()).await;
    }
}
