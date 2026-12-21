# Shared rooms

A room lets several participants inspect the same evidence and review proposals against a single journal. One server holds the trusted program, the seed and the grants. A browser, a terminal and a model harness can all take part. [Fire Drill](../tests/fixtures/fire-drill/live.shr) is a runnable example.

For simultaneous inputs in a short, effect-free app, try the [real-time room plugin](../integrations/realtime/README.md). It can replay a recording and change one participant’s inputs in a private copy.

## Try it with two windows

```sh
./frag --app tests/fixtures/fire-drill/live.shr serve --demo
```

Open [the reviewer](http://127.0.0.1:7316/) and [the simulated responder](http://127.0.0.1:7316/?as=agent). Try the following.

1. On the responder screen, request approval. The form's suggestions come from the current data. The reviewer can inspect the message, the proposed effect and the projected metrics. The update count stays at zero.
2. As the reviewer, receive a late batch. Both screens show the third customer and the stale draft. An API client trying to approve it gets `409 stale_proposal`. Asking for a fresh draft recalculates the count.
3. Approve the revised message and select **Verify replay**. Return to the first draft through **Room history**. Fork there. The new room retains the history and clears pending approvals. Submit again, then hand off to Maya. The decision can still be approved.
4. Choose **View Shrapnel** to inspect the actual program, executable scenarios and the evidence visible to an agent at that checkpoint. This source viewer is limited to the loopback demo.

**Run demo agent** submits the only available agent choice when all its fields have defaults. No model runs. The public agent operations also work with [Junior](../integrations/junior/README.md) and [MCP](../integrations/mcp/README.md).

## Watch an agent revise its work

Start a fresh room with the command above. Keep the reviewer open. In another terminal, run `node examples/responder.mjs --live` with Node 24 or newer. The [responder](../examples/live.mjs) counts two affected customers and sends a draft. Click **Receive a late batch**. The responder wakes up, reads the new evidence and replaces its draft with a count of three. You still decide whether to approve. Both versions remain in **Room history**.

Approve the revised draft. In **Room history**, open step 1, choose **Fork here** and name the room `alternate`. Start a new responder in that room.

```sh
SHRAPNEL_ROOM=alternate node examples/responder.mjs --live
```

This copy starts before the late batch. Approve the new draft and switch between rooms. The original reports three customers and the fork reports two. **Verify replay** checks all seven saved decisions across both rooms. No messages leave this simulation.

`frag serve` and `frag worker` include WebSocket updates for shared rooms. The app needs no socket code. Earlier checkpoints stay where you opened them. If new evidence arrives while you type, **Review changes** brings it in and keeps your edits. Pressing another button keeps them too, as long as their form is still on the page. Only the form you send starts over.

### Connect another agent

Use the [session client](../integrations/realtime/session.mjs) alongside the existing HTTP agent client. Run this example from the repository root on a loopback demo. Set the URL and credential in the host, outside the model's input.

```js
import {roomClient} from './integrations/junior/room.mjs';
import {watchSession} from './integrations/realtime/session.mjs';

const url = 'http://127.0.0.1:7316';
const agent = roomClient({url, demo: true});
const changes = watchSession({url, authorization: 'Demo agent'});
try {
  const first = await agent.observe();
  let next = first;
  while (next.at === first.at) {
    await changes.waitAfter(next.cursor);
    next = await agent.observe();
  }
  console.log('Room advanced to step', next.at);
} finally {
  changes.close();
}
```

`cursor` counts commits across the session. `at` identifies a step in one room. A fork can advance the cursor while your room stays at the same step. Always use the `at` from a fresh observation when proposing a change. The example waits through updates in other rooms.

### Wire protocol

1. Send an empty `POST /watch` with the same `Authorization` header as `/api`. The host returns `{"ticket":"…"}`. A ticket expires in 15 seconds and permits one subscription.
2. Open a same-origin WebSocket at `/watch` with protocols `['shrapnel.watch.v1', 'ticket.' + ticket]`. The server selects only `shrapnel.watch.v1`. Keep credentials and tickets out of URLs and logs.
3. The first frame gives the current head, for example `{"cursor":7}`. Further frames announce committed changes. A slow client may skip intermediate numbers. Read `observe` or request `{"op":"view","room":"main","since":6}` with the last cursor you applied. Only the HTTP response supplies the authorized contents. Use room history to inspect intermediate decisions.
4. The only application message accepted from a socket is the text `ping`, answered with `pong`. Proposals, approvals and retries stay on `POST /api`. A refused proposal, preview or repeated receipt creates no new event.

The client exchanges a fresh ticket after disconnects and backs off between attempts. Its `onCursor` callback receives the initial number on every connection. `waitAfter` resolves immediately if the socket is already ahead. It returns `null` on close or after a second without a working subscription so the caller can refresh over HTTP. A rejected credential ends the subscription and calls the optional `onUnauthorized` callback.

## Write a decision

The existing types, [component system](screens.md), action checks and effect providers apply in shared rooms. An action exposed to the web can be applied directly by a reviewer. Declare a `proposal` for a change that always needs a separate reviewer.

```text
expose agent
proposal notify(customers: Int, minutes: Int, message: Text)
  needs traffic.read, updates.write, Support.post {
  let update = updates.get(1)
  require not update.sent else "Support has already received the update."
  require customers == traffic.count(customer: true) else "Count customer accounts again. Exclude the monitor."
  require minutes >= 5 and minutes <= 15 else "Choose a follow-up in 5 to 15 minutes."
  require message != "" else "Give support an update."

  updates.update(1, sent: true, customers: customers, minutes: minutes, message: message)
  emit Support.post(customers, minutes, message)
}
```

Display different controls to the responder and reviewer. The interpreter supplies field types from the declaration. A `default` is a suggestion. Each submission still includes every editable value. A `bind` value comes exclusively from the host.

```text
audience agent {
  let count = traffic.count(customer: true)
  form "Request approval" -> notify {
    field customers "Customer accounts" default count
    field minutes "Next update in minutes" default 10
    field message "Message" default "Exports are failing for {count} accounts."
  }
}
audience web {
  button "Receive a late batch" -> late_batch()
}
```

- A reviewer sees `web` controls. The server checks the chosen action, its grants and every argument. A reviewer cannot approve or return their own proposal.
- An agent sees `agent` controls. In a shared room **every agent decision goes to review**, including a regular `action`. An agent cannot approve, reject, fork or verify.
- An observer sees common elements, history and reviews. No actions are available.
- An application containing `proposal` requires a shared host. The offline player rejects it. For a program that needs to pause for a real provider answer, use the [workflow host](workflows.md). Live Fire Drill uses `provide { Support.post: preview }`. Approval records an update inside the simulation and does not contact support.

## Test a conversation

Place a `scenario` alongside the program's actions and screen. `agent` and `human` choose actions visible to their role at that step. `approve` and `reject "reason"` use a different reviewer. Every scenario starts from a fresh seed and replays its completed journal.

```text
scenario "A wrong follow-up interval leaves the original draft intact" {
  agent notify(customers: 2, minutes: 10, message: "Checking CSV exports.")
  agent notify(customers: 2, minutes: 30, message: "Checking CSV exports.")
  expect blocked "Choose a follow-up in 5 to 15 minutes."
  expect pending
  approve
  expect "Updates sent" == 1
}
```

| Assertion | What must happen |
| --- | --- |
| `expect blocked "reason"` | The immediately preceding `agent` or `human` decision fails validation with exactly this message. The room stays at the same step. `frag test` fails if the message is a mistake in the app, such as a division by zero. |
| `expect pending` | Exactly one draft is still reviewable. |
| `expect preview Queue.assign(ticket: 43, team: Team.Identity, urgent: true)` | One fresh draft contains exactly one preview of the named effect with these typed arguments. |
| `expect stale` | An attempt to approve the only draft returns `stale_proposal`. |
| `expect clear` | The review queue is empty. |
| `expect "Updates sent" == 1` | The metric on the reviewer's screen has that value. |

Run `./frag test tests/fixtures/fire-drill/live.shr` for the five live cases. Use `./frag test tests/fixtures/fire-drill --json` for every live scenario and offline example. `suites[].tests[]` contains the kind, name, pass status and a diagnostic for failures. Source locations are one-based. `./frag test` searches `apps/` recursively. Explicit files and directories also work. Imported modules are checked through the programs that use them. Workspaces without cases still have their program and seed checked.

To check the actual follow-up time and wording, use the values the responder proposed. `draft` is in scope inside `expect preview` for the pending action. All arguments are checked against the effect signature. A missing or duplicate preview of that effect fails the test. Other named effects are independent.

```text
expect preview Support.post(customers: 3, minutes: draft.minutes, message: draft.message)
```

Use [`./frag --app tests/fixtures/fire-drill/live.shr trial`](trials.md) to have an external agent answer the same scenario, including interruptions by the human. The runner can save a verified session and grade the declared outcomes. Use [`record` and `compare`](compare.md) to test a code change against a prior session.

### What invalidates a draft

The host simulates the action and records the row revisions it observed, table membership for scans, the offered control, its bound arguments and defaults, the proposed writes and the effects. Unrelated writes can advance the room without invalidating the draft. The host checks those dependencies again before approval. It repeats the action and requires matching evidence and effects. Changing a row back to its old value still changes its revision.

The interpreter cannot tell whether an arbitrary sentence is true. If a fact matters, make the action read it and write a guard. A model seeing something on its screen does not create a dependency on every record in that screen. A guard on a field does not validate unrelated free text. Every participant can see the editable values in shared reviews, preview payloads, review feedback and history. Use fictional data here.

## Agent protocol

The transport accepts JSON over `POST /api`. The server authenticates participants independently of the payload. Use `Authorization: Demo agent` on the loopback demo, or `Authorization: Bearer …` with a dedicated agent credential on a keyed host.

```sh
curl -sS http://127.0.0.1:7316/api -H 'Authorization: Demo agent' --json '{"op":"observe"}'
```

Use the returned `at` and current `choices`. Numbered choices are local to a checkpoint. A unique action name works too. On a fresh Fire Drill, try the decision first.

```sh
curl -sS http://127.0.0.1:7316/api -H 'Authorization: Demo agent' --json '{
  "op":"preview", "at":0, "choice":"notify",
  "fields":{"customers":2, "minutes":10, "message":"CSV exports are failing for two accounts."}
}'
```

`preview` runs the same validation and simulation as a proposal. It shows changes to visible metrics, the payloads of effects declared as `preview` and the ID of any draft this would replace. No draft is submitted, replaced or reserved. The preview sends data to the host but appends nothing to the room journal. **Preview impact** in the agent form runs this operation too. New evidence can arrive before you submit. If you get `stale_checkpoint`, observe again and reconsider the input.

Send the same decision for review when ready.

```sh
curl -sS http://127.0.0.1:7316/api -H 'Authorization: Demo agent' --json '{
  "op":"propose", "at":0, "choice":"notify",
  "fields":{"customers":2, "minutes":10, "message":"CSV exports are failing for two accounts."}
}'
```

The event is `proposed` or `revised`. Its step is the proposal ID. Only a reviewer can apply it. Repeat an identical proposal after a network failure to recover the same receipt. The host deduplicates the room, checkpoint, choice and sorted arguments per actor. Only one current draft is kept per author in each room. All three agent operations default to room `main` and refuse reviewer credentials.

## Reviewer and browser protocol

The same endpoint serves the browser. Examples below assume a fresh room and the currently visible controls. `change` requires the exact checkpoint and a unique request ID of up to 48 characters, starting with an ASCII letter or digit. The remaining characters can also include dots, underscores and dashes. Use a UUID. To recover a lost response, repeat the original request with the same ID. Reusing an ID with different content is an error.

```json
{"op":"view","room":"main"}
```

```json
{"op":"change","room":"main","at":1,"id":"lead-1","action":{"kind":"choose","choice":"late_batch"}}
```

```json
{"op":"change","room":"main","at":3,"id":"lead-2","action":{"kind":"approve","proposal":3}}
```

```json
{"op":"change","room":"main","at":1,"id":"lead-3","action":{"kind":"fork","name":"alternate"}}
```

- `view` accepts `at` to inspect old evidence, `brief:true` for text or `since` with a cursor previously returned for this room. A cursor covers all rooms in the session. The browser follows [WebSocket updates](#wire-protocol) and uses conditional reads while disconnected. A view includes up to 20 recent events, or four in a brief view. Inspect earlier checkpoints for older events.
- `reject` takes `proposal` and `reason`. A fork is the only change allowed from a historical checkpoint. A fork inherits the prefix and adds a fork event. A room's step and the global journal sequence can differ.
- `{"op":"verify"}` requires a reviewer. Replay checks the stored decisions, actor, observations, effects and hash chain against the program and seed.
- **Download recording** requires [explicit reviewer access](hosting.md#let-a-reviewer-download-a-recording) on keyed hosts. A full browser view advertises `can_export: true` when allowed. After a successful verification with at least one event, send `{"op":"recording","after":0,"through":N,"digest":"HASH"}` with the report's event count and final digest. Each response contains `format`, `fingerprint`, `events`, `digest` and a page of `steps`. Keep the first four fields fixed. Append consecutive steps and set `after` to the last sequence number for each subsequent request until it reaches `N`. Only save the complete object. Preserve exact strings and use compact JSON. [Restore the result](compare.md#bring-a-hosted-session-back-to-your-laptop).
- On `409 stale_checkpoint`, inspect a new view and make a fresh decision. On `409 stale_proposal`, request a revision. On `409 session_upgraded`, the session [moved to another version of the app](upgrades.md) and the operator has to restart this host. `422 invalid_choice` can identify an offending `field`. `422 app_fault` is a mistake in the program, such as a division by zero. Don't retry it. [Make a report that runs](desktop.md). An unavailable host may have committed before a reply was lost. Retry the same envelope. Never move an old approval to the newest step automatically.

## Keep a room

By default the local demo uses `.shrapnel/Response.demo.sqlite`. Stop its host before copying the database or use SQLite's backup facility. The file contains the expanded program, seed, grants, committed requests and actor IDs. It contains all submitted text. Credentials stay outside the database.

```sh
./frag --app .shrapnel/Response.demo.sqlite verify-session
./frag --app .shrapnel/Response.demo.sqlite serve --demo
```

Use `./frag --app tests/fixtures/fire-drill/live.shr serve --demo --db .shrapnel/another.sqlite --port 7317` for a clean session. The host refuses an existing database if the executable program, seed or grants differ. Save the compatible Shrapnel build with the file. There is no automatic migration across interpreter changes.

## Boundaries

The demo deliberately allows role switching. Keep it on loopback. A keyed host takes one JSON list in `SHRAPNEL_MEMBERS`, with independent random keys and distinct stable IDs for up to 128 people and agents. One participant must be a reviewer. Never recycle an ID for a different person. All rooms share one membership list. Keys grant access to that entire session. Put a networked deployment behind TLS, appropriate access controls and rate limiting. The native server is intended for small, trusted groups.

There are limits of 16 KiB per request, 128 KiB per resolved event, 2 MiB per program image, 16 pending proposals per room and 256 rooms per session.

A SQLite session can be as long as you like. The host keeps the last 1,000 steps in memory and reads older ones from the file when somebody opens or forks them. It also saves where each room stands from time to time, so a restart replays only what came after that. The decisions stay the record. `verify-session` ignores the saved standings and replays every decision from the first one. So does **Verify replay**, and others can go on deciding in the meantime. `verify-session`, `upgrade`, `rollout` and `hunt` read the whole history into memory. Postgres, Workers, recordings and browser practice stop at 4,096 events or 8 MiB. A longer session can't move there.

The hash chain detects replay drift. A privileged person who can replace the database can replace its hashes too. This prototype provides no encryption, tenant isolation, irreversible-effect rollback or automatic pruning.

See [Host a shared room](hosting.md) for key generation, deployment and portability tests.
