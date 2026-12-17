# Connect a Sentry event to a Shrapnel checkpoint

A Sentry event can point to the checkout that failed without carrying a copy of the order. The [working example](../../docs/incident.md) uses `@sentry/node` pinned to `11.27.0` with a private in-memory transport.

~~~sh
cd integrations/sentry
npm ci --ignore-scripts
npm test
~~~

## Record the link

At capture time, save the checkpoint in a private store and keep its payload digest from `save-run` separately. Generate a fresh ID for this recording.

~~~js
import { randomBytes } from 'node:crypto';
import { captureLocalException, linkCheckpoint, readEventRef, resolveCheckpoint } from './index.mjs';

const runId = randomBytes(16).toString('hex');
const event = await captureLocalException(error, runId);
const { eventId } = readEventRef(event);
~~~

The helper validates the error and captures a generic `ShrapnelRunError` through a private `NodeClient` and `Scope`. It keeps the original exception, host metadata, user, requests, stack and breadcrumbs out of the envelope. It never calls `Sentry.init`, installs a global client or sends an event over the network. The optional third argument `{onEnvelope(text)}` lets tests inspect the serialized envelope. Only `event_id`, `level` and `tags['shrapnel.run']` reach the caller.

A host that already runs Sentry can use `linkCheckpoint(scope, runId)` inside its own `Sentry.withScope` callback before capturing an exception. It adds one tag and refuses a global or differently linked scope. **Your own SDK configuration then governs scrubbing and delivery.** Store the resulting event ID and the run ID with the authenticated tenant, authorized audience, checkpoint reference, digest and expiry.

## Resolve on every use

`readEventRef(event)` reads `event_id` or `eventID` plus exactly one `shrapnel.run` tag. It accepts a tag object, key/value objects or pairs. Both IDs must be 32 lowercase hex digits. They identify the assignment to look up. Only the host can authorize it.

~~~js
const saved = await resolveCheckpoint(event, async ({ eventId, runId }) => {
  const row = await assignments.get(tenant, eventId);
  if (!row || row.revoked || row.runId !== runId || row.expiresAt <= Date.now()) return null;
  if (!(await canRead(principal, row))) return null;
  return { eventId, runId, checkpoint: row.key, digest: row.payloadDigest };
});
~~~

The host supplies `tenant` and `principal` from the authenticated request. Bound the callback with the host's timeout. Revocation takes effect on the next call. Denials and exceptions produce fixed errors such as `SHRAPNEL_SENTRY_DENIED`. The adapter drops unrelated event and assignment fields.

- **Storage key**. A string checkpoint is a host-selected handle. The adapter passes it through unopened. Resolve it inside your own authorized store.
- **File bytes**. For a `Uint8Array`, supply a separate `fileDigest`, the SHA-256 of the exact serialized file. The adapter checks this hash and the declared payload digest, then returns a copy of at most 4 MiB. A byte change fails this stricter transport check, even if parity could repair it.
- **Both forms**. Pass the trusted `digest` from `save-run` to the Shrapnel runtime. Only the runtime can reconstruct and verify the original payload and replay its requests. Never trust a digest supplied by the event or file.

[Junior's comparison tool](../junior/incident.md) consumes the verified assignment. The [integration tests](../../tests/incident.mjs) cover the byte handoff and revocation.
