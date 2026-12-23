# Durable workspaces

Run these examples from the language checkout. The SQLite host stores the program, input records and history together. Fork a checkpoint, let an agent make changes in the fork and review the proposals before applying them to main.

```sh
./frag --app apps/desk.shr dev
```

[Desk](../apps/desk.shr) is a support inbox. [Dispatch](../apps/dispatch.shr) imports [a routing module](../apps/routing.shr) and can pause for a team recommendation. See the [workflow guide](workflows.md) for typed providers and replay. Run `./frag --app apps/dispatch.shr dev` to open Dispatch.

## Application syntax

This is the handoff rule in [apps/desk.shr](../apps/desk.shr).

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

The view builds a list, a detail panel and typed forms. Each row action receives the selected `id`. The create form suggests a new ID, because `create_ticket` takes one. `label` names an action input, while `flag` renders the true and false states of a visible Boolean. The host supplies branch selection, previews, review and history for every view.

### Write another application

1. Copy `apps/desk.shr` and give its workspace a unique name. Tables come first. Each needs an immutable `id: Int`. Fields can also hold `Text`, `Bool`, `Date`, `Time`, `DateTime`, structs, enumerations and `Vec<T>` collections. Add `?` for one that can be none. Integers must fit the JavaScript safe range. An optional matching `.seed.json` maps table names to arrays of complete rows, with `null` for none. A missing seed starts empty.
2. Declare typed external effects, then actions. `expose` chooses the allowed callers. `needs` takes a table’s `.write` and named effects. What only reads a table needs nothing, and can still say `.read`. The compiler finds what is read, also through functions, and checks the rest. At invocation the host also checks its grants.
3. Use `table.get(id)` in a `let`, `table.insert(field: value, ...)` for a new row, `table.update(id, field: value, ...)` for partial changes and `table.delete(id)`. Leave out the `id` of a new row and the table picks one that was never used. Use any condition in `require`. A text takes any value between braces. A double slash starts a comment.
4. Add a list `view` for the SQLite host or a [screen](screens.md) for the portable player. Run `./frag check apps/mine.shr` to compile and validate fixtures. Use `dev` for a view or `pack --serve` for a screen.

Functions support typed returns, conditions and loops. Workflows can wait for typed answers and approvals. The built-in host has no ambient network access from Shrapnel code or custom page components. Changes to the program require a new database, for example `./frag --app apps/mine.shr --db .shrapnel/experiment.sqlite dev`. Edits that preserve the compiled program, such as adding a comment, can reuse the database.

## Reproduce the handoff from the CLI

This is for a workspace with a `view`, and for a [fuse](workflows.md). An app with a page, or with only commands, has [its own command](calls.md) instead of `frag call`.

Start with a fresh file. Each invocation opens the file, so these commands also exercise persistence across process exits.

```sh
mkdir -p .shrapnel
folder=$(mktemp -d .shrapnel/walkthrough-XXXXXX)
desk() { ./frag --db "$folder/Desk.sqlite" "$@"; }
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
- A batch succeeds together or rolls back. Two reviewers cannot apply the same proposal twice. Select a prerequisite to enable a dependent action in the same batch. The reviewer must explicitly select every proposal. Use `./frag why ID` to inspect the dependency chain.
- The [Release fixture](../tests/fixtures/release.shr) models a new commit and fresh checks with local actions. It never queries or mutates GitHub. A live provider would need its own freshness, authorization and recovery checks.
