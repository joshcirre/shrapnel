# What are you approving?

An agent makes a shipping label for Ada at **14 Maple St**. Ada corrects it to **41 Maple St** before you approve. The order number is still 42. The label is already wrong.

[Try the same order five ways](https://shrapnel-lang.pages.dev/compare/) or [take over Ada’s order](https://shrapnel-lang.pages.dev/compare/try/#run-address) just before approval.

## The short answer

For this one label I'd write the check in TypeScript. Rebuild the request at approval and compare it with the one the reviewer saw. That caught every outdated request in this test with the fewest reviews.

I'd use a Shrapnel proposal if **any change to a record behind the draft** should trigger a new review. The program declares what it can read. The runtime tracks which records it actually read, carries those checks across a restart and keeps a history that someone else can replay. You can get the same approval decisions in TypeScript by tracking record versions yourself.

The reason I'd keep that history is the [next release](https://shrapnel-lang.pages.dev/compare/#replay). We tried a change that passed every test and got one saved order wrong. Replaying it found the first different booking request.

## One decision, end to end

1. **Draft.** A script acting as the agent reads order 42, customer 7 and address 9. It asks to print a label. The draft is saved. Nothing is approved yet.
2. **Pause.** The Shrapnel process exits. The runner opens its SQLite file in a new process without passing in the original program. The TypeScript app closes and reopens its SQLite connection at every step, reconstructing state from the same seed and its saved events. It still needs the TypeScript program and seed.
3. **Edit.** Another participant changes a record while the draft is pending. The original draft still says 14 Maple St.
4. **Approve.** The runner submits that draft at the latest revision. Shrapnel refuses the old draft with `stale_proposal`. The failed attempt adds no event. In TypeScript the outcome depends on which check the programmer selected.
5. **Try again.** If blocked, the agent drafts again. The reviewer approves the replacement. The runner checks the actual committed label and any delivery cost. It deliberately keeps wrong approvals in the results.
6. **Replay.** The TypeScript app rebuilds its order from committed steps. Shrapnel verifies its journal and compares the run against the source program. You can also export a practice run and restore it on a different host.

The two SQLite implementations use the same [initial data](../website/shipping.seed.json). The [runner](../examples/shipping.mjs) declares the expected name, street and cost independently. Each policy gets a fresh database per case. The TypeScript code uses a transaction for the check and append. All versions reject a closed order and require the current draft. The comparison tests the first approval of that draft.

## Eight cases, five checks

| First approval | Outdated requests accepted | Outdated requests caught | Extra reviews | Matching requests approved |
| --- | ---: | ---: | ---: | ---: |
| TypeScript, check the open order and draft ID | 3 | 0 | 0 | 5 |
| TypeScript, compare the printed name and street | 1 | 2 | 0 | 5 |
| TypeScript, compare the full request | 0 | 3 | 0 | 5 |
| TypeScript, check record versions | 0 | 3 | 2 | 3 |
| Shrapnel, use a proposal | 0 | 3 | 2 | 3 |

Each row covers the same eight cases. Three changed what would be printed or booked. An **extra review** means the label and any booking still matched. A team may want that review.

- Correcting the street or recipient made the old label wrong.
- Editing a different address or making no edit let the draft through.
- Renaming the address from Home to House, or changing the street and changing it back, triggered the two extra reviews. A record changed even though the final request stayed the same.
- Raising the courier quote from $9 to $29 made no difference to a label-only draft. The quote was visible on screen.
- With delivery included, that same edit mattered. Checking only the printed text accepted the old $9 request. The full request check and both record checks stopped it. The reviewer could then approve a fresh $29 request.

See [all inputs, outputs, event counts and hashes](../website/shipping.run.json). The [comparison screen](../website/compare.shr) uses a [summary](../website/compare.seed.json) of those runs. Its buttons follow the recorded outcomes even with scripts off. The [shipping desk](https://shrapnel-lang.pages.dev/compare/try/) runs the actual Shrapnel program in WebAssembly, with an in-memory journal. Neither page runs Node or SQLite.

## Take over the test

Try the same $20 increase twice. Open [just the label](https://shrapnel-lang.pages.dev/compare/try/#run-label) and [the label with delivery](https://shrapnel-lang.pages.dev/compare/try/#run-courier). In the first, you can approve. In the second, the $9 draft is blocked. Choose **Request fresh draft** to see the $29 price before you decide.

Each **Open this draft** link loads the [steps saved by the SQLite test](../website/shipping.recordings.json) up to the first approval attempt. Shrapnel runs those steps again in your tab. You can inspect the original draft, make new edits and approve or return it. Refresh to return to the same decision. To start from scratch, open the [empty desk](https://shrapnel-lang.pages.dev/compare/try/).

The site build checks each recording against the program and seed. The browser tests download the history before taking the next step and compare every event and digest with the original. You can make the same check by choosing **Verify replay** and **Download recording**.

## The screen says $31. The booking says $29.

We took one more order through the browser. This one is separate from the eight approval tests. We saved the published page, disconnected the browser, opened [the courier example](https://shrapnel-lang.pages.dev/compare/try/#run-courier) and changed the price again, this time to $31. We requested a new draft and approved it. We restored [the six steps](../examples/shipping-order.json) in a Linux container with networking disabled. The browser and SQLite agreed on the history.

Then we deliberately capped the booking request at $29 in a temporary copy. The price on screen still came from the original quote. The shipped app has no cap.

| Step | What happened | Result with the cap |
| --- | --- | --- |
| 1 | Include delivery | Matched |
| 2 | Draft the label and $9 booking | Matched |
| 3 | Change the quote to $29 | Matched |
| 4 | Change it again to $31 | Matched |
| 5 | Request a fresh draft | The original asked the courier for $31. The copy asked for $29. |
| 6 | Approve the $31 draft | Replay had already stopped at step 5. |

All eight scenarios in `shipping.shr` passed with the bug. None asked for delivery above $29. The comparison caught the difference in the `dollars` argument to `Courier.book` while preparing the draft. Removing the cap matched all six steps. [See the recorded comparison](https://shrapnel-lang.pages.dev/compare/#replay) or [inspect the approved order](https://shrapnel-lang.pages.dev/compare/try/#run-receipt).

You can build this in TypeScript too. Our reference saves the actions people took. To check a new version, keep the old implementation and inputs, or save the calls you expect. Run the same actions again without making live bookings, compare the requests and report the first difference. Shrapnel provides that comparison for declared effects. It can show that behavior changed. A person still decides whether the change was intended.

The [runner](../examples/shipping.mjs) creates the altered app in a temporary directory, runs the scenarios, restores the order, checks the first difference and verifies the original. The `release` entry in [the results](../website/shipping.run.json) includes both snippets and the two comparison reports.

## What each app owns

| Job | [TypeScript + Node](../website/shipping.ts) | [Shrapnel](../website/shipping.shr) |
| --- | --- | --- |
| Define the order and what the agent may request | Types and a draft constructor | Tables, a proposal and preview effects |
| Check the whole visible request | Rebuild and compare fixed-shape objects, including the optional quote | The built-in proposal check is stricter |
| Require review when an input record changes | Save revisions on the draft, increment on each edit and compare on approval | Read the record inside the proposal. The runtime tracks it |
| Store and replay accepted steps | Write the event table, transaction and replay loop in the example | Use the session runtime and SQLite host |
| Offer a person and an agent different controls | The comparison runner calls functions directly. The reference has no separate role or browser UI | Declare a screen with human edits and an agent proposal. The runtime provides roles, review and history |
| Move a run | Bring the TypeScript program, seed and database | Reopen the native SQLite file or restore an input recording with the matching program, seed and grants |

### Adding delivery

The important line in Shrapnel is `quotes.get(id)`. It executes only if the order includes delivery.

```text
if order.delivery {
  let quote = quotes.get(id)
  orders.update(id, cost: quote.dollars)
  emit Courier.book(id, quote.dollars)
}
```

The programmer still has to read the correct quote, declare access, choose what to show and decide which effects require review. A field on a screen doesn't make it part of a proposal. A changing value in another service is invisible unless the app brings it into the data the proposal uses.

The TypeScript version can express a different rule very simply.

```ts
if (check === 'request') return JSON.stringify(next.request) === JSON.stringify(draft.request);
```

Both objects here come from the same constructor, with stable key order and plain values. For more complex requests, define what equality means. To require a review even when the values match again, the example compares address, customer and optional quote revisions instead.

## Try the handoff

1. Open the [shipping desk](https://shrapnel-lang.pages.dev/compare/try/), click **Run demo agent**, change the street and select **Correct delivery address**. Try **Request fresh draft**, then **Approve**.
2. Select **Draft submitted** in the history. Choose **Fork here** and **Create room**. The copy begins without pending approvals. Try including delivery and changing its price. Switch rooms to compare.
3. Choose **Verify replay** and **Download recording**. A recording includes participant names and submitted values across rooms. Use fictional data. The browser keeps the current run in this tab until you reload or leave.
4. Open the same app in a fresh tab. Choose **Open recording**. Shrapnel replays the inputs before displaying them. Matching hashes check consistency with the app and history. They do not establish who made the recording.
5. To continue outside the browser, also save `app.shr` and `app.seed.json` from the download dialog. Put them next to the recording. With a [standalone Shrapnel executable](hosting.md), substitute the recording's filename for `run.json`.

```sh
shrapnel --app app.shr restore --from run.json --out replay.sqlite
shrapnel --app replay.sqlite verify-session
shrapnel --app replay.sqlite serve --demo
```

## Reproduce the comparison

Use Node 26 and the repository's [Rust toolchain](../rust-toolchain.toml) with a C compiler for SQLite. No npm dependencies, model, database server, carrier credentials or cloud account are needed.

```sh
git clone https://github.com/joshcirre/shrapnel
cd shrapnel
node examples/shipping.mjs
```

With a matching standalone executable, use `SHRAPNEL_BIN=/path/to/shrapnel node examples/shipping.mjs`. For just the eight Shrapnel scenarios, use `./shr test website/shipping.shr`.

By default the runner compares its output byte for byte with the three checked-in files containing results, screen data and recordings. If the cases change, inspect the outcomes, run `node examples/shipping.mjs --write` and review the resulting diff. The saved $31 order is an independent input. It requires its original compiled program, seed and grants for restoration. To try a changed program, restore the original first and [compare the candidate](compare.md). The [browser tests](../tests/browser/page.mjs) also exercise the generated decision tree and restore a two-room browser run into native SQLite.

## Limits

These are eight hand-picked examples using one writer at a time. The agent is a scripted caller. Printing and booking are previews. An approved $9 request means the program accepted those details. No parcel moved and nobody paid. Replaying a session cannot undo a real external action.

This experiment compares approval policies. It doesn't establish relative speed, general reliability, development cost or adoption. The TypeScript reference is a small program with a purpose-built event log. A team with an existing workflow framework may already have many of these features. Shrapnel adds a language and runtime to learn, uses whole-record checks in this example and requires matching code, seed and grants for direct restoration. Use [compare](compare.md) to try a changed program against a recorded run.
