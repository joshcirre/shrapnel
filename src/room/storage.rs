//! Native session storage. Only committed commands go on disk. Readers
//! share an in-memory journal and catch up with commits from other processes.
use super::{upgrade::Plan, *};
use crate::runtime::YOU;
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

/// A busy disk can keep a file locked for a while. An app that opens late is
/// better than one that doesn't.
const OPENING: std::time::Duration = std::time::Duration::from_secs(30);

/// What became of a session when a new release opened it.
pub enum Moved {
    Same,
    Updated,
    /// It still runs the version it had. `why` quotes no rows.
    Kept {
        why: String,
        report: Option<Box<report::Report>>,
    },
}

/// How far an update came before its page had to open.
enum Tried {
    Done(Moved),
    /// The new program, and the rows of each room as it would have them.
    Stuck(Box<App>, Vec<State>),
}

/// When it takes longer than this to repeat the decisions, the next start
/// goes on from where this one got to.
const TEDIOUS: std::time::Duration = std::time::Duration::from_millis(500);

pub struct Database {
    db: Connection,
    app: App,
    journal: Journal,
    /// The last saved standing: the decisions before it, their size and its own.
    saved: (usize, usize, usize),
    /// The last request came upon a damaged lookup.
    torn: bool,
    /// There is no lookup, and the disk keeps it from being made again.
    blind: bool,
}

// Present only after the first upgrade. Row zero keeps the original program.
// A session without it is read exactly as before.
const VERSIONS: &str = "CREATE TABLE IF NOT EXISTS versions(
    n INTEGER PRIMARY KEY, image TEXT NOT NULL, upgrade TEXT)";

// What the packages call these versions. Only some of them say.
const NUMBERS: &str = "CREATE TABLE IF NOT EXISTS numbers(
    n INTEGER PRIMARY KEY, number INTEGER NOT NULL)";

// What a version reads like in the last package that had it, if only comments or
// layout changed since. People run this one, so an error is on its lines.
const TEXTS: &str = "CREATE TABLE IF NOT EXISTS texts(
    n INTEGER PRIMARY KEY, source TEXT NOT NULL)";

// Present only after the first refused attempt.
const REFUSALS: &str = "CREATE TABLE IF NOT EXISTS refusals(
    n INTEGER PRIMARY KEY, refusal TEXT NOT NULL)";

// The last package that ran the drills of this program and saw them pass.
const DRILLED: &str = "CREATE TABLE IF NOT EXISTS drilled(
    released INTEGER NOT NULL, fingerprint TEXT NOT NULL)";

fn has_table(db: &Connection, name: &str) -> Result<bool> {
    Ok(db
        .prepare_cached("SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1")?
        .exists([name])?)
}

/// Whether the drills of the current program passed in this package.
fn drilled(db: &Connection, package: u64) -> Result<bool> {
    let query = "SELECT 1 FROM drilled JOIN session USING(fingerprint) WHERE released=?1";
    Ok(has_table(db, "drilled")? && db.prepare(query)?.exists([package])?)
}

/// The last few decisions in a room, oldest first.
fn lately(db: &Connection, room: &str, after: usize) -> Result<Vec<Event>> {
    let query = "SELECT event FROM turns WHERE seq<=?1 AND ?2=
        CASE json_extract(event,'$.request.action.kind')
        WHEN 'fork' THEN json_extract(event,'$.request.action.name')
        ELSE json_extract(event,'$.request.room') END ORDER BY seq DESC LIMIT 10";
    let mut statement = db.prepare(query)?;
    let found = statement.query_map(params![after, room], |row| row.get::<_, String>(0))?;
    let mut events = found
        .map(|text| Ok(serde_json::from_str(&text?)?))
        .collect::<Result<Vec<Event>>>()?;
    events.reverse();
    Ok(events)
}

/// Whether this person made more than so many decisions in a room, after one
/// step of the session and up to another.
fn decided(
    db: &Connection,
    (actor, room): (&Actor, &str),
    (after, until): (usize, usize),
    most: usize,
) -> Result<bool> {
    let query = "SELECT 1 FROM turns NOT INDEXED WHERE seq>?1 AND seq<=?2
        AND json_extract(event,'$.actor.id')=?3
        AND json_extract(event,'$.request.room')=?4 LIMIT 1 OFFSET ?5";
    let mut statement = db.prepare_cached(query)?;
    Ok(statement.exists(params![after, until, actor.id, room, most])?)
}

/// Look at what this person tried before an update. That takes the step each
/// attempt was made on, and everything they did since. Without those there is
/// nothing to offer, which is no reason to keep anyone from the page. Neither
/// is the time it takes, so the next page goes on where this one stopped. What
/// they left behind long ago takes none.
fn consider(db: &Connection, app: &App, journal: &mut Journal, actor: &Actor, room: &str) {
    let until = std::time::Instant::now() + LOOK;
    let mut found = vec![];
    let later = |after, until| decided(db, (actor, room), (after, until), 0).unwrap_or(true);
    for (index, at, after) in journal.undecided(actor, room) {
        if std::time::Instant::now() > until {
            break;
        }
        journal.offers.insert(index, None);
        let steps = (after, journal.len());
        let old = decided(db, (actor, room), steps, super::report::RECENT).unwrap_or(true);
        if old || journal.left_behind(actor, index, later) {
            continue;
        }
        let step = reach(db, app, journal, room, at);
        journal.describe(app, index);
        if journal.left_behind(actor, index, later) {
            continue;
        }
        let offer = step.ok().and_then(|()| journal.offer(app, index));
        found.extend(offer.map(|offer| (index, after, offer)));
    }
    let Some(first) = found.iter().map(|(_, after, _)| *after).min() else {
        return;
    };
    let mut settle = || -> Result<()> {
        let query = "SELECT seq,event FROM turns NOT INDEXED WHERE seq>?1
            AND json_extract(event,'$.actor.id')=?2
            AND json_extract(event,'$.request.room')=?3";
        let mut statement = db.prepare(query)?;
        let mut rows = statement.query(params![first, actor.id, room])?;
        while let Some(row) = rows.next()? {
            let (seq, event): (usize, String) = (row.get(0)?, row.get(1)?);
            let event = serde_json::from_str(&event)?;
            for (_, after, offer) in &mut found {
                if seq > *after {
                    offer.settle(&event);
                }
            }
        }
        Ok(())
    };
    // Never offer something that may be done already.
    if settle().is_ok() {
        let found = found.into_iter();
        let found = found.map(|(index, _, offer)| (index, Some(offer)));
        journal.offers.extend(found);
    }
}

/// Refuse the data of another app. Two makers can choose the same name. If it
/// isn't known that this is `ours`, then tables that nobody said to leave
/// behind, and none that is still there, are somebody else's.
fn own(had: &Program, has: &Program, drops: &Names, ours: bool) -> Result<()> {
    let gone = |name| !has.tables.contains_key(name) && !drops.contains(name);
    let other = !ours && !had.tables.is_empty() && had.tables.keys().all(gone);
    let named = had.workspace == has.workspace;
    ensure!(
        named && !other,
        "This folder has the data of another app called {}. Nothing in it was changed. {}The maker of this one can choose a folder of its own with --id.",
        had.workspace,
        if named {
            "If you got this as an update, keep using the copy you had, and tell whoever gave it to you. "
        } else {
            ""
        }
    );
    Ok(())
}

/// The same for an older copy of the app. What it left behind since then is in
/// the programs that the session had before.
fn once_own(db: &Connection, image: &Image, ours: bool) -> Result<()> {
    let now = stored_image(db)?;
    // It ends here nearly each time that somebody opens their app.
    if now.source == image.source || read_as(db, &image.source)?.is_some() {
        return Ok(());
    }
    let has = image.compile()?.program;
    let mut found = Ok(());
    for ran in images(db, now)? {
        found = own(&ran.compile()?.program, &has, &Names::new(), ours);
        if found.is_ok() {
            break;
        }
    }
    found
}

/// Tells one person's copy of an app from another's.
fn whose(db: &Connection) -> Result<Option<String>> {
    let query = if has_table(db, "install")? {
        "SELECT (SELECT id FROM install)"
    } else {
        "SELECT (SELECT event FROM turns WHERE seq=1)"
    };
    Ok(db.query_row(query, [], |row| row.get(0))?)
}

/// Read attempts kept by this or another process. Each is checked again, if
/// the step it was made on is still at hand.
fn sync_refusals(db: &Connection, app: &App, journal: &mut Journal) -> Result<()> {
    for refusal in stored_refusals(db, journal.refusals.len())? {
        journal.admit(app, &refusal)?;
    }
    journal.lighten(app);
    Ok(())
}

fn stored_refusals(db: &Connection, known: usize) -> Result<Vec<refusals::Refusal>> {
    if !has_table(db, "refusals")? {
        ensure!(known == 0, "Refused attempts are missing from the session.");
        return Ok(vec![]);
    }
    let mut statement =
        db.prepare_cached("SELECT n,refusal FROM refusals WHERE n>?1 ORDER BY n")?;
    let mut rows = statement.query([known])?;
    let mut found = vec![];
    while let Some(row) = rows.next()? {
        let n: usize = row.get(0)?;
        ensure!(
            n == known + found.len() + 1,
            "Refused attempts are incomplete."
        );
        let refusal = serde_json::from_str(row.get_ref(1)?.as_str()?)
            .with_context(|| format!("Invalid refused attempt {n}"))?;
        found.push(refusal);
    }
    Ok(found)
}

