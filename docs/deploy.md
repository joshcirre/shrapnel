# Publish a standalone player

Use `pack` to share one or more Shrapnel programs in an offline HTML file. A player carries the expanded source, synthetic seed data, checked example runs, browser renderer and the WebAssembly interpreter. It makes no requests for application code, fonts or data.

For a screen with [browser controls](browser.md), use `site`. It produces a hosted directory and a standalone `portable/index.html`. For durable multiplayer and human approval, see [Host a shared room](hosting.md). The [public gallery](https://shrapnel-lang.pages.dev/demos/) and [Pages build](https://github.com/joshcirre/shrapnel-site) live separately.

## From a checkout

With Rustup and a C toolchain installed, build the three regression exercises together.

```sh
./frag --app tests/fixtures/fire-drill/checkout.shr pack --title "Fire Drill" \
  --with tests/fixtures/fire-drill/handoff.shr \
  --with tests/fixtures/fire-drill/impact.shr \
  --out target/fire-drill/index.html
node --test tests/player.mjs
```

Open `target/fire-drill/index.html` locally. To test that exact file, use `PLAYER=target/fire-drill/index.html node --test tests/player.mjs` after building the debug CLI. Without `PLAYER`, the test creates a temporary player and compares its checkpoints with native execution.

For another program, run `./frag --app path/to/app.shr pack --out target/app.html`. Add `--with path/to/another.shr` for another workspace in the same file. Each workspace must have a unique name. Optional data lives in a matching `.seed.json` file. Add `--serve --port 7313` to preview on loopback.

## Static hosting

Publish only the generated directory. For this example, use `target/fire-drill` as the document root. Rebuild it whenever the Shrapnel program, seed, compiler or renderer changes. The [Fire Drill deployment configuration](https://github.com/joshcirre/shrapnel-site/blob/main/demos/fire-drill/wrangler.jsonc) belongs to the separate showcase repository.

To preview the export on a local web server, mount the output read-only.

```sh
docker run --rm -p 127.0.0.1:7315:80 \
  -v "$PWD/target/fire-drill:/usr/share/nginx/html:ro" nginx:stable-alpine
```

## Linux CLI

Build the language image to play and package cases in a network-disabled container. Mount the fixtures read-only.

```sh
docker build -t shrapnel:local .
docker run --rm --network=none --read-only \
  -v "$PWD/tests/fixtures:/desk/tests/fixtures:ro" shrapnel:local \
  --app tests/fixtures/fire-drill/checkout.shr play --agent --brief 2 2 2
./tests/portable.sh
```

The portability suite moves a checkpoint from the host to Linux, continues it there, replays it on the host and compares the generated HTML and browser bundles. It also checks SQLite review and workflow paths.

## What deployment changes

Each browser replays locally. Hosting gives the file a shared address and enables checkpoint links. Progress stays in that browser unless someone exports it. There is no account system, hosted database, shared reviewer session or server-side source of truth. The existing database-backed `dev` server is a separate local authoring tool. Keep it private.

Serve HTML unchanged as `text/html`. This build uses embedded scripts, inline styles, data icons and WebAssembly. An additional site policy blocking those features or a tool that rewrites embedded scripts can stop the player from starting. The page’s own policy disables outgoing application requests.

Only bundle data every recipient may inspect. A run file must match the program and seed. A link to a different build can fail. Preserve the playable HTML when archiving an exercise. Use JSON to accept someone else's choices into your own trusted build.
