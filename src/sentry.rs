//! Send what failed to the app's maker, through their own Sentry project.
//! The event reads like any other error. The attached report can be run.
//! Nothing here blocks the person using the app, and nothing is lost offline:
//! what was not delivered goes out the next time the app is open.
use crate::desktop;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use shrapnel::room::{
    report::{Attempt, LONG, Report, brief},
    storage::Database,
};
use std::{
    path::{Path, PathBuf},
    str::FromStr,
    sync::mpsc,
    time::{Duration, Instant, SystemTime},
};

/// The rest follows a little later.
const AT_ONCE: usize = 20;
const RETRY: Duration = Duration::from_secs(60);

#[derive(Clone, Debug)]
pub struct Dsn {
    key: String,
    endpoint: String,
}

impl FromStr for Dsn {
    type Err = anyhow::Error;
    fn from_str(text: &str) -> Result<Self> {
        let usage = "Use a Sentry DSN, such as https://KEY@HOST/PROJECT.";
        let (scheme, rest) = text.split_once("://").context(usage)?;
        let (key, place) = rest.split_once('@').context(usage)?;
        let (host, project) = place.rsplit_once('/').context(usage)?;
        let name = host.split(['/', ':']).next().unwrap_or_default();
        ensure!(
            !key.is_empty()
                && key.bytes().all(|b| b.is_ascii_alphanumeric())
                && !name.is_empty()
                && host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-:/_".contains(&b))
                && !project.is_empty()
                && project.bytes().all(|b| b.is_ascii_digit()),
            "{usage}"
        );
        ensure!(
            scheme == "https" || (scheme == "http" && matches!(name, "127.0.0.1" | "localhost")),
            "Reports only leave this computer over https."
        );
        let (host, path) = host
            .split_once('/')
            .map_or((host, String::new()), |(host, path)| {
                (host, format!("/{path}"))
            });
        Ok(Self {
            key: key.into(),
            endpoint: format!("{scheme}://{host}{path}/api/{project}/envelope/"),
        })
    }
}

/// What Sentry calls one version of an app.
pub fn release(app: &str, version: &str) -> String {
    format!("{}@{}", app.to_lowercase(), &version[..12])
}

/// The event that Sentry shows and groups. The report has everything in it.
/// `file` is what the app's maker calls the program, if that is known.
fn event(report: &Report, id: &str, file: Option<&str>) -> Value {
    let source: Vec<_> = report.image.source.lines().collect();
    let module = format!("{}.shr", report.app.to_lowercase());
    let module = file.unwrap_or(&module);
    // Sentry lists the statement that failed last.
    let frames: Vec<_> = report
        .place
        .iter()
        .enumerate()
        .rev()
        .map(|(index, at)| {
            let mut frame = json!({"function":at["in"],"lineno":at["line"],"context_line":at["code"],
                "filename":at["file"].as_str().unwrap_or(module),"in_app":true});
            if at["file"].is_null() {
                let line = at["line"].as_u64().unwrap_or(1) as usize;
                let before = line.saturating_sub(6)..line.saturating_sub(1);
                frame["pre_context"] = json!(source.get(before).unwrap_or_default());
                let after = line..(line + 5).min(source.len());
                frame["post_context"] = json!(source.get(after).unwrap_or_default());
                frame["context_line"] = json!(source.get(line - 1));
            }
            if index == 0 {
                frame["vars"] = json!(report.values);
            }
            frame
        })
        .collect();
    let action = report
        .attempt
        .as_ref()
        .map_or("open the page", |attempt| &attempt.action);
    // Sentry doesn't take an event with a whole file in it. The report has it.
    let attempt = report.attempt.clone().map(|it| Attempt {
        args: brief(&it.args, LONG),
        ..it
    });
    let trail: Vec<_> = report
        .before
        .iter()
        .map(|step| json!({"category":"action","message":step.action,"data":step.args,"level":"info"}))
        .collect();
    let app = file
        .map(|file| format!("--app {file} "))
        .unwrap_or_default();
    let mut extra = json!({"reproduce":format!("Download shrapnel-report.json, then run: frag {app}reproduce shrapnel-report.json")});
    if !report.runs() {
        extra["reproduce"] = json!(format!(
            "This only fails with what the person wrote in {}, which was not sent.",
            report.needs_text.join(" and ")
        ));
    }
    json!({
        "event_id":id, "platform":"other", "level":"error", "logger":"shrapnel",
        "release":release(&report.app, &report.version),
        "transaction":action, "fingerprint":[report.id],
        "tags":{"report":report.id,"reproducible":report.runs()},
        "exception":{"values":[{"type":report.error,"value":action,
            "mechanism":{"type":"shrapnel","handled":true},"stacktrace":{"frames":frames}}]},
        "breadcrumbs":{"values":trail},
        "contexts":{"attempt":attempt}, "extra":extra,
    })
}

