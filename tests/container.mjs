import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {copyFile,mkdtemp,rm} from 'node:fs/promises';
import {join} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
import {start,root,bin,members} from './host.mjs';
import {transcript} from './parity.mjs';
import {listen,ticket} from './watch-contract.mjs';

const docker = (args,env=process.env) => execFileSync('docker',args,{cwd:root,env,encoding:'utf8'}).trim();
const image = process.env.SHRAPNEL_IMAGE || 'shrapnel:local';

async function container(dir,keys,run) {
  const id = docker(['run','--rm','--detach','--read-only','--tmpfs','/desk/apps:ro',
    '--user',process.getuid()+':'+process.getgid(),'-v',dir+':/work','-p','127.0.0.1::7316',
    '-e','SHRAPNEL_MEMBERS',image,'--app','/work/portable.sqlite','serve','--container'],
    {...process.env,SHRAPNEL_MEMBERS:JSON.stringify(keys)});
  try {
    const url = 'http://'+docker(['port',id,'7316/tcp']);
    assert.ok(url.startsWith('http://127.0.0.1:'));
    for (let attempt=0;attempt<50;attempt++) {
      const res = await fetch(url+'/health',{signal:AbortSignal.timeout(500)}).catch(()=>null);
      if (res?.ok) return await run(url);
      await delay(100);
    }
    throw new Error('Container failed to start.');
  } finally {
    docker(['stop','--time','2',id]);
  }
}

test('a container can resume, share, persist and package a session with all source files hidden',async t => {
  const keys = members({withExport:true});
  const scenario = transcript(keys);
  const host = await start(t,{keys});
  await scenario.seed(host.url);
  const dir = await mkdtemp(join(root,'target/oci-'));
  const copy = join(dir,'portable.sqlite');
  try {
    // No writer can run between this completed request and the copy.
    await copyFile(host.db,copy);
    const result = await container(dir,keys,url=>scenario.run(host.url,url,{attempts:true}));
    await container(dir,keys,async url=>{
      const peer = listen(url,await ticket(url,'Bearer '+keys[0].key));
      try {
        await peer.expect(0,result.events);
        await scenario.resumed(url,result);
      } finally {peer.socket.close();}
    });
    const report = JSON.parse(execFileSync(bin,['--app',copy,'verify-session'],{cwd:root}));
    assert.deepEqual(report,result);
    const bundled = JSON.parse(docker(['run','--rm','--network=none','--read-only','--tmpfs','/desk/apps:ro',
      '--user',process.getuid()+':'+process.getgid(),'-v',dir+':/work',image,'--app','/work/portable.sqlite',
      'worker','--out','/work/worker']));
    assert.equal(bundled.base_digest,report.digest);
    assert.equal(bundled.events,12);
  } finally {
    await rm(dir,{recursive:true,force:true});
  }
});
