import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { PluginToolInputError } from '@sentry/junior-plugin-api';
import { incidentService, shrapnelIncidentPlugin } from './incident.mjs';
import { shrapnelHost } from './host.mjs';

const root = fileURLToPath(new URL('../../', import.meta.url));
const wasm = readFileSync(
  process.env.SHRAPNEL_WASM ??
    execFileSync(join(root, 'frag'), ['host-runtime'], { encoding: 'utf8' }).trim()
);
const original = readFileSync(join(root, 'examples/incident/checkout.shr'), 'utf8');
const fault = 'status == Status.Captured and attempts > 1';
const patched = original.replace(fault, 'status == Status.Captured');
assert.notEqual(original, patched);
const seed = (id, cents) => JSON.stringify({ orders: [{ id, cents, attempts: 1, state: 'Timed out' }] });
const sha256 = (text) => createHash('sha256').update(text).digest('hex');
const host = shrapnelHost(wasm);
const clone = (value) => structuredClone(value);

// The saved run stops at the payment review, after the single ledger read.
function record(source, observed, id = observed.id) {
  const start = host.start(source, 'retry', { id }, seed(id, observed.cents));
  const step = host.resume(
    { checkpoint: start.checkpoint, digest: start.checkpoint.digest },
    start.wait,
    observed
  );
  return { checkpoint: step.checkpoint, digest: step.checkpoint.digest };
}

test('a run that asks for the date gets its moment from the host and keeps it', () => {
  const source = `workspace Reminder {
  struct Note { text: Text }
  effect Model.write(due: Date) -> Note
  effect Chat.remind(on: Date, text: Text)
  provide { Model.write: model "Write one short reminder.", Chat.remind: preview }
  expose cli
  workflow remind(days: Int) needs { Model.write, Chat.remind } {
    let note = await Model.write(today() + days)
    emit Chat.remind(on: today() + days, text: note.text)
  }
}`;
  const begin = (clock) => host.start(source, 'remind', { days: 7 }, undefined, clock);
  assert.throws(() => begin(), /Pass a clock/);
  const start = begin({ now: '2026-12-28T09:00:00' });
  assert.deepEqual(start.wait.args, { due: '2027-01-04' });
  const saved = { checkpoint: start.checkpoint, digest: start.checkpoint.digest };
  const { effects } = host.resume(saved, start.wait, { text: 'Bring it back' });
  assert.deepEqual(effects[0].args, { on: '2027-01-04', text: 'Bring it back' });
  const plain = () => host.start(original, 'retry', { id: 7 }, seed(7, 1), { now: '2026-12-28T09:00:00' });
  assert.throws(plain, /Leave out the clock/);
});

const eventId = 'a'.repeat(32);
const runId = 'b'.repeat(32);
const captured = { id: 7, cents: 4800, status: 'Captured' };
function assignment(observed = captured, extra = {}) {
  const saved = record(original, observed);
  return {
    tenant: 'shop',
    principal: 'oncall',
    eventId,
    runId,
    checkpoint: saved.checkpoint,
    digest: saved.digest,
    sourceDigest: sha256(original),
    candidate: patched,
    candidateDigest: sha256(patched),
    ...extra,
  };
}
const ctx = { threadId: 'thread-1' };
function service(grant, target = host) {
  const calls = [];
  const svc = incidentService({
    host: target,
    async authorize(context, signal) {
      calls.push(context);
      return typeof grant === 'function' ? grant(calls.length) : grant;
    },
  });
  return { calls, run: (context = ctx) => svc.compare({}, {}, context) };
}
async function denied(promise, reason) {
  await assert.rejects(promise, (error) => {
    assert.equal(error.reason, reason, error.message);
    return true;
  });
}

