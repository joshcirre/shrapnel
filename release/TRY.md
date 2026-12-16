# Try Shrapnel in five minutes

Junior investigated a real failing GitHub check. The machine that ran Junior is gone. You have the saved evidence. Can you try a different diagnosis without fetching the logs or paying for another model call?

Use the commands below after installation. If you unpacked the archive directly, use its full path to `shrapnel` instead. Work in an empty directory. The first three exercises require no account, model, network or language toolchain.

## 1. Try two plans using the same evidence

~~~sh
shrapnel doctor
shrapnel demo --save compare.shrun
shrapnel demo --try isolate --save isolate.shrun
~~~

Junior wanted to measure the timing of a flaky test. Your first alternative compares the commit with its parent. Your second runs the test in isolation. Each command reuses two recorded GitHub observations and substitutes a choice at the model step. Both stop for review. Neither runs a test against GitHub.

## 2. Reopen the decision

Copy `compare.shrun` to another machine running this alpha, or keep working here.

~~~sh
shrapnel recover compare.shrun --through 2
shrapnel recover compare.shrun --expect-digest bbf2b5f77d9a4915866bc594aaa4e9764ca884093116d666265833c42420b1be
~~~

At step two the next request is `Model.plan`. The full recording includes your choice and stops at approval. The original investigation is unchanged.

## 3. Change the agent

~~~sh
shrapnel new my-agent --template agent
cd my-agent
shrapnel test
shrapnel playback app.test.json --through 2 --answer '{"experiment":"Isolate"}'
~~~

Change the text returned for `TraceTiming` in `app.shr`. Run `shrapnel test` again. The test catches a changed review even if the code still type-checks. Restore the text to get a passing test.

## 4. See a patch fix a failing check

In a fresh directory, reopen a separate JavaScript repair with a deliberately missing block. Inspect the proposed edit before approving it on the disposable copy.

~~~sh
shrapnel recover --demo --out junior.sqlite
shrapnel --app junior.sqlite export-files --out before
shrapnel --app junior.sqlite resume 1 --step 3 true
shrapnel --app junior.sqlite export-files --out after
diff -u before/alerts.mjs after/alerts.mjs
~~~

The alert now fires at five errors. With Node installed, run `node before/check.mjs` to see the failure and `node after/check.mjs` to see all three checks pass.

## Keep your recordings private

A recording may contain source, table data, prompts and replies in clear text. Only open recordings from a source you trust. A digest checks the payload against a known value. It cannot establish authorship. Keep a separate backup and a copy of the CLI that wrote the recording.
