// Exercise the real CLI and HTTP transport. No model download or provider
// credentials are needed for this deterministic test.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {createServer} from 'node:http';
import {execFile} from 'node:child_process';
import {promisify} from 'node:util';
import {once} from 'node:events';
import {mkdtemp,rm} from 'node:fs/promises';
import {join,resolve} from 'node:path';
import {tmpdir} from 'node:os';

const exec = promisify(execFile);
const bin = resolve('target/debug/shrapnel');
const covered = {needs_deployment:false,needs_ownership:false,needs_timing:false};

async function fixture(t) {
  const dir = await mkdtemp(join(tmpdir(),'junior-test-'));
  const db = join(dir,'test.sqlite');
  const requests = [];
  const replies = [];
  const server = createServer(async (req,res) => {
    let raw = '';
    for await (const chunk of req) raw+=chunk;
    requests.push({url:req.url,body:raw ? JSON.parse(raw) : null});
    const reply = replies.shift();
    if (reply === 'redirect') {
      res.writeHead(307,{location:'/never'});
    } else if (reply === undefined) {
      res.writeHead(503);
    } else {
      res.writeHead(200,{'Content-Type':'application/json'});
      res.write(JSON.stringify({choices:[{finish_reason:'stop',message:{content:JSON.stringify(reply)}}]}));
    }
    res.end();
  });
  server.listen(0,'127.0.0.1');
  await once(server,'listening');
  t.after(async () => {
    server.closeAllConnections();
    await new Promise(done=>server.close(done));
    await rm(dir,{recursive:true,force:true});
  });
  const ask = async (...args) => {
    const result = await exec('./junior',[...args,'--db',db,'--port',String(server.address().port),'--json'],{
      env:{...process.env,SHRAPNEL_BIN:bin},timeout:10000
    });
    return JSON.parse(result.stdout);
  };
  const shr = async (...args) => JSON.parse((await exec(bin,['--app',db,...args])).stdout);
  return {ask,shr,replies,requests};
}

test('a model chooses a lookup, reads its result, and reaches a separate approval gate',async t => {
  const {ask,shr,replies,requests} = await fixture(t);
  replies.push({intent:'Question',source:'Release'},{...covered,needs_ownership:true},{answerable:true,next_step:'Compare worker counts.'});
  const pending = await ask('ask','43','Who owns the last release?');
  assert.equal(requests.length,3);
  for (const {url,body} of requests) {
    assert.equal(url,'/v1/chat/completions');
    assert.deepEqual(body.messages.map(m=>m.role),['system','user']);
    assert.equal(body.response_format.json_schema.schema.additionalProperties,false);
    assert.doesNotMatch(JSON.stringify(body),/#exports|#checkout|4810|last_reply|Chat\.post|Review\.approve/);
  }
  assert.doesNotMatch(requests[0].body.messages[1].content,/Data Platform|v28/);
  assert.match(requests[1].body.messages[1].content,/v28/);
  assert.doesNotMatch(requests[1].body.messages[1].content,/Data Platform/);
  assert.match(requests[2].body.messages[1].content,/Data Platform/);
  assert.equal(pending.wait.provider,'approval');
  assert.equal(pending.wait.args.channel,'#exports');
  assert.deepEqual(await ask('continue','1'),pending);
  const accepted = await shr('resume','1','--step','4','true');
  assert.equal(accepted.entry.effects[0].preview,true);
  assert.deepEqual(accepted.entry.effects[0].args,pending.wait.args);
  assert.equal((await shr('replay','1')).reused,4);
  assert.equal(requests.length,3);
});

test('failed inference can restart on the same step and cannot change the reply schema',async t=>{
  const {ask,shr,replies,requests} = await fixture(t);
  replies.push({intent:'Question',source:'Trace'});
  await assert.rejects(ask('ask','42','Which span was slow?'),err=>err.stderr.includes('HTTP 503'));
  const paused = await shr('runs','1');
  assert.equal(paused.wait.step,2);
  replies.push({...covered,approved:true});
  await assert.rejects(ask('continue','1'),err=>err.stderr.includes('Invalid reply'));
  assert.deepEqual(await shr('runs','1'),paused);
  replies.push('redirect');
  await assert.rejects(ask('continue','1'));
  assert.deepEqual(await shr('runs','1'),paused);
  replies.push(covered,{answerable:true,next_step:'Compare token refresh timings.'});
  const pending = await ask('continue','1');
  assert.equal(pending.wait.step,4);
  assert.match(pending.wait.args.body,/4810/);
  assert.equal(requests.length,6);
  assert.deepEqual(requests[1],requests[2]);
  assert.deepEqual(requests[2],requests[4]);
  assert.ok(requests.every(r=>r.url==='/v1/chat/completions'));
});
