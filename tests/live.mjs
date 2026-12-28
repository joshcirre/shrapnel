import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync, spawn, spawnSync} from 'node:child_process';
import {once} from 'node:events';
import {createInterface} from 'node:readline';
import {request} from 'node:http';
import {mkdtemp,readFile,rename,rm,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {gunzipSync} from 'node:zlib';
import {bin,daysOff,drill,members,root,send,start} from './host.mjs';
import {checkExpiry,checkWatch,draft,listen,ticket,upgrade} from './watch-contract.mjs';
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

// Without unpacking it, which `fetch` does by itself.
const raw = (url,path,{headers = {},body} = {}) => new Promise((resolve,reject) => {
  const req = request(url+path,{method:body ? 'POST' : 'GET',headers},async res => {
    const parts = [];
    for await (const part of res) parts.push(part);
    resolve({headers:res.headers,bytes:Buffer.concat(parts)});
  });
  req.on('error',reject);
  req.end(body);
});

test('a page is packed for whoever takes that, and its script and style are kept by what is in them',async t => {
  const {url} = await start(t);
  const ask = {body:JSON.stringify(view),headers:{authorization:'Demo lead','content-type':'application/json'}};
  const html = (await raw(url,'/')).bytes.toString();
  const linked = [...html.matchAll(/(?:src|href)="(\/(?:app\.js|style\.css)\?[0-9a-f]{16})"/g)].map(([,path]) => path);
  assert.equal(linked.length,2);
  for (const [path,options] of [['/',{}],...linked.map(path => [path,{}]),['/api',ask]]) {
    const plain = await raw(url,path,options);
    const packed = await raw(url,path,{...options,headers:{...options.headers,'accept-encoding':'gzip, br'}});
    assert.equal(plain.headers['content-encoding'],undefined);
    assert.equal(packed.headers['content-encoding'],'gzip');
    for (const {headers} of [plain,packed]) {
      assert.equal(headers.vary,'Accept-Encoding');
      assert.equal(headers['cache-control'],linked.includes(path) ? 'public, max-age=31536000, immutable' : 'no-store');
    }
    assert.ok(packed.bytes.length < plain.bytes.length / 2);
    const same = bytes => path === '/api' ? (({now,lasts,...rest}) => rest)(JSON.parse(bytes)) : bytes.toString();
    assert.deepEqual(same(gunzipSync(packed.bytes)),same(plain.bytes));
  }
  // A page of an earlier version doesn't get to keep this one as that.
  for (const path of ['/app.js?0123456789abcdef','/style.css']) {
    assert.equal((await raw(url,path)).headers['cache-control'],'no-store');
  }
  const small = await raw(url,'/health',{headers:{'accept-encoding':'gzip'}});
  assert.equal(small.headers['content-encoding'],undefined);
});

test('a row that moves leaves the rest of a page as it was',async t => {
  const dir = await mkdtemp(join(tmpdir(),'shrapnel-named-'));
  t.after(() => rm(dir,{recursive:true,force:true}));
  const app = join(dir,'list.shr');
  await writeFile(app,`app List

table jobs { id: Int, name: Text, rank: Int }

pub(web) spark last(job: Int):
    needs jobs.write
    jobs.update(job, rank: 9)

pub(web) spark rename(job: Int, name: Text):
    needs jobs.write
    jobs.update(job, name: name)

page "List":
    for job in jobs by rank:
        panel:
            heading job.name
            button "Put it last" -> last(job.id)
            button "Put it last" -> last(job.id)
            details "Change it":
                form "Rename" -> rename:
                    bind job = job.id
                    field name "Name" default job.name
    text "That is all"
`);
  await writeFile(join(dir,'list.seed.json'),JSON.stringify({jobs:['a','b','c'].map((name,i) => ({id:i+1,name,rank:i+1}))}));
  const {url} = await start(t,{app});
  const page = async () => (await send(url,'Demo lead',view)).body;
  const before = await page();
  const choices = part => part.choice ? [part.choice] : (part.children ?? []).flatMap(choices);
  const all = before.elements.flatMap(choices);
  // The same choice twice has two names, in the order of the page.
  assert.deepEqual(all,before.choices.flatMap(({form_id},i) => i % 3 === 1 ? [form_id+'#2'] : [form_id]));
  assert.equal(new Set(all).size,9);
  assert.doesNotMatch(JSON.stringify(before.elements),/"index"/);
  assert.deepEqual(before.elements.at(-1),{kind:'text',text:'That is all',tone:'normal'});
  assert.equal((await send(url,'Demo lead',change(0,'move',{kind:'choose',choice:1}))).status,200);
  const after = await page();
  const plain = ({elements}) => elements.map(({added,...part}) => part);
  const [a,b,c,rest] = plain(before);
  assert.deepEqual(plain(after),[b,c,a,rest]);
});

test('a browser that has a page gets only what changed about it',async t => {
  const keys = members();
  const {url} = await start(t,{keys});
  const [lead,maya,agent] = keys.map(m => 'Bearer ' + m.key);
  // The other half is in the script of the page.
  const script = await (await fetch(url + '/app.js')).text();
  const applyChange = new Function(script.match(/^function applyChange[^]*?^}/m)[0] + ' return applyChange;')();
  const look = async (key,have,more) => (await send(url,key,{...view,...more,have})).body;
  // A browser counts the choices itself.
  const whole = async (key,more) => {
    const {body} = await send(url,key,{...view,...more});
    body.choices.forEach((choice,at) => {
      assert.equal(choice.number,at + 1);
      delete choice.number;
    });
    return body;
  };
  const text = JSON.stringify;
  const first = await look(lead,'');
  assert.equal(text(first.view),text(await whole(lead)));
  let had = first;
  const follow = async more => {
    const next = await look(lead,had.id,more), all = await whole(lead,more);
    assert.ok(next.change,'All of it came');
    assert.ok(text(next).length < text(all).length);
    // Also in the same order, because the page compares two of them as text.
    had = {id:next.id,view:applyChange(had.view,next.change)};
    assert.equal(text(had.view),text(all));
    return next;
  };
  assert.deepEqual((await follow()).change,{});
  assert.equal((await send(url,agent,propose(0))).status,200);
  await follow();
  assert.equal((await send(url,lead,change(1,'late',{kind:'choose',choice:'late_batch'}))).status,200);
  await follow();
  await follow({at:0});
  await follow();
  // The one before still works, for another tab or after a reply that got lost.
  assert.ok((await look(lead,first.id)).change);
  // Whoever has nothing of the kind gets all of it, and a page of somebody else is that.
  for (const [key,have] of [[lead,'gone'],[maya,first.id],[agent,first.id]]) {
    assert.equal(text((await look(key,have)).view),text(await whole(key)));
  }
  assert.deepEqual(await look(lead,had.id,{since:had.view.cursor}),{unchanged:true,revision:2,cursor:2});
  assert.equal((await look(lead,had.id,{brief:true})).id,undefined);
  assert.equal((await send(url,lead,{...view,have:1})).status,400);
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

test('nobody can act as somebody else, or read what is for them',async t => {
  const {app,keys} = await daysOff(t,['Maya','Jo','Zoë van der Berg']);
  const {url} = await start(t,{app,keys});
  const [maya,jo,zoe] = keys.map(m => 'Bearer '+m.key);
  const ask = {kind:'choose',choice:'ask',fields:{day:'2027-08-03'}};
  const forged = await send(url,jo,change(0,'forged-1',{...ask,fields:{...ask.fields,who:'Maya'}}));
  assert.equal(forged.status,422,forged.body.error);
  for (const actor of [{id:'Maya',role:'reviewer'},'Maya'])
    assert.equal((await send(url,jo,{...change(0,'forged-2',ask),actor})).status,400);
  assert.equal((await send(url,jo,change(0,'ask-1',ask))).status,200);
  const agree = {kind:'choose',choice:'agree'};
  for (const other of [jo,zoe])
    assert.equal((await send(url,other,change(1,'agree-1',agree))).status,422);
  assert.equal((await send(url,zoe,change(1,'undo-1',{kind:'undo',to:0}))).status,409);
  assert.equal((await send(url,maya,change(1,'agree-2',agree))).status,200);
  for (const more of [{},{brief:true},{at:1},{at:2}]) {
    const {body} = await send(url,zoe,{op:'view',room:'main',...more});
    assert.doesNotMatch(JSON.stringify(body),/Jo|Maya|August|2027|agreed/);
    assert.deepEqual(Object.keys(body.history[0]),['at','kind']);
  }
  // The key says who did it, and a replay goes by the same names.
  const verified = await send(url,zoe,{op:'verify'});
  assert.equal(verified.body.events,2);
  assert.match(JSON.stringify((await send(url,jo,view)).body.elements),/Maya agreed/);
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

// A browser sends the name in its address along, and fetch doesn't let a test
// choose that.
function knock(url, name, {origin, auth, body, path = '/api'} = {}) {
  return new Promise((resolve,reject) => {
    const text = body && JSON.stringify(body);
    const ask = request(url + path,{method:body ? 'POST' : 'GET',headers:{host:name,
      ...origin && {origin},...auth && {authorization:auth},...body && {'content-type':'application/json'}}},async answer => {
      let told = '';
      for await (const part of answer) told += part;
      resolve({status:answer.statusCode,told});
    });
    ask.on('error',reject);
    ask.end(text);
  });
}

test('a host answers to its own names, and to no other site',async t => {
  const keys = members(), auth = 'Bearer ' + keys[0].key;
  const statuses = async (url, tries) => {
    const port = new URL(url).port;
    const fill = text => text?.replace('PORT',port);
    for (const [name,origin,status] of tries) {
      const reply = await knock(url,fill(name),{origin:fill(origin),auth,body:view});
      assert.equal(reply.status,status,[name,origin,reply.told].join(' '));
      if (status === 403) assert.match(reply.told,/--host NAME/);
    }
  };
  const own = [
    ['127.0.0.1:PORT','http://127.0.0.1:PORT',200],['localhost:PORT','http://localhost:PORT',200],
    ['evil.example:PORT','http://evil.example:PORT',403],['evil.example:PORT',undefined,403],
    ['127.0.0.1:PORT','http://evil.example',403],['127.0.0.1:PORT','null',403],['127.0.0.1:1',undefined,403]
  ];
  const alone = await start(t,{keys});
  await statuses(alone.url,[...own,['192.168.1.20:PORT',undefined,403],['desk.example.org',undefined,403]]);
  assert.doesNotMatch(alone.log(),/Others/);

  const lan = await start(t,{keys,extra:['--lan=192.168.1.20']});
  await statuses(lan.url,[...own,
    ['192.168.1.20:PORT','http://192.168.1.20:PORT',200],['192.168.1.20:PORT',undefined,200],
    // Another computer on that network has a number as well.
    ['192.168.1.20:PORT','http://192.168.1.66:PORT',403],['192.168.1.20:PORT','https://192.168.1.20:PORT',403],
    ['192.168.1.20:1',undefined,403],['192.168.1.20',undefined,403],['kitchen.local:PORT',undefined,403]
  ]);
  const {port} = new URL(lan.url);
  assert.match(lan.log(),new RegExp('Others on this network open http://192\\.168\\.1\\.20:' + port + '\n'));
  assert.match(lan.log(),/Whoever is on the same network could listen in/);

  // Most people would write it like this.
  await start(t,{keys,extra:['--lan','192.168.1.20']});

  // Whoever copies the command for the links gets one that works.
  const dir = await mkdtemp(join(tmpdir(),'shrapnel our app-'));
  t.after(() => rm(dir,{recursive:true,force:true}));
  const list = join(dir,'members.json');
  execFileSync(bin,['keys','--out',list,'Ana']);
  const listed = await start(t,{list,extra:['--lan=192.168.1.20']});
  const command = listed.log().match(/`frag (keys .*)` writes a link/)[1];
  execFileSync('sh',['-c','"$0" ' + command,bin]);
  assert.match(await readFile(join(dir,'members.links.txt'),'utf8'),/http:\/\/192\.168\.1\.20:\d+\/#key=/);

  const proxied = await start(t,{keys,extra:['--host','https://Desk.example.org/']});
  await statuses(proxied.url,[...own,
    ['desk.example.org','https://desk.example.org',200],['Desk.Example.org',undefined,200],
    // Some proxies put this computer's own name on it.
    ['127.0.0.1:PORT','https://desk.example.org',200],
    ['desk.example.org','http://desk.example.org',403],['desk.example.org','https://other.example.org',403],
    ['desk.example.org.evil.example','https://desk.example.org.evil.example',403]
  ]);
  assert.match(proxied.log(),/Others open https:\/\/desk\.example\.org\n/);

  const named = await start(t,{keys,extra:['--lan=192.168.1.20','--host','kitchen.local']});
  await statuses(named.url,[...own,['kitchen.local:PORT','http://kitchen.local:PORT',200],['other.local:PORT',undefined,403]]);
});

test('whoever joins or leaves needs no restart',{timeout:15000},async t => {
  const dir = await mkdtemp(join(tmpdir(),'shrapnel-members-'));
  t.after(() => rm(dir,{recursive:true,force:true}));
  const list = join(dir,'members.json');
  const keys = (...args) => execFileSync(bin,['keys','--out',list,...args],{cwd:root});
  const read = async () => JSON.parse(await readFile(list,'utf8'));
  const auth = async name => 'Bearer ' + (await read()).find(({id}) => id === name).key;
  keys('Ana','Zoë van der Berg');
  const {url,log} = await start(t,{list});
  const [ana,zoe] = [await auth('Ana'),await auth('Zoë van der Berg')];
  assert.equal((await send(url,zoe,view)).body.actor.id,'Zoë van der Berg');
  const both = [ana,zoe].map(async key => {
    const reader = listen(url,await ticket(url,key));
    await reader.expect(0,0);
    return reader;
  });
  const readers = await Promise.all(both);
  const unused = await ticket(url,zoe);
  keys('--remove','Zoë van der Berg','--add','Carla');
  assert.equal((await send(url,zoe,view)).status,401);
  assert.equal(await upgrade(url,unused),401);
  assert.equal((await send(url,await auth('Carla'),view)).status,200);
  assert.equal((await send(url,ana,view)).status,200);
  // The open connections go, and Ana gets another one.
  for (const {closed} of readers) await closed;
  await upgrade(url,await ticket(url,ana)).then(status => assert.equal(status,101));

  // A mistake in the file locks nobody out, and says so without a key.
  const text = await readFile(list,'utf8');
  await writeFile(join(dir,'next'),text.replace('"role"','"rol"'));
  await rename(join(dir,'next'),list);
  assert.equal((await send(url,ana,view)).status,200);
  await rm(list);
  assert.equal((await send(url,ana,view)).status,200);
  await writeFile(list,text);
  assert.equal((await send(url,ana,view)).status,200);
  assert.match(log(),/members\.json can't be used/);
  assert.match(log(),/There is no .*members\.json/);
  for (const {key} of JSON.parse(text)) assert.ok(!log().includes(key));
});

test('a deadline goes by the clock of the host, and nobody can move it',async t => {
  const app = 'tests/fixtures/pages/tick.shr', keys = members(), [{key}] = keys;
  const now = async (url, auth, offset) => (await send(url,auth,view,{'x-shrapnel-offset':String(offset)})).body.now;
  const minutes = (a, b) => Math.round((new Date(a + 'Z') - new Date(b + 'Z')) / 60000);
  const [tokyo,la] = await Promise.all(['Asia/Tokyo','America/Los_Angeles'].map(TZ => start(t,{app,keys,more:{TZ}})));
  const [there,moved] = [await now(tokyo.url,'Bearer ' + key,0),await now(tokyo.url,'Bearer ' + key,-840)];
  assert.ok(Math.abs(minutes(there,moved)) < 2,there + ' ' + moved);
  const west = await now(la.url,'Bearer ' + key,0);
  assert.ok([16,17].some(hours => Math.abs(minutes(there,west) - hours * 60) < 2),there + ' ' + west);
  assert.match(tokyo.log(),/this computer's clock, which says \d{4}-\d\d-\d\d \d\d:\d\d\./);
  // Somebody who tries it alone has their own time.
  const demo = await start(t,{app});
  assert.ok(Math.abs(minutes(await now(demo.url,'Demo lead',540),await now(demo.url,'Demo lead',0)) - 540) < 2);
  for (const TZ of ['Europe/Amstrdam','Amsterdam']) {
    await assert.rejects(start(t,{app,keys,more:{TZ}}),new RegExp("doesn't know the time in " + TZ + ', so'));
  }
  const winter = await start(t,{app,keys,more:{TZ:'CET-1'}});
  assert.ok(Math.abs(minutes(there,await now(winter.url,'Bearer ' + key,0)) - 480) < 2);
});

test('a host only listens elsewhere when it was asked to, and says why it can’t',async t => {
  const keys = members();
  // No computer has this address, so whoever tries to listen there fails.
  const more = {SHRAPNEL_LISTEN:'192.0.2.1'};
  for (const options of [{more},{more,keys}]) await start(t,options);
  await assert.rejects(start(t,{more,keys,extra:['--lan=192.168.1.20']}),/192\.0\.2\.1 isn't an address of this computer\./);
  await assert.rejects(start(t,{more:{SHRAPNEL_LISTEN:'kitchen'},keys,extra:['--lan=192.168.1.20']}),/one of this computer's own addresses, such as/);
  const {url} = await start(t), {port} = new URL(url);
  await assert.rejects(start(t,{port}),new RegExp('Port ' + port + ' is in use already'));
});

test('while an app is made, a call needs no list of keys',async t => {
  const {url} = await start(t,{app:'tests/fixtures/door.shr'});
  const used = authorization => fetch(url+'/call/used',{headers:{accept:'text/plain',...authorization && {authorization}}});
  const refused = await used();
  assert.equal(refused.status,401);
  assert.match(await refused.text(),/`Authorization: Demo device`/);
  assert.equal((await used('Demo device')).status,200);
  assert.equal((await send(url,'Demo device',{op:'view',room:'main'})).status,403);
});

test('a device calls what is there for it, one after the other, and gets no page', {timeout:20000},async t => {
  const app = 'tests/fixtures/door.shr';
  const keys = [...members(),{id:'Keypad',role:'device',key:'k'.repeat(40)}];
  const {url,db,close} = await start(t,{app,keys});
  const [lead,,agent,viewer,device] = keys.map(member => 'Bearer '+member.key);
  const call = async (path,{method = 'POST',authorization,type,body,...headers} = {}) => {
    const response = await fetch(url+'/call/'+path,{method,body,headers:{...headers,
      ...authorization && {authorization},...type && {'content-type':type}}});
    const text = await response.text();
    const json = response.headers.get('content-type').startsWith('application/json');
    return [response.status,json ? JSON.parse(text) : text];
  };
  const json = (body,more = {}) => ({authorization:device,type:'application/json',body:JSON.stringify(body),...more});
  const no = {ok:true,said:[],gives:false}, yes = {...no,gives:true};

  // As JSON, as a form and in the address, with the key in either place.
  assert.deepEqual(await call('check',json({code:'4711'})),[200,no]);
  assert.equal((await call('add',json({name:'Jo B+',code:'4711'},{authorization:lead})))[0],404);
  assert.equal((await send(url,lead,change(1,'add',{kind:'choose',choice:'add',
    fields:{name:'Jo B+',code:'4711'}}))).status,200);
  assert.deepEqual(await call('check',{authorization:device,type:'application/x-www-form-urlencoded',body:'code=4711'}),[200,yes]);
  assert.deepEqual(await call('check?code=4711&key='+'k'.repeat(40)),[200,yes]);
  assert.deepEqual(await call('check?code=4711',{authorization:device,accept:'text/plain'}),[200,'true']);

  // To ask changes nothing, so an address can do it.
  const asked = {ok:true,said:[],gives:[{name:'Jo B+',tries:3}]};
  assert.deepEqual(await call('used?least=2',{method:'GET',authorization:device}),[200,asked]);
  assert.deepEqual(await call('used',json({least:2})),[200,asked]);
  assert.deepEqual(await call('used',{method:'GET',authorization:viewer,accept:'text/plain'}),[200,'Jo B+  3']);
  const [status,wrong] = await call('check?code=4711',{method:'GET',authorization:device});
  assert.deepEqual([status,wrong.code],[405,'send_post']);

  for (const [path,options,status,error] of [
    ['check',{body:'{}'},401,/key of a member/],
    ['check?key=wrong',{},401,/key of a member/],
    ['check',json({code:true}),400,/code is a text/],
    ['check',json({}),400,/code is missing/],
    ['check',json({code:'1',colour:'red'}),400,/check has no colour/],
    ['check',{authorization:device,type:'application/json',body:'code=4711'},400,/JSON object/],
    ['check',{authorization:device,type:'text/xml',body:'<code>'},415,/application\/json/],
    ['used?least=many',{authorization:device},400,/least is a whole number/],
    ['nothing',json({}),404,/There is no nothing to call/],
    ['',json({}),404,/^Write the name of what to call\. It has check, tagged and used\.$/],
    ['check',json({code:'1',id:'a b'}),400,/up to 48 letters/],
    ['check',json({code:'1',colour:'red'}),400,/add `extra=ignore` to the address/],
    ['check',json({code:'471147114711'}),422,/up to 8 digits/],
    ['check',json({code:'1'},{authorization:viewer}),403,/./]
  ]) {
    const [found,body] = await call(path,options);
    assert.equal(found,status,path+' '+JSON.stringify(body));
    assert.equal(body.ok,false);
    assert.match(body.error,error);
  }
  assert.deepEqual(await call('check',json({code:'471147114711'},{accept:'text/plain'})),
    [422,'A code has up to 8 digits.']);

  // Twice the same counts once, and many at the same time all count.
  const at = async () => (await send(url,lead,view)).body.at;
  const before = await at();
  for (const more of [{},{}]) assert.deepEqual(await call('check',json({code:'4711',id:'one',...more})),[200,yes]);
  assert.deepEqual(await call('check',json({code:'4711'},{'idempotency-key':'one'})),[200,yes]);
  assert.equal(await at(),before + 1);
  const all = await Promise.all(Array.from({length:20},() => call('check',json({code:'1'}))));
  assert.ok(all.every(([status]) => status === 200));
  assert.equal(await at(),before + 21);

  // A number is as good a name for a request as a text.
  for (const id of [77,'77']) assert.deepEqual(await call('check',json({code:'1',id})),[200,no]);
  assert.equal(await at(),before + 22);

  // A service sends what it wants to, and lists with one word for each.
  assert.deepEqual(await call('check?extra=ignore',json({code:'1',colour:'red'})),[200,no]);
  assert.deepEqual(await call('tagged?tags=a&extra=ignore&tags=b%2Cc',{method:'GET',authorization:device}),
    [200,{...no,gives:'a b,c'}]);
  assert.deepEqual(await call('tagged',json({tags:['a','b']})),[200,{...no,gives:'a b'}]);
  assert.equal((await call('check?code=1&code=2',{authorization:device}))[0],400);

  // An agent acts at once here. A device sees nothing else of the app.
  assert.deepEqual(await call('check',json({code:'4711'},{authorization:agent})),[200,yes]);
  for (const op of ['view','observe','verify','state'])
    assert.ok((await send(url,device,{op})).status >= 400,op);
  assert.equal((await fetch(url+'/watch',{method:'POST',headers:{authorization:device}})).status,403);
  const same = await send(url,device,{op:'call',action:'check',args:{code:'4711'},id:'two'});
  assert.deepEqual([same.status,same.body.gives],[200,true]);
  await close();
  const proof = JSON.parse(execFileSync(bin,['--app',db,'verify-session'],{cwd:root}));
  assert.equal(proof.verified,true);
});

test('three people, a terminal and a device use one app at once',{timeout:30000},async t => {
  const dir = await mkdtemp(join(tmpdir(),'shrapnel-pool-'));
  t.after(() => rm(dir,{recursive:true,force:true}));
  const list = join(dir,'members.json'), db = join(dir,'pool.sqlite'), app = 'tests/fixtures/pool.shr';
  const now = '2026-07-04T09:00:30';
  execFileSync(bin,['keys','--out',list,'Ana','Ben','Cleo','--device','Lane 1','--links','http://127.0.0.1:7420'],{cwd:root});
  const auth = Object.fromEntries(JSON.parse(await readFile(list,'utf8')).map(({id,key}) => [id,'Bearer ' + key]));
  // What a device sends is in the list of links, as it is.
  assert.match(await readFile(join(dir,'members.links.txt'),'utf8'),new RegExp('Lane 1, a device .*\nAuthorization: ' + auth['Lane 1'] + '\n'));
  const {url,close} = await start(t,{app,db,list,now,extra:['--lan=127.0.0.1']});
  const run = (...words) => {
    const {status,stdout,stderr} = spawnSync(bin,['--app',app,'--db',db,'run',...words],
      {cwd:root,encoding:'utf8',env:{...process.env,SHRAPNEL_NOW:now},stdio:['ignore','pipe','pipe']});
    return [status,stdout || stderr];
  };
  const call = async (who,path,body) => {
    const response = await fetch(url + '/call/' + path,{method:'POST',headers:{authorization:auth[who]},
      body:body && new URLSearchParams(body)});
    return [response.status,await response.json()];
  };
  const page = async who => (await send(url,auth[who],view)).body;
  const press = async (who,action,fields = {}) => {
    const {at,choices} = await page(who);
    const choice = choices.find(choice => choice.action === action);
    assert.ok(choice,who + ' ' + action);
    return send(url,auth[who],{...change(at,`${who}-${action}-${at}`,{kind:'choose',choice:choice.number,fields}),offer:choice.offer});
  };

  const reader = listen(url,await ticket(url,auth.Ben));
  await reader.expect(0,0);
  assert.deepEqual((await press('Ana','lap')).body.said,['Ana has 1 laps today.']);
  await reader.expect(1,1);
  // A page hears of what a terminal did, too.
  assert.deepEqual(run('add','2','back','--me','Ben'),[0,'Ben has 2 laps today.\n']);
  await reader.expect(2,2);
  reader.socket.close();
  assert.deepEqual(await call('Lane 1','touch',{name:'ben'}),[200,{ok:true,said:['Lap 3 for Ben.'],gives:3}]);
  assert.deepEqual((await call('Lane 1','touch',{name:'Zoe'}))[1].error,'Nobody here is called Zoe.');
  for (const [who,laps] of [['Ana',1],['Ben',3],['Lane 1',0]])
    assert.deepEqual(await call(who,'pace',{day:'today'}),[200,{ok:true,said:[],gives:laps}]);
  assert.deepEqual(run('day'),[0,'Ben  3\nAna  1\n']);

  await press('Ana','ask',{what:'A mile',on:'2026-08-01'});
  assert.ok(!(await page('Ana')).choices.some(({action}) => action === 'agree'));
  assert.ok(!(await page('Ben')).choices.some(({action}) => action === 'agree'));
  assert.deepEqual((await press('Cleo','agree')).body.said,['Cleo agreed to A mile.']);
  assert.equal((await page('Cleo')).undo,undefined);

  const ben = await page('Ben'), words = JSON.stringify(ben.history);
  assert.match(words,/Ben has 2 laps today/);
  assert.doesNotMatch(words,/Ana|Cleo|Lane 1|mile/);
  assert.match(JSON.stringify(ben.elements),/9:00:30.*Lane 1/);
  // Whoever leaves can't call either.
  execFileSync(bin,['keys','--out',list,'--remove','Lane 1'],{cwd:root});
  assert.equal((await call('Lane 1','touch',{name:'Ben'}))[0],401);
  await close();
  assert.equal(JSON.parse(execFileSync(bin,['--app',db,'verify-session'],{cwd:root})).verified,true);
});

const asks = `app Desk

table tickets { id: Int, title: Text, owner: Text = "" }
struct Pick { name: Text }

signal Ask.suggest(title: Text) -> Pick
signal Ask.approve(title: Text, name: Text) -> Bool

wire Ask.suggest = model "Pick a teammate."
wire Ask.approve = approval

pub(web) spark add(title: Text) needs tickets.write:
    tickets.insert(title: title)

pub(web) fuse assign(ticket: Int) needs tickets.write, Ask.suggest, Ask.approve:
    let title = tickets.get(ticket).title
    pick <- Ask.suggest(title)
    require pick.name != "" else "Name somebody."
    ok <- Ask.approve(title, pick.name)
    tickets.update(ticket, owner: pick.name)

page "Desk":
    for one in assign.approve:
        text "Give {one.title} to {one.name}?"
        button "Yes" -> assign.approve(one.id, true)
    for ticket in tickets:
        text "{ticket.title}: {ticket.owner}"
        button "Find" -> assign(ticket.id)
    form "Add" -> add:
        field title "Title"
`;

test('a command answers for a model, hears what was wrong, and never for a person',{timeout:20000},async t => {
  const dir = await mkdtemp(join(tmpdir(),'shrapnel-asks-'));
  t.after(() => rm(dir,{recursive:true,force:true}));
  const app = join(dir,'desk.shr'), log = join(dir,'asked'), answer = join(dir,'answer.mjs');
  await writeFile(app,asks);
  // The first reply has another field, and the next question says so.
  await writeFile(answer,`import {appendFileSync,readFileSync} from 'node:fs';
const asked = JSON.parse(readFileSync(0,'utf8'));
appendFileSync(${JSON.stringify(log)},JSON.stringify(asked)+'\\n');
console.log(JSON.stringify(!asked.problem ? {person:'Maya'} : {name:'Maya'}));`);
  const {url,db,close} = await start(t,{app,extra:['--answer',`"${process.execPath}" "${answer}"`]});
  const page = async () => (await send(url,'Demo lead',{op:'view'})).body;
  const press = async (action,fields = {}) => {
    const {at,choices} = await page();
    const choice = choices.find(choice => choice.action === action);
    assert.ok(choice,action);
    const reply = await send(url,'Demo lead',{...change(at,`${action}-${at}`,{kind:'choose',choice:choice.number,fields}),offer:choice.offer});
    assert.equal(reply.status,200,JSON.stringify(reply.body));
  };
  await press('add',{title:'Fix login'});
  await press('assign');
  let shown;
  for (let tries = 0; tries < 100; tries++) {
    shown = JSON.stringify((await page()).elements);
    if (shown.includes('to Maya?')) break;
    await new Promise(done => setTimeout(done,100));
  }
  assert.match(shown,/Give Fix login to Maya\?/);
  const asked = (await readFile(log,'utf8')).trim().split('\n').map(line => JSON.parse(line));
  assert.equal(asked.length,2);
  assert.deepEqual(asked[0].args,{title:'Fix login'});
  assert.equal(asked[0].instruction,'Pick a teammate.');
  assert.deepEqual(asked[0].schema.required,['name']);
  assert.match(asked[1].problem,/has no person/);
  // It waits for a person now, and nobody asked the command about that.
  assert.match(shown,/Fix login: "/);
  await press('assign.approve');
  assert.match(JSON.stringify((await page()).elements),/Fix login: Maya/);
  assert.equal((await readFile(log,'utf8')).trim().split('\n').length,2);
  assert.deepEqual((await page()).history.map(({actor}) => actor.id),['Lead','Lead','Model','Lead']);
  await close();
  assert.equal(JSON.parse(execFileSync(bin,['--app',db,'verify-session'],{cwd:root})).verified,true);
});

const deskAnswers = async (t,reply) => {
  const dir = await mkdtemp(join(tmpdir(),'shrapnel-asks-'));
  t.after(() => rm(dir,{recursive:true,force:true}));
  const app = join(dir,'desk.shr'), answer = join(dir,'answer.mjs');
  await writeFile(app,asks);
  await writeFile(answer,reply);
  return {dir,app,extra:['--answer',`"${process.execPath}" "${answer}"`]};
};

test('the page hears that a model gave no answer, and why',{timeout:20000},async t => {
  const {app,extra} = await deskAnswers(t,`import {readFileSync} from 'node:fs';
const {args} = JSON.parse(readFileSync(0,'utf8'));
if (args.title === 'Broken') process.exit(3);
console.log(JSON.stringify({name:''}));`);
  const {url} = await start(t,{app,extra});
  const page = async (who = 'lead') => (await send(url,'Demo ' + who,{op:'view'})).body;
  const press = async (action,fields = {}) => {
    const {at,choices} = await page();
    const choice = choices.findLast(choice => choice.action === action);
    const reply = await send(url,'Demo lead',{...change(at,`${action}-${at}`,{kind:'choose',choice:choice.number,fields}),offer:choice.offer});
    assert.equal(reply.status,200,JSON.stringify(reply.body));
  };
  const failed = async count => {
    for (let tries = 0; tries < 100; tries++) {
      const asking = (await page()).asking ?? [];
      if (asking.filter(one => one.failed).length === count) return asking;
      await new Promise(done => setTimeout(done,100));
    }
    assert.fail('It says nothing');
  };
  assert.equal((await page()).asking,undefined);
  await press('add',{title:'Fix login'});
  await press('assign');
  // What a rule says is for people. What went wrong with the command isn't.
  assert.deepEqual(await failed(1),[{name:'assign.suggest',id:1,about:'Fix login',failed:true,reason:'Name somebody.'}]);
  await press('add',{title:'Broken'});
  await press('assign');
  assert.deepEqual((await failed(2))[1],{name:'assign.suggest',id:2,about:'Broken',failed:true});
  assert.equal((await page('observer')).asking,undefined);
  assert.equal((await page('agent')).asking,undefined);
  const again = who => fetch(url + '/again',{method:'POST',headers:{authorization:who},body:'{"room":"main"}'});
  assert.deepEqual([(await again('Demo lead')).status,(await again('Demo agent')).status,(await again('')).status],[200,403,401]);
});

test('undo in a terminal leaves alone what somebody did on the page',{timeout:20000},async t => {
  const dir = await mkdtemp(join(tmpdir(),'shrapnel-undo-'));
  t.after(() => rm(dir,{recursive:true,force:true}));
  const app = join(dir,'list.shr'), db = join(dir,'app.sqlite');
  await writeFile(app,`app List

table things { id: Int, name: Text, by: Text }

pub(web, cli) spark add(name: Text) needs things.write:
    things.insert(name: name, by: me())

pub(cli) fn all() -> Vec<Text>:
    var names: Vec<Text> = []
    for one in things:
        names += [one.name]
    return names

page "List":
    for one in things:
        text one.name
    form "Add" -> add:
        field name "Name"
`);
  const {url} = await start(t,{app,db});
  const run = (...words) => {
    const {status,stdout,stderr} = spawnSync(bin,['run',app,'--data',dir,'--me','Lead',...words],{encoding:'utf8'});
    return [status,stdout.trim(),stderr.trim()];
  };
  const view = async () => (await send(url,'Demo lead',{op:'view'})).body;
  assert.deepEqual(run('add','milk'),[0,'','']);
  const {at,choices,undo} = await view();
  assert.equal(undo.from,'cli');
  assert.equal((await send(url,'Demo lead',change(at,'eggs',{kind:'choose',choice:choices[0].number,fields:{name:'eggs'}}))).status,200);
  const [status,out,why] = run('undo');
  assert.deepEqual([status,out],[1,'']);
  assert.match(why,/^The last one was done on the page: Add · Name: eggs\. .* undo --page does it anyway\.$/);
  assert.equal(run('all')[1],'milk\neggs');
  // Somebody asked for that.
  assert.match(run('undo','--page')[1],/^Took back: Add/);
  assert.match(run('undo')[1],/^Took back: add/);
  assert.equal(run('all')[1],'');
  assert.deepEqual((await view()).history.map(({kind,from}) => [kind,from]),
    [['applied','cli'],['applied',undefined],['undone',undefined],['undone',undefined]]);
});

test('people begin without the example rows, and later first rows stop nobody',{timeout:20000},async t => {
  const dir = await mkdtemp(join(tmpdir(),'shrapnel-first-'));
  t.after(() => rm(dir,{recursive:true,force:true}));
  const app = join(dir,'team.shr'), db = join(dir,'real.sqlite'), keys = members();
  const team = (...names) => JSON.stringify({people:names.map((name,i) => ({id:i + 1,name}))});
  await writeFile(app,`app Team

table people { id: Int, name: Text }

pub(web) spark add(name: Text) needs people.write:
    people.insert(name: name)

page "Team":
    for one in people:
        text one.name
    form "Add" -> add:
        field name "Name"
`);
  await writeFile(join(dir,'team.seed.json'),team('Lead'));
  await writeFile(join(dir,'team.demo.json'),team('Sam','Priya'));
  const shown = async (url,who) => JSON.stringify((await send(url,who,{op:'view'})).body.elements);
  const demo = await start(t,{app});
  assert.match(await shown(demo.url,'Demo lead'),/Sam.*Priya/);
  assert.match(execFileSync(bin,['look',app],{encoding:'utf8'}),/Priya/);
  const lead = 'Bearer ' + keys[0].key;
  const first = await start(t,{app,db,keys});
  assert.match(first.log(),/begins with the first rows of the app: 1 in people\./);
  assert.doesNotMatch(await shown(first.url,lead),/Priya/);
  const {choices} = (await send(first.url,lead,{op:'view'})).body;
  assert.equal((await send(first.url,lead,change(0,'ana',{kind:'choose',choice:choices[0].number,fields:{name:'Ana'}}))).status,200);
  await first.close();
  await writeFile(join(dir,'team.seed.json'),team('Lead','Ben'));
  const later = await start(t,{app,db,keys});
  assert.match(later.log(),/began with other first rows and keeps its own/);
  assert.doesNotMatch(later.log(),/It begins with/);
  const page = await shown(later.url,lead);
  assert.match(page,/Ana/);
  assert.doesNotMatch(page,/Ben/);
});

test('what fails has a number, and whoever runs the app can look at it with that',{timeout:20000},async t => {
  const dir = await mkdtemp(join(tmpdir(),'shrapnel number '));
  t.after(() => rm(dir,{recursive:true,force:true}));
  const app = join(dir,'share.shr'), db = join(dir,'share.sqlite'), made = join(dir,'report.json');
  await writeFile(app,`app Share

table parts { id: Int, size: Int }

pub(http) spark share(all: Int, people: Int) -> Int:
    needs parts.write
    require all > 0 else "There is nothing to share."
    parts.insert(size: all / people)
    return all / people

page "Share":
    metric "Parts" parts.count()
`);
  const {url,close,log} = await start(t,{app,db});
  const share = async (body,accept = 'application/json') => {
    const response = await fetch(url + '/call/share',{method:'POST',body:JSON.stringify(body),
      headers:{authorization:'Demo device','content-type':'application/json',accept}});
    return [response.status,await response.text()];
  };
  const failed = async body => JSON.parse((await share(body))[1]);
  assert.deepEqual(await failed({all:0,people:1}),{ok:false,error:'There is nothing to share.',code:'invalid_choice',attempt:1});
  assert.deepEqual(await failed({all:9,people:0}),{ok:false,error:'Division by zero',code:'app_fault',attempt:2});
  assert.equal((await failed({all:9,people:0})).attempt,2);
  assert.equal((await failed({all:'x'})).attempt,undefined);
  assert.deepEqual(await share({all:9,people:0},'text/plain'),[422,'Division by zero']);
  assert.deepEqual(await failed({all:9,people:3}),{ok:true,said:[],gives:3});
  await close();
  // The line that it printed is a command that works. A rule needs none.
  const [,command] = log().match(/^Attempt 2 didn't work because of a mistake in the app: Division by zero\n {2}(frag report '.*' 2)$/m);
  assert.doesNotMatch(log(),/Attempt 1/);
  execFileSync('/bin/sh',['-c',command.replace('frag',"'" + bin + "'") + " --out '" + made + "'"]);
  const {reports} = JSON.parse(execFileSync(bin,['reproduce',made,'--json'],{encoding:'utf8'}));
  assert.match(reports[0].drill,/call share\(9, 0\)/);
});
