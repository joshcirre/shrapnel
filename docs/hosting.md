# Host a shared room

The live application uses the Rust interpreter on a trusted host. The [offline player](deploy.md) runs entirely inside one browser. Use a shared host when a proposal from one participant must be reviewed by another.

## Start locally

```sh
./frag --app tests/fixtures/fire-drill/live.shr serve --demo
```

Open [the room](http://127.0.0.1:7316/). Local demo participants can freely switch roles. For a private group, generate a new membership file and run the keyed server instead.

```sh
./frag keys
SHRAPNEL_MEMBERS="$(cat .shrapnel/members.json)" ./frag --app tests/fixtures/fire-drill/live.shr serve
```

Keep the membership file private. Its three independent random keys belong to `Lead`, `Junior` and `Viewer`. The generator refuses to overwrite existing files. Assign each participant a unique ID and key and share only their own key through a secure channel. The browser sign-in accepts the raw key. It retains it in memory until sign-out or reload. An agent host only needs its own `SHRAPNEL_AGENT_KEY`. Restart the server after editing the membership list.

### Let a reviewer download a recording

Local demo reviewers can download recordings. Keyed hosts disable downloads by default. For a new group, `./frag keys --with-export` enables them for Lead. For an existing group, add `"can_export":true` to one trusted reviewer's membership entry and update the host configuration. Only a reviewer may hold this permission. The file contains submitted inputs from every room in the deployment. Keep the original program, seed and grants separately. [Restore a verified session on a laptop](compare.md#bring-a-hosted-session-back-to-your-laptop).

### Start a specific app

The following is the generic command for any compatible screen.

```sh
SHRAPNEL_MEMBERS="$(cat .shrapnel/members.json)" \
  ./frag --app tests/fixtures/fire-drill/live.shr --db .shrapnel/team.sqlite serve --port 7316
```

To reopen the same room, use `--app .shrapnel/team.sqlite serve` with the same environment setting. Take a consistent backup before moving it. See [session semantics and limits](sessions.md).

## Live updates

Every shared room includes the [read-only subscription endpoint](sessions.md#wire-protocol). Forward both `POST /watch` and the WebSocket upgrade at `GET /watch` through your proxy. Preserve the host, origin and WebSocket protocol headers. Use HTTPS and WSS outside loopback. Exclude authorization and protocol headers from logs. The browser can still use HTTP if a proxy blocks upgrades.

Each native process or Durable Object supports 128 open subscriptions and 128 outstanding tickets. Native tickets live in process memory, so keep the ticket request and upgrade on the same replica. Local commits notify listeners immediately. While listeners are present, a native host checks for commits from other processes once per second. The Durable Object owns its journal and has no polling loop.

To measure the complete round trip, run `./frag dist` and `node bench/watch.mjs`. The benchmark starts a fresh local SQLite room, connects eight subscribers and times each proposal until the agent has its receipt and all eight readers have fetched and checked the new draft. It discards ten warmup samples and reports median and p95 over 100 revisions. This measures local server and client work before any screen rendering.

## Docker

```sh
docker build -t shrapnel:local .
SHRAPNEL_MEMBERS="$(cat .shrapnel/members.json)" \
  docker run --rm --read-only -e SHRAPNEL_MEMBERS \
  -p 127.0.0.1:7316:7316 -v shrapnel-live:/desk/.shrapnel \
  shrapnel:local --app @embedded serve --container
```

Only the database directory needs write access. Keep its persistent volume across restarts. To resume a copied room, mount the directory containing it, point `--app` at the mounted SQLite file and give the container user write access to that directory. Do not put SQLite on a shared network filesystem. The container listens on port 7316 and accepts keyed requests only. This example publishes to loopback. Terminate TLS before routing remote clients to it.

## Cloudflare Worker with a SQLite-backed Durable Object

`today()` and `now()` are the time of whoever sends the request. The browser says how far its clock is from UTC. A client that doesn't send `X-Shrapnel-Offset` gets UTC. So two people in different time zones can see a different day in one room. Each decision keeps the moment that it was made at.

```sh
./frag --app tests/fixtures/fire-drill/live.shr worker
(umask 077; printf "SHRAPNEL_MEMBERS='%s'\n" "$(cat .shrapnel/members.json)" > target/live-worker/.dev.vars)
npx wrangler@4 dev --local --config target/live-worker/wrangler.jsonc --port 7318
```

This loads the same application and browser assets in the local Workers runtime. Open [the keyed Worker](http://127.0.0.1:7318/) and sign in. The `.dev.vars` example uses the generator's single-line JSON. Keep local credentials out of production.

The generator produces a **private server bundle** with `worker.mjs`, `watch.mjs`, `shrapnel.wasm`, `program.json`, `web.json` and `wrangler.jsonc`. Never serve this directory as static files. Program source, the seed and any imported history are private deployment data. The host exports only the browser shell, its assets and the room protocol. The Worker uses one [SQLite-backed Durable Object](https://developers.cloudflare.com/durable-objects/api/sqlite-storage-api/) per deployment. All rooms in that deployment share membership and one ordered journal.

The [adapter](../integrations/realtime/session-cloudflare.mjs) uses [WebSocket Hibernation](https://developers.cloudflare.com/durable-objects/best-practices/websockets/) and [automatic keepalive replies](https://developers.cloudflare.com/durable-objects/api/state/#setwebsocketautoresponse). Only ticket digests and expiration times go in a separate SQLite table. Rotating the membership configuration invalidates pending tickets and disconnects old subscriptions before the next update. Downloaded recordings contain no subscription data. Regenerate existing bundles with the same Worker name and storage binding.

### Start from a saved room

Stop local writers or make a consistent SQLite backup. Use the desired file in place of a source program.

```sh
./frag --app .shrapnel/team.sqlite verify-session
./frag --app .shrapnel/team.sqlite worker --name team-rehearsal --out target/team-worker
npx wrangler@4 deploy --dry-run --config target/team-worker/wrangler.jsonc
```

The CLI verifies the journal and embeds it in the server bundle. A new object imports those events and verifies the digest before serving the first request. A running object preserves later decisions. It refuses a different fingerprint or an incompatible history prefix. Use a distinct deployment when changing the program. Do not upload real incidents, secrets or other sensitive material in an example bundle. Large journals may exceed Worker upload or execution limits. This is a one-time transfer. Subsequent changes on each host are independent.

For a public deployment, choose an unused Worker name with `--name`. Inspect the dry run and the generated [migration](https://developers.cloudflare.com/durable-objects/reference/durable-objects-migrations/). Configure `SHRAPNEL_MEMBERS` as a [Worker secret](https://developers.cloudflare.com/workers/configuration/secrets/) on the intended account. Deploy that configuration with Wrangler. The API fails closed without membership. Keep access limited to trusted participants. The tests run a dry run and local emulation without creating a Cloudflare resource.

### Verify parity

Use Node 26, Docker and Wrangler 4. The tests start disposable local servers and compare both hosts on each API response.

```sh
cargo build --locked
./frag --app tests/fixtures/fire-drill/live.shr worker
node --test tests/container.mjs
npm exec --yes --package=wrangler@4 -- node --test tests/worker.mjs
```

For a browser check, run `npm ci --prefix tests/browser`, `npm run browsers --prefix tests/browser` and `npm exec --yes --package=wrangler@4 -- node --test tests/browser/worker.mjs`. A Chromium reviewer and a WebKit observer receive the same update and sign out of the local Worker.

The Worker test starts from a pending native draft, adds evidence, exercises duplicate and stale requests, branches, reviews and restarts. The authorized reviewer downloads the decisions over HTTP. The CLI rebuilds a local SQLite session and checks the complete digest against the Worker's report. This path works without reading the emulator's private files. Tests run against local Wrangler.

## A single executable for local use and packaging

Use `./frag dist` for a CLI that can create projects, run tests, and generate [interactive sites](browser.md), standalone players and shared rooms. The command installs the Rust Wasm target if necessary and uses the pinned Rust toolchain. The output is `target/dist/frag`. Use `./frag dist --cloud` to include Postgres and TLS as well, at `target/cloud/dist/frag`.

```sh
./frag dist
node --test tests/standalone.mjs
target/dist/frag --app examples/browser/editor.shr site --out target/editor
target/dist/frag --app @embedded serve --demo
```

For a different bundled app, run `SHRAPNEL_EMBED=src/templates/inbox.shr ./frag dist`. This is a build setting. At runtime, `--app @embedded` always selects that program. An explicit `--app path/to/program.shr` selects another program. In a project from `frag new`, commands run from the project directory find `app.shr` and its companion seed by default. The native executable can use `site`, `pack` and `worker` with an empty PATH. Deployment tools such as Wrangler run separately.

The [container](../Dockerfile) includes the same self-contained executable for Linux. To embed the inbox starter, pass `--build-arg SHRAPNEL_EMBED=src/templates/inbox.shr` to `docker build`. The default container command opens the Desk development host. Use `--app @embedded serve --container` with credentials to start the embedded shared app.

### Smaller build for a host that only runs the app

Build one executable with the program, sibling imports, matching seed, browser UI and bundled SQLite. Choose a trusted `.shr` file at build time.

```sh
SHRAPNEL_EMBED=tests/fixtures/fire-drill/live.shr cargo build --release --locked --features embed
target/release/frag --app @embedded check
target/release/frag --app @embedded serve --demo
```

Copy the executable to a compatible operating system and architecture. A copied binary starts with its embedded seed. To carry a running session, move the SQLite file too. Credentials stay separate. Anyone who gets the executable can inspect embedded data. For a different platform, build the same application for that platform.

## Laravel Cloud and other Rust hosts with Postgres

The optional `cloud` feature includes the embedded app and a Postgres journal. The local SQLite build needs no external database drivers. The cloud host reads the [Rust runtime settings documented by Laravel Cloud](https://laravel.com/cloud/docs/deploy-guides/rust), including `PORT` and `DATABASE_URL`. Connect the repository as a Rust project, attach a new Postgres database and configure these settings.

| Setting | Value |
| --- | --- |
| Build | `cargo build --release --locked --features cloud --bin shrapnel` |
| Start | `frag --app @embedded serve --cloud` |
| Startup check | `/health` |
| `SHRAPNEL_EMBED` at build time | Defaults to `tests/fixtures/fire-drill/live.shr` |
| `SHRAPNEL_MEMBERS` at runtime | Private single-line JSON membership list |
| `SHRAPNEL_SESSION` at runtime | A stable, unique name for this application's journal, e.g. `exercise-01` |

The server listens on `[::]:$PORT`, with a default port of 3000. Keep the application behind the platform's TLS terminator. The Postgres client uses Rustls with public certificate roots and requires verified TLS for remote hosts. Cleartext requires explicit `sslmode=disable` on loopback or a local socket. The database role needs permission to create and access `shrapnel_sessions` and `shrapnel_events`. Use a dedicated database and a trusted schema. Each application replica has a local cache and one database connection. A write locks the session row, catches up on missing events, rechecks the action, and commits before acknowledging it.

A session name identifies one program and one group. Reusing a name with an incompatible program, seed or grants stops startup. Use a fresh name to start over. No private SQLite file has to survive a server replacement. To test locally with the same Postgres backend and bind only to loopback, use `serve --postgres`.

### Move a session in either direction

With `DATABASE_URL`, `SHRAPNEL_SESSION` and `SHRAPNEL_MEMBERS` set on a trusted machine, use a fresh namespace and a verified native file to seed Postgres. Stop the original writers before cutover.

```sh
target/release/frag --app .shrapnel/team.sqlite serve --postgres
```

After the import, the embedded application can resume the journal by name. To return to SQLite, run the following where the database credentials are available. The snapshot command refuses to replace an existing file.

```sh
target/release/frag snapshot --out .shrapnel/return.sqlite
target/release/frag --app .shrapnel/return.sqlite verify-session
target/release/frag --app .shrapnel/return.sqlite serve
```

To test with disposable Postgres 17 and two independent application processes, run the following. The test covers concurrent approval, restart, IPv6, a source-free working directory and migration back to SQLite. It uses Docker on the development machine. It does not provision a Laravel Cloud account.

```sh
cargo build --locked
cargo build --locked --features cloud --target-dir target/cloud
node --test tests/postgres.mjs
```
