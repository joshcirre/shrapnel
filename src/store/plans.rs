use super::*;
use std::collections::BTreeSet;

#[derive(Serialize)]
struct Proposal {
    id: i64,
    status: &'static str,
    reason: Option<String>,
    applied: Option<i64>,
    needs: Names,
    dependencies: BTreeSet<i64>,
    prerequisites: BTreeSet<i64>,
    entry: Entry,
    current: Vec<Option<std::sync::Arc<crate::runtime::Cells>>>,
}

// Every write carries the ID of the proposal that last touched it. Only an
// actual row producer on this branch can create a dependency. Reads from main
// retain their original version and are checked by replay as usual.
fn graph(
    db: &Connection,
    p: &Program,
    grants: &Names,
    branch: &str,
) -> Result<(i64, BTreeMap<i64, Proposal>)> {
    ensure!(branch != "main", "Review a fork, not main");
    let (main, live) = head(db, "main", None)?;
    let mut graph: BTreeMap<i64, Proposal> = BTreeMap::new();
    let mut trial = live.clone();
    for event in events(db, branch)? {
        let Some(entry) = event.entry else { continue };
        let applied = approved(db, event.id)?;
        let mut dependencies = BTreeSet::new();
        let mut prerequisites = BTreeSet::new();
        let mut reason = None;
        for r in &entry.records {
            let Some(id) = r.version else { continue };
            let Some(previous) = graph.get(&id) else {
                continue;
            };
            if !previous
                .entry
                .records
                .iter()
                .any(|w| w.table == r.table && w.id == r.id && w.wrote())
            {
                continue;
            }
            dependencies.insert(id);
            if previous.applied.is_none() {
                prerequisites.extend(&previous.prerequisites);
                prerequisites.insert(id);
                if previous.status == "blocked" {
                    reason = Some(format!("Prerequisite #{id} is blocked"));
                }
            }
        }
        let status = if applied.is_some() {
            "applied"
        } else if reason.is_some() {
            "blocked"
        } else {
            match replay(p, grants, &trial, event.id, &entry) {
                Ok((next, _)) => {
                    trial = next;
                    if prerequisites.is_empty() {
                        "ready"
                    } else {
                        "dependent"
                    }
                }
                Err(e) => {
                    reason = Some(e.to_string());
                    "blocked"
                }
            }
        };
        let current = entry
            .records
            .iter()
            .map(|o| live[&o.table].get(&o.id).map(|r| r.fields.clone()))
            .collect();
        let needs = p.actions[&entry.call.action].needs.clone();
        graph.insert(
            event.id,
            Proposal {
                id: event.id,
                status,
                reason,
                applied,
                dependencies,
                prerequisites,
                current,
                entry,
                needs,
            },
        );
    }
    Ok((main, graph))
}

pub(super) fn review(db: &Connection, p: &Program, grants: &Names, branch: &str) -> Result<Value> {
    let (main, graph) = graph(db, p, grants, branch)?;
    Ok(json!({"branch":branch,"main":main,"proposals":graph.values().collect::<Vec<_>>()}))
}

impl Store {
    pub fn plan_call(&mut self, branch: &str, call: Call) -> Result<Value> {
        let tx = self.db.transaction()?;
        let (checkpoint, state) = head(&tx, branch, None)?;
        let state = today(&self.program, &state)?;
        let preview = self
            .program
            .execute(&state, next_id(&tx)?, call, &self.grants, &[])
            .map_err(|error| self.program.blamed(error, &self.grants))?;
        let action = &self.program.actions[&preview.entry.call.action];
        let providers: BTreeMap<_, _> = action
            .needs
            .iter()
            .filter(|name| self.program.effects.contains_key(*name))
            .map(|name| (name, self.program.provider(name)))
            .collect();
        Ok(
            json!({"checkpoint":checkpoint,"branch":branch,"needs":action.needs,
            "declared_providers":providers,"fails":action.fails,"entry":preview.entry,
            "complete":preview.wait.is_none(),"wait":preview.wait}),
        )
    }

    pub fn why(&mut self, id: i64) -> Result<Value> {
        let branch: String = self
            .db
            .query_row(
                "SELECT branch FROM log WHERE id=? AND entry IS NOT NULL",
                [id],
                |r| r.get(0),
            )
            .context("Unknown proposal")?;
        self.plan_branch(&branch, &[id])
    }

    pub fn plan_branch(&mut self, branch: &str, ids: &[i64]) -> Result<Value> {
        let tx = self.db.transaction()?;
        let waiting: Vec<_> = workflows::list(&tx, Some(branch))?
            .into_iter()
            .filter(|run| run["status"] == "waiting")
            .collect();
        let (main, items) = if branch == "main" {
            ensure!(ids.is_empty(), "Proposals are reviewed on forks");
            (head(&tx, "main", None)?.0, BTreeMap::new())
        } else {
            graph(&tx, &self.program, &self.grants, branch)?
        };
        let mut requested: BTreeSet<_> = ids.iter().copied().collect();
        ensure!(requested.len() == ids.len(), "Duplicate proposal in plan");
        if requested.is_empty() {
            requested.extend(items.values().filter(|n| n.applied.is_none()).map(|n| n.id));
        }
        let mut required = requested.clone();
        for id in &requested {
            let proposal = items
                .get(id)
                .with_context(|| format!("Unknown proposal #{id}"))?;
            required.extend(&proposal.prerequisites);
        }
        let steps: Vec<_> = required.iter().map(|id| &items[id]).collect();
        let blocked: Vec<_> = steps
            .iter()
            .filter(|s| s.status == "blocked")
            .map(|s| s.id)
            .collect();
        let order: Vec<_> = steps
            .iter()
            .filter(|s| s.applied.is_none())
            .map(|s| s.id)
            .collect();
        let effects: usize = steps
            .iter()
            .filter(|s| s.applied.is_none())
            .map(|s| s.entry.effects.len())
            .sum();
        let missing: Vec<_> = required.difference(&requested).collect();
        let executable = blocked.is_empty()
            && !order.is_empty()
            && missing.is_empty()
            && steps.iter().all(|s| s.applied.is_none());
        Ok(
            json!({"branch":branch,"main":main,"requested":requested,"steps":steps,"waiting":waiting,
             "order":order,"requires_selection":missing,"blocked":blocked,
             "pending_intents":effects,"can_apply_selection":executable}),
        )
    }
}
