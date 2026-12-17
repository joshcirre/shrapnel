// The Shrapnel workflow controls diagnosis, retries, test gates and review.
// The host supplies bounded evidence, model answers and independent replays.
import {execFileSync} from 'node:child_process';
import {mkdtempSync, readFileSync} from 'node:fs';
import {join} from 'node:path';
import {isDeepStrictEqual as equal} from 'node:util';
import {compareCheckout, shrapnelIncidentPlugin} from '../../integrations/junior/incident.mjs';
import {shrapnelHost} from '../../integrations/junior/host.mjs';
import {defaultModel, drive, root} from '../local-model.mjs';
import {
  authorize, candidateSource, check, cli, controls, here, inspect, read, recover, sha, testCandidate,
} from './checkout.mjs';

const program = join(here,'junior.shr');
// Pin the reviewed model recording separately from its self-reported digest.
export const exampleDigest = '7ac432a15a88376687c10773022630466c166399802ccd5cdc16f3a5be791033';

function openRecording(dir,manifest) {
  const recording = manifest.review
    ? {file:join(dir,'junior.shrun'),digest:manifest.review.agentDigest}
    : {file:join(here,'review.shrun'),digest:exampleDigest};
  const restored = recover(recording,'--preview');
  check(restored.source_digest === sha(readFileSync(program)) &&
    restored.call.action === 'investigate' && restored.call.args.checkpoint === manifest.digest &&
    restored.wait.effect === 'Review.patch', 'The Junior recording belongs to a different run.');
  return {...recording,answers:restored.answers};
}

function checkRecording(recorded,wait,value) {
  if (!recorded) return;
  const answer = recorded.answers[wait.step-1];
  check(equal(answer?.request,wait) && equal(answer.value,value),
    'The recorded request or evidence changed. No model or service was called.');
}

function loadWasm() {
  const file = process.env.SHRAPNEL_WASM ||
    execFileSync(join(root,'frag'),['host-runtime'],{encoding:'utf8'}).trim();
  return readFileSync(file);
}

// Use the actual installed plugin interface. This pilot has one local, read-only
// thread. The caller cannot choose which event, file or program it can inspect.
async function verifyPlugin(wasm,dir,incident,candidate,checks,original) {
  const thread = 'offline-checkout';
  const plugin = shrapnelIncidentPlugin({
    wasm,
    async authorize(context) {
      if (context.threadId !== thread) return;
      const saved = await authorize(dir,incident);
      return {
        tenant:'local',principal:'reviewer',eventId:saved.eventId,runId:saved.runId,
        checkpoint:read(saved.file),digest:saved.digest,sourceDigest:incident.manifest.sourceDigest,
        candidate,candidateDigest:checks.candidateDigest,
      };
    },
  });
  const {compare} = plugin.hooks.tools();
  const result = await compare.execute(compare.prepareArguments({}),{},{threadId:thread});
  const {eventId,runId,digest} = incident.manifest;
  check(equal(result, {
    eventId,runId,digest,candidateDigest:checks.candidateDigest,reused:1,committed:false,
    original,candidate:checks.captured,
  }), 'The embedded Junior tool disagrees with the native replay.');
  return result;
}

