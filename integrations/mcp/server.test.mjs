import {test} from 'node:test';
import {join} from 'node:path';
import {recoverySite} from '../../tests/web-fixtures.mjs';
import assert from 'node:assert/strict';
import {fileURLToPath} from 'node:url';
import {Client} from '@modelcontextprotocol/client';
import {StdioClientTransport} from '@modelcontextprotocol/client/stdio';
import {start, send, members} from '../../tests/host.mjs';

test('MCP recovery exposes only the installed run and no room credentials',async t=>{
  const client=new Client({name:'recovery-test',version:'1.0.0'});
  const project=fileURLToPath(new URL('../../',import.meta.url));
  const transport=new StdioClientTransport({
    command:process.execPath,
    env:{SHR_PLAYBACK_WASM:join(recoverySite(),'assets/playback.wasm')},
    args:[project+'integrations/mcp/server.mjs','--recover',join(recoverySite(),'example.shrun'),
      'b41a222e39f35241f4f0341d7668a60d23ff129e705a39f05783b9cb62082ca2']
  });
  t.after(()=>client.close());
  await client.connect(transport);
  const {tools}=await client.listTools();
  assert.deepEqual(tools.map(t=>t.name),['shrapnel_inspect']);
  assert.equal(tools[0].annotations.readOnlyHint,true);
  const call=args=>client.callTool({name:'shrapnel_inspect',arguments:args});
  assert.equal((await call({through:1})).structuredContent.next,'Model.fix');
  const {structuredContent:decision}=await call({});
  assert.equal(decision.repairedBlock,3);
  assert.equal(decision.proposed.path,'alerts.mjs');
  assert.equal((await call({approve:true})).isError,true);
});

async function launch(t,url,key) {
  const client = new Client({name:'room-integration-test',version:'1.0.0'});
  const transport = new StdioClientTransport({
    command: process.execPath,
    args:[fileURLToPath(new URL('./server.mjs',import.meta.url)),...key ? [] : ['--demo']],
    env:{SHRAPNEL_URL:url,...key ? {SHRAPNEL_AGENT_KEY:key} : {}}
  });
  t.after(() => client.close());
  await client.connect(transport);
  const {tools} = await client.listTools();
  assert.deepEqual(tools.map(t=>t.name).sort(),['shrapnel_observe','shrapnel_preview','shrapnel_propose']);
  assert.equal(tools.find(t=>t.name==='shrapnel_observe').annotations.readOnlyHint,true);
  assert.equal(tools.find(t=>t.name==='shrapnel_preview').annotations.readOnlyHint,true);
  assert.doesNotMatch(JSON.stringify(tools),/Authorization|SHRAPNEL_AGENT_KEY|Bearer /);
  return (name,args={}) => client.callTool({name:'shrapnel_'+name,arguments:args});
}

test('a real MCP client observes, submits, retries, sees stale evidence and revises without review powers',async t => {
  const {url} = await start(t);
  const tool = await launch(t,url);
  const observe = async () => (await tool('observe')).structuredContent;
  const view = await observe();
  assert.equal(view.at,0);
  assert.match(view.evidence.join(' '),/Synthetic monitor/);
  assert.deepEqual(view.facts.Account[2],{customer:false,failures:480,name:'export-probe'});
  assert.equal(view.choices[0].fields[0].default,2);
  assert.equal(view.choices[0].mode,'propose');
  const input = {at:0,choice:1,fields:{customers:2,minutes:10,message:'Exports are failing.'}};
  assert.equal((await tool('propose',{...input,action:'approve'})).isError,true);
  assert.equal((await tool('propose',input)).structuredContent.event.kind,'proposed');
  assert.equal((await tool('propose',input)).structuredContent.reused,true);
  const human = (at,action) => send(url,'Demo lead',{op:'change',id:'lead-'+at,at,room:'main',action});
  assert.equal((await human(1,{kind:'choose',choice:'late_batch'})).status,200);
  const failed = await tool('propose',{...input,at:1});
  assert.equal(failed.isError,true);
  assert.equal(JSON.parse(failed.content[0].text).code,'stale_checkpoint');
  const updated = await observe();
  assert.equal(updated.reviews[0].status,'stale');
  assert.equal(updated.choices[0].fields[0].default,3);
  const next = await tool('propose',{...input,at:updated.at,fields:{...input.fields,customers:3}});
  assert.equal(next.structuredContent.event.kind,'revised');
  assert.equal((await human(3,{kind:'approve',proposal:3})).status,200);
  assert.equal((await observe()).metrics['Accounts reported'],3);
});

