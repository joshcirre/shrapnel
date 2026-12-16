# Host a shared room

The live application uses the Rust interpreter on a trusted host. The [offline player](deploy.md) runs entirely inside one browser. Use a shared host when a proposal from one participant must be reviewed by another.

## Start locally

```sh
./fire-drill live
```

Open [the room](http://127.0.0.1:7316/). Local demo participants can freely switch roles. For a private group, generate a new membership file and run the keyed server instead.

```sh
./fire-drill keys
SHRAPNEL_MEMBERS="$(cat .shrapnel/members.json)" ./fire-drill live
```

Keep the membership file private. Its three independent random keys belong to `Lead`, `Junior` and `Viewer`. The generator refuses to overwrite existing files. Assign each participant a unique ID and key and share only their own key through a secure channel. The browser sign-in accepts the raw key. It retains it in memory until sign-out or reload. An agent host only needs its own `SHRAPNEL_AGENT_KEY`. Restart the server after editing the membership list.

### Let a reviewer download a recording

Local demo reviewers can download recordings. Keyed hosts disable downloads by default. For a new group, `./fire-drill keys --with-export` enables them for Lead. For an existing group, add `"can_export":true` to one trusted reviewer's membership entry and update the host configuration. Only a reviewer may hold this permission. The file contains submitted inputs from every room in the deployment. Keep the original program, seed and grants separately. [Restore a verified session on a laptop](compare.md#bring-a-hosted-session-back-to-your-laptop).

### Start a specific app

The following is the generic command for any compatible screen.

```sh
SHRAPNEL_MEMBERS="$(cat .shrapnel/members.json)" \
  ./shr --app apps/fire-drill/live.shr --db .shrapnel/team.sqlite serve --port 7316
```

To reopen the same room, use `--app .shrapnel/team.sqlite serve` with the same environment setting. Take a consistent backup before moving it. See [session semantics and limits](sessions.md).

## Docker

```sh
docker build -t shrapnel:local .
SHRAPNEL_MEMBERS="$(cat .shrapnel/members.json)" \
  docker run --rm --read-only -e SHRAPNEL_MEMBERS \
  -p 127.0.0.1:7316:7316 -v shrapnel-live:/desk/.shrapnel \
  shrapnel:local --app apps/fire-drill/live.shr serve --container
```

Only the database directory needs write access. Keep its persistent volume across restarts. To resume a copied room, mount the directory containing it, point `--app` at the mounted SQLite file and give the container user write access to that directory. Do not put SQLite on a shared network filesystem. The container listens on port 7316 and accepts keyed requests only. This example publishes to loopback. Terminate TLS before routing remote clients to it.

## Cloudflare Worker with a SQLite-backed Durable Object

```sh
./fire-drill worker
(umask 077; printf "SHRAPNEL_MEMBERS='%s'\n" "$(cat .shrapnel/members.json)" > target/live-worker/.dev.vars)
npx wrangler@4 dev --local --config target/live-worker/wrangler.jsonc --port 7318
```

This loads the same application and browser assets in the local Workers runtime. Open [the keyed Worker](http://127.0.0.1:7318/) and sign in. The `.dev.vars` example uses the generator's single-line JSON. Keep local credentials out of production.

The generator produces a **private server bundle** with `worker.mjs`, `shrapnel.wasm`, `program.json`, `web.json` and `wrangler.jsonc`. Never serve this directory as static files. Program source, the seed and any imported history are private deployment data. The host exports only the browser shell, its assets and the room protocol. The Worker uses one [SQLite-backed Durable Object](https://developers.cloudflare.com/durable-objects/api/sqlite-storage-api/) per deployment. All rooms in that deployment share membership and one ordered journal.

### Start from a saved room

Stop local writers or make a consistent SQLite backup. Use the desired file in place of a source program.

```sh
./shr --app .shrapnel/team.sqlite verify-session
./shr --app .shrapnel/team.sqlite worker --name team-rehearsal --out target/team-worker
npx wrangler@4 deploy --dry-run --config target/team-worker/wrangler.jsonc
```

The CLI verifies the journal and embeds it in the server bundle. A new object imports those events and verifies the digest before serving the first request. A running object preserves later decisions. It refuses a different fingerprint or an incompatible history prefix. Use a distinct deployment when changing the program. Do not upload real incidents, secrets or other sensitive material in an example bundle. Large journals may exceed Worker upload or execution limits. This is a one-time transfer. Subsequent changes on each host are independent.

For a public deployment, choose an unused Worker name with `--name`. Inspect the dry run and the generated [migration](https://developers.cloudflare.com/durable-objects/reference/durable-objects-migrations/). Configure `SHRAPNEL_MEMBERS` as a [Worker secret](https://developers.cloudflare.com/workers/configuration/secrets/) on the intended account. Deploy that configuration with Wrangler. The API fails closed without membership. Keep access limited to trusted participants. The tests run a dry run and local emulation without creating a Cloudflare resource.

### Verify parity

Use Node 26, Docker and Wrangler 4. The tests start disposable local servers and compare both hosts on each API response.

```sh
cargo build --locked
./fire-drill worker
node --test tests/container.mjs
npm exec --yes --package=wrangler@4 -- node --test tests/worker.mjs
```

The Worker test starts from a pending native draft, adds evidence, exercises duplicate and stale requests, branches, reviews and restarts. The authorized reviewer downloads the decisions over HTTP. The CLI rebuilds a local SQLite session and checks the complete digest against the Worker's report. This path works without reading the emulator's private files. Tests run against local Wrangler.

## A single executable for local use and packaging

Use `./shr dist` for a CLI that can create projects, run tests, and generate [interactive sites](browser.md), standalone players and shared rooms. The command installs the Rust Wasm target if necessary and uses the pinned Rust toolchain. The output is `target/dist/shrapnel`. Use `./shr dist --cloud` to include Postgres and TLS as well, at `target/cloud/dist/shrapnel`.

```sh
./shr dist
node --test tests/standalone.mjs
target/dist/shrapnel --app examples/browser/editor.shr site --out target/editor
target/dist/shrapnel --app @embedded serve --demo
```

For a different bundled app, run `SHRAPNEL_EMBED=apps/triage.shr ./shr dist`. This is a build setting. At runtime, `--app @embedded` always selects that program. An explicit `--app path/to/program.shr` selects another program. In a project from `shrapnel new`, commands run from the project directory find `app.shr` and its companion seed by default. The native executable can use `site`, `pack` and `worker` with an empty PATH. Deployment tools such as Wrangler run separately.

The [container](../Dockerfile) includes the same self-contained executable for Linux. To select another trusted app under `apps/`, pass `--build-arg SHRAPNEL_EMBED=apps/triage.shr` to `docker build`. The default container command opens the Desk development host. Use `--app @embedded serve --container` with credentials to start the embedded shared app.

### Smaller build for a host that only runs the app

Build one executable with the program, sibling imports, matching seed, browser UI and bundled SQLite. Choose a trusted `.shr` file at build time.

```sh
SHRAPNEL_EMBED=apps/fire-drill/live.shr cargo build --release --locked --features embed
target/release/shrapnel --app @embedded check
target/release/shrapnel --app @embedded serve --demo
```

Copy the executable to a compatible operating system and architecture. A copied binary starts with its embedded seed. To carry a running session, move the SQLite file too. Credentials stay separate. Anyone who gets the executable can inspect embedded data. For a different platform, build the same application for that platform.

## Laravel Cloud and other Rust hosts with Postgres

The optional `cloud` feature includes the embedded app and a Postgres journal. The local SQLite build needs no external database drivers. The cloud host reads the [Rust runtime settings documented by Laravel Cloud](https://laravel.com/cloud/docs/deploy-guides/rust), including `PORT` and `DATABASE_URL`. Connect the repository as a Rust project, attach a new Postgres database and configure these settings.

| Setting | Value |
| --- | --- |
| Build | `cargo build --release --locked --features cloud --bin shrapnel` |
| Start | `shrapnel --app @embedded serve --cloud` |
| Startup check | `/health` |
| `SHRAPNEL_EMBED` at build time | Defaults to `apps/fire-drill/live.shr` |
| `SHRAPNEL_MEMBERS` at runtime | Private single-line JSON membership list |
| `SHRAPNEL_SESSION` at runtime | A stable, unique name for this application's journal, e.g. `exercise-01` |

The server listens on `[::]:$PORT`, with a default port of 3000. Keep the application behind the platform's TLS terminator. The Postgres client uses Rustls with public certificate roots and requires verified TLS for remote hosts. Cleartext requires explicit `sslmode=disable` on loopback or a local socket. The database role needs permission to create and access `shrapnel_sessions` and `shrapnel_events`. Use a dedicated database and a trusted schema. Each application replica has a local cache and one database connection. A write locks the session row, catches up on missing events, rechecks the action, and commits before acknowledging it.

A session name identifies one program and one group. Reusing a name with an incompatible program, seed or grants stops startup. Use a fresh name to start over. No private SQLite file has to survive a server replacement. To test locally with the same Postgres backend and bind only to loopback, use `serve --postgres`.

### Move a session in either direction

With `DATABASE_URL`, `SHRAPNEL_SESSION` and `SHRAPNEL_MEMBERS` set on a trusted machine, use a fresh namespace and a verified native file to seed Postgres. Stop the original writers before cutover.

```sh
target/release/shrapnel --app .shrapnel/team.sqlite serve --postgres
```

After the import, the embedded application can resume the journal by name. To return to SQLite, run the following where the database credentials are available. The snapshot command refuses to replace an existing file.

```sh
target/release/shrapnel snapshot --out .shrapnel/return.sqlite
target/release/shrapnel --app .shrapnel/return.sqlite verify-session
target/release/shrapnel --app .shrapnel/return.sqlite serve
```

To test with disposable Postgres 17 and two independent application processes, run the following. The test covers concurrent approval, restart, IPv6, a source-free working directory and migration back to SQLite. It uses Docker on the development machine. It does not provision a Laravel Cloud account.

```sh
cargo build --locked
cargo build --locked --features cloud --target-dir target/cloud
node --test tests/postgres.mjs
```
