//! Offline language and CLI guides shipped inside the `frag` binary so agents
//! and developers always read docs matching the installed version.
use anyhow::{Result, bail};
use serde_json::json;

pub struct Topic {
    pub name: &'static str,
    pub summary: &'static str,
    pub content: &'static str,
}

const OVERVIEW: &str = r#"# Frag · Shrapnel Guide

Shrapnel is a language for resumable agent workflows (`fuse`) and single-file
shared apps (`spark`, `draft`, `page`).

Core loop:
  frag doctor --json              Check the install and project pin
  frag check --json               Compile, run drills, inspect schema & grants
  frag test --json                Run drills, examples and recorded replays
  frag test --affected --explain  Rerun only changed workspaces and explain why
  frag query --json               Inspect declarations, writers and signals
  frag hunt                       Search for mistakes, broken invariants or diffs
  frag guide <topic>              Read an offline topic matching this binary

Topics: overview, syntax, fuses, drills, hunt, upgrades
Run `frag guide list` (or add `--json`) for the full index.
"#;

const FUSES: &str = r#"# Resumable Fuses

A `fuse` can pause at `<-` to ask a host-authorized provider (`model`, `read`,
`approval`, `manual`) and resume after a crash from its verified journal.

```shrapnel
signal Model.suggest(title: Text) -> Pick
signal Review.approve(name: Text) -> Bool
signal Notify.sent(owner: Text)

wire Model.suggest = model "Pick a teammate."
wire Review.approve = approval
wire Notify.sent = preview

pub(cli) fuse assign(title: Text):
    needs assignments.write, Model.suggest, Review.approve, Notify.sent
    fails { Problem }
    if trim(title) == "":
        fail Problem.EmptyTitle
    pick <- Model.suggest(title)
    ok <- Review.approve(pick.name)
    if ok:
        assignments.insert(title: title, owner: pick.name)
        emit Notify.sent(owner: pick.name)
```

Key rules:
- Declare outside work with `signal` and bind its provider with `wire`.
- Every `<-` reply is validated against its schema and replayed identically on resume.
- Approvals never travel with portable `.shrun` checkpoints; a human reviews them live.
- Test fuses in memory with fuse drills (`start`, `reply`, `approve`, `reject`, `crash`,
  `expect waiting`, `expect emits`, `expect failed`, `expect done`).
"#;

const DRILLS: &str = r#"# Drills and App-Wide Invariants

Drills test both screens and resumable fuses offline against a fresh seed.

## Page drill steps
- `human action(args...)` / `agent action(args...)` (append `expect blocked "Why."`)
- `approve` / `reject "reason"` / `human undo` / `human redo`
- `today 2026-07-04` / `now 2026-07-04T14:05`
- `expect "Metric" == 1`, `expect "Fact" == "Text"`, `expect "Words on page"`
- `expect action(args...)`, `expect says "Notice"`, `expect saves "file.csv" with "line"`
- `expect pending`, `expect preview Signal.op(...)`, `expect stale`, `expect clear`

## Fuse drill steps
- `start fuse_name(args...)` or `cli fuse_name(args...)`
- `expect waiting Signal.op(arg: value)` (or `expect asks Signal.op(...)`)
- `reply Signal.op Struct { field: value }` (or `reply value`)
- `approve` / `reject` (for `approval` signals; `reject` produces `expect denied` / `expect failed Approval.Denied`)
- `crash` (drops execution, replays from seed + answers, asserts identical wait)
- `expect emits Signal.op(arg: value)` / `expect failed Problem.Code` / `expect denied` / `expect done`

## App-wide `always` invariants
Checked after every committed drill step, every `hunt` state, and upgrade rehearsal:

```shrapnel
always "Every ticket has an owner":
    tickets.count(owner: "") == 0
```

Or a read-only block with `expect`:

```shrapnel
always "Never refund more than paid":
    for o in orders:
        expect o.refunded <= o.paid
```
"#;

