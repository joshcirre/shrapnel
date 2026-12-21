//! The local/OCI HTTP adapter for the shared runtime. The static player
//! stays independent and has no writable API.
use crate::{
    pack, reading,
    sentry::{Dsn, Reporter},
};
use anyhow::{Context, Result, ensure};
use axum::{
    Router,
    body::{Body, to_bytes},
    extract::{Request, State},
    http::{HeaderMap, Method},
    response::Response,
};
use clap::Args;
use serde_json::{Value, json};
use shrapnel::{
    language::{Bundle, Names},
    room::{
        Access, Image, Reply, Role,
        storage::{Database, MOVED},
    },
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex},
    time::Duration,
};
mod watch;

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
    /// Local development can switch among simulated participants.
    #[arg(long, conflicts_with = "container")]
    demo: bool,
    /// Listen on all container interfaces. Requires SHRAPNEL_MEMBERS.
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
    /// Start a new session with these rows instead of the app's
    #[arg(long, value_name = "ROWS.json", conflicts_with_all = ["cloud","postgres"])]
    seed: Option<PathBuf>,
    /// Send mistakes in the app to this Sentry project, without people's text
    #[arg(long, value_name = "DSN", conflicts_with_all = ["cloud","postgres"])]
    sentry: Option<Dsn>,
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

struct Host {
    moved: std::sync::Once,
    access: Access,
    demo_source: Option<String>,
    session: Mutex<Backend>,
    updates: watch::Updates,
    reporter: Option<Reporter>,
    container: bool,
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
    port: u16,
}

