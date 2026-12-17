// Shrapnel ↔ Sentry Node adapter.
//
// The Sentry event carries one opaque, random run ID in the `shrapnel.run`
// tag. Nothing else about the run travels with the event. Turning an event
// back into a checkpoint always goes through a host `authorize` callback that
// supplies the checkpoint and its trusted digest. Event fields are never used
// as paths, URLs, commands or lookup keys beyond the two validated IDs.

import { createHash } from 'node:crypto';
import { types } from 'node:util';
import { NodeClient, Scope, createTransport, defaultStackParser, getGlobalScope } from '@sentry/node';

const RUN_TAG = 'shrapnel.run';

const HEX32 = /^[0-9a-f]{32}$/;
const HEX64 = /^[0-9a-f]{64}$/;
const MAX_TAGS = 256;
const MAX_CHECKPOINT_NAME = 4096;
const MAX_CHECKPOINT_BYTES = 4 * 1024 * 1024;
const FLUSH_TIMEOUT_MS = 5000;
// Never contacted: the memory transport below ignores the URL. `.invalid` is
// reserved (RFC 6761) and cannot resolve, as a second line of defense.
const LOCAL_DSN = 'https://shrapnel@local.invalid/0';
const ERROR_TYPE = 'ShrapnelRunError';
const ERROR_TEXT = 'Shrapnel run failed';

function fail(code, message, Kind = Error) {
  const error = new Kind(message);
  error.code = code;
  return error;
}

function isHex32(value) {
  return typeof value === 'string' && HEX32.test(value);
}

function requireRunId(runId) {
  if (!isHex32(runId)) throw fail('SHRAPNEL_SENTRY_RUN_ID', 'runId must be 32 lowercase hex digits', TypeError);
  return runId;
}

// Reads an own data property. Getters, inherited values and proxies are
// refused so a value cannot change between the check and its use.
function own(object, key) {
  const descriptor = Object.getOwnPropertyDescriptor(object, key);
  if (descriptor === undefined) return undefined;
  if (!('value' in descriptor)) throw fail('SHRAPNEL_SENTRY_MALFORMED', `${key} must be a plain data property`, TypeError);
  return descriptor.value;
}

function isRecord(value) {
  if (value === null || typeof value !== 'object' || Array.isArray(value) || types.isProxy(value)) return false;
  const proto = Object.getPrototypeOf(value);
  return proto === Object.prototype || proto === null;
}

/**
 * Tags `scope` with the run's opaque ID. Refuses the global scope and a
 * scope that already names a different run. Returns the scope.
 */
export function linkCheckpoint(scope, runId) {
  requireRunId(runId);
  if (
    scope === null ||
    typeof scope !== 'object' ||
    types.isProxy(scope) ||
    typeof scope.setTag !== 'function' ||
    typeof scope.getScopeData !== 'function'
  ) {
    throw fail('SHRAPNEL_SENTRY_SCOPE', 'scope must be a Sentry Scope', TypeError);
  }
  if (scope === getGlobalScope()) {
    throw fail('SHRAPNEL_SENTRY_SCOPE', 'refusing to tag the global scope');
  }
  const current = scope.getScopeData()?.tags?.[RUN_TAG];
  if (current !== undefined && current !== runId) {
    throw fail('SHRAPNEL_SENTRY_AMBIGUOUS', 'scope is already linked to another run');
  }
  scope.setTag(RUN_TAG, runId);
  return scope;
}

function readTag(tags) {
  const found = [];
  if (Array.isArray(tags)) {
    if (types.isProxy(tags) || tags.length > MAX_TAGS) throw fail('SHRAPNEL_SENTRY_MALFORMED', 'tags are malformed', TypeError);
    for (let index = 0; index < tags.length; index += 1) {
      const entry = own(tags, String(index));
      let key;
      let value;
      if (Array.isArray(entry) && !types.isProxy(entry) && entry.length === 2) {
        key = own(entry, '0');
        value = own(entry, '1');
      } else if (isRecord(entry)) {
        key = own(entry, 'key');
        value = own(entry, 'value');
      } else {
        throw fail('SHRAPNEL_SENTRY_MALFORMED', 'tags are malformed', TypeError);
      }
      if (typeof key !== 'string') throw fail('SHRAPNEL_SENTRY_MALFORMED', 'tags are malformed', TypeError);
      if (key === RUN_TAG) found.push(value);
    }
  } else if (isRecord(tags)) {
    const keys = Object.keys(tags);
    if (keys.length > MAX_TAGS) throw fail('SHRAPNEL_SENTRY_MALFORMED', 'tags are malformed', TypeError);
    if (Object.hasOwn(tags, RUN_TAG)) found.push(own(tags, RUN_TAG));
  } else if (tags !== undefined) {
    throw fail('SHRAPNEL_SENTRY_MALFORMED', 'tags are malformed', TypeError);
  }
  if (found.length !== 1) {
    throw fail(found.length === 0 ? 'SHRAPNEL_SENTRY_UNLINKED' : 'SHRAPNEL_SENTRY_AMBIGUOUS', `event needs exactly one ${RUN_TAG} tag`);
  }
  if (!isHex32(found[0])) throw fail('SHRAPNEL_SENTRY_RUN_ID', `${RUN_TAG} must be 32 lowercase hex digits`, TypeError);
  return found[0];
}

