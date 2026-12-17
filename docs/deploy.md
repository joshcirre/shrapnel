# One file, several hosts

For a screen with [browser controls](browser.md), use `site`. The [language homepage on Cloudflare Pages](../website/README.md) uses this target. Publish the combined directory for a hosted site or share just `portable/index.html` to work offline.

[Play Fire Drill](https://shrapnel-lang.pages.dev/demos/fire-drill/) or open [site/index.html](../site/index.html) directly. The file carries Shrapnel source, imported components, synthetic seeds, checked example runs, the browser renderer and a WebAssembly build of the Rust interpreter. It makes no requests for application code, fonts or data. See [publishing several players together](browser.md#publish-playable-projects-alongside-a-site) for the gallery setup.

For durable multiplayer and human approval, see [Host a shared room](hosting.md). The instructions on this page cover the offline HTML build.

## From a checkout

With Rustup and a C toolchain installed, run the launcher from this repository.

```sh
./fire-drill --port 7313
```

Open [Fire Drill](http://127.0.0.1:7313). The first build downloads the pinned Rust toolchain, dependencies and the `wasm32-unknown-unknown` standard library if missing. The development command writes `target/fire-drill/index.html`. Stop the server before rebuilding. You can also open the checked-in HTML file directly without installing anything.

After changing the examples, compiler or renderer, run the following before publishing.

```sh
./fire-drill build
node --test tests/player.mjs
```

This regenerates the checked-in `site/index.html` so a static host can publish the repository with a blank build command. Include that file in the same change as the source. The Node test compares every checkpoint in the package with the native CLI. Node is a verification tool only.

For another program, use `./frag --app path/to/app.shr pack --out target/app.html`. Add `--with path/to/another.shr` for another workspace in the same file. Each workspace must have a unique name. Optional data lives in a matching `.seed.json` file. Use `--serve --port 7316` to preview on loopback.

## Cloudflare Workers

[Workers Static Assets](https://developers.cloudflare.com/workers/static-assets/) can serve the HTML directly. [wrangler.jsonc](../wrangler.jsonc) points to `./site`. Run these commands from the repository root with Node and Wrangler 4 available.

```sh
npx wrangler@4 dev --local --port 7314
```

After stopping the preview, check the deployment plan.

```sh
npx wrangler@4 deploy --dry-run
```

For an actual publication, sign into the intended Cloudflare account, set the Worker name to one you own, then use `npx wrangler@4 deploy`. This can replace an existing Worker with that name. See the [static deployment instructions](https://developers.cloudflare.com/workers/static-assets/get-started/). No Worker script, D1 database or binding is needed.

## Laravel Cloud

Create an application from the repository using the [static website deployment guide](https://laravel.com/cloud/docs/deploy-guides/static-sites). Select **Run as a static website** at creation. Choose one setup.

| Application root | Static root | Build command |
| --- | --- | --- |
| Repository root | `site` | Leave blank |
| `site` as the [monorepo application directory](https://laravel.com/cloud/docs/monorepos) | The application root | Leave blank |

The second layout contains just `index.html`. Cloud may detect plain HTML automatically. Serve only that directory. Never select the entire repository as the public directory. Keep cache purging on deploy enabled if you expect users to see a new release immediately.

## Docker and other static hosts

Mount the site read-only on a local web server.

```sh
docker run --rm -p 127.0.0.1:7315:80 \
  -v "$PWD/site:/usr/share/nginx/html:ro" nginx:stable-alpine
```

For a portable CLI that can play and package cases in a network-disabled container, build the Rust image separately.

```sh
docker build -t shrapnel:local .
docker run --rm --network=none --read-only shrapnel:local \
  --app apps/fire-drill/checkout.shr play --agent --brief 2 2 2
tests/portable.sh
```

The test moves a checkpoint from the host to Linux, continues it there, replays it on the host, then compares the Linux-built HTML with the native interpreter. It also checks the older SQLite review and workflow paths.

## What deployment changes

Each browser replays locally. Hosting gives the file a shared address and enables checkpoint links. Progress stays in that browser unless someone exports it. There is no account system, hosted database, shared reviewer session or server-side source of truth. The existing database-backed `dev` server is a separate local authoring tool. Keep it private.

Serve HTML unchanged as `text/html`. This build uses embedded scripts, inline styles, data icons and WebAssembly. An additional site policy blocking those features or a tool that rewrites embedded scripts can stop the player from starting. The page’s own policy disables outgoing application requests.

Only bundle data every recipient may inspect. A run file must match the program and seed. A link to a different build can fail. Preserve the playable HTML when archiving an exercise. Use JSON to accept someone else's choices into your own trusted build.