impl Host {
    fn allowed(&self, headers: &HeaderMap) -> bool {
        let Some(host) = header(headers, "host") else {
            return false;
        };
        if !self.container
            && host != format!("127.0.0.1:{}", self.port)
            && host != format!("localhost:{}", self.port)
        {
            return false;
        }
        if !headers.contains_key("origin") {
            return true;
        }
        header(headers, "origin").is_some_and(|origin| {
            origin == format!("http://{host}")
                || (self.container && origin == format!("https://{host}"))
        })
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
        if self.access.authenticate(key).is_none() {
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
        if self.access.authenticate(key).is_none() {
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

    async fn api(self: Arc<Self>, req: Request) -> Result<Reply> {
        let Some(actor) = self
            .access
            .authenticate(header(req.headers(), "authorization").unwrap_or_default())
        else {
            return Ok(Reply::error(
                401,
                "unauthorized",
                "A valid session credential is required.",
            ));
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
        let offset = header(req.headers(), "x-shrapnel-offset").and_then(|text| text.parse().ok());
        let most = self.max_request;
        // A file takes longer over a slow connection.
        let seconds = if most > 64 * 1024 { 60 } else { 15 };
        let body = match tokio::time::timeout(
            Duration::from_secs(seconds),
            to_bytes(req.into_body(), most),
        )
        .await
        {
            Ok(Ok(bytes)) => bytes,
            Ok(Err(_)) => return Ok(shrapnel::room::too_long(most)),
            Err(_) => {
                return Ok(Reply::error(
                    408,
                    "timeout",
                    "Timed out reading the session request.",
                ));
            }
        };
        let clock = shrapnel::runtime::Clock::local(offset)?;
        let input = match self.access.request(&actor, &body, most) {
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
        let host = self;
        // SQLite and the synchronous Postgres client may block. Neither
        // client network I/O nor a socket send holds the transaction lock.
        tokio::task::spawn_blocking(move || {
            let mut session = host
                .session
                .lock()
                .map_err(|_| anyhow::anyhow!("Session unavailable"))?;
            if one.is_some()
                && let Backend::Local(db) = &*session
                && let Some(check) = db.check()
            {
                // Nobody waits for it but the person who asked.
                drop(session);
                return check.run();
            }
            let mut reply = match &mut *session {
                Backend::Local(db) => db.at(clock).dispatch(&actor, input),
                #[cfg(feature = "cloud")]
                Backend::Postgres(db) => db.at(clock).dispatch(&actor, input),
            }?;
            host.note_move(reply.body["error"].as_str().unwrap_or_default());
            if let Some(reporter) = &host.reporter
                && let Backend::Local(db) = &*session
                && reply.body["code"] == "app_fault"
                && db.kept()
            {
                reply.body["reported"] = json!(true);
                reporter.wake();
            }
            host.updates.publish(session.cursor());
            Ok(host.access.present(&actor, reply))
        })
        .await?
    }

    async fn respond(State(host): State<Arc<Self>>, request: Request) -> Response {
        if !host.allowed(request.headers()) {
            return response(403, "text/plain", "Invalid origin");
        }
        match (request.method(), request.uri().path()) {
            (&Method::GET, "/") => response(200, "text/html", HTML),
            (&Method::GET, "/app.js") => response(200, "text/javascript", SCRIPT.as_str()),
            (&Method::GET, "/style.css") => response(200, "text/css", STYLE.as_str()),
            (&Method::GET, "/config") => response(
                200,
                "application/json",
                if host.personal {
                    json!({"demo":false,"personal":true,"held":host.held})
                } else {
                    json!({"demo":host.access.demo()})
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
                json_response(host.api(request).await.unwrap_or_else(|_| {
                    Reply::error(
                        503,
                        "unavailable",
                        "Session storage is unavailable. Retry with the same request ID.",
                    )
                }))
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
                if host
                    .access
                    .authenticate(header(request.headers(), "authorization").unwrap_or_default())
                    .is_none()
                {
                    return json_response(Reply::error(
                        401,
                        "unauthorized",
                        "A valid session credential is required.",
                    ));
                }
                host.updates.issue()
            }
            (&Method::GET, "/watch") => host.upgrade(request.into_parts().0).await,
            _ => response(404, "text/plain", "Not found"),
        }
    }
}

fn open_local(
    file: PathBuf,
    db: Option<PathBuf>,
    allow: Option<Vec<String>>,
    demo: bool,
    rows: Option<&Path>,
) -> Result<(Backend, String, Option<String>)> {
    let mut definition = image(&file, allow)?;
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
        file
    } else if let Some(path) = db {
        path
    } else {
        // Each customer's version gets its own session.
        let mut workspace = shrapnel::language::compile(&definition.source)?.workspace;
        if let Some(tenant) = &definition.tenant {
            workspace.push('-');
            workspace.push_str(&tenant.name);
        }
        let suffix = if demo { "demo" } else { "session" };
        PathBuf::from(format!(".shrapnel/{workspace}.{suffix}.sqlite"))
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    // Only what was saved can be from before there were limits.
    if !Database::read_image(&path).is_ok_and(|saved| saved == definition) {
        definition.checked()?;
    }
    let demo_source = demo.then(|| definition.source.clone());
    let session = Backend::Local(Box::new(Database::open(&path, definition)?));
    Ok((session, path.display().to_string(), demo_source))
}

pub fn local_demo(file: &Path, grants: Names, port: u16) -> Result<Value> {
    let options = Options {
        demo: true,
        container: false,
        cloud: false,
        postgres: false,
        port: Some(port),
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

pub fn serve(
    file: PathBuf,
    db: Option<PathBuf>,
    allow: Option<Vec<String>>,
    options: Options,
) -> Result<Value> {
    let access = if options.demo {
        ensure!(
            !options.container && std::env::var_os("SHRAPNEL_MEMBERS").is_none(),
            "Demo participants are limited to local practice. Omit --demo when using credentials."
        );
        Access::local_demo()
    } else {
        let config = std::env::var("SHRAPNEL_MEMBERS")
            .ok()
            .context("Set SHRAPNEL_MEMBERS or use --demo on loopback.")?;
        Access::keyed(&config)?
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
        open_local(file, db, allow, options.demo, options.seed.as_deref())?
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
    } else if options.container {
        "0.0.0.0"
    } else {
        "127.0.0.1"
    };
    let host = Host {
        moved: std::sync::Once::new(),
        access,
        demo_source,
        updates: watch::Updates::new(backend.cursor()),
        max_request: backend.max_request(),
        session: Mutex::new(backend),
        reporter,
        container: options.container || options.cloud,
        personal: false,
        held: false,
        opening: Mutex::new(None),
        copy: None,
        made: Mutex::new(None),
        checking: Arc::new(tokio::sync::Semaphore::new(1)),
        port,
    };
    listen(host, bind, |port| {
        eprintln!("Shared session saved at {location}");
        eprintln!("Shrapnel is ready at http://127.0.0.1:{port}");
    })?;
    Ok(Value::Null)
}

/// One person's own app, on a port that only this computer can reach.
pub fn personal(
    session: Database,
    access: Access,
    reporter: Option<Reporter>,
    opening: Opening,
    held: bool,
    copy: Copy,
    ready: std::sync::mpsc::Sender<u16>,
) -> Result<()> {
    let host = Host {
        moved: std::sync::Once::new(),
        access,
        demo_source: None,
        updates: watch::Updates::new(session.cursor()),
        max_request: session.max_request(),
        session: Mutex::new(Backend::Local(Box::new(session))),
        reporter,
        container: false,
        personal: true,
        held,
        opening: Mutex::new(Some(opening)),
        copy: Some(copy),
        made: Mutex::new(None),
        checking: Arc::new(tokio::sync::Semaphore::new(1)),
        port: 0,
    };
    listen(host, "127.0.0.1", move |port| {
        let _ = ready.send(port);
    })
}

fn listen(mut host: Host, bind: &str, ready: impl FnOnce(u16)) -> Result<()> {
    // Say now that the time can't be read, not to each person who asks.
    shrapnel::runtime::Clock::local(None)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(4)
        .build()?;
    runtime.block_on(async move {
        let listener = tokio::net::TcpListener::bind((bind, host.port)).await?;
        host.port = listener.local_addr()?.port();
        let port = host.port;
        let host = Arc::new(host);
        let router = Router::new()
            .fallback(Host::respond)
            .with_state(host.clone());
        tokio::spawn(watch::follow(host));
        ready(port);
        axum::serve(listener, router).await
    })?;
    Ok(())
}

pub fn keys(out: &Path, with_export: bool) -> Result<Value> {
    use std::io::Write;
    let mut config = Vec::new();
    for (id, role) in [
        ("Lead", "reviewer"),
        ("Junior", "agent"),
        ("Viewer", "observer"),
    ] {
        let mut key = [0u8; 32];
        getrandom::fill(&mut key).map_err(|_| anyhow::anyhow!("OS randomness unavailable."))?;
        let key: String = key.iter().map(|byte| format!("{byte:02x}")).collect();
        let mut member = json!({"id":id,"role":role,"key":key});
        if with_export && id == "Lead" {
            member["can_export"] = json!(true);
        }
        config.push(member);
    }
    let serialized = serde_json::to_string(&config)?;
    Access::keyed(&serialized)?;
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(out)
        .context("Choose a new file for the private membership list.")?;
    writeln!(file, "{serialized}")?;
    file.sync_all()?;
    Ok(json!({"file":out,"participants":["Lead","Junior","Viewer"],
        "warning":"Keep this file private. Supply its contents as SHRAPNEL_MEMBERS."}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn personal_host(dir: &Path) -> Host {
        let definition = image(Path::new("examples/tab/tab.shr"), None).unwrap();
        let session = Database::open(&dir.join("app.sqlite"), definition).unwrap();
        Host {
            moved: std::sync::Once::new(),
            access: Access::local_demo(),
            demo_source: None,
            updates: watch::Updates::new(0),
            max_request: session.max_request(),
            session: Mutex::new(Backend::Local(Box::new(session))),
            reporter: None,
            container: false,
            personal: true,
            held: false,
            opening: Mutex::new(None),
            copy: None,
            made: Mutex::new(None),
            checking: Arc::new(tokio::sync::Semaphore::new(1)),
            port: 1,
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
