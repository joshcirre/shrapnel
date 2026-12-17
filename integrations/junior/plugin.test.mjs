import {test} from 'node:test';
import {join} from 'node:path';
import {playerFile,recoverySite} from '../../tests/web-fixtures.mjs';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {execFileSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';
import {PluginToolInputError} from '@sentry/junior-plugin-api';
import {fireDrillPlugin,shrapnelRoomPlugin,shrapnelRecoveryPlugin} from './index.mjs';
import {start,members,send} from '../../tests/host.mjs';

const root = fileURLToPath(new URL('../../',import.meta.url));
const html = readFileSync(playerFile(),'utf8');
const plugin = fireDrillPlugin({html});
const tool = plugin.hooks.tools().play;
const invoke = data => tool.execute(tool.prepareArguments(data));
const play = (picks,runJson) => invoke({exercise:'Checkout',picks,runJson});

test('Junior can inspect a pinned repair without the source table, tools or approval power',async()=>{
  const options={
    wasm:readFileSync(join(recoverySite(),'assets/playback.wasm')),
    checkpoint:readFileSync(join(recoverySite(),'example.shrun')),
    digest:'b41a222e39f35241f4f0341d7668a60d23ff129e705a39f05783b9cb62082ca2'
  };
  const tools=shrapnelRecoveryPlugin(options).hooks.tools();
  assert.deepEqual(Object.keys(tools),['inspect']);
  const call=args=>tools.inspect.execute(tools.inspect.prepareArguments(args));
  const failure=await call({through:0});
  assert.equal(failure.next,'Model.diagnose');
  assert.equal(failure.repairedBlock,3);
  assert.equal(failure.cause,undefined);
  assert.equal((await call({through:1})).proposed,undefined);
  const decision=await call({});
  assert.equal(decision.next,'Review.approve');
  assert.equal(decision.proposed.after,'return errors >= 5;');
  assert.doesNotMatch(JSON.stringify(decision),/export function|check\.mjs|instruction|grants/);
  assert.deepEqual(tools.inspect.privateTraceResult(decision),{through:2,available:2});
  for(const args of [{through:3},{approve:true},{path:'/tmp/other'}]) {
    assert.throws(()=>tools.inspect.prepareArguments(args));
  }
  assert.throws(()=>shrapnelRecoveryPlugin({...options,digest:'a'.repeat(64)}),/verified/);
});

test('Junior can run every supplied example in the same artifact as a person',async () => {
  const apps = JSON.parse(html.split('id="manifest">')[1].split('</script>')[0]).apps;
  for (const app of apps) {
    const exercise = app.workspace;
    for (const run of Object.values(app.runs)) {
      const picks = [];
      let frame = await invoke({exercise});
      for (const decision of run.steps) {
        const path = root+'tests/fixtures/fire-drill/'+exercise.toLowerCase()+'.shr';
        const cli = JSON.parse(execFileSync(root+'target/debug/frag',
          ['--app',path,'play','--agent',...picks.map(String)]));
        const next = cli.choices.findIndex(c=>c.decision.action === decision.action &&
          Object.entries(c.decision.args || {}).every(([key,value]) => decision.args[key] === value));
        assert.ok(next >= 0);
        assert.equal(frame.choices[next].label,cli.choices[next].label);
        picks.push(next+1);
        const fields = frame.choices[next].fields?.map(f=>[f.name,decision.args[f.name]]);
        frame = await invoke({exercise,picks:[next+1],runJson:frame.runJson,
          fields:fields && Object.fromEntries(fields)});
      }
      assert.deepEqual(JSON.parse(frame.runJson),run);
      assert.deepEqual(frame.choices,[]);
      assert.ok(Object.keys(frame.metrics).length);
    }
  }
});

test('a Junior form exposes only editable inputs and rejects a changed incident ID', async () => {
  const exercise = 'Impact';
  const {runJson,choices} = await invoke({exercise,picks:[1]});
  assert.deepEqual(choices[0].fields.map(f=>[f.name,f.kind]),[
    ['accounts','Int'],['minutes','Int'],['message','Text']
  ]);
  const send = fields=>invoke({exercise,runJson,picks:[1],fields});
  const values = {accounts:2,minutes:10,message:'Two accounts affected.'};
  await assert.rejects(send({...values,id:900}),PluginToolInputError);
  await assert.rejects(send({...values,minutes:90}),/between 1 and 60/);
  await assert.rejects(send({...values,message:'  '}),/Enter text/);
  assert.equal((await send(values)).metrics['Count error'],0);
});

test('browser handoff, isolation, compact evidence and invalid choices', async () => {
  const first = await play([]);
  assert.doesNotMatch(JSON.stringify(first),/Payment captured|Reconcile|actual|based_on|source|confirmed/);
  const prefix = await play([2]);
  assert.match(prefix.evidence.join(' '),/Payment captured/);
  const result = await play([2,2],prefix.runJson);
  assert.equal(result.metrics['Duplicate charges'],0);
  assert.deepEqual(result,await play([2,2,2]));
  assert.deepEqual(await play([]),first);
  assert.deepEqual(tool.privateTraceResult(result),{decisions:3,complete:true});
  await assert.rejects(play([4]),PluginToolInputError);
  await assert.rejects(play([],'null'),PluginToolInputError);
  await assert.rejects(invoke({exercise:'Handoff',runJson:prefix.runJson}),PluginToolInputError);
  assert.throws(()=>tool.prepareArguments({exercise:'Checkout',source:'untrusted'}));
})

test('an agent can propose only the offered change, and can follow a human review across a restart',async t => {
  const keys = members();
  const {url,db,close} = await start(t,{keys});
  const live = (url,key=keys[2].key) => shrapnelRoomPlugin({url,key}).hooks.tools();
  const {observe,preview,propose} = live(url);
  const call = (tool,args = {}) => tool.execute(tool.prepareArguments(args));
  assert.throws(() => observe.prepareArguments({url:'https://example.org',room:'other'}));
  const first = await call(observe);
  assert.equal(first.at,0);
  assert.deepEqual(first.facts.Account.filter(row => row.customer).map(row => row.name),['Canyon Bikes','Marble Studio']);
  assert.equal(first.choices[0].fields[0].default,2);
  assert.doesNotMatch(JSON.stringify(first),/late_batch|handoff|elements|fingerprint/);
  assert.deepEqual(observe.privateTraceResult(first),{checkpoint:0,choices:1,pending:0});
  const fields = {customers:2,minutes:10,message:'Checking export failures.'};
  const draft = {at:first.at,choice:first.choices[0].number,fields};
  const forecast = await call(preview,draft);
  assert.equal(forecast.committed,false);
  assert.deepEqual(forecast.previews[0].args,fields);
  assert.deepEqual(preview.privateTraceResult(forecast),{checkpoint:0,changes:2,previews:1});
  assert.deepEqual(await call(observe),first);
  assert.throws(() => propose.prepareArguments({...draft,role:'reviewer'}));
  await assert.rejects(call(propose,{...draft,fields:{...fields,customers:500}}),/Exclude the monitor/);
  await assert.rejects(call(live(url,keys[0].key).propose,draft),err=>err.reason==='agent_required');
  const result = await call(propose,draft);
  assert.deepEqual(propose.privateTraceResult(result),{checkpoint:1,kind:'proposed',reused:false});
  assert.equal((await call(observe)).metrics['Updates sent'],0);
  await close();
  const next = await start(t,{db,keys,restart:true});
  const resumed = live(next.url);
  assert.equal((await call(resumed.propose,draft)).reused,true);
  assert.equal((await send(next.url,'Bearer '+keys[0].key,{op:'change',room:'main',at:1,id:'feedback',
    action:{kind:'reject',proposal:1,reason:'Include affected accounts.'}})).status,200);
  const latest = await call(resumed.observe);
  assert.equal(latest.history.at(-1).reason,'Include affected accounts.');
  assert.equal(latest.reviews.length,0);
  await assert.rejects(call(resumed.propose,{...draft,at:1}),err=>err.reason==='stale_checkpoint');
});

test('agent origin and credentials are selected outside tool input',() => {
  const key = members()[2].key;
  for (const url of ['http://outside.invalid','https://name:secret@example.org','https://example.org/something','file:///']) {
    assert.throws(() => shrapnelRoomPlugin({url,key}));
  }
  assert.throws(() => shrapnelRoomPlugin({url:'https://example.org',demo:true}));
  assert.throws(() => shrapnelRoomPlugin({url:'http://localhost:7316',demo:true,key}));
  assert.throws(() => shrapnelRoomPlugin({url:'http://localhost:7316',room:'wrong/room',key}));
});

test('Junior sees typed evidence and can submit a genuine false boolean',async t => {
  const {url} = await start(t,{app:'src/templates/inbox.shr'});
  const {observe,propose} = shrapnelRoomPlugin({url,demo:true}).hooks.tools();
  const call = (tool,args = {}) => tool.execute(tool.prepareArguments(args));
  const data = await call(observe);
  const [team,urgent] = data.choices[0].fields;
  assert.equal(team.kind,'Enum');
  assert.deepEqual(team.options,['Identity','Payments','Platform']);
  assert.equal(urgent.kind,'Bool');
  assert.equal(urgent.default,false);
  const draft = {at:data.at,choice:1,fields:{team:'Payments',urgent:false}};
  await assert.rejects(call(propose,{...draft,fields:{...draft.fields,urgent:'false'}}),/Choose yes or no/);
  assert.equal((await call(propose,draft)).revision,1);
  assert.equal((await call(observe)).reviews[0].fields[1].value,false);
});
