import test from 'node:test';
import assert from 'node:assert/strict';
import {app, module, play} from './jam.mjs';
import {openRoom, channel, hash, invite, seatHash} from './room.mjs';

const {settings} = app;
const ready = JSON.stringify({t: 'ready', round: 1});
const move = (seq = 1, fields = {note: 3}, extra = {}) =>
  JSON.stringify({t: 'input', seq, fields, round: 1, ...extra});
async function fixture() {
  const auth = await invite(2);
  let saved;
  const store = {
    read: () => structuredClone(saved),
    write: (value) => {
      saved = structuredClone(value);
    },
  };
  const room = openRoom({module, app}, store, auth.hashes, 10000);
  const handle = (player, msg, now = 10000) => room.handle(player, msg, [1, 2], now).packet;
  handle(1, ready);
  const {start} = handle(2, ready);
  return {room, store, handle, auth, start};
}

test('one clock permits simultaneous notes and rejects client times, seats, old sequence, and late packets', async () => {
  const {room, store, handle, start, auth} = await fixture();
  assert.equal(room.identify(await seatHash('shrapnel.v1, ' + auth.seats[1]), start), 2);
  assert.equal(room.identify(await hash('uninvited'), start), 0);
  assert.equal(room.identify(auth.hashes[0], room.expires), 0);
  assert.equal(handle(1, move(), start - 1).reason, 'closed');
  for (const raw of [
    move(2),
    move(1, {note: 1, ms: 1}),
    move(1, {note: 1, player: 2}),
    move(1, {note: 999}),
    move(1, {note: 1}, {player: 2}),
    move(1, {}),
    move(1, {note: 'hi'}),
    move(1, {note: 1}, {ms: 1}),
    'x'.repeat(790),
    '{"t":"fork"}',
    null,
    JSON.stringify({t: 'input', round: 1, seq: 1, fields: null}),
  ]) {
    assert.equal(handle(1, raw, start).t, 'error');
  }
  assert.equal(handle(1, move(), start).input.ms, 0);
  assert.equal(handle(2, move(), start).input.ms, 0);
  assert.equal(handle(1, move(), start + 1000).reason, 'stale');
  assert.equal(handle(1, move(2), start + 4999).n, 3);
  assert.equal(handle(2, move(2), start + 5000).reason, 'closed');
  const restored = openRoom({module, app}, store, null, start + 5000);
  const snap = restored.snapshot([], start + 5000);
  assert.deepEqual(
    snap.run.steps.map((d) => d.args.player),
    [1, 2, 1]
  );
  assert.ok(auth.seats.concat(auth.hashes).every((s) => !JSON.stringify(snap).includes(s)));
  assert.equal(handle(1, ready, start + 5300).run.steps.length, 3);
  const next = handle(2, ready, start + 5400);
  assert.equal(next.round, 2);
  assert.equal(next.run.steps.length, 0);
  assert.equal(handle(1, move(), next.start).reason, 'stale');
});

test('failed persistence broadcasts nothing, allows a safe retry, and corrupted data cannot reopen', async () => {
  const {room, store, start} = await fixture();
  const original = store.write,
    packets = [];
  const sender = {player: 1, send: (msg) => packets.push(JSON.parse(msg)), close: () => assert.fail()};
  const bus = channel(room, () => [sender]);
  store.write = () => {
    throw Error('Disk full');
  };
  assert.throws(() => bus.receive(sender, move(), start), /Disk full/);
  assert.deepEqual(packets, []);
  assert.equal(store.read().run.steps.length, 0);
  store.write = original;
  bus.receive(sender, move(), start);
  assert.equal(packets[0].n, 1);
  const saved = store.read();
  assert.throws(() => openRoom({module, app}, store, null, room.expires));
  assert.throws(() =>
    openRoom({module, app: {...app, settings: {...settings, min_gap_ms: 99}}}, store, null, start)
  );
  saved.run.steps[0].args.player = 3;
  store.write(saved);
  assert.throws(() => openRoom({module, app}, store, null, start));
});

test('flood controls and input budgets apply per seat', async () => {
  const {handle, start} = await fixture();
  for (let i = 0; i < 20; i++) assert.equal(handle(1, '{}', start).t, 'error');
  assert.equal(handle(1, move(), start).reason, 'limit');
  assert.equal(handle(2, move(), start).t, 'step');
  assert.equal(handle(1, move(), start + 1000).t, 'step');
});

test('the quickstart changes exactly one note without editing the shared take', () => {
  const {original, changed} = play();
  assert.deepEqual(original.steps[0], changed.steps[0]);
  assert.equal(original.steps[1].args.note, 3);
  assert.equal(changed.steps[1].args.note, 7);
});
