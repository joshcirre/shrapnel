// Run in the isolated Junior checkout with Node 24.
// The reference function comes verbatim from Junior 0.351.0 before the edit.
import assert from 'node:assert/strict';
import { pendingFromHistory, afterModel } from './turn-policy.ts';
import { collectPendingToolCalls } from './reference.ts';

let state = 20261216;
function pick(n) {
  state = (Math.imul(1664525, state) + 1013904223) >>> 0;
  return Math.floor((state * n) / 2 ** 32);
}
const user = { role: 'user', content: 'start over' };
const receipt = (id) => ({ role: 'toolResult', toolCallId: id, content: [] });
const request = (id) => ({ type: 'toolCall', id, name: 'fixture', arguments: {} });
let total = 0;
function compare(history) {
  const actual = pendingFromHistory(history),
    expected = collectPendingToolCalls(history);
  assert.deepEqual(actual, expected);
  for (const [slot, call] of actual.calls.entries()) assert.equal(call, expected.calls[slot]);
  total++;
}

compare([]);
compare([user]);
for (let i = 0; i < 10000; i++) {
  const size = pick(16);
  const content = Array.from({ length: size }, (_, j) => request('tool-' + (pick(5) ? j : pick(4))));
  if (pick(2)) content.splice(pick(size + 1), 0, { type: 'text', text: 'draft' });
  const history = [user, { role: 'assistant', content: [request('tool-0')] }, receipt('tool-0')];
  if (pick(4)) history.push(user);
  if (pick(10)) history.push({ role: 'assistant', content, stopReason: pick(4) ? 'toolUse' : 'length' });
  for (let j = pick(size * 2 + 3); j > 0; j--) history.push(receipt('tool-' + pick(size + 3)));
  if (!pick(13)) history.push(user);
  compare(history);
}

for (const n of [1, 2, 16, 128, 256, 512, 1024]) {
  const content = Array.from({ length: n }, (_, i) => request('large-' + i));
  const receipts = content.map((item) => receipt(item.id)).reverse();
  for (const count of [0, Math.floor(n / 2), n]) {
    compare([{ role: 'assistant', content, stopReason: 'toolUse' }, ...receipts.slice(0, count)]);
  }
}

let routes = 0;
for (const stop of ['stop', 'length', 'toolUse', 'error', 'aborted', 'other']) {
  for (const tools of [true, false])
    for (const text of [true, false]) {
      const expected = tools
        ? 'Tools'
        : stop === 'stop'
          ? text
            ? 'Text'
            : 'Empty'
          : stop === 'length'
            ? 'CutOff'
            : 'Invalid';
      assert.equal(afterModel(tools, stop, text), expected);
      routes++;
    }
}
console.log(
  JSON.stringify({ historiesCompared: total, modelRoutesChecked: routes, largestBatch: 1024 })
);
