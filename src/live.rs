//! The local/OCI HTTP adapter for the shared runtime. The static player
//! stays independent and has no writable API.
use crate::{
    change, pack, reading,
    sentry::{Dsn, Reporter},
};
use anyhow::{Context, Result, ensure};
use axum::{
    Router,
    body::{Body, Bytes, to_bytes},
    extract::{Request, State},
    http::{HeaderMap, Method},
    response::Response,
};
use clap::Args;
use serde_json::{Value, json};
use shrapnel::{
    language::{Bundle, Names},
    room::{
        Access, Actor, Image, Reply, Role, Sent,
        storage::{Database, MOVED},
    },
    runtime::Clock,
};
use std::{
    fs,
    io::ErrorKind,
    net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, MutexGuard},
    time::Duration,
};
mod answer;
mod calls;
mod members;
mod notify;
mod watch;
pub mod wire;
use members::Members;
pub use notify::Notifier;

pub const HTML: &str = include_str!("live/index.html");
pub const POLICY: &str = "default-src 'none'; connect-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src data:; frame-ancestors 'none'; form-action 'none'; base-uri 'none'";
static ROOM: &str = concat!(
    include_str!("live/connection.js"),
    "\n",
    include_str!("live/review.js"),
    "\n",
    include_str!("live/recording.js"),
    "\n",
    include_str!("live/copy.js"),
    "\n",
    include_str!("live/waiting.js"),
    "\n",
    include_str!("live/signin.js"),
    "\n",
    include_str!("live/notify.js"),
    "\n",
    include_str!("live/room.js")
);
pub static SCRIPT: LazyLock<String> = LazyLock::new(|| {
    let connection = include_str!("../integrations/realtime/session.mjs");
    let room = pack::script("const localSession = null;\n", ROOM);
    format!("{connection}\n{room}")
});
pub static PRACTICE: LazyLock<String> =
    LazyLock::new(|| pack::script(concat!(include_str!("live/memory.js"), "\n"), ROOM));
pub static STYLE: LazyLock<String> =
    LazyLock::new(|| format!("{}\n{}", pack::STYLE, include_str!("live/style.css")));

#[derive(Args)]
pub struct Options {
    /// Try it alone on this computer, as any of a few made-up people
    #[arg(long, conflicts_with = "container")]
    demo: bool,
    /// The people who can use it, from `frag keys`. It notices when the file
    /// changes
    #[arg(long, value_name = "FILE")]
    members: Option<PathBuf>,
    /// Let others on this network open it, without HTTPS. It finds the address,
    /// or takes yours
    #[arg(long, value_name = "ADDRESS", num_args = 0..=1,
        conflicts_with_all = ["container", "cloud"])]
    lan: Option<Option<Ipv4Addr>>,
    /// What others call this host, behind a proxy with HTTPS
    #[arg(long, value_name = "NAME")]
    host: Option<String>,
    /// Show rooms, forks, step numbers and Verify replay to everybody
    #[arg(long)]
    rooms: bool,
    /// Listen on all container interfaces. Requires keys.
    #[arg(long)]
    container: bool,
    /// Use Postgres at DATABASE_URL and listen on [::]:PORT.
    #[arg(long, conflicts_with_all = ["demo","container"])]
    cloud: bool,
    /// Use Postgres on a keyed loopback or container host.
    #[arg(long, conflicts_with_all = ["demo","cloud"])]
    postgres: bool,
    #[arg(long)]
    port: Option<u16>,
    /// Move the session to this version of the program first, if every past
    /// decision stays as it was
    #[arg(long, conflicts_with_all = ["cloud","postgres"])]
    upgrade: bool,
    /// Start a new session with these rows instead of the app's
    #[arg(long, value_name = "ROWS.json", conflicts_with_all = ["cloud","postgres"])]
    seed: Option<PathBuf>,
    /// Send mistakes in the app to this Sentry project, without people's text
    #[arg(long, value_name = "DSN", conflicts_with_all = ["cloud","postgres"])]
    sentry: Option<Dsn>,
    /// Run this for each question to a model or a service. It reads the question
    /// as JSON and prints the reply as JSON
    #[arg(long, value_name = "COMMAND")]
    answer: Option<String>,
    /// Run this for each `notify` that is new on somebody's page. It reads one
    /// line of JSON with the person and the text, and sends it on
    #[arg(long, value_name = "COMMAND", conflicts_with_all = ["cloud","postgres"])]
    notify: Option<String>,
}

pub fn image(file: &Path, allow: Option<Vec<String>>) -> Result<Image> {
    reading::found(file)?;
    if file.extension().is_some_and(|s| s == "sqlite") {
        ensure!(
            allow.is_none(),
            "A session database already pins its grants."
        );
        return Database::read_image(file);
    }
    ensure!(
        file.extension().is_some_and(|s| s == "shr") || file == Path::new("@embedded"),
        "Use a .shr program or a .sqlite shared session"
    );
    let bundle = Bundle::read(file)?;
    let p = bundle.compile()?;
    let mut grants = p.grants();
    if let Some(subset) = allow {
        let subset: Names = subset.into_iter().collect();
        ensure!(subset.is_subset(&grants), "Unknown capability");
        grants = subset;
    }
    let seed = shrapnel::language::read_seed(file)?;
    Ok(Image {
        source: p.source,
        seed,
        grants,
        tenant: bundle.tenant,
        drill_seed: shrapnel::language::read_drill_seed(file)?,
    })
}

/// What its maker calls a program. A session doesn't know.
pub fn program(file: &Path) -> Option<String> {
    let source = file.extension().is_some_and(|ext| ext == "shr");
    let name = file.file_name().filter(|_| source)?;
    Some(name.to_string_lossy().into_owned())
}