/// An event without a report: what failed and where, as far as that is known.
fn bare(failure: &Value, why: &str, id: &str, file: Option<&str>) -> Value {
    let mut event = json!({"event_id":id,"platform":"other","level":"error","logger":"shrapnel",
        "tags":{"reproducible":false},
        "extra":{"reproduce":format!("This could not be reduced to a report. {why}")}});
    let (Some(app), Some(version)) = (failure["app"].as_str(), failure["version"].as_str()) else {
        event["message"] = json!(format!(
            "An attempt failed and could not be reduced to a report. {why}"
        ));
        return event;
    };
    let module = format!("{}.shr", app.to_lowercase());
    let module = file.unwrap_or(&module);
    let place = failure["place"].as_array().into_iter().flatten().rev();
    let frames: Vec<_> = place
        .map(|at| {
            json!({"function":at["in"],"lineno":at["line"],"context_line":at["code"],
                "filename":at["file"].as_str().unwrap_or(module),"in_app":true})
        })
        .collect();
    event["release"] = json!(release(app, version));
    event["transaction"] = failure["action"].clone();
    event["exception"] = json!({"values":[{"type":failure["error"],"value":failure["action"],
        "mechanism":{"type":"shrapnel","handled":true},"stacktrace":{"frames":frames}}]});
    event
}

fn envelope(id: &str, event: &Value, report: Option<&Report>) -> Result<Vec<u8>> {
    let mut body = vec![];
    let mut line = |header: Value, data: Option<&[u8]>| {
        body.extend(header.to_string().into_bytes());
        body.push(b'\n');
        if let Some(data) = data {
            body.extend(data);
            body.push(b'\n');
        }
    };
    line(json!({"event_id":id}), None);
    let text = event.to_string();
    line(
        json!({"type":"event","length":text.len()}),
        Some(text.as_bytes()),
    );
    if let Some(report) = report {
        let text = serde_json::to_vec(report)?;
        line(
            json!({"type":"attachment","length":text.len(),"filename":"shrapnel-report.json",
                "content_type":"application/json"}),
            Some(&text),
        );
    }
    Ok(body)
}

impl Dsn {
    fn send(&self, body: &[u8]) -> Result<(), ureq::Error> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(20)))
            // A report can have 4 MiB, and an upload can be slow.
            .timeout_global(Some(Duration::from_secs(20 + body.len() as u64 / 16_000)))
            // A sign-in page that says 200 has not taken the report.
            .max_redirects(0)
            .build()
            .into();
        let client = concat!("frag/", env!("CARGO_PKG_VERSION"));
        let reply = agent
            .post(&self.endpoint)
            .header("Content-Type", "application/x-sentry-envelope")
            .header("User-Agent", client)
            .header(
                "X-Sentry-Auth",
                format!(
                    "Sentry sentry_version=7, sentry_client={client}, sentry_key={}",
                    self.key
                ),
            )
            .send(body)?;
        if !reply.status().is_success() {
            return Err(ureq::Error::StatusCode(reply.status().as_u16()));
        }
        Ok(())
    }
}