/// Open a saved file to read it. Power can fail in the middle of a write, and
/// only a connection that may write can undo what was left unfinished.
pub(crate) fn look(path: &Path) -> Result<Connection> {
    let open = |flags| -> rusqlite::Result<Connection> {
        // One in memory has a URI for a name.
        let db = Connection::open_with_flags(path, flags | OpenFlags::SQLITE_OPEN_URI)?;
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        db.query_row("SELECT count(*) FROM sqlite_schema", [], |_| Ok(()))?;
        Ok(db)
    };
    match open(OpenFlags::SQLITE_OPEN_READ_ONLY) {
        Err(rusqlite::Error::SqliteFailure(error, _))
            if error.extended_code == rusqlite::ffi::SQLITE_READONLY_ROLLBACK =>
        {
            open(OpenFlags::SQLITE_OPEN_READ_WRITE).context(
                "The last write to this file was cut short. To undo it, Frag needs to write to the file and its folder",
            )?;
            Ok(open(OpenFlags::SQLITE_OPEN_READ_ONLY)?)
        }
        found => Ok(found?),
    }
}

/// A new file that only its owner can read.
fn private(path: &Path) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path).map(|_| ())
}

/// A name for a new session in memory. Everybody in this process who opens it
/// has the same one.
fn nowhere() -> PathBuf {
    static MADE: AtomicUsize = AtomicUsize::new(0);
    let number = MADE.fetch_add(1, Ordering::Relaxed);
    format!("file:/aside-{number}?vfs=memdb").into()
}

/// Whether a file is a session, and not a workspace or something else.
pub fn holds_session(path: &Path) -> bool {
    let found = |db: Connection| has_table(&db, "session");
    path.is_file() && look(path).and_then(found).unwrap_or(false)
}

fn stored_image(db: &Connection) -> Result<Image> {
    let image: String = db
        .query_row("SELECT image FROM session WHERE id=1", [], |row| row.get(0))
        .context("Expected a Shrapnel shared session database.")?;
    Ok(serde_json::from_str(&image)?)
}

/// Whether these are one program for whoever uses it. The order of the values
/// of an enum is no part of a fingerprint, and people see it.
fn alike(one: &App, other: &App) -> bool {
    one.fingerprint == other.fingerprint && one.program.variants == other.program.variants
}

/// Keep how the current version reads in this package. The record stays as it
/// is, because an update names the exact text that it began with.
fn reads(db: &Connection, now: &Image, source: &str) -> Result<()> {
    if now.source == source && !has_table(db, "texts")? {
        return Ok(());
    }
    let past = "SELECT COUNT(*)-1 FROM versions";
    let n = if has_table(db, "versions")? {
        db.query_row(past, [], |row| row.get(0))?
    } else {
        0_usize
    };
    db.execute_batch(TEXTS)?;
    db.execute("DELETE FROM texts WHERE n=?1", [n])?;
    if now.source != source {
        db.execute("INSERT INTO texts VALUES(?1,?2)", params![n, source])?;
    }
    Ok(())
}

/// The first version that a package had with exactly this text.
pub(super) fn read_as(db: &Connection, source: &str) -> Result<Option<usize>> {
    if !has_table(db, "texts")? {
        return Ok(None);
    }
    let query = "SELECT n FROM texts WHERE source=?1 ORDER BY n";
    let found = db.query_row(query, [source], |row| row.get(0));
    Ok(found.optional()?)
}

/// A version as people last had it, with its program. It can do without.
fn reread(db: &Connection, n: usize, image: Image, app: &App) -> Result<Option<(Image, App)>> {
    if !has_table(db, "texts")? {
        return Ok(None);
    }
    let query = "SELECT source FROM texts WHERE n=?1";
    let source: Option<String> = db.query_row(query, [n], |row| row.get(0)).optional()?;
    let Some(source) = source else {
        return Ok(None);
    };
    let image = Image { source, ..image };
    let read = passed(&image).ok();
    let read = read.filter(|read| read.fingerprint == app.fingerprint);
    Ok(read.map(|app| (image, app)))
}

/// A program whose drills passed already. What its session has can be from
/// before there were limits.
fn passed(image: &Image) -> Result<App> {
    let mut app = image.still()?;
    app.seed.limited = false;
    Ok(app)
}

/// Where every room stood now and then, so a long session opens quickly. Any
/// row can be deleted. The turns are the record.
const STANDINGS: &str = "CREATE TABLE IF NOT EXISTS standings(
    after INTEGER PRIMARY KEY, steps TEXT NOT NULL, hash TEXT NOT NULL, data BLOB NOT NULL)";

/// What belongs to one person's file, and not to a copy of it.
const OWN: [&str; 7] = [
    "drilled",
    "refusals",
    "reported",
    "dismissed",
    "install",
    "makers",
    "copied",
];

/// Finds a decision that is no longer in memory by its request.
const LOOKUP: &str = "CREATE INDEX IF NOT EXISTS turns_request ON turns(
    json_extract(event,'$.actor.id'), json_extract(event,'$.request.id'))";

/// How long one page waits for attempts from before an update, and for the words
/// beside old steps. A debug build takes ten times as long for the same.
const LOOK: std::time::Duration =
    std::time::Duration::from_millis(if cfg!(debug_assertions) { 6000 } else { 300 });

/// Offers on one page.
const OFFERS: usize = 10;

fn failed(error: &anyhow::Error) -> Option<rusqlite::ErrorCode> {
    let error = error.downcast_ref::<rusqlite::Error>();
    error.and_then(rusqlite::Error::sqlite_error_code)
}

fn damaged(error: &anyhow::Error) -> bool {
    failed(error) == Some(rusqlite::ErrorCode::DatabaseCorrupt)
}

/// A transaction that came upon a damaged page can't be committed, whatever
/// the page was for. So one that writes reads the standings apart from itself.
/// It already keeps other writers out, so this has nobody to wait for.
fn cached(db: &Connection) -> Option<Connection> {
    let state = db.transaction_state(None::<&str>);
    if !matches!(state, Ok(rusqlite::TransactionState::Write)) {
        return None;
    }
    let path = db.path().filter(|path| !path.is_empty())?;
    let cache = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    cache.busy_timeout(std::time::Duration::ZERO).ok()?;
    Some(cache)
}

/// The saved standings that can still be read, the latest first.
fn standings(db: &Connection) -> Vec<usize> {
    let read = || -> Result<Vec<usize>> {
        if !has_table(db, "standings")? {
            return Ok(vec![]);
        }
        let mut found = db.prepare("SELECT after FROM standings ORDER BY after DESC")?;
        let found = found.query_map([], |row| row.get(0))?;
        Ok(found.map_while(rusqlite::Result::ok).collect())
    };
    read().unwrap_or_default()
}

/// Put all rows of a table in the same table of another file, as they are.
fn pour(from: &Connection, table: &str, to: &Connection) -> Result<()> {
    let mut rows = from.prepare(&format!("SELECT * FROM {table}"))?;
    let width = rows.column_count();
    let marks = vec!["?"; width].join(",");
    let mut add = to.prepare(&format!("INSERT INTO {table} VALUES({marks})"))?;
    let mut rows = rows.query([])?;
    while let Some(row) = rows.next()? {
        for column in 0..width {
            let value = rusqlite::types::ToSqlOutput::Borrowed(row.get_ref(column)?);
            add.raw_bind_parameter(column + 1, value)?;
        }
        add.raw_execute()?;
    }
    Ok(())
}

/// Everything that makes up a session, in memory. To replay a long one takes
/// a while, and nobody who uses it should wait for that. One that is too big for
/// that goes in a file of its own, which is gone when this closes.
fn aside(path: &Path) -> Result<Connection> {
    let db = look(path)?;
    let tx = db.unchecked_transaction()?;
    let query = "SELECT page_count * page_size FROM pragma_page_count, pragma_page_size";
    let size: usize = tx.query_row(query, [], |row| row.get(0))?;
    let copy = match size > archive::HELD {
        true => Connection::open("")?,
        false => Connection::open_in_memory()?,
    };
    for table in ["session", "versions", "numbers", "turns", "refusals"] {
        if !has_table(&tx, table)? {
            continue;
        }
        let rows = tx.prepare(&format!("SELECT * FROM {table}"))?;
        let names = rows.column_names().join(",");
        let first = rows.column_name(0)?;
        copy.execute_batch(&format!(
            "CREATE TABLE {table}({names}); CREATE UNIQUE INDEX {table}_first ON {table}({first})"
        ))?;
        let all = copy.unchecked_transaction()?;
        pour(&tx, table, &all)?;
        all.commit()?;
    }
    Ok(copy)
}