export async function investigate(dir,incident,{live=false,model=defaultModel}={}) {
  const saved = await authorize(dir,incident);
  const evidence = inspect(saved);
  const recording = live ? null : openRecording(dir,incident.manifest);
  const work = mkdtempSync(join(dir,'agent-'));
  const cases = controls(work,saved,evidence);
  const wasm = new WebAssembly.Module(loadWasm());
  const host = shrapnelHost(wasm);
  const db = join(work,'junior.sqlite');
  const app = (...args) => cli('--app',db,...args);
  const start = cli('--app',program,'--db',db,'call','investigate',JSON.stringify({checkpoint:saved.digest}));
  const reply = (wait,value) => {
    checkRecording(recording,wait,value);
    const binding = wait.provider === 'read' ? ['--read',wait.binding] : [];
    return app('resume',1,'--step',wait.step,...binding,JSON.stringify(value));
  };
  check(start.wait.binding === 'incident.inspect/v1', 'Expected a case request.');
  let run = reply(start.wait,evidence);
  const rounds = [];
  let modelCalls = 0;
  let reused = 0;
  while (run.status === 'waiting' && run.wait.provider !== 'approval') {
    const {wait} = run;
    check(wait.step <= 6, 'Unexpected Junior step.');
    if (wait.provider === 'model') {
      if (recording) {
        run = reply(wait,recording.answers[wait.step-1]?.value);
        reused++;
      } else {
        await drive({db,id:1,model,report:()=>{ modelCalls++; }});
        run = app('runs',1);
      }
      continue;
    }
    check(wait.binding === 'incident.compare/v1' && wait.args.checkpoint === saved.digest,
      'Junior requested a different checkout.');
    const edit = run.entry.answers.at(-1).value;
    const condition = edit.condition ?? 'status == Status.' + edit.reconcileWhen;
    const candidate = candidateSource(condition);
    check(candidate === wait.args.candidate, 'The edit changed more than the condition.');
    const {checks,comparisons} = testCandidate(mkdtempSync(join(work,'edit-')),cases,candidate);
    // Compare the complete review, order changes and effects. Also check
    // rejected edits and controls, before showing the results to the model.
    for (const [name,{file,digest}] of Object.entries(cases)) {
      const other = compareCheckout(host,{
        checkpoint:JSON.parse(read(file)), digest, sourceDigest:incident.manifest.sourceDigest,
        candidate, candidateDigest:checks.candidateDigest,
      });
      check(equal(other.result,comparisons[name]) && equal(other.projection.candidate,checks[name]),
        'The native and Wasm comparisons disagree.');
    }
    run = reply(wait,checks);
    const failure = run.wait?.effect === 'Model.revise' ? run.wait.args.failure : null;
    rounds.push({condition,checks,failure,changes:comparisons.captured.candidate.records});
  }

  check(run.wait?.effect === 'Review.patch' && rounds.length > 0,
    'Junior did not produce a verified patch. No change was approved.');
  const {condition,checks} = rounds.at(-1);
  const candidate = candidateSource(condition);
  check(run.wait.args.checkpoint === saved.digest && run.wait.args.candidateDigest === checks.candidateDigest &&
    run.wait.args.after === condition && !condition.includes('attempts'),
    'The patch must depend on the ledger alone and match the verified review.');
  const agent = sealReview(work,app,candidate,recording);
  const review = {agentDigest:agent.digest,candidateDigest:checks.candidateDigest};
  if (!live && incident.manifest.review) {
    check(equal(review,incident.manifest.review), 'The review changed since it was saved.');
  }
  const tool = await verifyPlugin(wasm,dir,incident,candidate,checks,evidence.original);
  check(equal(inspect(saved),evidence), 'Original checkout no longer matches.');
  return {
    agent, candidate, review,
    report:{
      ...tool, status:'awaiting_review', agentDigest:agent.digest, sourceDigest:incident.manifest.sourceDigest,
      modelCalls, reusedModelReplies:reused, before:evidence.condition, after:condition, rounds,
    },
  };
}

// Save and reopen the independent agent checkpoint. Projecting an approval
// describes a draft, but neither this program nor the tool can accept it.
function sealReview(work,app,source,recording) {
  const file = join(work,'junior.shrun');
  const {digest} = app('save-run',1,'--out',file);
  check(!recording || digest === recording.digest,'The regenerated Junior run differs.');
  const frame = recover({file,digest},'--preview');
  check(frame.wait.effect === 'Review.patch' && !frame.committed &&
    equal(frame.preview.effects,[{effect:'Draft.keep',preview:true,args:{source}}]),
    'The proposed patch changed after recovery.');
  return {file,digest};
}
