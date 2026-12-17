# Would this fix charge the customer twice?

Order 42 cost $48. The payment settled but the checkout worker timed out before the response arrived. On the first retry, the worker proposed charging another $48.

This example catches the mistake before delivery. It saves the checkout, records a local Sentry exception, deletes the worker’s database and gives Junior the same evidence to test a fix. The reviewer can see what each version would do with that order. Both the payment and the patch stay pending.

## Try it

Use Node 24, npm, Rustup and a C toolchain. Run these commands from the Shrapnel repository. The first build downloads dependencies and the Wasm target. Use a new output directory on each run.

~~~sh
npm ci --ignore-scripts --prefix integrations/sentry
npm ci --ignore-scripts --prefix integrations/junior
./junior incident --out checkout-review
~~~

Open `checkout-review/review.html`. This [Shrapnel screen](../examples/incident/review.shr) works offline with scripts disabled. **Why the first edit failed** opens the counterexample. **View replay details** shows the identifiers for the saved runs and proposed source. Omit `--out` for a temporary run, or add `--json` for a machine-readable report.

The default uses three saved replies from a local Qwen run. The checkout, SDK capture, agent workflow, tests and comparisons execute again. There is no model request on this path. All orders and provider responses are simulated. The Sentry SDK uses an in-memory transport. There is no payment connection.

## What changed

The [checkout](../examples/incident/checkout.shr) only recognized a captured payment after more than one timeout. Junior first inverted the attempt check. That fixed the first retry but would have charged again after a second timeout. The [repair workflow](../examples/incident/junior.shr) rejected that change and asked which receipt meant the order was paid. The final edit removes the attempt count.

~~~diff
- if status == Status.Captured and attempts > 1 { return Decision.Reconcile }
+ if status == Status.Captured { return Decision.Reconcile }
~~~

| Ledger evidence | Original retry | First edit | Proposed patch |
| --- | --- | --- | --- |
| Captured after one timeout, the saved incident | Charge $48 | Mark paid | Mark paid |
| Unpaid | Charge $48 | Charge $48 | Charge $48 |
| Unknown | Hold | Hold | Hold |
| Captured after two timeouts | Mark paid | Charge $48 | Mark paid |

Only the first row is the incident. The next two controls reopen the checkout before its ledger answer and supply another status. The last starts a separate simulation with one more timeout. The host tests each edit against all four cases with the native and WebAssembly runtimes. Junior’s read-only plugin then compares the original incident with the final candidate.

## Lose the worker, keep the evidence

The capture command stops after saving the simulated event and checkout. Keep the printed **case digest** somewhere trusted, separate from the files. The shell example holds it in a variable.

~~~sh
capture=$(./junior incident --capture --out checkout-capture --json)
pin=$(node -p 'JSON.parse(process.argv[1]).caseDigest' "$capture")
./junior incident --open checkout-capture --expect-digest "$pin" --out reopened
~~~

The original worker directory is already gone before the first command returns. You can copy `checkout-capture` to another machine with the same Shrapnel checkout and adapters. No original database or seed is required to reopen it. To restore a completed review use that directory’s own case digest. It includes the agent recording and patch.

To ask a model for a fresh edit, install [llama.cpp and the local model](junior.md), then run `./junior incident --live --out fresh-review`. You can also add `--live` when opening a capture that has no review yet. `--model FILE` selects a local GGUF. Model output can vary. The host accepts a single bounded condition and a typed revision. Changing any other code, inventing a new read or failing a control stops the repair. A completed review always uses its own answers.

## Inspect either checkpoint

Use the trusted values from the run that produced the files. These pins have distinct meanings.

| Value | What it covers |
| --- | --- |
| `caseDigest` | Exact `case.json` bytes, binding the event ID, run ID, checkout, original source and any review outputs |
| `digest` | Reconstructed checkout payload inside `checkout.shrun` |
| `agentDigest` | Reconstructed agent payload inside `junior.shrun` |
| `candidateDigest` | Exact proposed `candidate.shr` bytes |