/**
 * Extracts `{eventId, runId}` from a Sentry event (SDK shape with `event_id`
 * and a tag object, or API shape with `eventID` and tag pairs). Only these two
 * validated identifiers leave this function.
 */
export function readEventRef(event) {
  if (!isRecord(event)) throw fail('SHRAPNEL_SENTRY_MALFORMED', 'event must be a plain object', TypeError);
  const snake = own(event, 'event_id');
  const camel = own(event, 'eventID');
  if (snake !== undefined && camel !== undefined && snake !== camel) {
    throw fail('SHRAPNEL_SENTRY_AMBIGUOUS', 'event has conflicting event IDs');
  }
  const eventId = snake ?? camel;
  if (!isHex32(eventId)) throw fail('SHRAPNEL_SENTRY_EVENT_ID', 'event ID must be 32 lowercase hex digits', TypeError);
  const runId = readTag(own(event, 'tags'));
  return Object.freeze({ eventId, runId });
}

function checkpointValue(value, digest, fileDigest) {
  if (typeof value === 'string') {
    // An opaque handle the host chose (a path or key in its own store). It is
    // returned as-is for the host's runtime to open and verify.
    if (!value.trim() || value.length > MAX_CHECKPOINT_NAME || /[\u0000-\u001f\u007f]/.test(value)) {
      throw fail('SHRAPNEL_SENTRY_MALFORMED', 'checkpoint name is malformed', TypeError);
    }
    return value;
  }
  if (types.isUint8Array(value) && value.byteLength > 0 && value.byteLength <= MAX_CHECKPOINT_BYTES) {
    // A .shrun wraps its payload in blocks and parity. The digest returned by
    // save-run covers the reconstructed payload, never the serialized file.
    const bytes = new Uint8Array(value);
    const actual = createHash('sha256').update(bytes).digest('hex');
    if (actual !== fileDigest) throw fail('SHRAPNEL_SENTRY_DIGEST', 'checkpoint bytes do not match the trusted file digest');
    let header;
    try {
      header = JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(bytes));
    } catch {
      throw fail('SHRAPNEL_SENTRY_MALFORMED', 'invalid checkpoint file');
    }
    if (!isRecord(header) || own(header, 'digest') !== digest) {
      throw fail('SHRAPNEL_SENTRY_DIGEST', 'unexpected checkpoint payload digest');
    }
    // Only the Shrapnel runtime can verify the reconstructed payload.
    return bytes;
  }
  throw fail('SHRAPNEL_SENTRY_MALFORMED', 'checkpoint must be a name or non-empty bytes', TypeError);
}

/**
 * Resolves an event to the host's trusted checkpoint assignment. Calls
 * `authorize({eventId, runId})` on every use; nothing is cached. The
 * assignment must repeat both IDs exactly and carry a 64-hex SHA-256 digest.
 */
export async function resolveCheckpoint(event, authorize) {
  if (typeof authorize !== 'function') {
    throw fail('SHRAPNEL_SENTRY_UNAUTHORIZED', 'authorize callback is required', TypeError);
  }
  const ref = readEventRef(event);
  let assignment;
  try {
    assignment = await authorize(Object.freeze({ eventId: ref.eventId, runId: ref.runId }));
  } catch {
    throw fail('SHRAPNEL_SENTRY_DENIED', 'checkpoint access denied');
  }
  if (assignment === undefined || assignment === null || assignment === false) {
    throw fail('SHRAPNEL_SENTRY_DENIED', 'checkpoint access denied');
  }
  if (!isRecord(assignment)) throw fail('SHRAPNEL_SENTRY_MALFORMED', 'assignment must be a plain object', TypeError);
  const eventId = own(assignment, 'eventId');
  const runId = own(assignment, 'runId');
  const digest = own(assignment, 'digest');
  const checkpoint = own(assignment, 'checkpoint');
  if (eventId !== ref.eventId || runId !== ref.runId) {
    throw fail('SHRAPNEL_SENTRY_MISMATCH', 'assignment does not match the event');
  }
  if (typeof digest !== 'string' || !HEX64.test(digest)) {
    throw fail('SHRAPNEL_SENTRY_DIGEST', 'assignment digest must be 64 lowercase hex digits', TypeError);
  }
  const value = checkpointValue(checkpoint, digest, own(assignment, 'fileDigest'));
  return Object.freeze({ eventId, runId, checkpoint: value, digest });
}

