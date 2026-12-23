---
name: shrapnel
description: Write, check, test, hunt and upgrade Shrapnel (`.shr`) apps and resumable agent workflows (`.shrun` checkpoints) using the `frag` CLI.
---

# Shrapnel (`frag`)

Use this skill whenever a task touches `.shr` programs, `.shrun` checkpoints, `.test.json` recordings, or a project with `.shrapnel-version`.

Do not guess language syntax from memory — query the installed `frag` binary directly so docs and compiler always match.

## First steps

1. Verify the install: `frag doctor --json`
2. Read live offline reference for the topic you need:
   - `frag guide` (overview)
   - `frag guide syntax` (whole language on one page)
   - `frag guide fuses` (resumable workflows: `signal`, `wire`, `<-`, `fail`, `emit`)
   - `frag guide drills` (page drills, fuse drills, `crash`, `always` invariants)
   - `frag guide hunt` / `frag guide upgrades`
3. Inspect the current codebase before editing:
   - `frag check --json` — schema, signals, grants, drills, warnings
   - `frag query --json` — declarations, callers, effects, table writers (`--writes TABLE`, `--effect NAME`)
   - `frag blast TABLE --json` — every possible writer of a table

## Inner loop

- Edit `app.shr` (indented `app` syntax) and its public seed `app.seed.json`.
- Run `frag test --json` after each edit (or `frag test --affected --explain` in multi-workspace repos, `--failed` to retry failures, `--slowest 5` to spot slow suites).
- Add `always "..."` invariants for cross-action properties and fuse drills (`start`, `reply`, `approve`, `reject`, `crash`, `expect waiting`/`emits`/`failed`/`done`) for resumable workflows.
- Before finishing, run `frag --app app.shr hunt --json` to search for unhandled halts, broken `always` invariants, or fuse reply/crash bugs.

## Guardrails

- Never infer human approval from a replay or recorded test.
- Keep secrets, customer rows, SQLite history, and private recordings out of commits.
- When updating an existing live session, rehearse first with `frag --app new.shr upgrade live.sqlite` and inspect `differences` and `broken_invariants` before approving.
