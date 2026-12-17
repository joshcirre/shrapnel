# Reopen a failed GitHub check

A [Junior integration job](https://github.com/getsentry/junior/actions/runs/49908932815/job/153816541998) failed. GitHub flagged lines 108 and 78 of `timer-backoff.test.ts`. A local Qwen model suggested measuring when the expected event arrived. You want to try comparing the commit with its parent. The first worker is gone.

From a checkout with Rustup, a C toolchain and Node 22.14 or newer, run these commands.

~~~sh
./junior check --demo
./junior check --demo --try CompareParent
~~~

The first command restores the original review. The second keeps both GitHub observations and replaces just the proposed test in a fresh copy. Both work offline after building the CLI. They make **zero GitHub requests and zero model calls**. You supplied the alternative. Neither command runs a test, edits the repository or sends a message.

The [public recording](../examples/junior-check/review.shrun) came from check `153816541998` on commit [2675df13d9b8](https://github.com/getsentry/junior/commit/2675df13d9b8a2586dc0391230510e4db754eebf). The CLI captured public check metadata and used Qwen3 4B Instruct locally. GitHub can expire the original job. The recording remains usable on its own.

## What Junior saved

The [program](../apps/junior-check.shr) contains the investigation. The application under test can use any language.

~~~text
let check = await GitHub.check(target)
let evidence = await GitHub.evidence(target, check)
let location = first_location(evidence)
let comparison = compare(evidence)
let plan = await Model.plan(check.name, check.conclusion, location, comparison)
~~~

| Saved step | What the next worker knows |
| --- | --- |
| 0 | The assigned repository, full commit SHA and check run ID. |
| 1 | The check name, revision, status, conclusion, app, suite, annotation count and finish time. Only a completed failure or timeout continues. |
| 2 | Failure file locations and outcomes of other completed checks with the same name, commit, app and suite. A new plan can start here. |
| 3 | The selected experiment and the exact review request. A new review decision is required. |

Two reads can take three HTTP GETs. The [adapter](../integrations/junior/github-check.mjs) reads the [check](https://docs.github.com/en/rest/checks/runs#get-a-check-run), [other attempts](https://docs.github.com/en/rest/checks/runs#list-check-runs-for-a-git-reference) and, when present, [annotations](https://docs.github.com/en/rest/checks/runs#list-check-run-annotations). It takes one page of up to 100 items from each list and marks partial results. It discards messages, titles, raw details, exit-code markers and API links. Only the check name, conclusion, first recorded failure location and comparison reach the planning model.

This is a record of what the worker observed. It cannot reconstruct a checkout, a database, a CI runner or the cause of a failure from GitHub metadata. A passing attempt on the same commit is a reason to investigate the difference. It does not prove flakiness.

## Investigate another check

Use a GitHub account authorized to read checks in the repository. The local runner uses `gh api` on github.com. Pick a **check run ID** from GitHub Checks. A workflow run ID is a different identifier. Supply the full lowercase 40-character head SHA. The reader rejects a mismatched run or revision. Set `CHECK_RUN_ID` and `HEAD_SHA` to values from the Gluevy fork for this example.

~~~sh
work=$(mktemp -d)
./junior check --github gluevy/junior \
  --run "$CHECK_RUN_ID" --sha "$HEAD_SHA" \
  --db "$work/check.sqlite" --checkpoints "$work/steps" --save "$work/review.shrun"
~~~

The command uses the [local model setup](junior.md#try-it). Use `--model FILE` for another GGUF or `--port PORT` for a compatible local server. Use `--try Isolate`, `--try TraceTiming` or `--try CompareParent` to supply the experiment without inference. Add `--json` for the review, file locations, saved digest, reused steps and call counts. Choose a new database and new output files for each investigation.

## Continue on another machine

Keep the SHA-256 printed for each step in a separate trusted record. Transfer the selected file privately. Step 003 contains two completed reads and a pending model request. This is enough to change the plan even when the original model never replied.

~~~sh
./junior check --open step-003.shrun --expect-digest "$STEP_003_DIGEST" \
  --try CompareParent --db alternative.sqlite --save alternative.shrun
~~~

For a completed recording, omit `--try` to see the original review. Pass `--model` or `--port` to ask a model for a new plan against the saved observations. Reopening never invokes the GitHub reader. The original stays unchanged. If you only have the SQLite journal, `./junior continue 1 --db FILE.sqlite` can retry the pending model step.

The native CLI can inspect a trusted recording without Node, GitHub or a model. It verifies the full journal before restoring an earlier step. The high-level check command pins the current application source. Use `frag recover` for other compatible historical programs.

~~~sh
pin=2c545a36d027ca8dea5f531c514742ef7c80025a782d800ace5da315e1e792c9
./frag recover examples/junior-check/review.shrun --expect-digest "$pin" --preview
./frag recover examples/junior-check/review.shrun --expect-digest "$pin" --through 2 --out retry.sqlite
./frag --app retry.sqlite resume 1 --step 3 '{"experiment":"Isolate"}'
~~~

**Keep private runs private.** A checkpoint contains the program, initial tables, arguments, saved observations and pending request in clear text. Repository names, check names and paths may be sensitive. A digest verifies the bytes against the copy you trust. It cannot authenticate a GitHub response, prove who supplied a plan or grant access. A local operator can supply test responses. Manual responses and approvals stay in their original journal.

See [the Junior integration](../integrations/junior/checks.md) to run the same program inside a Junior worker, and [the language reference](workflows.md#bound-reads) to implement another reader.
