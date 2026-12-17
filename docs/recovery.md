# Pick up where Junior stopped

The alert should go off on the fifth error. It waits until the sixth. Junior read the JavaScript and the failing test, diagnosed the bug and proposed a patch. Now the machine running Junior is gone. Can you get the same review back?

**[Try the repair in a browser](https://shrapnel-lang.org/recover/)** or [install Frag](alpha.md) and run this offline from any directory. The website shows the [same task in current syntax](https://shrapnel-lang.org/#code). The bundled example below keeps its original program, agent name and checkpoint digest.

~~~sh
frag boom
~~~

The recording is built in. `frag boom --json` returns the same verified report as `frag recover --demo`. To test the actual patch on a temporary copy, run `node examples/recover.mjs` from a checkout with Rustup, a C toolchain and Node 22.14 or later.

~~~text
Recovered Junior from 10 of 11 data shards and one parity shard.
Replayed two saved model answers. No new inference.
Before approval   5 errors: expected true, received false
- return errors > 5;
+ return errors >= 5;
After approval    3/3 checks passed on the copy. The original still fails.
~~~

[Junior](../apps/repair.shr) is a local prototype written in Shrapnel. The [app](../examples/on-call/alerts.mjs) and [test](../examples/on-call/check.mjs) stay in JavaScript. The recorded answers came from a local Qwen3 4B Instruct model. The example simulates the loss of the machine and one shard. A separate [process test](../tests/junior.mjs) kills the driver during the second request, deletes its temporary database and reopens the unanswered request from a separate checkpoint. No production Junior system is connected.

## Stress-test recovery with Flak

```sh
frag test --flak
frag test --flak --json
```

Flak works in memory on the bundled [Junior run](../examples/on-call/review.shrun). It verifies the original digest, reverses the shards once, removes each of the 11 data shards in turn and flips one bit in each. Every successful recovery must reproduce the same pending review and recorded replies. It also tries all 55 pairs of missing shards. Only the specific error for multiple losses passes those checks.

That makes 78 checks. No approval is granted. Flak never reads a project, opens a database or contacts a provider. Run `frag test` separately for your own examples and drills. Use `frag recover FILE.shrun --expect-digest HASH` to verify your own saved run.

## What the language buys you

Junior tells the runtime where it needs an answer from outside the program.

~~~text
let issue = await Model.diagnose(failure, source.content, tests.content)
let patch = await Model.fix(source.content, issue.cause)
let fixed = replace_once(source.content, patch.before, patch.after)
~~~

The program declares the arguments and result of each operation. At a `<-` request (written `await` in this original example), the runtime records the pending request in SQLite before the model runs. Each answer is checked against the declared type. On replay, the runtime executes the saved program using the original table snapshot, compares the requests and supplies the recorded values. It stops on disagreement. A pending model request still needs an answer if the machine died before that answer was saved.

`replace_once(text, before, after)` requires exactly one literal match, including overlapping occurrences. Junior rejects an unchanged proposal. An explicit `await Review.approve(...)` separates the proposed replacement from the table update. The approval never travels with a portable run.

A Rust, Go or Blood program can implement the same protocol. A team using a durable workflow engine may already have much of it. Shrapnel puts the request types, checkpoint boundaries, replay and review rules in the language and runtime. No custom persistence logic appears in [Junior's program](../apps/repair.shr). Parity protects a file. The language is what lets the next process continue the decision inside it.

If you just need the source, use version control. If the original journal is intact, open it with `frag --app run.sqlite runs 1`. Use a portable checkpoint when another machine needs the same pending work without the original journal, model, repository or other runs.

## Reopen the public example

Download [the damaged file](https://shrapnel-lang.org/example.shrun) as `example.shrun` or [build the recovery fixture](browser.md#publish-one-interrupted-workflow) and copy `target/recovery-site/example.shrun` here. The pinned digest below covers the reconstructed payload. It differs from the checksum of the outer JSON file.

~~~sh
digest=b41a222e39f35241f4f0341d7668a60d23ff129e705a39f05783b9cb62082ca2
frag recover example.shrun --expect-digest "$digest" --through 1
frag recover example.shrun --expect-digest "$digest" --preview
frag recover example.shrun --expect-digest "$digest" --out review.sqlite
~~~

| Keep | Junior already has | Next request |
| --- | --- | --- |
| `--through 0` | The failure, source and test | `Model.diagnose` |
| `--through 1` | The diagnosis | `Model.fix` |
| `--through 2` or the default here | The exact proposed replacement | `Review.approve` |

The whole recording is verified even if you choose an earlier step. `--preview` projects what accepting the edit would do in memory. It never commits anything. `--out` creates run 1 on `main` in a new SQLite file. The two options are mutually exclusive.

Inspect the proposal before answering. These commands approve the **public example** on the new copy.

~~~sh
frag --app review.sqlite runs 1
frag --app review.sqlite export-files --out before
frag --app review.sqlite resume 1 --step 3 true
frag --app review.sqlite export-files --out after
frag --app review.sqlite replay 1
diff -u before/alerts.mjs after/alerts.mjs
~~~

`diff` exits with status 1 for the expected difference. To decline, answer `false` in place of `true`. To inspect an older version of the files after approval, use `export-files --at 1 --out original`. Only the copy's files table changes on approval. Export always creates a new directory.

If a review has already finished, you can still export what the reviewer saw. This recomputes the program up to its second model answer against the original state. Asking for step 3 would include an approval and is refused.

~~~sh
frag --app review.sqlite save-run 1 --through 2 --out before-review.shrun
~~~

## Run Junior on your own files

Use small UTF-8 files you may send to a local model. The [model setup](junior.md#try-it) requires `llama-server`. Run `./junior fetch-model` once to install the pinned weights if needed. The command below uses the public example. Replace the directory, two relative paths and failure text to try another project.

~~~sh
./junior repair alerts.mjs check.mjs "5 errors: expected true, received false" \
  --root examples/on-call --db session.sqlite \
  --checkpoints saved --save review.shrun
~~~

* `--checkpoints` creates a new private directory. The driver writes `step-001.shrun` before diagnosis, `step-002.shrun` before proposing a fix and `step-003.shrun` before review. An incomplete write never appears under the final filename.
* `--save` writes one checkpoint at the final wait. Keep the digest from `save-run` or the runner's `--json` report separately. Copy your backups off the agent machine before you need them.
* The caller supplies the failure text and chooses exactly one source and one test file. The model can propose one literal replacement. It cannot select another path, run a shell, approve, publish or modify the checkout through this program.
* A fresh model can produce a different answer or an invalid patch. Inspect the output and run your own checks on an isolated copy. The public test harness executes only code matching its reviewed fixtures byte for byte.

To redo only the patch with a local model, restore the first answer. Use the digest of the checkpoint you actually saved.

~~~sh
frag recover review.shrun --through 1 --out retry.sqlite
./junior continue 1 --db retry.sqlite
~~~

You can also start with `frag --app apps/repair.shr capture --root examples/on-call --out run.sqlite alerts.mjs check.mjs` and use the [model protocol](junior.md) directly. `capture` assigns file IDs in argument order, starting at 1. `--app run.sqlite drive 1 --checkpoints saved` saves before handing control to an external adapter.

For an existing agent, offer the read-only [Junior plugin](../integrations/junior/README.md#inspect-a-saved-repair) or [MCP server](../integrations/mcp/README.md#inspect-a-saved-repair). The installer pins one checkpoint. The agent can ask for the failure, the explanation or the proposed edit without gaining access to the original checkout.

## Try three target languages

With the local model installed, `llama-server`, Python 3 and Rust on PATH, run the optional [live example](../examples/repair-check.mjs).

~~~sh
./frag dist
node examples/repair-check.mjs
~~~

The same Shrapnel program fixes a JavaScript alert threshold, a Python function that reads the wrong end of a list and a Rust subtotal calculation. In each case the harness runs the failing test, gives Junior the two files, saves its proposal, deletes the temporary journal and drops one shard. The recovered request must exactly equal the original request. Only a change that produces the reviewed source is accepted. The unmodified test then runs on both copies. The originals must still fail.

These are three small examples. Model versions can disagree. A different proposal stops the test before it runs generated code.

## What survives

* A [checkpoint](../src/recovery.rs) includes the expanded Shrapnel source, **all starting tables for this run**, its call and origin, observations, initial model answers, [bound reads](workflows.md#bound-reads) and next wait. Other runs, unrelated branch history, model weights, the surrounding container and services are outside it. Only the initial sequence of model replies and bound reads travels. Manual responses and approvals stay in the original journal. See [a failed GitHub check](checks.md) for a working example.
* The [file format](../src/recovery/blocks.rs) splits the payload into **shards** of up to 512 bytes. Each data shard has an index and SHA-256. One parity shard contains their bytewise XOR. The existing JSON fields remain `blocks`, `parity` and `repaired_block`. With the original manifest and parity, the receiver can reconstruct any one lost or corrupt data shard in any order and verify the entire payload. Two missing data shards, a broken manifest, unparseable JSON or a digest mismatch stop recovery. A checkpoint cannot recreate anything you never saved or undo a real-world action.
* Treat the journal, checkpoints, reports and exports as **private, unencrypted data**. Encoding is reversible. A hash cannot tell you who supplied it. Pin a separately trusted digest before importing, keep permissions narrow and use encrypted storage. Never publish a private checkpoint, embed secrets in a program or execute files from a recording you have not reviewed.
* The current `capture` limit is 1–256 relative text files, 1 MiB combined. Hidden paths, symlinks and ambiguous names are refused. The full payload is limited to 2 MiB, including repeated arguments and replies. The outer input is capped at 4 MiB. The loaded model has its own context limit. Start with a small failing example.
* This is an experimental format. Keep the CLI version that wrote a recording and a separate backup. Reopening a saved workflow runs its recorded source. Applying a newly edited workflow to arbitrary history or reversing a deployment is outside this example.

## Recording compatibility

Run `frag version --json` to see the formats, interpreter ABI and features your binary supports. The [first alpha](alpha.md) reads `shrapnel.checkpoint/1` and `shrapnel.checkpoint/2`. It writes format 2. Keep the original if you need to reopen a recording in an older CLI.

Format 2 records the writer version, interpreter ABI, required workflow features and read binding names. Indented `app` sources require `layout/v1`. Brace-based programs keep their original requirements. The runtime checks the header before creating a database. It derives the expected requirements again from the verified program. Unsupported features or inconsistent requirements stop recovery, even when opening only the first step. A version hint in a file never triggers a download.

The checkpoint digest identifies the saved investigation. The header is outside that digest. Re-exporting a legacy recording can change the file's byte checksum while preserving its investigation digest. The writer field is a hint supplied by the file. Verify its origin separately. A listed binding describes a provider contract and grants no access to an external service.

## Measurements

See the [recorded results](../bench/recovery.json) and [benchmark](../bench/recovery.mjs). The two ways of reaching review start with different information. Recovery already has the answers. A fresh run must produce them.

We ran the optimized CLI on an Apple M5 Max with Node 26.14.0 and llama.cpp build 12977. All 55 recoveries reproduced the exact pending request. Each of the 11 data shards was missing five times. All 20 fresh Qwen3 4B attempts proposed the same edit. Only the recovery path preserves the original explanation by construction.

| Operation | Runs | Median ms | p95 ms | Model calls per run |
| --- | ---: | ---: | ---: | ---: |
| Open a surviving journal with `runs 1` | 55 | 9.804 | 19.505 | 0 |
| Rebuild the review with `recover --out` | 55 | 11.937 | 27.831 | 0 |
| Redo the repair with the model already loaded | 10 | 2262.581 | 2639.872 | 2 |
| Redo it with a fresh model process | 10 | 3836.989 | 4114.471 | 2 |
| Inspect the saved fix through the Junior plugin | 1000 | 0.103 | 0.193 | 0 |
| Capture the JavaScript and test into a new journal | 55 | 11.381 | 23.554 | 0 |
| Verify and write a portable checkpoint | 55 | 21.443 | 36.745 | 0 |
| Replay the restored run in SQLite | 55 | 9.987 | 15.987 | 0 |
| Record the approval on the copy | 55 | 11.176 | 33.680 | 0 |
| Export the two files | 110 | 10.615 | 26.335 | 0 |

Each row measures one operation. A surviving SQLite journal is the simplest way back when it is available. Restoring the damaged file includes verifying the recording and creating a new database. The table excludes running the JavaScript tests and the human decision time. Each model group has ten samples, so its p95 is the slowest measured run.

### Reproduce the measurements

~~~sh
./frag dist
node bench/recovery.mjs --runs 55
~~~

For the optional tool and model measurements, build the standalone CLI and playback runtime, install the Junior plugin dependencies and set up the local model first. The benchmark never downloads a model.

~~~sh
./frag dist
npm ci --prefix integrations/junior
node bench/recovery.mjs --runs 55 --tool 1000 --live 10
~~~

The harness rotates which data shard is missing. It verifies every restored request, reopens the new SQLite journal, re-exports the checkpoint, reproduces the original failure, approves on the copy and checks both exports against reviewed files. It times those operations separately. The CLI timings include process startup, file access and JSON handling. The inspection tool reuses an instantiated WebAssembly module and includes validation and replay, with no MCP transport. The two live cases both capture the files and call the local model twice. One starts a private llama.cpp server each time. The other keeps it running.

This tiny example measures how long it took to reach the same review on one machine. It says nothing about the general execution speed of Shrapnel, the quality of arbitrary patches or the cost of hosting an agent.
