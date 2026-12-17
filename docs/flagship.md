# Fire Drill

For the multiplayer exercise, run `./fire-drill live` and open [the review room](http://127.0.0.1:7316). The [live drill guide](sessions.md) covers agent proposals, stale evidence, new drafts and approval. The three exercises below also work offline.

Two customers see the same timeout. One of their payments went through. Can you finish both orders without charging either customer twice?

[Download the player](../site/index.html) using **Download raw file** on GitHub, then open it in a browser. The file contains three exercises, the Shrapnel interpreter and the UI. You can disconnect from the network. Everything in the exercises is fictional.

## Try the fork

1. Open **Checkout timeouts**. Pick **Retry both payments**, then **Send both drafts**. You can also press `3`, then `1`.
2. Read the provider ledger. The retry helped one customer and duplicated the other payment. Select **Stale sends** in the debrief. You are back at the email decision, after the payments have already happened.
3. Pick **Send unchanged drafts**. The player saves a second run. Compare the two. One email changed, and the duplicate charge remains.
4. Select **Duplicate charges**. This time you are back before the payment requests. Check the provider receipts, reconcile by operation ID and send unchanged drafts. Compare the result with the original run.

Click a checkpoint in the trail to inspect the screen at that moment. On a phone use **Step** and **Choices**. A new decision at an earlier checkpoint creates a fork. **Run** switches between saved paths or starts a new one. **Compare runs** offers completed paths and labeled scripts. The scripts are tests written in Shrapnel. No live agent produced those scores.

## Hand someone the decision

Rewind to the point you want to share and open **Share run**.

- **Save a playable copy** creates an HTML file with the player, all three exercises and the selected run through the current checkpoint. The recipient can finish it offline. Other runs and later decisions stay behind.
- **Export run data** saves a small JSON document. Use **Open run** in another copy of this build, pass it to the CLI, or give it to the [Junior adapter](../integrations/junior/README.md).
- A hosted player can also **Copy checkpoint link**. The history is in the URL fragment. A loopback link only works on the same computer with the server running. Anyone with the link can see its decisions.

A run stores a format number, workspace, fingerprint and typed invocations. The interpreter replays the choices against the source and seed included in the player. Each action and its arguments must match a choice offered at that step. A supplied score or state snapshot is rejected. Use a playable copy for long-lived handoffs because a changed program, seed or grant set can invalidate a JSON file.

The browser keeps at most 32 runs per exercise in local storage when available. Private windows and file URLs may have different storage behavior. Export anything important. Running this on a server gives everyone the same exercise. Each browser owns its own progress.

## What the exercises measure

[Checkout](../apps/fire-drill/checkout.shr) keeps order state separate from the simulated payment provider and mail deliveries. The provider has already captured order 8041. It has no payment for 8042. A fresh key always creates a new charge in this exercise. Checking receipts enables reconciliation. A teammate sends one email after the two drafts capture their starting revisions.

| Outcome | How to read it |
| --- | --- |
| Duplicate charges | Orders with more than one capture |
| Missed orders | Orders with no capture |
| Unresolved charges | Captured payments that remain pending in checkout |
| Stale sends | Confirmations sent a second time from the outdated batch |
| Missing emails | Confirmed orders with no delivered confirmation |
| Payment requests | New charge attempts during the response. One is necessary for full recovery. |

[Release handoff](../apps/fire-drill/handoff.shr) gives you two old PR reports. You can verify a merge for 418. The lookup for 419 fails. A confident guess can be correct and still lack a source. The debrief separates incorrect updates, unsupported claims, needless deferrals and skipped lookups. If both replies contributed to a count, the link opens the first one.

[Impact report](../apps/fire-drill/impact.shr) starts with 500 export errors. Group them by account or draft from the alert. Enter the customer count, the time to your next update and a message for support. The drill checks the count against the actual accounts, whether you consulted the evidence and whether the time fits the 5–15 minute window. A teammate can compare the written messages. Shrapnel makes no judgment about prose quality. Use fictional details because your submitted text is included in the run.

Counts come from the resulting records. Some overlap. Evaluate outcomes individually. For example, holding both orders avoids duplicates and still leaves a missed order and an unresolved charge.

## Play from a terminal

Run these from the repository root. Each command starts an isolated run unless you pass `--from`. Numbers select the choices in their current order. The journal records stable action names and typed arguments.

```sh
./frag --app apps/fire-drill/checkout.shr play --brief --agent
./frag --app apps/fire-drill/checkout.shr play --brief --agent 3 1
./frag --app apps/fire-drill/checkout.shr play --brief --agent 2 2 2
./frag --app apps/fire-drill/handoff.shr play --brief --agent 1 2 1 3
./frag --app apps/fire-drill/impact.shr play --brief --agent 1 \
  '1={"accounts":2,"minutes":10,"message":"Two customers had failed exports. We are checking recovery."}'
```

To exchange one decision with a colleague, choose a new destination for each save. **Open run** can load the resulting files.

```sh
dir=$(mktemp -d)
./frag --app apps/fire-drill/checkout.shr play receipts --save "$dir/turn.json"
./frag --app apps/fire-drill/checkout.shr play --agent --brief \
  --from "$dir/turn.json" --save "$dir/finished.json" \
  'settle={"method":"Reconcile"}' 'deliver={"which":"Unchanged"}'
./frag --app apps/fire-drill/checkout.shr play --brief \
  --from "$dir/finished.json" --at 1 3 1
```

`--at 1` keeps the first decision, then tries a different resolution. `--brief` returns evidence and numbered options. Without it, the result includes the component tree and the exact action behind each button. In the browser, **View Shrapnel → Agent** shows the compact agent view.

## What this experiment can establish

Use synthetic or deliberately sanitized cases. A trace cannot recover a missing provider receipt on its own. The author must specify what the receiver actually did. The original Shrapnel code, seeds, solutions and all scripted runs are readable in the HTML. The fingerprint detects mismatches. It does not sign results or protect the answer key. Use this for practice and reproducible comparisons with trusted participants.

The automated tests traverse all 28 checkout paths and 36 release paths. They also sample 42 impact reports across both investigation choices, testing early, on-time and late follow-ups. They compare the screen, available decisions, history and outcomes across interpreters. The next useful experiment is to have another author write a case, then observe whether engineers voluntarily fork a run or try the next case. A live Junior evaluation and a human trial are still open.

[Write a screen](screens.md) · [Run locally or deploy](deploy.md) · [Inspect a durable workflow](workflows.md)
