import {test} from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {execFileSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';
import {PluginToolInputError} from '@sentry/junior-plugin-api';
import {fireDrillPlugin} from './index.mjs';

const root = fileURLToPath(new URL('../../',import.meta.url));
const html = readFileSync(root+'site/index.html','utf8');
const plugin = fireDrillPlugin({html});
const tool = plugin.hooks.tools().play;
const invoke = data => tool.execute(tool.prepareArguments(data));
const play = (picks,runJson) => invoke({exercise:'Checkout',picks,runJson});

test('Junior can run every supplied example in the same artifact as a person',async () => {
  const apps = JSON.parse(html.split('id="manifest">')[1].split('</script>')[0]).apps;
  for (const app of apps) {
    const exercise = app.workspace;
    for (const run of Object.values(app.runs)) {
      const picks = [];
      let frame = await invoke({exercise});
      for (const decision of run.steps) {
        const path = root+'apps/fire-drill/'+exercise.toLowerCase()+'.shr';
        const cli = JSON.parse(execFileSync(root+'target/debug/shrapnel',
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
