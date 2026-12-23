//! Optional shared persistence for a stateless application host. A row
//! lock orders writes across replicas. Each process replays only the
//! missing suffix of the same immutable journal as SQLite and the Worker.
use super::*;
use ::postgres::{
    Client, Config, GenericClient, NoTls,
    config::{Host, SslMode},
};
use std::{env, path::Path, time::Duration};
use tokio_postgres_rustls::MakeRustlsConnect;

pub struct Postgres {
    db: Client,
    name: String,
    app: App,
    journal: Journal,
}

fn connection() -> Result<Client> {
    let url =
        env::var("DATABASE_URL").context("Set DATABASE_URL for the Postgres session host.")?;
    let mut config = url
        .parse::<Config>()
        .map_err(|_| anyhow::anyhow!("Invalid Postgres DATABASE_URL."))?;
    config
        .connect_timeout(Duration::from_secs(6))
        .application_name("shrapnel");
    let local = !config.get_hosts().is_empty()
        && config.get_hosts().iter().all(|h| match h {
            Host::Tcp(host) => {
                host == "localhost"
                    || host
                        .parse::<std::net::IpAddr>()
                        .is_ok_and(|ip| ip.is_loopback())
            }
            #[cfg(unix)]
            Host::Unix(_) => true,
        })
        && config.get_hostaddrs().iter().all(|ip| ip.is_loopback());
    // The only cleartext mode is an explicit opt-in on a local connection.
    if config.get_ssl_mode() == SslMode::Disable {
        ensure!(local, "Postgres requires TLS outside loopback.");
        return config
            .connect(NoTls)
            .context("Could not connect to local Postgres.");
    }
    config.ssl_mode(SslMode::Require);
    config
        .connect(MakeRustlsConnect::with_webpki_roots())
        .context("Could not connect to Postgres using verified TLS.")
}

fn namespace() -> Result<String> {
    let name = env::var("SHRAPNEL_SESSION").unwrap_or_else(|_| "default".to_owned());
    ensure!(
        valid_name(&name),
        "Choose a simple SHRAPNEL_SESSION name up to 48 characters."
    );
    Ok(name)
}

fn catch_up(
    client: &mut impl GenericClient,
    name: &str,
    app: &App,
    log: &mut Journal,
    lock: bool,
) -> Result<()> {
    let query = if lock {
        "SELECT fingerprint,head,digest FROM shrapnel_sessions WHERE name=$1 FOR UPDATE"
    } else {
        "SELECT fingerprint,head,digest FROM shrapnel_sessions WHERE name=$1"
    };
    let row = client.query_one(query, &[&name])?;
    let fingerprint: &str = row.try_get(0)?;
    let head: i32 = row.try_get(1)?;
    let digest: &str = row.try_get(2)?;
    ensure!(
        app.fingerprint == fingerprint,
        "The Postgres session has a different program, seed or grants. Choose a new SHRAPNEL_SESSION."
    );
    ensure!(
        head >= log.len() as i32 && head <= MAX_EVENTS as i32,
        "Invalid Postgres journal head."
    );
    if log.is_empty() && lock {
        let total: i64 = client
            .query_one(
                "SELECT COUNT(*) FROM shrapnel_events WHERE session_name=$1",
                &[&name],
            )?
            .try_get(0)?;
        ensure!(
            total == i64::from(head),
            "Postgres journal length mismatch."
        );
    }
    if head > log.len() as i32 {
        // The upper bound makes a read consistent even if a later append
        // commits between these two queries. Committed rows never change.
        let rows = client.query(
            "SELECT seq,event FROM shrapnel_events WHERE session_name=$1 AND seq>$2 AND seq<=$3 ORDER BY seq",
            &[&name,&(log.len() as i32),&head])?;
        for row in rows {
            let seq: i32 = row.try_get(0)?;
            let event: Event = serde_json::from_str(row.try_get(1)?)?;
            ensure!(event.seq as i32 == seq, "Invalid Postgres event sequence.");
            log.restore(app, &event)?;
        }
    }
    ensure!(
        log.len() as i32 == head && log.last_hash(app) == digest,
        "Postgres journal mismatch."
    );
    Ok(())
}

fn append(client: &mut impl GenericClient, name: &str, event: &Event) -> Result<()> {
    let seq = i32::try_from(event.seq)?;
    let record = serde_json::to_string(event)?;
    client.execute(
        "INSERT INTO shrapnel_events(session_name,seq,event) VALUES($1,$2,$3)",
        &[&name, &seq, &record],
    )?;
    let count = client.execute(
        "UPDATE shrapnel_sessions SET head=$2,digest=$3 WHERE name=$1 AND head=$4",
        &[&name, &seq, &event.digest, &(seq - 1)],
    )?;
    ensure!(count == 1, "The journal advanced during commit.");
    Ok(())
}

