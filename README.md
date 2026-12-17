# Shrapnel

**Write Shrapnel. Run Frag.** 🧨

**[Recover an interrupted agent](https://shrapnel-lang.pages.dev/)** · [Read the agent](apps/repair.shr) · [Try your own files](docs/recovery.md#run-junior-on-your-own-files) · [Play the demos](https://shrapnel-lang.pages.dev/demos/)

Shrapnel is a programming language for agents that can resume from a saved step. You write the agent in Shrapnel. The code it fixes can stay in its original language.

**Private alpha · 0.1.0-alpha.1** · [Install the local kit](docs/alpha.md) · [Learn the syntax](docs/syntax.md) · [Five-minute walkthrough](release/TRY.md) · [MIT license](LICENSE)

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

## Build and inspect a project

The checkout launcher uses the [pinned Rust toolchain](rust-toolchain.toml). The first browser build also needs the `wasm32-unknown-unknown` target. Run `./frag dist` for a standalone `target/dist/frag` executable with SQLite and all three web runtimes.

```sh
./frag test examples/frag
./frag query apps/dispatch.shr --calls route --json
./frag --app examples/frag/counter.shr pack --out target/counter.html
./frag --app examples/browser/editor.shr site --out target/editor
```

Open `target/counter.html` or `target/editor/portable/index.html` offline. Use [`blast`, `query` and affected tests](docs/inspection.md) to check a change before running it. [Compare a patch with a saved session](docs/compare.md) to find the first decision that changed.

## Find your way around

| If you want to… | Start here |
| --- | --- |
| Learn the language | [Syntax](docs/syntax.md), [workflows and providers](docs/workflows.md), [SQLite workspaces](docs/workspaces.md) |
| Resume an interrupted run | [Recovery and checkpoints](docs/recovery.md), [on-call fixture](examples/on-call/) |
| Build an interface | [Screens](docs/screens.md), [browser controls](docs/browser.md), [standalone HTML](docs/deploy.md) |
| Review an agent’s work | [Shared rooms](docs/sessions.md), [agent trials](docs/trials.md), [hosting](docs/hosting.md) |
| Work with Junior | [Local models](docs/junior.md), [failed checks](docs/checks.md), [incident review](docs/incident.md), [Junior plugin](integrations/junior/), [MCP](integrations/mcp/) |
| Contribute to the runtime | [Parser](src/language.rs), [interpreter](src/runtime.rs), [replay](src/play.rs), [site compiler](src/site/), [benchmarks](docs/interpreter.md), [release guide](docs/release.md) |

This repository contains the language, Frag, integrations, [small examples](examples/frag/) and [regression fixtures](tests/fixtures/). The private [shrapnel-site repository](https://github.com/joshcirre/shrapnel-site) owns the public website, showcase programs, desktop experiment and Pages deployment. Generated players stay out of Git.

## Verify

Run the core checks from the repository root with Rustup and a C toolchain. The standalone build includes the WebAssembly modules used by the browser and session tests.

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked
./frag test apps examples/frag tests/fixtures src/templates/inbox.shr
./frag test --flak
./frag dist
```

With Node 26, run the native integration and browser suites. Tests build temporary players and recovery pages from local fixtures. Set `BROWSERS=chromium` to select one engine.

```sh
npm ci --prefix integrations/junior
npm ci --prefix integrations/sentry
npm ci --prefix integrations/mcp
npm ci --prefix tests/browser
node --test tests/standalone.mjs tests/web.mjs tests/player.mjs tests/live.mjs tests/junior.mjs tests/incident.mjs tests/bench.mjs tests/search.mjs tests/layout.mjs
node examples/recover.mjs
npm test --prefix integrations/junior
npm test --prefix integrations/sentry
npm test --prefix integrations/mcp
npm run browsers --prefix tests/browser
npm test --prefix tests/browser
npm run test:incident --prefix tests/browser
```

For cross-platform checks, build the Linux image and compare its output with the host.

```sh
docker build -t shrapnel:local .
./tests/portable.sh
```