fn header<'a>(headers: &'a HeaderMap, key: &'static str) -> Option<&'a str> {
    let mut values = headers.get_all(key).iter();
    let value = values.next()?.to_str().ok()?;
    values.next().is_none().then_some(value)
}

fn response(status: u16, kind: &str, body: impl Into<Body>) -> Response {
    Response::builder()
        .status(status)
        .header("Content-Type", format!("{kind}; charset=utf-8"))
        .header("Cache-Control", "no-store")
        .header("Referrer-Policy", "no-referrer")
        .header("X-Content-Type-Options", "nosniff")
        .header("Content-Security-Policy", POLICY)
        .body(body.into())
        .unwrap()
}

fn unknown() -> Reply {
    Reply::error(
        401,
        "unauthorized",
        "A valid session credential is required.",
    )
}

fn gone() -> Reply {
    Reply::error(
        503,
        "unavailable",
        "Session storage is unavailable. Retry with the same request ID.",
    )
}

fn json_response(reply: Reply) -> Response {
    response(reply.status, "application/json", reply.body.to_string())
}

enum Backend {
    Local(Box<Database>),
    #[cfg(feature = "cloud")]
    Postgres(Box<shrapnel::room::postgres::Postgres>),
}

impl Backend {
    fn cursor(&self) -> usize {
        match self {
            Self::Local(db) => db.cursor(),
            #[cfg(feature = "cloud")]
            Self::Postgres(db) => db.cursor(),
        }
    }

    fn max_request(&self) -> usize {
        match self {
            Self::Local(db) => db.max_request(),
            #[cfg(feature = "cloud")]
            Self::Postgres(db) => db.max_request(),
        }
    }

    fn asked(&self) -> Vec<shrapnel::room::Asked> {
        match self {
            Self::Local(db) => db.asked(),
            #[cfg(feature = "cloud")]
            Self::Postgres(db) => db.asked(),
        }
    }

    fn uses_clock(&self) -> bool {
        match self {
            Self::Local(db) => db.uses_clock(),
            #[cfg(feature = "cloud")]
            Self::Postgres(db) => db.uses_clock(),
        }
    }

    fn program(&self) -> &shrapnel::language::Program {
        match self {
            Self::Local(db) => db.program(),
            #[cfg(feature = "cloud")]
            Self::Postgres(db) => db.program(),
        }
    }
}

/// A packaged app that opens in a browser gives it this first. Others on the
/// computer can see the address it is started with, so the token in it works
/// once, and only for a short while.
pub struct Opening {
    pub token: String,
    pub key: String,
    pub until: std::time::Instant,
}

/// How a packaged app hands out all of itself, or a file from its page.
pub struct Copy {
    /// Writes a new app with everything in this one.
    pub make: Box<dyn Fn() -> Result<PathBuf> + Send + Sync>,
    /// Writes a text to a new file with this name.
    pub save: fn(&str, &str) -> Result<PathBuf>,
    /// Shows that file to its person, on a computer where that works.
    pub show: Option<fn(&Path) -> Result<()>>,
    /// Says where a file is, as people write it.
    pub named: fn(&Path) -> String,
}

/// The names that this goes by. Another site can give itself a name that leads
/// here, so only its own ones count.
#[derive(Default)]
struct Doors {
    /// Whatever is in front of it checks the name.
    any: bool,
    /// Its number on a network. No other site can be called that.
    lan: bool,
    /// The one that others use, behind a proxy with HTTPS.
    name: Option<String>,
}

struct Host {
    moved: std::sync::Once,
    members: Members,
    demo_source: Option<String>,
    session: Mutex<Backend>,
    updates: watch::Updates,
    /// What the browsers have already.
    sent: Sent,
    /// What answers for a model or a service.
    answerer: Option<String>,
    /// How its answers go.
    desk: Arc<answer::Desk>,
    /// Who takes what the pages notify of, and where to write down what is told.
    notifier: Option<(Notifier, PathBuf)>,
    reporter: Option<Reporter>,
    doors: Doors,
    /// The page has the rooms on it, for whoever makes the app.
    rooms: bool,
    /// A packaged app has one person, so it hides everything about sharing.
    personal: bool,
    /// An update did not fit this person's data.
    held: bool,
    opening: Mutex<Option<Opening>>,
    copy: Option<Copy>,
    /// The last one it wrote. Nobody can ask to be shown another file.
    made: Mutex<Option<PathBuf>>,
    /// One at a time verifies the whole session.
    checking: Arc<tokio::sync::Semaphore>,
    /// What the program that this runs takes at once.
    max_request: usize,
    /// The moment to show, if it isn't the one on the clock.
    now: Option<String>,
    port: u16,
}

impl Host {
    fn allowed(&self, headers: &HeaderMap) -> bool {
        let Some(host) = header(headers, "host") else {
            return false;
        };
        let host = host.to_ascii_lowercase();
        let Doors { any, lan, name } = &self.doors;
        let own = ["127.0.0.1", "localhost"]
            .iter()
            .any(|name| host == format!("{name}:{}", self.port));
        let number = host.parse::<SocketAddrV4>();
        let number = *lan && number.is_ok_and(|address| address.port() == self.port);
        let name = name.as_deref();
        let secure = name.is_some_and(|name| host == name);
        let named = name.is_some_and(|name| *lan && host == format!("{name}:{}", self.port));
        let all = *any && name.is_none();
        if !(own || number || secure || named || all) {
            return false;
        }
        if !headers.contains_key("origin") {
            return true;
        }
        header(headers, "origin").is_some_and(|origin| {
            !secure && origin == format!("http://{host}")
                || all && origin == format!("https://{host}")
                // A proxy can use a name of its own for this computer.
                || name.is_some_and(|name| origin == format!("https://{name}"))
        })
    }

