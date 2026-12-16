# Recover Junior

This experimental build includes a recording of a local model fixing a
JavaScript alert. Junior had proposed a patch when the demo simulates losing
the machine. The example drops one block from the saved run and scrambles
the others. Use an empty directory. Start by inspecting the saved review.

~~~sh
./shrapnel recover --demo
./shrapnel recover --demo --through 1
./shrapnel recover --demo --out junior.sqlite
./shrapnel --app junior.sqlite runs 1
~~~

Step 1 holds the diagnosis. Step 2 holds the proposed edit. Restoring the
second answer leaves the decision with you. The model stays offline.

Inspect the original files with your editor. The agent wants to replace
the strict comparison with one that also includes the fifth error.

~~~sh
./shrapnel --app junior.sqlite export-files --out before
./shrapnel --app junior.sqlite resume 1 --step 3 true
./shrapnel --app junior.sqlite export-files --out after
diff -u before/alerts.mjs after/alerts.mjs
~~~

To decline instead, supply false at step 3. No other directory changes.
You can also check the two reviewed exports if you have Node installed.
The first fails at five errors. The second exits successfully.

~~~sh
node before/check.mjs
node after/check.mjs
~~~

Only use trusted checkpoints. They contain source code, table data, model
inputs and answers in clear text. Keep a copy away from the agent machine.
The checksum checks integrity. It cannot identify the author.

[Source and limitations](https://github.com/joshcirre/shrapnel/blob/main/docs/recovery.md)
