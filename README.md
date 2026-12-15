# Shrapnel

A small, local application language with a Rust interpreter. A program defines its tables, actions, possible external effects and a web view. Each successful action saves a checkpoint. Fork a checkpoint, try edits, and approve individual proposals against the current records on `main`.

[Dispatch](apps/dispatch.shr) handles an incident handoff. [Desk](apps/desk.shr) is a support inbox. [Release](apps/release.shr) rehearses making a draft PR ready for review. All three use synthetic data. The local host records proposed effects. It makes no model calls and sends no messages.

## Resume a decision in another process

Run the launchers in this directory on macOS or Linux with rustup and a C toolchain. The first invocation of [shr](shr) fetches dependencies and builds Rust with bundled SQLite.

```sh
./rehearse --port 7312
```

Open [Dispatch](http://127.0.0.1:7312) and select **Runs**. The first suggested owner is Identity. Switch to **payments** in the branch menu and open **Runs** again. The alternative points at authorization retries. Both runs started at the same application checkpoint.

1. Inspect the proposed message and click **Verify replay**. This reconstructs the decision from recorded answers without committing anything.
2. Approve the payments run. It finishes on the fork. Use **Review** to decide whether to apply it to main.
3. Try approving the original Identity suggestion on main. The changed issue prevents the stale write. You can fork a run to revisit the earlier decision.

The [program](apps/dispatch.shr) imports [a routing module](apps/routing.shr). Shrapnel bundles both sources, the data and the journal into the SQLite workspace printed at startup. To reopen it after stopping the server, use `./shr --app path/to/Dispatch.sqlite dev`.

Read the [language and workflow guide](docs/workflows.md) for syntax, typed providers, plans and replay. See the [flagship proposal](docs/flagship.md) for a potential first product.

## Try a review in two minutes

The Desk demo creates a separate workspace for each run.

```sh
./demo
```

Open [the local app](http://127.0.0.1:7310). Select **night-shift** in the top bar, then **Review**.

1. An agent invocation proposed moving tickets 42 and 43 from Ana to Maya. A teammate took over 42 on main. Compare the proposed message with the current owner.
2. Check the ready proposal for 43 and click **Apply 1 to main**. Only the selected action runs. The blocked one stays on the fork.
3. Switch to **main**. Confirm Leo owns 42 and Maya owns 43. Open **History** and inspect the recorded messages. **Fork here** on the first checkpoint opens another copy of the original inbox.

Each `./demo` creates a separate file under `.shrapnel` and prints the path. Stop the server with Control-C. Choose a different port with `./demo --port 7311`. To restore the same workspace, pass its file to `./shr --app path/to/Desk.sqlite dev`.

For a clean inbox or the second program, run one of these commands.

```sh
./shr dev
./shr --app apps/release.shr dev --port 7311
```

## Application syntax

This is the handoff rule in [apps/desk.shr](apps/desk.shr).

```text
expose web, cli, agent
action handoff(id: Int, next: Text)
  needs tickets.write, Mail.send {
  let ticket = tickets.get(id)
  require ticket.open else "Reopen this ticket before handing it off"
  require next != "" else "Choose a new owner"
  require ticket.owner != next else "{next} already owns this ticket"

  tickets.update(id, owner: next)
  emit Mail.send(ticket.email, "{next} is taking over your case from {ticket.owner}.")
}
```

`ticket` captures the original row. The message uses its original owner after the update. `emit` records the exact recipient and body in the same transaction as the owner change. A failed guard discards both. Previewing the action returns the predicted changes without saving.

```text
view Inbox from tickets {
  title subject
  subtitle email
  show owner, open
  create create_ticket
  actions handoff, close, reopen

  label handoff.next "New owner"
  flag open "Open" "Closed"
}
```

The view builds a list, a detail panel and typed forms. Each row action receives the selected `id`. The create form suggests a new ID. `label` names an action input, while `flag` renders the true and false states of a visible Boolean. The host supplies branch selection, previews, review and history for every view.

### Write another application

1. Copy `apps/desk.shr` and give its workspace a unique name. Tables come first. Each needs an immutable `id: Int`. Fields can also hold `Text`, `Bool`, structs, enumerations and `Vec<T>` collections. Integers must fit the JavaScript safe range. An optional matching `.seed.json` maps table names to arrays of complete rows. A missing seed starts empty.
2. Declare typed external effects, then actions. `expose` chooses the allowed callers. `needs` accepts a table’s `.read` or `.write` capability and named effects. Write access includes reads. The compiler checks use of each capability. At invocation the host also checks its grants.
3. Use `table.get(id)` in a `let`, `table.insert(field: value, ...)` for complete rows, and `table.update(id, field: value, ...)` for partial changes. Use a Boolean, `==` or `!=` in `require`. String templates resolve parameters and captured fields. A double slash starts a comment.
4. Add one optional list view after the actions. Run `./shr --app apps/mine.shr check` to compile and validate fixtures. Use `dev` to open a program with a view or `call` to run any CLI action.

Functions support typed returns, conditions and loops. Workflows can wait for typed answers and approvals. The built-in host has no ambient network access from Shrapnel code or custom page components. Changes to the program require a new database, for example `./shr --app apps/mine.shr --db .shrapnel/experiment.sqlite dev`. Whitespace and comments can change without replacing the compiled program.

## Reproduce the handoff from the CLI

Start with a fresh file. Each invocation opens the file, so these commands also exercise persistence across process exits.

```sh
mkdir -p .shrapnel
folder=$(mktemp -d .shrapnel/walkthrough-XXXXXX)
desk() { ./shr --db "$folder/Desk.sqlite" "$@"; }
desk check
desk tools
desk checkpoint
desk fork night --at 1
desk agent night handoff '{"id":42,"next":"Maya"}'
desk agent night handoff '{"id":43,"next":"Maya"}'
desk call handoff '{"id":42,"next":"Leo"}'
desk diff night
desk apply night 4
desk history
```

The first checkpoint seeds main. Creating the fork writes checkpoint 2. The two proposals get IDs 3 and 4, and the intervening main edit gets 5. IDs are global within that file. In an existing workspace read the IDs from `diff`. To test a revoked capability, try `desk --allow tickets.write apply night 4` **before** approving with the normal grants.

`tools` prints the JSON input schemas for actions that expose `agent`. In Desk the only one is `handoff`. The `agent` command accepts a fork, action name and JSON arguments. It rejects direct writes to main. The demo supplies fixed commands through this interface. A real Junior adapter would need to pass authenticated identity and grants through a trusted host. A caller with unrestricted shell or database access can invoke other commands. The local channel labels and `--allow` option are useful for tests and do not establish an identity boundary.

## Why approval can fail

- Every action records the versions it observed, including reads from other tables and absent keys during inserts. Changing a value and then changing it back still invalidates the old observation.
- `diff` checks each proposal against current main. `apply` rechecks selected IDs inside one SQLite write transaction in original proposal order. It verifies current grants and recorded versions, runs the action again, and requires the same observations, edits and effects. It never replaces main with a fork snapshot.
- A batch succeeds together or rolls back. Two reviewers cannot apply the same proposal twice. Select a prerequisite to enable a dependent action in the same batch. The reviewer must explicitly select every proposal. Use `./shr why ID` to inspect the dependency chain.
- The Release example models a new commit and fresh checks with local actions. It never queries or mutates GitHub. A live provider would need its own freshness, authorization and recovery checks.

## Portability and Docker

The SQLite file holds the original source, compiled program identity, full row snapshots, branch history, proposals and recorded effects. To move it, stop writers before copying the file or use SQLite’s backup facility. Open a trusted copy with `./shr --app copy.sqlite dev`. A compatible Shrapnel executable supplies the interpreter and web host. The copy includes all retained data and is independently writable. There is no remote synchronization, selective export, encryption, schema migration or automatic history pruning.

```sh
docker build -t shrapnel:local .
docker run --rm --name shrapnel-desk -p 127.0.0.1:7310:7310 \
  -v shrapnel-data:/desk/.shrapnel shrapnel:local
```

From a second terminal, use `docker exec shrapnel-desk shrapnel fork night` and `docker exec shrapnel-desk shrapnel agent night handoff '{"id":42,"next":"Maya"}'`. Refresh the browser to see CLI edits. If 7310 is busy, use `-p 127.0.0.1:7311:7311` and append `dev --container --port 7311` after the image name. Keep the unauthenticated development server local.

## Verify

```sh
export PATH="$HOME/.cargo/bin:$PATH"
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked
node --test tests/web.mjs
tests/portable.sh
```

The web test uses Node 26 and starts a temporary loopback host. The portability test requires the Docker image above. It hides the example programs, turns off networking, applies a proposal in a copy and resumes a paused workflow in Linux. It verifies the journal on the original host.

[Parser and type checker](src/language.rs) · [Action interpreter](src/runtime.rs) · [Checkpoint store](src/store.rs) · [Web host](src/web.rs) · [UI](src/index.html) · [Workspace tests](tests/workspace.rs) · [Engine tests](tests/engine.rs)
