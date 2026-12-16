// Runs only inside the isolated public Junior 0.351.0 test fixture.
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, expect, it, vi } from 'vitest';
import { http, HttpResponse } from 'msw';
import { githubPlugin } from '@sentry/junior-github';
import { stubGitHubAppEnv } from '../../fixtures/github-pull-request';
import { mswServer } from '../../msw/server';
import { defineJuniorPlugin, type ToolRegistrationHookContext } from '@sentry/junior-plugin-api';
import { calls, executeTool, toolResults } from '../../fixtures/agent-teams';
import { LOST_WORKER } from '../../fixtures/ai-gateway';
import { createEngineFixture } from '../../fixtures/engine';
import { checkService, shrapnelCheckPlugin, type CheckOptions } from './shrapnel/check-plugin.mjs';

afterEach(() => {
  vi.unstubAllEnvs();
});

const THREAD = '1712345.000100';
const REPLY = 'The timer failed. Compare with its parent before changing it.';

it(
  'recovers a Shrapnel check on core, then tries another plan without fresh reads',
  { timeout: 90000 },
  async () => {
    stubGitHubAppEnv();
    const target = { repository: 'example/timers', revision: 'a'.repeat(40), run: 72 };
    const check = {
      id: 72,
      head_sha: target.revision,
      status: 'completed',
      conclusion: 'failure',
      name: 'timer',
      completed_at: '2026-01-01T00:00:00Z',
      app: { id: 20 },
      check_suite: { id: 11 },
      output: { annotations_count: 1, summary: 'private diagnostic' },
    };
    const requests: string[] = [];
    const threads: string[] = [];
    const api = 'https://api.github.com/repos/example/timers';
    const authorized: boolean[] = [];
    mswServer.use(
      http.get(api + '/*', ({ request }) => {
        const path = new URL(request.url).pathname;
        authorized.push(request.headers.has('authorization'));
        requests.push(path);
        if (path.endsWith('/check-runs/72')) return HttpResponse.json(check);
        if (path.includes('/commits/'))
          return HttpResponse.json({ total_count: 1, check_runs: [check] });
        if (path.endsWith('/annotations'))
          return HttpResponse.json([
            {
              path: 'test/timer.ts',
              start_line: 108,
              annotation_level: 'failure',
              message: 'secret log',
            },
          ]);
        return new HttpResponse(null, { status: 404 });
      })
    );
    let actor: ToolRegistrationHookContext | undefined;
    const options: CheckOptions = {
      wasm: readFileSync(process.env['SHRAPNEL_WASM']!),
      source: readFileSync(process.env['SHRAPNEL_SOURCE']!, 'utf8'),
      authorize: async (ctx) => {
        if (!ctx.threadId) return undefined;
        actor = ctx;
        threads.push(ctx.threadId);
        return { tenant: 'fixture', principal: 'operator', target };
      },
    };
    const plugin = shrapnelCheckPlugin(options);
    const executed: string[] = [];
    const audit = defineJuniorPlugin({
      manifest: { name: 'audit-test', displayName: 'Audit', description: 'Track executed tools.' },
      hooks: {
        afterToolExecute: async ({ tool }) => {
          executed.push(tool.name);
        },
      },
    });
    const fixture = await createEngineFixture({
      engine: 'core',
      plugins: [githubPlugin({ appPermissions: { checks: 'read' } }), plugin, audit],
    });
    fixture.model.replyObject('Pick one test to narrow down the failure', { experiment: 'TraceTiming' });
    fixture.model.reply(
      calls(executeTool('shrapnelCheck_investigate', () => ({}))),
      LOST_WORKER,
      calls(executeTool('shrapnelCheck_replay', () => ({ instead: 'CompareParent' }))),
      REPLY
    );
    await fixture.mention({
      text: 'Investigate the assigned check. Compare another plan. Do not apply it.',
      ts: THREAD,
    });
    await fixture.drain();
    expect(fixture.slackPosts(THREAD)).toEqual([]);
    expect(requests).toHaveLength(3);
    await fixture.advanceTime(601);
    await fixture.heartbeat();
    await fixture.drain();
    // toolResults reads the last message of a prompt. The second tool's
    // result contains the original decision and the independent alternative.
    const prompts = fixture.model.agentPrompts();
    const results = toolResults(prompts.at(-1));
    expect(results).toHaveLength(1);
    expect(JSON.parse(results[0]!)).toMatchObject({
      status: 'awaiting_review',
      reused: 2,
      original: { experiment: 'TraceTiming' },
      review: { experiment: 'CompareParent', location: 'test/timer.ts:108' },
    });
    expect(prompts.flatMap(toolResults).join(' ')).not.toMatch(
      /secret log|private diagnostic|shrapnel.checkpoint/
    );
    expect(executed.filter((name) => name.startsWith('shrapnelCheck_'))).toEqual([
      'shrapnelCheck_investigate',
      'shrapnelCheck_replay',
    ]);
    expect(requests).toHaveLength(3);
    expect(authorized).toEqual([true, true, true]);
    expect(threads).toHaveLength(2);
    expect(new Set(threads).size).toBe(1);
    expect(fixture.slackPosts(THREAD)).toEqual([REPLY]);
    expect(fixture.sandbox.created()).toBe(0);
    expect(fixture.sandbox.resumed()).toBe(0);

    // An authorized application export must be consumable by the native
    // CLI with no access to Junior, credentials, model or the Wasm process.
    const saved = await checkService(options).checkpoint(actor!);
    expect(saved).toBeDefined();
    const dir = mkdtempSync(join(tmpdir(), 'junior-export-'));
    try {
      const path = join(dir, 'original.shrun');
      writeFileSync(path, JSON.stringify(saved!.checkpoint), { mode: 0o600 });
      const recovered = JSON.parse(
        execFileSync(
          process.env['SHRAPNEL_BIN']!,
          ['recover', path, '--expect-digest', saved!.digest, '--preview'],
          { encoding: 'utf8', cwd: dir, env: { PATH: '' } }
        )
      );
      expect(recovered).toMatchObject({
        verified: true,
        committed: false,
        reused: 3,
        wait: {
          provider: 'approval',
          args: { experiment: 'TraceTiming', location: 'test/timer.ts:108' },
        },
      });
      expect(JSON.stringify(recovered)).not.toMatch(/secret log|private diagnostic|installation-token/);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  }
);
