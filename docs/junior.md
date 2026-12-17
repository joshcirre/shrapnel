# A local Junior in Shrapnel

To reopen a [failed GitHub check](checks.md), run `./junior check --demo --try CompareParent`. It uses two recorded reads from a public Junior job. The [worker integration](../integrations/junior/checks.md) runs that program inside the Gluevy fork of Junior.

Run `./junior search 'resume_bound(' src tests --ext rs --save review.shrun` to [record a local code search](inspection.md#save-a-repository-search). You can reopen the review without Git or the original checkout.

For the interrupted coding agent, [recover the saved review](recovery.md) or give [the repair workflow](../apps/repair.shr) a source file, its tests and the failing assertion. It runs the model locally and asks for a human decision before changing a copy. The guide below covers the separate incident investigation workflow.

The [investigation workflow](../apps/junior.shr) runs a small incident assistant. Ask a question about checkout or CSV exports. A local model chooses what to inspect. Shrapnel reads the selected records, compares durations, asks the model what evidence is missing and assembles a reviewable reply. After approval, the program updates the issue and records a chat preview.

The default [fixtures](../apps/junior.seed.json) are fictional. You can also [investigate a local Sentry trace](#investigate-a-local-sentry-trace). The inference, workflow execution, SQLite journal and replay are real. No Slack workspace, Sentry organization, GitHub repository or hosted model is connected. This is an experiment in the architecture of Junior. It does not use the production Junior persona, plugins or credentials.

## Try it

Use the repository root, Rustup, a C toolchain, Node 22.14 or newer, curl and a recent [llama.cpp](https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md) with `llama-server` on PATH. Tested on macOS with Node 26 and llama.cpp build 12977.

```sh
./junior fetch-model
./junior dev
```

The first command explicitly downloads the [Unsloth GGUF](https://huggingface.co/unsloth/Qwen3-4B-Instruct-2507-GGUF/tree/a06e946bb6b655725eafa393f4a9745d460374c9) of [Qwen3 4B Instruct](https://huggingface.co/Qwen/Qwen3-4B-Instruct-2507). It verifies the pinned SHA-256 and stores approximately 2.5 GB in the ignored `target/agent-model/` directory. An existing file is checked in place. Ordinary runs never download a model. Pass `--model /path/to/weights.gguf` to use a different instruction-tuned GGUF. If you already run a trusted OpenAI-compatible local server with JSON schema support, use `--port 8080` instead. That process controls what happens to its inputs.

Open [the local desk](http://127.0.0.1:7317/). Use `--listen 7320` to change the desk port. Select **Inbox**, choose issue 42 and try the prefilled question. Select **Preview request** and **Ask local model**. In **Runs**, expand the recorded answers and inspect the channel, source records and proposed check. Choose **Approve** or **Decline**. **Verify replay** uses the stored responses. **Fork run** lets you retain a prefix or start fresh. Every fork needs a new approval.

The desk is a local development tool. Anyone with access to the local process or journal can answer requests. Keep it on a trusted machine. The local adapter starts a loopback-only llama.cpp process for a batch of model turns, then releases it at the review gate. The single-user desk waits for inference while handling that request. Close the desk with Ctrl-C. The journal stays on disk.

## Run without a browser

For an isolated example, start with a new database.

```sh
mkdir -p .shrapnel
dir=$(mktemp -d .shrapnel/junior-XXXXXX)
db="$dir/investigation.sqlite"
./junior ask 42 "What was the slowest operation, and which deployment could explain it?" --db "$db"
./frag --app "$db" runs 1
./frag --app "$db" replay 1
```

Check the result before approving. The fixture contains an identity deployment at 14:02 UTC and a slow checkout at 14:06 UTC. Token refresh took 4,810 ms. Payment authorization took 82 ms. The timing supports a follow-up check. It cannot establish causation.

For a run waiting on `Review.approve` at step 4, the following commands record an approval, verify the result, then make a branch that keeps just the first two responses. Only the draft needs new inference. The original run stays intact.

```sh
./frag --app "$db" resume 1 --step 4 true
./frag --app "$db" replay 1
./frag --app "$db" fork-run 1 alternate --after 2
./junior continue 2 --db "$db"
./frag --app "$db" resume 2 --step 4 false
```

A declined run stops with `Approval.Denied` and publishes no change. A second investigation can invalidate a pending draft if it updates the same issue. The store checks the record versions again before committing. Check the run ID and step in the output when reusing a file.

## Investigate a local Sentry trace

Use a local SDK capture you are authorized to inspect. The [importer](../examples/junior-trace.mjs) accepts either a JSON array of completed spans collected with the Sentry JavaScript SDK's [`beforeSendSpan` hook](https://docs.sentry.io/platforms/javascript/guides/node/configuration/options/#beforesendspan) in stream mode or a single transaction object with its `spans` array in [static mode](https://docs.sentry.io/platforms/javascript/guides/node/configuration/options/#tracelifecycle). It expects raw SDK fields and numeric Unix seconds. The full Sentry API response and a raw envelope have different formats.

```sh
./junior import-trace spans.json --db .shrapnel/trace.sqlite
./junior ask 1 "Which recorded span was slowest, and how long did it take?" --db .shrapnel/trace.sqlite
./frag --app .shrapnel/trace.sqlite replay 1
./junior dev --listen 7318 --db .shrapnel/trace.sqlite
```

The importer requires a new journal. It makes no model calls and publishes no events. It reads up to 4 MiB and 10,000 spans from one trace, skips segment roots and requires at least two complete child spans. It selects the two longest recorded children by elapsed time. Shrapnel compares the durations, rounded to microseconds. Times can overlap, so these spans tell you neither the total request time nor the critical path.

The journal stores only the span count, two broad categories, their one-based positions in the input list and two durations from the capture. Unknown categories become `Other`. The original file stays untouched. Names, SQL, URL paths, IDs, absolute timestamps, request bodies and custom attributes stay out of the projection. Your questions and model responses still enter the journal. An imported trace has no release history or runbook. If Junior requests either, the workflow stops with `Problem.InsufficientEvidence`.

### Generate a capture locally

The optional [sample workload](../examples/capture-sentry.mjs) reads 12,000 rows from an in-memory SQLite database, compresses the JSON and hashes the result. It measures those operations with the Node SDK and uses an in-process transport that discards every envelope. No Sentry credentials are required. The npm install is the only step here that requires a network connection after local setup.

```sh
mkdir -p target
demo=$(mktemp -d target/capture-XXXXXXXX)
cp examples/capture-sentry.mjs "$demo/"
npm install --prefix "$demo" --ignore-scripts --no-audit --no-fund @sentry/node@11.27.0
node "$demo/capture-sentry.mjs" > "$demo/spans.json"
./junior import-trace "$demo/spans.json" --db "$demo/export.sqlite"
./junior ask 1 "Which recorded span was slowest, and how long did it take?" --db "$demo/export.sqlite"
./frag --app "$demo/export.sqlite" replay 1
```

Run the capture script with `--transaction` to generate the second format. Use a fresh SQLite filename for each import. Check the measurements against the original capture. A second capture measures another run of the workload and its timings will differ.

## Recovery

- If the server is missing, inference fails or a response violates the schema, fix the host and run `./junior continue RUN_ID --db FILE.sqlite`. The next request starts from the first unanswered step. A response lost before its SQLite commit can require another inference.
- The default database is `.shrapnel/Junior.sqlite`. The program and seed are pinned when it is created. When editing the program, select a fresh `--db`. Use `--app FILE.sqlite` to inspect or verify an old run without its original source files.
- Keep journals private. They may contain questions, selected evidence, responses and drafts in clear text. The GGUF, process key and external credentials are outside the journal. Use the fictional fixture or local sample until access control and data handling have been reviewed.

## What Shrapnel owns

| Responsibility | Implementation |
| --- | --- |
| Instructions, input fields, answer types | A `model` provider carries a literal instruction. The compiler derives a strict object schema from the effect's return struct. |
| Evidence access | The model chooses from a finite enum. Shrapnel binds the issue ID, reads at most two sources and calculates the slower span from integers. |
| Output and review | The model suggests a metric and one of three baselines. Shrapnel formats the facts, chooses the destination and limits before/after comparisons to runs with release evidence. Actions, unknown sources, missing evidence and empty suggestions can stop the run. |
| Execution | Rust verifies grants, step, response type and record versions. `drive` stops at a manual request, approval, failure, completion or its step limit. |
| Inference | The [Node adapter](../examples/local-model.mjs) runs llama.cpp and translates a typed request into a local chat completion. Its model-facing HTTP request contains the instruction, arguments and schema. |
| Persistence | SQLite pins the program, typed responses and local changes. An accepted `Chat.post` is still a preview. There is no delivery worker. |

The model's judgement of intent and evidence can be wrong. A typed value constrains the shape of a reply. The actual enforcement here comes from the limited set of local reads, the fixed channel, the separate review step and the lack of a delivery credential.

## Measure the boundary

```sh
cargo test --locked --test drive
cargo build --locked
node --test tests/junior.mjs
npm run test:junior --prefix tests/browser
SHRAPNEL_BIN=target/debug/frag node examples/evaluate-junior.mjs
SHRAPNEL_BIN=target/debug/frag node examples/evaluate-junior.mjs --holdout
```

For browser dependencies see [Verify](../CONTRIBUTING.md#verify). Only the last two commands require weights. They score the exact set of source tables, stopping point, absence of committed effects and replay verification. A mismatch produces a nonzero exit and a JSON report. The score excludes prose quality. Review the suggested next step separately.

The pinned local model matched all 22 questions used during prompt development. It matched 11 of 12 additional questions written afterwards. For a question about a linked GitHub issue, it read the runbook before returning `Problem.InsufficientEvidence`. The test expected it to decline before a lookup. It never proposed a reply for that question. The counts held when rerunning both suites after changing the draft format. These examples cover two synthetic incidents and give no production accuracy estimate.

## Moving an actual Junior workflow

The [check investigation](checks.md) runs in both the local CLI and a [Junior plugin](../integrations/junior/checks.md). The [integration test](../integrations/junior/core/check.test.ts) runs inside [gluevy/junior at e45a6fc](https://github.com/gluevy/junior/tree/e45a6fc72b17b38e940672a12d6724ab26cfacc9). It uses simulated GitHub, Slack and model providers. A separate [turn policy](../apps/junior-turn.shr) chooses unanswered tool slots and routes model responses in an isolated test copy.

For a live pilot, start with the plugin in one authorized thread. Bind the check to its organization, actor, audience and exact commit. Check the accuracy of each proposed test against the saved evidence. Track duplicate requests, model cost, latency, denied access and recovery after deployment. Set a retention policy and keep the existing route available for rollback.

Junior retains [worker ownership](https://github.com/gluevy/junior/blob/e45a6fc72b17b38e940672a12d6724ab26cfacc9/packages/junior/src/chat/task-execution/worker.ts), [Guardian](https://github.com/gluevy/junior/blob/e45a6fc72b17b38e940672a12d6724ab26cfacc9/design/guardian.md), the [Code Mode bridge](https://github.com/gluevy/junior/blob/e45a6fc72b17b38e940672a12d6724ab26cfacc9/packages/junior/src/chat/codemode/bridge.ts), credentials and delivery. Before allowing a live write, bind approval to the actor, destination, exact proposed change and evidence versions. Record the delivery intent with the state change, retain the provider receipt and reconcile uncertain outcomes before retrying. Keep live senders out of replay.