test('server rejects a reviewer credential even when accidentally installed for the agent',async t => {
  const keys = members();
  const {url} = await start(t,{keys});
  const tool = await launch(t,url,keys[0].key);
  for (const response of [await tool('observe'),await tool('preview',{at:0,choice:1}),await tool('propose',{at:0,choice:1})]) {
    assert.equal(response.isError,true);
    assert.equal(JSON.parse(response.content[0].text).code,'agent_required');
    assert.ok(!JSON.stringify(response).includes(keys[0].key));
  }
  assert.equal((await send(url,'Bearer '+keys[0].key,{op:'view'})).body.revision,0);
});

test('a preview has what the app says to whoever approves it',async t => {
  const {url} = await start(t,{app:'tests/fixtures/repairs/repairs.shr'});
  const tool = await launch(t,url);
  const lead = async action => {
    const {body:{at}} = await send(url,'Demo lead',{op:'view'});
    const {body} = await send(url,'Demo lead',{op:'change',id:'lead-'+at,at,room:'main',action});
    return body.said;
  };
  const bike = {item:'bike',owner:'Ana',due:null,urgent:false};
  assert.deepEqual(await lead({kind:'choose',choice:'take_in',fields:bike}),['Write 1 on the bike.']);
  await lead({kind:'choose',choice:'finish'});
  await lead({kind:'choose',choice:'collect'});
  const said = ['The bike of Ana is gone from the list.'];
  const draft = {at:3,choice:1};
  assert.deepEqual((await tool('preview',draft)).structuredContent.said,said);
  const {structuredContent:receipt} = await tool('propose',draft);
  assert.ok(!('said' in receipt));
  assert.deepEqual(await lead({kind:'approve',proposal:receipt.revision}),said);
});

test('a typed decision preserves false and limits the team to its enum',async t => {
  const {url} = await start(t,{app:'src/templates/inbox.shr'});
  const tool = await launch(t,url);
  const observe = async () => (await tool('observe')).structuredContent;
  const first = await observe();
  assert.equal(first.facts.Ticket[0].number,42);
  assert.deepEqual(first.choices[0].fields[0].options,['Identity','Payments','Platform']);
  assert.equal(first.choices[0].fields[1].default,false);
  const draft = {at:first.at,choice:1,fields:{team:'Payments',urgent:false}};
  const trial = (await tool('preview',draft)).structuredContent;
  assert.equal(trial.committed,false);
  assert.equal(trial.previews[0].args.ticket,42);
  assert.deepEqual(await observe(),first);
  const invalid = await tool('propose',{...draft,fields:{...draft.fields,team:'Marketing'}});
  assert.equal(invalid.isError,true);
  assert.equal(JSON.parse(invalid.content[0].text).field,'team');
  assert.equal((await tool('propose',draft)).structuredContent.revision,1);
  const {reviews} = await observe();
  assert.equal(reviews[0].detail,'#42 · 1 affected');
  assert.equal(reviews[0].fields[1].value,false);
});

test('an agent picks a row, enters an amount and a date, and leaves the rest empty',async t => {
  process.env.SHRAPNEL_NOW = '2026-12-24T09:00';
  t.after(() => delete process.env.SHRAPNEL_NOW);
  const {url} = await start(t,{app:'tests/fixtures/lending/desk.shr'});
  const tool = await launch(t,url);
  const view = (await tool('observe')).structuredContent;
  assert.deepEqual([view.now,view.decimals],['2026-12-24T09:00:00',{'Worth out there':2}]);
  const form = view.choices.at(-1);
  const [item,friend,due,by,note,value] = form.fields;
  assert.deepEqual([item,due,by,note,value].map(it => it.kind),['Text','Date','Time','Text','Int']);
  assert.deepEqual(friend.choices[1],{value:2,label:'Ben'});
  assert.deepEqual([due.default,due.optional,value.decimals],['2027-01-07',true,2]);
  const fields = {item:'Saw',friend:2,due:'2027-02-01',back_by:'17:30',note:null,value:1250};
  const draft = {at:view.at,choice:form.number,fields,offer:form.form_id};
  const wrong = await tool('propose',{...draft,fields:{...fields,due:'2027-02-30'}});
  assert.equal(JSON.parse(wrong.content[0].text).field,'due');
  const forecast = (await tool('preview',draft)).structuredContent;
  assert.deepEqual(forecast.changes,[{metric:'Worth out there',from:13400,to:14650,decimals:2}]);
  assert.equal((await tool('propose',draft)).structuredContent.revision,1);
});
