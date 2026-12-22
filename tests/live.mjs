import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync, spawn, spawnSync} from 'node:child_process';
import {once} from 'node:events';
import {createInterface} from 'node:readline';
import {readFile} from 'node:fs/promises';
import {bin,drill,members,root,send,start} from './host.mjs';
import {checkExpiry,checkWatch,draft,listen,ticket} from './watch-contract.mjs';
import {watchSession} from '../integrations/realtime/session.mjs';

test('an agent reconnects after a process restart, catches up and stops when its key is revoked',
  {timeout:15000},async t=>{
    const keys = members();
    const first = await start(t,{keys});
    const {url,db} = first;
    const port = Number(new URL(url).port);
    const authorization = 'Bearer '+keys[2].key;
    const initial = Promise.withResolvers();
    const recovered = Promise.withResolvers();
    const denied = Promise.withResolvers();
    const updates = watchSession({url,authorization,
      onCursor:cursor=>(cursor===0 ? initial : recovered).resolve(cursor),
      onUnauthorized:denied.resolve
    });
    t.after(()=>updates.close());
    assert.equal(await initial.promise,0);
    await first.close();
    // A different process commits the reviewer action while this URL is offline.
    const other = await start(t,{keys,db,restart:true});
    const change = {op:'change',id:'late',room:'main',at:0,action:{kind:'choose',choice:'late_batch'}};
    assert.equal((await send(other.url,'Bearer '+keys[0].key,change)).status,200);
    await other.close();
    const second = await start(t,{keys,db,restart:true,port});
    assert.equal(await recovered.promise,1);
    assert.equal(await updates.waitAfter(0),1);
    assert.equal((await send(url,authorization,{op:'observe'})).body.at,1);
    await second.close();
    await start(t,{keys:members(),db,restart:true,port});
    await denied.promise;
    assert.equal(updates.cursor,undefined);
    assert.equal(await updates.waitAfter(1),null);
  });

test('native tickets expire while idle subscribers keep receiving commits', {timeout:25000}, async t=>{
  const keys = members();
  await checkExpiry((await start(t,{keys})).url,keys);
});

test('native watch authenticates once, exposes only committed cursors and cannot approve', {timeout:15000},async t => {
  const keys = members();
  const {url} = await start(t,{keys});
  await checkWatch(url,keys);
});

test('a socket on another process sees a committed SQLite change', {timeout:12000},async t => {
  const {url,db} = await start(t);
  const other = await start(t,{db,restart:true});
  const pending = await ticket(url,'Demo observer');
  assert.equal((await send(other.url,'Demo agent',draft)).status,200);
  const reader = listen(url,pending);
  try {
    await reader.expect(0,1);
    assert.equal((await send(other.url,'Demo lead',{op:'change',at:1,id:'late',room:'main',
      action:{kind:'choose',choice:'late_batch'}})).status,200);
    await reader.expect(1,2);
    assert.equal((await send(url,'Demo lead',{op:'view',since:1})).body.reviews[0].status,'stale');
  } finally {reader.socket.close();}
});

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
    const text = await res.text();
    if (path !== '/app.js') continue;
    // It is several files in one, so a name can only be in one of them.
    const checked = spawnSync(process.execPath,['--check','--input-type=module','-'],{input:text,encoding:'utf8'});
    assert.equal(checked.status,0,checked.stderr);
    const names = [...text.matchAll(/^(?:async )?function (\w+)/gm)].map(found => found[1]);
    assert.deepEqual(names.filter((name,at) => names.indexOf(name) < at),[]);
  }
  assert.equal((await fetch(url+'/api')).status,404);
  for (const [auth,payload,headers,status] of [
    ['',view,{},401],['Demo nobody',view,{},401],
    ['Demo lead',view,{origin:'https://example.org'},403],
    ['Demo lead',view,{'content-type':'text/plain'},415],
    ['Demo lead','{',{},400],
    ['Demo lead',' '.repeat(60 * 1024 + 1),{},413],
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

test('people can go on while several of them check the history',
  {timeout:15000},async t => {
    const {url} = await start(t);
    const check = () => send(url,'Demo lead',{op:'verify'});
    const checks = Promise.all(Array.from({length:12},check));
    assert.equal((await send(url,'Demo lead',{op:'view'})).status,200);
    for (const {status} of await checks) assert.equal(status,200);
  });

test('an independent responder recounts only a stale draft and leaves the decision to the reviewer',
  {timeout:20000},async t => {
    const {url} = await start(t);
    function responder(...extra) {
      const child = spawn(process.execPath,['examples/responder.mjs','--live',...extra],{
        cwd:root,env:{...process.env,SHRAPNEL_DEMO_URL:url,SHRAPNEL_ROOM:'main'},
        stdio:['ignore','pipe','pipe']
      });
      let error = '';
      child.stderr.on('data',chunk => { error+=chunk; });
      const exit = once(child,'close');
      t.after(() => { if (child.exitCode === null) child.kill(); });
      const lines = createInterface({input:child.stdout})[Symbol.asyncIterator]();
      return {
        async next(kind) {
          const line = await lines.next();
          assert.equal(line.done,false,error);
          const data = JSON.parse(line.value);
          assert.equal(data.kind,kind,line.value);
          return data;
        },
        async done() {
          const [code] = await exit;
          assert.equal(code,0,error);
        }
      };
    }
    const human = async (at,action) => {
      const result = await send(url,'Demo lead',change(at,'turn-'+at,action));
      assert.equal(result.status,200,JSON.stringify(result));
    };
    const agent = responder();
    assert.equal((await agent.next('preview')).customers,2);
    assert.equal((await agent.next('proposed')).at,1);
    await agent.next('awaiting_review');
    // A second client using the same demo identity leaves the draft alone.
    const other = responder();
    await other.next('draft_already_pending');
    await other.done();
    await human(1,{kind:'choose',choice:'handoff'});
    assert.equal((await agent.next('awaiting_review')).draft,1);
    await human(2,{kind:'choose',choice:'late_batch'});
    const impact = await agent.next('preview');
    assert.equal(impact.replaces,1);
    assert.equal(impact.customers,3);
    assert.equal((await agent.next('revised')).at,4);
    await agent.next('awaiting_review');
    const pending = (await send(url,'Demo lead',view)).body;
    assert.equal(pending.reviews[0].previews[0].args.customers,3);
    assert.equal(pending.metrics['Updates sent'],0);
    await human(4,{kind:'reject',proposal:4,reason:'Wait for the incident lead.'});
    await agent.next('returned');
    await agent.done();
    assert.equal((await send(url,'Demo lead',view)).body.at,5);
    const restart = responder();
    await restart.next('preview');
    await restart.next('proposed');
    await restart.next('awaiting_review');
    await human(6,{kind:'approve',proposal:6});
    await restart.next('approved');
    await restart.done();
    const final = (await send(url,'Demo lead',view)).body;
    assert.equal(final.metrics['Updates sent'],1);
    assert.equal(final.metrics['Accounts reported'],3);
    assert.equal(final.at,7);
  });
