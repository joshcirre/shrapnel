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

[The other steps of a drill](syntax.md#drills) work here too, such as `today 2026-03-01`, `human undo` and `expect says "Saved."`.

Run `./frag test tests/fixtures/fire-drill/live.shr` for the five live cases. Use `./frag test tests/fixtures/fire-drill --json` for every live scenario and offline example. `suites[].tests[]` contains the kind, name, pass status and a diagnostic for failures. Source locations are one-based. `./frag test` searches `apps/` recursively. Explicit files and directories also work. Imported modules are checked through the programs that use them. Workspaces without cases still have their program and seed checked.

To check the actual follow-up time and wording, use the values the responder proposed. `draft` is in scope inside `expect preview` for the pending action. All arguments are checked against the effect signature. A missing or duplicate preview of that effect fails the test. Other named effects are independent.

```text
expect preview Support.post(customers: 3, minutes: draft.minutes, message: draft.message)
```

Use [`./frag --app tests/fixtures/fire-drill/live.shr trial`](trials.md) to have an external agent answer the same scenario, including interruptions by the human. The runner can save a verified session and grade the declared outcomes. Use [`record` and `compare`](compare.md) to test a code change against a prior session.

### What invalidates a draft

The host simulates the action at the moment of the proposal and records the row revisions it observed, table membership for scans, the offered control, its bound arguments and defaults, the proposed writes and the effects. Unrelated writes can advance the room without invalidating the draft. The host checks those dependencies again before approval. It repeats the action and requires matching evidence and effects. Changing a row back to its old value still changes its revision.

The interpreter cannot tell whether an arbitrary sentence is true. If a fact matters, make the action read it and write a guard. A model seeing something on its screen does not create a dependency on every record in that screen. A guard on a field does not validate unrelated free text. Every participant can see the editable values in shared reviews, preview payloads, review feedback and history. Use fictional data here. Of [a file](syntax.md#the-text-of-a-file) they only see how many lines it has, so let a metric or the rows show what it adds.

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

`preview` runs the same validation and simulation as a proposal. It shows changes to visible metrics, the payloads of effects declared as `preview`, what the action would [say](syntax.md#say-what-came-of-it) to the person who approves it as `said`, and the ID of any draft this would replace. No draft is submitted, replaced or reserved. The preview sends data to the host but appends nothing to the room journal. **Preview impact** in the agent form runs this operation too. New evidence can arrive before you submit. If you get `stale_checkpoint`, observe again and reconsider the input.

Send the same decision for review when ready.

```sh
curl -sS http://127.0.0.1:7316/api -H 'Authorization: Demo agent' --json '{
  "op":"propose", "at":0, "choice":"notify",
  "fields":{"customers":2, "minutes":10, "message":"CSV exports are failing for two accounts."}
}'
```

The event is `proposed` or `revised`. Its step is the proposal ID. Only a reviewer can apply it. Repeat an identical proposal after a network failure to recover the same receipt. The host deduplicates the room, checkpoint, choice and sorted arguments per actor. Only one current draft is kept per author in each room. All three agent operations default to room `main` and refuse reviewer credentials.

## Reviewer and browser protocol

The same endpoint serves the browser. Use `Authorization: Demo lead` for the reviewer of the loopback demo, or `Authorization: Bearer …` with their key. For a [packaged app](desktop.md), that is the part after `#key=` in the address that `--no-window` prints.

```sh
curl -sS http://127.0.0.1:7316/api -H 'Authorization: Demo lead' --json '{"op":"view","room":"main"}'
```

Examples below assume a fresh room and the currently visible controls. `change` requires the exact checkpoint and a unique request ID of up to 48 characters, starting with an ASCII letter or digit. The remaining characters can also include dots, underscores and dashes. Use a UUID. To recover a lost response, repeat the original request with the same ID. Reusing an ID with different content is an error.

```json
{"op":"change","room":"main","at":1,"id":"lead-1","action":{"kind":"choose","choice":"late_batch"}}
```

```json
{"op":"change","room":"main","at":1,"id":"lead-1","action":{"kind":"choose","choice":2,"fields":{"name":"Maya"}}}
```

```json
{"op":"change","room":"main","at":3,"id":"lead-2","action":{"kind":"approve","proposal":3}}
```

```json
{"op":"change","room":"main","at":1,"id":"lead-3","action":{"kind":"fork","name":"alternate"}}
```

```json
{"op":"change","room":"main","at":4,"id":"lead-4","action":{"kind":"undo","to":3}}
```

```json
{"op":"change","room":"main","at":5,"offer":"2026-12-24.4823….e18d…","id":"lead-5","action":{"kind":"choose","choice":1,"fields":{"name":"Maya"}}}
```

- `choice` is the name of an action that is on the page once, or the number of a choice in the view. Write that as a number, so `2` and not `"2"`. Several rows often have the same action and the same label. The `detail` tells them apart, so give each button and form one.
- Where several forms have the same long list of rows to pick from, `choices` is a number. It is the place of that list in `lists` of the view, counted from 0.
- `view` accepts `at` to inspect old evidence, `brief:true` for text or `since` with a cursor previously returned for this room. A cursor covers all rooms in the session. The browser follows [WebSocket updates](#wire-protocol) and uses conditional reads while disconnected. A view includes up to 20 recent events, or four in a brief view. Inspect earlier checkpoints for older events. An event in `history` can have `detail`, which stood with the button, and `filled`, what somebody filled in, such as `"Title: Dune · Fee: 12.50"`, or only `"Dune"` if that is all and the button says “title” already. `said` is the start of what the action [said](syntax.md#say-what-came-of-it). These are short and in the words of the page as it was then. Only a reviewer and whoever did it get `filled` and `said`, and a brief view has none of them.
- An app that asks for the date gets two more keys in a `view`. `now` is the moment that the page was made for. `lasts` is the number of seconds until it is out of date, so ask again then. The same checkpoint can offer something else a day later, so every choice has an `offer` too. Send the one that the person looked at beside `at`, as in the last example, and not inside `action`. The host answers `409 stale_checkpoint` if that choice isn't there anymore, or if it's another day and its label, detail or question changed. On the same day those can count the minutes. A client that sends `form_id` as `"offer"` keeps working, but the host doesn't compare the words then. The moment comes from the host's clock. A browser elsewhere sends `X-Shrapnel-Offset` with its minutes ahead of UTC, such as `120`.
- A choice with fields lists them with their `kind`, and where it matters `default`, `options`, `optional`, `decimals`, `lines`, `file` (how its name can end) and `choices` (the rows to pick from). Send a date as `"2026-07-31"`, an amount in cents, the ID of a row, the text of a file, and `null` for a field that stays empty. Name every field, also the empty ones. A choice can also have `confirm`, a question to ask first. One that a loop drew has a `row`, except in a brief view. That is the same for everything that the page offers for one row, at every step, and another one for another row.
- A [`save`](syntax.md#a-file-for-a-spreadsheet) on the page has a `number` and the name of its `file`. A brief view and `observe` list them under `files`. Send `{"op":"file","room":"main","at":1,"number":1,"file":"loans.csv"}` to get that file with its `text`. Everybody who can open the page can, and it is no step. Send the `now` of the page along if it has one, and you get the file as it was then, also a few minutes later. If the page of that moment has another file there, or a file with the date in it would be of another day, the answer is `409 stale_checkpoint`.
- The answer to a `change` has `"said":["…"]` if the action had something to [say](syntax.md#say-what-came-of-it) to whoever made it. Show it and forget it. It isn't in the journal or a recording, and `history` in a view has one short line of it. A draft has nothing to say until somebody approves it, and then that answer has it. A repeated request gets it again until the next decision in the session.
- `reject` takes `proposal` and `reason`. A fork is the only change allowed from a historical checkpoint. A fork inherits the prefix and adds a fork event. A room's step and the global journal sequence can differ.
- `{"op":"verify"}` requires a reviewer. Replay checks the stored decisions, actor, observations, effects and hash chain against the program and seed.
- **Download recording** requires [explicit reviewer access](hosting.md#let-a-reviewer-download-a-recording) on keyed hosts. A full browser view advertises `can_export: true` when allowed. After a successful verification with at least one event, send `{"op":"recording","after":0,"through":N,"digest":"HASH"}` with the report's event count and final digest. Each response contains `format`, `fingerprint`, `events`, `digest` and a page of `steps`. Keep the first four fields fixed. Append consecutive steps and set `after` to the last sequence number for each subsequent request until it reaches `N`. Only save the complete object. Preserve exact strings and use compact JSON. [Restore the result](compare.md#bring-a-hosted-session-back-to-your-laptop).
- On `409 stale_checkpoint`, inspect a new view and make a fresh decision. On `409 stale_proposal`, request a revision. On `409 session_upgraded`, the session [moved to another version of the app](upgrades.md) and the operator has to restart this host. `422 invalid_choice` can identify an offending `field`. `422 app_fault` is a mistake in the program, such as a division by zero. Don't retry it. [Make a report that runs](desktop.md). An unavailable host may have committed before a reply was lost. Retry the same envelope. Never move an old approval to the newest step automatically.

### Undo and redo

A participant can take back their own latest decisions one by one, and do them again. `view` has `undo` and `redo` for that, if there is one, with the `label`, `detail` and `filled` of the decision and the step `to` go to. Send that number back, and every row is what it was at that step. The page has a button for each.

- Each undo is a step of its own. The history says “Undid: Delete”, and the steps before it stay. A redo says “Redid: Delete”. Both are possible after a restart too. The next decision that changes a row is the end of what there was to redo.
- It goes as far back as one person decided alone, and at most 100 decisions. It ends at anything that somebody else did, at a draft or an approved one, at a fork or an update of the app, and at a decision with an effect that leaves the session. The host then answers `no_undo`, with 403 if somebody else made the latest change and 409 otherwise. Agents have nothing to undo, because their decisions are drafts.
- Only the next step back or forward can be `to`, so a page that is behind never takes back the wrong one. A decision that changed no row is skipped.
- IDs aren't used again. If the undone step added row 7, the next row is 8.
- No action runs. A redo brings back the rows with the same `random` numbers and the same time. The undo has its own moment in the history, and the page goes on with the clock.
- Earlier versions of Frag can't open a session with an undo in it. They stop and change nothing.

`frag play` keeps its run in a file, so there you go back with `--at`.

## Keep a room

By default the local demo uses `.shrapnel/Response.demo.sqlite`. Stop its host before copying the database or use SQLite's backup facility. The file contains the expanded program, seed, grants, committed requests and actor IDs. It contains all submitted text. Credentials stay outside the database.

```sh
./frag --app .shrapnel/Response.demo.sqlite verify-session
./frag --app .shrapnel/Response.demo.sqlite serve --demo
```

Use `./frag --app tests/fixtures/fire-drill/live.shr serve --demo --db .shrapnel/another.sqlite --port 7317` for a clean session. The host refuses an existing database if the executable program, seed or grants differ. Save the compatible Shrapnel build with the file. There is no automatic migration across interpreter changes.

### Look into a session

```sh
./frag state .shrapnel/Response.demo.sqlite
./frag history .shrapnel/Response.demo.sqlite
```

`state` shows the rows, what the page counts and the drafts that wait for approval. `history` shows who decided what and when, what they filled in, what the app said, what that did to the rows, and what was turned away and why. Neither changes the file, so its host can keep running. For a [packaged app](desktop.md), name its data folder.

On a terminal they print text with the first rows and the last steps. Anywhere else, or with `--json`, they print everything as JSON. `state --at 3` shows the rows as they were after step 3. For another room than `main`, use `./frag --app SESSION.sqlite state alternate`.

`tables` in the JSON of `state` is written like a [seed file](syntax.md#the-first-rows). Save it as one to try a change on the rows that somebody really has.

`versions`, `report`, `verify-session`, `revert` and `upgrade` take the session in `--app` or after their name as well.

## Boundaries

The demo deliberately allows role switching. Keep it on loopback. A keyed host takes one JSON list in `SHRAPNEL_MEMBERS`, with independent random keys and distinct stable IDs for up to 128 people and agents. One participant must be a reviewer. Never recycle an ID for a different person. All rooms share one membership list. Keys grant access to that entire session. Put a networked deployment behind TLS, appropriate access controls and rate limiting. The native server is intended for small, trusted groups.

There are limits of 60 KiB per request, 128 KiB per resolved event, 2 MiB per program image, 16 pending proposals per room and 256 rooms per session. A program with a [field for a file](syntax.md#the-text-of-a-file) has 640 KiB per request and 1.5 MiB per event. Of attempts that were turned away, it keeps what was in the files up to 20 MB, the latest ones first.

A SQLite session can be as long as you like. The host keeps the last 1,000 steps in memory and reads older ones from the file when somebody opens or forks them. It also saves where each room stands from time to time, so a restart replays only what came after that. The decisions stay the record. `verify-session` ignores the saved standings and replays every decision from the first one. So does **Verify replay**, and others can go on deciding in the meantime. Checking a session and previewing an upgrade use up to eight cores, and the answer doesn't depend on how many there are. `verify-session`, `upgrade`, `rollout` and `hunt` read the whole history into memory. Postgres, Workers, recordings and browser practice stop at 4,096 events or 8 MiB. A file of 500 KB takes 1 MB of that. A longer session can't move there.

The hash chain detects replay drift. A privileged person who can replace the database can replace its hashes too. This prototype provides no encryption, tenant isolation, irreversible-effect rollback or automatic pruning.

See [Host a shared room](hosting.md) for key generation, deployment and portability tests.