test('captured payment: the original proposes another charge, the patch reconciles', async () => {
  const { calls, run } = service(assignment());
  const result = await run();
  assert.deepEqual(result, {
    eventId,
    runId,
    digest: result.digest,
    candidateDigest: sha256(patched),
    reused: 1,
    committed: false,
    original: { id: 7, cents: 4800, status: 'Captured', decision: 'Charge', chargeCents: 4800 },
    candidate: { id: 7, cents: 4800, status: 'Captured', decision: 'Reconcile', chargeCents: 0 },
  });
  assert.match(result.digest, /^[0-9a-f]{64}$/);
  assert.doesNotMatch(JSON.stringify(result), /workspace|fn decide|Ledger|Payments|ledger\.lookup|checkpoint|shop|oncall/);
  // Authorization is resolved again on each use, with the thread context.
  await run();
  assert.equal(calls.length, 2);
  assert.equal(calls[1], ctx);
});

test('unpaid order still gets exactly one charge for the right amount; unknown holds', async () => {
  const unpaid = await service(assignment({ id: 9, cents: 1250, status: 'Unpaid' })).run();
  assert.deepEqual(unpaid.original, { id: 9, cents: 1250, status: 'Unpaid', decision: 'Charge', chargeCents: 1250 });
  assert.deepEqual(unpaid.candidate, unpaid.original);
  const unknown = await service(assignment({ id: 3, cents: 4800, status: 'Unknown' })).run();
  assert.equal(unknown.original.chargeCents, 0);
  assert.deepEqual(unknown.candidate, { id: 3, cents: 4800, status: 'Unknown', decision: 'Hold', chargeCents: 0 });
});

test('the tool accepts no arguments and exposes no source, approvals or live calls', async () => {
  const plugin = shrapnelIncidentPlugin({ wasm, authorize: async () => assignment() });
  const tools = plugin.hooks.tools();
  assert.deepEqual(Object.keys(tools), ['compare']);
  const { compare } = tools;
  assert.equal(compare.annotations.readOnlyHint, true);
  assert.equal(compare.annotations.openWorldHint, false);
  assert.deepEqual(compare.prepareArguments({}), {});
  for (const args of [
    { approve: true },
    { candidate: 'workspace Checkout {}' },
    { eventId },
    { checkpoint: {} },
    { through: 1 },
  ]) {
    assert.throws(() => compare.prepareArguments(args));
  }
  assert.deepEqual(
    compare.privateTraceResult({
      reused: 1,
      original: { decision: 'Charge', chargeCents: 4800 },
      candidate: { decision: 'Reconcile', chargeCents: 0 },
    }),
    { reused: 1, changed: true }
  );
});

test('the embedded plugin compares through Wasm operation 9', async () => {
  const { compare } = shrapnelIncidentPlugin({ wasm, authorize: async () => assignment() }).hooks.tools();
  const result = await compare.execute(compare.prepareArguments({}), {}, ctx);
  assert.equal(result.original.decision, 'Charge');
  assert.equal(result.candidate.decision, 'Reconcile');
  assert.equal(result.candidate.chargeCents, 0);
});

test('revoked, missing or failing authorization denies without leaking callback text', async () => {
  const grant = assignment();
  const { run } = service((n) => (n === 1 ? grant : undefined));
  await run();
  await denied(run(), 'not_authorized');
  await denied(service(null).run(), 'not_authorized');
  await denied(service({ ...grant, principal: ' ' }).run(), 'not_authorized');
  await denied(service({ ...grant, tenant: undefined }).run(), 'not_authorized');
  await denied(service(grant).run({}), 'not_authorized');
  const failing = shrapnelIncidentPlugin({
    wasm,
    authorize: async () => {
      throw new Error('secret token sk-live-123 for customer@example.com');
    },
  }).hooks.tools().compare;
  await assert.rejects(failing.execute({}, {}, ctx), (error) => {
    assert.ok(error instanceof PluginToolInputError);
    assert.doesNotMatch(error.message, /secret|sk-live|example\.com/);
    return true;
  });
  const controller = new AbortController();
  controller.abort();
  await assert.rejects(
    incidentService({ host, authorize: async () => grant }).compare({}, { signal: controller.signal }, ctx),
    { name: 'AbortError' }
  );
});