/// What the packages call the versions. Only the history says so, and it can do
/// without.
fn numbers(db: &Connection) -> Result<Vec<(usize, usize)>> {
    if !has_table(db, "numbers")? {
        return Ok(vec![]);
    }
    let mut found = db.prepare("SELECT n,number FROM numbers")?;
    let found = found.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

/// The programs a session has left behind, and how it left each.
#[derive(Default)]
struct Eras {
    past: Vec<Arc<App>>,
    links: Vec<upgrade::Upgrade>,
}

impl Eras {
    fn read(db: &Connection, app: &App) -> Result<Self> {
        let mut eras = Self::default();
        if !has_table(db, "versions")? {
            return Ok(eras);
        }
        let mut statement = db.prepare("SELECT n,image,upgrade FROM versions ORDER BY n")?;
        let mut rows = statement.query([])?;
        let mut last: Option<(App, Image)> = None;
        let mut expected = 0;
        while let Some(row) = rows.next()? {
            let n: usize = row.get(0)?;
            ensure!(n == expected, "Session versions are incomplete.");
            expected += 1;
            let image: Image = serde_json::from_str(row.get_ref(1)?.as_str()?)?;
            // Its drills passed before the session went on to it.
            let next = passed(&image).with_context(|| format!("Invalid program in version {n}"))?;
            if let Some((old, was)) = last.take() {
                let link: upgrade::Upgrade = serde_json::from_str(row.get_ref(2)?.as_str()?)?;
                ensure!(
                    link.images.is_none() || link.images == Some(digest(&(&was, &image))?),
                    "The program stored for version {n} is not the one this session moved from."
                );
                eras.past.push(Arc::new(old));
                eras.links.push(link);
            }
            last = Some((next, image));
        }
        // A customer's file is part of the image, not of the fingerprint.
        let current = stored_image(db)?;
        ensure!(
            expected > 1
                && last.is_some_and(|(last, image)| {
                    last.fingerprint == app.fingerprint && image == current
                }),
            "Session versions do not end at the current program."
        );
        for (n, number) in numbers(db).unwrap_or_default() {
            if let Some(link) = n.checked_sub(1).and_then(|n| eras.links.get_mut(n)) {
                link.number = Some(number);
            }
        }
        Ok(eras)
    }

    fn of(journal: &Journal) -> Self {
        Self {
            past: journal.past.clone(),
            links: journal.upgrades.clone(),
        }
    }

    fn program<'a>(&'a self, era: usize, app: &'a App) -> &'a App {
        self.past.get(era).map_or(app, AsRef::as_ref)
    }

    /// Start from the latest saved standing that will do, or from the seed.
    fn begin(
        &self,
        db: &Connection,
        app: &App,
        fits: impl Fn(&BTreeMap<String, usize>) -> bool,
    ) -> Result<Journal> {
        let apart = cached(db);
        let cache = apart.as_ref().unwrap_or(db);
        for after in standings(cache) {
            let query = "SELECT steps FROM standings WHERE after=?1";
            let steps = cache.query_row(query, [after], |row| row.get::<_, String>(0));
            let steps = steps.map(|steps| serde_json::from_str(&steps));
            if let Ok(Ok(steps)) = steps
                && fits(&steps)
                && let Ok(Some(saved)) = self.saved(db, cache, after)
            {
                return Ok(Journal::resume(saved, &self.past, &self.links));
            }
        }
        Ok(Journal::new(self.program(0, app)))
    }

    /// Nothing depends on a standing, so one that does not fit the record, or
    /// that the disk lost, is passed over.
    fn saved(
        &self,
        db: &Connection,
        cache: &Connection,
        after: usize,
    ) -> Result<Option<archive::Saved>> {
        let (data, hash): (Vec<u8>, String) = cache.query_row(
            "SELECT data,hash FROM standings WHERE after=?1",
            [after],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let decided: Option<String> = db
            .query_row(
                "SELECT json_extract(event,'$.digest') FROM turns WHERE seq=?1",
                [after],
                |row| row.get(0),
            )
            .optional()?;
        Ok(archive::Saved::unpack(&data, &hash).ok().filter(|saved| {
            let links = self.links.get(..saved.upgrades);
            links.is_some_and(|links| {
                let moved = links.last().filter(|link| link.after == after);
                let tip = moved.map(|link| &link.digest).or(decided.as_ref());
                saved.after == after
                    && tip == Some(&saved.digest)
                    && links.iter().all(|link| link.after <= after)
                    && (self.links.get(saved.upgrades)).is_none_or(|link| link.after >= after)
            })
        }))
    }

    /// Make the stored decisions again, moving to the next program where the
    /// session did. `each` sees every step and says whether to go on.
    fn play(
        &self,
        db: &Connection,
        app: &App,
        journal: &mut Journal,
        mut each: impl FnMut(&App, &mut Journal) -> Result<bool>,
    ) -> Result<()> {
        loop {
            let era = journal.upgrades.len();
            let running = self.program(era, app);
            let link = self.links.get(era);
            let through = match link {
                Some(link) => link.after,
                None => db.query_row("SELECT head FROM session WHERE id=1", [], |r| r.get(0))?,
            };
            ensure!(
                through >= journal.len(),
                "Session upgrades are out of order."
            );
            if !append(db, running, journal, through, &mut each)? {
                return Ok(());
            }
            let Some(link) = link else { return Ok(()) };
            let next = self.program(era + 1, app);
            journal.upgrade(self.past[era].clone(), next, link, false)?;
            ensure!(
                *journal.last_hash(next) == link.digest,
                "Replay diverged at upgrade {}",
                era + 1
            );
            if !each(next, journal)? {
                return Ok(());
            }
        }
    }
}

/// The session as a host needs it: where it stands, and the latest steps.
fn load(db: &Connection, app: &App) -> Result<Journal> {
    let eras = Eras::read(db, app)?;
    let mut journal = eras.begin(db, app, |_| true)?;
    eras.play(db, app, &mut journal, |_, journal| {
        journal.trim();
        Ok(true)
    })?;
    journal.endless = true;
    sync(db, app, &mut journal)?;
    Ok(journal)
}

/// Every decision and every step, from the first one.
fn load_all(db: &Connection, app: &App) -> Result<Journal> {
    let eras = Eras::read(db, app)?;
    let mut journal = Journal::new(eras.program(0, app));
    eras.play(db, app, &mut journal, |_, _| Ok(true))?;
    journal.endless = true;
    sync(db, app, &mut journal)?;
    Ok(journal)
}

/// Check the whole record from the first decision, however long it is.
fn audit(db: &Connection, app: &App) -> Result<Journal> {
    let twice = "SELECT 1 FROM turns GROUP BY json_extract(event,'$.actor.id'),
        json_extract(event,'$.request.id') HAVING COUNT(*)>1";
    ensure!(
        !db.prepare(twice)?.exists([])?,
        "Two decisions in this session have the same request."
    );
    let eras = Eras::read(db, app)?;
    let mut refused = stored_refusals(db, 0)?.into_iter().peekable();
    let mut copied = copies(db)?;
    let mut journal = Journal::new(eras.program(0, app));
    eras.play(db, app, &mut journal, |running, journal| {
        let mut kept = vec![];
        copied.retain(|(room, at, owner)| {
            let step = journal.rooms.get(owner).filter(|room| room.holds(*at));
            let step = step.and_then(|room| room.alone(*at).ok());
            let found = step.is_some();
            kept.extend(step.map(|step| (room.clone(), step)));
            !found
        });
        journal.older.append(&mut kept);
        // The step an attempt was made on exists by the next decision.
        while let Some(refusal) = refused.next_if(|refusal| refusal.after < journal.len()) {
            recheck(running, journal, refusal)?;
        }
        journal.trim();
        Ok(true)
    })?;
    for refusal in refused {
        recheck(app, &mut journal, refusal)?;
    }
    sync(db, app, &mut journal)?;
    Ok(journal)
}

/// Every step that a room was copied from, by the name it had then and the
/// room that took it. A copy shares its earlier steps with the original.
fn copies(db: &Connection) -> Result<Vec<(String, usize, String)>> {
    let mut statement = db.prepare(
        "SELECT json_extract(event,'$.request.room'), json_extract(event,'$.request.at'),
         json_extract(event,'$.request.action.name') FROM turns
         WHERE json_extract(event,'$.request.action.kind')='fork' ORDER BY seq",
    )?;
    let mut rows = statement.query([])?;
    let mut from = BTreeMap::<String, (String, usize)>::new();
    let mut found = vec![];
    while let Some(row) = rows.next()? {
        let (room, at, name): (String, usize, String) = (row.get(0)?, row.get(1)?, row.get(2)?);
        let mut owner = room.clone();
        while let Some((earlier, _)) = from.get(&owner).filter(|(_, until)| at <= *until) {
            ensure!(*earlier != owner, "Invalid copy of room {owner}.");
            owner.clone_from(earlier);
        }
        from.entry(name).or_insert_with(|| (owner.clone(), at));
        found.push((room, at, owner));
    }
    Ok(found)
}

fn recheck(app: &App, journal: &mut Journal, refusal: refusals::Refusal) -> Result<()> {
    let input = &refusal.request;
    ensure!(
        journal.room(&input.room)?.holds(input.at),
        "Refused attempt {} was not made on the step people saw.",
        journal.refusals.len() + 1
    );
    journal.keep(app, refusal)
}

/// Bring back a step that is no longer in memory, for one request.
fn reach(db: &Connection, app: &App, journal: &mut Journal, room: &str, at: usize) -> Result<()> {
    fetch(db, app, journal, room, at, None)
}

/// The same, for something that is not worth waiting for after `until`.
fn fetch(
    db: &Connection,
    app: &App,
    journal: &mut Journal,
    room: &str,
    at: usize,
    until: Option<std::time::Instant>,
) -> Result<()> {
    let Ok(own) = journal.room(room) else {
        return Ok(());
    };
    if at > own.revision() || journal.holding(room, at)?.holds(at) {
        return Ok(());
    }
    if let Some(found) = again(db, app, journal, room, at..=at, until)? {
        // The ones before stay for one more time. A page that looks something up
        // doesn't take them from somebody who goes back step by step.
        journal.older.truncate(1);
        journal.older.insert(0, (room.to_owned(), found));
    }
    Ok(())
}

/// Make some steps of a room again, from a saved standing or from the start.
/// None if that takes too long.
fn again(
    db: &Connection,
    app: &App,
    journal: &Journal,
    room: &str,
    steps: std::ops::RangeInclusive<usize>,
    until: Option<std::time::Instant>,
) -> Result<Option<Room>> {
    let (first, last) = steps.into_inner();
    // A fork's earlier steps belong to the room it came from.
    let mut name = room;
    let mut own = journal.room(name)?;
    while let Some(from) = own.from.as_ref().filter(|from| last <= from.at) {
        name = &from.room;
        own = journal.room(name)?;
    }
    let eras = Eras::of(journal);
    let at = |journal: &Journal| journal.rooms.get(name).map(Room::revision);
    let there = |journal: &Journal| at(journal).is_some_and(|at| at >= last);
    let mut past = eras.begin(db, app, |steps| {
        steps.get(name).is_none_or(|step| *step <= first)
    })?;
    let (begun, from) = (std::time::Instant::now(), at(&past).unwrap_or(0));
    // The rest takes as long as the first few did, for each step. So nobody
    // waits for what won't be there in time.
    let late = |journal: &Journal| {
        let done = at(journal).unwrap_or(0).saturating_sub(from);
        let left = last.saturating_sub(from + done);
        let rest = if done < 3 {
            0.0
        } else {
            left as f64 / done as f64
        };
        let end = std::time::Instant::now() + begun.elapsed().mul_f64(rest);
        until.is_some_and(|until| end > until)
    };
    if !there(&past) {
        eras.play(db, app, &mut past, |_, journal| {
            Ok(!there(journal) && !late(journal))
        })?;
    }
    if !there(&past) && late(&past) {
        return Ok(None);
    }
    Ok(Some(past.rooms.remove(name).context("Missing room")?))
}

/// Find out what stood with the buttons of steps that an earlier version saved
/// without it. If that takes too long, the page goes without.
fn remind(db: &Connection, app: &App, journal: &mut Journal, room: &str, at: Option<usize>) {
    let Ok(own) = journal.room(room) else { return };
    let at = at.unwrap_or(own.revision());
    let held = journal.holding(room, at).ok();
    let Some(steps) = held.and_then(|held| held.untold(at)) else {
        return;
    };
    let until = Some(std::time::Instant::now() + LOOK);
    let found = again(db, app, journal, room, steps, until).ok().flatten();
    let own = journal.rooms.get_mut(room).filter(|own| own.holds(at));
    let mut older = journal.older.iter_mut();
    let older = older.find_map(|(name, held)| (name == room && held.holds(at)).then_some(held));
    if let Some(held) = own.or(older) {
        held.learn(found.as_ref());
    }
}

/// Find the receipt of a request that is no longer in memory. A client can
/// repeat one after losing the first reply.
fn recall(
    db: &Connection,
    app: &App,
    journal: &mut Journal,
    actor: &Actor,
    id: &str,
    unmade: bool,
) -> Result<()> {
    journal.recalled = None;
    let key = (actor.id.clone(), id.to_owned());
    if journal.dropped == 0 {
        return Ok(());
    }
    if let Some(index) = journal.ids.get(&key) {
        // An update is a step without a decision, so the step can be gone
        // when the decision is not.
        let input = &journal.events[index - journal.dropped].request;
        let (room, at) = (input.target().to_owned(), input.at + 1);
        return reach(db, app, journal, &room, at);
    }
    if unmade {
        return Ok(());
    }
    let found: Option<String> = db
        .prepare_cached(
            "SELECT event FROM turns WHERE json_extract(event,'$.actor.id')=?1
             AND json_extract(event,'$.request.id')=?2 AND seq<=?3",
        )?
        .query_row(params![key.0, key.1, journal.dropped], |row| row.get(0))
        .optional()?;
    if let Some(text) = found {
        let event: Event = serde_json::from_str(&text)?;
        let room = event.request.target().to_owned();
        reach(db, app, journal, &room, event.request.at + 1)?;
        if matches!(event.request.action, Operation::Call { .. }) {
            // What it said and gave back comes from the rows before it.
            reach(db, app, journal, &room, event.request.at)?;
        }
        journal.recalled = Some(event);
    }
    Ok(())
}

/// A later version can do more, and this one can't guess what it meant.
fn unreadable(seq: usize, error: serde_json::Error) -> anyhow::Error {
    let newer = error.to_string().starts_with("unknown ");
    let error = anyhow::Error::from(error).context(format!("Invalid session event {seq}"));
    if newer {
        return error.context(
            "This was last used with a newer version, which can do more than this one. Open it with that version. Nothing was changed",
        );
    }
    error
}

fn stored(row: &rusqlite::Row) -> Result<Event> {
    let seq: usize = row.get(0)?;
    let event: Event =
        serde_json::from_str(row.get_ref(1)?.as_str()?).map_err(|error| unreadable(seq, error))?;
    ensure!(event.seq == seq, "Event sequence mismatch at {seq}");
    Ok(event)
}

/// How many bytes of decisions to look ahead.
const WIDEST: usize = 8 << 20;

/// Restore stored events up to and including `through`. False if `each`
/// wanted no more.
fn append(
    db: &Connection,
    app: &App,
    journal: &mut Journal,
    through: usize,
    mut each: impl FnMut(&App, &mut Journal) -> Result<bool>,
) -> Result<bool> {
    let mut statement =
        db.prepare_cached("SELECT seq,event FROM turns WHERE seq>?1 AND seq<=?2 ORDER BY seq")?;
    let mut rows = statement.query([journal.len(), through])?;
    let (mut next, mut sight) = (VecDeque::new(), ahead::Sight::default());
    loop {
        if sight.ready == 0 {
            // One that can't be read is a mistake only once those before it
            // are made.
            let mut size = 0;
            while next.len() < sight.far && size < WIDEST && next.back().is_none_or(Result::is_ok) {
                match rows.next() {
                    Ok(Some(row)) => {
                        size += row.get_ref(1)?.as_bytes().map_or(0, <[u8]>::len);
                        next.push_back(stored(row));
                    }
                    Ok(None) => break,
                    Err(error) => next.push_back(Err(error.into())),
                }
            }
            app.ahead(journal, next.iter().flatten(), &mut sight);
        }
        let Some(event) = next.pop_front() else { break };
        let event = event?;
        sight.ready = sight.ready.saturating_sub(1);
        let input = &event.request;
        if let Some(at) = input.earlier() {
            reach(db, app, journal, &input.room, at)?;
        }
        journal.restore(app, &event)?;
        if !each(app, journal)? {
            return Ok(false);
        }
    }
    ensure!(journal.len() == through, "Session journal is incomplete.");
    Ok(true)
}

/// What a host left open during an upgrade tells everyone.
pub const MOVED: &str =
    "This session moved to another version of the app. Restart its host to continue.";

/// A host keeps the program it started with. After an upgrade somewhere else
/// it can no longer read or write, and trying again will not help.
fn still_running(db: &Connection, app: &App, journal: &Journal) -> Result<()> {
    let fingerprint: String = db
        .prepare_cached("SELECT fingerprint FROM session WHERE id=1")?
        .query_row([], |row| row.get(0))?;
    let versions: usize = if has_table(db, "versions")? {
        db.prepare_cached("SELECT COUNT(*) FROM versions")?
            .query_row([], |row| row.get(0))?
    } else {
        0
    };
    let known = match journal.upgrades.len() {
        0 => 0,
        upgrades => upgrades + 1,
    };
    if fingerprint != app.fingerprint || versions != known {
        return Err(problem(409, "session_upgraded", MOVED));
    }
    Ok(())
}

fn sync(db: &Connection, app: &App, journal: &mut Journal) -> Result<()> {
    still_running(db, app, journal)?;
    let (head, digest, tail): (usize, String, usize) = db
        .prepare_cached(
            "SELECT head,digest,
          (SELECT IFNULL(MAX(seq),0) FROM turns) FROM session WHERE id=1",
        )?
        .query_row([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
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
        append(db, app, journal, head, |_, _| Ok(true))?;
    }
    ensure!(
        head == journal.len() && *journal.last_hash(app) == digest,
        "Session journal is incomplete."
    );
    sync_refusals(db, app, journal)
}

/// Every program a session has run. `last` is the current one.
fn images(db: &Connection, last: Image) -> Result<Vec<Image>> {
    if !has_table(db, "versions")? {
        return Ok(vec![last]);
    }
    db.prepare("SELECT image FROM versions ORDER BY n")?
        .query_map([], |row| row.get::<_, String>(0))?
        .map(|text| Ok(serde_json::from_str(&text?)?))
        .collect()
}

/// Verifies a session from its file. Replaying only what a host has in memory
/// would miss damaged or missing decisions on disk.
pub struct Check {
    path: std::path::PathBuf,
    fingerprint: String,
}

impl Check {
    pub fn run(&self) -> Result<Reply> {
        let db = aside(&self.path)?;
        let app = stored_image(&db)?.compile()?;
        if app.fingerprint != self.fingerprint {
            return Ok(Reply::problem(problem(409, "session_upgraded", MOVED)));
        }
        Ok(Reply::ok(audit(&db, &app)?.report(&app)))
    }
}

impl Database {
    pub fn read_image(path: &Path) -> Result<Image> {
        stored_image(&look(path)?)
    }

    /// A consistent copy of the whole file, also while a host has it open.
    pub fn copy(path: &Path, to: &Path) -> Result<()> {
        let to = to.to_str().context("Use a plain path.")?;
        look(path)?.execute("VACUUM INTO ?1", [to])?;
        Ok(())
    }

    /// A session that somebody only looks around in. It is in memory, so nothing
    /// of it stays anywhere, however this ends. It begins with what `log` has.
    /// The drills don't run, so a page opens while one of them fails.
    pub fn aside(image: Image, log: Option<&Journal>) -> Result<(Self, PathBuf)> {
        let place = nowhere();
        let app = passed(&image)?;
        let mut opened = Self::with(&place, image, app)?;
        if let Some(log) = log {
            opened.fill(log)?;
            opened.refresh()?;
        }
        Ok((opened, place))
    }

    /// The same with everything that is in a file now, which stays as it is.
    pub fn aside_of(path: &Path) -> Result<(Self, PathBuf)> {
        let place = nowhere();
        // It is gone as soon as nobody has it open.
        let _open = Connection::open(&place)?;
        Self::copy(path, &place)?;
        Ok((Self::beside(&place)?, place))
    }

    /// Write a session from memory to a new file, which only its owner can read.
    pub fn keep(place: &Path, to: &Path) -> Result<()> {
        let named = || format!("Cannot write {}", to.display());
        private(to).with_context(named)?;
        // A file goes to where the first database of a connection is, which has
        // to be the disk.
        let db = Connection::open_in_memory()?;
        db.execute("ATTACH ?1 AS aside", [place.to_str()])?;
        let to = to.to_str().context("Use a plain path.")?;
        db.execute("VACUUM aside INTO ?1", [to])
            .with_context(named)?;
        Ok(())
    }

    /// The person who did something in the main room last.
    pub fn regular(&self) -> Result<Option<String>> {
        Ok(self.journal.room("main")?.regular().map(str::to_owned))
    }

    /// Whether each person has a page of their own.
    pub fn personal(&self) -> bool {
        self.app.program.uses_me
    }

    /// People that the code or the rows name, for an app that asks who is there.
    pub fn known(&self) -> Result<Vec<String>> {
        let room = self.journal.room("main")?;
        let step = room.snapshot(room.revision())?;
        Ok(self.app.known(&step.state))
    }

    /// Once more, for somebody else who looks at it.
    pub fn beside(place: &Path) -> Result<Self> {
        let image = Self::read_image(place)?;
        let app = passed(&image)?;
        Self::with(place, image, app)
    }

    /// The decisions and the programs alone. The disk may only have lost what
    /// can be worked out again, or what a copy doesn't take along.
    pub fn rescue(path: &Path, to: &Path) -> Result<()> {
        let old = look(path)?;
        let old = old.unchecked_transaction()?;
        let mut new = Connection::open(to)?;
        let new = new.transaction()?;
        let mut tables = old.prepare("SELECT name,sql FROM sqlite_schema WHERE type='table'")?;
        let mut tables = tables.query([])?;
        while let Some(table) = tables.next()? {
            let (name, sql): (String, String) = (table.get(0)?, table.get(1)?);
            if name == "standings" || OWN.contains(&name.as_str()) {
                continue;
            }
            new.execute_batch(&sql)?;
            pour(&old, &name, &new)?;
        }
        Ok(new.commit()?)
    }

    /// Wait until the disk itself has each decision. macOS otherwise says so
    /// while a decision can still be lost with the power.
    pub fn wait_for_disk(&self) -> Result<()> {
        Ok(self.db.pragma_update(None, "fullfsync", "ON")?)
    }

    pub fn open(path: &Path, image: Image) -> Result<Self> {
        let app = image.compile()?;
        Self::with(path, image, app)
    }

    fn with(path: &Path, image: Image, app: App) -> Result<Self> {
        let mut db = Connection::open(path)?;
        db.busy_timeout(OPENING)?;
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
        let (saved, kept): (String, String) = tx.query_row(
            "SELECT fingerprint,image FROM session WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        ensure!(
            saved == app.fingerprint,
            "{0} began with another version of the program, its seed or its grants. Move it to this one with `frag upgrade {0} --if-safe`, which keeps its rows. Or open it as it was with --app {0}, or start a new one with another --db.",
            path.display()
        );
        // Two customers can run equal rules. The name still says whose it is.
        let kept: Image = serde_json::from_str(&kept)?;
        let name = |image: &Image| image.tenant.as_ref().map(|tenant| tenant.name.clone());
        ensure!(
            name(&kept) == name(&image),
            "This session runs {}. Reopen it with --app {}.",
            name(&kept).map_or("the standard app".into(), |name| format!(
                "{name}'s version"
            )),
            path.display()
        );
        let started = std::time::Instant::now();
        let journal = load(&tx, &app)?;
        let slow = started.elapsed() > TEDIOUS;
        tx.commit()?;
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        let mut opened = Self {
            db,
            app,
            journal,
            saved: (0, 0, 0),
            torn: false,
            blind: false,
        };
        // Opening still works if this cannot be saved.
        let _ = opened.settle(if slow { 1 } else { archive::KEEP });
        Ok(opened)
    }

    /// Begin a session in a package. Its maker saw the drills pass with this
    /// same Frag, and nobody should wait for them to start.
    pub fn begin(path: &Path, image: Image, released: u64) -> Result<Self> {
        let app = passed(&image)?;
        let opened = Self::with(path, image, app)?;
        // Without it they only run again.
        let _ = opened.drilled(released);
        Ok(opened)
    }

    /// Open what is there. A newer copy of the app can move it on at any time.
    pub fn reopen(path: &Path) -> Result<Self> {
        Self::again(path, None)
    }

    /// The same for the package with this number. Once the drills passed in it,
    /// they can't say anything new, and somebody waits for their app.
    pub fn reopen_in(path: &Path, released: u64) -> Result<Self> {
        Self::again(path, Some(released))
    }

    fn again(path: &Path, package: Option<u64>) -> Result<Self> {
        loop {
            let db = look(path)?;
            let tx = db.unchecked_transaction()?;
            let image = stored_image(&tx)?;
            let known = package.is_some_and(|package| drilled(&tx, package).unwrap_or(false));
            tx.finish()?;
            let app = if known {
                passed(&image)
            } else {
                image.compile()
            };
            match app.and_then(|app| Self::with(path, image.clone(), app)) {
                Err(_) if Self::read_image(path)? != image => {}
                Ok(opened) => {
                    if let Some(package) = package.filter(|_| !known) {
                        // Without it they only run again.
                        let _ = opened.drilled(package);
                    }
                    return Ok(opened);
                }
                failed => return failed,
            }
        }
    }

    fn drilled(&self, package: u64) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        tx.execute_batch(&format!("{DRILLED}; DELETE FROM drilled"))?;
        let row = params![package, self.app.fingerprint];
        tx.execute("INSERT INTO drilled VALUES(?1,?2)", row)?;
        Ok(tx.commit()?)
    }

    /// The programs a session has run, oldest first. The last is current.
    pub fn versions(path: &Path) -> Result<Vec<Image>> {
        let db = look(path)?;
        let tx = db.unchecked_transaction()?;
        let image = stored_image(&tx)?;
        let app = image.compile()?;
        let eras = Eras::read(&tx, &app)?;
        let mut found = images(&tx, image)?;
        for (n, image) in found.iter_mut().enumerate() {
            if let Some((read, _)) = reread(&tx, n, image.clone(), eras.program(n, &app))? {
                *image = read;
            }
        }
        Ok(found)
    }

    pub fn verify(path: &Path) -> Result<Value> {
        let db = aside(path)?;
        let app = stored_image(&db)?.compile()?;
        let journal = audit(&db, &app)?;
        Ok(journal.report(&app))
    }

    /// Check a file that takes everything along. It is whole, each decision is
    /// there and can be read, and they end at the rows that an app shows when
    /// it opens. Only `verify` makes all of them again.
    pub fn whole(path: &Path) -> Result<()> {
        let db = look(path)?;
        let state: String = db.query_row("PRAGMA integrity_check(1)", [], |row| row.get(0))?;
        ensure!(state == "ok", "{state}");
        let app = stored_image(&db)?.compile()?;
        let mut all = db.prepare("SELECT seq,event FROM turns ORDER BY seq")?;
        let mut rows = all.query([])?;
        let mut asked = std::collections::HashSet::new();
        while let Some(row) = rows.next()? {
            let Event {
                seq,
                actor,
                request,
                ..
            } = stored(row)?;
            let next = seq == asked.len() + 1 && asked.insert((actor.id, request.id));
            ensure!(next, "Session journal is incomplete.");
        }
        load(&db, &app).map(drop)
    }

    /// About how many bytes the decisions and the saved standings come to once
    /// they are packed. One decision in sixteen says enough, and doesn't take
    /// as long as to pack them all.
    pub fn packed(path: &Path, pack: impl Fn(&[u8]) -> usize) -> Result<usize> {
        const SAMPLE: usize = 16;
        let db = look(path)?;
        let mut some = db.prepare(
            "WITH RECURSIVE some(seq) AS (SELECT 1 UNION ALL
                SELECT seq+?1 FROM some WHERE seq<(SELECT head FROM session))
             SELECT event FROM some JOIN turns USING(seq)",
        )?;
        let mut rows = some.query([SAMPLE])?;
        let (mut size, mut part) = (0, vec![]);
        while let Some(row) = rows.next()? {
            part.extend_from_slice(row.get_ref(0)?.as_str()?.as_bytes());
            if part.len() > 1 << 20 {
                size += pack(&std::mem::take(&mut part));
            }
        }
        size = (size + pack(&part)) * SAMPLE;
        if has_table(&db, "standings")? {
            let query = "SELECT IFNULL(SUM(length(data)),0) FROM standings";
            size += db.query_row(query, [], |row| row.get::<_, usize>(0))?;
        }
        Ok(size)
    }

    /// Something to verify this session with while people go on using it.
    pub fn check(&self) -> Option<Check> {
        let path = self.db.path().filter(|path| !path.is_empty())?;
        Some(Check {
            path: path.into(),
            fingerprint: self.app.fingerprint.clone(),
        })
    }

    /// Export only a verified prefix. The deployment host must recheck it
    /// before seeding a new durable object. Credentials are never included.
    pub fn export(path: &Path) -> Result<(Image, Vec<Event>)> {
        let (image, _, journal) = Self::recover(path)?;
        journal.single_version()?;
        ensure!(
            journal.len() < MAX_EVENTS && journal.bytes < MAX_LOG_BYTES,
            "This session has {} decisions. A Worker or Postgres host has room for {MAX_EVENTS}, and 8 MiB. Keep it on SQLite.",
            journal.len()
        );
        Ok((image, journal.events))
    }

    pub(super) fn recover(path: &Path) -> Result<(Image, App, Journal)> {
        let (mut versions, app, journal) = Self::history(path)?;
        let image = versions.pop().context("This session has no program.")?;
        Ok((image, app, journal))
    }

    /// Every program the session has run, the last one ready to use, and the
    /// verified journal. All of it from the same moment.
    pub(super) fn history(path: &Path) -> Result<(Vec<Image>, App, Journal)> {
        let db = aside(path)?;
        let image = stored_image(&db)?;
        let app = image.compile()?;
        let journal = load_all(&db, &app)?;
        Ok((images(&db, image)?, app, journal))
    }

    /// The same with only the latest steps, which is quicker for a long one.
    pub(super) fn latest(path: &Path) -> Result<(Vec<Image>, App, Journal)> {
        let db = look(path)?;
        let tx = db.unchecked_transaction()?;
        let image = stored_image(&tx)?;
        let app = image.compile()?;
        let journal = load(&tx, &app)?;
        Ok((images(&tx, image)?, app, journal))
    }

    /// Everything that was tried and turned away, oldest first.
    pub fn attempts(path: &Path) -> Result<Value> {
        let db = look(path)?;
        let tx = db.unchecked_transaction()?;
        let app = stored_image(&tx)?.compile()?;
        let mut journal = load(&tx, &app)?;
        tx.finish()?;
        // One pass finds what earlier versions didn't keep about them.
        let bare = |item: &&refusals::Refusal| item.label.is_empty();
        if let Some(last) = journal.refusals.iter().rfind(bare) {
            let last = last.after;
            let eras = Eras::of(&journal);
            let mut past = Journal::new(eras.program(0, &app));
            past.refusals = std::mem::take(&mut journal.refusals);
            let mut next = 0;
            eras.play(&aside(path)?, &app, &mut past, |running, past| {
                // The step it was made on exists by the next decision.
                while (past.refusals.get(next)).is_some_and(|item| item.after < past.len()) {
                    past.describe(running, next);
                    next += 1;
                }
                past.trim();
                Ok(past.len() <= last)
            })?;
            for index in next..past.refusals.len() {
                past.describe(&app, index);
            }
            journal = past;
        }
        let attempts = journal.refusals.iter().enumerate();
        let listed: Vec<_> = attempts
            .map(|(index, item)| {
                json!({"number":index + 1,"room":item.request.room,"at":item.request.at,
                    "label":item.label,"error":item.reason,
                    "fault":item.code == refusals::FAULT})
            })
            .collect();
        Ok(json!(listed))
    }

    /// Move a session to the release it was opened with. Its rows never depend
    /// on whether that works: if they do not fit, it stays on the version it
    /// has and its maker can be told why. Nothing is rehearsed, so use
    /// `upgrade` to see first what a release would change. `maker` is where the
    /// app sends what fails. It tells two apps of the same name apart.
    pub fn bring_up(
        path: &Path,
        image: &Image,
        plan: &Plan,
        released: u64,
        maker: Option<&str>,
    ) -> Result<Moved> {
        let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.busy_timeout(OPENING)?;
        db.pragma_update(None, "synchronous", "FULL")?;
        // Somebody can open the app twice, or still have the old one open.
        // Whoever comes second waits here, and then finds it done.
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS releases(released INTEGER PRIMARY KEY);
             CREATE TABLE IF NOT EXISTS makers(maker TEXT PRIMARY KEY);
             CREATE TABLE IF NOT EXISTS install(id TEXT NOT NULL);
             INSERT INTO install SELECT lower(hex(randomblob(16)))
               WHERE NOT EXISTS(SELECT 1 FROM install)",
        )?;
        let last: Option<u64> =
            tx.query_row("SELECT MAX(released) FROM releases", [], |row| row.get(0))?;
        let ours = tx
            .prepare("SELECT 1 FROM makers WHERE maker=?1")?
            .exists([maker])?;
        // Somebody can still open an older copy of the app.
        let tried = if last.is_some_and(|last| released <= last) {
            // One that sends nothing can't tell the wrong maker anything.
            once_own(&tx, image, ours || maker.is_none())?;
            Tried::Done(Moved::Same)
        } else {
            let tried = Self::advance(&tx, image, plan, ours)?;
            if matches!(tried, Tried::Done(Moved::Same | Moved::Updated)) {
                tx.execute("INSERT OR IGNORE INTO releases VALUES(?1)", [released])?;
            }
            tried
        };
        if matches!(tried, Tried::Done(Moved::Same | Moved::Updated)) {
            let query = "INSERT OR IGNORE INTO makers SELECT ?1 WHERE ?1 IS NOT NULL";
            tx.execute(query, [maker])?;
        }
        tx.commit()?;
        let (to, rooms) = match tried {
            Tried::Done(moved) => return Ok(moved),
            Tried::Stuck(to, rooms) => (to, rooms),
        };
        for rows in rooms {
            let report = report::Report::new(&to, image.clone(), &rows, None, vec![], false);
            if let Ok(report) = report {
                return Ok(Moved::Kept {
                    why: format!("The new page cannot open these rows. {}", report.error),
                    report: Some(Box::new(report)),
                });
            }
        }
        Ok(Moved::Kept {
            why: "The new page cannot open these rows.".into(),
            report: None,
        })
    }

    fn advance(tx: &Connection, image: &Image, plan: &Plan, ours: bool) -> Result<Tried> {
        let kept = |why: String| Ok(Tried::Done(Moved::Kept { why, report: None }));
        let old = stored_image(tx)?;
        if old.source == image.source && old.grants == image.grants && old.tenant == image.tenant {
            reads(tx, &old, &image.source)?;
            return Ok(Tried::Done(Moved::Same));
        }
        let from = old.compile()?;
        let to = image.compile()?;
        if old.tenant == image.tenant && alike(&from, &to) {
            reads(tx, &old, &image.source)?;
            return Ok(Tried::Done(Moved::Same));
        }
        let mut journal = load(tx, &from)?;
        let number = (!plan.earlier.is_empty()).then_some(plan.earlier.len() + 1);
        // This names tables and columns, never what is in them.
        let plan = plan.needed(&from, &to);
        let drops = plan.as_ref().map(|plan| plan.drops.clone());
        own(&from.program, &to.program, &drops.unwrap_or_default(), ours)?;
        let plan = plan.and_then(|plan| {
            plan.check(&from.program, &to.program)?;
            Ok(plan)
        });
        let plan = &match plan {
            Ok(plan) => plan,
            Err(error) => return kept(format!("{error:#}")),
        };
        let before = journal.last_hash(&from).clone();
        let link = upgrade::Upgrade {
            after: journal.len(),
            by: upgrade::PACKAGE.into(),
            fills: plan.fills.clone(),
            drops: plan.drops.clone(),
            images: Some(digest(&(&old, image))?),
            returns: None,
            digest: String::new(),
            clock: (to.program.uses_clock.then(|| Clock::local(None))).transpose()?,
            number,
        };
        let from = Arc::new(from);
        if journal.upgrade(from.clone(), &to, &link, true).is_err() {
            let mut moved = vec![];
            for room in journal.rooms.values() {
                let last = room.snapshot(room.revision())?;
                match upgrade::migrate(&from, &to, plan, &last.state, None) {
                    Ok(rows) => {
                        let mut rows = rows.at(link.clock.clone()).by(to.who(YOU));
                        rows.limited = true;
                        moved.push(rows);
                    }
                    Err(error) => {
                        return kept(match error.downcast_ref::<upgrade::Misfit>() {
                            Some(misfit) => misfit.plain.clone(),
                            None => "Some rows do not fit the new tables.".into(),
                        });
                    }
                }
            }
            return Ok(Tried::Stuck(to.into(), moved));
        }
        Self::switch(tx, &old, image, &to, &journal, &before)?;
        Ok(Tried::Done(Moved::Updated))
    }

    /// Make a copy ready for somebody else. What its owner tried and could not
    /// do is not for others to finish, or to send to the app's maker.
    /// The mark tells this copy from others.
    pub fn hand_over(path: &Path, mark: Option<&str>) -> Result<()> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        for table in OWN {
            db.execute_batch(&format!("DROP TABLE IF EXISTS {table}"))?;
        }
        if let Some(mark) = mark {
            db.execute_batch("CREATE TABLE copied(mark TEXT NOT NULL)")?;
            db.execute("INSERT INTO copied VALUES(?1)", [mark])?;
        }
        Ok(db.execute_batch("VACUUM")?)
    }

    /// Which copy these rows arrived in, if they came that way. A damaged file
    /// can't say so, and then a copy is what somebody opens to go on.
    pub fn copied(path: &Path) -> Result<Option<String>> {
        let read = || -> Result<Option<String>> {
            let db = look(path)?;
            if !has_table(&db, "copied")? {
                return Ok(None);
            }
            let query = "SELECT mark FROM copied";
            Ok(Some(db.query_row(query, [], |row| row.get(0))?))
        };
        match read() {
            Err(error) if damaged(&error) => Ok(None),
            Err(error) if failed(&error) == Some(rusqlite::ErrorCode::NotADatabase) => Ok(None),
            found => found,
        }
    }

    /// Failures of the app itself that nobody sent yet, from one number on.
    pub fn unreported(path: &Path, from: usize, limit: usize) -> Result<Vec<usize>> {
        let db = look(path)?;
        if !has_table(&db, "refusals")? {
            return Ok(vec![]);
        }
        let sent = if has_table(&db, "reported")? {
            "SELECT n FROM reported"
        } else {
            "SELECT 0"
        };
        let query = format!(
            "SELECT n FROM refusals WHERE json_extract(refusal,'$.code')=?1
             AND n>=?2 AND n NOT IN ({sent}) ORDER BY n LIMIT ?3"
        );
        let mut statement = db.prepare(&query)?;
        let keys = params![refusals::FAULT, from, limit];
        let found = statement.query_map(keys, |row| row.get(0))?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// The same for one failure each time, and different for every other.
    pub fn report_key(path: &Path, number: usize) -> Result<String> {
        let db = look(path)?;
        let query = "SELECT refusal,json_extract(refusal,'$.after') FROM refusals WHERE n=?1";
        let (refusal, after): (String, usize) =
            db.query_row(query, [number], |row| Ok((row.get(0)?, row.get(1)?)))?;
        // The first decision comes later, and the key must not change then.
        let whose = if after > 0 || has_table(&db, "install")? {
            whose(&db)?
        } else {
            None
        };
        Ok(digest(&(number, refusal, whose))?[..32].to_owned())
    }

    /// The same for one release that does not fit this session.
    pub fn held_key(path: &Path, released: u64) -> Result<String> {
        let db = look(path)?;
        Ok(digest(&("held", released, whose(&db)?))?[..32].to_owned())
    }

    pub fn reported(path: &Path, number: usize, key: &str) -> Result<()> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS reported(n INTEGER PRIMARY KEY, key TEXT NOT NULL)",
        )?;
        db.execute(
            "INSERT OR IGNORE INTO reported VALUES(?1,?2)",
            params![number, key],
        )?;
        Ok(())
    }

    /// What the app's maker needs to see one attempt fail. The first is 1.
    pub fn report(path: &Path, number: usize, text: bool) -> Result<report::Report> {
        Self::at_attempt(path, number, |journal, app, image, before| {
            journal.report_on(app, image, number, before, text)
        })
    }

    /// What failed and where, for an attempt that no report can be made of.
    pub fn failure(path: &Path, number: usize) -> Result<Value> {
        Self::at_attempt(path, number, |journal, app, _, _| {
            journal.failure(app, number)
        })
    }

    fn at_attempt<T>(
        path: &Path,
        number: usize,
        work: impl FnOnce(&Journal, &App, Image, &[Event]) -> Result<T>,
    ) -> Result<T> {
        let db = look(path)?;
        let tx = db.unchecked_transaction()?;
        let mut image = stored_image(&tx)?;
        let mut app = image.compile()?;
        let mut journal = load(&tx, &app)?;
        let input = &journal.attempt(number)?.request;
        let (room, at) = (input.room.clone(), input.at);
        reach(&tx, &app, &mut journal, &room, at)?;
        let era = journal.holding(&room, at)?.snapshot(at)?.era;
        if era < journal.past.len() {
            let query = "SELECT image FROM versions WHERE n=?1";
            let text: String = tx.query_row(query, [era], |row| row.get(0))?;
            image = serde_json::from_str(&text)?;
        }
        let ran = journal.past.get(era).map_or(&app, AsRef::as_ref);
        if let Some((read, program)) = reread(&tx, era, image.clone(), ran)? {
            image = read;
            match journal.past.get_mut(era) {
                Some(past) => *past = Arc::new(program),
                None => app = program,
            }
        }
        let after = journal.attempt(number)?.after;
        let before = lately(&tx, &room, after)?;
        // Looking for rows to leave out takes a while. Nobody waits for it.
        tx.finish()?;
        work(&journal, &app, image, &before)
    }

    /// Write a new, private, portable session. The caller supplies a trusted
    /// program image. Replay the journal against it before creating the file.
    pub fn snapshot(path: &Path, image: Image, log: &Journal) -> Result<Value> {
        log.single_version()?;
        log.verify(&image.compile()?)?;
        private(path).context("Choose a new private snapshot file.")?;
        Self::open(path, image)?.fill(log)?;
        Self::verify(path)
    }

    /// Write all of a journal into a session where nothing happened yet.
    fn fill(&mut self, log: &Journal) -> Result<()> {
        let tx = self.db.transaction()?;
        for event in &log.events {
            tx.execute(
                "INSERT INTO turns(seq,event) VALUES(?1,?2)",
                params![event.seq, serde_json::to_string(event)?],
            )?;
        }
        tx.execute(
            "UPDATE session SET head=?1,digest=?2 WHERE id=1",
            params![log.len(), log.last_hash(&self.app)],
        )?;
        if !log.refusals.is_empty() {
            tx.execute_batch(REFUSALS)?;
        }
        for (index, refusal) in log.refusals.iter().enumerate() {
            tx.execute(
                "INSERT INTO refusals VALUES(?1,?2)",
                params![index + 1, serde_json::to_string(refusal)?],
            )?;
        }
        Ok(tx.commit()?)
    }

    /// The one it runs now. That can be an older one than somebody has.
    pub fn program(&self) -> &Program {
        &self.app.program
    }

    /// What the page of the main room has to tell this person.
    pub fn notices(&self, who: &Actor, clock: &Clock) -> Result<Notices> {
        self.journal.notices(&self.app, who, clock)
    }

    /// What waits for a model or a service.
    pub fn asked(&self) -> Vec<Asked> {
        self.journal.asked(&self.app)
    }

    /// The last verified commit. A failed or deduplicated change never advances it.
    pub fn cursor(&self) -> usize {
        self.journal.cursor()
    }

    /// Catch up with other hosts sharing this file without rendering a participant's view.
    pub fn refresh(&mut self) -> Result<()> {
        let tx = self.db.transaction()?;
        sync(&tx, &self.app, &mut self.journal)?;
        self.journal.trim();
        Ok(())
    }

    /// Switch programs in one transaction. `before` is the digest the caller
    /// read and rehearsed, so a decision made since then stops the switch.
    pub(super) fn commit_upgrade(
        path: &Path,
        old: &Image,
        new: &Image,
        app: &App,
        journal: &Journal,
        before: &str,
    ) -> Result<()> {
        let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        db.pragma_update(None, "synchronous", "FULL")?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        Self::switch(&tx, old, new, app, journal, before)?;
        Ok(tx.commit()?)
    }

    fn switch(
        tx: &Connection,
        old: &Image,
        new: &Image,
        app: &App,
        journal: &Journal,
        before: &str,
    ) -> Result<()> {
        let upgrade = journal.upgrades.last().context("Missing upgrade")?;
        let from = journal.past.last().context("Missing earlier program")?;
        let count = tx.execute(
            "UPDATE session SET fingerprint=?1,image=?2,digest=?3
             WHERE id=1 AND fingerprint=?4 AND head=?5 AND digest=?6",
            params![
                app.fingerprint,
                serde_json::to_string(new)?,
                upgrade.digest,
                from.fingerprint,
                journal.len(),
                before
            ],
        )?;
        ensure!(
            count == 1,
            "Someone changed the session during the upgrade. Preview the upgrade again."
        );
        let refused = if has_table(tx, "refusals")? {
            tx.query_row("SELECT COUNT(*) FROM refusals", [], |row| row.get(0))?
        } else {
            0_usize
        };
        ensure!(
            refused == journal.refusals.len(),
            "Someone tried something during the upgrade. Preview the upgrade again."
        );
        tx.execute_batch(VERSIONS)?;
        if journal.upgrades.len() == 1 {
            tx.execute(
                "INSERT INTO versions VALUES(0,?1,NULL)",
                [serde_json::to_string(old)?],
            )?;
        }
        tx.execute(
            "INSERT INTO versions VALUES(?1,?2,?3)",
            params![
                journal.upgrades.len(),
                serde_json::to_string(new)?,
                serde_json::to_string(upgrade)?
            ],
        )?;
        if let Some(number) = upgrade.number {
            tx.execute_batch(NUMBERS)?;
            tx.execute(
                "INSERT INTO numbers VALUES(?1,?2)",
                [journal.upgrades.len(), number],
            )?;
        }
        Ok(())
    }

    /// Keep somebody's answer that they don't want to finish something.
    fn dismiss(&self, actor: &Actor, number: usize) -> Result<Reply> {
        let own = self.journal.attempt(number);
        if own.is_ok_and(|item| item.actor == *actor) {
            self.db
                .execute_batch("CREATE TABLE IF NOT EXISTS dismissed(n INTEGER PRIMARY KEY)")?;
            let add = "INSERT OR IGNORE INTO dismissed VALUES(?1)";
            self.db.execute(add, [number])?;
        }
        Ok(Reply::ok(json!({"dismissed":number})))
    }

    pub fn max_request(&self) -> usize {
        self.app.max_request()
    }

    /// Whether the program ever asks what time it is.
    pub fn uses_clock(&self) -> bool {
        self.app.program.uses_clock
    }

    /// Say when the next request is, as [`Journal::at`] does.
    pub fn at(&mut self, clock: Clock) -> &mut Self {
        self.journal.at(Some(clock));
        self
    }

    pub fn dispatch(&mut self, actor: &Actor, input: Request) -> Result<Reply> {
        let moment = self.journal.moment.clone();
        let again = input.clone();
        let reply = self.answer(actor, input);
        if !std::mem::take(&mut self.torn) {
            return reply;
        }
        self.blind = self.renew().is_err();
        self.journal.moment = moment;
        let reply = self.answer(actor, again);
        (self.torn, self.blind) = (false, false);
        reply
    }

    /// The lookup of requests only saves time, but every decision goes through
    /// it. So if the disk damaged something, leave it behind and make another.
    fn renew(&self) -> Result<()> {
        self.db.flush_prepared_statement_cache();
        self.db.pragma_update(None, "writable_schema", "ON")?;
        // To drop it in the usual way means reading it.
        let gone = self
            .db
            .execute("DELETE FROM sqlite_schema WHERE name='turns_request'", []);
        self.db.pragma_update(None, "writable_schema", "RESET")?;
        ensure!(gone? > 0, "There was no lookup.");
        Ok(self.db.execute_batch(LOOKUP)?)
    }

    /// Whether the session has the attempt that it just turned away.
    pub fn kept(&self) -> bool {
        self.journal.known.is_some()
    }

    /// Where the session is, unless it is only in memory.
    pub fn file(&self) -> Option<&Path> {
        let path = self.db.path().filter(|path| !path.is_empty());
        path.map(Path::new)
    }

    fn answer(&mut self, actor: &Actor, input: Request) -> Result<Reply> {
        self.journal.known = None;
        if let Request::Dismiss { number } = input {
            return self.dismiss(actor, number);
        }
        let write = input.writes(&self.app);
        let tx = self.db.transaction_with_behavior(if write {
            TransactionBehavior::Immediate
        } else {
            TransactionBehavior::Deferred
        })?;
        if let Err(error) = still_running(&tx, &self.app, &self.journal) {
            return if error.is::<Problem>() {
                Ok(Reply::problem(error))
            } else {
                Err(error)
            };
        }
        if matches!(input, Request::Verify {}) && actor.role == Role::Reviewer {
            // Re-read durable records even on a warm host. Replaying only the
            // in-memory copy would miss damaged or missing on-disk events.
            let replay = audit(&tx, &self.app)?;
            return Ok(Reply::ok(replay.report(&self.app)));
        }
        sync(&tx, &self.app, &mut self.journal)?;
        self.journal.trim();
        // These go back too, so they come before the step somebody asked for.
        if let Request::View {
            room,
            at,
            brief: false,
            ..
        } = &input
        {
            let until = std::time::Instant::now() + LOOK;
            for (index, step) in self.journal.bare(room, *at) {
                let journal = &mut self.journal;
                // Without a name it still says why it was turned away.
                let named = !journal.refusals[index].label.is_empty();
                let until = named.then_some(until);
                if fetch(&tx, &self.app, journal, room, step, until).is_ok() {
                    journal.describe(&self.app, index);
                }
            }
            consider(&tx, &self.app, &mut self.journal, actor, room);
        }
        if let Some((room, at)) = input.earlier() {
            reach(&tx, &self.app, &mut self.journal, room, at)?;
        }
        if let Request::View {
            room,
            at,
            brief: false,
            ..
        } = &input
        {
            remind(&tx, &self.app, &mut self.journal, room, *at);
        }
        if let Some(id) = input.receipt()? {
            // What a repeated request made is in its room already.
            let unmade = self.blind && input.unmade(&self.journal);
            let found = recall(&tx, &self.app, &mut self.journal, actor, &id, unmade);
            self.torn = found.as_ref().is_err_and(damaged);
            found?;
        }
        // Better to hear that nothing can open it before the download.
        if let Request::Recording {
            after: 0,
            through,
            authorized: true,
            ..
        } = &input
            && self.journal.bytes > MAX_LOG_BYTES
            && through <= &MAX_EVENTS
        {
            let query = "SELECT SUM(octet_length(json_remove(event,'$.decision')) + 1)
                FROM turns WHERE seq<=?1";
            let size: Option<usize> = tx.query_row(query, [through], |row| row.get(0))?;
            if size.unwrap_or_default() + 1024 > MAX_RECORDING_BYTES {
                return Ok(Reply::problem(recording::too_long()));
            }
        }
        let dropped = self.journal.dropped;
        if let Request::Recording {
            after,
            through,
            authorized: true,
            ..
        } = &input
            && after < &dropped
            && through <= &MAX_EVENTS
        {
            let query = "SELECT seq,event FROM turns WHERE seq<=?1 AND seq>?2
                AND (seq<=?2+?3 OR seq=?4) AND seq<=?4 ORDER BY seq";
            let mut statement = tx.prepare(query)?;
            let mut rows = statement.query(params![dropped, after, recording::PAGE, through])?;
            let (mut page, mut size) = (vec![], 0);
            while let Some(row) = rows.next()? {
                if size > recording::PART && row.get::<_, usize>(0)? < *through {
                    continue;
                }
                let text = row.get_ref(1)?.as_str()?;
                size += text.len();
                page.push(serde_json::from_str(text)?);
            }
            self.journal.page = page;
        }
        let torn = &mut self.torn;
        let mut reply = self.journal.dispatch(&self.app, actor, input, |event| {
            let added = tx.execute(
                "INSERT INTO turns(seq,event) VALUES(?1,?2)",
                params![event.seq, serde_json::to_string(event)?],
            );
            let added = added.map_err(anyhow::Error::from);
            *torn = added.as_ref().is_err_and(damaged);
            added?;
            let count = tx.execute(
                "UPDATE session SET head=?1,digest=?2 WHERE id=1 AND head=?3",
                params![event.seq, event.digest, event.seq - 1],
            )?;
            ensure!(count == 1, "Session changed during commit.");
            // Commit before the in-memory head becomes visible to any reader.
            tx.commit()?;
            Ok(())
        });
        self.journal.page.clear();
        // The answer is the same whether or not the attempt could be kept.
        if let Some(refusal) = self.journal.refused.take() {
            let kept = self.refuse(refusal).is_ok();
            self.journal.known = kept.then_some(self.journal.refusals.len());
        }
        // `frag report` takes this number, so whoever sees it can hand it on.
        if let Some(number) = self.journal.known {
            reply.body["attempt"] = json!(number);
        }
        if write {
            let _ = self.settle(archive::KEEP);
        }
        if let Some(Value::Array(items)) = reply.body.get_mut("unfinished")
            && has_table(&self.db, "dismissed")?
        {
            let query = "SELECT 1 FROM dismissed WHERE n=?1";
            let mut gone = self.db.prepare_cached(query)?;
            items.retain(|item| !gone.exists([item["number"].as_u64()]).unwrap_or(false));
        }
        if let Some(Value::Array(items)) = reply.body.get_mut("unfinished") {
            items.truncate(OFFERS);
        }
        Ok(reply)
    }

    /// Save where every room stands, after so many decisions since the last
    /// time. The saved copies never take more space than the decisions do.
    fn settle(&mut self, decisions: usize) -> Result<()> {
        if self.saved.0 == 0 && has_table(&self.db, "standings")? {
            let last = self.db.query_row(
                "SELECT after,length(data) FROM standings ORDER BY after DESC LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            );
            if let Some((after, size)) = last.optional()? {
                let before: usize = self.db.query_row(
                    "SELECT IFNULL(SUM(length(event)),0) FROM turns WHERE seq>?1",
                    [after],
                    |row| row.get(0),
                )?;
                self.saved = (after, self.journal.bytes.saturating_sub(before), size);
            }
        }
        let (after, bytes, size) = self.saved;
        if self.journal.len() < after + decisions || self.journal.bytes < bytes + size {
            return Ok(());
        }
        let saved = self.journal.standing(&self.app);
        // Rooms that share their rows in memory are written out in full.
        let space = self.journal.bytes - bytes;
        let packed = saved.pack(space)?;
        let Some((data, hash)) = packed else {
            // Try again when there are twice as many decisions to replay.
            self.saved.2 = space * 2;
            return Ok(());
        };
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(STANDINGS)?;
        tx.execute(
            "INSERT OR IGNORE INTO standings VALUES(?1,?2,?3,?4)",
            params![
                saved.after,
                serde_json::to_string(&saved.steps())?,
                hash,
                data
            ],
        )?;
        tx.commit()?;
        self.saved = (saved.after, saved.bytes, data.len());
        Ok(self.db.execute_batch(LOOKUP)?)
    }

    fn refuse(&mut self, refusal: super::refusals::Refusal) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        sync(&tx, &self.app, &mut self.journal)?;
        tx.execute_batch(REFUSALS)?;
        let n = self.journal.refusals.len();
        self.journal.keep(&self.app, refusal)?;
        let kept = serde_json::to_string(&self.journal.refusals[n])?;
        let saved = tx
            .execute("INSERT INTO refusals VALUES(?1,?2)", params![n + 1, kept])
            .map_err(anyhow::Error::from)
            .and_then(|_| {
                for index in self.journal.lighten(&self.app) {
                    let left = serde_json::to_string(&self.journal.refusals[index])?;
                    let query = "UPDATE refusals SET refusal=?2 WHERE n=?1";
                    tx.execute(query, params![index + 1, left])?;
                }
                Ok(tx.commit()?)
            });
        if saved.is_err() {
            self.journal.refusals.truncate(n);
        }
        saved
    }
}

#[cfg(test)]
mod tests {
    use super::{super::archive::tests::tally, *};

    #[test]
    fn a_download_leaves_no_decisions_in_memory() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::open(&dir.path().join("tally.sqlite"), tally()).unwrap();
        let lead = Actor {
            id: "Ada".into(),
            role: Role::Reviewer,
        };
        for at in 0..3 {
            let press = json!({"op":"change","room":"main","at":at,"id":at.to_string(),
                "action":{"kind":"choose","choice":1}});
            let press = serde_json::from_value(press).unwrap();
            assert_eq!(db.dispatch(&lead, press).unwrap().status, 200);
        }
        // They are too long to keep here.
        db.journal.sizes.fill(archive::HELD);
        let part = Request::Recording {
            after: 0,
            through: 3,
            digest: db.journal.tip.clone().unwrap(),
            authorized: true,
        };
        let reply = db.dispatch(&lead, part).unwrap();
        assert_eq!(reply.body["steps"].as_array().unwrap().len(), 3);
        assert_eq!(db.journal.dropped, 3);
        assert!(db.journal.page.is_empty());
    }
}
