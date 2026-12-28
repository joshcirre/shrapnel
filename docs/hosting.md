# Share an app with people

One computer runs the app. Everybody else opens it in a browser, on a phone or a computer, and has a key of their own. So the history says who did what, and one person can leave without the others noticing.

```sh
frag keys --out members.json Ana Ben "Zoë van der Berg" --links http://192.168.1.20:7420
frag --app app.shr serve --members members.json --lan --port 7420
```

Give each person their link from `members.links.txt`, and only their own. Whoever opens it is signed in. That is all they do. The host has to keep running, and it saves everything in `.shrapnel` or in the file after `--db`. To start it again, use the same command.

To look at an app alone, with a few made-up people, run `frag --app app.shr serve --demo`. Nobody else can open that. To give somebody an app that only they use, [make a packaged app](desktop.md).

### Before real people use it

- **Leave out the invented rows.** A new session begins with [`app.seed.json`](syntax.md#the-first-rows), and the host says how many rows that are. Keep what you made up in `app.demo.json`, which only `serve --demo` opens. For rows that only this group has, such as who is in the team, write `--seed team.json`.
- **If the app looks up who somebody is**, those rows have to name the same people as the keys. Otherwise nobody can do anything. Look at it as one of them: `frag look app.shr --seed team.json --me Ana`.
- **Later changes** in the seed file change nothing for a session that began. Add a person on the page, so give the app an action for that.

## Keys and links

```sh
frag keys --out members.json Ana Ben --agent Helper --observer "Screen in the hall"
frag keys --out members.json --add Cleo
frag keys --out members.json --remove Ben
frag keys --out members.json --links https://desk.example.org
```

- A name has 1 to 60 letters, and spaces are fine. Two names that only differ in capitals are the same one. It is the name that people see in the history, and what [`me()`](syntax.md#who-does-it) gives in the app. So write it the same way in the rows.
- Whoever you only name can use the whole app, and can approve what waits for approval. What an `--agent` does waits until a person approves it. An `--observer` only looks, and sees no buttons. What stands in `audience web:` isn't on their page, so leave that out around what a screen on the wall has to show.
- A keypad, a sensor or a script is a `--device`. It has no page, and can only [call](calls.md#a-key-for-a-device) what is there for it.
- `--links` writes a file with a link for each of them, or for a device the key to send along, next to the file with the keys. The address is how they open the app. After that, `--add` and `--remove` change both files.
- `serve --members` notices when the file changes. Somebody new can come in at once, and whoever left is signed out at once. Nobody else has to do anything. If the file is gone or can't be read, the host says so and keeps the people it had.
- For somebody who lost their link, or whose link somebody else has seen, write `--remove Ana --add Ana`. That gives a new key, and the old one does nothing anymore. Never give the name of somebody who left to another person.
- Both files are secret, and only you can read them. `frag new` leaves `members*.json` and `*.links.txt` out of Git. Don't put a key in a log, a chat or a prompt.

Without names, `frag keys` makes `Lead`, `Junior` and `Viewer`, a reviewer, an agent and an observer. Up to 128 people and agents fit, and one of them has to be a reviewer. `SHRAPNEL_MEMBERS` takes the text of such a file instead of `--members`, for a container or a service. That one is read once, when the host starts.

### How people sign in

A link such as `http://192.168.1.20:7420/#key=…` has the key behind the `#`. A browser doesn't send that part to anybody, and the page takes it out of the address at once. The device remembers the key, so a reload or a new tab is signed in already. Whoever has no link types their key once, or pastes the whole link. **Sign out** forgets it, in every tab.

- **A shared computer.** Whoever comes next is still signed in as the one before, until that person presses **Sign out**. The browser can also keep the link in its own list of visited pages. On a computer of many people, use a private window, or type the key. For a screen that everybody uses, make a name for the screen.
- **Whoever has the link is that person.** So send it to them alone. If somebody else is signed in on a device already, a link asks before it changes that.

### What they see

People get the page of the app with a bar at the bottom: Undo, Redo, History, their name and Sign out. If somebody uses a `draft`, or an agent asks for something, whoever can approve that sees it above the page. Whoever asked sees that it waits, and what came of it. Nobody approves what they asked for themselves, so an app with a `draft` needs two people.

A `draft` fits when little waits at once. Each person can have one that waits, and asking for something else takes its place. If something that it read has changed since, nobody can approve it, and whoever asked has to ask again. `get` reads one row, but `count`, `sum` and `for` read the whole table. So in an app for days off that counts who is away, one approval puts every other request out of date. There, let one `spark` add a row with the request, and let another one agree to it, as in [the app for days off](syntax.md#who-does-it).

Rooms, forks, step numbers and **Verify replay** are for the maker of the app. They are in `serve --demo`. Add `--rooms` to have them on a host with keys, for everybody.

If two people use the app at the same time, each sees what the other did right away, also while they type. [What counts then](sessions.md#two-people-at-once) is up to the rules of your actions.

## On your own network

`--lan` lets others on the same network open the app. It finds the address of this computer and prints it. If that is the wrong one, write it as `--lan=192.168.1.20`. For a link that keeps working, let the router give this computer the same address every time. A firewall on this computer can ask whether it may take connections.

There is no HTTPS then. Whoever is on the same network could listen in, read a key and use it. So do this at home or in a small office, and not on the Wi-Fi of a café.

The host takes requests for any address in numbers, and for no name. A page of another site can't use it. If your network has a name for this computer, add it: `--lan --host kitchen.local`. On a computer with several networks, `SHRAPNEL_LISTEN=192.168.1.20` in front makes the host listen on that one only.

## On the internet

Put a proxy with HTTPS in front of it, and say what others call it.

```sh
frag --app app.shr serve --members members.json --host desk.example.org --port 7420
```

The app itself only listens on this computer, at `127.0.0.1:7420`. Send the requests there, with the WebSockets of [live updates](#live-updates). The `Host` that the app gets can be your name or `127.0.0.1:7420`. With Caddy, this is the whole configuration, and it gets the certificate too.

```text
desk.example.org {
    reverse_proxy 127.0.0.1:7420
}
```

The host packs what it sends with gzip, and a browser keeps the script and the style until you use another version of Frag. So the proxy has nothing to add for that.

A key has 140 random bits, so nobody guesses one. The host itself has no limit on how often somebody tries. In a container, use `--container` instead, which listens on every interface. It can go with `--host`.

## Whose clock

On a host with keys, `today()` and `now()` are the time of the host, for everybody. So a deadline is the same for all of them, wherever they are and whatever their phone says. When it starts, it prints what time that is. A server often has UTC. Put the time zone in front.

```sh
TZ=Europe/Amsterdam frag --app app.shr serve --members members.json --lan
```

`serve --demo`, a [packaged app](desktop.md#dates-and-the-clock) and a [Worker](#cloudflare-worker-with-a-sqlite-backed-durable-object) go by the device of each person.

### Let a reviewer download a recording

Local demo reviewers can download recordings. Hosts with keys don't allow that by default, and the button is on the page with `--rooms`. In a new file with keys, `--with-export` allows it for the first name. In an existing one, add `"can_export":true` to one trusted reviewer. Only a reviewer may hold this permission. The file contains submitted inputs from every room in the deployment, with who made them. That is also so for an app that uses `me()` and [shows people only their own steps](syntax.md#who-does-it). So don't give this permission to anybody who shouldn't read all of it. Keep the original program, seed and grants separately. [Restore a verified session on a laptop](compare.md#bring-a-hosted-session-back-to-your-laptop).

### Where it is saved

```sh
frag --app app.shr --db .shrapnel/team.sqlite serve --members members.json --port 7420
```

To go on with the same session, start it with `--app app.shr --db .shrapnel/team.sqlite` again, or with `--app .shrapnel/team.sqlite`. Take a consistent backup before moving it. If you change the app, add `--upgrade`, which [moves the session first](upgrades.md#in-one-step) if every past decision stays as it was. See [session semantics and limits](sessions.md).

## Live updates

Every shared room includes the [read-only subscription endpoint](sessions.md#wire-protocol). Forward both `POST /watch` and the WebSocket upgrade at `GET /watch` through your proxy. Preserve the origin and WebSocket protocol headers. Use HTTPS and WSS, except on [your own network](#on-your-own-network). Exclude authorization and protocol headers from logs. The browser can still use HTTP if a proxy blocks upgrades.

Each native process or Durable Object supports 128 open subscriptions and 128 outstanding tickets. Native tickets live in process memory, so keep the ticket request and upgrade on the same replica. Local commits notify listeners immediately. While listeners are present, a native host checks for commits from other processes once per second. The Durable Object owns its journal and has no polling loop.

To measure the complete round trip, run `./frag dist` and `node bench/watch.mjs`. The benchmark starts a fresh local SQLite room, connects eight subscribers and times each proposal until the agent has its receipt and all eight readers have fetched and checked the new draft. It discards ten warmup samples and reports median and p95 over 100 revisions. This measures local server and client work before any screen rendering.

## A model that answers

A [fuse on a page](syntax.md#a-fuse-on-a-page) can ask a model, and an app itself can't reach one. Give the server a command that can.

```sh
frag serve --members members.json --answer './answer.sh'
```

It runs once for each open question to a signal with `= model` or `= read`, up to four at a time. It reads one line of JSON, and prints the reply as JSON and nothing else. The page never waits for it.

```json
{"room":"main","name":"assign.suggest","id":1,"instruction":"Pick a teammate for this ticket.","args":{"title":"Fix login"},"schema":{"type":"object","properties":{"name":{"type":"string"}},"required":["name"],"additionalProperties":false}}
```

```json
{"name":"Maya"}
```

- `instruction` and `schema` come from the program, and `args` can have anything that people typed. Most providers take the schema as it is.
- **A reply that doesn't fit** changes nothing. The command runs again after 1, 10, 60 and 600 seconds, with the reason in `problem`, such as `Name somebody.` from a `require`. The same goes if it fails or takes more than five minutes. After that the question stays open until somebody answers it on the page, presses **Ask again** there, or the server starts again.
- **The page says so too.** Whoever can use the app reads that there is no answer yet, and the words of a `require` that turned one away. In an app that uses `me()` only the person who asked reads that. What went wrong with the command itself is only in the terminal of the server.
- The history has `Model` as who did it. It can't answer a signal with `= approval` or `= manual`. Only a person does that.
- The command has the rights and the environment of the server, so keep the key of your provider there. No page and no program can see it.

## Tell people who aren't there

A page can [`notify`](syntax.md#tell-somebody) somebody. With the page open their browser does that. For everybody else, give the server a command.

```sh
frag serve --members members.json --notify './notify.sh'
```

It runs once for each new text on somebody's page, up to four at a time, and reads one line of JSON. How it reaches them is up to you: a mail, a chat or a push service.

```json
{"app":"Plants","person":"Ada","text":"Water the fern."}
```

This one sends a mail. `people.txt` has a name, a tab and an address on each line.

```sh
#!/bin/sh
read -r notice
word() { printf '%s' "$notice" | jq -r "$1"; }
to=$(awk -F '\t' -v who="$(word .person)" '$1 == who { print $2 }' people.txt)
[ -z "$to" ] || word .text | mail -s "$(word .app)" "$to"
```

- **Who.** Everybody in the list of members has a page, except for a device. The server looks at each after every step, and once a day or a minute if the page depends on that. Only the main room counts.
- **Once.** What people were told is in a file next to the session, such as `Plants.session.told.json`, so a restart repeats nothing. After a sudden stop one can come twice.
- **If it fails** or takes more than five minutes, it runs again after 1, 10, 60 and 600 seconds. Then it gives up on that one and says so.
- Somebody with the page open gets both. `person` is the name on their key.
- A text can have what people typed, so treat it as text and never as a part of a command.

It isn't there with Postgres or a Cloudflare Worker. With `--demo` it is for the two people, Lead and Maya.

## Docker

```sh
docker build -t shrapnel:local .
SHRAPNEL_MEMBERS="$(cat .shrapnel/members.json)" \
  docker run --rm --read-only -e SHRAPNEL_MEMBERS \
  -p 127.0.0.1:7316:7316 -v shrapnel-live:/desk/.shrapnel \
  shrapnel:local --app @embedded serve --container
```

Only the database directory needs write access. Keep its persistent volume across restarts. With `--members /desk/.shrapnel/members.json` instead of `SHRAPNEL_MEMBERS`, people can come and go without a restart. Put the file on that volume, where the container user can read it. Add `-e TZ=Europe/Amsterdam` for [the right time](#whose-clock). To resume a copied room, mount the directory containing it, point `--app` at the mounted SQLite file and give the container user write access to that directory. Do not put SQLite on a shared network filesystem. The container listens on port 7316 and accepts keyed requests only. This example publishes to loopback. Terminate TLS before routing remote clients to it.

## Cloudflare Worker with a SQLite-backed Durable Object

`today()` and `now()` are the time of whoever sends the request. The browser says how far its clock is from UTC. A client that doesn't send `X-Shrapnel-Offset` gets UTC. So two people in different time zones can see a different day in one room. With `worker --zone Europe/Amsterdam` everybody gets the time of that place. Each decision keeps the moment that it was made at.

People get [the same page](#what-they-see) as on a native host. `worker --rooms` shows them the rooms as well.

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