~~~sh
result=$(./junior incident --json --out proof)
checkout=$(node -p 'JSON.parse(process.argv[1]).digest' "$result")
agent=$(node -p 'JSON.parse(process.argv[1]).agentDigest' "$result")
./frag recover proof/checkout.shrun --expect-digest "$checkout" --compare proof/candidate.shr
./frag recover proof/junior.shrun --expect-digest "$agent" --preview
~~~

`recover --compare` runs each program over the saved starting tables and exact recorded answers. It requires a pending approval. It projects a yes answer in memory and reports the review, preview effects and rows each version would write. Each side lists writes already prepared at the review in `pending_records` and all writes after projecting approval in `records`. Both are relative to the saved state. A same-value update still advances a row version. The checkout tool refuses any early write. `matches` describes these outcomes, so a different source can still match. `verified` means replay succeeded. It makes no judgment about the quality of the fix. Check the full source diff too. Replay of one workflow says nothing about changes to unrelated paths.

The candidate must be a single UTF-8 program of at most 1 MiB. For a comparison, the parser limits nesting, field paths and individual operator chains to 48 levels or operators. The selected workflow can have at most 64 levels of blocks, expressions and helper calls combined, including branches that this case might skip. Split long expressions into local bindings if you reach a limit. These checks apply only to the proposed source. You can still reopen an older checkpoint that exceeds them.

Use trusted checkpoints and review the code you compare. The command never loads a sibling module or seed. It requires the original workspace, tables, types, effects, providers, model instructions, read bindings and entry-point contracts. It rejects expanded capabilities, different requests, earlier effects, additional waits and non-preview deliveries. `--compare` cannot be combined with `--out`, `--through` or `--preview`. Neither review is accepted. The caller must check the candidate hash against the proposed change before relying on the result.

## Trust and limits

- The [Sentry adapter](../integrations/sentry/README.md) puts an opaque run ID on the event. The host must already have saved a checkpoint. An event cannot reconstruct missing state on its own.
- The [Junior tool](../integrations/junior/incident.md) takes no arguments. The host selects the authorized case, original source hash and proposed edit on each call. A service must enforce tenant, actor, thread, expiry and revocation. This demo has a single local reviewer.
- Checkpoints contain readable source, starting tables and answers. This example exports one fictional order. Use a private store and a separate trusted digest. Verify a transferred case with `--open` before trusting its report. Treat the report as a snapshot.
- Only the checkpointed state and answers travel. There is no external rollback, payment processor, deployed Sentry integration or patch delivery. A real rollout also needs an independent approval bound to the exact edit and current state.

## Verify the integration

After the two npm installs above, run the native, adapter and end-to-end tests.

~~~sh
cargo test --locked
cargo build --locked
export SHRAPNEL_WASM=$(./frag host-runtime)
npm test --prefix integrations/sentry
npm run test:incident --prefix integrations/junior
node --test tests/incident.mjs
~~~

To exercise the unmodified Gluevy Junior worker, use Node 24, pnpm and the [pinned Gluevy clone](../integrations/junior/checks.md#test-against-gluevy-junior). The [fixture](../integrations/junior/core/incident.test.ts) uses Junior’s simulated model and Slack providers, interrupts the worker, verifies one reply and separately checks revocation. The script also checks private dashboard replay on Gluevy’s default engine. Both tests use a temporary archive of the pinned commit.

~~~sh
./integrations/junior/verify-core.sh "$HOME/Code/gluevy-junior" incident
~~~

For the offline screen, install the [browser test dependencies](../tests/browser/package.json) with `npm ci --prefix tests/browser`, run `npm run browsers --prefix tests/browser` if needed, then `npm run test:incident --prefix tests/browser`.

For Linux and Cloudflare’s local Workers runtime, build this version of the Docker image and install `workerd`. The [portability test](../tests/incident-portable.sh) mounts only the candidate and two checkpoints in a network-disabled, read-only container. The Worker then compares the same evidence without a deployment.

~~~sh
docker build -t shrapnel:incident .
SHRAPNEL_IMAGE=shrapnel:incident ./tests/incident-portable.sh
~~~

See the [design and acceptance criteria](incident-design.md).
