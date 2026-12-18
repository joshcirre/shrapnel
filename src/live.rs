//! The local/OCI HTTP adapter for the shared runtime. The static player
//! stays independent and has no writable API.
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
    language::{Names, compile_file},
    room::{Access, Image, MAX_REQUEST, Reply, storage::Database},
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
mod watch;

pub const HTML: &str = include_str!("live/index.html");
pub const POLICY: &str = "default-src 'none'; connect-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src data:; frame-ancestors 'none'; form-action 'none'; base-uri 'none'";
macro_rules! client {
    ($host:expr) => {
        concat!(
            "'use strict';\n(() => {\n",
            $host,
            "\n",
            include_str!("player/render.js"),
            "\n",
            include_str!("live/connection.js"),
            "\n",
            include_str!("live/review.js"),
            "\n",
            include_str!("live/recording.js"),
            "\n",
            include_str!("live/room.js"),
            "\n})();"
        )
    };
}
pub const SCRIPT: &str = concat!(
    include_str!("../integrations/realtime/session.mjs"),
    "\n",
    client!("const localSession = null;")
);
pub const PRACTICE: &str = client!(include_str!("live/memory.js"));
pub const STYLE: &str = concat!(
    include_str!("player/style.css"),
    "\n",
    include_str!("live/style.css")
);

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
}

pub fn image(file: &Path, allow: Option<Vec<String>>) -> Result<Image> {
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
    let p = compile_file(file)?;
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
    })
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
}

struct Host {
    access: Access,
    demo_source: Option<String>,
    session: Mutex<Backend>,
    updates: watch::Updates,
    container: bool,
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
        }?;
        self.updates.publish(session.cursor());
        Ok(())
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
        let body = match tokio::time::timeout(
            Duration::from_secs(15),
            to_bytes(req.into_body(), MAX_REQUEST),
        )
        .await
        {
            Ok(Ok(bytes)) => bytes,
            Ok(Err(_)) => {
                return Ok(Reply::error(
                    413,
                    "too_large",
                    "A session request can use at most 16 KiB.",
                ));
            }
            Err(_) => {
                return Ok(Reply::error(
                    408,
                    "timeout",
                    "Timed out reading the session request.",
                ));
            }
        };
        let input = match self.access.request(&actor, &body) {
            Ok(input) => input,
            Err(reply) => return Ok(reply),
        };
        // SQLite and the synchronous Postgres client may block. Neither
        // client network I/O nor a socket send holds the transaction lock.
        tokio::task::spawn_blocking(move || {
            let mut session = self
                .session
                .lock()
                .map_err(|_| anyhow::anyhow!("Session unavailable"))?;
            let reply = match &mut *session {
                Backend::Local(db) => db.dispatch(&actor, input),
                #[cfg(feature = "cloud")]
                Backend::Postgres(db) => db.dispatch(&actor, input),
            }?;
            self.updates.publish(session.cursor());
            Ok(self.access.present(&actor, reply))
        })
        .await?
    }

    async fn respond(State(host): State<Arc<Self>>, request: Request) -> Response {
        if !host.allowed(request.headers()) {
            return response(403, "text/plain", "Invalid origin");
        }
        match (request.method(), request.uri().path()) {
            (&Method::GET, "/") => response(200, "text/html", HTML),
            (&Method::GET, "/app.js") => response(200, "text/javascript", SCRIPT),
            (&Method::GET, "/style.css") => response(200, "text/css", STYLE),
            (&Method::GET, "/config") => response(
                200,
                "application/json",
                json!({"demo":host.access.demo()}).to_string(),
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
) -> Result<(Backend, String, Option<String>)> {
    let definition = image(&file, allow)?;
    let path = if file.extension().is_some_and(|s| s == "sqlite") {
        ensure!(db.is_none(), "Omit --db when reopening a session.");
        file
    } else if let Some(path) = db {
        path
    } else {
        let workspace = shrapnel::language::compile(&definition.source)?.workspace;
        let suffix = if demo { "demo" } else { "session" };
        PathBuf::from(format!(".shrapnel/{workspace}.{suffix}.sqlite"))
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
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
            .context("Set SHRAPNEL_MEMBERS or use --demo on loopback.")?;
        Access::keyed(&config)?
    };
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
        open_local(file, db, allow, options.demo)?
    };
    let updates = watch::Updates::new(backend.cursor());
    let session = Mutex::new(backend);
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
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(4)
        .build()?;
    runtime.block_on(async move {
        let listener = tokio::net::TcpListener::bind((bind, port)).await?;
        let port = listener.local_addr()?.port();
        let host = Arc::new(Host {
            access,
            demo_source,
            session,
            updates,
            container: options.container || options.cloud,
            port,
        });
        let router = Router::new()
            .fallback(Host::respond)
            .with_state(host.clone());
        tokio::spawn(watch::follow(host));
        eprintln!("Shared session saved at {location}");
        eprintln!("Shrapnel is ready at http://127.0.0.1:{port}");
        axum::serve(listener, router).await
    })?;
    Ok(Value::Null)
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
