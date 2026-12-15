use crate::{
    language::{Names, Program},
    runtime::{Call, Entry, State},
};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Serialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

pub struct Store {
    db: Connection,
    program: Program,
    grants: Names,
}

#[derive(Serialize)]
struct Event {
    id: i64,
    parent: Option<i64>,
    kind: String,
    proposal: Option<i64>,
    entry: Option<Entry>,
}

fn events(db: &Connection, branch: &str) -> Result<Vec<Event>> {
    let mut stmt =
        db.prepare("SELECT id,parent,kind,proposal,entry FROM log WHERE branch=?1 ORDER BY id")?;
    let mut rows = stmt.query([branch])?;
    let mut events = vec![];
    while let Some(r) = rows.next()? {
        let entry: Option<String> = r.get(4)?;
        events.push(Event {
            id: r.get(0)?,
            parent: r.get(1)?,
            kind: r.get(2)?,
            proposal: r.get(3)?,
            entry: entry.map(|s| serde_json::from_str(&s)).transpose()?,
        });
    }
    ensure!(!events.is_empty(), "Unknown branch {branch}");
    Ok(events)
}

fn head(db: &Connection, branch: &str, at: Option<i64>) -> Result<(i64, State)> {
    let (id,snapshot):(i64,String)=db.query_row(
        "SELECT id,snapshot FROM log WHERE branch=?1 AND (?2 IS NULL OR id=?2) ORDER BY id DESC LIMIT 1",
        params![branch,at], |r|Ok((r.get(0)?,r.get(1)?))
    ).with_context(||format!("Unknown branch or checkpoint on {branch}"))?;
    Ok((id, serde_json::from_str(&snapshot)?))
}

fn next_id(db: &Connection) -> Result<i64> {
    Ok(db.query_row("SELECT max(id)+1 FROM log", [], |r| r.get(0))?)
}

fn append(
    db: &Connection,
    branch: &str,
    parent: i64,
    state: &State,
    entry: Option<&Entry>,
    origin: Option<i64>,
) -> Result<i64> {
    let kind = if origin.is_some() {
        "apply"
    } else if entry.is_some() {
        "call"
    } else {
        "fork"
    };
    db.execute(
        "INSERT INTO log(branch,parent,kind,snapshot,entry,proposal) VALUES(?,?,?,?,?,?)",
        params![
            branch,
            parent,
            kind,
            serde_json::to_string(state)?,
            entry.map(serde_json::to_string).transpose()?,
            origin
        ],
    )?;
    Ok(db.last_insert_rowid())
}

fn approved(db: &Connection, id: i64) -> Result<Option<i64>> {
    Ok(db
        .query_row("SELECT id FROM log WHERE proposal=?1", [id], |r| r.get(0))
        .optional()?)
}

fn replay(p: &Program, grants: &Names, live: &State, id: i64, proposal: &Entry) -> Result<State> {
    for read in &proposal.records {
        let current = live[&read.table].get(&read.id);
        if current.map(|r| r.version) != read.version {
            bail!(
                "{} #{} changed since the proposal. Review the latest record on main.",
                read.table,
                read.id
            )
        }
    }
    let (next, attempt) = p.plan(live, id, proposal.call.clone(), grants)?;
    ensure!(
        &attempt == proposal,
        "Action changed. Review a new proposal."
    );
    Ok(next)
}

fn review(db: &Connection, p: &Program, grants: &Names, branch: &str) -> Result<Value> {
    ensure!(branch != "main", "Review a fork, not main");
    let (main, live) = head(db, "main", None)?;
    let mut proposals = vec![];
    for event in events(db, branch)? {
        let Some(entry) = event.entry else { continue };
        let applied = approved(db, event.id)?;
        let mut reason = None;
        let status = if applied.is_some() {
            "applied"
        } else if let Err(e) = replay(p, grants, &live, event.id, &entry) {
            reason = Some(e.to_string());
            "blocked"
        } else {
            "ready"
        };
        let current: Vec<_> = entry
            .records
            .iter()
            .map(|o| live[&o.table].get(&o.id).map(|r| &r.fields))
            .collect();
        proposals.push(
            json!({"id":event.id,"status":status,"reason":reason,"applied":applied,
            "entry":entry,"current":current}),
        );
    }
    Ok(json!({"branch":branch,"main":main,"proposals":proposals}))
}

impl Store {
    pub fn source(path: &Path) -> Result<String> {
        let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.query_row("SELECT source FROM app WHERE id=1", [], |r| r.get(0))
            .context("Expected a Shrapnel SQLite workspace")
    }