function decodeEnvelope(body) {
  const text = typeof body === 'string' ? body : new TextDecoder().decode(body);
  const lines = text.split('\n').filter((line) => line.length > 0);
  const header = JSON.parse(lines[0]);
  const items = [];
  for (let index = 1; index + 1 < lines.length; index += 2) {
    items.push({ header: JSON.parse(lines[index]), payload: JSON.parse(lines[index + 1]) });
  }
  return { text, header, items };
}

// Replaces the SDK event with a minimal one: no message text, stack frames,
// host name, user, request, breadcrumbs, contexts or extra data. Anything the
// host put on global or isolation scopes is dropped here too.
function minimalEvent(event, runId) {
  const values = event?.exception?.values;
  if (!Array.isArray(values) || values.length === 0 || event.tags?.[RUN_TAG] !== runId) return null;
  return {
    event_id: event.event_id,
    timestamp: event.timestamp,
    platform: event.platform,
    level: 'error',
    exception: { values: [{ type: ERROR_TYPE, value: ERROR_TEXT, mechanism: { type: 'shrapnel', handled: true } }] },
    tags: { [RUN_TAG]: runId },
    sdk: event.sdk ? { name: event.sdk.name, version: event.sdk.version } : undefined,
  };
}

/**
 * Captures a local exception event linked to `runId` through a private client,
 * scope and in-memory transport. Nothing is sent over the network and no
 * global client or scope is installed. Resolves to `{event_id, level, tags}`.
 *
 * `error` must be an Error. Its message, stack and properties are not
 * recorded; a fixed `ShrapnelRunError` stands in for it, and the caller's
 * object is left untouched.
 *
 * `options.onEnvelope(text)` receives the serialized envelope that a real
 * transport would have sent, for inspection in tests.
 */
export async function captureLocalException(error, runId, options = {}) {
  requireRunId(runId);
  if (!types.isNativeError(error) && !(error instanceof Error)) {
    throw fail('SHRAPNEL_SENTRY_ERROR', 'error must be an Error', TypeError);
  }
  const onEnvelope = options?.onEnvelope;
  if (onEnvelope !== undefined && typeof onEnvelope !== 'function') {
    throw fail('SHRAPNEL_SENTRY_OPTIONS', 'onEnvelope must be a function', TypeError);
  }

  const envelopes = [];
  const transport = (transportOptions) =>
    createTransport(transportOptions, async (request) => {
      envelopes.push(decodeEnvelope(request.body));
      return { statusCode: 200, headers: {} };
    });

  const client = new NodeClient({
    dsn: LOCAL_DSN,
    transport,
    stackParser: defaultStackParser,
    integrations: [],
    defaultIntegrations: false,
    includeServerName: false,
    sendDefaultPii: false,
    sendClientReports: false,
    enableRuntimeChannelInjection: false,
    maxBreadcrumbs: 0,
    sampleRate: 1,
    beforeSend: (event) => minimalEvent(event, runId),
  });
  // client.init() is deliberately not called: it installs process-wide async
  // context strategies and integrations.

  let eventId;
  let flushed;
  try {
    const scope = new Scope();
    scope.setClient(client);
    linkCheckpoint(scope, runId);
    const stand = new Error(ERROR_TEXT);
    stand.name = ERROR_TYPE;
    eventId = scope.captureException(stand, { mechanism: { type: 'shrapnel', handled: true } });
  } finally {
    // NodeClient.close starts by detaching its exit listener and then flushes
    // the event. A separate await client.flush() would stack one process
    // listener per concurrent capture until the entire batch had drained.
    flushed = await client.close(FLUSH_TIMEOUT_MS);
  }
  if (!flushed) throw fail('SHRAPNEL_SENTRY_CAPTURE', 'local capture timed out');

  const events = envelopes.flatMap((envelope) =>
    envelope.items.filter((item) => item.header.type === 'event').map((item) => ({ envelope, event: item.payload })),
  );
  if (events.length !== 1) throw fail('SHRAPNEL_SENTRY_CAPTURE', 'local capture produced no single event');
  const { envelope, event } = events[0];
  if (
    event.event_id !== eventId ||
    envelope.header.event_id !== eventId ||
    !isHex32(eventId) ||
    event.level !== 'error' ||
    event.exception?.values?.[0]?.type !== ERROR_TYPE ||
    event.tags?.[RUN_TAG] !== runId ||
    Object.keys(event.tags).length !== 1
  ) {
    throw fail('SHRAPNEL_SENTRY_CAPTURE', 'local capture produced an unexpected event');
  }
  if (onEnvelope) onEnvelope(envelope.text);
  return Object.freeze({ event_id: eventId, level: 'error', tags: Object.freeze({ [RUN_TAG]: runId }) });
}