impl Postgres {
    pub fn open(image: Image, initial: Vec<Event>) -> Result<Self> {
        let name = namespace()?;
        let mut app = image.still()?;
        // What is in the session already can be from before the limits.
        app.seed.limited = false;
        let mut db = connection()?;
        let mut tx = db.transaction()?;
        // Serialize first creation across simultaneous cold starts. The
        // transaction-scoped lock is automatically released on failure.
        tx.query_one("SELECT pg_advisory_xact_lock(1936224880,1)", &[])?;
        tx.batch_execute(
            "
          CREATE TABLE IF NOT EXISTS shrapnel_sessions(
            name TEXT PRIMARY KEY, fingerprint TEXT NOT NULL, image TEXT NOT NULL,
            head INTEGER NOT NULL CHECK(head>=0), digest TEXT NOT NULL);
          CREATE TABLE IF NOT EXISTS shrapnel_events(
            session_name TEXT NOT NULL REFERENCES shrapnel_sessions(name),
            seq INTEGER NOT NULL CHECK(seq>0), event TEXT NOT NULL,
            PRIMARY KEY(session_name,seq));
        ",
        )?;
        let created = tx.execute(
            "INSERT INTO shrapnel_sessions(name,fingerprint,image,head,digest)
             VALUES($1,$2,$3,0,$2) ON CONFLICT(name) DO NOTHING",
            &[&name, &app.fingerprint, &serde_json::to_string(&image)?],
        )?;
        if created == 1 {
            if initial.is_empty() {
                image.checked()?;
            } else {
                image.compile()?;
            }
            for event in &initial {
                append(&mut tx, &name, event)?;
            }
        }
        let mut journal = Journal::new(&app);
        catch_up(&mut tx, &name, &app, &mut journal, true)?;
        if let Some(last) = initial.last() {
            ensure!(
                journal
                    .events
                    .get(initial.len() - 1)
                    .is_some_and(|event| event.digest == last.digest),
                "The Postgres session already has a different history. Choose a new SHRAPNEL_SESSION."
            );
        }
        tx.commit()?;
        Ok(Self {
            db,
            name,
            app,
            journal,
        })
    }

    pub fn max_request(&self) -> usize {
        self.app.max_request()
    }

    /// Whether the program ever asks what time it is.
    pub fn uses_clock(&self) -> bool {
        self.app.program.uses_clock
    }

    pub fn program(&self) -> &Program {
        &self.app.program
    }

    /// What waits for a model or a service.
    pub fn asked(&self) -> Vec<Asked> {
        self.journal.asked(&self.app)
    }

    pub fn cursor(&self) -> usize {
        self.journal.len()
    }

    pub fn refresh(&mut self) -> Result<()> {
        if self.db.is_closed() {
            self.db = connection()?;
        }
        catch_up(
            &mut self.db,
            &self.name,
            &self.app,
            &mut self.journal,
            false,
        )
    }

    /// Say when the next request is, as [`Journal::at`] does.
    pub fn at(&mut self, clock: Clock) -> &mut Self {
        self.journal.at(Some(clock));
        self
    }

    pub fn dispatch(&mut self, actor: &Actor, input: Request) -> Result<Reply> {
        if self.db.is_closed() {
            self.db = connection()?;
        }
        if matches!(input, Request::Verify {}) && actor.role == Role::Reviewer {
            let mut tx = self.db.transaction()?;
            let mut log = Journal::new(&self.app);
            catch_up(&mut tx, &self.name, &self.app, &mut log, true)?;
            tx.commit()?;
            return Ok(Reply::ok(log.report(&self.app)));
        }
        if !input.writes(&self.app) {
            self.refresh()?;
            return Ok(self
                .journal
                .dispatch(&self.app, actor, input, |_| bail!("Read attempted a write")));
        }
        let mut tx = self.db.transaction()?;
        catch_up(&mut tx, &self.name, &self.app, &mut self.journal, true)?;
        Ok(self.journal.dispatch(&self.app, actor, input, |event| {
            append(&mut tx, &self.name, event)?;
            tx.commit()?;
            Ok(())
        }))
    }

    pub fn snapshot(path: &Path) -> Result<Value> {
        let name = namespace()?;
        let mut db = connection()?;
        let mut tx = db.transaction()?;
        let row = tx.query_one(
            "SELECT image FROM shrapnel_sessions WHERE name=$1",
            &[&name],
        )?;
        let image: Image = serde_json::from_str(row.try_get(0)?)?;
        let app = image.compile()?;
        let mut journal = Journal::new(&app);
        catch_up(&mut tx, &name, &app, &mut journal, true)?;
        tx.commit()?;
        storage::Database::snapshot(path, image, &journal)
    }
}
