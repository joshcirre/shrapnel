// Exercise the optional timed-input adapter in the real local Workers runtime.
// Only a private test key and the Jam fixture ever enter the temporary bundle.
import test from 'node:test';
import assert from 'node:assert/strict';
import {copyFile, mkdtemp, rm, writeFile} from 'node:fs/promises';
import {join} from 'node:path';
import {setTimeout as wait} from 'node:timers/promises';
import {WebSocket} from 'ws';
import {root} from '../../tests/host.mjs';
import {dev} from '../../tests/workerd.mjs';
import {timeline} from './engine.mjs';
import {app, module} from './jam.mjs';
import {secret, protocol} from './room.mjs';

async function bundle(dir, key) {
  for (const file of ['cloudflare.mjs', 'room.mjs', 'engine.mjs']) {
    await copyFile(new URL(file, import.meta.url), join(dir, file));
  }
  await copyFile(
    process.env.SHR_REALTIME_WASM || join(root, 'target/realtime/wasm32-unknown-unknown/web/shrapnel.wasm'),
    join(dir, 'shrapnel.wasm')
  );
  await writeFile(join(dir, '.dev.vars'), 'ROOM_KEY=' + key + '\n', {mode: 0o600});
  await writeFile(join(dir, 'program.json'), JSON.stringify(app));
  await writeFile(
    join(dir, 'worker.mjs'),
    [
      "import {durableRoom,worker} from './cloudflare.mjs';",
      "import module from './shrapnel.wasm';",
      "import app from './program.json';",
      'export class LiveRoom extends durableRoom({module,app}) {}',
      "export default worker({page:'',app});",
    ].join('\n')
  );
  await writeFile(
    join(dir, 'wrangler.jsonc'),
    JSON.stringify({
      name: 'shrapnel-timed-local',
      main: 'worker.mjs',
      compatibility_date: '2026-12-01',
      durable_objects: {bindings: [{name: 'ROOMS', class_name: 'LiveRoom'}]},
      migrations: [{tag: 'v1', new_sqlite_classes: ['LiveRoom']}],
    })
  );
}

function peer(url, id, token) {
  const socket = new WebSocket(url.replace('http:', 'ws:') + '/room/' + id, [protocol, token], {origin: url});
  const next = (check) =>
    new Promise((resolve, reject) => {
      const timeout = setTimeout(() => reject(new Error('Timed out waiting for a frame')), 5000);
      function receive(bytes) {
        const frame = JSON.parse(bytes);
        if (!check(frame)) return;
        clearTimeout(timeout);
        socket.off('message', receive);
        socket.off('error', reject);
        resolve(frame);
      }
      socket.once('error', reject);
      socket.on('message', receive);
    });
  return {next, send: (data) => socket.send(JSON.stringify(data)), close: () => socket.close()};
}

test(
  'two invited clients commit, restore and branch a timed run across a Worker restart',
  {timeout: 65000},
  async () => {
    const key = secret();
    const dir = await mkdtemp(join(root, 'target/timed-worker-'));
    try {
      await bundle(dir, key);
      const first = await dev(dir);
      let seats, id, saved;
      try {
        const create = (auth) =>
          fetch(first.url + '/rooms', {
            method: 'POST',
            headers: {authorization: 'Bearer ' + auth, origin: first.url},
          });
        assert.equal((await create(secret())).status, 403);
        const accepted = await create(key);
        assert.equal(accepted.status, 201);
        ({id, seats} = await accepted.json());
        const one = peer(first.url, id, seats[0]);
        const two = peer(first.url, id, seats[1]);
        try {
          await Promise.all([one, two].map((p) => p.next((f) => f.t === 'state' && f.online.length === 2)));
          const starting = one.next((f) => f.t === 'state' && f.start > 0);
          for (const p of [one, two]) p.send({t: 'ready', round: 1});
          await wait(Math.max(0, (await starting).start - Date.now() + 30));
          const both = Promise.all([one, two].map((p) => p.next((f) => f.t === 'step')));
          one.send({t: 'input', round: 1, seq: 1, fields: {note: 4}});
          const [left, right] = await both;
          assert.deepEqual(left, right);
          assert.equal(left.input.player, 1);
          const next = one.next((f) => f.t === 'step' && f.n === 2);
          two.send({t: 'input', round: 1, seq: 1, fields: {note: 3}});
          assert.equal((await next).input.player, 2);
          const sync = one.next((f) => f.t === 'state' && f.run.steps.length === 2);
          one.send({t: 'sync'});
          saved = (await sync).run;
          for (const value of [key, ...seats]) assert.ok(!JSON.stringify(saved).includes(value));
        } finally {
          one.close();
          two.close();
        }
      } finally {
        await first.close();
      }
      const second = await dev(dir);
      try {
        const restored = peer(second.url, id, seats[1]);
        try {
          const {run} = await restored.next((f) => f.t === 'state');
          assert.deepEqual(run, saved);
          const local = timeline(module, app);
          local.restore(run);
          const ms = run.steps[1].args.ms;
          const branch = local.fork({
            player: 2,
            from: ms,
            until: ms + 1,
            replacements: [{ms, fields: {note: 7}}],
          });
          assert.equal(branch.run.steps[1].args.note, 7);
          assert.deepEqual(branch.run.steps[0], run.steps[0]);
          const same = restored.next((f) => f.t === 'state');
          restored.send({t: 'sync'});
          assert.deepEqual((await same).run, saved);
        } finally {
          restored.close();
        }
      } finally {
        await second.close();
      }
    } finally {
      await rm(dir, {recursive: true, force: true});
    }
  }
);
