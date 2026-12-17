# Compare a checkout incident

`shrapnelIncidentPlugin({wasm, authorize})` in [incident.mjs](incident.mjs) adds one read-only Junior tool, `compare`. It takes no arguments. It replays the saved payment review under the original checkout program and one candidate program, using the same recorded ledger read, and reports both decisions. It never approves, charges, edits or saves anything.

## Install

`wasm` is a trusted host runtime built with `./frag host-runtime`. It must support operation 9. `authorize(ctx, signal)` runs on every call. It resolves the tenant, principal and thread from `ctx`, never from tool input or the Sentry event, and returns the assignment or `undefined` to deny:

~~~js
{
  tenant, principal,
  eventId, runId,          // 32 lowercase hex digits
  checkpoint,              // object, JSON text or bytes
  digest,                  // pinned checkpoint SHA-256
  sourceDigest,            // pinned SHA-256 of the trusted original program
  candidate,               // candidate program text
  candidateDigest          // pinned SHA-256 of candidate
}
~~~

Pin each digest independently of the bytes it names. A checkpoint's own `digest` field, a Sentry tag or an event field conveys no authority. To link a Sentry event, use [`resolveCheckpoint`](../sentry/README.md) inside `authorize`. Load any storage key in that callback and pass the checkpoint data to the tool.

## Output

~~~js
{
  eventId, runId, digest, candidateDigest,
  reused: 1, committed: false,
  original:  {id, cents, status, decision, chargeCents},
  candidate: {id, cents, status, decision, chargeCents}
}
~~~

`chargeCents` sums only the previewed `Payments.charge` intents produced by projecting the review. Source, ledger replies, model text and changed records are never returned.

## What fails closed

The tool rejects the call with a fixed message and a `reason` of `not_authorized`, `invalid_assignment`, `stale_candidate` or `mismatch` if any of these are true:

- The thread is missing, authorization is revoked or throws, or the tenant or principal is blank.
- An ID or digest is malformed, or the checkpoint can't be parsed.
- The candidate doesn't hash to `candidateDigest`, or it's the original program.
- The runtime can't verify the checkpoint against `digest`, or the saved run is not the trusted original's `Checkout.retry` stopped at `Review.retry` after a single `Ledger.lookup` for the same order and amount. The checkout must contain one timed-out order.
- The candidate doesn't compile or asks a different question.
- The comparison changes the order, amount, status, action, provider or approval type. It also fails if it adds a model instruction, a new wait, a non-preview or foreign effect, a charge for another order or amount, or any row change outside the expected transition. The checkout must defer every row write until review. A charge must create exactly one preview. A hold or reconciliation must create none.

Host and callback error text is never forwarded because it may contain source or customer data.

## Test

~~~sh
npm test --prefix integrations/junior
npm run test:incident --prefix integrations/junior
~~~

The tests run the [actual checkout](../../examples/incident/checkout.shr) with the host runtime. The operation 9 tests compare it against separate starts and resumes of each version. The [engine fixture](core/incident.test.ts) exercises worker recovery and denial after revocation inside the pinned Gluevy Junior fork. See the [setup and isolated test commands](../../docs/incident.md#verify-the-integration).
