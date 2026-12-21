# Write an interactive site in Shrapnel

A `screen` describes what a visitor can read as soon as the HTML arrives. A `browser` declaration chooses which sections become interactive. Shrapnel checks the public files and generates a site for a static host plus a single HTML file you can open offline. The site is built once, so a screen that uses `today()` or `now()` is refused.

## An editor that edits itself

Save this as `editor.shr`. It is the complete application.

```text
workspace Playground {
  screen "Try Shrapnel" {
    title "Try Shrapnel"
    section "code" {
      panel { link "Read the source" to "/editor.shr.txt" }
    }
  }

  browser {
    sources "editor.shr"
    editor "code" from "editor.shr" {}
  }
}
```

With the [standalone compiler](hosting.md#a-single-executable-for-local-use-and-packaging) on your PATH, run these commands next to the file.

```sh
frag --app editor.shr check
frag --app editor.shr site --out public
```

Or try the [included example](../examples/browser/editor.shr) from a checkout with Rustup and a C toolchain.

```sh
./frag --app examples/browser/editor.shr site --out target/editor
```

Open `portable/index.html` inside the output directory. Click **Edit the example**, change `title "Try Shrapnel"` to `title missing` and press **Check code**. The compiler points to the unknown value. **Reset** restores the source. The editor checks one file in a fresh WebAssembly instance. It never executes edits or replaces the live site. Save your file and build again to publish a change.

The section name links the editor to its fallback `panel`. With scripts disabled, visitors can still read the source. With the bridge running, they can edit and check it locally. The `sources` line makes a file public, adds it to the source viewer, and embeds it in the offline copy. Both `.shr` and `.ts` files are served with an additional `.txt` suffix. TypeScript is read-only reference text.

## Publish one interrupted workflow

The [recovery screen](../tests/fixtures/recovery.shr) uses a dedicated browser control. The named section contains a stack with a badge, heading, text, action label and caption plus a sibling panel with the static example. Each stack inside the panel describes a saved step starting with zero replies. The optional notice describes the successful test result.

~~~text
recovery "run" agent "Junior"
  digest "b41a222e39f35241f4f0341d7668a60d23ff129e705a39f05783b9cb62082ca2"
  omit 3
~~~

Use a dedicated screen for recovery. The digest is the SHA-256 of the original payload. The zero-based index names the data shard to omit. The site build requires an explicitly supplied public checkpoint. A different digest, invalid shard or recording that does not stop at approval fails the build.

~~~sh
./frag --app tests/fixtures/recovery.shr site --out target/recovery-site \
  --checkpoint examples/on-call/review.shrun --checks examples/on-call \
  --lab examples/browser/palette.shr
~~~

The example uses 11 data shards. The build supports 2–64 data shards and 1–16 model replies before approval. It publishes the damaged file at `/example.shrun` and recovered agent source at `/agent.shr.txt`. The remaining shards can reconstruct the missing data. Only use public fixtures. See the [checkpoint format and limits](recovery.md#what-survives).

`--checks` enables a specific two-file JavaScript test. The compiler verifies the original, expected and test bytes against the recovered states. The reviewed test module must export `check()` returning rows of `{errors, expected, actual}`. Only these static modules run online. The browser never executes arbitrary checkpoint text. Without the modules the last step is the saved review.

`--lab` puts a second browser program at `/lab/` and uses that program for the single-file download. The [Shrapnel site](https://shrapnel-lang.org/) adds the project gallery and practice room.

### Let visitors interrupt the run

The [interactive repair](https://shrapnel-lang.org/#code) uses the optional `simulate` control included in Frag alpha.3. See [the full page source](https://shrapnel-lang.org/crash.shr.txt) and [the agent](https://shrapnel-lang.org/repair.shr.txt). The CLI can also inspect earlier published checkpoints.

~~~shrapnel
recovery "run" agent "Agent"
    digest "2b3b7ddae70d375d64567ded4356b8e7e83df6b9ca39c3c67c9173d287e87310"
    omit 3 simulate download "repair.shrun"
~~~

Use three stacks in the recovery section for running, interrupted and resumed. Each stack has one badge, title, heading, text, label and caption. Include a panel for the illustration and a row with one label per saved reply plus the next step. The first action releases the interpreter. Resume starts with empty Wasm memory, verifies the supplied checkpoint and tests the proposed copy when reviewed checks are available. The optional download name is a 1–64 character ASCII stem of letters, digits, underscores or hyphens followed by `.shrun`. Its default is `example.shrun`.

Link to a section called `#code` to switch between the illustration and highlighted calls. In the example, each code stack includes a label and the corresponding call. `#code/crashed` opens the interrupted view. The URL stores only a viewing position. The runtime always verifies the recording.

Source links to files declared in `sources` open the highlighted listing. To offer **Edit**, give the separate lab an editor and publish an identical copy of the same file from both pages. Direct links such as `/lab/#edit/repair.shr` select a source already in the manifest. They cannot import other files. The editor checks changes locally without running a modified program.

A custom theme can style `.tok-keyword`, `.tok-type`, `.tok-binding`, `.tok-arrow`, `.tok-call`, `.tok-property`, `.tok-field`, `.tok-string`, `.tok-interpolation`, `.tok-comment`, `.tok-literal`, `.tok-operator` and `.tok-punctuation`. To add color while typing, set `--shrapnel-highlight: 1` on `.edit-surface` and give `.syntax-mirror` and `.edit-source` identical font metrics, padding, sizing and scrolling. Keep the native textarea visible during text composition and in forced color mode. The [lab styles](https://shrapnel-lang.org/assets/site.css) include an example.

## Publish playable projects alongside a site

Use `--project` once per public program. Each mapping gives a directory URL and the path to a Shrapnel screen. Repeat a URL to put several screens in the same player. The first screen opens by default.

```sh
./frag --app examples/browser/editor.shr site --out target/showcase \
  --project /tickets/=src/templates/inbox.shr \
  --project /incidents/=tests/fixtures/fire-drill/checkout.shr \
  --project /incidents/=tests/fixtures/fire-drill/handoff.shr
```

Serve `target/showcase` at the root of a static host. Open `/tickets/` or `/incidents/` directly. To link from a gallery, use `link "Assign tickets" to "/tickets/"` on a public page. In a screen with an offline version, put that link inside `audience online`. The player links back to a published parent page if one exists, otherwise to the site root.

Each project page contains its expanded source, adjacent seed, checked examples, renderer and Wasm interpreter. Only include data you intend to publish. The build runs examples and scenarios before writing the output. The primary site's `portable/index.html` stays independent of the players. To take one with you, open **Share run → Save a playable copy** in that player.

The [gallery](https://shrapnel-lang.org/demos/) uses [demos.shr](https://shrapnel-lang.org/demos.shr.txt) for its layout. With a development binary, `--wasm` selects the site's playback module and `--player-wasm` selects the player module. The standalone CLI carries both.

## Publish a practice room

Use `--practice` for a screen with proposals, reviews and a session history. A visitor can try the agent and reviewer roles in a single tab. The [shipping desk](https://shrapnel-lang.org/compare/try/) is one example.

```sh
./frag --app examples/browser/editor.shr site --out target/practice \
  --practice /outbox/=examples/frag/outbox.shr \
  --practice-recordings /outbox/=tests/fixtures/outbox.recordings.json
```

Open `target/practice/outbox/index.html` in a browser, even with networking off. The page includes the session runtime used by the Worker. It compiles the program and runs its scenarios before opening an empty journal. Under **Verify replay** you can download the decisions. **Open recording** on a fresh page checks each step against the bundled program and seed. Refreshing clears the tab's journal.

The optional `--practice-recordings` argument embeds a JSON object mapping names to [input recordings](../tests/fixtures/outbox.recordings.json). Use one file per practice route. Names follow the same rules as section IDs. The compiler checks every recording by replaying it against the app. Open `index.html#run-approval` to replay the saved Outbox approval. A plain link to `index.html` starts empty. The fragment only selects a bundled name when the page loads. It cannot supply data or replace a run in progress.

Each route takes one explicit, public, single-file `.shr` program and its optional adjacent `.seed.json`. Use fictional data. The browser contains the full source, seed and role definitions. Anyone can try every role. A recording includes participant IDs and any values entered. **All bundled recordings are public**, including ones with no links. For separate users, durable storage and access control use [a hosted room](hosting.md).

Use `--session-wasm` to supply the sessions runtime explicitly. The [standalone executable](hosting.md#a-single-executable-for-local-use-and-packaging) includes it. The compiler accepts no SQLite or Worker bundle as a practice room source.

## A replay with a different ending

[Palette](../examples/browser/palette.shr) uses one saved answer and a second possible color. Its [workflow](../examples/browser/picker.shr) waits for a review before saving a swatch in preview. The example uses a scripted answer so that anyone can reproduce it.

```sh
./frag --app examples/browser/palette.shr check
./frag --app examples/browser/palette.shr site --out target/palette
```

Open `target/palette/portable/index.html`. Approve Mint, then try Cobalt. The interpreter rejects the old approval because the swatch has changed. The original run is still there. The confirmation happens in preview and makes no external write.

Here is how Palette connects the workflow to its two sections.

```text
browser {
  sources "palette.shr", "picker.shr", "picker.run.json", "picker.seed.json"
  replay "palette" from "picker.shr" {
    original "mint" history "Restored Mint"
    fork "cobalt" answer { color: "Cobalt" } label "Try Cobalt" history "Picked Cobalt"
    step "Brief" icon file show Brief()
    step "Swatch" icon check show Swatch(request.subject, review.color, approved, stale)
  }
  benchmark "speed" runs 20, 50
  history
}
```

The three workflow files share a stem. The [seed](../examples/browser/picker.seed.json) is the starting state. The [recording](../examples/browser/picker.run.json) contains the call, saved requests with replies, and pending review. Use a single-file workflow with 1–63 saved model replies followed by one review. The workflow must reach review without writes and finish in preview when approved. The optional `fork` replaces just the last reply with a record of literal values and must change the review.

Omit the `step` lines for default views of the pending requests. For custom views, give the starting state and every saved reply one `step` each. Define components above `browser`. A checkpoint component is pure and returns one `heading` and at most one each of `text`, `caption` and `label`. A label supplies a short readout for the timeline. A warning caption can use `tone warning`.

| Input | When available | Meaning |
| --- | --- | --- |
| `request.field` | After a reply | A model request argument |
| `reply.field` | After a reply | The original or replacement answer |
| `review.field` | Final step | An argument awaiting review on this branch |
| `original.field` | Final step | An argument from the recorded review |
| `reused` | Every step | Count of reused replies as `Int` |
| `approved`, `forked`, `stale` | Every step | Boolean flags for the view. A stale approval belongs to the other branch. |

The native compiler evaluates the views for the declared outcomes. It checks each field and type against the recorded workflow, tries the fork, checks the approval boundary and rejects an invalid recording. In the browser the Rust interpreter replays the actual requests, verifies each reused reply, and decides whether to accept an approval. The bridge displays the corresponding view. A shared link carries a branch name and step number. The recipient repeats the run locally and starts without approval.

## Test a code change with the same AI answers

An agent picks the Identity team. A bug in your code turns that choice into a draft for `#checkout`. Asking the model again could give you a different answer and hide the bug. The [alert example](https://shrapnel-lang.org/lab/#benchmark) runs both versions on the original answers and compares the drafts.

You can test a similar change in the [palette workflow](../examples/browser/picker.shr). Keep the original model request and change the swatch sent to the reviewer.

```sh
mkdir -p target
sed 's/Review.swatch(choice.color)/Review.swatch(Color.Cobalt)/' examples/browser/picker.shr > target/candidate.shr
./frag --app examples/browser/picker.shr playback examples/browser/picker.run.json --compare target/candidate.shr
./frag --app examples/browser/picker.shr playback examples/browser/picker.run.json --compare examples/browser/picker.shr
```

The first comparison returns `matches: false`. The original color is in `original.args.color` and the new one in `wait.args.color`. The second returns `matches: true`. A changed draft is a successful comparison, so a test script should inspect `matches`. Both runs reuse the recorded answer and stop before approval. A changed model request, an extra effect before review or a missing review fails the command. The candidate must keep the same tables and type definitions. It uses the original seed and permissions.

To add this control to a page with a replay, define a pure component above `browser` and a `benchmark` block inside it. Here is the pattern used in [lab.shr](https://shrapnel-lang.org/lab.shr.txt).

```text
component Channel(team: Text, channel: Text, matched: Bool) {
  fact "The AI picked" team
  fact "Draft addressed to" channel
  if matched { badge "Right channel" tone good }
  else { badge "Wrong channel" tone danger }
}
```

```text
benchmark "benchmark" runs 100, 1000 {
  change "Show the bug" replace "return \"#identity\"" with "return \"#checkout\""
    restore "Test the fix"
  step "Alert preview" icon route show Channel(reply.team, review.channel, matched)
}
```

The edit must match exactly once and produce a different review. Shrapnel checks both versions when building the site. The browser repeats the selected run in WebAssembly before showing its result. The component can use facts, a single badge and optional captions. It receives the final model request and reply, `original` and `changed` review fields, the selected `review` fields, `reused` and a Boolean `matched`. The timer always measures the original workflow.

## Compare decisions and test a fix

Save [example.shr](https://shrapnel-lang.org/example.shr.txt) and its revision [fixed.shr](https://shrapnel-lang.org/fixed.shr.txt) next to your page, dropping the `.txt` suffix. Save [example.seed.json](https://shrapnel-lang.org/example.seed.json), [fixed.seed.json](https://shrapnel-lang.org/fixed.seed.json) and [agent.txt](https://shrapnel-lang.org/agent.txt) beside them. Both versions start with the same order. Add the following declarations inside `browser`. Give the `order` section a fallback `panel`. Optional `heading`, `label` and `caption` elements name the order, describe the checkpoint and explain the simulation. The `project` section needs a panel with a `code raw` block containing the first task.

```text
sources "example.shr", "example.seed.json", "fixed.shr", "fixed.seed.json", "agent.txt"

compare "order" from "example.shr" {
  original "Retry duplicates the charge"
  alternative "Reading the receipt avoids a duplicate"
  metric "Total charged" prefix "$"
  action "Check the receipt"
  explain "Checking the receipt avoided a second charge."
  retest "fixed.shr" expect 48
    action "Test the fix"
    explain "The retry now checks for an existing payment."
}

prompt "project" {
  task "Fix checkout" from panel include "example.shr", "example.seed.json", "agent.txt"
  task "Review" text "Explain why this retry is safe for the sample order."
    include "fixed.shr", "fixed.seed.json"
}
```

`compare` requires two complete examples that differ only in their last decision. The compiler runs them on both the web and agent channels, and checks the named integer metric. The optional `retest` checks that both programs start with equal data. It submits the same typed decisions to the new program and verifies both totals. Each saved run remains pinned to its own source and seed.

`prompt` packages a task and the selected public source files for copying or download. It never includes an editor draft or contacts a model. Put the task for the comparison first. A visitor following the link from the retest returns to that task.

## Build a playable cube without a recording

Save this page as `keys.shr`. Save [melody.shr](https://shrapnel-lang.org/melody.shr.txt) beside it and [shrapnel.svg](https://shrapnel-lang.org/assets/shrapnel.svg) in an `assets` subdirectory. Run `frag --app keys.shr site --out target/keys`. This example uses the default styles.

```text
workspace MusicBox {
  screen "Play the cube" {
    section "keys" {
      title "Play a tune"
      stack { image "/assets/shrapnel.svg" alt "Orange cube" }
    }
  }
  browser {
    sources "melody.shr"
    assets "assets/shrapnel.svg"
    timeline "keys" voxels
      instrument "melody.shr" beats 8 demo "Eight notes make a phrase"
    sound
    history
  }
}
```

An instrument is a Shrapnel app. Its agent screen offers one form with an `Int` field called `block` until the score is full. For each chosen block it returns `Note` evidence with the block ID (1–729) and a MIDI pitch (21–108). Set `beats` from 2 to 16. The optional `demo` names a complete example of distinct blocks. The compiler tests the form, the ends of the grid and every beat of that example before building the page.

The browser maps pointer or keyboard input to blocks, draws the cube and plays the pitches. Removing a note replays the later choices on a shorter run. Rewind retains the previous take for comparison. A share link contains only the ordered block IDs, so a recipient starts silently. The downloaded run includes its fingerprint and can be replayed using `frag --app melody.shr play --agent --brief --from melody.json`.

## Add only the controls you need

The [lab source](https://shrapnel-lang.org/lab.shr.txt) combines these features. Each control uses a separate section ID. Omit a control to leave its implementation out of the generated module.

- `editor "code" from "sample.shr" { ... }` can include `success "Ready."` and preset edits such as `change "Remove a permission" replace " needs Chat.post" with "" history "Removed permission"`. Each edit starts from the original file and must have exactly one match. Presets may intentionally fail compilation.
- Inside `replay`, `change "Change the timing" replace "4810 ms" with "4811 ms" explain "The trace changed."` demonstrates a changed input. The new seed must be valid, and the old recording must fail against it.
- `benchmark "speed" runs 100, 1000` times the original workflow in batches of ten after ten warmup replays. Use distinct multiples of ten from 10 through 10,000. The measured time includes the host boundary and verification. See the [measurement method](https://shrapnel-lang.org/method.txt).
- `timeline "intro" voxels rewind "rewind."` turns a section's poster image into a draggable replay timeline. The optional rewind word must end the section title. A timeline needs either a replay or an instrument. If you declare both, visitors can switch modes. A benchmark always needs a replay.
- `sound` adds a mute control. An instrument starts with sound enabled, other pages start muted. Audio waits for a user gesture. `history` keeps a tab-local visit history. `shortcut "Rewind" "Click the last word in the headline"` describes an existing interaction in the help panel.
- `audience online { ... }` shows content on the hosted web screen and `audience offline { ... }` selects the self-contained download. `audience web` appears in both. Use `grouped(4810)` to display `4,810`.
- `styles "assets/theme.css"` replaces the default control stylesheet. Declare images and fonts with `assets "assets/mark.svg", "assets/text.woff2"`. Use root-relative asset paths in the screen and in CSS such as `url("/assets/text.woff2")`. Use `icon "assets/icon.svg"` for a favicon.
- `page "/example/" from "example.shr" description "Try the example."` adds a separate static HTML page. Put its link inside `audience online`, then use a local source link for the download. A `description` and `preview "https://example.org/card.png" alt "..."` set homepage metadata.

## Build and distribute

Use a fresh output directory or one produced by the same site. A build refuses unrelated or stale files. The JSON report lists source names and byte counts for the HTML, module, runtime and portable file.

**Everything you publish is public.** Only list files you intend to share. The compiler reads literal paths relative to the application, rejects symlinks in the public file list and limits listed source text to less than 2 MiB combined. The screen can also reveal values from its seed. Use trusted programs, assets and synthetic fixtures. Never put secrets, private prompts or real customer data into a site.

- **Hosted.** Serve the output at an origin's root. The compiler writes the HTML, `assets/site.css`, `assets/lab.js`, `assets/playback.wasm`, the public files and a Cloudflare Pages `_headers` file. Other static hosts can use the same files with equivalent HTTP headers. See [publishing](deploy.md#static-hosting).
- **Offline.** Share just `portable/index.html`. It contains the same selected bridge, a compressed interpreter, styles, linked assets and public sources. The lab uses JavaScript, WebAssembly and `DecompressionStream` in the browser. It works without a server or network.
- **With scripts disabled.** The static screen and fallback links remain. Use [`page`](syntax.md#a-page-with-a-greeting) when the entire interaction should work with scripts off. For an open-ended interactive application with mutable state and player actions, see [`pack`](screens.md).

Hosted pages add a content hash to the interpreter, browser module and stylesheet URLs. Serve the files at their original paths and preserve query strings in cache keys. The browser checks the interpreter against the SHA-256 recorded by the compiler. A failed or stale download gets one fresh request for the same build. A failed checkpoint verification never triggers a download or a switch to another interpreter.

The [generator](../src/site/bridge.rs) selects [shared JavaScript controls](../src/browser) for browser events, the DOM, canvas, audio, timing, clipboard and file downloads. Application data travels in a separate inert HTML template. A new kind of browser control requires a framework implementation. The declaration has no way to inject arbitrary scripts. A standalone `frag` binary carries the generator, controls and interpreter. You need neither Node nor a package manager to build a site.