    pub fn open(path: &Path, program: Program, seed: State, grants: Names) -> Result<Self> {
        let mut db = Connection::open(path)?;
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        db.pragma_update(None, "foreign_keys", "ON")?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch("
            CREATE TABLE IF NOT EXISTS app(id INTEGER PRIMARY KEY CHECK(id=1), program TEXT NOT NULL, source TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS log(
                id INTEGER PRIMARY KEY, branch TEXT NOT NULL,
                parent INTEGER REFERENCES log(id), kind TEXT NOT NULL,
                snapshot TEXT NOT NULL, entry TEXT, proposal INTEGER UNIQUE REFERENCES log(id)
            );
            CREATE INDEX IF NOT EXISTS heads ON log(branch,id);")?;
        let compiled = serde_json::to_string(&(1, &program))?;
        if tx.execute(
            "INSERT OR IGNORE INTO app VALUES (1,?,?)",
            [&compiled, &program.source],
        )? == 1
        {
            tx.execute(
                "INSERT INTO log(branch,kind,snapshot) VALUES ('main','seed',?)",
                [serde_json::to_string(&seed)?],
            )?;
        } else {
            let saved: String =
                tx.query_row("SELECT program FROM app WHERE id=1", [], |r| r.get(0))?;
            ensure!(
                saved == compiled,
                "Program changed. Use --db with a fresh file or restore the original .shr source."
            );
        }
        tx.commit()?;
        Ok(Self {
            db,
            program,
            grants,
        })
    }

    pub fn fork(&mut self, name: &str, at: Option<i64>) -> Result<Value> {
        ensure!(
            name != "main"
                && (1..=64).contains(&name.len())
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_/".contains(&b)),
            "Use 1–64 letters, digits, hyphens, underscores or slashes for the fork name"
        );
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM log WHERE branch=?)",
            [name],
            |r| r.get(0),
        )?;
        ensure!(!exists, "Branch already exists");
        let (base, state) = head(&tx, "main", at)?;
        let id = append(&tx, name, base, &state, None, None)?;
        tx.commit()?;
        Ok(json!({"branch":name,"base":base,"checkpoint":id}))
    }

    pub fn preview(&mut self, branch: &str, call: Call, at: i64) -> Result<Value> {
        let tx = self.db.transaction()?;
        let (base, state) = head(&tx, branch, None)?;
        ensure!(
            base == at,
            "This view is out of date. Refresh before previewing."
        );
        let (_, entry) = self
            .program
            .plan(&state, next_id(&tx)?, call, &self.grants)?;
        Ok(json!(entry))
    }

    pub fn call(&mut self, branch: &str, call: Call, expected: Option<i64>) -> Result<Value> {
        ensure!(
            call.channel != "agent" || branch != "main",
            "Agents can only propose changes on a fork"
        );
        ensure!(
            call.channel != "web" || expected.is_some(),
            "Missing browser checkpoint"
        );
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (base, state) = head(&tx, branch, None)?;
        ensure!(
            expected.is_none_or(|v| v == base),
            "This view is out of date. Refresh before saving."
        );
        let version = next_id(&tx)?;
        let (state, entry) = self.program.plan(&state, version, call, &self.grants)?;
        let id = append(&tx, branch, base, &state, Some(&entry), None)?;
        debug_assert_eq!(id, version);
        tx.commit()?;
        Ok(json!({"branch":branch,"checkpoint":id,"entry":entry}))
    }

    pub fn apply(&mut self, branch: &str, selected: &[i64]) -> Result<Value> {
        ensure!(
            branch != "main" && !selected.is_empty(),
            "Select a proposal on a fork"
        );
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (mut parent, mut live) = head(&tx, "main", None)?;
        let proposals = events(&tx, branch)?;
        let mut applied = vec![];
        // A batch is all or nothing. IDs select immutable proposals, never client-provided edits.
        for &id in selected {
            let entry = proposals
                .iter()
                .find(|e| e.id == id)
                .and_then(|e| e.entry.as_ref())
                .with_context(|| format!("Unknown proposal #{id} on {branch}"))?;
            ensure!(
                approved(&tx, id)?.is_none(),
                "Proposal #{id} already applied"
            );
            live = replay(&self.program, &self.grants, &live, id, entry)?;
            parent = append(&tx, "main", parent, &live, Some(entry), Some(id))?;
            applied.push(json!({"proposal":id,"checkpoint":parent}));
        }
        tx.commit()?;
        Ok(json!({"branch":"main","applied":applied,"checkpoint":parent}))
    }

    pub fn checkpoint(&self, branch: &str) -> Result<Value> {
        let (id, _) = head(&self.db, branch, None)?;
        Ok(json!({"branch":branch,"checkpoint":id}))
    }

    pub fn history(&self, branch: &str) -> Result<Value> {
        Ok(json!(events(&self.db, branch)?))
    }

    pub fn diff(&mut self, branch: &str) -> Result<Value> {
        let tx = self.db.transaction()?;
        review(&tx, &self.program, &self.grants, branch)
    }

    pub fn state(&mut self, branch: &str) -> Result<Value> {
        let tx = self.db.transaction()?;
        let (id, state) = head(&tx, branch, None)?;
        let branches: Vec<String> = tx
            .prepare("SELECT DISTINCT branch FROM log ORDER BY branch")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let diff = if branch == "main" {
            Value::Null
        } else {
            review(&tx, &self.program, &self.grants, branch)?
        };
        let actions: BTreeMap<_, _> = self
            .program
            .actions
            .iter()
            .filter(|(_, a)| a.channels.contains("web") && a.needs.is_subset(&self.grants))
            .map(|(n, a)| (n, &a.params))
            .collect();
        Ok(
            json!({"workspace":self.program.workspace,"branch":branch,"branches":branches,"checkpoint":id,
            "state":state,"view":self.program.view,"actions":actions,"history":events(&tx,branch)?,"diff":diff}),
        )
    }
}
