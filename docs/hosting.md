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

The Worker test starts from a pending native draft, adds evidence, exercises duplicate and stale requests, branches, reviews and restarts. It takes a consistent backup from Wrangler's local SQLite database and reopens it with the native CLI. This test uses the emulator's storage layout. It does not implement an export API for a remote Cloudflare account.