pub type News = (String, Value, Option<Box<Report>>);

/// Without the report when the two are too big for Sentry.
fn post(dsn: &Dsn, id: &str, event: &Value, report: Option<&Report>) -> Result<()> {
    match dsn.send(&envelope(id, event, report)?) {
        Err(ureq::Error::StatusCode(413)) if report.is_some() => {
            dsn.send(&envelope(id, event, None)?)?;
        }
        sent => sent?,
    }
    Ok(())
}

/// What became of one event.
enum Sent {
    /// Sentry has it, or will never take it. Either way it is done with.
    Settled,
    /// Sentry would not take this one now.
    Later,
    /// There is no point in trying the others now.
    Stop,
}

fn settle(dsn: &Dsn, id: &str, event: &Value, report: Option<&Report>) -> Sent {
    let Err(error) = post(dsn, id, event, report) else {
        return Sent::Settled;
    };
    match error.downcast_ref() {
        Some(ureq::Error::StatusCode(400 | 413)) => Sent::Settled,
        Some(ureq::Error::StatusCode(429)) => Sent::Stop,
        Some(ureq::Error::StatusCode(_)) => Sent::Later,
        _ => Sent::Stop,
    }
}

/// Two packages of one program have the same release, and can still differ in
/// what old rows get. So an event from the one that is open has its number.
fn built(event: &mut Value, build: u64) {
    event["dist"] = json!(build.to_string());
}

/// Deliver what failed and was not sent yet. Says whether that was everything.
/// `from` is where this round starts. The next one goes on after it, so that
/// one Sentry won't take doesn't hold up the others.
fn deliver(
    session: &Path,
    dsn: &Dsn,
    file: Option<&str>,
    build: Option<u64>,
    news: &mut Option<News>,
    from: &mut usize,
) -> Result<bool> {
    let mut later = false;
    if *from == 0
        && let Some((id, event, report)) = news
    {
        match settle(dsn, id, event, report.as_deref()) {
            Sent::Settled => *news = None,
            Sent::Later => later = true,
            Sent::Stop => {
                *from = 1;
                return Ok(false);
            }
        }
    }
    let waiting = Database::unreported(session, *from, AT_ONCE)?;
    let next = waiting.get(AT_ONCE - 1).map(|last| last + 1);
    let all = *from == 0 && next.is_none();
    let build = build.filter(|_| !waiting.is_empty());
    let build = match build {
        Some(build) => Some((desktop::release(&Database::read_image(session)?)?, build)),
        None => None,
    };
    for number in waiting {
        // Sending the same one twice, after a lost reply, counts once.
        let id = Database::report_key(session, number)?;
        let report = Database::report(session, number, false);
        let mut event = match &report {
            Ok(report) => event(report, &id, file),
            Err(error) => bare(
                &Database::failure(session, number).unwrap_or_default(),
                &format!("{error:#}"),
                &id,
                file,
            ),
        };
        // It can be from before an update.
        if let Some((release, build)) = &build
            && event["release"] == *release
        {
            built(&mut event, *build);
        }
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?;
        event["timestamp"] = json!(now.as_secs());
        match settle(dsn, &id, &event, report.as_ref().ok()) {
            Sent::Settled => Database::reported(session, number, &id)?,
            Sent::Later => later = true,
            // It can be this one that never arrives, so start after it.
            Sent::Stop => {
                *from = number + 1;
                return Ok(false);
            }
        }
    }
    *from = next.unwrap_or_default();
    Ok(all && !later)
}

/// An update that could not be applied here. The ID stays the same each time
/// this person opens the app, so it counts once.
pub fn held(
    session: &Path,
    release: &str,
    from: &str,
    file: Option<&str>,
    released: u64,
    why: &str,
    report: Option<Box<Report>>,
) -> Result<News> {
    let id = Database::held_key(session, released)?;
    let app = release.split('@').next();
    let mut event = match &report {
        Some(report) => event(report, &id, file),
        None => json!({"event_id":id,"platform":"other","level":"error","logger":"shrapnel",
            "release":release,"fingerprint":["held",app,why]}),
    };
    event["message"] = json!(format!(
        "An update did not fit someone's data, so they still run the version before it. {why}"
    ));
    event["tags"]["update"] = json!(released.to_string());
    built(&mut event, released);
    // The release is the new one. They still have this.
    event["tags"]["from"] = json!(from);
    Ok((id, event, report))
}

