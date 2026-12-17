// Compare a saved checkout review with one host-supplied candidate program.
// The tool has no arguments. The installation's authorize callback selects the
// tenant, principal, Sentry event, run, checkpoint and both programs on every
// call. Nothing here approves, saves, sends or charges.
import { createHash } from 'node:crypto';
import { isDeepStrictEqual } from 'node:util';
import {
  defineJuniorPlugin,
  pluginToolOutputSchema,
  PluginToolInputError,
  zodTool,
} from '@sentry/junior-plugin-api';
import { z } from 'zod';
import { shrapnelHost } from './host.mjs';

const statuses = ['Captured', 'Unpaid', 'Unknown'];
const decisions = ['Charge', 'Reconcile', 'Hold'];
const LOOKUP = {
  effect: 'Ledger.lookup',
  provider: 'read',
  binding: 'ledger.lookup/v1',
  step: 1,
};
const REVIEW = { effect: 'Review.retry', provider: 'approval', step: 2 };
const MAX_CHECKPOINT = 4 * 1024 * 1024;
const MAX_SOURCE = 1024 * 1024;

const side = z.strictObject({
  id: z.int(),
  cents: z.int(),
  status: z.enum(statuses),
  decision: z.enum(decisions),
  chargeCents: z.int(),
});
export const incidentOutput = z.strictObject({
  eventId: z.string(),
  runId: z.string(),
  digest: z.string(),
  candidateDigest: z.string(),
  reused: z.int(),
  committed: z.literal(false),
  original: side,
  candidate: side,
});

const hex = (n) => new RegExp(`^[0-9a-f]{${n}}$`);
const ID = hex(32);
const DIGEST = hex(64);
const sha256 = (text) => createHash('sha256').update(text, 'utf8').digest('hex');
const present = (value) => typeof value === 'string' && value.trim().length > 0;
const record = (value) => value !== null && typeof value === 'object' && !Array.isArray(value);
const keys = (value, expected) =>
  record(value) && isDeepStrictEqual(Object.keys(value).sort(), [...expected].sort());
const money = (value) => Number.isSafeInteger(value) && value > 0;

/** A fixed, non-sensitive reason. Never carries host, event or model text. */
export class IncidentUnavailable extends Error {
  constructor(message, reason = 'incident_unavailable') {
    super(message);
    this.reason = reason;
  }
}
const deny = (message, reason) => {
  throw new IncidentUnavailable(message, reason);
};

function readCheckpoint(value) {
  if (typeof value === 'string' || value instanceof Uint8Array) {
    const size = typeof value === 'string' ? Buffer.byteLength(value) : value.byteLength;
    if (size > MAX_CHECKPOINT) deny('The assigned checkpoint is too large.', 'invalid_assignment');
    try {
      const text =
        typeof value === 'string' ? value : new TextDecoder('utf-8', { fatal: true }).decode(value);
      value = JSON.parse(text);
    } catch {
      deny('The assigned checkpoint is not valid.', 'invalid_assignment');
    }
  }
  if (!record(value)) deny('The assigned checkpoint is not valid.', 'invalid_assignment');
  return value;
}

// Every field comes from the trusted callback, never from tool input or the
// Sentry event. The digests are pinned independently of the bytes they name.
function readAssignment(grant) {
  if (!record(grant)) deny('This thread has no authorized incident.', 'not_authorized');
  const { tenant, principal, eventId, runId, digest, sourceDigest, candidate, candidateDigest } =
    grant;
  if (!present(tenant) || !present(principal)) {
    deny('This thread has no authorized incident.', 'not_authorized');
  }
  if (typeof eventId !== 'string' || !ID.test(eventId) || typeof runId !== 'string' || !ID.test(runId)) {
    deny('The assigned incident reference is not valid.', 'invalid_assignment');
  }
  for (const value of [digest, sourceDigest, candidateDigest]) {
    if (typeof value !== 'string' || !DIGEST.test(value)) {
      deny('The assignment is missing a pinned digest.', 'invalid_assignment');
    }
  }
  if (!present(candidate) || Buffer.byteLength(candidate) > MAX_SOURCE) {
    deny('The assignment has no candidate program.', 'invalid_assignment');
  }
  if (sha256(candidate) !== candidateDigest) {
    deny('The candidate does not match its pinned digest.', 'stale_candidate');
  }
  if (candidateDigest === sourceDigest) {
    deny('The candidate is the original program.', 'stale_candidate');
  }
  return {
    tenant,
    principal,
    eventId,
    runId,
    digest,
    sourceDigest,
    candidate,
    candidateDigest,
    checkpoint: readCheckpoint(grant.checkpoint),
  };
}

