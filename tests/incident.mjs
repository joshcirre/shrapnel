// Install the Junior and Sentry dependencies and build Frag first. The test
// uses local fixtures and needs no live credentials or shared database.
import assert from 'node:assert/strict';
import {execFileSync, spawnSync} from 'node:child_process';
import {
  copyFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync,
  statSync, symlinkSync, unlinkSync, writeFileSync,
} from 'node:fs';
import {tmpdir} from 'node:os';
import {dirname, join} from 'node:path';
import {after, before, test} from 'node:test';
import {bin,root} from './host.mjs';
import {candidateSource, checkout, originalCondition, sha} from '../examples/incident/checkout.mjs';
import {exampleDigest} from '../examples/incident/agent.mjs';
import {shrapnelHost} from '../integrations/junior/host.mjs';
import {shrapnelIncidentPlugin} from '../integrations/junior/incident.mjs';
import {resolveCheckpoint} from '../integrations/sentry/index.mjs';

const dir = mkdtempSync(join(tmpdir(),'shrapnel-incident-test-'));
const capture = join(dir,'original capture');
const review = join(dir,'pending review');
const wasm = process.env.SHRAPNEL_WASM || execFileSync(join(root,'frag'),['host-runtime'],{encoding:'utf8'}).trim();
const host = shrapnelHost(readFileSync(wasm));
const read = (path,file) => readFileSync(join(path,file));
const json = (path,file) => JSON.parse(read(path,file));
const pathHashes = path => Object.fromEntries(readdirSync(path).map(file => [file,sha(read(path,file))]));
const env = {
  TMPDIR:dir, PATH:dirname(process.execPath), HOME:dir,
  SHRAPNEL_BIN:bin, SHRAPNEL_WASM:wasm, SENTRY_DSN:'https://secret@unreachable.invalid/1',
};
function invoke(base,args) {
  return spawnSync(process.execPath,[join(base,'examples/junior.mjs'),'incident','--json',...args],
    {encoding:'utf8',env,cwd:dir,timeout:15000});
}
function success(base,...args) {
  const run = invoke(base,args);
  assert.ifError(run.error);
  assert.equal(run.status,0,run.stderr);
  return JSON.parse(run.stdout);
}
function reject(args,reason) {
  const run = invoke(root,args);
  assert.ifError(run.error);
  assert.equal(run.status,1,run.stderr);
  assert.equal(run.stdout,'');
  assert.match(run.stderr,reason);
  assert.doesNotMatch(run.stderr,/FAKE_PRIVATE_DATA|secret@/);
}
const open = (path,pin) => ['--open',path,'--expect-digest',pin];
let captured, result, native, agent;
before(() => {
  captured = success(root,'--capture','--out',capture);
  assert.deepEqual(readdirSync(dir),['original capture']);
  const original = pathHashes(capture);
  result = success(root,...open(capture,captured.caseDigest),'--out',review);
  assert.deepEqual(pathHashes(capture),original);
  native = {checkpoint:json(review,'checkout.shrun'),digest:result.digest};
  agent = {checkpoint:json(review,'junior.shrun'),digest:result.agentDigest};
});
after(() => rmSync(dir,{recursive:true,force:true}));

test('a local SDK event resolves after loss of the worker and its database', () => {
  assert.deepEqual(readdirSync(capture).sort(),['case.json','checkout.shrun','event.json']);
  assert.equal(captured.status,'captured');
  assert.equal(captured.caseDigest,sha(read(capture,'case.json')));
  assert.deepEqual(json(capture,'event.json'),{
    event_id:captured.eventId,level:'error',tags:{'shrapnel.run':captured.runId},
  });
  assert.match(captured.eventId,/^[a-f0-9]{32}$/);
  assert.match(captured.runId,/^[a-f0-9]{32}$/);
  assert.equal(result.eventId,captured.eventId);
  assert.equal(result.runId,captured.runId);
  assert.equal(result.digest,captured.digest);
  const frame = host.inspect(native);
  assert.equal(frame.origin.checkpoint,2);
  assert.deepEqual(frame.state.orders[42],{version:2,fields:{id:42,cents:4800,state:'Timed out',attempts:1}});
  assert.equal(frame.wait.effect,'Review.retry');
  assert.equal(frame.answers[0].request.binding,'ledger.lookup/v1');
  assert.deepEqual(frame.answers[0].value,{id:42,cents:4800,status:'Captured'});
  assert.equal(frame.committed,false);
  assert.equal(frame.preview.effects[0].args.cents,4800);
  assert.throws(() => host.resume(native,frame.wait,true),/only answer/);
});

