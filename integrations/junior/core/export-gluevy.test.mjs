import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const exporter = fileURLToPath(new URL('./export-gluevy.sh', import.meta.url));

test('Junior builds require a single Gluevy origin and a locally available pin', t => {
  const cwd = mkdtempSync(join(tmpdir(), 'junior-source-'));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  const env = { HOME: cwd, PATH: process.env.PATH, GIT_CONFIG_NOSYSTEM: '1', GIT_ALLOW_PROTOCOL: '' };
  const git = (...args) => execFileSync('git', args, { cwd, env });
  function refuses(reason) {
    const result = spawnSync('bash', [exporter, cwd], { env, encoding: 'utf8' });
    assert.equal(result.status, 2, result.stderr);
    assert.equal(result.stdout, '');
    assert.match(result.stderr, reason);
  }

  git('init', '--quiet');
  refuses(/local gluevy\/junior clone/);
  git('remote', 'add', 'origin', 'https://github.com/other/junior.git');
  git('remote', 'add', 'upstream', 'https://github.com/gluevy/junior.git');
  refuses(/Refusing this source/);
  for (const origin of [
    'https://github.com/gluevy/junior.git',
    'git@github.com:gluevy/junior',
    'ssh://git@github.com/gluevy/junior.git',
  ]) {
    git('remote', 'set-url', 'origin', origin);
    refuses(/needs commit [a-f0-9]{40}/);
  }
  git('remote', 'set-url', '--add', 'origin', 'https://github.com/other/junior.git');
  refuses(/Refusing this source/);
});
