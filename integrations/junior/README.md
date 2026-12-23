# Shrapnel tools for Junior

This directory installs a Shrapnel tool into an existing Junior host. To run the other direction, with Shrapnel controlling the workflow and a local model choosing evidence, see [Junior in Shrapnel](../../docs/junior.md).

## Test a checkout fix

The [incident plugin](incident.md) compares a saved checkout with a proposed patch. Try the [local Sentry event and offline review](../../docs/incident.md), then run the [worker test](core/incident.test.ts) inside Junior.

## Investigate a failed check

Run `./junior check --demo --try CompareParent` from the repository root. The [check plugin](checks.md) runs the same Shrapnel workflow inside Junior, using its GitHub credentials, structured model and plugin state. It can also replay a saved review with no GitHub or model request.

## Inspect a saved repair

Run `npm ci --prefix integrations/junior` and [build the recovery fixture](../../docs/browser.md#publish-one-interrupted-workflow). This recreates the damaged public checkpoint and the playback interpreter locally. Run the following in a Node ES module at the repository root.

~~~js
import {readFileSync} from 'node:fs'
import {shrapnelRecoveryPlugin} from './integrations/junior/index.mjs'

const plugin = shrapnelRecoveryPlugin({
  wasm: readFileSync('target/recovery-site/assets/playback.wasm'),
  checkpoint: readFileSync('target/recovery-site/example.shrun'),
  digest: 'b41a222e39f35241f4f0341d7668a60d23ff129e705a39f05783b9cb62082ca2'
})
const {inspect} = plugin.hooks.tools()
const review = await inspect.execute(inspect.prepareArguments({through: 2}))
console.log(review.proposed)
~~~

The operator pins one trusted [Junior repair](../../apps/repair.shr) and the expected digest. Give the plugin to your host in the same way as the example below. `inspect` takes only an optional number of recorded model replies. Zero returns the failure. One adds the diagnosis. Two adds the proposed replacement. Omit the field for the last saved step.

No inference, shell, outbound request or approval is available through this tool. The tool returns text from the selected files and recorded answers. Only give it data the agent may read. Treat the result as untrusted content. See the [recovery guide](../../docs/recovery.md) for storage limits.

## Play a local incident

The optional `fireDrillPlugin` exposes one local simulation tool. It uses the same WebAssembly interpreter as the [human player](https://shrapnel-lang.pages.dev/demos/fire-drill/). The installer supplies the trusted file. The model can submit decisions and saved run JSON. It cannot supply a new interpreter, read a path or select a network destination through this tool.

## Test it without a model

From the Shrapnel repository root, with Node 26 and Rust available, run the following.

```sh
npm ci --prefix integrations/junior
npm test --prefix integrations/junior
```

The tests call Junior’s published plugin definitions, input preparation and output validation. They check the built-in script paths, a handoff, isolation between calls and invalid inputs. They use `@sentry/junior-plugin-api` 0.347.0. No Slack app, credentials or model are needed.

## Register it in a Junior app

Follow Junior’s [code plugin guide](https://junior.sentry.dev/extend/build-a-plugin/). Include this directory as a local package alongside compatible versions of `@sentry/junior-plugin-api` and `zod`. [Build the trusted player](../../docs/deploy.md#from-a-checkout) and bundle `target/fire-drill/index.html` with the host app under a known server-side path. Load it when constructing your existing plugin list.

```js
import { readFileSync } from "node:fs"
import { defineJuniorPlugins } from "@sentry/junior"
import { fireDrillPlugin } from "shrapnel-junior-fire-drill"

const html = readFileSync(new URL("./fire-drill/index.html", import.meta.url), "utf8")
export const plugins = defineJuniorPlugins([fireDrillPlugin({ html })])
```

Resolve the path relative to the deployed plugin module and include that asset in the deployment. The host must support Node buffers and WebAssembly compilation. The plugin bundles no network provider, identity mapping or database. Keep the HTML under administrator control.

## Tool contract

Junior exposes `fireDrill_play`. The request is stateless. Send the full list of button numbers each time, or send `runJson` from the previous turn and just the new choice numbers.

```json
{"exercise":"Checkout","picks":[]}
```

Pick from `choices` using the currently visible `evidence`. The exercises are `Checkout`, `Handoff` and `Impact`. A complete run has no choices left. Return `runJson` as the contents of a JSON file for a human to open with **Open run**. A human can also export a JSON checkpoint for Junior. After choosing the second checkout button, make this call.

```json
{"exercise":"Checkout","picks":[2]}
```

For a form, pass only the fields named in the selected choice. The interpreter supplies any bound values. For example, this groups failures by account and submits a simulated impact report.

```json
{"exercise":"Impact","picks":[1,1],"fields":{"accounts":2,"minutes":10,"message":"Two customers affected. Checking recovery."}}
```

For a sequence of forms, send `submissions` instead of `fields`. Supply one object per new pick, with `{}` for a button. Send booleans as `true` or `false` and enum variants as the exact strings in `options`. Write dates and times as `2026-07-31`, `14:05` and `2026-07-31T14:05:00`. A field with `decimals` takes an amount without its point, so 12.50 is `1250`. A field with `choices` takes the `value` of one of them, and an `optional` field takes `null`. When the program declares [typed evidence](../../docs/trials.md#make-another-app-testable), the tool also returns a `facts` object keyed by struct name.

Use the previous `runJson` and one new pick to continue a run after a form. Submitted text is part of the history. Keep private information out of it.

The tool uses the agent channel. For example, the checkout call with `picks: [2]` returns the same content as `./frag --app tests/fixtures/fire-drill/checkout.shr play --agent --brief 2`, with the run serialized as `runJson`. The tool records no per-thread progress outside its response. The private trace summary contains the number of decisions and whether the exercise ended.

A fair practice run gives the actor this tool alone. Access to the source tree, answer scripts or seed would reveal later evidence. The included fixtures are intended for teaching. The tests exercise the adapter locally and do not measure Junior’s judgment on real conversations.

## Participate in a live room

`shrapnelRoomPlugin` connects Junior to a running [shared room](../../docs/sessions.md). The server retains the session. Install it separately or alongside the offline player.

```js
import { defineJuniorPlugins } from "@sentry/junior"
import { shrapnelRoomPlugin } from "shrapnel-junior-fire-drill"

export const plugins = defineJuniorPlugins([
  shrapnelRoomPlugin({
    url: process.env.SHRAPNEL_URL,
    key: process.env.SHRAPNEL_AGENT_KEY,
    room: "main"
  })
])
```

Give the plugin one agent key. Configure the trusted HTTPS origin and room in the host. For a local `./frag --app tests/fixtures/fire-drill/live.shr serve --demo` demo only, pass `{url:"http://127.0.0.1:7316", demo:true}`. The server's demo participant is shared by everyone who selects that role. Use a distinct agent identity for each independent responder on a keyed host.

The plugin supplies `observe`, `preview` and `propose`. Observe first, copy the returned `at` and choice number and fill the named fields. Preview shows the projected metrics and declared effect previews without changing the room. Propose with that same input to request review. Every choice has an `offer`. Send it along, because the same number can stand for something else a step or a day later. With it, a proposal counts if the page of now still has that choice. Propose again with identical input after a lost response. After `stale_checkpoint`, observe the new evidence before deciding whether to submit another proposal. A human must approve or return the draft. All events are simulated.

The installer controls the destination. The tool input cannot switch rooms, choose an identity or approve. The client refuses redirects and cleartext connections outside loopback. Private result summaries include counts, checkpoints and receipt status. Review data and text still reach the model and the shared journal. Choose a deployment and model appropriate for the data.

Run `cargo build --locked` before `npm test --prefix integrations/junior` for the live tests. They exercise a real host and Junior's plugin contract in process. No deployed Junior service or Slack account is required.
