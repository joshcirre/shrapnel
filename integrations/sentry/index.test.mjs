import assert from 'node:assert/strict';
import { createHash, randomBytes } from 'node:crypto';
import dns from 'node:dns';
import http from 'node:http';
import https from 'node:https';
import net from 'node:net';
import os from 'node:os';
import { after, before, describe, test } from 'node:test';
import * as Sentry from '@sentry/node';
import { captureLocalException, linkCheckpoint, readEventRef, resolveCheckpoint } from './index.mjs';

const id = () => randomBytes(16).toString('hex');
const sha = (bytes) => createHash('sha256').update(bytes).digest('hex');
const SECRET = 'card 4242424242424242 for alice@example.com token=sk_live_fictional';

// Any outgoing connection attempt fails the suite.
const attempts = [];
const saved = {};
before(() => {
  saved.connect = net.Socket.prototype.connect;
  saved.fetch = globalThis.fetch;
  saved.lookup = dns.lookup;
  saved.httpRequest = http.request;
  saved.httpsRequest = https.request;
  const deny = (kind) =>
    function () {
      attempts.push(kind);
      throw new Error(`network disabled in tests: ${kind}`);
    };
  net.Socket.prototype.connect = deny('net');
  globalThis.fetch = deny('fetch');
  dns.lookup = deny('dns');
  http.request = deny('http');
  https.request = deny('https');
  // A user's Sentry configuration must be ignored.
  process.env.SENTRY_DSN = 'https://user@o0.ingest.sentry.io/1';
  process.env.SENTRY_RELEASE = 'user-release';
  process.env.SENTRY_ENVIRONMENT = 'user-env';
});
after(() => {
  net.Socket.prototype.connect = saved.connect;
  globalThis.fetch = saved.fetch;
  dns.lookup = saved.lookup;
  http.request = saved.httpRequest;
  https.request = saved.httpsRequest;
  delete process.env.SENTRY_DSN;
  delete process.env.SENTRY_RELEASE;
  delete process.env.SENTRY_ENVIRONMENT;
  assert.deepEqual(attempts, []);
});

async function capture(runId, error = new Error(SECRET)) {
  let envelope;
  const projection = await captureLocalException(error, runId, { onEnvelope: (text) => (envelope = text) });
  return { projection, envelope };
}

