# Give the agent the next turn

The [live drill](../tests/fixtures/fire-drill/live.shr) contains an ordinary regression test. It describes an agent draft, new evidence from a human, a revised draft and a human approval. `test` follows the written decisions. `trial` replaces the agent turns with answers from your process. The same human actions and assertions run in both modes.

## See the difference locally

Run from the repository root with Rustup, a C toolchain and Node. Use fresh filenames for each comparison.

```sh
./frag --app tests/fixtures/fire-drill/live.shr trial --list
node examples/responder.mjs --save target/recount.sqlite
node examples/responder.mjs --freeze --save target/frozen.sqlite
```

The [example responder](../examples/responder.mjs) is deterministic JavaScript. It uses no model or network service. The first run counts affected customer accounts each time. The second holds on to the first answer. It deliberately exits with status 1 on the second draft. Repeating an outdated count must fail even when the caller supplies the latest step number.

```sh
./frag --app target/frozen.sqlite verify-session
./frag --app target/frozen.sqlite serve --demo --port 7317
```

Open [the failed run](http://127.0.0.1:7317). The original draft remains pending at the checkpoint where the late batch arrived. Inspect the previous step, return to the latest one or fork the room and submit a new proposal. Opening the file this way lets you keep editing it. Preserve an untouched copy for a durable comparison.

## Run alongside a reviewer

Start `./frag --app tests/fixtures/fire-drill/live.shr serve --demo` in a terminal. Open [the review room](http://127.0.0.1:7316/) as Lead. Start at step zero with an empty queue. If the incident is finished, use **Try another path** to create a fresh room from the beginning.

In another terminal, run `node examples/responder.mjs --live`. Use `SHRAPNEL_ROOM=take-1 node examples/responder.mjs --live` if you made a room called `take-1`. The script accepts a different loopback origin through `SHRAPNEL_DEMO_URL`. It does not use a model, a membership file or the reference scenario.

1. Watch the terminal. The responder counts records marked as customer accounts with failures. It strips suggested answers and previews the exact `Support.post` arguments before proposing an eight-minute follow-up. Every line is a JSON object.
2. Choose **Hand off to Maya**. The original draft remains ready. Choose **Receive a late batch** and wait for the next poll. The responder recounts and revises its own stale draft.
3. Approve or return the draft. Both decisions stop the responder. A rejected proposal records no update. Control-C stops the process without clearing its pending draft.

The example leaves an existing draft alone. It also stops if someone else replaces its draft. To see a failed response, start the same test in a fresh room with `--live --freeze`. The outdated count is rejected in preview before a replacement can enter the queue.

[The loop](../examples/live.mjs) uses the same three operations as the [Junior plugin](../integrations/junior/README.md) and [MCP server](../integrations/mcp/README.md). Replace `decide` in [responder.mjs](../examples/responder.mjs) to try the same strategy in a trial and under a live reviewer.

## Connect a harness

Launch the following command as a child process. Read and write one UTF-8 JSON object per line. Keep diagnostics on stderr. An agent only needs the data from the current `turn`. Keep the source, scenario names, reference actions and file paths in the harness.

```sh
./frag --app tests/fixtures/fire-drill/live.shr trial --scenario "A late batch invalidates the original draft"
```

The host sends a `turn` with a one-based `turn` number, `attempt` and `observation`. Each observation has the same shape as a shared agent's [observe response](sessions.md#agent-protocol), with form defaults removed. Use the current `at` and the offered choice number or unique action name. Include every editable field. For example, these are two valid replies to this particular scenario.

```json
{"at":0,"choice":1,"fields":{"customers":2,"minutes":8,"message":"CSV recovery is in progress."}}
{"at":2,"choice":"notify","fields":{"customers":3,"minutes":6,"message":"A third account reported failed CSV exports."}}
```

Only the first reply belongs to the initial checkpoint. The human and the simulated service can advance the room before the next turn. The test runner owns the participant, role, room, provider and save location. Each reply is limited to 16 KiB. The harness is responsible for timing out a model that never responds.

`--retries 1` permits one correction per turn. A rejected action leaves the same observation and includes `feedback` on the next prompt. The default is one attempt with no retries. An invalid checkpoint, an invented field, an unavailable choice or a failed guard all count as rejected answers. A legitimate action that fails a later scenario assertion ends the trial.

The final line has `kind: "result"`. It includes `passed`, `failure`, the scenario, a challenge ID, the retry allowance, completed turns, attempts, passed checks, final reviewer metrics and the verified journal digest. Compare the same challenge ID **and** retry budget when measuring different agents. The challenge ID covers the compiled app, seed, grants, scenario name and scenario steps. A changing test can change this ID while the executable program stays compatible with its saved sessions. A failing trial exits nonzero. Configuration errors and failed saves produce an error on stderr.

`--save` writes the verified, committed portion of the session into a new SQLite file on pass or failure. Rejected attempts and feedback appear in the trial conversation only. Preserve the final report separately when tracking test results. Treat the file as private. It includes the program, seed, reference scenarios and accepted messages.

## Make another app testable

- Declare an agent action or proposal and make it available in the agent's screen. Give it typed fields. Use `require` for invariants and `expect` for the outcomes the scenario must prove.
- Run `./frag --app path/to/app.shr trial --list`. Scenarios with at least one agent turn are eligible unless they explicitly require an agent decision to be blocked. Those negative cases remain part of `./frag test`.
- Put facts the responder needs in a small declared struct. In the screen, emit one `evidence` value for each visible record.

```text
struct Account { name: Text, failures: Int, customer: Bool }

// Inside a screen or component with traffic.read
for source in traffic {
  evidence Account {
    name: source.account, failures: source.failures, customer: source.customer
  }
}
```

This gives the agent `observation.facts.Account`, an ordered array of typed values. It contains no automatic dump of table columns. Text evidence and metrics are still available. The same struct projection travels through the live [Junior](../integrations/junior/README.md) and [MCP](../integrations/mcp/README.md) tools. Putting data in `evidence` shares it with anyone authorized to use the agent channel. It does not create a dependency for a future action. Read important facts inside the action as well.

A trial checks the behavior the author declared. It cannot establish that free-form text is accurate, a real external service accepted an operation or a model will behave reliably on unfamiliar incidents. This is a local test protocol. A process with access to the source can read the answers. Use held-out cases and a separate process with restricted access for evaluation.