    /// Whoever was taken out can't do anything from here on.
    fn access(&self) -> Arc<Access> {
        let (access, changed) = self.members.look();
        if changed {
            self.updates.renew();
        }
        access
    }

    fn refresh(&self) -> Result<()> {
        let mut session = self
            .session
            .lock()
            .map_err(|_| anyhow::anyhow!("Session unavailable"))?;
        match &mut *session {
            Backend::Local(db) => db.refresh(),
            #[cfg(feature = "cloud")]
            Backend::Postgres(db) => db.refresh(),
        }
        .inspect_err(|error| self.note_move(&error.to_string()))?;
        self.updates.publish(session.cursor());
        Ok(())
    }

    async fn open(&self, request: Request) -> Response {
        let body = to_bytes(request.into_body(), 128).await.unwrap_or_default();
        let opening = self.opening.lock().ok().and_then(|mut opening| {
            let fits = |opening: &Opening| {
                opening.token.as_bytes() == &body[..] && std::time::Instant::now() < opening.until
            };
            opening.take_if(|opening| fits(opening))
        });
        match opening {
            Some(Opening { key, .. }) => {
                response(200, "application/json", json!({"key":key}).to_string())
            }
            None => response(403, "text/plain", "Open this app again."),
        }
    }

    async fn copy(self: Arc<Self>, headers: &HeaderMap) -> Reply {
        let key = header(headers, "authorization").unwrap_or_default();
        if self.access().authenticate(key).is_none() {
            return Reply::error(401, "unauthorized", "Open this app again.");
        }
        // Two at once would choose the same name.
        let turn = self.checking.clone().acquire_owned().await;
        let made = tokio::task::spawn_blocking(move || {
            let _turn = turn;
            let copy = self.copy.as_ref().context("This app makes no copies.")?;
            let file = (copy.make)()?;
            let mut body = json!({"file":(copy.named)(&file)});
            if copy.show.is_some() {
                body["can_show"] = json!(true);
            }
            if let Ok(mut made) = self.made.lock() {
                *made = Some(file);
            }
            anyhow::Ok(body)
        });
        match made.await {
            Ok(Ok(body)) => Reply { status: 200, body },
            Ok(Err(error)) => Reply::error(500, "no_copy", &format!("{error:#}")),
            _ => Reply::error(500, "no_copy", "The copy could not be made."),
        }
    }

    /// Answers as `/api` does, but a file goes to the disk and not to the page.
    async fn save(self: Arc<Self>, request: Request) -> Result<Reply> {
        let reply = self.clone().api(request).await?;
        let word = |key: &str| reply.body[key].as_str().map(str::to_owned);
        let Some((name, text)) = word("file").zip(word("text")) else {
            return Ok(reply);
        };
        tokio::task::spawn_blocking(move || {
            let copy = self.copy.as_ref().context("This app saves no files.")?;
            let file = match (copy.save)(&name, &text) {
                Ok(file) => file,
                Err(error) => return Ok(Reply::error(500, "no_file", &format!("{error:#}"))),
            };
            let word = |name: Option<&std::ffi::OsStr>| {
                name.map(|name| name.to_string_lossy().into_owned())
            };
            let folder = file.parent().and_then(Path::file_name);
            let body = json!({"file":word(file.file_name()),"folder":word(folder),
                "can_show":copy.show.is_some()});
            if let Ok(mut made) = self.made.lock() {
                *made = Some(file);
            }
            Ok(Reply { status: 200, body })
        })
        .await?
    }

    /// Only the file that was made last, so the request names none.
    async fn show(&self, headers: &HeaderMap) -> Reply {
        let key = header(headers, "authorization").unwrap_or_default();
        if self.access().authenticate(key).is_none() {
            return Reply::error(401, "unauthorized", "Open this app again.");
        }
        let made = self.made.lock().ok().and_then(|made| made.clone());
        let show = self.copy.as_ref().and_then(|copy| copy.show);
        let Some((file, show)) = made.filter(|file| file.exists()).zip(show) else {
            return Reply::error(404, "no_copy", "It isn't there anymore.");
        };
        match tokio::task::spawn_blocking(move || show(&file)).await {
            Ok(Ok(())) => Reply {
                status: 200,
                body: json!({"ok":true}),
            },
            _ => Reply::error(500, "no_copy", "Finder couldn't show it."),
        }
    }

    // Whoever runs the host should see why everyone was turned away.
    fn note_move(&self, reason: &str) {
        if reason == MOVED {
            self.moved.call_once(|| eprintln!("{reason}"));
        }
    }