/// How long somebody in a terminal waits for a report to go out.
const PATIENCE: Duration = Duration::from_secs(5);

/// Send what failed right away, for an app that ends after each command. What
/// doesn't make it goes out after the next failure, or with the window open.
pub fn send(session: &Path, dsn: Dsn, file: Option<String>, build: u64) {
    let session = session.to_owned();
    let (done, sent) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = deliver(
            &session,
            &dsn,
            file.as_deref(),
            Some(build),
            &mut None,
            &mut 0,
        );
        let _ = done.send(());
    });
    let _ = sent.recv_timeout(PATIENCE);
}

/// Wakes the thread that sends. Dropping it stops the thread.
pub struct Reporter(mpsc::Sender<()>);

impl Reporter {
    /// `file` is what the app's maker calls its program. `build` is the number
    /// of the package, if the rows are on its version.
    pub fn start(
        session: PathBuf,
        dsn: Dsn,
        file: Option<String>,
        build: Option<u64>,
        mut news: Option<News>,
    ) -> Self {
        let (wake, asleep) = mpsc::channel();
        std::thread::spawn(move || {
            let mut from = 0;
            loop {
                // This round takes everything that has failed by now.
                while asleep.try_recv().is_ok() {}
                let done = deliver(&session, &dsn, file.as_deref(), build, &mut news, &mut from);
                if matches!(done, Ok(true)) {
                    if asleep.recv().is_err() {
                        return;
                    }
                    continue;
                }
                // One more failure is no reason to ask Sentry again sooner.
                let until = Instant::now() + RETRY;
                loop {
                    match asleep.recv_timeout(until.saturating_duration_since(Instant::now())) {
                        Ok(()) => {}
                        Err(mpsc::RecvTimeoutError::Timeout) => break,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    }
                }
            }
        });
        Self(wake)
    }

