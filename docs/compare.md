# Check a patch against a recording

A test author can forget to assert the arguments of a message. An agent can keep the right number of tickets while routing one to the wrong team. A saved session lets the next author check what the app actually did on the original inputs.

## Start with one executable

From a checkout, build with `./frag dist`. The following also works on a machine with only that executable. Use a new filename for each recording.

```sh
./frag --app @embedded record "A late batch invalidates the original draft" --out incident.sqlite
./frag --app @embedded compare --from incident.sqlite
./frag --app incident.sqlite serve --demo
```

Open [Fire Drill](http://127.0.0.1:7316/). Step 1 shows the first draft, step 2 shows the invalidation, step 3 shows the correction and step 4 shows the approval. The server lets you edit this file. Preserve the original if you want to keep it as a fixed test.

A recording can also come from a keyed room, `trial --save`, a [Postgres snapshot](hosting.md#move-a-session-in-either-direction) or a consistent local SQLite backup. It contains the program, seed and accepted decisions. It omits keys and private rehearsals. A local `.sqlite` file also keeps [attempts that a rule refused](upgrades.md#read-the-report). A download doesn't. Use trusted recordings and code. Store them as private application data.

## Bring a hosted session back to your laptop

Play a live room on a local server, a Worker or a Postgres host. A reviewer with download permission can choose **Verify replay** and then **Download recording**. The button appears after the first event. The download covers all rooms up to the verified event, even if you are viewing an earlier step or another change arrives during the download.

The downloaded JSON contains participant IDs, roles, request IDs, submitted inputs, branch points, review feedback and event hashes. It omits the program, seed, grants, credentials and computed decisions. Keep the file private. To recreate the full SQLite session, use the original trusted program, seed, runtime and grants. For the bundled Fire Drill example, save the download as `review.json` and run these commands beside the executable.

```sh
./frag --app @embedded restore --from review.json --out review.sqlite
./frag --app review.sqlite verify-session
./frag --app review.sqlite serve --demo --port 7317
```

In a project created with `frag new`, run `frag restore --from review.json --out review.sqlite` in the project directory. In this checkout, use `./frag --app tests/fixtures/fire-drill/live.shr restore --from review.json --out review.sqlite`. If the original server restricted capabilities with `--allow`, use the same list. A matching program in another trusted SQLite session can supply the original image and grants via `--app other.sqlite`.

Restore checks the fingerprint, recreates each decision and verifies its digest before writing a new file. Existing output files are refused. For stronger checks when moving between machines, take the **Latest event digest** from **Verification hashes** on the original host and pass it separately as `--expect-digest HASH`. This also detects a file shortened to a valid earlier prefix. A hash inside a file alone cannot prove who prepared it.

Keep `review.sqlite` as the original test case. Run `./frag --app candidate.shr compare --from review.sqlite` to check a patch. If you want to continue the investigation, make a copy of the database first. The local copy is independent of the hosted session.

## Find a regression the examples miss

Here the [reference scenario](../tests/fixtures/fire-drill/live.shr) promises a ten-minute follow-up and the [external responder](../examples/responder.mjs) chooses eight. Both are valid. Try an edit that rounds eight up to nine on the late batch. Run from the checkout with Node installed.

```sh
mkdir -p target
case_dir=$(mktemp -d target/comparison-XXXXXX)
node examples/responder.mjs --save "$case_dir/incident.sqlite"
cp tests/fixtures/fire-drill/live.seed.json "$case_dir/candidate.seed.json"
sed 's/emit Support.post(customers, minutes, message)/if customers == 3 and minutes == 8 { emit Support.post(customers, minutes + 1, message) } else { emit Support.post(customers, minutes, message) }/' \
  tests/fixtures/fire-drill/live.shr > "$case_dir/candidate.shr"
./frag test "$case_dir/candidate.shr"
./frag --app "$case_dir/candidate.shr" compare --from "$case_dir/incident.sqlite" --values
```

All five source scenarios pass. The comparison exits with status 1. This is the first difference in its JSON report.

```json
{
  "seq": 3,
  "room": "main",
  "at": 2,
  "action": "notify",
  "kind": "effect",
  "effect": "Support.post",
  "path": [0, "args", "minutes"],
  "recorded": 8,
  "candidate": 9
}
```

`seq` counts events across all rooms. `at` is the room checkpoint immediately before the decision. The path starts at the first effect, using a zero-based index. `--values` is for local inspection. Without it, the report omits differing values and runtime error text. It can still include identifiers, room names and field names. Keep reports private.

Run the original program against the same file. All four events match, including the approval.

```sh
./frag --app tests/fixtures/fire-drill/live.shr compare --from "$case_dir/incident.sqlite"
```

## What a match means

1. Shrapnel opens the recording read-only, validates the original program and verifies the complete journal. A damaged file stops the comparison.
2. The candidate uses the stored seed and at most the recorded grants. A different workspace, table schema or newly requested capability is reported at sequence zero. The candidate's sibling seed and its scenario expectations are separate inputs to `test`.
3. It compares the starting screen for each role. Choices, order, fixed arguments, editable fields, defaults, visible evidence, typed facts and metrics matter. Changing the color or grouping of the same evidence is fine.
4. At every recorded checkpoint it runs the same request through both programs on the verified, immutable state. It checks the resolved decision, review requirement, observations, writes, effects and what a [call](calls.md) gives back. It also compares the resulting screens and the readiness of other drafts after a state change. A fork uses its recorded parent and step. A page that stops with the same error in both programs counts as equal.
5. It stops at the first difference. A historical approval cannot authorize a changed effect. The comparison writes no file, contacts no provider and changes no deployment.

`matches: true` and exit code 0 mean that the tested history agreed. A mismatch produces a JSON report on stdout and exits nonzero. Compilation and recording errors produce a diagnostic on stderr. For a test runner, check the exit status before reading `matched_events`. Compare both old and new behavior on additional inputs using [scenarios](sessions.md#test-a-conversation) and [trials](trials.md).

A match covers only the recorded paths. It does not migrate a session, rewrite a program fingerprint, test a live integration or check unobserved inputs. Keep the original program with the original journal. To move a live session to the changed app, [upgrade it](upgrades.md).
