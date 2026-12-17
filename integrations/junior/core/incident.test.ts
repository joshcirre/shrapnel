// Copied into the pinned, unmodified Junior engine by verify-core.sh.
// The Slack and model providers here are Junior's in-process test fixtures.
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, it } from 'vitest';
import { calls, executeTool, toolResults } from '../../fixtures/agent-teams';
import { LOST_WORKER } from '../../fixtures/ai-gateway';
import { createEngineFixture } from '../../fixtures/engine';
import { shrapnelIncidentPlugin } from './shrapnel/incident.mjs';
import { resolveCheckpoint } from './shrapnel/sentry/index.mjs';

const THREAD = '1712345.000100';
const REPLY = 'The receipt shows $48 was paid. The proposed fix would request $0 more.';
const read = (name: string) => readFileSync(join(process.env['SHRAPNEL_INCIDENT']!, name));
const hash = (bytes: Buffer) => createHash('sha256').update(bytes).digest('hex');

async function incidentFixture() {
  const bytes = read('case.json');
  expect(hash(bytes)).toBe(process.env['SHRAPNEL_CASE_DIGEST']);
  const assignment = JSON.parse(bytes.toString());
  const event = JSON.parse(read('event.json').toString());
  const threads: string[] = [];
  let revoked = false;
  const plugin = shrapnelIncidentPlugin({
    wasm: readFileSync(process.env['SHRAPNEL_WASM']!),
    async authorize(ctx) {
      if (!ctx.threadId) return;
      threads.push(ctx.threadId);
      const saved = await resolveCheckpoint(event, async ({eventId,runId}) => {
        if (revoked || eventId !== assignment.eventId || runId !== assignment.runId) return null;
        return {eventId,runId,checkpoint:'checkout.shrun',digest:assignment.digest};
      });
      return {
        ...saved, tenant:'fixture', principal:'reviewer',
        checkpoint:typeof saved.checkpoint === 'string' ? read(saved.checkpoint) : saved.checkpoint,
        sourceDigest:assignment.sourceDigest,
        candidate:read('candidate.shr').toString(),
        candidateDigest:assignment.review.candidateDigest,
      };
    },
  });
  const fixture = await createEngineFixture({engine:'core',plugins:[plugin]});
  return {fixture, assignment, threads, revoke: () => { revoked = true; }};
}

it('preserves a verified checkout comparison across worker loss on core', { timeout: 90000 }, async () => {
  const {fixture, assignment, threads} = await incidentFixture();
  fixture.model.reply(
    calls(executeTool('shrapnelIncident_compare', () => ({}))),
    LOST_WORKER,
    REPLY
  );
  await fixture.mention({text:'Would the proposed checkout retry charge this order again?',ts:THREAD});
  await fixture.drain();
  expect(fixture.slackPosts(THREAD)).toEqual([]);
  await fixture.advanceTime(601);
  await fixture.heartbeat();
  await fixture.drain();
  const prompts = fixture.model.agentPrompts();
  const results = toolResults(prompts.at(-1));
  expect(results).toHaveLength(1);
  expect(JSON.parse(results[0]!)).toEqual({
    eventId:assignment.eventId, runId:assignment.runId, digest:assignment.digest,
    candidateDigest:assignment.review.candidateDigest, committed:false, reused:1,
    original:{id:42,cents:4800,status:'Captured',decision:'Charge',chargeCents:4800},
    candidate:{id:42,cents:4800,status:'Captured',decision:'Reconcile',chargeCents:0},
  });
  expect(prompts.flatMap(toolResults).join(' ')).not.toMatch(/workspace Checkout|ledger\.lookup|\.shrun|Paid|orders/);
  expect(threads).toHaveLength(1);
  expect(fixture.slackPosts(THREAD)).toEqual([REPLY]);
  expect(fixture.sandbox.created()).toBe(0);
  expect(fixture.sandbox.resumed()).toBe(0);
});

it('denies a new comparison after access is revoked', {timeout: 90000}, async () => {
  const {fixture, assignment, threads, revoke} = await incidentFixture();
  revoke();
  fixture.model.reply(
    calls(executeTool('shrapnelIncident_compare', () => ({}))),
    'I cannot access that incident.'
  );
  await fixture.mention({text:'Compare the assigned checkout.',ts:THREAD});
  await fixture.drain();
  const results = toolResults(fixture.model.agentPrompts().at(-1));
  expect(threads).toHaveLength(1);
  expect(results).toHaveLength(1);
  expect(results[0]).toContain('no authorized incident');
  expect(results[0]).not.toContain(assignment.eventId);
  expect(results[0]).not.toContain(assignment.digest);
  expect(results[0]).not.toContain('chargeCents');
  expect(fixture.slackPosts(THREAD)).toEqual(['I cannot access that incident.']);
  expect(fixture.sandbox.created()).toBe(0);
});
