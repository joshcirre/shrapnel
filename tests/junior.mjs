// Exercise the real CLI and HTTP transport. No model download or provider
// credentials are needed for this deterministic test.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {createServer} from 'node:http';
import {execFile,spawn} from 'node:child_process';
import {createInterface} from 'node:readline';
import {promisify} from 'node:util';
import {once} from 'node:events';
import {mkdtemp,readFile,rm,stat,writeFile} from 'node:fs/promises';
import {dirname,join,resolve} from 'node:path';
import {tmpdir} from 'node:os';
import {projectTrace} from '../examples/junior-trace.mjs';

const exec = promisify(execFile);
const bin = resolve('target/debug/shrapnel');
const covered = {needs_deployment:false,needs_ownership:false,needs_timing:false};

test('a killed driver leaves a separate checkpoint and resumes only the unanswered request',
  {timeout:15000},async t=>{
  const dir=await mkdtemp(join(tmpdir(),'shrapnel-loss-'));
  t.after(()=>rm(dir,{recursive:true,force:true}));
  const saved=join(dir,'saved'), lost=join(dir,'lost.sqlite'), fresh=join(dir,'new.sqlite');
  const shr=async(...args)=>JSON.parse((await exec(bin,args)).stdout);
  await shr('--app','apps/repair.shr','capture','--root','examples/on-call','--out',lost,'alerts.mjs','check.mjs');
  await shr('--app',lost,'call','repair',JSON.stringify({source_id:1,test_id:2,failure:'did not page at five'}));
  const driver=spawn(bin,['--app',lost,'drive','1','--checkpoints',saved]);
  t.after(()=>driver.kill());
  const lines=createInterface({input:driver.stdout})[Symbol.asyncIterator]();
  assert.equal(JSON.parse((await lines.next()).value).request.effect,'Model.diagnose');
  driver.stdin.write(JSON.stringify({id:1,step:1,value:{cause:'boundary'}})+'\n');
  const next=JSON.parse((await lines.next()).value).request;
  assert.equal(next.effect,'Model.fix');
  const closed=once(driver,'close');
  driver.kill('SIGKILL');
  await closed;
  await rm(lost);
  assert.equal((await shr('recover',join(saved,'step-001.shrun'))).reused,0);
  const recovered=await shr('recover',join(saved,'step-002.shrun'),'--out',fresh);
  assert.equal(recovered.reused,1);
  assert.deepEqual(recovered.wait,next);
  const result=await shr('--app',fresh,'resume','1','--step','2',JSON.stringify({before:'errors > 5',after:'errors >= 5'}));
  assert.equal(result.wait.provider,'approval');
  assert.equal(result.wait.args.cause,'boundary');
  assert.equal((await shr('--app',fresh,'checkpoint')).checkpoint,1);
});

async function fixture(t) {
  const dir = await mkdtemp(join(tmpdir(),'junior-test-'));
  const db = join(dir,'test.sqlite');
  const requests = [];
  const replies = [];
  const server = createServer(async (req,res) => {
    let raw = '';
    for await (const chunk of req) raw+=chunk;
    requests.push({url:req.url,body:raw ? JSON.parse(raw) : null});
    const reply = replies.shift();
    if (reply === 'redirect') {
      res.writeHead(307,{location:'/never'});
    } else if (reply === undefined) {
      res.writeHead(503);
    } else {
      res.writeHead(200,{'Content-Type':'application/json'});
      res.write(JSON.stringify({choices:[{finish_reason:'stop',message:{content:JSON.stringify(reply)}}]}));
    }
    res.end();
  });
  server.listen(0,'127.0.0.1');
  await once(server,'listening');
  t.after(async () => {
    server.closeAllConnections();
    await new Promise(done=>server.close(done));
    await rm(dir,{recursive:true,force:true});
  });
  const ask = async (...args) => {
    const result = await exec('./junior',[...args,'--db',db,'--port',String(server.address().port),'--json'],{
      env:{...process.env,SHRAPNEL_BIN:bin},timeout:10000
    });
    return JSON.parse(result.stdout);
  };
  const shr = async (...args) => JSON.parse((await exec(bin,['--app',db,...args])).stdout);
  return {ask,shr,replies,requests,db,dir,port:String(server.address().port)};
}