function sameRequest(wait, expected) {
  return (
    record(wait) &&
    Object.entries(expected).every(([key, value]) => wait[key] === value) &&
    (expected.binding !== undefined || wait.binding === undefined) &&
    wait.instruction === undefined
  );
}

// The saved run must be the trusted original program, stopped at the review
// right after its single ledger read, for one order and one amount.
function readOriginal(frame, assignment) {
  if (!record(frame)) deny('The saved checkout is missing.', 'mismatch');
  const { call, answers, wait } = frame;
  const id = call?.args?.id;
  const observed = answers?.[0]?.value;
  const row = frame.state?.orders?.[id];
  if (
    frame.verified !== true ||
    frame.committed !== false ||
    frame.digest !== assignment.digest ||
    frame.source_digest !== assignment.sourceDigest ||
    frame.workspace !== 'Checkout' ||
    frame.action !== 'retry' ||
    call?.channel !== 'cli' ||
    call?.action !== 'retry' ||
    !keys(call.args, ['id']) ||
    !Number.isSafeInteger(id) || id <= 0 ||
    frame.reused !== 1 ||
    frame.available !== 1 ||
    !Array.isArray(answers) ||
    answers.length !== 1 ||
    !sameRequest(answers[0]?.request, LOOKUP) ||
    !isDeepStrictEqual(answers[0].request.args, { id, cents: observed?.cents }) ||
    !keys(observed, ['id', 'cents', 'status']) ||
    observed.id !== id ||
    !money(observed.cents) ||
    !statuses.includes(observed.status) ||
    !keys(frame.state, ['orders']) || !keys(frame.state.orders, [String(id)]) ||
    !Number.isSafeInteger(row?.version) || row.version < 1 ||
    !keys(row.fields, ['id', 'cents', 'attempts', 'state']) ||
    row.fields.id !== id || row.fields.cents !== observed.cents ||
    row.fields.state !== 'Timed out' || !Number.isSafeInteger(row.fields.attempts) ||
    row.fields.attempts < 1 || frame.preview?.wait !== null
  ) {
    deny('The saved run does not match this assignment or checkout program.', 'mismatch');
  }
  readReview(wait, observed);
  return observed;
}

function readReview(wait, observed) {
  const args = wait?.args;
  if (
    !sameRequest(wait, REVIEW) ||
    !isDeepStrictEqual(wait.schema, { type: 'boolean' }) ||
    !keys(args, ['id', 'cents', 'status', 'decision']) ||
    args.id !== observed.id ||
    args.cents !== observed.cents ||
    args.status !== observed.status ||
    !decisions.includes(args.decision)
  ) {
    deny('The projected review does not match the recorded order.', 'mismatch');
  }
  return args;
}

// The tool only reports payment decisions. Refuse to hide any other row
// change behind one of those decisions, even if the source hash is valid.
function checkRecords(records, row, decision) {
  const before = row.fields;
  const state = { Charge: 'Payment requested', Reconcile: 'Paid', Hold: 'Check with processor' };
  const after = { ...before, state: state[decision], attempts: before.attempts + (decision === 'Charge' ? 1 : 0) };
  const expected = [{ table: 'orders', id: before.id, version: row.version, before, after }];
  if (!isDeepStrictEqual(records, expected)) {
    deny('The comparison reported an unexpected order change.', 'mismatch');
  }
}

// Only a previewed charge for the reviewed order and amount may appear.
function readSide(result, digest, observed, row) {
  if (!record(result) || result.source_digest !== digest) {
    deny('The comparison used a different program.', 'mismatch');
  }
  const { decision } = readReview(result.wait, observed);
  const { id, cents } = observed;
  const charge = { effect: 'Payments.charge', args: { id, cents }, preview: true };
  if (!isDeepStrictEqual(result.effects, decision === 'Charge' ? [charge] : [])) {
    deny('The comparison proposed an action outside the checkout protocol.', 'mismatch');
  }
  if (!isDeepStrictEqual(result.pending_records, [])) {
    deny('Checkout must not prepare an order change before review.', 'mismatch');
  }
  checkRecords(result.records, row, decision);
  return { ...observed, decision, chargeCents: decision === 'Charge' ? cents : 0 };
}