    fn locked(&self) -> Result<MutexGuard<'_, Backend>> {
        let session = self.session.lock();
        session.map_err(|_| anyhow::anyhow!("Session unavailable"))
    }

    fn clock(&self, offset: Option<i64>) -> Result<Clock> {
        match self.now.clone() {
            Some(now) => Ok(Clock { now, seed: 0 }),
            None => Clock::local(offset),
        }
    }

    /// Answer one request, and tell everybody who has to know of it.
    fn dispatch(
        &self,
        session: &mut Backend,
        (access, actor): (&Access, &Actor),
        input: shrapnel::room::Request,
        clock: Clock,
    ) -> Result<Reply> {
        let mut reply = match session {
            Backend::Local(db) => db.at(clock).dispatch(actor, input),
            #[cfg(feature = "cloud")]
            Backend::Postgres(db) => db.at(clock).dispatch(actor, input),
        }?;
        self.note_move(reply.body["error"].as_str().unwrap_or_default());
        // Whoever runs it from a terminal can look at it right away.
        if let Some(number) = reply.body["attempt"].as_u64()
            && reply.body["code"] == "app_fault"
            && !self.personal
            && let Backend::Local(db) = &*session
            && let Some(file) = db.file()
        {
            let error = reply.body["error"].as_str().unwrap_or_default();
            let error: String = error.chars().take(300).collect();
            let file = crate::report::pasted(&file.display().to_string());
            eprintln!(
                "Attempt {number} didn't work because of a mistake in the app: {error}\n  frag report {file} {number}"
            );
        }
        if let Some(reporter) = &self.reporter
            && let Backend::Local(db) = &*session
            && reply.body["code"] == "app_fault"
            && db.kept()
        {
            reply.body["reported"] = json!(true);
            reporter.wake();
        }
        self.updates.publish(session.cursor());
        Ok(access.present(actor, reply))
    }

    /// All that somebody sent, or why not.
    async fn body(&self, req: Request) -> std::result::Result<Bytes, Reply> {
        let most = self.max_request;
        // A file takes longer over a slow connection.
        let seconds = if most > 64 * 1024 { 60 } else { 15 };
        let body = to_bytes(req.into_body(), most);
        match tokio::time::timeout(Duration::from_secs(seconds), body).await {
            Ok(Ok(bytes)) => Ok(bytes),
            Ok(Err(_)) => Err(shrapnel::room::too_long(most)),
            Err(_) => Err(Reply::error(
                408,
                "timeout",
                "Timed out reading the session request.",
            )),
        }
    }

    async fn api(self: Arc<Self>, req: Request) -> Result<Reply> {
        let access = self.access();
        let Some(actor) =
            access.authenticate(header(req.headers(), "authorization").unwrap_or_default())
        else {
            return Ok(unknown());
        };
        if !header(req.headers(), "content-type").is_some_and(|v| {
            v.split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .eq_ignore_ascii_case("application/json")
        }) {
            return Ok(Reply::error(415, "content_type", "Send JSON."));
        }
        // A deadline is the same for everybody, and nobody can move it. Alone, a
        // person has the time of their own computer.
        let offset = header(req.headers(), "x-shrapnel-offset")
            .filter(|_| self.personal || access.demo())
            .and_then(|text| text.parse().ok());
        let body = match self.body(req).await {
            Ok(body) => body,
            Err(reply) => return Ok(reply),
        };
        let clock = self.clock(offset)?;
        let mut input = match access.request(&actor, &body, self.max_request) {
            Ok(input) => input,
            Err(reply) => return Ok(reply),
        };
        // To replay a long session takes a while. Whoever waits for another
        // check waits here, where nobody else needs the thread.
        let checks = matches!(input, shrapnel::room::Request::Verify {});
        let one = match checks && actor.role == Role::Reviewer {
            true => Some(self.checking.clone().acquire_owned().await?),
            false => None,
        };
        // Only the page of now says how the answers of a model go.
        let room = match &input {
            shrapnel::room::Request::View {
                room,
                at: None,
                brief: false,
                ..
            } if self.answerer.is_some() && actor.role == Role::Reviewer => Some(room.clone()),
            _ => None,
        };
        let have = match &mut input {
            shrapnel::room::Request::View { have, .. } => have.take(),
            _ => None,
        };
        let host = self;
        // SQLite and the synchronous Postgres client may block. Neither
        // client network I/O nor a socket send holds the transaction lock.
        tokio::task::spawn_blocking(move || {
            let mut session = host.locked()?;
            if one.is_some()
                && let Backend::Local(db) = &*session
                && let Some(check) = db.check()
            {
                // Nobody waits for it but the person who asked.
                drop(session);
                return check.run();
            }
            let mut reply = host.dispatch(&mut session, (&access, &actor), input, clock)?;
            if let Some(room) = room
                && reply.body.get("elements").is_some()
            {
                let asking = host.desk.waits(&session.asked(), &room, &actor.id);
                if !asking.is_empty() {
                    reply.body["asking"] = json!(asking);
                }
            }
            // Nobody else has to wait while this compares two pages.
            drop(session);
            Ok(match have {
                Some(have) => host.sent.since(&actor, &have, reply),
                None => reply,
            })
        })
        .await?
    }

    /// Somebody wants another try at what a model or a service didn't answer.
    async fn ask_again(self: Arc<Self>, req: Request) -> Result<Reply> {
        let access = self.access();
        let key = header(req.headers(), "authorization").unwrap_or_default();
        let Some(actor) = access.authenticate(key) else {
            return Ok(unknown());
        };
        if actor.role != Role::Reviewer {
            return Ok(Reply::error(
                403,
                "reviewer_required",
                "A person asks again.",
            ));
        }
        let body = to_bytes(req.into_body(), 1024).await.unwrap_or_default();
        let body: Value = serde_json::from_slice(&body).unwrap_or_default();
        let room = body["room"].as_str().unwrap_or("main").to_owned();
        tokio::task::spawn_blocking(move || {
            let open = self.locked()?.asked();
            self.desk.again(&open, &room, &actor.id);
            Ok(Reply {
                status: 200,
                body: json!({"ok":true}),
            })
        })
        .await?
    }

    async fn respond(State(host): State<Arc<Self>>, request: Request) -> Response {
        if !host.allowed(request.headers()) {
            return response(
                403,
                "text/plain",
                "Invalid origin. This app has another address. Whoever runs it can add this one with --host NAME, or with --lan for the network it is on.",
            );
        }
        let takes = host.packs(request.headers());
        wire::pack(host.answered(request).await, takes).await
    }

    async fn answered(self: Arc<Self>, request: Request) -> Response {
        let host = self;
        match (request.method(), request.uri().path()) {
            // A packaged app has another address each time, so it would keep
            // one more copy with every start.
            (&Method::GET, "/") if host.personal => response(200, "text/html", HTML),
            (&Method::GET, "/") => response(200, "text/html", wire::PAGE.as_str()),
            (&Method::GET, "/app.js") => {
                let script = response(200, "text/javascript", SCRIPT.as_str());
                wire::keep(script, request.uri().query(), &wire::SCRIPT_ID)
            }
            (&Method::GET, "/style.css") => {
                let style = response(200, "text/css", STYLE.as_str());
                wire::keep(style, request.uri().query(), &wire::STYLE_ID)
            }
            (&Method::GET, "/config") => response(
                200,
                "application/json",
                if host.personal {
                    json!({"demo":false,"personal":true,"held":host.held,
                        "notifies":host.notifier.is_some()})
                } else {
                    let mut config = json!({"demo":host.access().demo()});
                    if host.rooms {
                        config["rooms"] = json!(true);
                    }
                    config
                }
                .to_string(),
            ),
            (&Method::GET, "/source") if host.demo_source.is_some() => response(
                200,
                "text/plain",
                host.demo_source.clone().unwrap_or_default(),
            ),
            (&Method::GET, "/health") => response(200, "application/json", r#"{"ok":true}"#),
            (&Method::POST, "/api") => {
                json_response(host.api(request).await.unwrap_or_else(|_| gone()))
            }
            (&Method::POST, "/again") if host.answerer.is_some() => {
                json_response(host.ask_again(request).await.unwrap_or_else(|_| gone()))
            }
            (&Method::POST, "/open") if host.personal => host.open(request).await,
            (&Method::POST, "/save") if host.copy.is_some() => {
                json_response(host.save(request).await.unwrap_or_else(|_| {
                    Reply::error(500, "no_file", "The file could not be saved.")
                }))
            }
            (&Method::POST, "/copy") if host.copy.is_some() => {
                json_response(host.copy(request.headers()).await)
            }
            (&Method::POST, "/show") if host.copy.is_some() => {
                json_response(host.show(request.headers()).await)
            }
            (_, "/watch") if request.uri().query().is_some() => {
                response(400, "text/plain", "Unexpected query")
            }
            (&Method::POST, "/watch") => {
                let key = header(request.headers(), "authorization").unwrap_or_default();
                match host.access().authenticate(key) {
                    None => json_response(unknown()),
                    // It has no page that could change.
                    Some(actor) if actor.role == Role::Device => {
                        json_response(Reply::problem(shrapnel::room::only_calls()))
                    }
                    Some(_) => host.updates.issue(),
                }
            }
            (&Method::GET, "/watch") => host.upgrade(request.into_parts().0).await,
            (&Method::GET | &Method::POST, path) if path.starts_with("/call/") => {
                let name = path["/call/".len()..].to_owned();
                host.answer(&name, request).await
            }
            _ => response(404, "text/plain", "Not found"),
        }
    }
}