describe('captureLocalException', () => {
  test('materializes a real SDK exception event tagged with the run ID', async () => {
    const runId = id();
    const { projection, envelope } = await capture(runId);

    assert.ok(Object.isFrozen(projection) && Object.isFrozen(projection.tags));
    assert.deepEqual(Object.keys(projection).sort(), ['event_id', 'level', 'tags']);
    assert.match(projection.event_id, /^[0-9a-f]{32}$/);
    assert.deepEqual({ ...projection.tags }, { 'shrapnel.run': runId });
    assert.equal(projection.level, 'error');

    const [header, itemHeader, payload, ...rest] = envelope.split('\n').filter(Boolean).map((line) => JSON.parse(line));
    assert.equal(rest.length, 0);
    assert.equal(header.event_id, projection.event_id);
    assert.equal(header.sdk.name, 'sentry.javascript.node');
    assert.equal(itemHeader.type, 'event');
    assert.equal(payload.event_id, projection.event_id);
    assert.equal(payload.exception.values.length, 1);
    assert.equal(payload.exception.values[0].type, 'ShrapnelRunError');
    assert.deepEqual(payload.tags, { 'shrapnel.run': runId });
    assert.deepEqual(readEventRef(projection), { eventId: projection.event_id, runId });
  });

  test('keeps error details, host data and user configuration out of the envelope and projection', async () => {
    const error = new Error(SECRET);
    error.customer = { email: 'alice@example.com' };
    error.cause = new Error('nested ' + SECRET);
    const { projection, envelope } = await capture(id(), error);
    const both = envelope + JSON.stringify(projection);
    for (const needle of ['4242', 'alice', 'sk_live', 'token', os.hostname(), 'user-release', 'user-env', 'ingest.sentry.io', 'index.test.mjs', process.cwd()]) {
      assert.ok(!both.includes(needle), `leaked ${needle}`);
    }
    assert.ok(!/"(user|request|breadcrumbs|contexts|extra|server_name|release|environment|stacktrace)"/.test(envelope));
  });

  test('ignores tags and users the host set on global, isolation and current scopes', async () => {
    Sentry.getGlobalScope().setTag('customer', 'alice@example.com');
    Sentry.getIsolationScope().setUser({ email: 'alice@example.com' });
    try {
      const { envelope } = await capture(id());
      assert.ok(!envelope.includes('alice'));
    } finally {
      Sentry.getGlobalScope().setTag('customer', undefined);
      Sentry.getIsolationScope().setUser(null);
    }
  });

  test('leaves the caller error and global SDK state alone', async () => {
    const error = new Error(SECRET);
    const keys = Reflect.ownKeys(error);
    const listeners = process.listenerCount('beforeExit');
    const globalTags = { ...Sentry.getGlobalScope().getScopeData().tags };
    const currentTags = { ...Sentry.getCurrentScope().getScopeData().tags };

    await capture(id(), error);
    await capture(id(), error); // same object twice still yields a second event

    assert.deepEqual(Reflect.ownKeys(error), keys);
    assert.equal(Sentry.getClient(), undefined);
    assert.equal(Sentry.isInitialized(), false);
    assert.equal(Sentry.getCurrentScope().getClient(), undefined);
    assert.equal(process.listenerCount('beforeExit'), listeners);
    assert.deepEqual(Sentry.getGlobalScope().getScopeData().tags, globalTags);
    assert.deepEqual(Sentry.getCurrentScope().getScopeData().tags, currentTags);
  });

  test('isolates concurrent captures', async () => {
    const runs = Array.from({ length: 24 }, id);
    const before = process.listenerCount('beforeExit');
    const pending = runs.map((runId) => capture(runId));
    assert.equal(process.listenerCount('beforeExit'), before, 'no outstanding process listeners during the burst');
    const results = await Promise.all(pending);
    assert.equal(process.listenerCount('beforeExit'), before);
    const eventIds = new Set();
    results.forEach(({ projection, envelope }, index) => {
      assert.equal(projection.tags['shrapnel.run'], runs[index]);
      assert.ok(envelope.includes(runs[index]));
      for (const other of runs) if (other !== runs[index]) assert.ok(!envelope.includes(other));
      eventIds.add(projection.event_id);
    });
    assert.equal(eventIds.size, runs.length);
  });

  test('rejects malformed run IDs and non-errors', async () => {
    const good = id();
    for (const runId of [undefined, '', good.toUpperCase(), good.slice(1), `${good}0`, '01234567-89ab-cdef-0123-456789abcdef', new String(good), 7]) {
      await assert.rejects(captureLocalException(new Error('x'), runId), { code: 'SHRAPNEL_SENTRY_RUN_ID' });
    }
    for (const error of [undefined, 'boom', { message: 'boom', stack: '' }]) {
      await assert.rejects(captureLocalException(error, good), { code: 'SHRAPNEL_SENTRY_ERROR' });
    }
    await assert.rejects(captureLocalException(new Error('x'), good, { onEnvelope: 'no' }), { code: 'SHRAPNEL_SENTRY_OPTIONS' });
  });
});

describe('linkCheckpoint', () => {
  test('tags a host scope so a host client emits the run ID', async () => {
    const runId = id();
    const sent = [];
    const client = new Sentry.NodeClient({
      dsn: 'https://host@local.invalid/0',
      transport: (options) =>
        Sentry.createTransport(options, async (request) => {
          sent.push(String(request.body));
          return { statusCode: 200 };
        }),
      stackParser: Sentry.defaultStackParser,
      integrations: [],
      includeServerName: false,
      enableRuntimeChannelInjection: false,
    });
    const scope = new Sentry.Scope();
    scope.setClient(client);
    assert.equal(linkCheckpoint(scope, runId), scope);
    linkCheckpoint(scope, runId); // idempotent
    const eventId = scope.captureException(new Error('host failure'));
    await client.flush(2000);
    await client.close(0);
    const payload = JSON.parse(sent[0].split('\n')[2]);
    assert.deepEqual(readEventRef(payload), { eventId, runId });
  });

  test('refuses a conflicting link, the global scope and non-scopes', () => {
    const scope = new Sentry.Scope();
    linkCheckpoint(scope, id());
    assert.throws(() => linkCheckpoint(scope, id()), { code: 'SHRAPNEL_SENTRY_AMBIGUOUS' });
    assert.throws(() => linkCheckpoint(Sentry.getGlobalScope(), id()), { code: 'SHRAPNEL_SENTRY_SCOPE' });
    assert.throws(() => linkCheckpoint({}, id()), { code: 'SHRAPNEL_SENTRY_SCOPE' });
    assert.throws(() => linkCheckpoint(null, id()), { code: 'SHRAPNEL_SENTRY_SCOPE' });
    assert.throws(() => linkCheckpoint(new Sentry.Scope(), 'ABC'), { code: 'SHRAPNEL_SENTRY_RUN_ID' });
    assert.equal(Sentry.getGlobalScope().getScopeData().tags['shrapnel.run'], undefined);
  });
});