test('the real agent rejected its first edit and the verified patch remains a draft', () => {
  const frame = host.inspect(agent);
  assert.equal(result.status,'awaiting_review');
  assert.equal(result.committed,false);
  assert.equal(result.agentDigest,exampleDigest);
  assert.equal(result.modelCalls,0);
  assert.equal(result.reusedModelReplies,3);
  assert.equal(result.reused,1);
  assert.deepEqual(frame.answers.map(a => a.request.effect),[
    'Case.inspect','Model.diagnose','Model.fix','Tests.compare','Model.revise','Tests.compare',
  ]);
  assert.equal(frame.wait.effect,'Review.patch');
  assert.equal(frame.wait.args.checkpoint,result.digest);
  assert.equal(frame.wait.args.candidateDigest,result.candidateDigest);
  assert.throws(() => host.resume(agent,frame.wait,true),/only answer/);
  const proposed = read(review,'candidate.shr').toString();
  assert.equal(proposed,checkout.replace(originalCondition,'status == Status.Captured'));
  assert.equal(result.sourceDigest,sha(checkout));
  assert.equal(result.candidateDigest,sha(proposed));
  assert.deepEqual(frame.preview.effects,[{effect:'Draft.keep',preview:true,args:{source:proposed}}]);
  const [first,second] = result.rounds;
  assert.match(first.failure,/second timeout/);
  assert.equal(first.checks.later.chargeCents,4800);
  assert.equal(second.failure,null);
  assert.deepEqual([result.original.chargeCents,result.candidate.chargeCents],[4800,0]);
  assert.deepEqual(second.checks.captured,result.candidate);
  for (const [name,decision,amount] of [
    ['captured','Reconcile',0],['unpaid','Charge',4800],['unknown','Hold',0],['later','Reconcile',0],
  ]) {
    const value = second.checks[name];
    assert.deepEqual([value.id,value.cents,value.decision,value.chargeCents],[42,4800,decision,amount]);
  }
  assert.equal(second.changes[0].after.state,'Paid');
  assert.equal(result.caseDigest,sha(read(review,'case.json')));
  const {directory,caseDigest,...saved} = result;
  assert.deepEqual(json(review,'report.json'),saved);
  const html = read(review,'review.html').toString();
  assert.match(html,/\$48 extra/);
  assert.match(html,/\$0 extra/);
  assert.doesNotMatch(html,/<(?:script|form|button|iframe)\b|https?:|FAKE_PRIVATE_DATA/i);
  assert.equal(statSync(review).mode & 0o777,0o700);
  for (const file of readdirSync(review)) assert.equal(statSync(join(review,file)).mode & 0o777,0o600);
});

test('Shrapnel itself blocks stale, wrong and incomplete decisions before review', () => {
  const {answers} = host.inspect(agent);
  const repeat = through => host.inspect(agent,through).wait;
  const answer = (through,value) => host.resume(agent,repeat(through),value,through);
  assert.throws(() => answer(2,{condition:originalCondition}),/NoEdit/);
  for (const [key,overrides] of [
    ['unpaid',{decision:'Hold',chargeCents:0}],
    ['unknown',{decision:'Charge',chargeCents:4800}],
    ['later',{decision:'Charge',chargeCents:4800}],
    ['captured',{id:7}],['captured',{cents:1}],
  ]) {
    const wrong = structuredClone(answers[5].value);
    Object.assign(wrong[key],overrides);
    assert.throws(() => answer(5,wrong),/FailedChecks/);
  }
  const seen = host.inspect(native,0).wait;
  for (const change of [{id:41},{cents:49}]) {
    assert.throws(() => host.resume(native,seen,{...seen.args,status:'Captured',...change},0),/WrongReceipt/);
  }
  for (const unsafe of ['emit Payments.charge()', 'status\n}', 'load("file")', 'a'.repeat(121)]) {
    assert.throws(() => candidateSource(unsafe),/checkout condition/);
  }
});

test('compare can also replay the agent, including model answers, only for the exact questions', () => {
  const path = join(root,'examples/incident/junior.shr');
  const source = readFileSync(path,'utf8');
  const result = host.compare(agent,source);
  assert.equal(result.reused,6);
  assert.equal(result.matches,true);
  assert.equal(result.original.wait.effect,'Review.patch');
  assert.equal(result.original.effects[0].effect,'Draft.keep');
  assert.equal(result.committed,false);
  assert.deepEqual(JSON.parse(execFileSync(bin,[
    'recover',join(review,'junior.shrun'),'--expect-digest',result.digest,'--compare',path,
  ],{env})),result);
  const prompt = source.replace('A charge was captured','A charge was declined');
  assert.notEqual(source,prompt);
  assert.throws(() => host.compare(agent,prompt),/model instruction/);
  const args = source.replace('incident.attempts, order','incident.attempts + 1, order');
  assert.notEqual(source,args);
  assert.throws(() => host.compare(agent,args),/Divergent replay/);
});

