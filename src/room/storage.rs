//! Native session storage. Only committed commands go on disk. Readers
//! share an in-memory journal and catch up with commits from other processes.
use super::*;
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use std::path::Path;

pub struct Database {
    db: Connection,
    app: App,
    journal: Journal,
}

fn sync(db: &Connection, app: &App, journal: &mut Journal) -> Result<()> {
    let (head, digest, fingerprint, tail): (usize, String, String, usize) = db
        .prepare_cached(
            "SELECT head,digest,fingerprint,
          (SELECT IFNULL(MAX(seq),0) FROM turns) FROM session WHERE id=1",
        )?
        .query_row([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
    ensure!(
        fingerprint == app.fingerprint,
        "Session fingerprint mismatch."
    );
    ensure!(head == tail, "Session journal length mismatch.");
    if journal.is_empty() {
        let count: usize = db.query_row("SELECT COUNT(*) FROM turns", [], |r| r.get(0))?;
        ensure!(count == head, "Session journal is incomplete.");
    }
    ensure!(
        head >= journal.len(),
        "Session journal moved backwards. Reopen the file."
    );
    if head > journal.len() {
        let mut statement =
            db.prepare_cached("SELECT seq,event FROM turns WHERE seq>?1 ORDER BY seq")?;
        let mut rows = statement.query([journal.len()])?;
        while let Some(row) = rows.next()? {
            let seq: usize = row.get(0)?;
            let event: Event = serde_json::from_str(row.get_ref(1)?.as_str()?)
                .with_context(|| format!("Invalid session event {seq}"))?;
            ensure!(event.seq == seq, "Event sequence mismatch at {seq}");
            journal.restore(app, &event)?;
        }
    }
    ensure!(
        head == journal.len() && *journal.last_hash(app) == digest,
        "Session journal is incomplete."
    );
    Ok(())
}

impl Database {
    pub fn read_image(path: &Path) -> Result<Image> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let image: String = db
            .query_row("SELECT image FROM session WHERE id=1", [], |row| row.get(0))
            .context("Expected a Shrapnel shared session database.")?;
        Ok(serde_json::from_str(&image)?)
    }

    pub fn open(path: &Path, image: Image) -> Result<Self> {
        let app = image.compile()?;
        let mut db = Connection::open(path)?;
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        db.pragma_update(None, "synchronous", "FULL")?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure!(
            tx.query_row(
                "SELECT 1 FROM sqlite_schema WHERE type='table' AND name='app'",
                [],
                |_| Ok(())
            )
            .optional()?
            .is_none(),
            "This is a development workspace. Choose a separate session database."
        );
        tx.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS session(
                id INTEGER PRIMARY KEY CHECK(id=1),
                fingerprint TEXT NOT NULL, image TEXT NOT NULL,
                head INTEGER NOT NULL, digest TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS turns(
                seq INTEGER PRIMARY KEY CHECK(seq>0), event TEXT NOT NULL);",
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO session VALUES(1,?1,?2,0,?1)",
            params![app.fingerprint, serde_json::to_string(&image)?],
        )?;
        let saved: String =
            tx.query_row("SELECT fingerprint FROM session WHERE id=1", [], |r| {
                r.get(0)
            })?;
        ensure!(
            saved == app.fingerprint,
            "The program, seed or grants changed. Reopen the original session with --app <file.sqlite> or use a fresh --db."
        );
        let mut journal = Journal::new(&app);
        sync(&tx, &app, &mut journal)?;
        tx.commit()?;
        Ok(Self { db, app, journal })
    }

    pub fn verify(path: &Path) -> Result<Value> {
        let (_, app, journal) = Self::recover(path)?;
        Ok(journal.report(&app))
    }

    /// Export only a verified prefix. The deployment host must recheck it
    /// before seeding a new durable object. Credentials are never included.
    pub fn export(path: &Path) -> Result<(Image, Vec<Event>)> {
        let (image, _, journal) = Self::recover(path)?;
        Ok((image, journal.events))
    }

    pub(super) fn recover(path: &Path) -> Result<(Image, App, Journal)> {
        let image = Self::read_image(path)?;
        let app = image.compile()?;
        let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let tx = db.transaction()?;
        let mut journal = Journal::new(&app);
        sync(&tx, &app, &mut journal)?;
        Ok((image, app, journal))
    }

    /// Write a new, private, portable session. The caller supplies a trusted
    /// program image. Replay the journal against it before creating the file.
    pub fn snapshot(path: &Path, image: Image, log: &Journal) -> Result<Value> {
        log.verify(&image.compile()?)?;
        let mut options = std::fs::OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options
            .open(path)
            .context("Choose a new private snapshot file.")?;
        let mut local = Self::open(path, image)?;
        let tx = local.db.transaction()?;
        for event in &log.events {
            tx.execute(
                "INSERT INTO turns(seq,event) VALUES(?1,?2)",
                params![event.seq, serde_json::to_string(event)?],
            )?;
        }
        tx.execute(
            "UPDATE session SET head=?1,digest=?2 WHERE id=1",
            params![log.len(), log.last_hash(&local.app)],
        )?;
        tx.commit()?;
        Self::verify(path)
    }

    /// The last verified commit. A failed or deduplicated change never advances it.
    pub fn cursor(&self) -> usize {
        self.journal.len()
    }

    /// Catch up with other hosts sharing this file without rendering a participant's view.
    pub fn refresh(&mut self) -> Result<()> {
        let tx = self.db.transaction()?;
        sync(&tx, &self.app, &mut self.journal)
    }

    pub fn dispatch(&mut self, actor: &Actor, input: Request) -> Result<Reply> {
        let write = input.writes();
        let tx = self.db.transaction_with_behavior(if write {
            TransactionBehavior::Immediate
        } else {
            TransactionBehavior::Deferred
        })?;
        if matches!(input, Request::Verify {}) && actor.role == Role::Reviewer {
            // Re-read durable records even on a warm host. Replaying only the
            // in-memory copy would miss damaged or missing on-disk events.
            let mut replay = Journal::new(&self.app);
            sync(&tx, &self.app, &mut replay)?;
            return Ok(Reply::ok(replay.report(&self.app)));
        }
        sync(&tx, &self.app, &mut self.journal)?;
        let reply = self.journal.dispatch(&self.app, actor, input, |event| {
            tx.execute(
                "INSERT INTO turns(seq,event) VALUES(?1,?2)",
                params![event.seq, serde_json::to_string(event)?],
            )?;
            let count = tx.execute(
                "UPDATE session SET head=?1,digest=?2 WHERE id=1 AND head=?3",
                params![event.seq, event.digest, event.seq - 1],
            )?;
            ensure!(count == 1, "Session changed during commit.");
            // Commit before the in-memory head becomes visible to any reader.
            tx.commit()?;
            Ok(())
        });
        Ok(reply)
    }
}
