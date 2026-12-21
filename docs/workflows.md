# Programs, plans and durable runs

Start with [Dispatch](../apps/dispatch.shr). Every CLI command in this walkthrough runs in a fresh process. The SQLite file retains the program, branches, checkpoints, pending questions and answers.

To move only a suspended workflow to a new host, see [Recover Junior](recovery.md). `save-run` records the program, the run's original table snapshot and the initial model answers and bound reads before review. `recover` verifies the recording and can create a new workspace with one waiting run. Use `drive 1 --checkpoints DIR` to save each wait in a new private directory. Keep these unencrypted files separate from public artifacts.

## A workflow you can interrupt

From the project root, create an isolated directory and start the workflow. The commands assume a new file.

```sh
mkdir -p .shrapnel
dir=$(mktemp -d .shrapnel/learn-XXXXXX)
run_dispatch() { ./frag --app apps/dispatch.shr --db "$dir/Dispatch.sqlite" "$@"; }
run_dispatch check
run_dispatch tools
run_dispatch plan --action route --args '{"id":42}'
run_dispatch call route '{"id":42}'
```

The plan lists declared capabilities and providers, actual observations up to the first wait, and the schema of the reply. `complete: false` means future operations depend on input that has yet to arrive. Preflight creates no run or proposal. The call creates run 1 at checkpoint 1. Its first wait requests a recommendation. The runnable module defines the allowed teams and requires an array of evidence strings.

Continue using only the portable file.

```sh
saved_dispatch() { ./frag --app "$dir/Dispatch.sqlite" "$@"; }
saved_dispatch runs 1
saved_dispatch resume 1 --step 1 '{"team":"Identity","evidence":["Token refresh preceded the timeout"]}'
saved_dispatch replay 1
saved_dispatch fork-run 1 payments --after 0
saved_dispatch resume 2 --step 1 '{"team":"Payments","evidence":["Authorization retried","Refresh took 8 ms"]}'
saved_dispatch resume 2 --step 2 true
saved_dispatch plan payments
saved_dispatch why 3
saved_dispatch apply payments 3
saved_dispatch replay 2
```

Run IDs and checkpoint IDs are separate. Here the fork creates checkpoint 2. Finishing run 2 creates proposal 3. Applying proposal 3 creates checkpoint 4 on main. Accepting run 1 now encounters a changed row. A failed comparison never applies stale data.