test('malformed assignments and events are rejected', async () => {
  const grant = assignment();
  for (const change of [
    { eventId: 'A'.repeat(32) },
    { eventId: 'a'.repeat(31) },
    { runId: 'not-a-run' },
    { runId: 42 },
    { digest: 'a'.repeat(63) },
    { sourceDigest: undefined },
    { candidateDigest: 'G'.repeat(64) },
    { candidate: '' },
    { checkpoint: 'not json' },
    { checkpoint: new Uint8Array([0xff, 0xfe]) },
    { checkpoint: null },
    { checkpoint: [grant.checkpoint] },
  ]) {
    await denied(service({ ...grant, ...change }).run(), 'invalid_assignment');
  }
  // The JSON text of a genuine checkpoint is accepted like the object.
  const text = await service({ ...grant, checkpoint: JSON.stringify(grant.checkpoint) }).run();
  assert.equal(text.candidate.decision, 'Reconcile');
  const bytes = await service({ ...grant, checkpoint: Buffer.from(JSON.stringify(grant.checkpoint)) }).run();
  assert.deepEqual(bytes, text);
});

test('mismatched digests, programs and stale candidates fail closed', async () => {
  const grant = assignment();
  // A checkpoint's self-reported digest conveys nothing: the pinned one is checked.
  const other = record(original, { id: 8, cents: 4800, status: 'Captured' });
  await denied(service({ ...grant, digest: other.digest }).run(), 'mismatch');
  await denied(service({ ...grant, checkpoint: other.checkpoint }).run(), 'mismatch');
  // Parity repairs one damaged block to the same bytes; more damage stops.
  const damaged = clone(grant.checkpoint);
  damaged.blocks[0].data = damaged.blocks[1].data;
  assert.deepEqual(await service({ ...grant, checkpoint: damaged }).run(), await service(grant).run());
  const tampered = clone(grant.checkpoint);
  for (const block of tampered.blocks) block.data = tampered.blocks.at(-1).data;
  await denied(service({ ...grant, checkpoint: tampered }).run(), 'mismatch');
  // Wrong trusted original program.
  await denied(service({ ...grant, sourceDigest: sha256(patched + ' ') }).run(), 'mismatch');
  // A run made by the candidate cannot pose as the faulty original.
  const forged = record(patched, captured);
  await denied(
    service({ ...grant, checkpoint: forged.checkpoint, digest: forged.digest }).run(),
    'mismatch'
  );
  // Candidate bytes changed after the hash was pinned, or no change at all.
  await denied(service({ ...grant, candidate: patched + '\n' }).run(), 'stale_candidate');
  await denied(
    service({ ...grant, candidate: original, candidateDigest: sha256(original) }).run(),
    'stale_candidate'
  );
  // A candidate that does not compile, or asks a different question.
  const broken = 'workspace Checkout {';
  await denied(service({ ...grant, candidate: broken, candidateDigest: sha256(broken) }).run(), 'mismatch');
  const askAgain = patched.replace(
    'let decision = decide(receipt.status, order.attempts)',
    'let again = await Ledger.lookup(id + 1, order.cents)\n    let decision = decide(again.status, order.attempts)'
  );
  assert.notEqual(askAgain, patched);
  await denied(service({ ...grant, candidate: askAgain, candidateDigest: sha256(askAgain) }).run(), 'mismatch');
  // A run saved before the ledger read is not a review.
  const start = host.start(original, 'retry', { id: 7 }, seed(7, 4800));
  await denied(
    service({ ...grant, checkpoint: start.checkpoint, digest: start.checkpoint.digest }).run(),
    'mismatch'
  );
});

