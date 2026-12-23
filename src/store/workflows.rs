use super::*;
use crate::runtime::{Answer, Call, Execution, Failure, HEAVY, Wait};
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
    // All of a run happens at the moment it started, however long it waits.
    let mut base = match run.entry.clock.take() {
        Some(clock) => base.at(Some(clock)),
        None => today(p, &base)?,
    };
    run.entry.clock.clone_from(&base.clock);
    base.limited = true;
    let go = |base: &State, answers| {
        let call = run.entry.call.clone();
        p.execute(base, version, call, grants, answers)
    };
    let heavy = |result: &Result<Execution>| {
        let error = result.as_ref().err().map(|error| format!("{error:#}"));
        error.is_some_and(|error| error.ends_with(HEAVY))
    };
    let mut result = go(&base, &run.entry.answers);
    // It can wait since before there were limits, and then it may finish.
    if heavy(&result)
        && let Some((_, before)) = run.entry.answers.split_last()
        && heavy(&go(&base, before))
    {
        base.limited = false;
        result = go(&base, &run.entry.answers);
    }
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
        Err(e) => return Err(p.blamed(e, grants)),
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
            replay(p, grants, &current, version, &run.entry)?.0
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
    Ok(told(&run.branch, save(tx, &run)?, &execution.said))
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
            clock: None,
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
    pub fn save_run(&self, id: i64, through: Option<usize>) -> Result<crate::recovery::Checkpoint> {
        ensure!(
            self.grants == self.program.grants(),
            "Export with the program's original capabilities"
        );
        let mut run = read(&self.db, id)?;
        let (_, state) = head(&self.db, &run.branch, Some(run.base))?;
        let state = state.at(run.entry.clock.clone());
        if let Some(keep) = through {
            self.verify_run(&run, &state)?;
            let replies = run
                .entry
                .answers
                .get(..keep)
                .context("Unknown workflow checkpoint")?;
            ensure!(
                replies.iter().all(|a| a.request.portable()),
                "Only initial model replies and bound reads can travel. Approvals require a fresh decision."
            );
            // Recompute every field at the requested step. Truncating just
            // the answers could leak an approved edit or later observations.
            let version = run.base.checked_add(1).context("Invalid base checkpoint")?;
            let earlier = self.program.execute(
                &state,
                version,
                run.entry.call.clone(),
                &self.grants,
                replies,
            )?;
            run.wait = earlier.wait;
            run.entry = earlier.entry;
        }
        crate::recovery::Image {
            source: self.program.source.clone(),
            run: run.id,
            branch: run.branch,
            base: run.base,
            state,
            entry: run.entry,
            wait: run.wait.context(
                "Save a waiting run or choose an earlier --through step before approval",
            )?,
        }
        .seal(&self.program)
    }

    /// Called only on a freshly created DB. Keep row versions and the seed
    /// checkpoint ID so the next edit receives a strictly newer revision.
    pub fn import_run(path: &Path, recovered: crate::recovery::Recovered) -> Result<Value> {
        let crate::recovery::Recovered {
            program,
            image,
            execution,
            mut report,
        } = recovered;
        let grants = program.grants();
        let mut store = Self::create(path, program, image.state, grants)?;
        let tx = store
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure!(
            next_id(&tx)? == 2 && run_id(&tx)? == 1,
            "Use a fresh workspace"
        );
        tx.execute("UPDATE log SET id=? WHERE id=1", [image.base])?;
        let run = Run {
            id: 1,
            branch: "main".into(),
            base: image.base,
            parent: None,
            status: "waiting".into(),
            entry: execution.entry,
            wait: execution.wait,
            checkpoint: None,
            failure: None,
        };
        save(&tx, &run)?;
        tx.commit()?;
        store.replay_run(1)?;
        report["run"] = json!(1);
        report["out"] = json!(path);
        Ok(report)
    }

    pub fn runs(&self, id: Option<i64>) -> Result<Value> {
        match id {
            Some(n) => Ok(json!(read(&self.db, n)?)),
            None => Ok(json!(list(&self.db, None)?)),
        }
    }

    pub fn resume(&mut self, id: i64, step: usize, value: Value) -> Result<Value> {
        self.resume_bound(id, step, None, value)
    }

    /// The adapter must authorize the request separately. A binding prevents
    /// accidental cross-wiring, it does not authenticate the caller.
    pub fn resume_bound(
        &mut self,
        id: i64,
        step: usize,
        binding: Option<&str>,
        value: Value,
    ) -> Result<Value> {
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
        if let Some(expected) = &request.binding {
            ensure!(
                request.provider == "read" && binding == Some(expected.as_str()),
                "Answer {} with --read {expected}",
                request.effect
            );
        } else {
            ensure!(
                request.provider != "read" && binding.is_none(),
                "Use --read only for a pending host read"
            );
        }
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
        self.verify_run(&run, &base)?;
        Ok(json!({"verified":true,"reused":run.entry.answers.len(),"run":run}))
    }

    fn verify_run(&self, run: &Run, base: &State) -> Result<()> {
        let version = run.checkpoint.unwrap_or(next_id(&self.db)?);
        let result = self.program.execute(
            &base.at(run.entry.clock.clone()),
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
        Ok(())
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
