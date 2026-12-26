# Contributing to Shrapnel

Use the repository launcher (`./frag`) when changing the compiler. It builds the local source with the [pinned toolchain](rust-toolchain.toml). An installed `frag` runs the version on your PATH. The first browser build needs the `wasm32-unknown-unknown` target, which the launcher installs through Rustup.

## Try a local change

```sh
./frag test examples/frag
./frag query apps/dispatch.shr --calls route --json
./frag --app examples/frag/counter.shr pack --out target/counter.html
./frag --app examples/browser/editor.shr site --out target/editor
```

Open `target/counter.html` or `target/editor/portable/index.html` offline. Use [`blast`, `query` and affected tests](docs/inspection.md) to check a change before running it. [Compare a patch with a saved session](docs/compare.md) to find the first decision that changed.

Run `./frag dist` to build `target/dist/frag` with SQLite and all three web runtimes. The standalone executable works outside this repository.

## Find your way around

| If you want to… | Start here |
| --- | --- |
| Learn the language | [One page for whoever makes an app](docs/start.md), [syntax](docs/syntax.md), [workflows and providers](docs/workflows.md), [SQLite workspaces](docs/workspaces.md) |
| Resume an interrupted run | [Recovery and checkpoints](docs/recovery.md), [on-call fixture](examples/on-call/) |
| Build an interface | [Screens](docs/screens.md), [browser controls](docs/browser.md), [standalone HTML](docs/deploy.md) |
| Review an agent’s work | [Shared rooms](docs/sessions.md), [agent trials](docs/trials.md), [hosting](docs/hosting.md) |
| Work with Junior | [Local models](docs/junior.md), [failed checks](docs/checks.md), [incident review](docs/incident.md), [Junior plugin](integrations/junior/), [MCP](integrations/mcp/) |
| Contribute to the runtime | [Parser](src/language.rs), [interpreter](src/runtime.rs), [replay](src/play.rs), [site compiler](src/site/), [benchmarks](docs/interpreter.md), [release guide](docs/release.md) |

This repository contains the language, Frag, integrations, [small examples](examples/frag/) and [regression fixtures](tests/fixtures/). The [public site](https://shrapnel-lang.org/) and [showcase programs](https://shrapnel-lang.org/demos/) are maintained in a separate private repository alongside the desktop experiment and Worker deployment. Generated players stay out of Git.

The programs and results in [the syntax guide](docs/syntax.md) and the app in [the page for whoever makes one](docs/start.md) are tested. When you change the language, change both. `frag docs` prints that page, and new projects get it in their `AGENTS.md`. It has to stay below 14,000 letters, so add only what most apps need. `frag docs WORD` finds the rest by its headings and by [the words that people use](src/docs/words.txt). Add yours there, and a question to [the ones that are tested](src/docs/asked.txt). When a message of the compiler doesn't lead to the right spelling, add the advice to [hints.rs](src/language/hints.rs).

## Verify

Run the core checks from the repository root with Rustup and a C toolchain. The standalone build includes the WebAssembly modules used by the browser and session tests.

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked
./frag test apps examples/frag examples/refunds examples/tab examples/loans examples/hours tests/fixtures src/templates/inbox.shr
./frag test --flak
./frag dist
python3 -B release/test_kit.py
```

With Node 26, run the native integration and browser suites. Tests build temporary players and recovery pages from local fixtures. Set `BROWSERS=chromium` to select one engine.

```sh
npm ci --prefix integrations/junior
npm ci --prefix integrations/sentry
npm ci --prefix integrations/mcp
npm ci --prefix tests/browser
node --test tests/standalone.mjs tests/web.mjs tests/player.mjs tests/live.mjs tests/notify.mjs tests/change.mjs tests/desktop.mjs tests/junior.mjs tests/incident.mjs tests/bench.mjs tests/search.mjs tests/layout.mjs tests/worker-clock.mjs tests/look.mjs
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
