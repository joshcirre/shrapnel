// The Worker's own code with Node's SQLite under it, for what depends on the
// time and for answers that have to be the native server's. worker.mjs runs the
// same bundle in workerd.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {readFileSync} from 'node:fs';
import {mkdtemp,rm} from 'node:fs/promises';
import {registerHooks} from 'node:module';
import {DatabaseSync} from 'node:sqlite';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath,pathToFileURL} from 'node:url';
import {root,members,start,send as ask} from './host.mjs';

const platform = `export class DurableObject { constructor(ctx,env) { this.ctx = ctx; this.env = env; } }`;
registerHooks({
  resolve: (name,from,next) => name === 'cloudflare:workers' ? {url:name,shortCircuit:true} : next(name,from),
  load(url,from,next) {
    const code = source => ({format:'module',source,shortCircuit:true});
    if (url === 'cloudflare:workers') return code(platform);
    if (url.endsWith('.json')) return code('export default ' + readFileSync(fileURLToPath(url),'utf8'));
    if (url.endsWith('.wasm')) {
      const path = JSON.stringify(fileURLToPath(url));
      return code(`import {readFileSync} from 'node:fs'; export default new WebAssembly.Module(readFileSync(${path}));`);
    }
    return next(url,from);
  }
});
globalThis.WebSocketRequestResponsePair = class {};

function storage() {
  const db = new DatabaseSync(':memory:');
  const sql = {
    exec(query,...values) {
      const rows = db.prepare(query).all(...values);
      return Object.assign(rows,{toArray:() => rows,one:() => rows[0]});
    }
  };
  return {sql,transactionSync(work) {
    db.exec('BEGIN');
    const result = work();
    db.exec('COMMIT');
    return result;
  }};
}

async function host(t,app,keys) {
  const dir = await mkdtemp(join(tmpdir(),'shrapnel-worker-'));
  t.after(() => rm(dir,{recursive:true,force:true}));
  execFileSync(join(root,'frag'),['--app',app,'worker','--out',dir],{cwd:root});
  const {default:worker,SharedRoom} = await import(pathToFileURL(join(dir,'worker.mjs')));
  const env = {SHRAPNEL_MEMBERS:JSON.stringify(keys)};
  const ctx = {storage:storage(),getWebSockets:() => [],setWebSocketAutoResponse() {}};
  const open = () => {
    const room = new SharedRoom(ctx,env);
    env.ROOM = {getByName:() => room};
  };
  const post = async (body,key,more) => {
    const headers = {Authorization:'Bearer ' + key,'Content-Type':'application/json',...more};
    const request = new Request('https://room.example/api',{method:'POST',headers,body:JSON.stringify(body)});
    const response = await worker.fetch(request,env);
    return {status:response.status,body:await response.json()};
  };
  return {worker,env,ctx,open,post};
}

test('a Worker gives each person the date of where they are, and replays it',async t => {
  const keys = members();
  const {worker,env,ctx,open,post} = await host(t,'tests/fixtures/lending/desk.shr',keys);
  const send = async (body,offset) => {
    const more = offset === undefined ? {} : {'X-Shrapnel-Offset':offset};
    const {status,body:reply} = await post(body,keys[0].key,more);
    assert.equal(status,200,JSON.stringify(reply));
    return reply;
  };
  t.mock.timers.enable({apis:['Date'],now:new Date('2026-12-24T23:30:00Z')});
  open();
  const moments = [];
  for (const offset of [undefined,'120','-600','nonsense','9999','900','1e2']) {
    moments.push((await send({op:'view'},offset)).now);
  }
  const here = '2026-12-24T23:30:00';
  assert.deepEqual(moments,[here,'2026-12-25T01:30:00','2026-12-24T13:30:00',here,here,here,here]);

  const view = await send({op:'view'},'120');
  const form = view.choices.at(-1);
  assert.equal(form.fields.find(it => it.name === 'due').default,'2027-01-08');
  const fields = {item:'Saw',friend:3,due:null,back_by:'17:30',note:null,value:1250};
  await send({op:'change',room:'main',at:view.at,id:'saw',offer:form.offer,
    action:{kind:'choose',choice:form.number,fields}},'120');
  const [{event}] = ctx.storage.sql.exec('SELECT event FROM turns');
  assert.equal(JSON.parse(event).clock.now,'2026-12-25T01:30:00');

  // A new object reads the journal back on a later day.
  t.mock.timers.setTime(Date.parse('2027-03-01T12:00:00Z'));
  open();
  assert.equal((await send({op:'verify'})).events,1);
  assert.equal((await send({op:'view'})).metrics['Worth out there'],14650);
  // Asking for live updates looks at the room too.
  const headers = {Authorization:'Bearer ' + keys[0].key};
  const watch = await worker.fetch(new Request('https://room.example/watch',{method:'POST',headers}),env);
  assert.equal(watch.status,200,await watch.text());
});