    pub fn wake(&self) {
        let _ = self.0.send(());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dsn_names_one_project_and_stays_on_https() {
        let dsn: Dsn = "https://abc123@o1.ingest.us.sentry.io/450".parse().unwrap();
        assert_eq!(
            dsn.endpoint,
            "https://o1.ingest.us.sentry.io/api/450/envelope/"
        );
        let own: Dsn = "https://abc@errors.example.com/sentry/7".parse().unwrap();
        assert_eq!(
            own.endpoint,
            "https://errors.example.com/sentry/api/7/envelope/"
        );
        assert!("http://abc@127.0.0.1:9000/1".parse::<Dsn>().is_ok());
        for bad in [
            "http://abc@sentry.example.com/1",
            "https://sentry.io/1",
            "https://abc@sentry.io/",
            "https://abc@sentry.io/one",
            "https://a b@sentry.io/1",
            "http://abc@127.0.0.1.example.com/1",
        ] {
            assert!(bad.parse::<Dsn>().is_err(), "{bad}");
        }
    }

    /// Takes every event but the first one, which it hangs up on each time.
    fn fussy() -> (Dsn, mpsc::Receiver<String>) {
        use std::io::{BufRead, BufReader, Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let dsn = format!("http://abc@{}/1", server.local_addr().unwrap());
        let (asked, seen) = mpsc::channel();
        std::thread::spawn(move || {
            let mut first = None;
            for client in server.incoming() {
                let mut client = BufReader::new(client.unwrap());
                let (mut line, mut length) = (String::new(), 0);
                while client.read_line(&mut line).unwrap() > 2 {
                    if let Some(size) = line.to_lowercase().strip_prefix("content-length:") {
                        length = size.trim().parse().unwrap();
                    }
                    line.clear();
                }
                let mut body = vec![0; length];
                client.read_exact(&mut body).unwrap();
                let head = body.split(|byte| *byte == b'\n').next().unwrap();
                let head: Value = serde_json::from_slice(head).unwrap();
                let id = head["event_id"].as_str().unwrap().to_owned();
                if *first.get_or_insert_with(|| id.clone()) != id {
                    let reply = "HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}";
                    client.get_mut().write_all(reply.as_bytes()).unwrap();
                }
                if asked.send(id).is_err() {
                    return;
                }
            }
        });
        (dsn.parse().unwrap(), seen)
    }

    const LOG: &str = r#"app Log

table lines { id: Int }

pub(web) spark add(size: Int):
    needs lines.write
    lines.insert(id: size / 0)

page "Log":
    needs lines.read
    form "Add" -> add { field size "Size" }
    metric "All" lines.count()
"#;

    fn session(path: &Path, source: &str) -> Database {
        use shrapnel::{language::compile, room::Image};
        let image = Image {
            source: source.into(),
            seed: "{}".into(),
            grants: compile(source).unwrap().grants(),
            tenant: None,
            drill_seed: None,
        };
        Database::open(path, image).unwrap()
    }

    fn fails(db: &mut Database, id: usize, fields: &Value) {
        use shrapnel::room::{Actor, Role, parse_request};
        let actor = Actor {
            id: "Ana".into(),
            role: Role::Reviewer,
        };
        let input = json!({"op":"change","room":"main","at":0,"id":format!("t{id}"),
            "action":{"kind":"choose","choice":1,"fields":fields}});
        let input = parse_request(input.to_string().as_bytes()).unwrap();
        let body = db.dispatch(&actor, input).unwrap().body;
        assert_eq!(body["code"], "app_fault", "{body}");
    }

    #[test]
    fn a_whole_file_is_in_the_report_and_not_in_the_event() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("files.sqlite");
        let source = LOG
            .replace("size: Int", "size: Text")
            .replace("size / 0", "len(size) / 0");
        let line = |day| format!("{:02}-07-2026;Quokka;0612345678\n", day % 31 + 1);
        let file: String = (0..1_000).map(line).collect();
        fails(&mut session(&path, &source), 1, &json!({"size":file}));
        let report = Database::report(&path, 1, false).unwrap();
        let event = event(&report, "1", None);
        let shown = event["contexts"]["attempt"]["args"]["size"].as_str();
        assert!(shown.unwrap().starts_with("01-07-2026;text 1;"), "{event}");
        let body = envelope("1", &event, Some(&report)).unwrap();
        let body = String::from_utf8(body).unwrap();
        assert!(!body.contains("Quokka") && !body.contains("0612345678"));
        assert!(event.to_string().len() < 5_000 && body.len() > 25_000);
    }

    #[test]
    fn one_that_never_arrives_does_not_hold_up_the_others() {
        let dir = tempfile::tempdir().unwrap();
        for update in [false, true] {
            let path = dir.path().join(format!("{update}.sqlite"));
            let mut db = session(&path, LOG);
            for size in 1..=3 {
                fails(&mut db, size, &json!({"size":size}));
            }
            let mut all = vec![];
            let mut news = update.then(|| {
                all.push("update".to_owned());
                let event = json!({"event_id":"update"});
                ("update".to_owned(), event, None)
            });
            all.extend((1..=3).map(|number| Database::report_key(&path, number).unwrap()));

            let (dsn, seen) = fussy();
            let mut from = 0;
            for sent in [&all[..1], &all[1..], &all[..1]] {
                assert!(!deliver(&path, &dsn, None, None, &mut news, &mut from).unwrap());
                for id in sent {
                    let wait = Duration::from_secs(10);
                    assert_eq!(&seen.recv_timeout(wait).unwrap(), id);
                }
                assert!(seen.try_recv().is_err());
            }
        }
    }
}