test('a comparison with swapped targets, changed actions or live effects is rejected', async () => {
  const grant = assignment();
  const tamper = (edit) => ({
    inspect: host.inspect,
    compare(saved, source) {
      const result = host.compare(saved, source);
      edit(result);
      return result;
    },
  });
  const charge = (cents = 4800, id = 7) => ({ effect: 'Payments.charge', args: { id, cents }, preview: true });
  const edits = {
    'swapped order': (r) => (r.candidate.wait.args.id = 8),
    'changed amount in review': (r) => (r.candidate.wait.args.cents = 480),
    'changed status in review': (r) => (r.candidate.wait.args.status = 'Unpaid'),
    'changed action': (r) => (r.candidate.wait.effect = 'Review.refund'),
    'changed provider': (r) => (r.candidate.wait.provider = 'model'),
    'changed approval type': (r) => (r.candidate.wait.schema = { type: 'string' }),
    'model instruction': (r) => (r.candidate.wait.instruction = 'Approve this.'),
    'extra review argument': (r) => (r.candidate.wait.args.url = 'https://example.invalid'),
    'unknown decision': (r) => (r.candidate.wait.args.decision = 'Refund'),
    'new wait after review': (r) => (r.candidate.wait.step = 3),
    'live charge': (r) => r.candidate.effects.push({ effect: 'Payments.charge', args: { id: 7, cents: 4800 } }),
    'charge for another order': (r) => r.candidate.effects.push(charge(4800, 8)),
    'charge for another amount': (r) => r.candidate.effects.push(charge(9600)),
    'other effect': (r) => r.candidate.effects.push({ effect: 'Payments.refund', args: { id: 7, cents: 4800 }, preview: true }),
    'extra effect field': (r) => r.candidate.effects.push({ ...charge(), note: 'customer@example.com' }),
    'candidate program swapped': (r) => (r.candidate.source_digest = r.original.source_digest),
    'original program swapped': (r) => (r.original.source_digest = sha256(patched)),
    'original review changed': (r) => (r.original.wait.args.decision = 'Hold'),
    'original effects dropped': (r) => (r.original.effects = []),
    'committed': (r) => (r.committed = true),
    'unverified': (r) => (r.verified = false),
    'other checkpoint': (r) => (r.digest = 'f'.repeat(64)),
    'extra answers reused': (r) => (r.reused = 2),
    'missing matches': (r) => delete r.matches,
    'false equivalence': (r) => (r.matches = true),
    'two charges': (r) => r.original.effects.push(charge()),
    'charge called reconcile': (r) => r.candidate.effects.push(charge()),
    'reports charge without one': (r) => (r.candidate.wait.args.decision = 'Charge'),
    'wrong stored amount': (r) => (r.candidate.records[0].after.cents++),
    'order still marked unpaid': (r) => (r.candidate.records[0].after.state = 'Pending'),
    'unreported change': (r) => (r.candidate.records[0].after.other = 'secret'),
    'other table': (r) => (r.candidate.records[0].table = 'other'),
    'no stored change': (r) => (r.candidate.records = []),
    'unrelated write': (r) => r.candidate.records.push({table: 'orders', id: 12, version: 1, before: {id: 12}, after: {id: 12, state: 'Paid'}}),
    'missing records': (r) => delete r.candidate.records,
    'missing pending writes': (r) => delete r.candidate.pending_records,
    'order changed before review': (r) => (r.candidate.pending_records = r.candidate.records),
    'unchanged record': (r) => r.candidate.records.push({ table: 'Order', id: 7, version: 1, before: { a: 1 }, after: { a: 1 } }),
    'malformed record': (r) => r.candidate.records.push({ table: '', id: 'x' }),
    'missing side': (r) => delete r.candidate,
  };
  for (const [name, edit] of Object.entries(edits)) {
    await assert.rejects(service(grant, tamper(edit)).run(), (error) => {
      assert.equal(error.reason, 'mismatch', name);
      return true;
    }, name);
  }
  // A host failure is reported without its text.
  const throwing = { inspect: host.inspect, compare() { throw new Error('source line 3: fn decide'); } };
  await assert.rejects(service(grant, throwing).run(), (error) => {
    assert.equal(error.reason, 'mismatch');
    assert.doesNotMatch(error.message, /fn decide/);
    return true;
  });
});

test('a blanket refusal to charge is visible, a request for another amount fails', async () => {
  const grant = assignment({ id: 42, cents: 4800, status: 'Unpaid' });
  const refuse = original.replace('return Decision.Charge\n', 'return Decision.Hold\n');
  assert.notEqual(refuse, original);
  const blanket = await service({ ...grant, candidate: refuse, candidateDigest: sha256(refuse) }).run();
  assert.deepEqual([blanket.candidate.decision, blanket.candidate.chargeCents], ['Hold', 0]);
  const asks = original.replace('await Ledger.lookup(id, order.cents)', 'await Ledger.lookup(id, order.cents + 1)');
  await denied(service({ ...grant, candidate: asks, candidateDigest: sha256(asks) }).run(), 'mismatch');
});

