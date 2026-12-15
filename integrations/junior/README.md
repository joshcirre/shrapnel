# Fire Drill for Junior

The optional `fireDrillPlugin` exposes one local simulation tool. It uses the same WebAssembly interpreter as the [human player](../../site/index.html). The installer supplies the trusted file. The model can submit decisions and saved run JSON. It cannot supply a new interpreter, read a path or select a network destination through this tool.

## Test it without a model

From the Shrapnel repository root, with Node 26 and Rust available, run the following.

```sh
./fire-drill build
npm ci --prefix integrations/junior
npm test --prefix integrations/junior
```

The tests call Junior’s published plugin definitions, input preparation and output validation. They check the built-in script paths, a handoff, isolation between calls and invalid inputs. They use `@sentry/junior-plugin-api` 0.347.0. No Slack app, credentials or model are needed.

## Register it in a Junior app

Follow Junior’s [code plugin guide](https://junior.sentry.dev/extend/build-a-plugin/). Include this directory as a local package alongside compatible versions of `@sentry/junior-plugin-api` and `zod`. Bundle the trusted `site/index.html` with the host app under a known server-side path. Load it when constructing your existing plugin list.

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

Use the previous `runJson` and one new pick to continue a run after a form. Submitted text is part of the history. Keep private information out of it.

The tool uses the agent channel. For example, the checkout call with `picks: [2]` returns the same content as `./shr --app apps/fire-drill/checkout.shr play --agent --brief 2`, with the run serialized as `runJson`. The tool records no per-thread progress outside its response. The private trace summary contains the number of decisions and whether the exercise ended.

A fair practice run gives the actor this tool alone. Access to the source tree, answer scripts or seed would reveal later evidence. The included fixtures are intended for teaching. The tests exercise the adapter locally and do not measure Junior’s judgment on real conversations.
