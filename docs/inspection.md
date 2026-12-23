# Find what a change touches

Run these examples from the Shrapnel checkout. With an installed kit, replace `./frag` with `frag`. The test runner and compiler read your working files. Repository search reads a specific local Git commit.

## Run the affected tests

```sh
./frag test tests/fixtures/fire-drill --affected
./frag test tests/fixtures/fire-drill --affected --json
```

The first run checks every workspace in that selection. The second skips unchanged successes. Edit the shared [drill module](../tests/fixtures/fire-drill/drill.shr) and run the same command again. Checkout, Handoff and Impact import it. Live can stay skipped. An edit to `impact.seed.json` alone selects Impact.

- Each fingerprint covers the workspace path, source with imports expanded, seed, optional `.test.json` recording, grant selection and runner build. A new file runs on discovery. A failed or unreadable suite gets another attempt on the next run.
- The local `.shrapnel/affected-v1-*.json` files contain hashes. Each set of requested roots has its own baseline. A missing or unreadable baseline triggers a full run for those roots. Removing these cache files is safe.
- In JSON, `passed`, `failed`, `files` and `suites` count only work performed this time. `affected.skipped` lists the unchanged paths. An unchanged run can legitimately report zero tests.
- Use plain `./frag test` for a full check, including in CI. It neither reads nor updates the local test cache. Recovery and approval checks always run independently.

## Check the blast radius

```sh
./frag blast issues
./frag blast inbox src/templates/inbox.shr --json
```

`blast TABLE` finds declarations that could insert, update or delete a row. It prints the workspace, name and source line. For `issues` the checkout has three writers, `Dispatch.route`, `Dispatch.resolve` and `Junior.investigate`. No code runs and no seed or database is needed. Add `--json` for the same report as `query --writes TABLE --json`, including the exact location of each write. Invalid workspaces produce a failing exit code even when other results are available.

## Ask the compiler

```sh
./frag query apps --kind fuse --effect Review.approve
./frag query apps --capability issues.write --json
./frag query apps --writes issues
./frag query apps --reads sources
./frag query apps --calls routing.destination
./frag query apps --name routing.destination
./frag query apps --binding repo.search/v1 --json
```

The compiler resolves imports, names and layers in each workspace. For example, [Dispatch](../apps/dispatch.shr) calls `Directory.channel`. Its provider is [routing.destination](../apps/routing.shr). Use `--calls` to find the workflow and `--name` to find the function definition.

Filters combine and match exact names. Omit the paths to use `app.shr` in a project or `apps/` here. Both `query` and `test` accept `--app` and skip module files during directory discovery.

| Filter | What counts |
| --- | --- |
| `--kind`, `--name` | A fuse, spark, draft, fn, component, page, view, example or drill. The original workflow, action, proposal, screen and scenario names still work. Use the module prefix for imported names. |
| `--capability` | A permission in the expanded `needs` declaration, even if the body never uses it, or a table that it reads. |
| `--effect`, `--binding` | A reply request (`<-` or `await`), an `emit`, or the host read key of a signal. |
| `--reads` | A get, scan, count, sum, min or max, including reads inside called functions and rendered components. A write permission also permits reading. |
| `--writes` | An insert, update or delete. A screen that offers an action does not itself perform the write. |
| `--calls` or `--callers` | Direct calls, effect handlers, component uses, offered actions and test choices. |

`--json` includes `results`, the declaration and reference locations, expanded permissions, channels, reads, writes, calls, providers and read bindings. The JSON kinds keep their original names across both syntaxes. A broken program produces an entry in `errors` and a failing exit status. Matches from valid workspaces remain available. A successful query with no matches has `count: 0`.

These are possible operations across the source branches. For the behavior of a particular input, use [plan or replay](workflows.md). Query never runs a workflow or loads a seed, database, model or external reader.

## Save a repository search

Find the lines that mention a Rust method. The default literal search runs inside Shrapnel. Git must be installed to read the selected commit.

```sh
dir=$(mktemp -d)
./frag search 'resume_bound(' src tests examples --ext rs --save "$dir/review.shrun"
./frag recover "$dir/review.shrun" --preview
```

The [Junior workflow](../apps/junior-search.shr) asks for `repo.search/v1` and stops at `Review.inspect`. Use `./junior search` for the same command through the local Junior launcher. No model, database or account is required. Without `--save` the command prints the results and leaves no recording.

To search another checkout, pass `--root /path/to/repo`. Paths are relative to its root. The default revision is `HEAD`. Use `--rev` with a full commit ID to reproduce an older investigation. Dirty and untracked files are excluded. Only visible regular UTF-8 files without NUL bytes are searched. Symlinks and submodules are excluded. A literal matches once per line, case sensitively.

`--json` returns the verified review. Look under `wait.args.target` for the commit and scope and `wait.args.reports` for the locations. `--limit` defaults to 32 per reader and accepts 1–128. A report with `limited: true` has more matches. For a large repository, narrow the search by directory or `--ext`. The host accepts up to 64 selected paths, 4,096 regular files and 32 MiB of selected blobs. It bounds Git output and gives each subprocess 20 seconds.

### Try both readers without installing them

```sh
./frag --app apps/junior-search.shr playback apps/junior-search.test.json --through 1
./frag --app apps/junior-search.shr playback apps/junior-search.test.json
```

The [recorded investigation](../apps/junior-search.test.json) searched commit `6e8aed5e267f37649a18112b91d1fe42e332edec`. bgrep found nine lines including the definition. Blaze returned eight candidate references. At step one the program is waiting for `Rust.references`. After the second read the person reviewing the locations still has the decision.

### Use a local reader

Supply either executable or both. Use absolute paths to trusted installations.

```sh
./frag search 'resume_bound(' src tests examples \
  --bgrep /path/to/bgrep --blaze /path/to/blaze \
  --save "$dir/references.shrun"
```

[Blood bgrep](https://blood-lang.org/bgrep) 0.1.7 replaces the literal matcher. Shrapnel reads its JSON events directly. The [Blaze v0.20261203.1 workspace reader](https://github.com/indexable-inc/blaze/tree/v0.20261203.1/crates/blaze-ws-query) adds `rust.references/v1` for a Rust identifier such as `resume_bound` or the literal `resume_bound(`. It restricts both readers to `.rs` files. Blaze can include a function reference or similarly named methods from other types. Check each candidate before editing.

The host checks the supported local versions and rejects incompatible query interfaces. Each tool gets a separate temporary copy, a fresh home and fixed arguments. Blaze sees a generated minimal Cargo manifest. Project build commands are never invoked. These process settings do not sandbox an untrusted executable. The workflow cannot choose a binary or supply a command. Cargo remains the build tool.

### Recover on another machine

Copy the `.shrun` file privately and keep the SHA-256 value from the original command separately. Supply that trusted value to `frag recover review.shrun --expect-digest "$digest" --preview`. Add `--through 0` to inspect the first request. Recovery works without Git, the repository, or the readers. It verifies the recorded requests and answers. The reader remains responsible for the accuracy and completeness of its evidence.

The checkpoint contains the program, literal, revision, search scope, reader names, file locations and any enclosing function names in cleartext. Source snippets, command output and timings are omitted. Choose a new file for each recording. No review is approved and no changes are applied.
