import test from 'node:test';
import assert from 'node:assert/strict';
import {once} from 'node:events';
import {WebSocket} from 'ws';
import {listen} from './node.mjs';
import {app, module} from './jam.mjs';
import {protocol, secret} from './room.mjs';

function receive(ws, check) {
  return new Promise((resolve, reject) => {
    const handler = (raw) => {
      const pkt = JSON.parse(raw);
      if (check(pkt)) {
        ws.off('message', handler);
        resolve(pkt);
      }
    };
    ws.on('message', handler);
    ws.once('error', reject);
  });
}

test(
  'real socket seats reject bad invites, swapped origins, assigned fields, and stale sequences',
  {timeout: 12000},
  async (t) => {
    const key = secret(),
      host = await listen({app, module, page: 'ok', key, roomLimit: 1});
    t.after(() => host.close());
    const {origin} = host;
    const create = (auth) =>
      fetch(origin + '/rooms', {method: 'POST', headers: {Authorization: 'Bearer ' + auth, Origin: origin}});
    assert.equal((await create(secret())).status, 403);
    const {seats, id} = await (await create(key)).json();
    assert.equal((await create(key)).status, 429);
    const address = origin.replace('http:', 'ws:') + '/room/' + id;
    const socket = (token, from = origin) => new WebSocket(address, [protocol, token], {origin: from});
    for (const args of [[secret()], [seats[0], 'https://elsewhere.invalid']]) {
      const s = socket(...args);
      const error = await new Promise((resolve) => s.once('error', resolve));
      assert.match(error.message, /403/);
    }
    const a = socket(seats[0]),
      b = socket(seats[1]);
    const both = (p) => p.t === 'state' && p.online.length === 2;
    await Promise.all([receive(a, both), receive(b, both)]);
    const start = receive(a, (p) => p.t === 'state' && p.start > 0);
    const ready = JSON.stringify({t: 'ready', round: 1});
    a.send(ready);
    b.send(ready);
    const snapshot = await start;
    const send = (fields, seq = 1) => a.send(JSON.stringify({t: 'input', round: 1, seq, fields}));
    const reject = async (fields, reason) => {
      const rejected = receive(a, (p) => p.t === 'error');
      send(fields);
      assert.equal((await rejected).reason, reason);
    };
    await reject({note: 1}, 'closed');
    await new Promise((resolve) => setTimeout(resolve, Math.max(0, snapshot.start - Date.now() + 15)));
    await reject({note: 1, player: 2}, 'invalid');
    await reject({note: 1, ms: 32}, 'invalid');
    const step = Promise.all([a, b].map((ws) => receive(ws, (p) => p.t === 'step')));
    send({note: 3});
    const [left, right] = await step;
    assert.deepEqual(left, right);
    assert.equal(left.input.player, 1);
    assert.equal(left.input.fields.note, 3);
    assert.equal(left.n, 1);
    await reject({note: 5}, 'stale');
    const moved = once(a, 'close'),
      c = socket(seats[0]);
    const current = await receive(c, (p) => p.t === 'state');
    assert.equal((await moved)[0], 4001);
    assert.equal(current.run.steps.length, 1);
    assert.deepEqual(current.online, [1, 2]);
    c.close();
    b.close();
  }
);