/// Where a program keeps its rows while somebody makes it. Each customer's
/// version gets its own.
pub fn usual(definition: &Image, suffix: &str) -> Result<PathBuf> {
    let mut workspace = shrapnel::language::compile(&definition.source)?.workspace;
    if let Some(tenant) = &definition.tenant {
        workspace.push('-');
        workspace.push_str(&tenant.name);
    }
    Ok(PathBuf::from(format!(
        ".shrapnel/{workspace}.{suffix}.sqlite"
    )))
}

/// The rows of `tasks.demo.json`, to look at `tasks.shr` with.
pub fn examples(file: &Path) -> Option<PathBuf> {
    let rows = file.with_extension("demo.json");
    let program = file.extension().is_some_and(|ext| ext == "shr");
    (program && rows.is_file()).then_some(rows)
}

/// What a new session begins with, for whoever is about to give it to people.
fn begins(session: &Database) -> Option<String> {
    let tables = Database::rows(session.file()?, "main", None).ok()?;
    let count = |(name, rows): (&String, &Value)| match rows.as_array()?.len() {
        0 => None,
        count => Some(format!("{count} in {name}")),
    };
    let tables = tables["tables"].as_object()?.iter();
    let tables: Vec<_> = tables.filter_map(count).collect();
    (!tables.is_empty()).then(|| tables.join(", "))
}