test('actual checkpoint bytes pass from Sentry to the plugin with separate file and payload pins', async () => {
  const event = json(review,'event.json');
  const checkpoint = read(review,'checkout.shrun');
  const fileDigest = sha(checkpoint);
  assert.notEqual(fileDigest,result.digest);
  let allowed = true;
  const lookup = async ref => {
    assert.deepEqual(ref,{eventId:captured.eventId,runId:captured.runId});
    return allowed ? {...ref,checkpoint,fileDigest,digest:captured.digest} : null;
  };
  const plugin = shrapnelIncidentPlugin({
    wasm:readFileSync(wasm),
    async authorize(ctx) {
      if (ctx.threadId !== 'order') return;
      return {
        ...await resolveCheckpoint(event,lookup), tenant:'pilot',principal:'engineer',
        sourceDigest:result.sourceDigest,candidate:read(review,'candidate.shr').toString(),
        candidateDigest:result.candidateDigest,
      };
    },
  });
  const {compare} = plugin.hooks.tools();
  const run = threadId => compare.execute(compare.prepareArguments({}),{},{threadId});
  assert.deepEqual((await run('order')).candidate,result.candidate);
  await assert.rejects(run('elsewhere'),/authorized/);
  allowed = false;
  await assert.rejects(run('order'),/authorized/);
});

test('a clean process needs neither the seed, a machine-specific database nor the bundled recording', () => {
  const copy = join(dir,'new host');
  mkdirSync(join(copy,'examples/incident'),{recursive:true});
  for (const file of ['junior.mjs','local-model.mjs','incident/checkout.shr','incident/junior.shr',
    'incident/run.mjs','incident/agent.mjs','incident/checkout.mjs','incident/review.shr',
    'incident/review.css','incident/review.mjs']) {
    copyFileSync(join(root,'examples',file),join(copy,'examples',file));
  }
  symlinkSync(join(root,'integrations'),join(copy,'integrations'));
  const original = pathHashes(review);
  const out = join(dir,'reopened');
  const replay = success(copy,...open(review,result.caseDigest),'--out',out);
  assert.deepEqual({...replay,directory:review},result);
  assert.deepEqual(pathHashes(out),original);
  assert.deepEqual(pathHashes(review),original);
  assert.equal(host.inspect(native).wait.args.decision,'Charge');
});

test('a changed or untrusted case fails without publishing partial output or contacting a model', () => {
  const out = join(dir,'must not appear');
  const path = join(dir,'copy');
  cpSync(review,path,{recursive:true});
  const attempt = () => [...open(path,result.caseDigest),'--out',out];
  for (const [file,expected] of [
    ['event.json',/metadata/],['case.json',/trusted digest/],
    ['checkout.shrun',/verify/],['junior.shrun',/verify/],
    ['candidate.shr',/Stale candidate/],['report.json',/report has changed/],['review.html',/report has changed/],
  ]) {
    writeFileSync(join(path,file),'FAKE_PRIVATE_DATA');
    reject(attempt(),expected);
    assert.equal(existsSync(out),false);
    copyFileSync(join(review,file),join(path,file));
  }
  const forged = json(path,'event.json');
  forged.tags['shrapnel.run'] = '0'.repeat(32);
  writeFileSync(join(path,'event.json'),JSON.stringify(forged));
  reject(attempt(),/does not match/);
  copyFileSync(join(review,'event.json'),join(path,'event.json'));
  unlinkSync(join(path,'checkout.shrun'));
  symlinkSync(join(review,'checkout.shrun'),join(path,'checkout.shrun'));
  reject(attempt(),/ELOOP|symbolic link/i);
  reject(open(review,'a'.repeat(64)),/trusted digest/);
  reject([...open(review,result.caseDigest),'--live'],/fresh capture/);
  reject(['--out',review],/new output/);
  for (const flags of [
    ['--capture'],['--open',review],['--expect-digest',result.digest],['--model','file'],
    ['--capture','--out',out,'--live'],['--open',review,'--expect-digest','bad'],
  ]) reject(flags,/--capture/);
  assert.equal(existsSync(out),false);
});
