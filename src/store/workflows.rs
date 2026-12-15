use super::*;
use crate::runtime::{Answer, Call, Execution, Failure, Wait};
use serde::Deserialize;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Run {
    id: i64,
    branch: String,
    base: i64,
    parent: Option<i64>,
    status: String,
    entry: Entry,
    wait: Option<Wait>,
    checkpoint: Option<i64>,
    failure: Option<String>,
}

pub(super) fn new_branch(tx: &Connection, name: &str) -> Result<()> {
    ensure!(
        name != "main"
            && (1..=64).contains(&name.len())
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_/".contains(&b)),
        "Use 1–64 letters, digits, hyphens, underscores or slashes for the fork name"
    );
    let exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM log WHERE branch=?)",
        [name],
        |r| r.get(0),
    )?;
    ensure!(!exists, "Branch already exists");
    Ok(())
}

fn read(db: &Connection, id: i64) -> Result<Run> {
    let data: String = db
        .query_row("SELECT data FROM runs WHERE id=?", [id], |r| r.get(0))
        .context("Unknown workflow run")?;
    Ok(serde_json::from_str(&data)?)
}

pub(super) fn list(db: &Connection, branch: Option<&str>) -> Result<Vec<Value>> {
    let mut q =
        db.prepare("SELECT data FROM runs WHERE ?1 IS NULL OR branch=?1 ORDER BY id DESC")?;
    let mut result = Vec::new();
    for row in q.query_map([branch], |r| r.get::<_, String>(0))? {
        result.push(serde_json::from_str(&row?)?);
    }
    Ok(result)
}

fn save(db: &Connection, run: &Run) -> Result<Value> {
    db.execute(
        "INSERT INTO runs(id,branch,data) VALUES (?,?,?)
        ON CONFLICT(id) DO UPDATE SET data=excluded.data",
        params![run.id, run.branch, serde_json::to_string(run)?],
    )?;
    Ok(json!(run))
}

fn advance(tx: &Connection, p: &Program, grants: &Names, mut run: Run) -> Result<Value> {
    let (_, base) = head(tx, &run.branch, Some(run.base))?;
    let (tip, current) = head(tx, &run.branch, None)?;
    let version = next_id(tx)?;
    let result = p.execute(
        &base,
        version,
        run.entry.call.clone(),
        grants,
        &run.entry.answers,
    );
    let execution = match result {
        Ok(execution) => execution,
        Err(e) if e.is::<Failure>() => {
            run.failure = Some(e.to_string());
            run.status = "failed".into();
            run.wait = None;
            run.entry.effects.clear();
            run.entry.table_sizes.clear();
            run.entry.records.clear();
            return save(tx, &run);
        }
        Err(e) => return Err(e),
    };
    // Compare all reads (including reads after the final await) before resuming
    // over the current head. No stale snapshot is ever installed as the head.
    execution.entry.check_table_sizes(&current)?;
    for r in &execution.entry.records {
        ensure!(
            current[&r.table].get(&r.id).map(|row| row.version) == r.version,
            "{} #{} changed while run {} was waiting. Start a new run.",
            r.table,
            r.id,
            run.id
        );
    }
    run.entry = execution.entry;
    run.wait = execution.wait;
    if run.wait.is_some() {
        run.status = "waiting".into();
    } else {
        let updated = if run.base == tip {
            execution.state
        } else {
            replay(p, grants, &current, version, &run.entry)?
        };
        run.checkpoint = Some(append(
            tx,
            &run.branch,
            tip,
            &updated,
            Some(&run.entry),
            None,
        )?);
        run.status = "completed".into();
    }
    save(tx, &run)
}

pub(super) fn start(
    tx: &Connection,
    p: &Program,
    grants: &Names,
    branch: &str,
    base: i64,
    call: Call,
) -> Result<Value> {
    let run = Run {
        id: run_id(tx)?,
        branch: branch.into(),
        base,
        parent: None,
        status: String::new(),
        entry: Entry {
            call,
            table_sizes: Default::default(),
            answers: vec![],
            records: vec![],
            effects: vec![],
        },
        wait: None,
        checkpoint: None,
        failure: None,
    };
    advance(tx, p, grants, run)
}

fn run_id(tx: &Connection) -> Result<i64> {
    Ok(tx.query_row("SELECT coalesce(max(id),0)+1 FROM runs", [], |r| r.get(0))?)
}

impl Store {
    pub fn runs(&self, id: Option<i64>) -> Result<Value> {
        match id {
            Some(n) => Ok(json!(read(&self.db, n)?)),
            None => Ok(json!(list(&self.db, None)?)),
        }
    }

    pub fn resume(&mut self, id: i64, step: usize, value: Value) -> Result<Value> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut run = read(&tx, id)?;
        let request = run.wait.take().context("Run is no longer waiting")?;
        ensure!(
            step == request.step,
            "Stale reply. Expected step {}",
            request.step
        );
        ensure!(
            self.program.outputs[&request.effect].accepts(&self.program, &value),
            "Invalid reply to {}. Expected {}",
            request.effect,
            request.schema
        );
        run.entry.answers.push(Answer { request, value });
        let result = advance(&tx, &self.program, &self.grants, run)?;
        tx.commit()?;
        Ok(result)
    }

    pub fn replay_run(&self, id: i64) -> Result<Value> {
        let run = read(&self.db, id)?;
        let (_, base) = head(&self.db, &run.branch, Some(run.base))?;
        let version = run.checkpoint.unwrap_or(next_id(&self.db)?);
        let result = self.program.execute(
            &base,
            version,
            run.entry.call.clone(),
            &self.grants,
            &run.entry.answers,
        );
        let matches = match result {
            Ok(Execution { entry, wait, .. }) => {
                run.failure.is_none() && run.entry == entry && run.wait == wait
            }
            Err(e) if e.is::<Failure>() => run.failure.as_deref() == Some(e.to_string().as_str()),
            Err(e) => return Err(e),
        };
        ensure!(matches, "Journal diverged from the original run");
        Ok(json!({"verified":true,"reused":run.entry.answers.len(),"run":run}))
    }

    pub fn fork_run(
        &mut self,
        id: i64,
        branch: &str,
        after: Option<usize>,
        args: Option<crate::runtime::Row>,
    ) -> Result<Value> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        new_branch(&tx, branch)?;
        let mut run = read(&tx, id)?;
        let (_, snapshot) = head(&tx, &run.branch, Some(run.base))?;
        let limit = run
            .entry
            .answers
            .iter()
            .take_while(|a| a.request.provider != "approval")
            .count();
        let keep = after.unwrap_or(if args.is_some() { 0 } else { limit });
        ensure!(
            keep <= limit,
            "Only {limit} recorded replies can travel. Approvals require a fresh decision."
        );
        run.entry.answers.truncate(keep);
        if let Some(args) = args {
            run.entry.call.args = args;
        }
        run.entry.records.clear();
        run.entry.table_sizes.clear();
        run.entry.effects.clear();
        run.parent = Some(id);
        run.id = run_id(&tx)?;
        run.branch = branch.to_owned();
        run.base = append(&tx, branch, run.base, &snapshot, None, None)?;
        run.checkpoint = None;
        run.failure = None;
        run.wait = None;
        let result = advance(&tx, &self.program, &self.grants, run)?;
        tx.commit()?;
        Ok(result)
    }
}
