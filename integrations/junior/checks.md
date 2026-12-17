# Run the failed-check workflow inside Junior

Start with the [offline check demo](../../docs/checks.md). The same [Shrapnel program](../../apps/junior-check.shr) runs in the native CLI and in this plugin. The plugin uses [Gluevy Junior’s workspace API](https://github.com/gluevy/junior/tree/e45a6fc72b17b38e940672a12d6724ab26cfacc9/packages/junior-plugin-api). It is a read-only pilot. Installing the plugin leaves Junior's core loop in place.

## Connect the plugin

From the repository root, build a zero-import interpreter and test the plugin with Node 24.

~~~sh
npm ci --prefix integrations/junior --ignore-scripts
export SHRAPNEL_WASM=$(./frag host-runtime)
npm run test:checks --prefix integrations/junior
~~~

Package that Wasm file and the exact UTF-8 bytes of `apps/junior-check.shr` with the host. The module also accepts a precompiled `WebAssembly.Module`. The installer supplies a trusted assignment lookup. This example shows the function to call from a Junior installation.

~~~js
import {readFileSync} from 'node:fs'
import {shrapnelCheckPlugin} from './integrations/junior/check-plugin.mjs'

export function checksForJunior(resolveAssignment) {
  return shrapnelCheckPlugin({
    wasm: readFileSync(process.env.SHRAPNEL_WASM),
    source: readFileSync('apps/junior-check.shr', 'utf8'),
    async authorize(ctx, signal) {
      const assigned = await resolveAssignment(ctx, signal)
      if (!assigned) return
      const {tenant, principal, repository, revision, run} = assigned
      return {tenant, principal, target: {repository, revision, run}}
    }
  })
}
~~~

Register the returned plugin alongside the installation's GitHub plugin. The GitHub App needs [read access to Checks](https://docs.github.com/en/rest/checks/runs#get-a-check-run). The reader uses Junior's `ctx.egress.fetch` with the `github` provider for three fixed GET routes. It never receives a token or follows links from the response. A deployment also needs Junior's structured model and shared plugin state.

**The installation owns access.** Implement `resolveAssignment` against trusted thread membership, the authenticated actor, repository permissions and a pinned check assignment. Return nothing if the viewer, destination audience or thread is ineligible. Recheck on every invocation, including replay. An installation-wide token, an agent-supplied URL or text in a Slack message cannot establish a viewer's access. The plugin has no default public assignment.

| Tool | Permitted input | Result |
| --- | --- | --- |
| `shrapnelCheck_investigate` | `{}` | Start or continue the assigned investigation. Request one structured decision from Junior's model when needed. |
| `shrapnelCheck_replay` | `{}` | Return the stored review. No fallback to live investigation when the saved plan is missing. |
| `shrapnelCheck_replay` | `{"instead":"CompareParent"}` | Reuse the two saved reads, substitute an experiment and show both plans. `Isolate` and `TraceTiming` are also available. |

These tools return an `awaiting_review` object. Neither can answer the review, write files, run tests, send messages or deliver a patch. Junior still owns ordinary conversation replies, Guardian, queue leases and any other installed tools. Use a restricted test workspace for a pilot. The model can see returned check names and file locations. The private trace projection contains only review status and the number of reused steps.

## Save, transfer and recover

The plugin hashes the tenant, principal, Junior thread and exact target into a key. It uses `ctx.state.withLock` during investigation. Each completed step is a self-contained checkpoint written with `setIfNotExists`. A competing worker cannot overwrite an accepted step. A fresh worker verifies the latest available record and continues at the next unanswered request. The default retention time is 24 hours per saved step. Configure `retentionMs` or export a recording to your own controlled store for longer retention. Keep audit logs and the digest in a separate trusted system.

A crash between a provider call and saving its response can still repeat a GET or incur another model charge. The plugin does not claim exactly-once external execution. Cancelled responses are checked before submission. The state adapter's retention, availability and locking guarantees still apply.

An authorized application can use `checkService(options).checkpoint(ctx)` from [check-plugin.mjs](check-plugin.mjs) with the same installation options and a trusted Junior tool context. This method is never registered as a tool. It returns `undefined` or `{checkpoint, digest}`. Write just `JSON.stringify(checkpoint)` to a private `.shrun` file. Verify the digest against an independently stored value before transferring access.

For an offline assignment, return `{tenant, principal, target, recording: {checkpoint, digest}}` from `authorize`. Only a complete, matching review is available this way. A recording cannot trigger a live lookup. Local [CLI recovery](../../docs/checks.md#continue-on-another-machine) also works with an earlier checkpoint.

The verifier checks the embedded program against the installed source digest. To continue a known older compatible version, provide its exact source in `previousSources`. The worker replays the old code from the recording. Keep the corresponding interpreter build if the grammar or runtime changes. An unrecognized version stops instead of silently starting over.

## Check portability across runtimes

With Docker, Node, Rustup and Cloudflare's `workerd` executable installed, run the following from the repository root. Set `WORKERD_BIN` to an absolute path if needed. The first build may download dependencies.

~~~sh
docker build -t shrapnel:local .
./integrations/junior/verify-portable.sh
~~~

The native CLI and a network-disabled Linux container independently choose `CompareParent` from the public recording. The script compares the two files byte for byte. A local Worker then resumes the two reads exported by Linux, makes the same choice and checks the resulting digest and pending approval. This exercises the interpreter on Workers without deploying a service or using a Cloudflare account.

## Test against Gluevy Junior

Use Node 24, pnpm, Rustup, a C toolchain and a local clone of [gluevy/junior at e45a6fc](https://github.com/gluevy/junior/tree/e45a6fc72b17b38e940672a12d6724ab26cfacc9).

~~~sh
./integrations/junior/verify-core.sh
./integrations/junior/verify-core.sh "$HOME/Code/gluevy-junior" broad
~~~

The [source check](core/export-gluevy.sh) defaults to `$HOME/Code/gluevy-junior`. Pass a different local path as the first argument if needed. It requires a single GitHub origin for `gluevy/junior` and the pinned commit already present locally. It never clones, fetches, switches branches or includes uncommitted work. The fork retains the `@sentry/junior` workspace package names.

The [dashboard test](core/dashboard-replay.test.ts) exercises the fork’s default `main` engine. In a private conversation, a clock read completes and the next model request fails. The test checks that the owner can still review the read after another turn, that a second viewer gets redacted history and that Shrapnel can compare two rules without rerunning the tool. It rejects an unrelated event, duplicate failure markers and incomplete history.

The script extracts the pinned Git object into a private temporary directory, installs locked dependencies and runs Junior's integration fixture with isolated environment variables and simulated external providers. It checks authenticated GitHub reads, loss of a worker, an offline alternate plan, a single simulated Slack reply and a native recovery of the exported checkpoint. The fixture can log an expired queue lease when it deliberately loses the worker.

The second part exercises [JuniorTurn](../../apps/junior-turn.shr). A [test patch](core/step.patch) replaces two decisions in the temporary core. Shrapnel chooses unanswered tool slots and routes model responses. Junior retains the original tool objects, arguments, validation, credentials and delivery. The [comparison](core/compare.mjs) checks 10,023 generated histories against the fork’s original function and 24 model response combinations against the routing rules. The script also type-checks Junior and runs the focused core tests. `broad` expands the integration selection to the core parity cases.

The patch is a test harness. A live rollout still needs a real assignment resolver, retention policy, deployment approval and a way to disable the pilot. Start with the plugin in one authorized test thread. Keep the core patch in the fixture until it earns a separate rollout.