test('a compiled candidate cannot hide a second charge or a changed amount behind the review', async () => {
  const grant = assignment({ id: 42, cents: 4800, status: 'Unpaid' });
  const charge = 'emit Payments.charge(id: id, cents: order.cents)';
  for (const replacement of [charge + '\n        ' + charge, 'orders.update(id, cents: 1)\n        ' + charge]) {
    const candidate = patched.replace(charge, replacement);
    const result = host.compare(grant, candidate);
    assert.equal(result.verified, true);
    assert.equal(result.matches, false);
    await denied(service({ ...grant, candidate, candidateDigest: sha256(candidate) }).run(), 'mismatch');
  }
});

test('excessive nesting produces a diagnostic and the next comparison still works', async () => {
  const grant = assignment();
  const condition = '('.repeat(64) + 'true' + ')'.repeat(64);
  const candidate = original.replace(fault, condition);
  assert.throws(() => host.compare(grant, candidate), /nesting/);
  assert.equal(host.compare(grant, patched).candidate.wait.args.decision, 'Reconcile');
  const { run } = service(n => n === 1 ? { ...grant, candidate, candidateDigest: sha256(candidate) } : grant);
  await denied(run(), 'mismatch');
  assert.equal((await run()).candidate.chargeCents, 0);
});

test('Wasm checks the whole candidate call path without limiting older recordings', () => {
  const grant = assignment();
  const links = ' and true'.repeat(32);
  const grouped = original.replace(fault, '((true' + links + ')' + links + ')' + links);
  assert.throws(() => host.compare(grant, grouped), /Candidate evaluation/);
  let helpers = 'fn test0() -> Bool { return true }\n';
  for (let i = 1; i <= 40; i++) helpers += `fn test${i}() -> Bool { return test${i - 1}() }\n`;
  const long = original.replace('fn decide', helpers + 'fn decide').replace(fault, 'test40()');
  assert.throws(() => host.compare(grant, long), /Candidate evaluation/);

  const historical = original.replace(fault, 'false' + ' or false'.repeat(54));
  const recorded = record(historical, { id: 42, cents: 4800, status: 'Captured' });
  assert.equal(host.compare(recorded, patched).candidate.wait.args.decision, 'Reconcile');
  assert.throws(() => host.compare(grant, historical), /Operator chain/);
  assert.equal(host.compare(grant, patched).candidate.wait.args.decision, 'Reconcile');
});

test('a write before approval is visible even when it leaves the final projection unchanged', async () => {
  const grant = assignment();
  const candidate = patched.replace('let approved = await', 'orders.update(id, state: "Paid")\n    let approved = await');
  const early = host.compare(grant, candidate);
  assert.equal(early.candidate.pending_records[0].after.state, 'Paid');
  assert.deepEqual(early.candidate.records, host.compare(grant, patched).candidate.records);
  await denied(service({ ...grant, candidate, candidateDigest: sha256(candidate) }).run(), 'mismatch');
});

test('operation 9 agrees with a separate start, resume and inspection for each version', () => {
  for (const status of ['Captured', 'Unpaid', 'Unknown']) {
    const observed = { id: 5, cents: 700, status };
    const saved = record(original, observed);
    const comparison = host.compare(saved, patched);
    for (const [name, source] of [['original', original], ['candidate', patched]]) {
      const frame = host.inspect(record(source, observed));
      const result = comparison[name];
      assert.deepEqual(result.wait, frame.wait);
      assert.deepEqual(result.effects, frame.preview.effects);
      assert.equal(result.source_digest, frame.source_digest);
      assert.deepEqual(result.records, [{
        table: 'orders', id: 5, version: 1,
        before: frame.state.orders[5].fields, after: frame.preview.state.orders[5].fields,
      }]);
    }
  }
});
