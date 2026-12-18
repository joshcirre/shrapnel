// End-to-end local fan-out. Time a real proposal until every WebSocket
// listener has fetched and checked its own authorized HTTP view.
import assert from 'node:assert/strict';
import {join} from 'node:path';
import {members,root,send,start} from '../tests/host.mjs';
import {watchSession} from '../integrations/realtime/session.mjs';
import {environment} from './build.mjs';

const binary = process.env.SHRAPNEL_BIN || join(root,'target/dist/frag');
const participants = members();
const subscribers = 8;
const warmup = 10;
const count = 100;
const agent = 'Bearer '+participants[2].key;
const readers = Array.from({length:subscribers},(_,i)=>'Bearer '+participants[i%2].key);
const cleanup = [];
const samples = [];
const connections = [];
const hooks = {after:fn=>cleanup.push(fn)};

async function measure(url) {
  await Promise.all(readers.map(authorization=>{
    const ready = Promise.withResolvers();
    connections.push(watchSession({url,authorization,onCursor:ready.resolve}));
    return ready.promise.then(cursor=>assert.equal(cursor,0));
  }));
  for (let i=0; i<count+warmup; i++) {
    const draft = {op:'propose',at:i,choice:'notify',fields:{
      customers:2,minutes:10,message:'CSV exports are failing for two accounts. Revision '+(i+1)+'.'
    }};
    const begin = performance.now();
    await Promise.all([
      send(url,agent,draft).then(({body})=>assert.equal(body.revision,i+1)),
      ...connections.map(async (sub,index)=>{
        assert.equal(await sub.waitAfter(i),i+1,'A subscriber missed a notification.');
        const {body,status} = await send(url,readers[index],{op:'view',since:i});
        assert.equal(status,200);
        assert.equal(body.cursor,i+1);
        assert.equal(body.reviews[0].id,i+1);
        assert.equal(body.reviews[0].status,'ready');
      })
    ]);
    if (i>=warmup) samples.push(performance.now()-begin);
  }
  const report = (await send(url,readers[0],{op:'verify'})).body;
  assert.equal(report.verified,true);
  assert.equal(report.events,count+warmup);
  samples.sort((a,b)=>a-b);
  const percentile = p=>Math.round(samples[Math.ceil(p*count)-1]*1000);
  console.log(JSON.stringify({...environment(),node:process.version,subscribers,count,warmup,
    verified_events:report.events,p50_us:percentile(0.5),p95_us:percentile(0.95)},null,2));
}

let timer;
try {
  const {url} = await start(hooks,{binary,keys:participants});
  const timeout = new Promise((_,reject)=>{
    timer = setTimeout(()=>reject(new Error('Timed out. Build this checkout with ./frag dist first.')),60000);
  });
  await Promise.race([measure(url),timeout]);
} finally {
  clearTimeout(timer);
  for (const sub of connections) sub.close();
  for (const dispose of cleanup) await dispose();
}
