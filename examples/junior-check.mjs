// CLI transport for apps/junior-check.shr. Replay never enters the GitHub adapter.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { closeSync, mkdirSync, mkdtempSync, openSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { checkTarget, readGitHub } from '../integrations/junior/github-check.mjs';
import { binary, defaultModel, drive, root } from './local-model.mjs';

const app = join(root, 'apps/junior-check.shr');
const demo = join(root, 'examples/junior-check/review.shrun');
const pin = '2c545a36d027ca8dea5f531c514742ef7c80025a782d800ace5da315e1e792c9';
const help = `Usage:
  ./junior check --demo
  ./junior check --demo --try CompareParent
  ./junior check --github OWNER/REPO --run CHECK_RUN_ID --sha FULL_SHA --db NEW.sqlite --save NEW.shrun
  ./junior check --open FILE.shrun --expect-digest SHA256 [--try Isolate]

Only --github reads GitHub. It uses gh with your current github.com account.
A new investigation uses local Qwen by default. Use --model FILE or --port PORT
to run another local model. Use --try Isolate, TraceTiming or CompareParent
to supply a choice yourself. Reopening without a choice or model is offline.
--db and --save must be fresh files. With --github, --checkpoints NEW_DIR
saves each pending step. Checkpoints contain unencrypted evidence.
--json prints a machine-readable report.`;

function cli(args, input) {
  return JSON.parse(
    execFileSync(binary, args, {
      cwd: root,
      encoding: 'utf8',
      input,
      stdio: ['pipe', 'pipe', 'inherit'],
      maxBuffer: 8 * 1024 * 1024,
    })
  );
}

function github(path) {
  try {
    return JSON.parse(
      execFileSync('gh', ['api', '--hostname', 'github.com', '--method', 'GET', path], {
        encoding: 'utf8',
        timeout: 30000,
        maxBuffer: 8 * 1024 * 1024,
        stdio: ['ignore', 'pipe', 'pipe'],
      })
    );
  } catch {
    throw new Error(
      'Could not read this check. Verify the run ID, repository and gh access to github.com.'
    );
  }
}

function requireStep(step, provider, effect) {
  if (step?.provider !== provider || step.effect !== effect) {
    throw new Error('Expected ' + effect + '. Check the failed run and the revision.');
  }
}

function print(report) {
  const { review, previous, calls, reused } = report;
  const { target } = review;
  const visible = (text) => text.replace(/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/gu, '�');
  console.log(
    visible(target.repository + ' @ ' + target.revision.slice(0, 12) + ' · check #' + target.run)
  );
  console.log((review.outcome === 'timed_out' ? 'Timed out   ' : 'Failed   ') + visible(review.name));
  for (const { path, line } of report.locations.slice(0, 3))
    console.log('  ' + visible(path) + ':' + line);
  if (!report.locations.length) console.log(visible(review.location));
  if (report.locations.length > 3)
    console.log('  and ' + (report.locations.length - 3) + ' more locations');
  console.log(visible(review.comparison));
  if (review.limited) console.log('The recorded page covers only part of the results.');
  if (previous) console.log('\nOriginal   ' + visible(previous.next));
  const label = previous?.experiment === review.experiment ? 'Same plan  ' : 'Alternate  ';
  console.log((previous ? label : '\nNext test  ') + visible(review.next));
  if (reused.reads)
    console.log('\nReused the saved GitHub evidence' + (reused.plans ? ' and plan.' : '.'));
  console.log(calls.github + ' GitHub requests · ' + calls.model + ' model calls · waiting for review');
  if (report.saved)
    console.log('Saved ' + JSON.stringify(report.saved.out) + '\nSHA-256 ' + report.saved.digest);
}

