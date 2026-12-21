# Real-time rooms for Shrapnel

For a shared app with reviewers and agents, run `./frag --app tests/fixtures/fire-drill/live.shr serve --demo` from the repository root. Open [the reviewer](http://127.0.0.1:7316/) and run `node examples/responder.mjs --live`. A participant can leave and reconnect without losing committed work. The [session client](session.mjs) and [Cloudflare adapter](session-cloudflare.mjs) ship with `frag`. See [the agent example and protocol](../../docs/sessions.md#watch-an-agent-revise-its-work) or [generate a Worker](../../docs/hosting.md#cloudflare-worker-with-a-sqlite-backed-durable-object). This path needs no npm install.

## Timed inputs

Two players hit a pad at the same time. Keep the first note, try a different second note, then play either take from a saved run. [Jam](jam.shr) is the complete app.

The [Rust timeline](../../src/play/realtime.rs) accepts actions, indexes checkpoints, seeks by elapsed time and forks one player's moves. The host supplies identity and time. The [WebSocket client](client.mjs), [Node adapter](node.mjs) and [Cloudflare adapter](cloudflare.mjs) are replaceable. No network, storage or clock imports enter the interpreter.

## Try a fork locally

Use a checkout, Rust with the `wasm32-unknown-unknown` target, and Node.js 24 or newer. From the repository root run

```sh
rustup target add wasm32-unknown-unknown
cd integrations/realtime
npm ci --ignore-scripts
npm run build
node jam.mjs
npm test
```

[The example](jam.mjs) sends two actions at 250 ms, then changes just seat two's note from 3 to 7. The original remains available. Both outputs are ordinary Shrapnel runs. An accepted run contains the program fingerprint and typed decisions. It contains no rendered HTML, credentials, scores or accepted database rows.

```js
import {timeline} from './engine.mjs';
import {module,app} from './jam.mjs';

const take=timeline(module,app);
take.append({player:1,ms:250,fields:{note:4}});
take.append({player:2,ms:250,fields:{note:3}});
const earlier=take.seek(249); // no notes yet
const branch=take.fork({
  player:2, from:250, until:251,
  replacements:[{ms:250,fields:{note:7}}]
});
const original=take.exportRun();
const privateCopy=timeline(module,app);
privateCopy.restore(branch.run);
```

Seek includes all inputs through a millisecond. Fork edits a half-open interval, including `from` and excluding `until`. The new run preserves every other player's input and the selected player's inputs outside the interval. It rechecks the changed suffix, including cooldowns across both boundaries. A different move can invalidate a later action. The operation then fails and leaves the original intact. A failed restore also leaves the previous take intact.

The interpreter uses persistent tables so adjacent checkpoints share unchanged data. A host saves the decisions and reconstructs the index when needed. Import only a run into a trusted, already installed app. A valid replay establishes that the recorded decisions were legal, not who made them.

## Author an app

Provide `{source, seed, settings}` to the adapter. Source is one trusted, self-contained Shrapnel program. Seed is its JSON text. Both must be suitable for everyone in the room to read. Settings bind one action and a clock policy.

```js
const settings={action:'hit',players:2,duration_ms:5000,min_gap_ms:125};
```

Use an effect-free program, a page with a form, and a `pub(web, agent) spark`. This first version accepts integer fields only, so a seat can't send a date. A program that asks for the date or rolls dice needs a `clock` in its settings, such as `{now:'2026-07-31T14:05:00',seed:7}`. Every seat has that same moment for the whole round. Include `player: Int` and `ms: Int` in the spark and form. Use `require` for application bounds. Publish numeric scores as metrics and structured observations as evidence. The player can only submit fields the app currently offers.

A host may assign 2–8 seats. Each gets an equal share of 128 accepted inputs. Inputs have nondecreasing timestamps. Simultaneous arrivals from different seats keep their receipt order. The host accepts a maximum of 20 messages per second per seat, 768 characters per message, and 1,024 encoded bytes per accepted decision. An ordinary CLI replay validates the app's rules. Use the realtime timeline to also enforce the host's clock and per-seat policy. Keep the settings with the application release.

## Add live play

For a Node host, load the same program and compiled module used by the browser. Supply a self-contained page with your own controls and bundled client.

```js
import {listen} from './node.mjs';
import {module,app} from './jam.mjs';

const host=await listen({module,app,page,database:'./jam.sqlite',port:7391});
console.log(host.url); // private operator link, display locally only
```

The default address is loopback. Use a private IPv4 address explicitly for trusted LAN testing over HTTP. The default database lives in memory. Provide a path to reopen after a restart. One Node process owns each database.

The operator page reads the `host` URL fragment, immediately removes it from the address bar, and calls `createRoom(hostKey)`. It receives one opaque ticket per seat. Keep one and share the others with the intended players using `joinURL(ticket)`. A guest reads the `join` fragment and removes it too. Keep keys out of exports, request paths, analytics and logs. Never share the operator link.

```js
import {connect} from './client.mjs';
const copy=timeline(module,app);
const socket=connect(ticket,copy,(type,packet)=>{
  // Read copy.frame after a state refresh or accepted step.
  render(copy.frame,socket.state,socket.elapsed());
});
// Wire these to user gestures.
readyButton.onclick=()=>socket.ready();
noteButton.onclick=()=>socket.input({note:4});
```

The server starts a countdown once all connected seats are ready. It assigns the authenticated seat and elapsed milliseconds on receipt. Only committed decisions are broadcast. Reconnect restores the latest accepted journal. A rematch needs all seats to opt in again. Save before rematch. The guest has no command to install code, replace state, commit a fork or set the clock. Clone `copy.exportRun()` into another timeline for private analysis.

## Cloudflare

With Wrangler 4 on your path, run `npm run test:worker` here after `npm run build`. Two clients connect to a local Durable Object, submit notes and reconnect after a Worker restart. The test changes one note in a private fork and fetches the shared recording again to check that it stayed intact. It uses temporary credentials and never deploys.

The optional [Worker adapter](cloudflare.mjs) uses one SQLite-backed Durable Object per invited room. Bundle your trusted page, program and Wasm with this entry point.

```js
import {durableRoom,worker} from './cloudflare.mjs';
import module from './shrapnel.wasm';
import app from './program.json';
import page from './game.html';
export class LiveRoom extends durableRoom({module,app}) {}
export default worker({page,app});
```

Bind `ROOMS` to `LiveRoom` with a `new_sqlite_classes` migration. Set the secret `ROOM_KEY` to 24 random bytes encoded as 48 lowercase hex digits. Supply it privately to the operator. The Worker checks invitations before looking up a room. It uses [WebSocket hibernation](https://developers.cloudflare.com/durable-objects/best-practices/websockets/) and [SQLite storage](https://developers.cloudflare.com/durable-objects/api/sqlite-storage-api/). Socket attachments carry the seat number. On wake, the app reconstructs its state from storage and revalidates the run.

This is an experimental private-room interface. Possession of a link controls its seat. Reopening it takes the seat over. Rooms expire after an hour. Server receipt time includes network delay. There is no lag compensation, public matchmaking, multi-tenant authorization, or protected leaderboard. Add a creation quota, service-level rate limits and an identity policy before opening a public service. For proposals, approval gates, durable external effects or protected application data, use [shared review sessions](../../docs/sessions.md).