describe('readEventRef', () => {
  const eventId = id();
  const runId = id();

  test('reads SDK and API event shapes', () => {
    const expected = { eventId, runId };
    assert.deepEqual(readEventRef({ event_id: eventId, tags: { 'shrapnel.run': runId, other: 'x' } }), expected);
    assert.deepEqual(readEventRef({ eventID: eventId, tags: [{ key: 'shrapnel.run', value: runId }, { key: 'level', value: 'error' }] }), expected);
    assert.deepEqual(readEventRef({ event_id: eventId, eventID: eventId, tags: [['shrapnel.run', runId]] }), expected);
    const ref = readEventRef({ event_id: eventId, tags: { 'shrapnel.run': runId }, message: SECRET, request: { url: 'http://x' } });
    assert.ok(Object.isFrozen(ref));
    assert.deepEqual(Object.keys(ref), ['eventId', 'runId']);
  });

  test('rejects missing, duplicate and malformed references', () => {
    const cases = [
      [undefined, 'SHRAPNEL_SENTRY_MALFORMED'],
      [[], 'SHRAPNEL_SENTRY_MALFORMED'],
      ['{"event_id":"x"}', 'SHRAPNEL_SENTRY_MALFORMED'],
      [new Map(), 'SHRAPNEL_SENTRY_MALFORMED'],
      [{ tags: { 'shrapnel.run': runId } }, 'SHRAPNEL_SENTRY_EVENT_ID'],
      [{ event_id: eventId.toUpperCase(), tags: { 'shrapnel.run': runId } }, 'SHRAPNEL_SENTRY_EVENT_ID'],
      [{ event_id: '01234567-89ab-cdef-0123-456789abcdef', tags: { 'shrapnel.run': runId } }, 'SHRAPNEL_SENTRY_EVENT_ID'],
      [{ event_id: eventId, eventID: id(), tags: { 'shrapnel.run': runId } }, 'SHRAPNEL_SENTRY_AMBIGUOUS'],
      [{ event_id: eventId }, 'SHRAPNEL_SENTRY_UNLINKED'],
      [{ event_id: eventId, tags: { other: runId } }, 'SHRAPNEL_SENTRY_UNLINKED'],
      [{ event_id: eventId, tags: [['shrapnel.run', runId], ['shrapnel.run', runId]] }, 'SHRAPNEL_SENTRY_AMBIGUOUS'],
      [{ event_id: eventId, tags: [['shrapnel.run', runId], { key: 'shrapnel.run', value: id() }] }, 'SHRAPNEL_SENTRY_AMBIGUOUS'],
      [{ event_id: eventId, tags: { 'shrapnel.run': `../${runId}` } }, 'SHRAPNEL_SENTRY_RUN_ID'],
      [{ event_id: eventId, tags: { 'shrapnel.run': [runId] } }, 'SHRAPNEL_SENTRY_RUN_ID'],
      [{ event_id: eventId, tags: 'shrapnel.run:' + runId }, 'SHRAPNEL_SENTRY_MALFORMED'],
      [{ event_id: eventId, tags: [['shrapnel.run']] }, 'SHRAPNEL_SENTRY_MALFORMED'],
      [{ event_id: eventId, tags: Array.from({ length: 300 }, (_, i) => [`k${i}`, 'v']) }, 'SHRAPNEL_SENTRY_MALFORMED'],
      [Object.create({ event_id: eventId, tags: { 'shrapnel.run': runId } }), 'SHRAPNEL_SENTRY_MALFORMED'],
      [new Proxy({ event_id: eventId, tags: { 'shrapnel.run': runId } }, {}), 'SHRAPNEL_SENTRY_MALFORMED'],
      [{ get event_id() { return eventId; }, tags: { 'shrapnel.run': runId } }, 'SHRAPNEL_SENTRY_MALFORMED'],
      [{ event_id: eventId, tags: { get 'shrapnel.run'() { return runId; } } }, 'SHRAPNEL_SENTRY_MALFORMED'],
    ];
    for (const [event, code] of cases) assert.throws(() => readEventRef(event), { code }, JSON.stringify(event) ?? String(event));
  });
});