const HUNT: &str = r#"# Hunting for Mistakes and Differences

`frag hunt` explores reachable decisions, edge values, `always` invariants, and
resumable fuses to find runtime faults, invariant violations, or two-version diffs.

Commands:
  frag --app app.shr hunt                  Find faults and broken `always` invariants
  frag --app new.shr hunt old.shr          Find a case where two versions disagree
  frag --app app.shr hunt --json           Machine-readable report with pasteable drills

What `hunt` checks:
- Unhandled runtime halts (index out of range, missing row, overflow, etc.)
- Broken `always` invariants after any committed decision or fuse completion
- Fuse reply branches (enum variants, boundaries, approvals) and crash/replay stability
- Unreached rules (`never_reached`) so "found nothing" shows what was not exercised

Finding nothing proves nothing — check `tried`, `sampled`, and `never_reached`.
"#;

const UPGRADES: &str = r#"# Upgrades, Rollout and Compatibility

Shrapnel keeps every past decision bound to the program that produced it.

Commands:
  frag --app new.shr compare --from live.sqlite   Dry-run replay against history
  frag --app new.shr upgrade live.sqlite          Rehearse, inspect diffs & invariants, then approve
  frag --app new.shr rollout sessions/            Rehearse and move many customer sessions
  frag --app new.shr revert live.sqlite           Return a session to an earlier program
  frag --app app.shr verify-session live.sqlite   Recheck every event and digest chain

During upgrade rehearsal, any `always` invariant declared in the new program is
checked against migrated room state and replayed decisions, surfacing violations
in `broken_invariants` before you approve the switch.
"#;

pub const TOPICS: &[Topic] = &[
    Topic {
        name: "overview",
        summary: "Core workflow, commands and topic index",
        content: OVERVIEW,
    },
    Topic {
        name: "syntax",
        summary: "The whole language on one page (apps, fuses, drills, functions)",
        content: include_str!("templates/agents.md"),
    },
    Topic {
        name: "fuses",
        summary: "Resumable workflows: signal, wire, <-, fail, emit and recovery",
        content: FUSES,
    },
    Topic {
        name: "drills",
        summary: "Page drills, fuse drills, crash checks and always invariants",
        content: DRILLS,
    },
    Topic {
        name: "hunt",
        summary: "Automated exploration for faults, invariants, fuses and diffs",
        content: HUNT,
    },
    Topic {
        name: "upgrades",
        summary: "Rehearsing and applying live session upgrades and rollouts",
        content: UPGRADES,
    },
];

pub fn run(topic: Option<String>, as_json: bool) -> Result<bool> {
    let wanted = topic.as_deref().unwrap_or("overview");
    if wanted == "list" {
        if as_json {
            let list: Vec<_> = TOPICS
                .iter()
                .map(|t| json!({"name": t.name, "summary": t.summary}))
                .collect();
            crate::terminal::Output::Json.print(&json!({"topics": list}))?;
        } else {
            println!("Shrapnel guide topics (run `frag guide <topic>`, or add `--json`):");
            for t in TOPICS {
                println!("  {:<12}{}", t.name, t.summary);
            }
        }
        return Ok(true);
    }
    let Some(found) = TOPICS.iter().find(|t| t.name == wanted) else {
        let names: Vec<_> = TOPICS.iter().map(|t| t.name).collect();
        bail!(
            "Unknown guide topic {wanted:?}. Available topics: {} (or `list`).",
            names.join(", ")
        );
    };
    if as_json {
        let names: Vec<_> = TOPICS.iter().map(|t| t.name).collect();
        crate::terminal::Output::Json.print(&json!({
            "topic": found.name,
            "summary": found.summary,
            "content": found.content,
            "topics": names,
        }))?;
    } else {
        print!("{}", found.content);
        if !found.content.ends_with('\n') {
            println!();
        }
    }
    Ok(true)
}