fn open_local(
    file: PathBuf,
    db: Option<PathBuf>,
    allow: Option<Vec<String>>,
    options: &Options,
) -> Result<(Backend, String, Option<String>)> {
    let demo = options.demo;
    let mut definition = image(&file, allow)?;
    // What to look at while somebody makes the app isn't for the people in it.
    let example = demo.then(|| examples(&file)).flatten();
    let rows = options.seed.as_deref().or(example.as_deref());
    if let Some(rows) = rows {
        ensure!(
            file.extension().is_none_or(|s| s != "sqlite"),
            "This session already has its rows. Omit --seed."
        );
        let seed = fs::read_to_string(rows).with_context(|| rows.display().to_string())?;
        let usual = std::mem::replace(&mut definition.seed, seed);
        definition.drill_seed.get_or_insert(usual);
    }
    let path = if file.extension().is_some_and(|s| s == "sqlite") {
        ensure!(db.is_none(), "Omit --db when reopening a session.");
        ensure!(
            !options.upgrade,
            "Name the new program in --app, and the session after --db."
        );
        file.clone()
    } else if let Some(path) = db {
        path
    } else {
        usual(&definition, if demo { "demo" } else { "session" })?
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if options.upgrade && path.exists() {
        change::catch_up(&path, definition.clone(), &file)?;
    }
    let saved = Database::read_image(&path).ok();
    if let Some(saved) = saved
        && (&saved.source, &saved.grants, &saved.tenant)
            == (&definition.source, &definition.grants, &definition.tenant)
    {
        // The first rows are only for whoever begins, so another version of
        // them stops nobody.
        if saved.seed != definition.seed {
            eprintln!(
                "{} began with other first rows and keeps its own. To begin again with those of now, name a new file with --db. To change a row, use the page or an action.",
                path.display()
            );
        }
        definition = saved;
    } else {
        // Only what was saved can be from before there were limits.
        definition.checked()?;
    }
    let demo_source = demo.then(|| definition.source.clone());
    let session = Backend::Local(Box::new(Database::open(&path, definition)?));
    Ok((session, path.display().to_string(), demo_source))
}

pub fn local_demo(file: &Path, grants: Names, port: u16) -> Result<Value> {
    let options = Options {
        answer: None,
        notify: None,
        demo: true,
        members: None,
        lan: None,
        host: None,
        rooms: false,
        container: false,
        cloud: false,
        postgres: false,
        port: Some(port),
        upgrade: false,
        seed: None,
        sentry: None,
    };
    serve(
        file.to_owned(),
        None,
        Some(grants.into_iter().collect()),
        options,
    )
}

const KEYS: &str = "`frag keys --out members.json Ana Ben` makes a key for each person, and `frag serve --members members.json` lets them in.";
/// Tests, and hosts with several networks, can choose where it listens.
const LISTEN: &str = "SHRAPNEL_LISTEN";

/// This computer's own address, as others on its network see it. Nothing is
/// sent to find that out.
fn on_network() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // An address that no computer has.
    socket.connect("192.0.2.1:9").ok()?;
    match socket.local_addr().ok()? {
        SocketAddr::V4(own) if !own.ip().is_loopback() && !own.ip().is_unspecified() => {
            Some(*own.ip())
        }
        _ => None,
    }
}

/// A name without the rest of the address, as browsers send it.
fn host_name(text: &str) -> Result<String> {
    let name = text.strip_prefix("https://").unwrap_or(text);
    let name = name.trim_end_matches('/').to_ascii_lowercase();
    let known = name
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || b".-:".contains(&c));
    ensure!(
        known && !name.is_empty() && !name.starts_with("http:"),
        "Write --host as the name that others type, such as desk.example.org. It needs HTTPS in front of it."
    );
    Ok(name)
}

/// A place that this computer doesn't know would silently be UTC, and every
/// deadline off by hours.
pub fn known_zone(zone: &str) -> Result<()> {
    let own = std::env::var("TZDIR").ok();
    let folders = [
        "/usr/share/zoneinfo",
        "/usr/lib/zoneinfo",
        "/usr/share/lib/zoneinfo",
        "/etc/zoneinfo",
    ];
    let mut folders = own.iter().map(String::as_str).chain(folders);
    // `CET-1CEST` says it all by itself. A word alone, such as Amsterdam, doesn't.
    let rule = !zone.contains('/') && zone.contains(|c: char| c.is_ascii_digit());
    ensure!(
        rule || ["", "UTC"].contains(&zone)
            || zone.starts_with([':', '/'])
            || folders.any(|folder| Path::new(folder).join(zone).is_file()),
        "This computer doesn't know the time in {zone}, so it would use UTC. Write a place as in Europe/Amsterdam. If that is what you wrote, install the list of time zones, tzdata."
    );
    Ok(())
}

