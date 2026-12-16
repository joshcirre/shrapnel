//! The local/OCI HTTP adapter for the shared runtime. The static player
//! stays independent and has no writable API.
use anyhow::{Context, Result, ensure};
use clap::Args;
use serde_json::{Value, json};
use shrapnel::{
    language::{Names, compile_file},
    room::{Access, Image, MAX_REQUEST, Reply, storage::Database},
};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::Mutex,
};
use tiny_http_dh::{Header, Method, Request, Response, Server};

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
pub const SCRIPT: &str = client!("const localSession = null;");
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

fn header<'a>(request: &'a Request, key: &'static str) -> Option<&'a str> {
    let mut values = request.headers().iter().filter(|h| h.field.equiv(key));
    let first = values.next()?.value.as_str();
    values.next().is_none().then_some(first)
}

enum Backend {
    Local(Box<Database>),
    #[cfg(feature = "cloud")]
    Postgres(Box<shrapnel::room::postgres::Postgres>),
}
struct Host {
    access: Access,
    demo_source: Option<String>,
    session: Mutex<Backend>,
    container: bool,
    port: u16,
}

impl Host {
    fn allowed(&self, request: &Request) -> bool {
        let Some(host) = header(request, "Host") else {
            return false;
        };
        if !self.container
            && host != format!("127.0.0.1:{}", self.port)
            && host != format!("localhost:{}", self.port)
        {
            return false;
        }
        if let Some(origin) = header(request, "Origin") {
            return origin == format!("http://{host}")
                || (self.container && origin == format!("https://{host}"));
        }
        true
    }

    fn api(&self, req: &mut Request) -> Result<Reply> {
        let Some(actor) = self
            .access
            .authenticate(header(req, "Authorization").unwrap_or_default())
        else {
            return Ok(Reply::error(
                401,
                "unauthorized",
                "A valid session credential is required.",
            ));
        };
        if !header(req, "Content-Type").is_some_and(|v| {
            v.split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .eq_ignore_ascii_case("application/json")
        }) {
            return Ok(Reply::error(415, "content_type", "Send JSON."));
        }
        let mut body = Vec::new();
        req.as_reader()
            .take((MAX_REQUEST + 1) as u64)
            .read_to_end(&mut body)?;
        let input = match self.access.request(&actor, &body) {
            Ok(input) => input,
            Err(reply) => return Ok(reply),
        };
        let mut session = self
            .session
            .lock()
            .map_err(|_| anyhow::anyhow!("Session unavailable"))?;
        let reply = match &mut *session {
            Backend::Local(db) => db.dispatch(&actor, input),
            #[cfg(feature = "cloud")]
            Backend::Postgres(db) => db.dispatch(&actor, input),
        }?;
        Ok(self.access.present(&actor, reply))
    }

    fn respond(&self, mut request: Request) {
        let (status, kind, body) = if !self.allowed(&request) {
            (403, "text/plain", "Invalid origin".to_owned())
        } else {
            match (
                request.method(),
                request.url().split('?').next().unwrap_or_default(),
            ) {
                (&Method::Get, "/") => (200, "text/html", HTML.to_owned()),
                (&Method::Get, "/app.js") => (200, "text/javascript", SCRIPT.to_owned()),
                (&Method::Get, "/style.css") => (200, "text/css", STYLE.to_owned()),
                (&Method::Get, "/config") => (
                    200,
                    "application/json",
                    json!({"demo":self.access.demo()}).to_string(),
                ),
                (&Method::Get, "/source") if self.demo_source.is_some() => (
                    200,
                    "text/plain",
                    self.demo_source.clone().unwrap_or_default(),
                ),
                (&Method::Get, "/health") => (200, "application/json", r#"{"ok":true}"#.to_owned()),
                (&Method::Post, "/api") => {
                    let reply = self.api(&mut request).unwrap_or_else(|_| {
                        Reply::error(
                            503,
                            "unavailable",
                            "Session storage is unavailable. Retry with the same request ID.",
                        )
                    });
                    (reply.status, "application/json", reply.body.to_string())
                }
                _ => (404, "text/plain", "Not found".to_owned()),
            }
        };
        // Only server-shipped scripts may run. No user string is HTML.
        let response = Response::from_string(body)
            .with_status_code(status)
            .with_header(
                Header::from_bytes("Content-Type", format!("{kind}; charset=utf-8")).unwrap(),
            )
            .with_header(Header::from_bytes("Cache-Control", "no-store").unwrap())
            .with_header(Header::from_bytes("Referrer-Policy", "no-referrer").unwrap())
            .with_header(Header::from_bytes("X-Content-Type-Options", "nosniff").unwrap())
            .with_header(Header::from_bytes("Content-Security-Policy", POLICY).unwrap());
        let _ = request.respond(response);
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
    let server = Server::http((bind, port)).map_err(|e| anyhow::anyhow!("{e}"))?;
    let port = server.server_addr().to_ip().unwrap().port();
    let host = Host {
        access,
        demo_source,
        session,
        container: options.container || options.cloud,
        port,
    };
    eprintln!("Shared session saved at {location}");
    eprintln!("Shrapnel is ready at http://127.0.0.1:{port}");
    // Read bodies and send replies independently. Only state transitions
    // hold the database lock. Never hold it while waiting on a client.
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for request in server.incoming_requests() {
                    host.respond(request)
                }
            });
        }
    });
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