test('a Worker does and says what the native server does',async t => {
  const keys = members();
  const app = 'tests/fixtures/repairs/repairs.shr';
  const {open,post} = await host(t,app,keys);
  const {url} = await start(t,{app,keys});
  open();
  const both = async (body,{key} = keys[0]) => {
    const native = await ask(url,'Bearer ' + key,body);
    delete native.body.refused;
    assert.deepEqual(await post(body,key),{status:native.status,body:native.body});
    return native.body;
  };
  let turn = 0;
  const choose = async (label,detail,fields = {}) => {
    const {at,choices} = await both({op:'view'});
    const {number:choice,form_id:offer} = choices.find(it => it.label === label && it.detail === detail);
    const body = {op:'change',room:'main',at,id:'turn-' + ++turn,offer,action:{kind:'choose',choice,fields}};
    return {body,...await both(body)};
  };
  const take = await choose('Take in',undefined,{item:'bike',owner:'Ana',due:null,urgent:true});
  assert.deepEqual(take.said,['That is € 10.00 more, for today.','Write 1 on the bike.']);
  const cheap = await choose('Add work 1',undefined,{text:'Gift',cents:-100});
  assert.equal(cheap.error,'€ -1.00 is no price.');
  await choose('Finish','bike');
  const paid = await choose('Collect','bike');
  assert.deepEqual(paid.said,['Ana pays € 10.00.']);

  const draft = {at:paid.revision,choice:'clear'};
  const gone = ['The bike of Ana is gone from the list.'];
  assert.deepEqual((await both({op:'preview',...draft},keys[2])).said,gone);
  const {revision} = await both({op:'propose',...draft},keys[2]);
  const approve = {op:'change',room:'main',at:revision,id:'yes',action:{kind:'approve',proposal:revision}};
  assert.deepEqual((await both(approve)).said,gone);
  // A new object knows what it said last.
  open();
  assert.deepEqual((await both(approve)).said,gone);
  assert.equal((await both(take.body)).said,undefined);
  await both({op:'verify'});
  assert.deepEqual((await both({op:'view'})).metrics,{Repairs:0,'To collect':0});

  // The way back is the same, after a restart too, and gives out no ID twice.
  const undo = async (id,way = 'undo') => {
    const view = await both({op:'view'});
    return both({op:'change',room:'main',at:view.at,id,action:{kind:'undo',to:view[way]?.to ?? 0}});
  };
  assert.equal((await undo('not-a-draft')).code,'no_undo');
  await choose('Take in',undefined,{item:'kettle',owner:'Ben',due:null,urgent:false});
  open();
  assert.equal((await undo('back')).event.kind,'undone');
  assert.equal((await both({op:'view'})).metrics.Repairs,0);
  open();
  assert.equal((await both({op:'view'})).redo.label,'Take in');
  await both({op:'verify'});
  const again = await choose('Take in',undefined,{item:'lamp',owner:'Cleo',due:null,urgent:false});
  assert.deepEqual(again.said,['Write 3 on the lamp.']);
});
