mod plans;
mod workflows;
use crate::{
    language::{Names, Program},
    runtime::{Call, Entry, State},
};
use anyhow::{Context, Result, bail, ensure};
use plans::review;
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
    proposal.check_observations(live)?;
    let attempt = p.execute(live, id, proposal.call.clone(), grants, &proposal.answers)?;
    ensure!(attempt.wait.is_none(), "Incomplete workflow");
    let (next, attempt) = (attempt.state, attempt.entry);
    ensure!(
        &attempt == proposal,
        "Action changed. Review a new proposal."
    );
    Ok(next)
}

impl Store {
    /// Seed a new, private database. Never replace a previous workspace.
    pub fn create(path: &Path, program: Program, seed: State, grants: Names) -> Result<Self> {
        let mut options = std::fs::OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options
            .open(path)
            .context("Choose a new private SQLite file")?;
        Self::open(path, program, seed, grants)
    }

    pub fn snapshot(&self, branch: &str, at: Option<i64>) -> Result<(i64, State)> {
        head(&self.db, branch, at)
    }

    pub fn source(path: &Path) -> Result<String> {
        const WRONG: &str = "Expected a Shrapnel SQLite workspace";
        let db = crate::room::storage::look(path).context(WRONG)?;
        db.query_row("SELECT source FROM app WHERE id=1", [], |r| r.get(0))
            .context(WRONG)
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
            CREATE INDEX IF NOT EXISTS heads ON log(branch,id);
            CREATE TABLE IF NOT EXISTS runs(
                id INTEGER PRIMARY KEY, branch TEXT NOT NULL, data TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS branch_runs ON runs(branch,id);")?;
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
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        workflows::new_branch(&tx, name)?;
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
        let preview = self
            .program
            .execute(&state, next_id(&tx)?, call, &self.grants, &[])?;
        let mut result = json!(preview.entry);
        result["wait"] = json!(preview.wait);
        Ok(result)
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
        if self
            .program
            .actions
            .get(&call.action)
            .is_some_and(|a| a.workflow)
        {
            let result = workflows::start(&tx, &self.program, &self.grants, branch, base, call)?;
            tx.commit()?;
            return Ok(result);
        }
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
        let mut ordered = selected.to_vec();
        ordered.sort_unstable();
        for id in ordered {
            let entry = proposals
                .iter()
                .find(|e| e.id == id)
                .and_then(|e| e.entry.as_ref())
                .with_context(|| format!("Unknown proposal #{id} on {branch}"))?;
            ensure!(
                approved(&tx, id)?.is_none(),
                "Proposal #{id} already applied"
            );
            for read in &entry.records {
                if let Some(required) = read.version
                    && proposals
                        .iter()
                        .any(|e| e.id == required && e.entry.is_some())
                    && approved(&tx, required)?.is_none()
                {
                    bail!(
                        "{} #{} changed in prerequisite #{required}. Select #{required} with #{id}.",
                        read.table,
                        read.id
                    );
                }
            }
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
            "state":state,"view":self.program.view,"actions":actions,"history":events(&tx,branch)?,"diff":diff,"runs":workflows::list(&tx,Some(branch))?,
            "workflows":self.program.actions.iter().filter(|(_,a)|a.workflow).map(|(n,_)|n).collect::<Vec<_>>(),
            "inputs":self.program.actions.iter().filter(|(_,a)|a.channels.contains("web")).map(|(n,a)|(n,self.program.schema(&a.params))).collect::<BTreeMap<_,_>>()}),
        )
    }
}