pub fn serve(
    file: PathBuf,
    db: Option<PathBuf>,
    allow: Option<Vec<String>>,
    options: Options,
) -> Result<Value> {
    let given = std::env::var("SHRAPNEL_MEMBERS").ok();
    let members = if options.demo {
        ensure!(
            options.lan.is_none() && options.host.is_none(),
            "With --demo anybody can be anybody, so it stays on this computer. {KEYS}"
        );
        ensure!(
            options.members.is_none() && given.is_none(),
            "With --demo anybody can be anybody, so it takes no members. Leave out --demo, or --members and SHRAPNEL_MEMBERS."
        );
        Members::fixed(Access::local_demo())
    } else if let Some(file) = options.members.clone() {
        ensure!(
            given.is_none(),
            "SHRAPNEL_MEMBERS is set as well. Use that or --members."
        );
        Members::from(file)?
    } else {
        let config = given.with_context(|| {
            format!("Nobody can use this yet. {KEYS} To try it alone, use `frag serve --demo`.")
        })?;
        Members::fixed(Access::keyed(&config)?)
    };
    if let Ok(zone) = std::env::var("TZ")
        && !options.demo
    {
        known_zone(&zone)?;
    }
    let name = options.host.as_deref().map(host_name).transpose()?;
    let lan = match options.lan {
        Some(address) => Some(address.or_else(on_network).context(
            "This computer isn't on a network now. If it is, write its address, such as --lan=192.168.1.20.",
        )?),
        None => None,
    };
    let program = program(&file);
    let (backend, location, demo_source) = if options.cloud || options.postgres {
        ensure!(
            db.is_none(),
            "Postgres stores the session at DATABASE_URL. Omit --db."
        );
        #[cfg(not(feature = "cloud"))]
        anyhow::bail!("Build with cargo build --release --locked --features cloud for Postgres.");
        #[cfg(feature = "cloud")]
        {
            let (definition, initial) = if file.extension().is_some_and(|s| s == "sqlite") {
                ensure!(allow.is_none(), "The saved session pins its grants.");
                Database::export(&file)?
            } else {
                (image(&file, allow)?, vec![])
            };
            let remote = shrapnel::room::postgres::Postgres::open(definition, initial)?;
            (Backend::Postgres(Box::new(remote)), "Postgres".into(), None)
        }
    } else {
        open_local(file, db, allow, &options)?
    };
    let first = match &backend {
        Backend::Local(db) if !options.demo && db.cursor() == 0 => begins(db),
        _ => None,
    };
    let reporter = options
        .sentry
        .map(|dsn| Reporter::start(PathBuf::from(&location), dsn, program, None, None));
    let port = match options.port {
        Some(port) => port,
        None if options.cloud => std::env::var("PORT")
            .unwrap_or_else(|_| "3000".to_owned())
            .parse::<u16>()
            .context("Set PORT to a port number.")?,
        None => 7316,
    };
    let bind = if options.cloud {
        "::"
    } else if options.container || lan.is_some() {
        "0.0.0.0"
    } else {
        "127.0.0.1"
    };
    // Without keys, or without being asked, nobody else gets in.
    let bind = match std::env::var(LISTEN) {
        Ok(own) if bind != "127.0.0.1" => {
            ensure!(
                own.parse::<IpAddr>().is_ok(),
                "Write {LISTEN} as one of this computer's own addresses, such as 192.168.1.20."
            );
            own
        }
        _ => bind.into(),
    };
    let here = match &*bind {
        "0.0.0.0" | "::" => "127.0.0.1",
        own => own,
    };
    let time = (!options.demo && backend.uses_clock())
        .then(|| Clock::local(None))
        .transpose()?;
    let others = match (lan, &name) {
        (Some(address), name) => {
            let address = name.clone().unwrap_or(address.to_string());
            Some((format!("http://{address}"), "on this network "))
        }
        (None, Some(name)) => Some((format!("https://{name}"), "")),
        _ => None,
    };
    let list = options.members;
    let list = list.map(|file| crate::keys::typed(&file.display().to_string()));
    let host = Host {
        moved: std::sync::Once::new(),
        members,
        demo_source,
        updates: watch::Updates::new(backend.cursor()),
        sent: Sent::default(),
        max_request: backend.max_request(),
        session: Mutex::new(backend),
        answerer: options.answer,
        desk: Arc::default(),
        notifier: options
            .notify
            .map(|command| (Notifier::Command(command), told(Path::new(&location)))),
        reporter,
        doors: Doors {
            any: options.container || options.cloud,
            lan: options.lan.is_some(),
            name,
        },
        rooms: options.rooms,
        personal: false,
        held: false,
        opening: Mutex::new(None),
        copy: None,
        made: Mutex::new(None),
        checking: Arc::new(tokio::sync::Semaphore::new(1)),
        now: None,
        port,
    };
    listen(host, &bind, |port| {
        eprintln!("Shared session saved at {location}");
        if let Some(rows) = first {
            eprintln!(
                "It begins with the first rows of the app: {rows}. If those are only an example, stop it and begin a new file with --db NEW.sqlite and your own rows after --seed."
            );
        }
        if let Some(clock) = time {
            let now = clock.now[..16].replace('T', " ");
            eprintln!(
                "Everybody goes by this computer's clock, which says {now}. Put TZ=Europe/Amsterdam in front for another place."
            );
        }
        if let Some((mut address, place)) = others {
            if lan.is_some() {
                address = format!("{address}:{port}");
            }
            eprintln!("Others {place}open {address}");
            if let Some(list) = list {
                eprintln!(
                    "`frag keys --out {list} --links {address}` writes a link for each of them, which signs them in."
                );
            }
        }
        if lan.is_some() {
            eprintln!(
                "Whoever is on the same network could listen in, so use this only on one that you trust. Elsewhere it needs HTTPS, with --host."
            );
        }
        eprintln!("Shrapnel is ready at http://{here}:{port}");
    })?;
    Ok(Value::Null)
}

/// The page of a packaged app. It has one person, and nothing to share.
fn own(session: Database, access: Access) -> Host {
    Host {
        moved: std::sync::Once::new(),
        members: Members::fixed(access),
        demo_source: None,
        updates: watch::Updates::new(session.cursor()),
        sent: Sent::default(),
        max_request: session.max_request(),
        session: Mutex::new(Backend::Local(Box::new(session))),
        answerer: None,
        desk: Arc::default(),
        notifier: None,
        reporter: None,
        doors: Doors::default(),
        rooms: false,
        personal: true,
        held: false,
        opening: Mutex::new(None),
        copy: None,
        made: Mutex::new(None),
        checking: Arc::new(tokio::sync::Semaphore::new(1)),
        now: None,
        port: 0,
    }
}

/// What people know already is next to their session.
pub fn told(session: &Path) -> PathBuf {
    session.with_extension("told.json")
}

/// One person's own app, on a port that only this computer can reach.
pub fn personal(
    (session, access): (Database, Access),
    reporter: Option<Reporter>,
    opening: Opening,
    held: bool,
    copy: Copy,
    notifier: Option<(Notifier, PathBuf)>,
    ready: std::sync::mpsc::Sender<u16>,
) -> Result<()> {
    let host = Host {
        notifier,
        reporter,
        held,
        opening: Mutex::new(Some(opening)),
        copy: Some(copy),
        ..own(session, access)
    };
    listen(host, "127.0.0.1", move |port| {
        let _ = ready.send(port);
    })
}

