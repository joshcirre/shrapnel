// An isolated Postgres container and two separately launched binaries.
// This test never reads a developer's DATABASE_URL or changes their data.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync,spawnSync} from 'node:child_process';
import {randomBytes} from 'node:crypto';
import {mkdtemp,rm,stat,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
import {start,root,bin,members,send} from './host.mjs';
import {transcript} from './parity.mjs';
import {listen,ticket} from './watch-contract.mjs';

const binary = process.env.SHRAPNEL_CLOUD_BIN || join(root,'target/cloud/debug/frag');
const docker = (args,env=process.env) => execFileSync('docker',args,{encoding:'utf8',env}).trim();
test('an embedded app resumes on two Postgres replicas and returns a verified portable SQLite snapshot',async t => {
  const keys = members({withExport:true});
  const scenario = transcript(keys);
  const host = await start(t,{keys});
  await scenario.seed(host.url);
  const cwd = await mkdtemp(join(tmpdir(),'shrapnel-pg-'));
  const password = randomBytes(32).toString('hex');
  const id = docker(['run','--detach','--rm','--tmpfs','/var/lib/postgresql/data',
    '-p','127.0.0.1::5432','-e','POSTGRES_PASSWORD','postgres:17-alpine'],{...process.env,POSTGRES_PASSWORD:password});
  try {
    const endpoint = docker(['port',id,'5432/tcp']);
    assert.match(endpoint,/^127\.0\.0\.1:\d+$/);
    const postgres = {
      DATABASE_URL:'postgresql://postgres:'+password+'@'+endpoint+'/postgres?sslmode=disable',
      SHRAPNEL_SESSION:'test-suite'
    };
    for (let i=0;i<60;i++) {
      if (spawnSync('docker',['exec',id,'pg_isready','-h','127.0.0.1','-U','postgres']).status===0) break;
      await delay(150);
    }
    const options = {keys,postgres,cwd,binary};
    const a = await start(t,{...options,app:host.db});
    const b = await start(t,{...options,app:'@embedded',cloud:true});
    const ipv6 = b.url.replace('127.0.0.1','[::1]');
    const [human,maya,agent] = keys.map(k=>'Bearer '+k.key);
    assert.equal((await fetch(ipv6+'/health')).status,200);
    const verified = await scenario.run(host.url,ipv6);
    await scenario.resumed(a.url,verified);

    // The two replicas start at the same head. One approval must win.
    const room='competing';
    const fork = {op:'change',room:'main',id:'parallel',at:0,action:{kind:'fork',name:room}};
    const remote = listen(ipv6,await ticket(ipv6,human));
    try {
      await remote.expect(0,verified.events);
      assert.equal((await send(a.url,human,fork)).status,200);
      await remote.expect(1,verified.events+1);
    } finally {remote.socket.close();}
    const draft = {op:'propose',room,at:1,choice:1,fields:{customers:2,minutes:10,message:'Two affected.'}};
    assert.equal((await send(ipv6,agent,draft)).status,200);
    const approval = {op:'change',room,id:'approve',at:2,action:{kind:'approve',proposal:2}};
    const race = await Promise.all([send(a.url,human,approval),send(ipv6,maya,approval)]);
    assert.deepEqual(race.map(r=>r.status).sort(),[200,409]);
    const verify = async url=>(await send(url,human,{op:'verify'})).body;
    const result = await verify(a.url);
    assert.equal(result.events,15);
    assert.deepEqual(await verify(ipv6),result);
    await Promise.all([a.close(),b.close()]);

    const env = {...process.env,...postgres,SHRAPNEL_MEMBERS:JSON.stringify(keys)};
    const out=join(cwd,'copy.sqlite');
    const report=JSON.parse(execFileSync(binary,['snapshot','--out',out],{env,cwd}));
    assert.deepEqual(report,result);
    assert.equal((await stat(out)).mode & 0o077,0);
    assert.deepEqual(JSON.parse(execFileSync(bin,['--app',out,'verify-session'],{cwd})),result);
    const regression = JSON.parse(execFileSync(binary,['--app','@embedded','compare','--from',out],{cwd}));
    assert.equal(regression.matches,true);
    assert.equal(regression.matched_events,15);
    assert.deepEqual(regression.recording,result);
    assert.ok(spawnSync(binary,['snapshot','--out',out],{env,cwd}).status>0);
    const reopened = await start(t,{db:out,restart:true,keys});
    assert.deepEqual(await verify(reopened.url),result);
    await reopened.close();

    const wrong = spawnSync(binary,['--app',join(root,'tests/fixtures/rollout.shr'),'serve','--postgres','--port','0'],{env,cwd,timeout:4000,encoding:'utf8'});
    assert.ok(wrong.status>0);
    assert.match(wrong.stderr,/different program/);
    const insecure = spawnSync(binary,['--app','@embedded','serve','--postgres','--port','0'],
      {env:{...env,DATABASE_URL:postgres.DATABASE_URL.replace('127.0.0.1','invalid.example')},cwd,timeout:4000,encoding:'utf8'});
    assert.ok(insecure.status>0);
    assert.match(insecure.stderr,/requires TLS/);
    const heavy = join(cwd,'heavy.shr');
    await writeFile(heavy,`app Heavy
page "Heavy":
    var text = "0123456789abcdef"
    for i in 1 to 16:
        text += text
    var list = [text]
    for i in 1 to 5:
        list += list
    metric "Texts" len(list)
`);
    const stopped = spawnSync(binary,['--app',heavy,'serve','--postgres','--port','0'],
      {env:{...env,SHRAPNEL_SESSION:'heavy'},cwd,timeout:4000,encoding:'utf8'});
    assert.match(stopped.stderr,/Too much text/);
    for (const child of [insecure,wrong]) assert.ok(!child.stderr.includes(password));
    // A program that takes files has the same room for them here.
    const bank = {...options,app:join(root,'tests/fixtures/pages/bank.shr'),postgres:{...postgres,SHRAPNEL_SESSION:'bank'}};
    const first = await start(t,bank);
    const {body:page} = await send(first.url,human,{op:'view',room:'main'});
    const {number} = page.choices.find(({action}) => action === 'add_file');
    const add = lines => send(first.url,human,{op:'change',room:'main',at:0,id:'file-' + lines,
      action:{kind:'choose',choice:number,fields:{content:'2026-12-01;12.50\n'.padStart(200,'x').repeat(lines)}}});
    assert.equal((await add(3300)).status,413);
    assert.equal((await add(2500)).status,200);
    const kept = await verify(first.url);
    await first.close();
    const second = await start(t,bank);
    assert.deepEqual(await verify(second.url),kept);
    assert.equal((await send(second.url,human,{op:'view',room:'main'})).body.metrics.Payments,2500);
    await second.close();

    const again = await start(t,{...options,app:'@embedded'});
    assert.deepEqual(await verify(again.url),result);
    await again.close();
  } finally {
    docker(['stop','--time','2',id]);
    await rm(cwd,{recursive:true,force:true});
  }
});
