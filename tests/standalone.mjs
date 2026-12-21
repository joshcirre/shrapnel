// Integration check for ./frag dist. The copied executable must work
// without Rust, a package manager, source tree or adjacent runtime files.
import {test} from 'node:test';
import {createHash} from 'node:crypto';
import assert from 'node:assert/strict';
import {mkdtemp,copyFile,chmod,readFile,writeFile,rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {execFileSync,spawnSync} from 'node:child_process';
import {root,start,send} from './host.mjs';
import {listen,ticket} from './watch-contract.mjs';

test('a single executable builds and serves a new app outside its checkout',async t => {
  const work = await mkdtemp(join(tmpdir(),'shrapnel standalone '));
  const binary = join(work,'frag');
  await copyFile(process.env.SHRAPNEL_DIST_BIN || join(root,'target/dist/frag'),binary);
  await chmod(binary,0o700);
  const env = {PATH:'',HOME:work};
  const cwd = join(work,'agent-inbox');
  const run = (args,c=cwd) => JSON.parse(execFileSync(binary,args,{cwd:c,env,encoding:'utf8'}));
  try {
    const bytes = await readFile(binary);
    assert.ok(!bytes.includes(root));
    // Three kinds of page share this code. They don't each have a copy of it.
    for (const file of ['player/render.js','player/style.css','live/room.js']) {
      const part = await readFile(join(root,'src',file));
      assert.ok(bytes.includes(part),file);
      assert.equal(bytes.indexOf(part),bytes.lastIndexOf(part),file);
    }
    assert.equal(run(['--app','@embedded','test','--json'],work).failed,0);
    assert.equal(run(['boom','--json'],work).repaired_block,3);
    assert.equal(run(['test','--flak','--json'],work).passed,78);
    const review = run(['recover','--demo','--out','review.sqlite'],work);
    assert.equal(review.reused,2);
    assert.equal(review.repaired_block,3);
    assert.equal(review.wait.effect,'Review.approve');
    assert.equal(run(['--app','review.sqlite','replay','1'],work).verified,true);
    assert.equal(run(['recover','--demo','--through','0'],work).wait.effect,'Model.diagnose');
    assert.equal(run(['new','agent-inbox'],work).workspace,'AgentInbox');
    // Add a sibling module. Both target runtimes need the expanded source.
    const code = await readFile(join(cwd,'app.shr'),'utf8');
    await writeFile(join(cwd,'app.shr'),code.replace('app AgentInbox',
      'app AgentInbox\nimport defaults').replace('default ticket.customers >= 10','default defaults.urgent(ticket.customers)'));
    await writeFile(join(cwd,'defaults.shr'),'fn urgent(count: Int) -> Bool:\n    return count >= 10\n');
    assert.equal(run(['test','--json']).passed,3);
    assert.equal(run(['test','--affected','--json']).passed,3);
    assert.deepEqual(run(['test','--affected','--json']).affected.skipped,['app.shr']);
    const uses = run(['query','--calls','defaults.urgent','--json']);
    assert.equal(uses.count,1);
    assert.equal(uses.results[0].kind,'screen');
    assert.equal(run(['query','--kind','spark','--writes','inbox','--json']).results[0].name,'route');
    assert.equal(run(['blast','inbox','--json']).results[0].name,'route');
    const frame = run(['play','--agent','--brief']);
    assert.equal(frame.run.workspace,'AgentInbox');
    assert.equal(frame.choices[1].fields[1].default,true);
    const player = run(['pack','--out','offline.html']);
    const page = await readFile(join(cwd,player.page),'utf8');
    const embedded = id => page.split('id="'+id+'">')[1].split('</script>')[0];
    const offline = Buffer.from(embedded('runtime'),'base64');
    const app = JSON.parse(embedded('manifest')).apps[0];
    assert.match(app.source,/module defaults/);
    const module = await WebAssembly.compile(offline);
    assert.deepEqual(WebAssembly.Module.imports(module),[]);
    const {exports:api} = await WebAssembly.instantiate(module);
    const call = (op,data) => {
      const bytes = Buffer.from(JSON.stringify(data));
      const offset = api.input(bytes.length);
      new Uint8Array(api.memory.buffer,offset,bytes.length).set(bytes);
      const size = api.invoke(op);
      return JSON.parse(Buffer.from(api.memory.buffer,api.output(),size).toString('utf8'));
    };
    assert.equal(call(0,{source:app.source,seed:app.seed}).title,'AgentInbox');
    assert.deepEqual(call(2,{}),frame);

    const bundle = run(['worker','--out','worker','--name','triage-test']);
    assert.equal(bundle.events,0);
    const dir = join(cwd,'worker');
    assert.match(await readFile(join(dir,'watch.mjs'),'utf8'),/acceptWebSocket/);
    assert.match(JSON.parse(await readFile(join(dir,'web.json'),'utf8')).script,/shrapnel\.watch\.v1/);
    const runtime = await readFile(join(dir,'shrapnel.wasm'));
    const shared = await WebAssembly.compile(runtime);
    assert.ok(WebAssembly.Module.exports(shared).some(e=>e.name==='shrapnel_room_v1'));
    assert.equal(JSON.parse(await readFile(join(dir,'program.json'),'utf8')).image.source,app.source);
    const editor=join(cwd,'editor.shr');
    await copyFile(join(root,'examples/browser/editor.shr'),editor);
    const site=run(['--app','editor.shr','site','--out','public']);
    assert.deepEqual(site.sources,['editor.shr']);
    const index=join(cwd,'public','index.html');
    const before=await readFile(index,'utf8');
    assert.equal(run(['--app','editor.shr','site','--out','public']).html_bytes,site.html_bytes);
    const project=['--app','editor.shr','site','--out','examples','--project'];
    const published=run([...project,'/inbox/=app.shr']);
    assert.deepEqual(published.projects,{'/inbox/':['AgentInbox']});
    const example=join(cwd,'examples','inbox','index.html');
    const hosted=await readFile(example,'utf8');
    assert.equal(JSON.parse(hosted.match(/id="manifest">([^<]+)<\/script>/)[1]).gallery,'/');
    assert.match(hosted,/module defaults/);
    assert.doesNotMatch(hosted,/unsafe-inline/);
    const practice=['--app','editor.shr','site','--out','desk','--practice'];
    const trap='</script><script>throw Error("Unexpected script")</script>';
    const source=(await readFile(join(root,'examples/frag/outbox.shr'),'utf8'))+'\n// '+trap+'\n';
    await writeFile(join(cwd,'outbox.shr'),source);
    await copyFile(join(root,'examples/frag/outbox.seed.json'),join(cwd,'outbox.seed.json'));
    const resultPage=run([...practice,'/try/=outbox.shr']);
    assert.deepEqual(resultPage.practice,{'/try/':'Outbox'});
    const practicePage=await readFile(join(cwd,'desk','try','index.html'),'utf8');
    assert.ok(!practicePage.includes(trap));
    assert.doesNotMatch(practicePage,/unsafe-inline|<script[^>]* src=|href="\/style\.css"|new WebSocket\(/);
    const practiceData=JSON.parse(practicePage.match(/id="room-data">([^<]+)<\/script>/)[1]);
    assert.equal(practiceData.image.source,source);
    assert.equal(practiceData.scenarios.length,1);
    assert.deepEqual(practiceData.recordings,{});
    assert.deepEqual(Object.keys(practiceData.image).sort(),['grants','seed','source']);
    const roomRuntime=Buffer.from(practicePage.match(/id="room-wasm">([^<]+)<\/script>/)[1],'base64');
    assert.ok(roomRuntime.equals(runtime));
    const samples=JSON.parse(await readFile(join(root,'tests/fixtures/outbox.recordings.json'),'utf8'));
    // Replay uses the compiled program. The extra comment in outbox.shr is
    // harmless, but changing even an unrelated row in the seed is not.
    await writeFile(join(cwd,'other.shr'),source);
    const otherSeed=JSON.parse(await readFile(join(cwd,'outbox.seed.json'),'utf8'));
    otherSeed.notes.push({id:2,ready:false});
    await writeFile(join(cwd,'other.seed.json'),JSON.stringify(otherSeed));
    const sampleOptions=['--practice-recordings','/try/=samples.json'];
    await writeFile(join(cwd,'samples.json'),JSON.stringify(samples));
    const publicRoom=[...practice,'/try/=outbox.shr',...sampleOptions];
    run(['--app','editor.shr','site','--out','with-samples','--practice','/try/=outbox.shr',...sampleOptions]);
    const html=await readFile(join(cwd,'with-samples','try','index.html'),'utf8');
    const data=JSON.parse(html.match(/id="room-data">([^<]+)<\/script>/)[1]);
    assert.deepEqual(Object.keys(data.recordings).sort(),Object.keys(samples).sort());
    assert.deepEqual(JSON.parse(data.recordings.approval),samples.approval);
    for (const args of [
      ['/try/=private.sqlite'],['/try/=@embedded'],['/try/=app.shr'],
      ['/try/=other.shr',...sampleOptions],
      ['/try/=outbox.shr',...sampleOptions,...sampleOptions],
      ['/try/=outbox.shr','--practice-recordings','/missing/=samples.json'],
      ['/try/=outbox.shr','--practice-recordings','/try/=private.sqlite'],
      ['/try/=outbox.shr','--practice','/try/=outbox.shr'],
      ['/try/=outbox.shr','--project','/try/=app.shr'],
      ['/assets/demo/=outbox.shr'],['/../demo/=outbox.shr']
    ]) {
      const failure=spawnSync(binary,[...practice,...args],{cwd,env,encoding:'utf8'});
      assert.ok(failure.status>0,JSON.stringify(args));
    }
    for(const invalid of [{}, {'../path':samples.approval},
      {broken:{...samples.approval,steps:[]}}, {bad:{...samples.approval,digest:'f'.repeat(64)}},
      {private:{...samples.approval,credential:'not a public recording'}}]) {
      await writeFile(join(cwd,'samples.json'),JSON.stringify(invalid));
      assert.ok(spawnSync(binary,publicRoom,{cwd,env,encoding:'utf8'}).status>0);
    }
    assert.equal(await readFile(join(cwd,'desk','try','index.html'),'utf8'),practicePage);
    for (const mapping of ['app.shr','/=app.shr','//other/=app.shr','/../out/=app.shr',
      '/assets/x/=app.shr','/portable/child/=app.shr','/not-a-directory=app.shr',
      '/demo/=private.sqlite','/demo/=@embedded','/index.html/x/=app.shr']) {
      const failure=spawnSync(binary,[...project,mapping],{cwd,env,encoding:'utf8'});
      assert.ok(failure.status>0,mapping);
    }
    const duplicate=spawnSync(binary,[...project,'/inbox/=app.shr','--project','/inbox/=app.shr'],{cwd,env,encoding:'utf8'});
    assert.match(duplicate.stderr,/unique workspace/);
    assert.equal(await readFile(example,'utf8'),hosted);
    const unrelated=join(cwd,'public','personal.txt');
    await writeFile(unrelated,'Not part of this site.');
    const unsafe=spawnSync(binary,['--app','editor.shr','site','--out','public'],{cwd,env,encoding:'utf8'});
    assert.ok(unsafe.status>0);
    assert.match(unsafe.stderr,/Unrelated file/);
    assert.equal(await readFile(unrelated,'utf8'),'Not part of this site.');
    assert.equal(await readFile(index,'utf8'),before);
    const compiler=await readFile(join(cwd,'public','assets','playback.wasm'));
    // Exercise two valid runtimes with identical exports and different bytes.
    // The preload and generated loader must agree in both builds.
    const version=bytes=>createHash('sha256').update(bytes).digest('base64url');
    const alternate=Buffer.concat([compiler,Buffer.from([0,2,1,118])]); // empty custom section "v"
    await writeFile(join(cwd,'alternate.wasm'),alternate);
    run(['--app','editor.shr','site','--out','alternate','--wasm','alternate.wasm']);
    for(const [folder,bytes] of [['public',compiler],['alternate',alternate]]) {
      const html=await readFile(join(cwd,folder,'index.html'),'utf8');
      const script=await readFile(join(cwd,folder,'assets','lab.js'),'utf8');
      const path='/assets/playback.wasm?v='+version(bytes);
      assert.ok(html.includes('href="'+path+'"'));
      assert.ok(html.includes('src="/assets/lab.js?v='+version(script)+'"'));
      assert.ok(script.includes(path));
      assert.ok(script.includes('sha256-'+createHash('sha256').update(bytes).digest('base64')));
    }
    const siteModule=await WebAssembly.compile(compiler);
    assert.deepEqual(WebAssembly.Module.imports(siteModule),[]);
    assert.ok(WebAssembly.Module.exports(siteModule).some(e=>e.name==='shrapnel_playback_v1'));
    assert.match(await readFile(join(cwd,'public','portable','index.html'),'utf8'),/template data-shrapnel/);
    for (const wasm of [offline,runtime,compiler]) {
      assert.ok(!wasm.includes(root));
      assert.ok(!wasm.includes('/Users/'));
      assert.ok(!wasm.includes('/home/'));
    }
    // Supplying the wrong web target must never substitute a different ABI.
    await writeFile(join(cwd,'offline.wasm'),offline);
    for(const args of [
      ['pack','--wasm','worker/shrapnel.wasm'],['worker','--wasm','offline.wasm'],
      ['pack','--wasm','public/assets/playback.wasm'],['worker','--wasm','public/assets/playback.wasm'],
      ['--app','editor.shr','site','--wasm','offline.wasm'],
      [...project,'/inbox/=app.shr','--player-wasm','public/assets/playback.wasm'],
      [...project,'/inbox/=app.shr','--player-wasm','worker/shrapnel.wasm'],
      [...practice,'/try/=outbox.shr','--session-wasm','offline.wasm'],
      [...practice,'/try/=outbox.shr','--session-wasm','public/assets/playback.wasm'],
      ['--app','editor.shr','site','--wasm','worker/shrapnel.wasm']
    ]) {
      const result = spawnSync(binary,args,{cwd,env,encoding:'utf8'});
      assert.ok(result.status>0);
      assert.match(result.stderr,/Expected the .* WebAssembly runtime/);
    }
    const db = join(cwd,'drill.sqlite');
    const result = spawnSync(binary,['--app','@embedded','trial','--save',db],{
      cwd,env,encoding:'utf8',input:[2,3].map((customers,i) => JSON.stringify({
        at:i*2,choice:1,fields:{customers,minutes:10,message:'Checking exports.'}
      })).join('\n')+'\n'
    });
    assert.equal(result.status,0,result.stderr);
    const report = JSON.parse(result.stdout.trim().split('\n').at(-1));
    assert.equal(report.passed,true);
    assert.deepEqual(run(['--app',db,'verify-session']),report.journal);
    const compare = run(['--app','@embedded','compare','--from',db]);
    assert.equal(compare.matches,true);
    assert.deepEqual(compare.recording,report.journal);
    // The downloaded file carries no executable code. The portable CLI
    // can restore it in an empty directory using its embedded program.
    const incident = await start(t,{cwd:work,binary,db,restart:true});
    try {
      const reply = await send(incident.url,'Demo lead',{op:'recording',after:0,
        through:report.journal.events,digest:report.journal.digest});
      assert.equal(reply.status,200);
      await writeFile(join(work,'incident.json'),JSON.stringify(reply.body));
      const restored = run(['restore','--from','incident.json','--out','incident.sqlite'],work);
      assert.deepEqual(restored.journal,report.journal);
    } finally {await incident.close();}
    const baseline = run(['record','Two people handle different tickets','--out','tickets.sqlite']);
    assert.equal(baseline.journal.events,3);
    assert.equal(run(['compare','--from','tickets.sqlite']).matched_events,3);
    assert.equal(run(['--app','tickets.sqlite','verify-session']).digest,baseline.journal.digest);
    const packed = run(['--app',db,'worker','--out','trial-worker']);
    assert.equal(packed.events,4);
    assert.equal(packed.base_digest,report.journal.digest);
    const server = await start(t,{cwd,app:'app.shr',binary,db:join(cwd,'team.sqlite')});
    try {
      const view = await send(server.url,'Demo agent',{op:'observe'});
      assert.equal(view.status,200);
      assert.equal(view.body.workspace,'AgentInbox');
      assert.deepEqual(view.body.facts,frame.facts);
      const peer = listen(server.url,await ticket(server.url,'Demo observer'));
      try {await peer.expect(0,view.body.cursor);}
      finally {peer.socket.close();}
    } finally {await server.close();}
  } finally {await rm(work,{recursive:true,force:true});}
});