export async function check(args) {
  process.umask(0o077);
  const strings = [
    'github',
    'run',
    'sha',
    'open',
    'expect-digest',
    'try',
    'db',
    'save',
    'model',
    'port',
    'checkpoints',
  ];
  const { values: v } = parseArgs({
    args,
    options: {
      ...Object.fromEntries(strings.map((k) => [k, { type: 'string' }])),
      demo: { type: 'boolean' },
      json: { type: 'boolean' },
      help: { type: 'boolean', short: 'h' },
    },
  });
  if (v.help) return console.log(help);
  const live = Boolean(v.github);
  const choice = v.try;
  const inference = Boolean(v.port || v.model);
  const branch = Boolean(choice || inference);
  if (
    [live, v.open, v.demo].filter(Boolean).length !== 1 ||
    strings.some((k) => v[k] === '') ||
    (live ? !v.db || !v.run || !v.sha : v.run || v.sha || v.checkpoints) ||
    (v.open ? !/^[a-f0-9]{64}$/.test(v['expect-digest']) : v['expect-digest']) ||
    (choice && (inference || !['Isolate', 'TraceTiming', 'CompareParent'].includes(choice))) ||
    (v.port && (v.model || !/^\d+$/.test(v.port) || +v.port < 1 || +v.port > 65535)) ||
    (v.run && !/^[1-9]\d*$/.test(v.run)) ||
    (v.db && !v.db.endsWith('.sqlite')) ||
    (v.save && !v.save.endsWith('.shrun'))
  ) {
    throw new Error(help);
  }
  const tmp = v.db ? undefined : mkdtempSync(join(tmpdir(), 'junior-check-'));
  const db = v.db ? resolve(v.db) : join(tmp, 'review.sqlite');
  const saved = (...rest) => cli(['--app', db, ...rest]);
  const calls = { github: 0, model: 0 };
  const reused = { reads: 0, plans: 0 };
  let previous;
  const checkpoint = (step) => {
    if (!v.checkpoints) return;
    const path = resolve(v.checkpoints, 'step-' + String(step).padStart(3, '0') + '.shrun');
    const { digest } = saved('save-run', '1', '--out', path);
    console.error('Step ' + step + ' SHA-256 ' + digest);
  };
  try {
    mkdirSync(dirname(db), { recursive: true });
    if (live) {
      const target = checkTarget({ repository: v.github, revision: v.sha, run: +v.run });
      if (v.checkpoints) mkdirSync(resolve(v.checkpoints), { mode: 0o700 });
      closeSync(openSync(db, 'wx', 0o600));
      let run = cli(['--app', app, '--db', db, 'call', 'investigate', JSON.stringify({ target })]);
      for (const effect of ['GitHub.check', 'GitHub.evidence']) {
        requireStep(run.wait, 'read', effect);
        checkpoint(run.wait.step);
        const value = await readGitHub(
          (path) => {
            calls.github++;
            return github(path);
          },
          target,
          run.wait
        );
        const { step, binding } = run.wait;
        run = cli(
          ['--app', db, 'resume', '1', '--step', String(step), '--read', binding, '-'],
          JSON.stringify(value)
        );
        if (run.failure) throw new Error('Investigation stopped. ' + run.failure);
      }
      requireStep(run.wait, 'model', 'Model.plan');
      checkpoint(run.wait.step);
    } else {
      const recover = [
        'recover',
        v.demo ? demo : resolve(v.open),
        '--expect-digest',
        v.demo ? pin : v['expect-digest'],
      ];
      const original = cli([...recover, '--preview']);
      const trusted = createHash('sha256').update(readFileSync(app)).digest('hex');
      if (
        original.source_digest !== trusted ||
        original.action !== 'investigate' ||
        original.available < 2 ||
        original.available > 3
      ) {
        throw new Error(
          'Use a Junior check from this version with both reads saved. For other versions use frag recover.'
        );
      }
      if (!branch && original.available === 2) {
        throw new Error(
          'Both reads are saved. Choose --try, --model or --port to finish the plan. Use frag recover to inspect it offline.'
        );
      }
      if (original.available === 3 && branch) previous = original.wait.args;
      const restored = cli([...recover, ...(branch ? ['--through', '2'] : []), '--out', db]);
      reused.reads = 2;
      reused.plans = restored.reused - 2;
    }
    if (live || branch) {
      const pending = saved('runs', '1');
      requireStep(pending.wait, 'model', 'Model.plan');
      if (choice) {
        saved(
          'resume',
          '1',
          '--step',
          String(pending.wait.step),
          JSON.stringify({ experiment: choice })
        );
      } else {
        try {
          const stop = await drive({
            db,
            id: 1,
            port: v.port ? +v.port : undefined,
            model: v.model ? resolve(v.model) : defaultModel,
            report: () => calls.model++,
          });
          if (stop?.reason !== 'approval') throw new Error('The model stopped before review.');
        } catch (err) {
          if (v.db)
            console.error(
              'Both reads are saved. Use ./junior continue 1 --db with ' + JSON.stringify(db) + '.'
            );
          throw err;
        }
      }
    }
    const { run } = saved('replay', '1');
    requireStep(run.wait, 'approval', 'Review.plan');
    checkpoint(run.wait.step);
    const report = {
      review: run.wait.args,
      previous,
      calls,
      reused,
      committed: false,
      locations: run.entry.answers[1].value.locations,
      choice: choice ? 'supplied' : calls.model ? 'local-model' : 'recorded',
    };
    if (v.save) report.saved = saved('save-run', '1', '--out', resolve(v.save));
    if (v.json) console.log(JSON.stringify(report));
    else print(report);
  } finally {
    if (tmp) rmSync(tmp, { recursive: true, force: true });
  }
}
