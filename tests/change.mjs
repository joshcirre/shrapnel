import {test} from 'node:test';
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {mkdtemp,rm,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {bin,members,root,send,start} from './host.mjs';
import {listen,ticket} from './watch-contract.mjs';

const app = 'examples/refunds/refunds.shr';
const v2 = 'examples/refunds/v2/refunds.shr';
const frag = (...args) => {
  const result = spawnSync(bin,args,{cwd:root,encoding:'utf8'});
  return {status:result.status,body:JSON.parse(result.stdout || result.stderr)};
};

test('a rollout moves a live session, stops its old host and keeps its watchers in step',
  {timeout:20000},async t => {
    const keys = members();
    const lead = 'Bearer '+keys[0].key;
    const refund = (at,dollars) => ({op:'change',id:'refund-'+at+'-'+dollars,room:'main',at,
      action:{kind:'choose',choice:1,fields:{dollars}}});
    const old = await start(t,{app,keys});
    assert.equal((await send(old.url,lead,refund(0,30))).status,200);
    assert.equal((await send(old.url,lead,refund(1,180))).status,422);

    const release = ['--app',v2,'rollout',old.db,'--accept-untried'];
    const preview = frag(...release);
    assert.equal(preview.body.sessions[0].status,'ready');
    const moved = frag(...release,'--approve',preview.body.approve);
    assert.equal(moved.status,0,JSON.stringify(moved.body));
    assert.equal(moved.body.moved,1);

    // Someone forgot to stop the host. It cannot add a decision to the old program.
    const late = await send(old.url,lead,refund(1,5));
    assert.equal(late.status,409);
    assert.equal(late.body.code,'session_upgraded');
    assert.match(late.body.error,/Restart its host/);
    assert.equal((await send(old.url,lead,{op:'view'})).body.code,'session_upgraded');
    assert.equal(old.log().split('moved to another version').length,2);
    await old.close();

    const next = await start(t,{keys,db:old.db,restart:true});
    const view = (await send(next.url,lead,{op:'view'})).body;
    assert.equal(view.at,2);
    assert.equal(view.cursor,2);
    assert.equal(view.history[1].kind,'upgraded');
    assert.equal(view.refused[0].label,'Refund Mina');
    assert.equal(view.refused[0].reason,'A second person must approve this refund. Request it instead.');
    const watcher = listen(next.url,await ticket(next.url,lead));
    t.after(() => watcher.socket.close());
    await watcher.expect(0,2);
    const blocked = await send(next.url,lead,refund(2,30));
    assert.equal(blocked.body.error,'That is more than Mina paid.');
    assert.equal((await send(next.url,lead,refund(2,10))).status,200);
    await watcher.expect(1,3);
  });

test('a session can start with its own rows and keeps them through a release',
  {timeout:20000},async t => {
    const dir = await mkdtemp(join(tmpdir(),'shrapnel-rows-'));
    t.after(() => rm(dir,{recursive:true,force:true}));
    const rows = join(dir,'rows.json');
    await writeFile(rows,'{"orders":[{"id":7,"buyer":"Ines","paid":90,"refunded":0}]}');
    const keys = members();
    const lead = 'Bearer '+keys[0].key;
    // No drill in the app could run on these rows. They still run on the app's own.
    const first = await start(t,{app,keys,extra:['--seed',rows]});
    const refund = await send(first.url,lead,{op:'change',id:'one',room:'main',at:0,
      action:{kind:'choose',choice:1,fields:{dollars:30}}});
    assert.equal(refund.status,200,JSON.stringify(refund.body));
    await first.close();

    const release = ['--app',v2,'rollout',first.db,'--accept-untried'];
    const moved = frag(...release,'--approve',frag(...release).body.approve);
    assert.equal(moved.body.moved,1,JSON.stringify(moved.body));
    const next = await start(t,{keys,db:first.db,restart:true});
    const view = (await send(next.url,lead,{op:'view'})).body;
    assert.match(JSON.stringify(view.elements),/Ines/);
    assert.doesNotMatch(JSON.stringify(view.elements),/Mina/);
    const again = frag('--app',first.db,'serve','--demo','--seed',rows);
    assert.match(again.body.error,/already has its rows/);
  });
