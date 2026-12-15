import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync,spawn} from 'node:child_process';
import {once} from 'node:events';
import {globSync,readFileSync} from 'node:fs';
import {mkdtemp,rm,writeFile} from 'node:fs/promises';
import {createServer} from 'node:net';
import {join} from 'node:path';
import {backup,DatabaseSync} from 'node:sqlite';
import {root,bin,start,members,send} from './host.mjs';
import {transcript} from './parity.mjs';

const wrangler = process.env.WRANGLER_BIN || 'wrangler';
const env = {...process.env,CI:'true',WRANGLER_SEND_METRICS:'false',WRANGLER_HIDE_BANNER:'true',NO_COLOR:'1'};
delete env.SHRAPNEL_MEMBERS;
async function dev(dir) {
  const net = createServer().listen(0,'127.0.0.1');
  await once(net,'listening');
  const port = net.address().port;
  await new Promise(resolve=>net.close(resolve));
  const child = spawn(wrangler,['dev','--local','--ip','127.0.0.1','--port',String(port),'--config','wrangler.jsonc'],{
    cwd:dir,env,stdio:['ignore','pipe','pipe'],detached:true
  });
  async function close() {
    if (child.exitCode !== null || child.signalCode !== null || !child.pid) return;
    const done = once(child,'exit');
    process.kill(-child.pid,'SIGTERM');
    await done;
  }
  try {
    await new Promise((resolve,reject)=>{
      let log = '';
      const timer = setTimeout(()=>reject(new Error('Timed out waiting for Wrangler. '+log.slice(-500))),30000);
      const data = chunk => {
        log += chunk;
        if (log.includes('Ready on')) {clearTimeout(timer); resolve();}
      };
      child.stderr.on('data',data);
      child.stdout.on('data',data);
      child.on('error',error=>{clearTimeout(timer);reject(error);});
      child.on('exit',status=>{clearTimeout(timer);reject(new Error('Wrangler exited '+status+' '+log.slice(-500)));});
    });
    return {url:'http://127.0.0.1:'+port, close};
  } catch (e) {
    await close();
    throw e;
  }
}
function build(db,dir) {
  return JSON.parse(execFileSync(bin,['--app',db,'worker','--out',dir],{cwd:root}));
}
test('native → SQLite-backed Durable Object → native, with restarts and matching hashes', {timeout:105000},async t => {
  const keys = members();
  const scenario = transcript(keys);
  const host = await start(t,{keys});
  const dir = await mkdtemp(join(root,'target/worker-'));
  try {
    await scenario.seed(host.url);
    const bundle = build(host.db,dir);
    assert.equal(bundle.events,1);
    for (const file of ['program.json','worker.mjs','wrangler.jsonc','web.json','shrapnel.wasm']) {
      const bytes = readFileSync(join(dir,file));
      for (const {key} of keys) assert.ok(!bytes.includes(key));
    }
    const dry = execFileSync(wrangler,['deploy','--dry-run','--config','wrangler.jsonc'],{cwd:dir,env,encoding:'utf8'});
    assert.match(dry,/SharedRoom/);
    await writeFile(join(dir,'.dev.vars'),"SHRAPNEL_MEMBERS='"+JSON.stringify(keys)+"'\n",{mode:0o600});
    const first = await dev(dir);
    let verified;
    try { verified = await scenario.run(host.url,first.url); }
    finally { await first.close(); }
    const second = await dev(dir);
    try { await scenario.resumed(second.url,verified); }
    finally { await second.close(); }

    // The local emulator's physical paths are private to Wrangler. We use
    // its database only in this test and take a consistent SQLite backup.
    const files = globSync('.wrangler/state/**/do/*SharedRoom/*.sqlite',{cwd:dir}).filter(file=>!file.endsWith('metadata.sqlite'));
    assert.equal(files.length,1);
    const original = new DatabaseSync(join(dir,files[0]),{readOnly:true});
    const copy = join(dir,'portable.sqlite');
    try { await backup(original,copy); } finally { original.close(); }
    const report = JSON.parse(execFileSync(bin,['--app',copy,'verify-session'],{cwd:root}));
    assert.deepEqual(report,verified);
    const resumed = await start(t,{keys,db:copy,restart:true});
    const comparison = JSON.parse(execFileSync(bin,['--app','apps/fire-drill/live.shr','compare','--from',copy],{cwd:root}));
    assert.equal(comparison.matches,true);
    assert.deepEqual(comparison.recording,verified);
    try { await scenario.resumed(resumed.url,verified); }
    finally { await resumed.close(); }

    // Re-deploying a different program into the same DO must fail closed.
    build('apps/rollout.shr',dir);
    const wrong = await dev(dir);
    try {
      const refused = await send(wrong.url,'Bearer '+keys[0].key,{op:'view'});
      assert.equal(refused.status,503);
    } finally { await wrong.close(); }
    build(host.db,dir);
    const restored = await dev(dir);
    try { await scenario.resumed(restored.url,verified); }
    finally { await restored.close(); }
  } finally {
    await rm(dir,{recursive:true,force:true});
  }
});
