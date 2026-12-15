import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync, spawnSync} from 'node:child_process';
import {readFile} from 'node:fs/promises';
import {bin,drill,members,root,send,start} from './host.mjs';

const change = (at,id,action) => ({op:'change',room:'main',at,id,action});
const propose = (at, customers = 2) => change(at,'draft-'+at,{kind:'choose',choice:'notify',
  fields:{customers,minutes:10,message:'Looking into CSV exports.'}});
const view = {op:'view'};

test('local practice is loopback only and the API enforces its transport contract', async t => {
  const {url} = await start(t);
  for (const path of ['/','/app.js','/style.css','/config','/health']) {
    const res = await fetch(url+path);
    assert.equal(res.status,200);
    assert.equal(res.headers.get('cache-control'),'no-store');
    assert.match(res.headers.get('content-security-policy'),/frame-ancestors 'none'/);
    assert.doesNotMatch(res.headers.get('content-security-policy'),/script-src [^;]*'unsafe/);
    await res.text();
  }
  assert.equal((await fetch(url+'/api')).status,404);
  for (const [auth,payload,headers,status] of [
    ['',view,{},401],['Demo nobody',view,{},401],
    ['Demo lead',view,{origin:'https://example.org'},403],
    ['Demo lead',view,{'content-type':'text/plain'},415],
    ['Demo lead','{',{},400],
    ['Demo lead',' '.repeat(16385),{},413],
    ['Demo lead',{op:'view',actor:'Lead'}, {},400],
    ['Demo lead',{op:'verify',role:'agent'}, {},400],
    ['Demo agent',change(0,'try',{kind:'fork',name:'sneaky'}),{},403],
    ['Demo observer',propose(0),{},403]
  ]) {
    const reply = await send(url,auth,payload,headers);
    assert.equal(reply.status,status,JSON.stringify(reply));
  }
  const args = ['--app',drill,'serve','--port','0'];
  for (const [mode,configuration] of [
    [['--demo','--container'],''],[['--demo'],JSON.stringify(members())],[['--container'],'[]'],[[],'invalid']
  ]) {
    const result = spawnSync(bin,[...args,...mode],{cwd:root,encoding:'utf8',timeout:3000,
      env:{...process.env,SHRAPNEL_MEMBERS:configuration}});
    assert.ok(result.status > 0);
    if (configuration.includes('key')) assert.ok(!result.stderr.includes(configuration));
  }
});

test('keyed clients share a durable room, rotated credentials resume it and retries remain safe',async t => {
  const keys = members();
  const {url,db,close} = await start(t,{keys});
  const [lead,maya,agent,viewer] = keys.map(m => 'Bearer '+m.key);
  assert.deepEqual(await (await fetch(url+'/config')).json(),{demo:false});
  assert.equal((await fetch(url+'/source')).status,404);
  assert.equal((await send(url,'Demo lead',view)).status,401);
  assert.equal((await send(url,lead,{...view,brief:true})).body.actor.role,'reviewer');
  assert.equal((await send(url,agent,{...view,brief:true})).body.actor.role,'agent');
  assert.equal((await send(url,viewer,view)).body.choices.length,0);
  const proposal = propose(0);
  // Duplicate submissions (for example, after a lost HTTP response) all
  // recover the same result, with just one initial application.
  const drafts = await Promise.all(Array.from({length:12},() => send(url,agent,proposal)));
  assert.ok(drafts.every(r => r.status === 200 && r.body.revision === 1));
  assert.equal(drafts.filter(r => !r.body.reused).length,1);
  const action = {kind:'approve',proposal:1};
  const attempts = await Promise.all(Array.from({length:12},(_,i) =>
    send(url,i % 2 ? lead : maya,change(1,'approval-'+i,action))));
  assert.equal(attempts.filter(r => r.status === 200).length,1);
  assert.equal(attempts.filter(r => r.body.code === 'stale_checkpoint').length,11);
  const saved = (await send(url,viewer,view)).body;
  assert.equal(saved.metrics['Updates sent'],1);
  assert.equal(saved.revision,2);
  const file = await readFile(db);
  for (const {key} of keys) {
    assert.ok(!file.includes(key));
    assert.ok(!JSON.stringify(saved).includes(key));
  }
  await close();
  const rotated = members();
  const next = await start(t,{db,keys:rotated,restart:true});
  assert.equal((await send(next.url,agent,view)).status,401);
  const result = await send(next.url,'Bearer '+rotated[2].key,proposal);
  assert.equal(result.body.reused,true);
  assert.equal(result.body.revision,1);
  const verification = await send(next.url,'Bearer '+rotated[0].key,{op:'verify'});
  assert.equal(verification.body.events,2);
  assert.deepEqual(verification.body,JSON.parse(execFileSync(bin,['--app',db,'verify-session'],{cwd:root})));
});
