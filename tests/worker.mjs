import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {readFileSync} from 'node:fs';
import {mkdtemp,rm,writeFile} from 'node:fs/promises';
import {join} from 'node:path';
import {root,bin,start,members,send} from './host.mjs';
import {transcript} from './parity.mjs';
import {checkExpiry,checkWatch,ticket,upgrade,listen} from './watch-contract.mjs';
import {dev,env,wrangler} from './workerd.mjs';

function build(db,dir) {
  return JSON.parse(execFileSync(bin,['--app',db,'worker','--out',dir],{cwd:root}));
}
test('native → SQLite-backed Durable Object → native, with restarts and matching hashes', {timeout:105000},async t => {
  const keys = members({withExport:true});
  const scenario = transcript(keys);
  const host = await start(t,{keys});
  const dir = await mkdtemp(join(root,'target/worker-'));
  try {
    await scenario.seed(host.url);
    const bundle = build(host.db,dir);
    assert.equal(bundle.events,1);
    for (const file of ['program.json','worker.mjs','watch.mjs','wrangler.jsonc','web.json','shrapnel.wasm']) {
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
    const input = join(dir,'review.json');
    try {
      await scenario.resumed(second.url,verified);
      const page = await send(second.url,'Bearer '+keys[0].key,
        {op:'recording',after:0,through:verified.events,digest:verified.digest});
      assert.equal(page.status,200);
      await writeFile(input,JSON.stringify(page.body),{mode:0o600});
    }
    finally { await second.close(); }

    // Use the same authenticated download as a hosted Worker. No special
    // access to the emulator's private storage or platform account.
    const copy = join(dir,'portable.sqlite');
    const restoredInput = JSON.parse(execFileSync(bin,['--app','tests/fixtures/fire-drill/live.shr','restore',
      '--from',input,'--out',copy,'--expect-digest',verified.digest],{cwd:root}));
    assert.deepEqual(restoredInput.journal,verified);
    const report = JSON.parse(execFileSync(bin,['--app',copy,'verify-session'],{cwd:root}));
    assert.deepEqual(report,verified);
    const resumed = await start(t,{keys,db:copy,restart:true});
    const comparison = JSON.parse(execFileSync(bin,['--app','tests/fixtures/fire-drill/live.shr','compare','--from',copy],{cwd:root}));
    assert.equal(comparison.matches,true);
    assert.deepEqual(comparison.recording,verified);
    try { await scenario.resumed(resumed.url,verified); }
    finally { await resumed.close(); }

    // Re-deploying a different program into the same DO must fail closed.
    build('tests/fixtures/rollout.shr',dir);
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

test('Durable Object watch survives restart and invalidates tickets on key rotation', {timeout:105000}, async () => {
  const keys = members();
  const dir = await mkdtemp(join(root,'target/worker-watch-'));
  const configure = group => writeFile(join(dir,'.dev.vars'),"SHRAPNEL_MEMBERS='"+JSON.stringify(group)+"'\n",{mode:0o600});
  try {
    build('tests/fixtures/fire-drill/live.shr',dir);
    await configure(keys);
    const first = await dev(dir);
    let verified, pending;
    try {
      verified = await checkWatch(first.url,keys);
      pending = await ticket(first.url,'Bearer '+keys[0].key);
    } finally {await first.close();}
    const rotated = members();
    await configure(rotated);
    const second = await dev(dir);
    try {
      assert.equal(await upgrade(second.url,pending),401);
      const lead = 'Bearer '+rotated[0].key;
      const peer = listen(second.url,await ticket(second.url,lead));
      try {
        await peer.expect(0,verified.events);
        assert.deepEqual((await send(second.url,lead,{op:'verify'})).body,verified);
      } finally {peer.socket.close();}
    } finally {await second.close();}
  } finally {await rm(dir,{recursive:true,force:true});}
});

test('idle Worker streams resume while unclaimed watch tickets expire', {timeout:55000},async ()=>{
  const keys = members();
  const dir = await mkdtemp(join(root,'target/worker-idle-'));
  try {
    build('tests/fixtures/fire-drill/live.shr',dir);
    await writeFile(join(dir,'.dev.vars'),"SHRAPNEL_MEMBERS='"+JSON.stringify(keys)+"'\n",{mode:0o600});
    const local = await dev(dir);
    try {await checkExpiry(local.url,keys);}
    finally {await local.close();}
  } finally {await rm(dir,{recursive:true,force:true});}
});