- `runs` lists journals. `runs ID` shows the input, accepted replies, pending request, local intents and result. A workflow that encounters an explicit `fail` persists a terminal `failed` result. Inspect `status` in automation. Bad invocations, missing grants, stale replies and conflicting records return CLI errors.
- `resume ID --step N JSON` consumes the exact pending step. It checks the value against the declared return type, rechecks current grants and validates the original record versions. Competing writers serialize through SQLite. A stale step cannot accidentally answer the next question. If the fuse [says](syntax.md#say-what-came-of-it) something, `call` and `resume` print what came since the last reply as `said`. A run on a fork says nothing until `apply`.
- `replay ID` starts from the original checkpoint using the stored program. It compares each request, including arguments, effect, schema, handler and step, before consuming the saved value. It checks the resulting entry and next wait or typed failure. It never publishes a result or calls a remote service.
- `fork-run ID NAME` creates an isolated branch and a new run. It can reuse the manual answer prefix up to the first approval. Every approval is requested again. Use `--after 0` for fresh answers or `--after N` to keep N answers. Supplying new `--args` starts at zero unless you explicitly keep a matching prefix. A divergent request rejects the fork atomically.

### Play a public sample from its seed

For a workflow that begins at its public seed, `playback` accepts a JSON recording with the original `call`, the `answers` array and the pending `wait` for human review. The [sample](../examples/browser/picker.run.json) contains a model request paired with its typed response. The command checks the complete recording against the supplied Shrapnel program and seed before it returns a checkpoint.

```sh
./frag --app examples/browser/picker.shr playback examples/browser/picker.run.json --through 1
./frag --app examples/browser/picker.shr playback examples/browser/picker.run.json --through 0 --answer '{"color":"Cobalt"}'
```

`--through N` reuses the first N model responses and bound reads in order and stops at the next request. Without the flag it reuses all of them. `--answer` supplies a single replacement JSON value for the next model request. A mismatch in the prompt, arguments, provider, read binding, schema or step stops playback. The result shows the number reused, whether a reply was replaced, pending work and preview effects. The CLI cannot approve or deliver anything. It leaves both the source files and any durable runs untouched.

Use trusted programs and recordings. Matching verifies consistency, and says nothing about the origin or accuracy of the recorded answers. Omit private data from public samples, including effect arguments. Use `replay ID` and `fork-run` for an existing SQLite workspace with historical state.

### What survives a crash

The machine evaluates against the original checkpoint and stops at an unanswered request. One SQLite transaction records each accepted reply together with the next wait or terminal outcome. A workflow can stage edits and effects before a wait. They are visible in the journal, and become part of the branch history only on successful completion. On restart the pinned program reconstructs local variables and loop position from the journal. There is no suspended process or open transaction between requests. The journal keeps the moment when the run began, so `today()` is still that day when the answer comes a week later. For the day of the answer, use a separate `spark`.

A successful final wake checks reads and writes against the branch tip. If other records changed, the host reruns the same proposal over the current state and checks the result before committing. Unrelated edits survive. Conflicts keep the wait pending so the old run can be inspected or forked. Start a new run against current data to make a new live decision.

This is deterministic replay over a small language. Runs with many waits repeat earlier pure computations. Full snapshots and journals accumulate. SQLite files must be trusted, and a compatible host is required. Code upgrades, redaction, authentication, autonomous retry workers and real provider delivery remain open work.

## Language reference

New projects use [indented apps](syntax.md). The brace examples below use the original spelling. A `workflow` is a `fuse`, an `action` is a `spark`, and a `proposal` is a `draft`. For an indented app, write `answer <- Host.ask(input)` for `let answer = await Host.ask(input)`. Both forms use the same checks and runtime. The [syntax guide](syntax.md#types) lists the types, functions and ways to read and change rows. All of them work here too, apart from `random` in a page.

Programs use declarations in dependency order. A workspace can import a sibling module with `import routing` on its own line. The compiler reads `routing.shr` at build time and embeds its declarations in `module routing { ... }`. A module holds types, functions and [screen components](screens.md). It can use names from earlier declarations. Functions cannot be recursive and imports are local to the top-level program.

```text
enum Team { Payments, Identity, Platform }
enum Error { MissingEvidence }

struct Recommendation {
  team: Team
  evidence: Vec<Text>
}

fn validate(item: Recommendation) -> Team fails { Error } {
  if len(item.evidence) == 0 { fail Error.MissingEvidence }
  for fact in item.evidence {
    if fact == "" { fail Error.MissingEvidence }
  }
  return item.team
}
```

Construct a record with `Recommendation { team: Team.Identity, evidence: ["Token expired"] }`. Externally an enum is a string and a struct is a JSON object with exactly its declared fields. Vectors are homogeneous arrays. A `Date` is the text `"2026-07-31"`, and a value that is none is `null`. Empty JSON arrays are valid when the schema supplies their type. An empty list in code needs its type, as in `let names: Vec<Text> = []`.

Use `let`, `var` for a value that changes, lexical blocks, `if`, `else if`, `else`, `for item in items`, `break`, `continue`, `return` and `fail`. Comparisons include `==`, `!=`, `<`, `<=`, `>=` and `>`. Combine conditions with `and`, `or` and `not`. Integer `*`, `/` and `%` bind more tightly than `+` and `-`. Equal-precedence arithmetic operators evaluate left to right. Division truncates toward zero, so `-7 / 3` gives `-2` and `-7 % 3` gives `-1`. Division by zero and intermediate results outside the safe integer range stop the action. Text supports interpolation and concatenation. `len(items)` counts elements and `join(lines, " · ")` combines a vector of text. Each action and each page gets a budget of 1,000,000 small steps. Run trusted programs only.

A loop over a table visits a snapshot in ID order, unless you add `where` or `by`. `issues.count(open: true)` counts open records. `items.sum(price, paid: false)` sums an integer column over the rows that fit. `issues.delete(id)` deletes one. A scan observes all rows and the original size of the table. If a new row appears while an approval is pending, the approval is stale even when the original table was empty. For a narrower dependency, read a single row with `get(id)`.

Functions may read and [change](syntax.md#functions-that-change-tables) declared tables. What they read joins the caller’s dependency set. Emissions belong in actions and workflows. Only workflows can wait. `fails { Error }` covers explicitly raised enum failures and nested calls. Host errors and legacy `require ... else "message"` guards remain runtime errors.

### Capabilities and providers

```text
effect Triage.suggest(title: Text, service: Text) -> routing.Recommendation
effect Directory.channel(team: routing.Team) -> Text
effect Review.approve(channel: Text, body: Text) -> Bool
effect Chat.post(channel: Text, body: Text)

layer Dispatchers = { issues.write, Triage.suggest, Directory.channel, Review.approve, Chat.post }
provide {
  Triage.suggest: manual,
  Directory.channel: routing.destination,
  Review.approve: approval,
  Chat.post: preview
}
```

A layer names a set of capabilities. The compiler expands it, verifies transitive `needs` and checks handler signatures. The host checks its current grants on every execution. `--allow` can narrow those grants per invocation. Providers are part of the pinned program.

| Provider | Behavior |
| --- | --- |
| `manual` | Stores a typed wait. Default for a returning effect. |
| `read "github.check/v1"` | Requests a typed observation from a named host reader. A recorded result can travel with a workflow. |
| `model "instruction"` | Stores a typed wait with a program-owned instruction and a strict result schema. Only these waits go to `drive`. |
| `approval` | Stores a Boolean decision. A negative answer ends the run with `Approval.Denied`. |
| Pure function | Resolves locally. Named parameters and return type must match exactly. No capabilities or explicit failures are allowed. |
| `preview` | Labels a recorded outgoing intent as a preview. |
| `outbox` | Records an outgoing intent. Default for effects without return values. |
| `disabled` | Rejects use at runtime. |

Use `let answer = await Service.method(...)` for returning effects and `emit Service.write(...)` for outbound intents. Preview and outbox entries stay local. Anyone with unrestricted CLI access can choose grants and respond to pending requests. Integrating an agent requires a trusted adapter for caller identity, review authority and remote delivery.

### Bound reads

A program can request one kind of data by declaring a versioned reader. For a complete program, see [JuniorCheck](../apps/junior-check.shr).

~~~text
struct Target { repository: Text, revision: Text, run: Int }
struct Outcome { name: Text, conclusion: Text }
effect CI.result(target: Target) -> Outcome
provide { CI.result: read "ci.result/v1" }
~~~

A read must return a struct. The quoted name identifies a handler in the host's registry. It does not grant access or select a URL. `check` lists the bindings. The host verifies the caller and the requested arguments, fetches only the permitted data and answers the exact pending step. The CLI can read a JSON response from standard input with `-`.

~~~sh
./frag --app investigation.sqlite resume 1 --step 1 --read ci.result/v1 - < check.json
~~~

A missing or incorrect binding, a stale step or a value outside the declared schema leaves the request pending. `drive` stops at reads. `playback --answer` only replaces a model reply. A checkpoint verifies each recorded request against the embedded code and reuses its result without invoking the reader. `--through` counts both reads and model replies. Manual replies and approvals cannot cross this boundary.

A trusted host can run the same calls from WebAssembly using `./frag host-runtime`. The [host adapter](../integrations/junior/host.mjs) starts an action or workflow, inspects a digest-pinned recording and resumes a matching read or model request. Each response returns a new checkpoint or preview effects. The runtime has no network, clock or storage imports. A program that uses `today()` or `now()` gets its moment from the host, in the `clock` of the request that starts it. The [Junior example](../integrations/junior/checks.md) keeps authorization, cancellation and durable writes in the host.

### A model host

In [Junior](../apps/junior.shr), `Model.choose` takes a question and returns a struct. The `provide` block declares the instruction as quoted text. Join literal fragments with `+` to keep longer prompts readable. Runtime inputs remain separate from that instruction. The compiler checks the return type and builds the JSON schema.

An editable text field in a local `view` can start with a literal or a value from the selected record. Use `label investigate.question "Question" default "Which span was slow?"` for a fixed suggestion. Use `label investigate.question "Question" default from suggestion` to take it from a `Text` column. Only an existing row has columns to read. These defaults apply to the form. CLI callers supply the complete argument list.

Use `./frag --app saved.sqlite drive 1` to connect a process to model waits in an existing run. The journal is verified first. Each stdout line has `kind: "model"`, a run `id` and a `request` with the effect name, step, provider, instruction, arguments and result schema. Reply on stdin with one line of at most 16 KiB. The first answer for run 1 in Junior could look like this.

```json
{"id":1,"step":1,"value":{"intent":"Question","source":"Trace"}}
```

The adapter owns the IDs. It wraps only the model's JSON result as `value`. Stale replies, extra fields and invalid enum members leave the current wait pending. Loading a new adapter process resumes at the first unanswered request. A host can send `{"error":"Provider unavailable"}` to interrupt the batch. The CLI exits nonzero on transport or validation errors.

The final stdout line on success is a `stop` event with the run ID, status and reason. Reasons include `read`, `manual`, `approval`, `terminal` and `limit`. A terminal run may have failed with a typed application error. Inspect `runs ID` for the full result. The default limit is eight model requests per invocation. `--limit` accepts 1 through 32. No model response can answer a pending human approval through this protocol. `resume` is still available to a trusted operator.

The optional `dev --model-stdio` switch makes the loopback desk use the same request and response lines. It emits a stop marker after each batch, including interrupted ones, so the adapter can release the model. Without this switch, `dev` retains manual review and typed testing. See the [local adapter and recovery walkthrough](junior.md).

## Dependency plans

Reproduce the PR example in a fresh workspace.

```sh
run_release() { ./frag --app tests/fixtures/release.shr --db "$dir/Release.sqlite" "$@"; }
run_release fork checks
run_release call pass_checks '{"id":82,"commit":"a206c17"}' --branch checks
run_release agent checks ready '{"id":81}'
run_release agent checks ready '{"id":82}'
run_release explain 5
run_release plan checks 3 5
run_release apply checks 3 5
```

Proposal 5 reads the version of PR 82 written by proposal 3. Proposal 4 changes a different PR. The explanation includes 3 and 5 only. Selecting 5 alone reports `requires_selection: [3]`. The runtime never silently approves prerequisites.

`diff` and `plan` simulate pending actions in branch order. Each proposal exposes direct dependencies, outstanding transitive prerequisites, grants, recorded replies, effects and current records. A dependent action can run once the listed prerequisites are selected. A blocked one has a failed prerequisite, a changed record, a revoked grant or another replay error. Applying a batch rechecks all selected proposals inside a transaction, regardless of when the plan was generated.