test('Junior proposes a repair to another project and keeps the originals untouched',async t=>{
  const {ask,dir,replies,requests}=await fixture(t);
  replies.push({cause:'exclusive boundary'},{before:'errors > 5',after:'errors >= 5'});
  const to=join(dir,'saved.shrun'), saves=join(dir,'steps');
  const result=await ask('repair','alerts.mjs','check.mjs','5 errors: expected true, received false',
    '--root','examples/on-call','--save',to,'--checkpoints',saves);
  assert.equal(requests.length,2);
  assert.equal(result.wait.effect,'Review.approve');
  assert.equal(result.wait.args.path,'alerts.mjs');
  assert.equal(result.saved.out,to);
  assert.deepEqual(await readFile(to),await readFile(join(saves,'step-003.shrun')));
  assert.match(await readFile('examples/on-call/alerts.mjs','utf8'),/errors > 5/);
  await assert.rejects(ask('repair','alerts.mjs','check.mjs','again','--root','examples/on-call'));
  assert.equal(requests.length,2);
});

test('a model chooses a lookup, reads its result, and reaches a separate approval gate',async t => {
  const {ask,shr,replies,requests} = await fixture(t);
  replies.push({intent:'Question',source:'Release'},{...covered,needs_ownership:true},
    {answerable:true,metric:'worker count',baseline:'SimilarLoad'});
  const pending = await ask('ask','43','Who owns the last release?');
  assert.equal(requests.length,3);
  for (const {url,body} of requests) {
    assert.equal(url,'/v1/chat/completions');
    assert.deepEqual(body.messages.map(m=>m.role),['system','user']);
    assert.equal(body.response_format.json_schema.schema.additionalProperties,false);
    assert.doesNotMatch(JSON.stringify(body),/#exports|#checkout|4810|last_reply|Chat\.post|Review\.approve/);
  }
  assert.doesNotMatch(requests[0].body.messages[1].content,/Data Platform|v28/);
  assert.match(requests[1].body.messages[1].content,/v28/);
  assert.doesNotMatch(requests[1].body.messages[1].content,/Data Platform/);
  assert.match(requests[2].body.messages[1].content,/Data Platform/);
  assert.equal(pending.wait.provider,'approval');
  assert.equal(pending.wait.args.channel,'#exports');
  assert.match(pending.wait.args.body,/healthy period under similar load/);
  assert.deepEqual(await ask('continue','1'),pending);
  const accepted = await shr('resume','1','--step','4','true');
  assert.equal(accepted.entry.effects[0].preview,true);
  assert.deepEqual(accepted.entry.effects[0].args,pending.wait.args);
  assert.equal((await shr('replay','1')).reused,4);
  assert.equal(requests.length,3);
});

test('failed inference can restart on the same step and cannot change the reply schema',async t=>{
  const {ask,shr,replies,requests} = await fixture(t);
  replies.push({intent:'Question',source:'Trace'});
  await assert.rejects(ask('ask','42','Which span was slow?'),err=>err.stderr.includes('HTTP 503'));
  const paused = await shr('runs','1');
  assert.equal(paused.wait.step,2);
  replies.push({...covered,approved:true});
  await assert.rejects(ask('continue','1'),err=>err.stderr.includes('Invalid reply'));
  assert.deepEqual(await shr('runs','1'),paused);
  replies.push('redirect');
  await assert.rejects(ask('continue','1'));
  assert.deepEqual(await shr('runs','1'),paused);
  replies.push(covered,{answerable:true,metric:'token refresh time',baseline:'SuccessfulRequests'});
  const pending = await ask('continue','1');
  assert.equal(pending.wait.step,4);
  assert.match(pending.wait.args.body,/4810/);
  assert.equal(requests.length,6);
  assert.deepEqual(requests[1],requests[2]);
  assert.deepEqual(requests[2],requests[4]);
  assert.ok(requests.every(r=>r.url==='/v1/chat/completions'));
});

const traceID = '0123456789abcdef'.repeat(2);
function span(index,op,elapsed,is_segment=false) {
  return {
    trace_id:traceID,span_id:String(index).padStart(16,'0'),is_segment,
    start_timestamp:1727920000,end_timestamp:1727920000+elapsed,
    attributes:{'sentry.op':op,'db.statement':'private SQL'},name:'private URL'
  };
}
const spans = [
  span(1,'db.query',0.002),span(2,'http.client',0.050),
  span(3,'private operation',0.025),span(4,'root',0.60,true)
];

test('the importer only retains bounded timings, positions and known groups from one SDK trace',()=>{
  const projected = projectTrace(spans);
  assert.equal(projected.count,3);
  assert.deepEqual(projected.seed.traces,[{
    id:1,time:'',unit:'µs',first:'HTTP (span 2)',first_duration:50000,
    second:'Other (span 3)',second_duration:25000
  }]);
  const transaction = {type:'transaction',user:{name:'private user'},contexts:{trace:{trace_id:traceID}},
    spans:spans.slice(0,3).map(({span_id,trace_id,start_timestamp,end_timestamp,attributes,name})=>({
      span_id,trace_id,start_timestamp,timestamp:end_timestamp,op:attributes['sentry.op'],description:name
    }))};
  assert.deepEqual(projectTrace(transaction),projected);
  assert.doesNotMatch(JSON.stringify(projected),/private|01234567|1727920000/);
  for (const invalid of [
    {},[],null,[null,null],[spans[0],spans[3]],Array(10001).fill(spans[0]),
    [spans[0],spans[0]], [spans[0],{...spans[1],trace_id:'f'.repeat(32)}],
    [spans[0],{...spans[1],is_segment:'false'}],
    [spans[0],{...spans[1],end_timestamp:1}],
    [spans[0],{...spans[1],end_timestamp:Infinity}],
    [spans[0],{...spans[1],end_timestamp:undefined}],
    [spans[0],{...spans[1],end_timestamp:1727920000010}],
  ]) assert.throws(()=>projectTrace(invalid));
});

test('real CLI import is isolated, refuses replacement and stops when release history is missing',async t=>{
  const {ask,shr,requests,replies,dir,db} = await fixture(t);
  const path = join(dir,'input.json');
  const load = async ()=>JSON.parse((await exec('./junior',['import-trace',path,'--db',db,'--json'],{
    env:{...process.env,SHRAPNEL_BIN:bin},timeout:10000
  })).stdout);
  await writeFile(path,'[private content]');
  await assert.rejects(load(),err=>err.stderr.includes('UTF-8') && !err.stderr.includes('private content'));
  await writeFile(path,' '.repeat(4194305));
  await assert.rejects(load(),/4 MiB/);
  await writeFile(path,JSON.stringify(spans));
  assert.deepEqual(await load(),{db,issue:1,spans:3,retained:2});
  assert.equal((await stat(db)).mode & 0o077,0);
  const original = await readFile(db);
  assert.doesNotMatch(original.toString(),/private|01234567|1727920000|#checkout/);
  await assert.rejects(load(),/Existing file left intact/);
  assert.deepEqual(await readFile(db),original);
  assert.equal(requests.length,0);
  await rm(path);

  replies.push({intent:'Question',source:'Release'});
  await assert.rejects(ask('ask','1','Did anything ship?'));
  assert.equal((await shr('runs','1')).failure,'Problem.InsufficientEvidence');
  assert.equal(requests.length,1);
  replies.push({intent:'Question',source:'Trace'},covered,
    {answerable:true,metric:'request duration',baseline:'BeforeRelease'});
  const draft=await ask('ask','1','What was slowest?');
  assert.equal(draft.wait.provider,'approval');
  assert.equal(draft.wait.args.channel,'Local review');
  assert.match(draft.wait.args.body,/successful requests/);
  assert.doesNotMatch(draft.wait.args.body,/before and after/);
  assert.match(draft.wait.args.body,/HTTP \(span 2\) was slower \(50000 µs\)/);
  assert.doesNotMatch(JSON.stringify(requests),/private|01234567|1727920000|#checkout/);
  assert.equal((await shr('replay','2')).verified,true);
});

test('a failed GitHub investigation can lose its worker and resume from two reads alone',
  {timeout:30000},async t=>{
  const {dir,db,requests,replies,port}=await fixture(t);
  const gh=join(dir,'gh'), log=join(dir,'requests'), saves=join(dir,'stages');
  const env={PATH:dir+':'+dirname(process.execPath)+':/bin:/usr/bin',HOME:dir,TMPDIR:dir,
    GH_REQUESTS:log,SHRAPNEL_BIN:bin};
  const run=async(...args)=>JSON.parse((await exec('./junior',['check',...args,'--json'],{env,timeout:10000})).stdout);
  const revision='b'.repeat(40);
  await writeFile(gh,`#!/usr/bin/env node
const {appendFileSync} = require('node:fs');
const [, , ...args] = process.argv;
if (args.slice(0,5).join(' ') !== 'api --hostname github.com --method GET') process.exit(1);
const path=args.at(-1);
appendFileSync(process.env.GH_REQUESTS, path+'\\n');
const check={id:7,head_sha:'${revision}',name:'test timer',app:{id:2},check_suite:{id:3},
  status:'completed',conclusion:'timed_out',output:{annotations_count:1,summary:'secret text'}};
if (path.endsWith('/check-runs/7')) console.log(JSON.stringify(check));
else if (path.startsWith('/repos/team/project/commits/${revision}/check-runs?')) {
  console.log(JSON.stringify({total_count:2,check_runs:[check,{...check,id:6}]}));
} else if (path.endsWith('/check-runs/7/annotations?per_page=100')) {
  console.log(JSON.stringify([{path:'spec/timer.ts',start_line:47,annotation_level:'failure',message:'secret message'}]));
} else process.exit(2);
`,{mode:0o700});
  const live=['--github','team/project','--run','7','--sha',revision,'--db',db];
  let pin;
  await assert.rejects(run(...live,'--checkpoints',saves,'--port',port),error=>{
    pin=error.stderr.match(/Step 3 SHA-256 ([0-9a-f]{64})/)?.[1];
    return Boolean(pin) && error.stderr.includes('Both reads are saved');
  });
  const logs=await readFile(log,'utf8');
  assert.equal(logs.trim().split('\n').length,3);
  assert.equal(requests.length,1);
  assert.doesNotMatch(JSON.stringify(requests), /secret|team\/project|bbbbbbbb/);
  assert.deepEqual(JSON.parse(requests[0].body.messages[1].content),{
    comparison:'Check #6 also failed on this commit. Verify whether it failed in the same place.',
    location:'spec/timer.ts:47',name:'test timer',outcome:'timed_out'
  });
  assert.equal((await stat(db)).mode & 0o077,0);
  assert.equal((await stat(saves)).mode & 0o077,0);
  await assert.rejects(run(...live,'--try','Isolate'),/EEXIST/);
  await rm(db);
  const file=join(saves,'step-003.shrun');
  const original=await readFile(file,'utf8');
  const open=['--open',file,'--expect-digest',pin];
  const saved=join(dir,'fresh review.shrun');
  replies.push({experiment:'TraceTiming'});
  const report=await run(...open,'--port',port,'--save',saved);
  assert.equal(report.review.experiment,'TraceTiming');
  assert.deepEqual(report.reused,{reads:2,plans:0});
  assert.deepEqual(report.calls,{github:0,model:1});
  assert.equal((await stat(saved)).mode & 0o077,0);
  assert.deepEqual(requests[0].body,requests[1].body);
  assert.equal(await readFile(file,'utf8'),original);
  const copy=['--open',saved,'--expect-digest',report.saved.digest];
  const replay=await run(...copy);
  assert.deepEqual(replay.calls,{github:0,model:0});
  assert.deepEqual(replay.reused,{reads:2,plans:1});
  assert.deepEqual(replay.review,report.review);
  const fork=await run(...copy,'--try','CompareParent');
  assert.deepEqual(fork.previous,report.review);
  assert.equal(fork.review.experiment,'CompareParent');
  assert.equal(fork.choice,'supplied');
  assert.equal(fork.committed,false);
  assert.deepEqual((await run(...copy)).review,report.review);
  await assert.rejects(run('--open',saved,'--expect-digest','0'.repeat(64)),/Unexpected checkpoint/);
  await assert.rejects(run(...copy,'--try','Isolate','--save',saved),/Use a new file/);
  assert.equal(await readFile(log,'utf8'),logs);
  assert.equal(requests.length,2);
});

test('the public Junior check replays and branches with no model or GitHub setup',async()=>{
  const run=async(...args)=>JSON.parse((await exec('./junior',['check','--demo','--json',...args],{
    env:{PATH:dirname(process.execPath)+':/bin:/usr/bin',SHRAPNEL_BIN:bin}
  })).stdout);
  const original=await run(), alternate=await run('--try','Isolate');
  assert.equal(original.review.experiment,'TraceTiming');
  assert.deepEqual(original.locations.map(point=>point.line),[108,78]);
  assert.deepEqual(alternate.previous,original.review);
  assert.equal(alternate.review.experiment,'Isolate');
  assert.deepEqual(alternate.calls,{github:0,model:0});
  assert.deepEqual(original.calls,alternate.calls);
  await assert.rejects(run('--try','Deploy'));
  await assert.rejects(run('--sha','main'));
});
