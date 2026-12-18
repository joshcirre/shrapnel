import test from 'node:test';
import assert from 'node:assert/strict';
import {watchSession} from './session.mjs';

const demo = {url: 'http://127.0.0.1:7316', authorization: 'Demo agent'};

test('only trusted room origins can receive credentials', (t) => {
  const fetch = t.mock.method(globalThis, 'fetch', async () => {
    throw new Error('Unexpected request');
  });
  const authorization = 'Bearer ' + 'a'.repeat(64);
  for (const url of [
    'http://example.org',
    'https://me:secret@room.invalid',
    'https://room.invalid/path',
    'https://room.invalid/?key=secret',
    'https://room.invalid/#key',
    'file:///tmp/a',
    'ws://localhost',
  ]) {
    assert.throws(() => watchSession({url, authorization}));
  }
  assert.throws(() => watchSession({...demo, url: 'https://room.invalid'}));
  assert.throws(() => watchSession({...demo, authorization: 'Bearer wrong'}));
  assert.equal(fetch.mock.calls.length, 0);
});

test('a revoked key ends all pending waits and is never retried', async (t) => {
  const fetch = t.mock.method(globalThis, 'fetch', async () => new Response(null, {status: 401}));
  let denied = 0;
  const sub = watchSession({...demo, onUnauthorized: () => denied++});
  t.after(() => sub.close());
  assert.deepEqual(await Promise.all([sub.waitAfter(0), sub.waitAfter(4)]), [null, null]);
  assert.equal(denied, 1);
  assert.equal(fetch.mock.calls.length, 1);
  const [url, options] = fetch.mock.calls[0].arguments;
  assert.equal(url.href, demo.url + '/watch');
  assert.equal(options.method, 'POST');
  assert.equal(options.headers.authorization, demo.authorization);
  assert.equal(options.credentials, 'omit');
  assert.equal(options.redirect, 'error');
  assert.equal(options.cache, 'no-store');
  assert.equal(sub.cursor, undefined);
});

test('closing during sign-in cancels the ticket exchange and ignores a late response', async (t) => {
  const late = Promise.withResolvers();
  let denied = false;
  const fetch = t.mock.method(globalThis, 'fetch', () => late.promise);
  const sub = watchSession({
    ...demo,
    onUnauthorized: () => {
      denied = true;
    },
  });
  assert.throws(() => sub.waitAfter(-1));
  const pending = sub.waitAfter(1);
  sub.close();
  assert.equal(fetch.mock.calls[0].arguments[1].signal.aborted, true);
  late.resolve(new Response(null, {status: 401}));
  assert.equal(await pending, null);
  assert.equal(denied, false);
  assert.equal(sub.cursor, undefined);
});

test('a proxy that blocks upgrades leaves HTTP clients able to refresh', async (t) => {
  const fetch = t.mock.method(globalThis, 'fetch', async () => new Response(null, {status: 403}));
  let denied = false;
  const sub = watchSession({
    ...demo,
    onUnauthorized: () => {
      denied = true;
    },
  });
  t.after(() => sub.close());
  assert.equal(await sub.waitAfter(0), null);
  assert.equal(denied, false);
  assert.equal(sub.cursor, undefined);
  assert.equal(fetch.mock.calls.length, 1);
});