/// The same page at one moment, for a picture of it.
pub fn still(
    session: Database,
    access: Access,
    now: String,
    ready: std::sync::mpsc::Sender<u16>,
) -> Result<()> {
    let host = Host {
        now: Some(now),
        ..own(session, access)
    };
    listen(host, "127.0.0.1", move |port| {
        let _ = ready.send(port);
    })
}

fn listen(mut host: Host, bind: &str, ready: impl FnOnce(u16)) -> Result<()> {
    // Say now that the time can't be read, not to each person who asks.
    Clock::local(None)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(4)
        .build()?;
    runtime.block_on(async move {
        let listener = tokio::net::TcpListener::bind((bind, host.port)).await;
        let listener = listener.map_err(|error| match error.kind() {
            ErrorKind::AddrInUse => anyhow::anyhow!(
                "Port {} is in use already, maybe by this app. Stop that one, or choose another with --port.",
                host.port
            ),
            ErrorKind::AddrNotAvailable => anyhow::anyhow!("{bind} isn't an address of this computer."),
            _ => error.into(),
        })?;
        host.port = listener.local_addr()?.port();
        let port = host.port;
        let host = Arc::new(host);
        let router = Router::new()
            .fallback(Host::respond)
            .with_state(host.clone());
        tokio::spawn(watch::follow(host.clone()));
        if let Some(command) = host.answerer.clone() {
            tokio::spawn(answer::follow(host.clone(), command));
        }
        if let Some((to, file)) = host.notifier.clone() {
            tokio::spawn(notify::follow(host, to, file));
        }
        ready(port);
        axum::serve(listener, router).await?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn personal_host(dir: &Path) -> Host {
        let definition = image(Path::new("examples/tab/tab.shr"), None).unwrap();
        let session = Database::open(&dir.join("app.sqlite"), definition).unwrap();
        Host {
            port: 1,
            ..own(session, Access::local_demo())
        }
    }

    async fn ask(host: &Arc<Host>, path: &str, key: &str) -> (u16, Value) {
        let request = Request::post(path).header("host", "127.0.0.1:1");
        let request = request.header("authorization", key).body(Body::empty());
        let reply = Host::respond(State(host.clone()), request.unwrap()).await;
        let status = reply.status().as_u16();
        let body = to_bytes(reply.into_body(), 999).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or_default())
    }

    #[tokio::test]
    async fn only_the_copy_it_just_made_is_shown() {
        static SHOWN: Mutex<Vec<PathBuf>> = Mutex::new(vec![]);
        let dir = tempfile::tempdir().unwrap();
        let mut host = personal_host(dir.path());
        let out = dir.path().join("Tab copy.app");
        let made = out.clone();
        host.copy = Some(Copy {
            make: Box::new(move || {
                fs::write(&made, "app")?;
                Ok(made.clone())
            }),
            save: |_, _| anyhow::bail!("Not here."),
            show: Some(|file| {
                SHOWN.lock().unwrap().push(file.into());
                Ok(())
            }),
            named: |file| file.file_name().unwrap().to_string_lossy().into(),
        });
        let host = Arc::new(host);
        let key = "Demo lead";
        // There is none yet, and nobody else can ask.
        assert_eq!(ask(&host, "/show", key).await.0, 404);
        assert_eq!(ask(&host, "/copy", "Bearer wrong").await.0, 401);
        assert_eq!(
            ask(&host, "/copy", key).await,
            (200, json!({"file":"Tab copy.app","can_show":true}))
        );
        assert_eq!(ask(&host, "/show", "Bearer wrong").await.0, 401);
        assert_eq!(ask(&host, "/show", key).await, (200, json!({"ok":true})));
        fs::remove_file(&out).unwrap();
        assert_eq!(ask(&host, "/show", key).await.0, 404);
        assert_eq!(*SHOWN.lock().unwrap(), [out]);
    }

    #[tokio::test]
    async fn a_shared_session_hands_out_no_copy() {
        let dir = tempfile::tempdir().unwrap();
        let host = Arc::new(personal_host(dir.path()));
        for path in ["/copy", "/save", "/show"] {
            assert_eq!(ask(&host, path, "Demo lead").await.0, 404);
        }
    }

    #[tokio::test]
    async fn the_address_of_a_packaged_app_opens_it_once() {
        let dir = tempfile::tempdir().unwrap();
        let opening = |seconds| Opening {
            token: "t".repeat(64),
            key: "k".repeat(64),
            until: std::time::Instant::now() + Duration::from_secs(seconds),
        };
        let mut host = personal_host(dir.path());
        host.opening = Mutex::new(Some(opening(60)));
        let host = Arc::new(host);
        let ask = async |token: String| {
            let request = Request::post("/open").header("host", "127.0.0.1:1");
            let request = request.body(Body::from(token)).unwrap();
            let reply = Host::respond(State(host.clone()), request).await;
            (
                reply.status().as_u16(),
                to_bytes(reply.into_body(), 999).await.unwrap(),
            )
        };
        assert_eq!(ask("x".repeat(64)).await.0, 403);
        assert_eq!(ask(String::new()).await.0, 403);
        let (status, body) = ask("t".repeat(64)).await;
        assert_eq!(status, 200);
        assert_eq!(body, json!({"key":"k".repeat(64)}).to_string());
        assert_eq!(ask("t".repeat(64)).await.0, 403);
        *host.opening.lock().unwrap() = Some(opening(0));
        assert_eq!(ask("t".repeat(64)).await.0, 403);
    }
}
