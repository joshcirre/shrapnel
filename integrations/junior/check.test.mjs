import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
import { fileURLToPath } from 'node:url';
import { PluginToolInputError } from '@sentry/junior-plugin-api';
import { checkService, shrapnelCheckPlugin } from './index.mjs';
import { shrapnelHost } from './host.mjs';
import { readGitHub, checkTarget } from './github-check.mjs';

const root = fileURLToPath(new URL('../../', import.meta.url));
const wasm = readFileSync(
  process.env.SHRAPNEL_WASM ??
    execFileSync(join(root, 'frag'), ['host-runtime'], { encoding: 'utf8' }).trim()
);
const source = readFileSync(join(root, 'apps/junior-check.shr'), 'utf8');
const example = JSON.parse(readFileSync(join(root, 'examples/junior-check/review.shrun')));
const digest = '2c545a36d027ca8dea5f531c514742ef7c80025a782d800ace5da315e1e792c9';
const target = { repository: 'example/timers', revision: 'a'.repeat(40), run: 72 };

function fixture() {
  const raw = {
    id: 72,
    head_sha: target.revision,
    status: 'completed',
    conclusion: 'failure',
    name: 'timer',
    completed_at: '2026-01-01T00:00:00Z',
    app: { id: 20 },
    check_suite: { id: 11 },
    output: { annotations_count: 3, summary: 'raw log' },
    details_url: 'https://untrusted.invalid/',
  };
  const match = { ...raw, id: 71, conclusion: 'success' };
  const page = {
    total_count: 5,
    check_runs: [
      raw,
      match,
      { ...match, id: 73, name: 'other' },
      { ...match, id: 74, app: { id: 44 } },
      { ...match, id: 75, check_suite: { id: 44 } },
    ],
  };
  const annotations = [
    { path: '.github', start_line: 1, annotation_level: 'failure', message: 'secret message' },
    { path: 'ignored', start_line: 1, annotation_level: 'warning' },
    { path: 'spec/timer.ts', start_line: 77, annotation_level: 'failure', raw_details: 'raw log' },
  ];
  const requests = [],
    models = [],
    records = new Map(),
    locks = new Set();
  const assignment = {
    tenant: 'org',
    principal: 'alice',
    target,
    async get(path) {
      requests.push(path);
      assert.match(path, /^\/repos\/example\/timers\//);
      if (path.endsWith('/check-runs/72')) return raw;
      if (path.includes('/commits/')) return page;
      if (path.includes('/annotations?')) return annotations;
      throw Error('Unknown request');
    },
  };
  const options = { wasm, source, authorize: async () => assignment };
  const ctx = {
    threadId: 'chat',
    egress: {
      async fetch({ provider, operation, request }) {
        assert.equal(provider, 'github');
        assert.equal(operation, 'shrapnel.check.read');
        assert.equal(request.method, 'GET');
        assert.equal(request.redirect, 'error');
        assert.equal(request.headers.has('authorization'), false);
        const url = new URL(request.url);
        assert.equal(url.origin, 'https://api.github.com');
        return Response.json(await assignment.get(url.pathname + url.search));
      },
    },
    model: {
      async completeObject(input) {
        models.push(input);
        return { object: input.schema.parse({ experiment: 'TraceTiming' }) };
      },
    },
    state: {
      async get(key) {
        return structuredClone(records.get(key));
      },
      async setIfNotExists(key, value, ttl) {
        assert.equal(ttl, 86400000);
        if (records.has(key)) return false;
        records.set(key, structuredClone(value));
        return true;
      },
      async withLock(key, ttl, fn) {
        if (locks.has(key)) return { acquired: false };
        locks.add(key);
        try {
          return { acquired: true, value: await fn() };
        } finally {
          locks.delete(key);
        }
      },
    },
  };
  const tools = (change = {}) => shrapnelCheckPlugin({ ...options, ...change }).hooks.tools();
  const call = (tool, args = {}, override = ctx, signal) =>
    tool.execute(tool.prepareArguments(args), { signal }, override);
  return { options, tools, call, ctx, assignment, models, records, requests, raw, page, annotations };
}

test('a new worker can carry the same review from SQLite to Wasm and back', (t) => {
  const dir = mkdtempSync(join(tmpdir(), 'check-test-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const host = shrapnelHost(wasm);
  const original = host.inspect({ checkpoint: example, digest });
  const start = host.start(source, 'investigate', original.call.args);
  let current = start;
  for (const { request, value } of original.answers) {
    assert.deepEqual(current.wait, request);
    current = shrapnelHost(wasm).resume(
      { checkpoint: current.checkpoint, digest: current.checkpoint.digest },
      request,
      value
    );
  }
  const { format, runtime, ...payload } = current.checkpoint;
  assert.equal(format, 'shrapnel.checkpoint/2');
  assert.equal(runtime.abi, 1);
  assert.deepEqual(runtime.bindings, ['github.check/v1', 'github.evidence/v1']);
  assert.deepEqual({ ...payload, format: 'shrapnel.checkpoint/1' }, example);
  const newer = {checkpoint: current.checkpoint, digest};
  assert.equal(host.inspect(newer).format, format);
  assert.throws(() => host.inspect({
    checkpoint: {...current.checkpoint, runtime: {...runtime, abi: 999}}, digest,
  }), /interpreter ABI/);
  assert.deepEqual(current.wait, original.wait);
  const saved = { checkpoint: example, digest };
  assert.throws(() => host.inspect({ ...saved, digest: '0'.repeat(64) }));
  assert.throws(() => host.resume(saved, original.wait, true), /bound read/);
  const pending = host.inspect(saved, 2);
  const fork = host.resume(saved, pending.wait, { experiment: 'Isolate' }, 2);
  assert.notEqual(fork.checkpoint.digest, digest);
  assert.equal(fork.wait.args.location, original.wait.args.location);
  writeFileSync(join(dir, 'fork.shrun'), JSON.stringify(fork.checkpoint));
  const run = (...args) =>
    JSON.parse(
      execFileSync(process.env.SHRAPNEL_BIN ?? join(root, 'frag'), args, { cwd: root, encoding: 'utf8' })
    );
  const out = run(
    'recover',
    join(dir, 'fork.shrun'),
    '--expect-digest',
    fork.checkpoint.digest,
    '--out',
    join(dir, 'fresh.sqlite')
  );
  assert.deepEqual(out.wait, fork.wait);
  assert.equal(out.committed, false);
  const replay = run('--app', join(dir, 'fresh.sqlite'), 'replay', '1');
  assert.equal(replay.reused, 3);
  assert.deepEqual(replay.run.entry.answers.slice(0, 2), original.answers.slice(0, 2));
});

test('live scope, stored reads, a model choice and a private alternate review', async () => {
  const f = fixture();
  const { investigate, replay } = f.tools();
  for (const args of [
    { path: '/tmp' },
    { run: 1 },
    { target },
    { approve: true },
    { source },
    { token: 'no' },
  ]) {
    assert.throws(() => investigate.prepareArguments(args));
    assert.throws(() => replay.prepareArguments(args));
  }
  assert.throws(() => replay.prepareArguments({ instead: 'OpenPR' }));
  await assert.rejects(f.call(replay), /Replay never starts/);
  assert.equal(f.requests.length, 0);
  const first = await f.call(investigate);
  assert.equal(first.review.experiment, 'TraceTiming');
  assert.equal(first.review.location, 'spec/timer.ts:77');
  assert.match(first.review.comparison, /#71 passed/);
  assert.equal(first.status, 'awaiting_review');
  assert.equal(first.reused, 0);
  assert.deepEqual(investigate.privateTraceResult(first), { status: first.status, reused: 0 });
  assert.equal(f.records.size, 3);
  const store = checkService(f.options);
  const saved = await store.checkpoint(f.ctx);
  const view = shrapnelHost(wasm).inspect(saved);
  assert.equal(view.available, 3);
  assert.deepEqual(view.answers[1].value.attempts, [{ run: 71, conclusion: 'success' }]);
  assert.doesNotMatch(
    JSON.stringify([view, f.models[0].prompt, first]),
    /untrusted|secret message|raw log|\.github|ignored/
  );
  assert.deepEqual(Object.keys(JSON.parse(f.models[0].prompt)).sort(), [
    'comparison',
    'location',
    'name',
    'outcome',
  ]);
  const after = f.tools();
  const second = await f.call(after.replay, { instead: 'CompareParent' });
  assert.deepEqual(second.original, first.review);
  assert.equal(second.review.experiment, 'CompareParent');
  assert.equal(second.reused, 2);
  assert.deepEqual(await store.checkpoint(f.ctx), saved);
  assert.deepEqual((await f.call(after.replay)).review, first.review);
  assert.equal((await f.call(after.investigate)).reused, 3);
  assert.equal(f.models.length, 1);
  assert.equal(f.requests.length, 3);
  // A changed version cannot silently replace an old program or start over.
  const changed = source.replace('expected event', 'expected timer');
  await assert.rejects(f.call(f.tools({ source: changed }).investigate), /program version/);
  const upgraded = f.tools({ source: changed, previousSources: [source] });
  assert.deepEqual((await f.call(upgraded.replay)).review, first.review);
  assert.equal(f.requests.length, 3);
});

test('only the installer may load a transferred investigation and each access is reauthorized', async () => {
  const f = fixture();
  const saved = { checkpoint: example, digest };
  const authorized = shrapnelHost(wasm).inspect(saved).call.args.target;
  f.assignment.target = authorized;
  f.assignment.recording = saved;
  const { replay, investigate } = f.tools();
  assert.equal((await f.call(replay)).review.experiment, 'TraceTiming');
  assert.equal((await f.call(investigate)).reused, 3);
  f.assignment.target = target;
  await assert.rejects(f.call(replay), /assignment/);
  f.assignment.principal = '';
  await assert.rejects(f.call(replay), /authorized/);
  assert.equal(f.models.length + f.requests.length, 0);
  assert.equal(f.records.size, 0);
});

test('tenant, principal, thread, target and digest are checked on every reopen', async () => {
  const f = fixture(),
    tools = f.tools();
  await f.call(tools.investigate);
  for (const field of [{ tenant: 'other' }, { principal: 'eve' }, { target: { ...target, run: 73 } }]) {
    const other = f.tools({ authorize: async () => ({ ...f.assignment, ...field }) });
    await assert.rejects(f.call(other.replay), /Replay never starts/);
  }
  await assert.rejects(f.call(tools.replay, {}, { ...f.ctx, threadId: 'other' }), /Replay never starts/);
  await assert.rejects(f.call(tools.replay, {}, { ...f.ctx, threadId: undefined }), /requires a thread/);
  const head = [...f.records.values()].at(-1);
  head.digest = '0'.repeat(64);
  await assert.rejects(f.call(tools.investigate), PluginToolInputError);
  assert.equal(f.requests.length, 3);
  assert.equal(f.models.length, 1);
});

test('failure after a read, model interruption and restart preserve every accepted step', async () => {
  const f = fixture();
  const get = f.assignment.get;
  f.assignment.get = async (path) => {
    if (path.includes('/commits/')) throw Error('token=hidden');
    return get(path);
  };
  await assert.rejects(
    f.call(f.tools().investigate),
    (error) => error instanceof PluginToolInputError && !String(error).includes('hidden')
  );
  assert.equal(f.records.size, 1);
  f.assignment.get = get;
  const model = f.ctx.model;
  f.ctx.model = {
    async completeObject() {
      return { object: { experiment: 'Isolate', approve: true } };
    },
  };
  await assert.rejects(f.call(f.tools().investigate), PluginToolInputError);
  assert.equal(f.records.size, 2);
  await assert.rejects(f.call(f.tools().replay), /Replay never starts/);
  f.ctx.model = model;
  const recovered = await f.call(f.tools().investigate);
  assert.equal(recovered.reused, 2);
  assert.equal(f.requests.length, 3);
  assert.equal(f.models.length, 1);
});

test('only one worker owns a step and cancelled or late replies cannot publish', async () => {
  const f = fixture();
  const { investigate } = f.tools();
  const controller = new AbortController();
  controller.abort();
  await assert.rejects(f.call(investigate, {}, f.ctx, controller.signal), { name: 'AbortError' });
  assert.equal(f.requests.length, 0);
  let release, entered;
  const blocked = new Promise((ready) => {
    entered = ready;
  });
  const hold = new Promise((done) => {
    release = done;
  });
  const real = f.assignment.get;
  f.assignment.get = async (path) => {
    entered();
    await hold;
    return real(path);
  };
  const signal = new AbortController();
  const pending = f.call(investigate, {}, f.ctx, signal.signal);
  await blocked;
  await assert.rejects(f.call(f.tools().investigate), /already being investigated/);
  signal.abort();
  release();
  await assert.rejects(pending, { name: 'AbortError' });
  assert.equal(f.records.size, 0);
  f.ctx.state.setIfNotExists = async () => false;
  await assert.rejects(f.call(investigate), /Another worker/);
  assert.equal(f.models.length, 0);
});

test('mismatches, passing checks and invalid references stop before a model request', async () => {
  for (const repository of [
    '../x',
    'name/../main',
    'user/x?ref=other',
    'https://someone.com/r',
    'a/..',
    'a/.',
    'a/b\\n',
  ]) {
    assert.throws(() => checkTarget({ ...target, repository }));
  }
  for (const invalid of [
    { run: -1 },
    { run: 0 },
    { run: Number.MAX_SAFE_INTEGER + 1 },
    { revision: 'main' },
  ]) {
    assert.throws(() => checkTarget({ ...target, ...invalid }));
  }
  for (const change of [
    { conclusion: 'success' },
    { status: 'in_progress' },
    { id: 9 },
    { head_sha: 'b'.repeat(40) },
    { name: 'unsafe\u001b[0m' },
  ]) {
    const f = fixture();
    Object.assign(f.raw, change);
    await assert.rejects(f.call(f.tools().investigate), PluginToolInputError);
    assert.equal(f.requests.length, 1);
    assert.equal(f.models.length + f.records.size, 0);
  }
  const f = fixture(),
    { wait } = shrapnelHost(wasm).start(source, 'investigate', { target });
  const get = () => {
    throw Error('Must never fetch');
  };
  await assert.rejects(readGitHub(get, { ...target, run: 17 }, wait), /metadata/);
  await assert.rejects(readGitHub(get, target, { ...wait, binding: 'other/v1' }), /metadata/);
});

test('a partial page is visible and changed metadata or stale annotations are rejected', async () => {
  const f = fixture();
  f.page.total_count = 144;
  const first = await f.call(f.tools().investigate);
  assert.equal(first.review.limited, true);
  for (const modify of [
    (fixture) => {
      fixture.page.check_runs[0] = { ...fixture.raw, conclusion: 'success' };
    },
    (fixture) => {
      fixture.page.check_runs.pop();
      fixture.page.check_runs[0] = { ...fixture.raw, head_sha: 'c'.repeat(40) };
    },
    (fixture) => fixture.annotations.pop(),
    (fixture) => {
      fixture.annotations[2].path = '../hidden';
    },
  ]) {
    const changed = fixture();
    modify(changed);
    await assert.rejects(changed.call(changed.tools().investigate), PluginToolInputError);
    assert.equal(changed.records.size, 1);
    assert.equal(changed.models.length, 0);
  }
});

test('GitHub refusals and oversized data never reach the planning model', async () => {
  for (const response of [
    new Response('private server message', { status: 403 }),
    Response.redirect('https://untrusted.invalid/'),
    new Response('x'.repeat(8 * 1024 * 1024 + 1)),
  ]) {
    const f = fixture();
    f.ctx.egress.fetch = async () => response;
    await assert.rejects(
      f.call(f.tools().investigate),
      (error) =>
        error instanceof PluginToolInputError && !String(error).includes('private server message')
    );
    assert.equal(f.models.length + f.records.size, 0);
  }
});
