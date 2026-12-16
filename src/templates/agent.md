# Reopen an investigation

Junior investigated a failed GitHub check. The saved plan suggests measuring how long a test waits for an event. Compare that with another plan using the same file locations and check results.

```sh
shrapnel test
shrapnel playback app.test.json
shrapnel playback app.test.json --through 2 --answer '{"experiment":"CompareParent"}'
```

The last command keeps both GitHub observations and substitutes your decision. Try `Isolate` instead of `CompareParent`. Each command stops at review. Nothing calls a model, reads GitHub or edits the fixture.

## Change the program

Open `app.shr`. Find `fn propose` and change the wording for `TraceTiming`. Run `shrapnel test`. The replay should fail because the reviewer would receive a different plan. Undo the change and rerun the test. The expected review, input and three saved replies are visible in `app.test.json`.

## Use your own host

`shrapnel check` shows the declared effects and bindings. The CLI stops at each external request. A connected host must authorize the repository and supply values matching those schemas. Treat received text as untrusted data. The example never installs credentials.

Run `shrapnel demo --save review.shrun` to export a separate copy of the built-in demonstration. Open it with `shrapnel recover review.shrun`. The built-in demo always uses its original code. The commands at the top of this file exercise your edited program.

Keep private data out of Git. The starter fixture contains public check metadata. Other fixtures and recordings can expose private source, prompts and observations.
