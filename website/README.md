# The Shrapnel site

[Recover Junior](https://shrapnel-lang.pages.dev/) shows a single recorded repair. The [agent](../apps/repair.shr) and [page](home.shr) are Shrapnel programs. The app Junior fixes is [JavaScript](../examples/on-call/alerts.mjs). Cloudflare Pages serves static files. No account, model server or API key is needed.

The [build](build.sh) checks a public fixture against the digest in the page, removes a real data block and reverses the remaining pieces. Selecting **Recover Junior** runs the Rust verifier in WebAssembly. Choose **Failure**, **Diagnosis** or **Fix** to replay up to a particular decision. Only matching model answers are reused. **Test the fix** runs the same three checks against two reviewed modules. The compiler matches both modules to the original and proposed bytes before publishing. It never turns recorded text into executable JavaScript.

[Download that damaged checkpoint](https://shrapnel-lang.pages.dev/example.shrun) and [repeat the experiment on another machine](../docs/recovery.md). The agent and target are public examples. The crash and block loss are demonstrations. Never publish a private capture.

The [lab](https://shrapnel-lang.pages.dev/lab/) keeps the editor, original workflow, musical cube and other experiments together. The [checkout decision tree](https://shrapnel-lang.pages.dev/example/) works with scripts disabled.

## Compare the same app in two languages

The [walkthrough](https://shrapnel-lang.pages.dev/compare/) is a [Shrapnel screen](compare.shr) with a finite set of recorded decisions. Choose **Approve the old label**, then **See the fresh draft**. Try a courier price change with and without delivery. These choices work with scripts disabled.

The [shipping desk](https://shrapnel-lang.pages.dev/compare/try/) runs [shipping.shr](shipping.shr) in memory. Select **Open this draft** on any result to resume the SQLite test before approval. Compare [just the label](https://shrapnel-lang.pages.dev/compare/try/#run-label) and [the same label with delivery](https://shrapnel-lang.pages.dev/compare/try/#run-courier). Each tab has its own copy. Change an address, fork the history and use **Verify replay** to save a recording that the native CLI can restore. No data is submitted to a live room.

```sh
node examples/shipping.mjs
```

That command runs the [TypeScript app](shipping.ts) and the Shrapnel session API on SQLite from the repo root. The [method and results](../docs/shipping.md) explain why a full request check can save a review and when to track the records themselves.

It also checks [a separate $31 order](../examples/shipping-order.json) against a deliberately changed version of the app. [Replay the order](https://shrapnel-lang.pages.dev/compare/#replay) to see the first disagreement and what happens when the change is removed.

## Try the demo projects

The [gallery](https://shrapnel-lang.pages.dev/demos/) is a [Shrapnel screen](demos.shr) that works with scripts off. Each player runs its Shrapnel program locally in WebAssembly. **Share run** saves a playable HTML file, a checkpoint link or the decisions as JSON. **View Shrapnel** shows the choices an agent sees and downloads the program and sample data. Keep the two files together.

- [Fire Drill](https://shrapnel-lang.pages.dev/demos/fire-drill/) groups three [incident simulations](../apps/fire-drill/). Use the screen name at the top to switch cases.
- [Box Office](https://shrapnel-lang.pages.dev/demos/box-office/) is the [seat picker](../apps/box-office.shr) from the lab coding prompt. A person and an agent compete for one seat in its stale proposal test.
- [Triage](https://shrapnel-lang.pages.dev/demos/triage/) checks [ticket assignments](../apps/triage.shr) against a shared urgency rule.
- [Rollout](https://shrapnel-lang.pages.dev/demos/rollout/) compares [release plans](../apps/rollout.shr) for 100 pilot users.

## Try the cube in the [lab](https://shrapnel-lang.pages.dev/lab/)

Pick a block or drag it into the score. The first gesture enables sound. Tap a note to put its block back, or use **Rewind** and pick a different ending. Switch between takes to hear what changed. With the cube focused, use **1–8** for the keyboard, **Left** or **Right** to choose a key, **Enter** to play and **Backspace** to rewind. The speaker control mutes sound. **Agent replay** switches to the incident timeline.

**Share tune** gives you a link that contains just the ordered block IDs. Opening the link is silent. **Save melody** downloads the actual Shrapnel run. To read the same pitches in a checkout of this repository, run the following command with your downloaded file.

```sh
./shr --app website/melody.shr play --agent --brief --from melody.json
```

## Fix a mistake

In [the checkout](https://shrapnel-lang.pages.dev/lab/#checkout), compare a retry with checking for a receipt. **See agent view** reveals the actions, saved decisions and CLI command. **Test a safer retry** reapplies both decisions to [the revision](fixed.shr) with the same sample data. It checks both the web and agent results. A real payment still needs safeguards at the provider.

[Build with AI](https://shrapnel-lang.pages.dev/lab/#build) packages a task and public examples for a coding agent. Preview, copy or save the prompt. Only the original published files are included. No prompt is sent automatically.

## Try the experiment

1. [Start with the recorded draft](https://shrapnel-lang.pages.dev/lab/#replay). Approve the preview, then fork to `#checkout`. Shrapnel reuses two answers and rejects the previous approval. No message leaves the browser.
2. Open the recording and change one timing by 1 ms. The request for the first answer no longer matches. Restore it to see the original input.
3. [Remove a permission](https://shrapnel-lang.pages.dev/lab/#language), then edit the example. Restore `needs Chat.post` yourself. **Check code** invokes the Rust compiler in a separate Wasm instance. You can also edit any of the other single-file Shrapnel examples, including the page. Edits are kept in the open panel and can be downloaded. The compiler never runs user edits.
4. [Test a routing fix](https://shrapnel-lang.pages.dev/lab/#benchmark). The recorded answer says Identity, but a deliberate bug in a copy of the code addresses the alert to `#checkout`. **Show code** reveals the line. **Test the fix** restores it and checks the draft against the original recording. Both versions stop before approval. **Measure replay speed** times repeated checks of this one original draft. The [method](method.txt) explains what the timer counts and how to reproduce the [earlier speed test](../docs/interpreter.md).
5. Open the checkpoint in the agent section or press the backtick key. The panel gives you the native command for that checkpoint, the interpreter result and a link. [This fork](https://shrapnel-lang.pages.dev/lab/#replay/checkout/3) selects the public draft for Checkout. The fragment never carries an approval or custom code.
6. Download the current checkpoint and open the HTML file on a disconnected machine. Its script, interpreter, sources, recording, styles and fonts are all inline. The [direct download](https://shrapnel-lang.pages.dev/portable/) opens at the original draft.

Press **?** for controls and a few surprises. Try the logo, the word *rewind*, or **History** in the footer. History keeps forks, sample checks and timings in the current tab. Revisiting a step clears approvals.

## Build

From the repository root with Rustup and a C toolchain, run the following commands.

```sh
./shr test website
./shr --app website/home.shr check
./shr --app website/lab.shr check
./website/build.sh
```

Open `target/landing/portable/index.html` to try the lab without a server. Each `target/landing/demos/<name>/index.html` and `target/landing/compare/try/index.html` is self-contained. The [build script](build.sh) passes [explicit project mappings](../docs/browser.md#publish-playable-projects-alongside-a-site) to `site` and replaces `target/landing/` only after compilation succeeds. Set `SHR_BIN`, `SHR_PLAYBACK_WASM`, `SHR_PLAYER_WASM` and `SHR_SESSION_WASM` to use existing binaries. The [standalone CLI](../docs/hosting.md) carries all three Wasm runtimes.

### What lives in Shrapnel

The [recovery screen](home.shr) and [lab](lab.shr) define their layouts, controls and public files. The [instrument](melody.shr) maps block IDs to pitches, enforces the rules and defines the example tune. The [incident workflow](incident.shr) owns the model requests, routing, review gate and draft. [notify.shr](notify.shr) is the editable example. The [checkout screen](example.shr) and [fictional order](example.seed.json) also define the separate decision tree.

The site author writes screens and behavior in Shrapnel. The [site compiler](../src/site/mod.rs) chooses [shared browser controls](../src/browser) and emits a JavaScript module. The module handles events, drawing, measurements, downloads and communication with the Rust interpreter in WebAssembly. The practice room bundles its own [generated client](../src/live.rs) and session runtime. The TypeScript comparison is served as read-only text. See [browser controls](../docs/browser.md) for a small example and the current limits.

On the hosted page, the browser can start fetching the interpreter alongside the module. The preload and fetch must use the same mode and credentials to share the download. Serve the site on its own public origin and send `application/wasm` to enable streaming compilation. The bridge also handles a generic binary response. The offline file embeds both the module and the interpreter.

The files listed under `sources` are public. Never include real transactions, tokens or private inputs. Node is used for tests and optional development tools. To verify the checked-in poster and [social card](assets/preview.css), install the browser test dependencies and run `node tests/browser/artwork.mjs`. Use `--write` to regenerate both.

## Verify the lab recording

The [saved answers](incident.run.json) come from Qwen3 4B Instruct 2507 Q4_K_M running locally through llama.cpp. The prompt, response schema, arguments, step and typed value for each request are in the recording. The [seed](incident.seed.json) is fictional. Check it or try a different destination with no running model.

```sh
./shr --app website/incident.shr playback website/incident.run.json
./shr --app website/incident.shr playback website/incident.run.json --through 2 --answer '{"team":"Checkout"}'
```

For a command copied from the browser's checkpoint inspector, save the workflow, seed and recording in one folder and run it there with `shrapnel` on your PATH.

To record fresh replies, install `llama-server` and run `./junior fetch-model` once. Then run `node examples/record-workflow.mjs website/incident.shr investigate '{"id":42}'`. It verifies `target/incident.run.json` and compares it to the checked-in file. Public data stays untouched. Inference can vary across versions and devices.

## Compile your own page

```sh
./shr --app website/example.shr page --out target/example.html
```

Use `page` for a static screen or a small decision tree. The compiler checks scenarios and example assertions, evaluates each reachable web button path from the seed, and renders one HTML document. Fragment links select a branch. **Rewind one step** returns to its parent. The browser can bookmark a result, navigate forward and back, or open a direct link with scripts disabled.

Every branch is public, even when hidden by CSS. The compiler outputs the web projection, including any data it displays. It does not bundle the program, raw seed, action arguments, agent-only evidence or database. Use only trusted programs with public content. Changing a page requires rebuilding it.

```text
screen "About" {
  nav { link "Home" to "/" }
  title "A decision you can revisit"
  link "Source" to "#code"
  image "/assets/diagram.svg" alt "Two paths from one checkpoint"
  section "code" { code raw "workspace Demo { }" }
  footer { link "Example" to "/example/" tone accent }
}
```

- The optional `--stylesheet` and `--icon` flags take root-relative paths. `--description` sets the HTML summary. Pages omit scripts by default. Use `--module /assets/site.js` to load one trusted ES module you supply. Copy linked assets to the corresponding public paths yourself.
- A fragment such as `#code` targets a named `section` in the same checkpoint. Each branch gets independent IDs. Missing and duplicate local targets fail the page build. A path like `/compare/#code` targets the initial screen on a specified page. Cross-page links require a path ending in a slash or `.html` and a valid section name. Check the destination when testing the site. A `raw` text literal leaves braces intact while still escaping HTML.
- Use a quoted site path for `link ... to` and `image`. Only ASCII letters, digits, dots, underscores, slashes and hyphens are accepted. Dot segments and computed paths are rejected. Use `link "Source" external "https://github.com/joshcirre/shrapnel"` to opt into an external HTTPS link. Use `alt ""` for a purely decorative image. The offline player shows labels without fetching assets.
- The compiler limits each page to 64 checkpoints and 4 MiB of HTML. Forms, bars and open-ended play need [the portable player](../docs/screens.md). The static renderer never opens a workflow journal or executes a remote operation.

## Check and publish

Install the dependencies in `tests/browser` as described in the [verification guide](../README.md#verify). The tests compare native and Wasm results, check the upload list and exercise keyboard navigation, history, sharing, mobile layout, local editing and accessible dialogs. Chromium, Firefox and WebKit each open a downloaded fork with networking disabled.

```sh
npm run test:page --prefix tests/browser
```

Use the existing `shrapnel-lang` project with a Pages-authorized Wrangler login. The root `wrangler.jsonc` belongs to Fire Drill. Deploy only the staged directory, from outside that configuration. These commands publish immediately to production.

```sh
./website/build.sh
output="$PWD/target/landing"
scratch=$(mktemp -d)
(
  cd "$scratch" &&
  npx --yes wrangler@4.173.1 pages deploy "$output" --project-name shrapnel-lang --branch main
)
rmdir "$scratch"
LANDING_URL=https://shrapnel-lang.pages.dev npm run test:page --prefix tests/browser
```

The remote test compares every hosted file with the rebuild and checks the content policy and missing-page status. A direct upload is independent of Git pushes. See [Cloudflare Pages Direct Upload](https://developers.cloudflare.com/pages/get-started/direct-upload/).

Geist Latin variable came from `@fontsource-variable/geist@5.3.1` under the [SIL Open Font License](assets/geist-license.txt).
