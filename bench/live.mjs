// Measure real authenticated HTTP requests to a temporary release-mode
// SQLite room. Include fetch, JSON, all checks and the durable commit.
import assert from 'node:assert/strict';
import {stat} from 'node:fs/promises';
import {join} from 'node:path';
import {members,root,send,start} from '../tests/host.mjs';
import {environment} from './build.mjs';

const binary = process.env.SHRAPNEL_BIN || join(root,'target/dist/shrapnel');
const clock = () => process.hrtime.bigint();
const micros = t => Math.round(Number(clock()-t)/1000);
const hooks = [];
const t = {after:f => hooks.push(f)};
const keys = members();
const [reviewer,,agent] = keys.map(m => 'Bearer '+m.key);
const samples = 500;
const results = [];
function stats(name,values) {
  const sorted = values.sort((a,b) => a-b);
  const percentile = p => sorted[Math.ceil(p*sorted.length)-1];
  results.push({case:name,count:values.length,p50_us:percentile(.5),p95_us:percentile(.95)});
}
try {
  const server = await start(t,{binary,keys});
  async function measure(name,auth,input,check,{count=samples,concurrency=1} = {}) {
    const values = [];
    let next = 0;
    await Promise.all(Array.from({length:concurrency},async () => {
      while (next < count) {
        const i = next++;
        const payload = input(i);
        const begin = clock();
        const {body,status} = await send(server.url,auth,payload);
        if (name) values.push(micros(begin));
        assert.equal(status,200,JSON.stringify(body));
        check(body,i);
      }
    }));
    if (name) stats(name,values);
  }
  const view = () => ({op:'view'});
  const observe = () => ({op:'observe'});
  const fresh = body => assert.equal(body.at,0);
  await measure(null,agent,observe,fresh,{count:50});
  await measure('agent_observe',agent,observe,fresh);
  await measure('agent_preview',agent,i => ({
    op:'preview',at:0,choice:'notify',
    fields:{customers:2,minutes:10,message:'CSV exports are failing for two accounts. Preview '+(i+1)+'.'}
  }),body => {
    assert.equal(body.at,0);
    assert.equal(body.committed,false);
    assert.equal(body.changes[0].to,2);
    assert.equal(body.previews[0].effect,'Support.post');
  });
  await measure('proposal_commit',agent,i => ({
    op:'propose',at:i,choice:'notify',
    fields:{customers:2,minutes:10,message:'CSV exports are failing for two accounts. Revision '+(i+1)+'.'}
  }),(body,i) => {
    assert.equal(body.revision,i+1);
    assert.equal(body.reused,false);
    assert.equal(body.event.kind,i ? 'revised':'proposed');
  });
  await measure('review_with_forecast',reviewer,view,body => {
    assert.equal(body.reviews[0].id,samples);
    assert.equal(body.reviews[0].status,'ready');
    assert.equal(body.metrics['Updates sent'],0);
  });
  const poll = () => ({op:'view',since:samples});
  const same = body => assert.equal(body.unchanged,true);
  await measure('unchanged_poll',reviewer,poll,same);
  await measure('unchanged_poll_8_clients',reviewer,poll,same,{count:1000,concurrency:8});
  const {body:commit,status} = await send(server.url,reviewer,{op:'change',room:'main',at:samples,
    id:'approve',action:{kind:'approve',proposal:samples}});
  assert.equal(status,200);
  assert.equal(commit.revision,samples+1);
  const {body:verified} = await send(server.url,reviewer,{op:'verify'});
  assert.ok(verified.verified);
  assert.equal(verified.events,samples+1);
  await server.close();
  const restart = [];
  for (let i = 0; i < 11; i++) {
    const begin = clock();
    const other = await start(t,{binary,keys,db:server.db,restart:true});
    const {body} = await send(other.url,reviewer,view());
    restart.push(micros(begin));
    assert.equal(body.metrics['Updates sent'],1);
    assert.equal(body.at,verified.events);
    assert.deepEqual((await send(other.url,reviewer,{op:'verify'})).body,verified);
    await other.close();
  }
  stats('restart_to_first_view',restart);
  console.log(JSON.stringify({...environment(),binary_bytes:(await stat(binary)).size,
    node:process.version,events:verified.events,sqlite_bytes:(await stat(server.db)).size,results},null,2));
} finally {
  for (const cleanup of hooks) await cleanup();
}