function readComparison(result, assignment, observed, inspected) {
  if (
    !record(result) ||
    result.verified !== true ||
    result.committed !== false ||
    result.digest !== assignment.digest ||
    result.reused !== 1 ||
    typeof result.matches !== 'boolean'
  ) {
    deny('The comparison could not be verified.', 'mismatch');
  }
  const row = inspected.state.orders[observed.id];
  const original = readSide(result.original, assignment.sourceDigest, observed, row);
  // The comparison's original must be exactly the saved review and projection.
  if (
    !isDeepStrictEqual(result.original.wait, inspected.wait) ||
    !isDeepStrictEqual(result.original.effects, inspected.preview.effects) ||
    !isDeepStrictEqual(result.original.records[0].after, inspected.preview.state?.orders?.[observed.id]?.fields)
  ) {
    deny('The comparison changed the saved review.', 'mismatch');
  }
  const candidate = readSide(result.candidate, assignment.candidateDigest, observed, row);
  if (result.matches !== isDeepStrictEqual(original, candidate)) {
    deny('The reported difference does not match the comparison.', 'mismatch');
  }
  return { original, candidate, reused: result.reused };
}

// Internal host helper. Apply the very same checkout checks to a local
// control run and to an authorized incident. Only the projection may
// reach Junior. The full comparison is used for native/Wasm parity.
export function compareCheckout(host, assignment, signal) {
  const saved = { checkpoint: assignment.checkpoint, digest: assignment.digest };
  let inspected, result;
  try {
    inspected = host.inspect(saved);
  } catch {
    deny('The saved run failed verification.', 'mismatch');
  }
  const observed = readOriginal(inspected, assignment);
  signal?.throwIfAborted();
  try {
    result = host.compare(saved, assignment.candidate);
  } catch {
    deny('The candidate could not be compared with the saved run.', 'mismatch');
  }
  return { result, projection: readComparison(result, assignment, observed, inspected) };
}

/**
 * Service used by the plugin. `host` must provide inspect and compare with the
 * shrapnelHost semantics. Tests may supply an equivalent host.
 */
export function incidentService({ host, authorize }) {
  if (typeof authorize !== 'function' || typeof host?.compare !== 'function' || typeof host.inspect !== 'function') {
    throw new Error('Supply a Shrapnel host and an authorization callback.');
  }
  async function compare(_input, { signal } = {}, ctx) {
    signal?.throwIfAborted();
    if (!present(ctx?.threadId)) deny('This tool requires a thread.', 'not_authorized');
    let grant;
    try {
      grant = await authorize(ctx, signal);
    } catch {
      signal?.throwIfAborted();
      deny('This thread has no authorized incident.', 'not_authorized');
    }
    signal?.throwIfAborted();
    const assignment = readAssignment(grant);
    const { projection } = compareCheckout(host, assignment, signal);
    return incidentOutput.parse({
      eventId: assignment.eventId,
      runId: assignment.runId,
      digest: assignment.digest,
      candidateDigest: assignment.candidateDigest,
      ...projection,
      committed: false,
    });
  }
  return { compare };
}

export function shrapnelIncidentPlugin({ wasm, authorize }) {
  const service = incidentService({ host: shrapnelHost(wasm), authorize });
  const compare = zodTool({
    description:
      'Compare the checkout review saved for this thread with the assigned candidate program, using the same recorded ledger read. Returns the order, both decisions and the previewed charge totals. Offline and read-only: no approvals, charges, edits or saved changes.',
    inputSchema: z.strictObject({}),
    outputSchema: pluginToolOutputSchema.extend(incidentOutput.shape),
    annotations: { readOnlyHint: true, openWorldHint: false, idempotentHint: true },
    privateTraceResult: ({ reused, original, candidate }) => ({
      reused,
      changed: original.decision !== candidate.decision || original.chargeCents !== candidate.chargeCents,
    }),
    async execute(input, options, ctx) {
      try {
        return await service.compare(input, options, ctx);
      } catch (error) {
        options?.signal?.throwIfAborted();
        // Host or callback errors may carry source, event or customer text.
        if (error instanceof IncidentUnavailable) {
          throw new PluginToolInputError(error.message, { reason: error.reason });
        }
        throw new PluginToolInputError('Could not compare the assigned incident. Nothing was changed.', {
          reason: 'incident_unavailable',
        });
      }
    },
  });
  return defineJuniorPlugin({
    manifest: {
      name: 'shrapnel-incident',
      displayName: 'Shrapnel incident',
      description: 'Compare one saved checkout review with a proposed program. Never approves or pays.',
    },
    hooks: { tools: () => ({ compare }) },
  });
}
