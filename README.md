# Shrapnel

**Write Shrapnel. Run Frag.** 🧨

**[Recover an interrupted agent in your browser](https://shrapnel-lang.pages.dev/)** · [Read the agent](apps/repair.shr) · [Try your own files](docs/recovery.md#run-junior-on-your-own-files)

Shrapnel is a programming language for agents that can resume from a saved step. You write the agent in Shrapnel. The code it fixes can stay in its original language.

**Private alpha · 0.1.0-alpha.1** · [Install the local kit](docs/alpha.md) · [Learn the syntax](docs/syntax.md) · [Five-minute walkthrough](release/TRY.md) · [Mac window experiment](examples/desktop/README.md) · [MIT license](LICENSE)

Write source in `.shr` files. Run it with `frag`. A `.shrun` file carries a suspended run to another machine. From a checkout, use `./frag` with Rustup and a C toolchain. The old `./shr` launcher and `shrapnel` executable still work.

## Recover a run in seconds

Junior found a bug in a JavaScript app. An alert should fire on the fifth error, but it waits for the sixth. Junior proposed a fix. Imagine losing the machine before you open the review.

~~~sh
./frag boom
~~~

~~~text
🧨  JuniorRepair · replaying a saved run
💥  Simulated crash · shard #3 missing
🧩  Rebuilt shard #3 · digest verified
↳  2 replies reused · 0 model calls
⏸️  Review.approve · waiting for you
~~~

A **shard** is a piece of the saved run. Shrapnel rebuilds the missing shard, verifies the original requests and reuses both model replies. Everything runs offline after the first build. With Node 22.14 or newer, `node examples/recover.mjs` also runs the original tests before and after the fix on a temporary copy.

~~~sh
./frag test --flak       # 78 recovery checks on disposable copies of Junior’s run
./frag blast issues      # Which operations can change the issues table?
./frag new inbox         # Start a project in a new directory
(cd inbox && ../frag test --affected)
~~~

Frag shows emoji in interactive output. Set `NO_EMOJI` or pass `--no-emoji` for plain text. Use `--emoji` to keep them in a captured transcript. Use `--json` for structured reports. Redirected `new`, `check` and `recover` output defaults to JSON.

## Write your first fuse

A **fuse** is a workflow that can pause. In [Dispatch](examples/frag/dispatch.shr), `<-` requests a typed reply from a model or a reviewer. Only the reviewer can authorize the update.

~~~shrapnel
pub(cli) fuse assign(id: Int):
    needs tickets.write, Model.suggest, Review.approve

    let ticket = tickets.get(id)
    pick <- Model.suggest(ticket.title)
    ok <- Review.approve(pick.name)

    if ok:
        tickets.update(id, owner: pick.name)
~~~

Run `./frag test examples/frag` to replay the model’s answer and verify the review. See [the syntax guide](docs/syntax.md) for the complete program, a [spark that increments a counter](examples/frag/counter.shr) and a [draft that waits for approval](examples/frag/outbox.shr).

The [original Junior agent](apps/repair.shr) uses the earlier `workspace` and `let … = await …` spelling. Both syntaxes use the same Rust interpreter, natively or as WebAssembly. The local model adapter handles inference. The production Junior service is separate.

The [same Junior agent](examples/repair-check.mjs) has also repaired a Python function that read the first item instead of the last and a Rust function that added a unit price and quantity. Each test starts a real local model, removes its temporary journal and checks that the same edit survives recovery.

**Developer preview.** Keep a trusted copy of the checkpoint on another machine. It contains the agent program, its starting tables and its recorded requests and answers in plain text. It can only recover data you saved.

[Recovery walkthrough and measurements](docs/recovery.md) · [Stage the alpha](docs/release.md) · [Junior plugin](integrations/junior/README.md) · [MCP](integrations/mcp/README.md)

## Test a fix on the order that failed

The customer paid $48. Checkout timed out and tried to charge another $48. [Replay the incident](docs/incident.md) after losing the worker’s database. Junior’s first edit fails on a second timeout. Its next edit recognizes the receipt and still charges an unpaid order.

~~~sh
npm ci --ignore-scripts --prefix integrations/sentry
npm ci --ignore-scripts --prefix integrations/junior
./junior incident --out checkout-review
~~~

Open `checkout-review/review.html` offline. This simulation uses the Sentry SDK in memory and saved local model replies. Neither the payment nor the patch is approved.

## Other experiments

<details>
<summary>Compare a Shrapnel approval with four TypeScript checks</summary>

**[Would you ship this?](https://shrapnel-lang.pages.dev/compare/)** An agent made a label for 14 Maple St. The customer corrected it to 41 Maple St before you approved. Shrapnel remembers which records the draft used and checks them at approval.

We ran the same order through four TypeScript checks and a Shrapnel proposal. Comparing the whole request in TypeScript caught all three outdated drafts with the fewest reviews. Shrapnel and TypeScript with record versions also asked for review twice when the result still matched. Shrapnel tracks those records automatically.

[Take over the order](https://shrapnel-lang.pages.dev/compare/try/#run-address) just before approval. The browser picks up where the SQLite test left off. Change the address again or request a fresh draft. [See the code and all eight cases](docs/shipping.md).

[Would you ship the update?](https://shrapnel-lang.pages.dev/compare/#replay) We put a bug in a copy of the app. All eight tests passed. Replaying a saved $31 order showed the new version would ask the courier for $29. Run `node examples/shipping.mjs` to reproduce the comparison.

[Try the demos](https://shrapnel-lang.pages.dev/demos/) · [Try a $48 mistake](https://shrapnel-lang.pages.dev/lab/#checkout) · [Replay an agent](https://shrapnel-lang.pages.dev/lab/#replay) · [Play the cube](https://shrapnel-lang.pages.dev/lab/) · [Give your coding agent a project](https://shrapnel-lang.pages.dev/lab/#build) · [Build the site](website/README.md)

In the checkout example, a payment succeeds but its reply gets lost. Retrying charges the fictional customer twice. Rewind to the timeout, check for a receipt and compare both outcomes. Then [change the retry rule](website/fixed.shr) and run the original decisions against it. A person using the screen and an agent using the CLI must both get $48. Rewinding a simulation never reverses a real payment.

</details>

## Take a demo from the browser to an agent

In [Box Office](https://shrapnel-lang.pages.dev/demos/box-office/), pick **C2**. Under **Share run**, choose **Export run data**. Save the file as `seat.json` in this checkout. An agent can now pick the neighboring seat and reserve the pair for $40.

```sh
./frag --app apps/box-office.shr play --agent --brief --from seat.json \
  'pick={"id":11}' confirm --save booking.json
```

Choose **Open run** and select `booking.json`. Go back to **Start**, pick A1 and A2, reserve them, then **Compare runs** to see the $88 alternative. You can also [investigate three incidents](https://shrapnel-lang.pages.dev/demos/fire-drill/), [route support tickets](https://shrapnel-lang.pages.dev/demos/triage/) or [plan a rollout](https://shrapnel-lang.pages.dev/demos/rollout/). These simulations use fictional data and run in the browser. **View Shrapnel** includes the program, seed and the current choices an agent sees.

## Rewind a recording without a model

Qwen read a simulated trace, matched the slowest operation to a release, and chose Identity. Try replacing only that last answer. Both commands work from the repository root without an API key, a running model or a database.

```sh
./frag --app website/incident.shr playback website/incident.run.json
./frag --app website/incident.shr playback website/incident.run.json --through 2 --answer '{"team":"Checkout"}'
```

The second command reports `reused: 2` and waits for a human to approve the new destination. The [browser](https://shrapnel-lang.pages.dev/lab/#replay) runs the same Rust interpreter as WebAssembly. Open the checkpoint in the agent section to get the matching command, or [take the lab offline](https://shrapnel-lang.pages.dev/portable/).

You can also [test a code change with the original answers](https://shrapnel-lang.pages.dev/lab/#benchmark). The AI chose Identity, but one line of code addressed the alert to `#checkout`. Run `playback --compare` to [check the draft from another version](docs/browser.md#test-a-code-change-with-the-same-ai-answers) without asking the AI again.

## Build an interactive site in Shrapnel

The [lab](website/lab.shr) declares a checkout comparison, coding prompts, an agent replay, a code editor and a test for the routing fix. Even the [musical cube](website/melody.shr) uses ordinary Shrapnel actions, with a saved run you can give an agent. Change the `.shr` file and run `site`. Shrapnel generates HTML, a JavaScript bridge for the selected controls, and a WebAssembly interpreter. There is no application JavaScript to write or Node build step.

```sh
./frag --app examples/browser/editor.shr site --out target/editor
./frag --app examples/browser/palette.shr site --out target/palette
```

Open `target/editor/portable/index.html` to edit the [page's own source](examples/browser/editor.shr) offline. Or open `target/palette/portable/index.html`, approve the mint swatch and switch to cobalt. The [workflow](examples/browser/picker.shr) asks for fresh approval after the fork.

See [browser controls](docs/browser.md) to write a site, [the publishing guide](website/README.md) to deploy it, or [the checkout example](website/example.shr) for a decision tree that runs with scripts disabled.

## Ask Junior to investigate

Reopen a [real failed GitHub check](docs/checks.md) from Junior's test suite. The first command shows what the local model suggested. The second tries a different test against the same saved evidence. Both stop for review without contacting GitHub or a model.

~~~sh
./junior check --demo
./junior check --demo --try CompareParent
~~~

See [the program](apps/junior-check.shr) and [how it runs inside Junior](integrations/junior/checks.md).

### Ask about a local incident

With Rust, Node, curl and `llama-server` installed, run the following commands. The first downloads and verifies a 2.5 GB local model.

```sh
./junior fetch-model
./junior dev
```

Open [the local desk](http://127.0.0.1:7317/), preview the question for issue 42 and click **Ask local model**. Junior chooses evidence from two fictional incidents. Shrapnel computes the timings and asks you to review the exact draft. A fork can reuse the model responses and ask for a fresh approval. All chat posts are local previews.

The [Shrapnel workflow](apps/junior.shr) owns the decisions. A [small adapter](examples/local-model.mjs) handles inference. See [setup, evaluation and the path to a production integration](docs/junior.md). For an existing Junior installation that should call Fire Drill as a tool, see the [separate plugin](integrations/junior/README.md).

For measured data, [capture a local export with the Sentry SDK](docs/junior.md#investigate-a-local-sentry-trace). Junior can compare the two longest recorded child spans from a single trace without a Sentry account.

## Review a live Fire Drill

An agent drafts an update for two customers. A third customer reports a failure before you click **Approve**. Shrapnel remembers what the agent read and blocks the outdated decision. A change to the on-call lead leaves the same draft valid.

With Rustup and a C toolchain installed, run the following from this checkout.

```sh
./fire-drill live
```

Open [the review room](http://127.0.0.1:7316). Click **Run demo agent**, **Receive a late batch**, then **Request fresh draft**. Review the projected changes before approving. Click a history entry and **Fork here** to try the handoff instead. The demo uses the form defaults and a simulated support channel. Everything stays local.

To turn the incident you just played into a test, choose **Verify replay** then **Download recording**. [Restore it with the original app](docs/compare.md#bring-a-hosted-session-back-to-your-laptop) and compare your next edit against those exact decisions. A hosted room supports the same trip back to your laptop when the operator grants download access.

For an independent responder, start a fresh room and run `node examples/responder.mjs --live` in a second terminal. Leave **Run demo agent** alone. The responder counts the customers from typed evidence, previews the exact support message and requests review. Click **Hand off to Maya**, then **Receive a late batch**. Only the second change triggers a new draft. [How the responder works](docs/trials.md#run-alongside-a-reviewer).

This is an executable test from [the application](apps/fire-drill/live.shr).

```text
scenario "A late batch invalidates the original draft" {
  agent notify(customers: 2, minutes: 10, message: "Two customer accounts affected.")
  expect pending
  expect "Updates sent" == 0
  human late_batch()
  expect stale
  agent notify(customers: 3, minutes: 10, message: "Three customers are affected. We are checking recovery.")
  expect preview Support.post(customers: 3, minutes: draft.minutes, message: draft.message)
  approve
  expect clear
  expect "Accounts reported" == 3
  expect "Updates sent" == 1
}
```

Run the whole suite, give the Fire Drill results to an agent, or check a single file.

```sh
./frag test
./frag test apps/fire-drill --json
./frag --app apps/fire-drill/live.shr check
```

Each example or scenario starts from its own seed. `test` collects failures across files and exits nonzero if any fail. The JSON report includes the original filename, line and column for a failed decision or assertion. No database, browser, model or API key is required.

[Shared rooms and agent API](docs/sessions.md) · [Host a room](docs/hosting.md) · [Interpreter benchmarks](docs/interpreter.md) · [HTTP and memory](docs/performance.md) · [Junior](integrations/junior/README.md) · [MCP](integrations/mcp/README.md)

## See what a change touches

```sh
./frag blast issues
./frag query apps --kind fuse --effect Review.approve
./frag test apps --affected
./frag search 'resume_bound(' src tests examples --ext rs --save target/references.shrun
./frag recover target/references.shrun --preview
```

`query` follows Shrapnel declarations and providers. `test --affected` reruns changed workspaces and previous failures after the first full check. `search` records locations from a local Git commit for review on another machine. [Try the commands and replay a bgrep and Blaze search](docs/inspection.md).

## Test a patch on the original decisions

Save a scenario once. After editing the code, check that the same people and agents would see the same evidence and produce the same changes.

```sh
./frag --app apps/fire-drill/live.shr record "A late batch invalidates the original draft" --out target/incident.sqlite
./frag --app apps/fire-drill/live.shr compare --from target/incident.sqlite
```

`compare` verifies the original recording, then checks the candidate against each checkpoint. It stops at the first difference, including a changed effect argument or a new capability. The file stays untouched. [Try a patch that passes every written scenario but breaks a recorded run](docs/compare.md).

## Build one executable and start a project

`./frag dist` builds a native CLI with SQLite, Fire Drill, the browser UI and all three WebAssembly runtimes inside it. Copy `target/dist/frag` to a compatible machine. Only the build machine needs Rust. From a directory containing just that executable, try the following.

```sh
./frag new my-inbox
cd my-inbox
../frag test
../frag play --agent --brief
../frag pack --out inbox.html
../frag worker --out target/worker
../frag serve --demo
```

Open [the local inbox](http://127.0.0.1:7316). Switch to **Demo agent** and propose an assignment. Switch to **Lead** to see its projected impact. The starter comes from [Triage](apps/triage.shr). Edit `app.shr` and `app.seed.json`. Use a fresh `--db` after changing the program or seed. To try the bundled incident instead, run `../frag --app @embedded serve --demo --port 7317`.

The HTML file is self-contained. The Worker directory is a **private server bundle** for a keyed room. For platform-specific steps and a build with Postgres, see [hosting](docs/hosting.md).

## Put your agent in the scenario

`./fire-drill trial` runs the human turns from the same test. Your process receives each agent observation over JSON Lines and answers with a choice. The runner hides suggested answers, checks the outcome, then verifies the journal. This [small Node responder](examples/responder.mjs) works without an API key.

```sh
./fire-drill trial --list
node examples/responder.mjs --save target/recount.sqlite
./frag --app target/recount.sqlite serve --demo --port 7317
```

Open [the saved run](http://127.0.0.1:7317). Choose the second checkpoint to see what changed. Try `node examples/responder.mjs --freeze` to see a responder fail by repeating the old count. [Write a trial or connect a model](docs/trials.md).

## Play Fire Drill offline

Two orders time out. Only one customer has been charged. How do you finish both orders without charging anyone twice?

Download [the standalone HTML file](site/index.html) with **Download raw file** on GitHub and open it in a browser. It works offline with no installation. To build from source with Rustup and a C toolchain, run `./fire-drill` and open [the local player](http://127.0.0.1:7313).

1. Press `3` and then `1` to retry both payments and send both drafts.
2. Click **Duplicate charges**. The player jumps to the decision that caused the duplicate.
3. Press `2` three times to check receipts, reconcile the payments and send only unchanged drafts. Select **Compare runs**. Both paths started with the same evidence.

The other drills cover a stale PR handoff and a written customer impact report. **View Shrapnel** shows the actual source and the agent's view of the current decision. **Share run** exports the selected checkpoint as a playable HTML file or a small JSON journal.

[Walkthrough](docs/flagship.md) · [Build a screen](docs/screens.md) · [Deploy on a static host](docs/deploy.md) · [Run with Junior](integrations/junior/README.md)

## What the language does

This example in [checkout.shr](apps/fire-drill/checkout.shr) is both an executable test and a comparison run in the player.

```text
example "Retry everything" {
  settle(Payment.Retry)
  deliver(Delivery.All)

  expect "Duplicate charges" == 1
  expect "Missed orders" == 0
  expect "Stale sends" == 1
}
```

The interpreter checks that each action is offered at that checkpoint. It runs the actions against the seed, then checks the metrics computed from the resulting records. This is also how it verifies a run someone shares with you.

```sh
./frag --app apps/fire-drill/checkout.shr check
./frag --app apps/fire-drill/checkout.shr play --agent --brief 3 1
./frag --app apps/fire-drill/checkout.shr play --agent --brief 2 2 2
./fire-drill build
```

`./fire-drill build` packs all three exercises into `site/index.html`. Publish the `site` directory to serve exactly the file you opened locally. Every browser owns its own progress. The file includes all source, fixtures and solutions. Only use data you can share.

The experimental UI framework supplies read-only `screen` and `component` declarations, typed buttons and forms, layouts, trace bars and metrics linked to row revisions. [Triage](apps/triage.shr) turns typed team and urgency fields into browser menus and agent choices. It works as both an offline player and a shared queue. [Rollout](apps/rollout.shr) is a small traffic planner. The browser renderer has no drill-specific rules.

## Durable workspaces

For a local app with a writable database, Shrapnel also has a SQLite host. Fork a checkpoint, make changes and approve individual proposals against the current records on `main`.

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

The [program](apps/dispatch.shr) imports [a routing module](apps/routing.shr). Shrapnel bundles both sources, the data and the journal into the SQLite workspace printed at startup. To reopen it after stopping the server, use `./frag --app path/to/Dispatch.sqlite dev`.

Read the [language and workflow guide](docs/workflows.md) for syntax, typed providers, plans and replay.

## Try a review in two minutes

The Desk demo creates a separate workspace for each run.

```sh
./demo
```

Open [the local app](http://127.0.0.1:7310). Select **night-shift** in the top bar, then **Review**.

1. An agent invocation proposed moving tickets 42 and 43 from Ana to Maya. A teammate took over 42 on main. Compare the proposed message with the current owner.
2. Check the ready proposal for 43 and click **Apply 1 to main**. Only the selected action runs. The blocked one stays on the fork.
3. Switch to **main**. Confirm Leo owns 42 and Maya owns 43. Open **History** and inspect the recorded messages. **Fork here** on the first checkpoint opens another copy of the original inbox.

Each `./demo` creates a separate file under `.shrapnel` and prints the path. Stop the server with Control-C. Choose a different port with `./demo --port 7311`. To restore the same workspace, pass its file to `./frag --app path/to/Desk.sqlite dev`.

For a clean inbox or the second program, run one of these commands.

```sh
./frag dev
./frag --app apps/release.shr dev --port 7311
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
4. Add a list `view` for the SQLite host or a [screen](docs/screens.md) for the portable player. Run `./frag --app apps/mine.shr check` to compile and validate fixtures. Use `dev` for a view or `pack --serve` for a screen.

Functions support typed returns, conditions and loops. Workflows can wait for typed answers and approvals. The built-in host has no ambient network access from Shrapnel code or custom page components. Changes to the program require a new database, for example `./frag --app apps/mine.shr --db .shrapnel/experiment.sqlite dev`. Edits that preserve the compiled program, such as adding a comment, can reuse the database.

## Reproduce the handoff from the CLI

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
- The Release example models a new commit and fresh checks with local actions. It never queries or mutates GitHub. A live provider would need its own freshness, authorization and recovery checks.

## Portability and Docker

For shared rooms, [the deployment guide](docs/hosting.md) covers an embedded native executable, SQLite, Docker, Cloudflare Durable Objects and an optional Postgres build for Rust hosts such as Laravel Cloud.

The SQLite file holds the original source, compiled program identity, full row snapshots, branch history, proposals and recorded effects. To move it, stop writers before copying the file or use SQLite’s backup facility. Open a trusted copy with `./frag --app copy.sqlite dev`. A compatible Shrapnel executable supplies the interpreter and web host. The copy includes all retained data and is independently writable. There is no remote synchronization, selective export, encryption, schema migration or automatic history pruning.

```sh
docker build -t shrapnel:local .
docker run --rm --name shrapnel-desk -p 127.0.0.1:7310:7310 \
  -v shrapnel-data:/desk/.shrapnel shrapnel:local
```

From a second terminal, use `docker exec shrapnel-desk frag fork night` and `docker exec shrapnel-desk frag agent night handoff '{"id":42,"next":"Maya"}'`. Refresh the browser to see CLI edits. If 7310 is busy, use `-p 127.0.0.1:7311:7311` and append `dev --container --port 7311` after the image name. Keep the unauthenticated development server local.

## Verify

```sh
export PATH="$HOME/.cargo/bin:$PATH"
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked
./frag test apps website examples/frag
./frag test --flak
./frag dist
node --test tests/standalone.mjs
node examples/recover.mjs
node bench/recovery.mjs --runs 2
./fire-drill build
cargo clippy --locked --no-default-features --lib --target wasm32-unknown-unknown -- -D warnings
cargo clippy --locked --no-default-features --features playback --lib --target wasm32-unknown-unknown -- -D warnings
./frag test website
node examples/shipping.mjs
./website/build.sh
node --test tests/web.mjs tests/player.mjs tests/live.mjs tests/junior.mjs tests/bench.mjs tests/search.mjs tests/layout.mjs
npm ci --prefix integrations/junior
npm test --prefix integrations/junior
npm ci --prefix integrations/mcp
npm test --prefix integrations/mcp
npm ci --prefix tests/browser
npm run browsers --prefix tests/browser
npm test --prefix tests/browser
tests/portable.sh
```

The JS tests use Node 26. The browser tests cover the offline file and a live loopback host in Chromium, Firefox and WebKit. Set `PLAYER_URL` to check a hosted static copy too. The portability test requires the Docker image above. It moves a drill from the host into a network-disabled Linux process and back, tests a Linux-built player, applies a SQLite proposal and resumes a paused workflow.

[Parser](src/language.rs) · [Screen compiler](src/language/screens.rs) · [Action interpreter](src/runtime.rs) · [Run replay](src/play.rs) · [Browser renderer](src/player) · [Checkpoint store](src/store.rs) · [Web host](src/web.rs) · [Tests](tests)