describe('resolveCheckpoint', () => {
  // A fictional host store: event → assignment, independent of the event body.
  function host() {
    const assignments = new Map();
    const calls = [];
    const revoked = new Set();
    const authorize = async (ref) => {
      calls.push(ref);
      const assignment = assignments.get(ref.eventId);
      if (!assignment || revoked.has(ref.eventId) || assignment.runId !== ref.runId) return null;
      return { ...assignment, tenant: 'acme', note: SECRET };
    };
    const add = (payload = randomBytes(64)) => {
      const ref = { eventId: id(), runId: id() };
      const digest = sha(payload);
      const bytes = Buffer.from(JSON.stringify({ digest }));
      assignments.set(ref.eventId, { ...ref, checkpoint: bytes, digest, fileDigest: sha(bytes) });
      return { ref, bytes, event: { event_id: ref.eventId, tags: { 'shrapnel.run': ref.runId } } };
    };
    return { authorize, add, calls, revoked, assignments };
  }

  test('resolves a captured event through the host every time', async () => {
    const h = host();
    const runId = id();
    const projection = await captureLocalException(new Error(SECRET), runId);
    const digest = sha(randomBytes(128));
    const bytes = Buffer.from(JSON.stringify({ digest }));
    h.assignments.set(projection.event_id, { eventId: projection.event_id, runId, checkpoint: bytes, digest, fileDigest: sha(bytes) });

    const first = await resolveCheckpoint(projection, h.authorize);
    const second = await resolveCheckpoint(projection, h.authorize);
    assert.equal(h.calls.length, 2);
    for (const call of h.calls) {
      assert.ok(Object.isFrozen(call));
      assert.deepEqual(call, { eventId: projection.event_id, runId });
    }
    assert.ok(Object.isFrozen(first));
    assert.deepEqual(Object.keys(first), ['eventId', 'runId', 'checkpoint', 'digest']);
    assert.deepEqual(Buffer.from(first.checkpoint), bytes);
    assert.equal(first.digest, digest);
    assert.notEqual(first.digest, sha(bytes));
    assert.notEqual(first.checkpoint, second.checkpoint);
    assert.ok(!JSON.stringify({ ...first, checkpoint: null }).includes('alice'));
  });

  test('passes a host-chosen checkpoint name through without opening it', async () => {
    const eventId = id();
    const runId = id();
    const digest = sha('fixture');
    const result = await resolveCheckpoint({ event_id: eventId, tags: { 'shrapnel.run': runId } }, async () => ({
      eventId,
      runId,
      checkpoint: '.shrapnel/runs/checkout.shrun',
      digest,
    }));
    assert.deepEqual({ ...result }, { eventId, runId, checkpoint: '.shrapnel/runs/checkout.shrun', digest });
  });

  test('requires an authorize callback', async () => {
    const { event } = host().add();
    for (const authorize of [undefined, null, {}, 'allow', true]) {
      await assert.rejects(resolveCheckpoint(event, authorize), { code: 'SHRAPNEL_SENTRY_UNAUTHORIZED' });
    }
  });

  test('fails closed on denial without leaking the reason', async () => {
    const { event } = host().add();
    for (const authorize of [async () => null, async () => undefined, async () => false, () => null]) {
      await assert.rejects(resolveCheckpoint(event, authorize), { code: 'SHRAPNEL_SENTRY_DENIED' });
    }
    await assert.rejects(
      resolveCheckpoint(event, async () => {
        throw new Error(SECRET);
      }),
      (error) => error.code === 'SHRAPNEL_SENTRY_DENIED' && !error.message.includes('alice') && error.cause === undefined,
    );
  });

  test('rejects forged references', async () => {
    const h = host();
    const { ref, event } = h.add();
    // A forged tag pointing an event at someone else's run.
    await assert.rejects(resolveCheckpoint({ ...event, tags: { 'shrapnel.run': id() } }, h.authorize), { code: 'SHRAPNEL_SENTRY_DENIED' });
    // A forged event ID.
    await assert.rejects(resolveCheckpoint({ ...event, event_id: id() }, h.authorize), { code: 'SHRAPNEL_SENTRY_DENIED' });
    // A host that echoes something other than the asked-for IDs.
    const stored = h.assignments.get(ref.eventId);
    for (const swap of [{ eventId: id() }, { runId: id() }, { eventId: ref.runId, runId: ref.eventId }]) {
      await assert.rejects(resolveCheckpoint(event, async () => ({ ...stored, ...swap })), { code: 'SHRAPNEL_SENTRY_MISMATCH' });
    }
    // Event fields that look like locations are never used.
    const loaded = await resolveCheckpoint({ ...event, checkpoint: '/etc/passwd', digest: '0'.repeat(64), request: { url: 'http://169.254.169.254/' } }, h.authorize);
    assert.deepEqual(Buffer.from(loaded.checkpoint), stored.checkpoint);
    assert.deepEqual(Object.keys(h.calls.at(-1)), ['eventId', 'runId']);
  });

  test('rejects a wrong or malformed digest', async () => {
    const h = host();
    const { ref, bytes, event } = h.add();
    const stored = h.assignments.get(ref.eventId);
    const withDigest = (digest) => async () => ({ ...stored, digest });
    await assert.rejects(resolveCheckpoint(event, async () => ({ ...stored, fileDigest: undefined })), { code: 'SHRAPNEL_SENTRY_DIGEST' });
    await assert.rejects(resolveCheckpoint(event, withDigest(sha(bytes))), { code: 'SHRAPNEL_SENTRY_DIGEST' });
    await assert.rejects(resolveCheckpoint(event, withDigest(sha('other'))), { code: 'SHRAPNEL_SENTRY_DIGEST' });
    for (const digest of [undefined, '', sha(bytes).toUpperCase(), sha(bytes).slice(1), `sha256:${sha(bytes)}`, Buffer.from(sha(bytes))]) {
      await assert.rejects(resolveCheckpoint(event, withDigest(digest)), { code: 'SHRAPNEL_SENTRY_DIGEST' });
    }
    const tampered = Buffer.from(bytes);
    tampered[0] ^= 1;
    await assert.rejects(resolveCheckpoint(event, async () => ({ ...stored, checkpoint: tampered })), { code: 'SHRAPNEL_SENTRY_DIGEST' });
  });

  test('rejects malformed assignments', async () => {
    const h = host();
    const { ref, event } = h.add();
    const stored = h.assignments.get(ref.eventId);
    const bad = [
      'allow',
      true,
      [stored],
      new Proxy({ ...stored }, {}),
      { ...stored, checkpoint: undefined },
      { ...stored, checkpoint: '' },
      { ...stored, checkpoint: ' ' },
      { ...stored, checkpoint: new Uint8Array(4 * 1024 * 1024 + 1) },
      { ...stored, checkpoint: Buffer.from('bad json'), fileDigest: sha('bad json') },
      { ...stored, checkpoint: 'a\u0000b' },
      { ...stored, checkpoint: 'x'.repeat(5000) },
      { ...stored, checkpoint: new Uint8Array(0) },
      { ...stored, checkpoint: { path: '/tmp/x' } },
    ];
    for (const assignment of bad) {
      await assert.rejects(resolveCheckpoint(event, async () => assignment), { code: 'SHRAPNEL_SENTRY_MALFORMED' });
    }
    const getter = { ...stored };
    Object.defineProperty(getter, 'digest', { get: () => stored.digest, enumerable: true });
    await assert.rejects(resolveCheckpoint(event, async () => getter), { code: 'SHRAPNEL_SENTRY_MALFORMED' });
  });

  test('honors revocation on the next call', async () => {
    const h = host();
    const { ref, event } = h.add();
    await resolveCheckpoint(event, h.authorize);
    h.revoked.add(ref.eventId);
    await assert.rejects(resolveCheckpoint(event, h.authorize), { code: 'SHRAPNEL_SENTRY_DENIED' });
    assert.equal(h.calls.length, 2);
  });

  test('copies checked bytes so later host mutation has no effect', async () => {
    const h = host();
    const { ref, bytes, event } = h.add();
    const expected = Buffer.from(bytes);
    const result = await resolveCheckpoint(event, h.authorize);
    h.assignments.get(ref.eventId).checkpoint.fill(0);
    assert.deepEqual(Buffer.from(result.checkpoint), expected);
  });

  test('isolates concurrent resolutions', async () => {
    const h = host();
    const entries = Array.from({ length: 24 }, () => h.add(randomBytes(32)));
    const results = await Promise.all(
      entries.map(({ event }) =>
        resolveCheckpoint(event, async (ref) => {
          await new Promise((resolve) => setTimeout(resolve, Math.random() * 5));
          return h.authorize(ref);
        }),
      ),
    );
    results.forEach((result, index) => {
      assert.deepEqual({ eventId: result.eventId, runId: result.runId }, entries[index].ref);
      assert.deepEqual(Buffer.from(result.checkpoint), entries[index].bytes);
    });
  });
});
