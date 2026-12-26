// `notify` for people who don't have the page open: `frag serve --notify COMMAND`.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {randomBytes} from 'node:crypto';
import {mkdtemp,readFile,rm,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {send,start} from './host.mjs';

const app = 'tests/fixtures/pages/plants.shr';
const until = async (what, done) => {
  for (const end = Date.now() + 8000; Date.now() < end;) {
    if (await done()) return;
    await new Promise(next => setTimeout(next,50));
  }
  assert.fail(await what());
};

test('each person hears once of what is new on their own page',{timeout:30000},async t => {
  const dir = await mkdtemp(join(tmpdir(),'shrapnel-notify-'));
  t.after(() => rm(dir,{recursive:true,force:true}));
  const heardIn = join(dir,'heard'), broken = join(dir,'broken'), db = join(dir,'plants.sqlite');
  await writeFile(broken,'');
  const command = `read -r line; [ -e '${broken}' ] && exit 3; echo "$line" >> '${heardIn}'`;
  const keys = [['Ada','reviewer'],['Bo','reviewer'],['Pad','device']]
    .map(([id,role]) => ({id,role,key:randomBytes(32).toString('hex')}));
  const heard = async () => (await readFile(heardIn,'utf8').catch(() => '')).split('\n').filter(Boolean).map(JSON.parse);
  const open = now => start(t,{app,db,keys,now,extra:['--notify',command]});
  const add = async (url, who, at, choice, name, next) => {
    const {status,body} = await send(url,'Bearer ' + keys[who].key,{op:'change',room:'main',at,id:'add-' + at,
      action:{kind:'choose',choice,fields:{name,next}}});
    assert.equal(status,200,body.error);
  };

  let host = await open('2026-03-01T09:00:00');
  await add(host.url,0,0,1,'fern','2026-03-03');
  await add(host.url,1,1,2,'moss','2026-03-01');
  // The command fails at first. Nothing is due for Ada.
  await until(host.log,() => host.log().includes("Bo wasn't notified: It ended with exit status: 3. It goes again in 1 s."));
  await rm(broken);
  await until(heard,async () => (await heard()).length > 0);
  assert.deepEqual(await heard(),[{app:'Plants',person:'Bo',text:'Water the moss.'}]);
  assert.doesNotMatch(host.log(),/Ada wasn't/);
  await host.close();

  // Two days later nobody did anything, and hers is due. His was told.
  host = await open('2026-03-03T09:00:00');
  await until(heard,async () => (await heard()).length > 1);
  assert.deepEqual((await heard())[1],{app:'Plants',person:'Ada',text:'Water the fern.'});
  assert.deepEqual(JSON.parse(await readFile(join(dir,'plants.told.json'),'utf8')),
    [['Ada','Water the fern.'],['Bo','Water the moss.']]);

  // It says so once more when it is there again after it was gone.
  const water = (at, id) => send(host.url,'Bearer ' + keys[1].key,{op:'change',room:'main',at,id:'w' + at,action:{kind:'choose',choice:id}});
  assert.equal((await water(2,2)).status,200);
  await until(() => readFile(join(dir,'plants.told.json'),'utf8'),async () =>
    !(await readFile(join(dir,'plants.told.json'),'utf8')).includes('moss'));
  await add(host.url,1,3,3,'moss','2026-03-03');
  await until(heard,async () => (await heard()).length > 2);
  assert.deepEqual((await heard())[2],{app:'Plants',person:'Bo',text:'Water the moss.'});
  assert.equal((await heard()).length,3);
});

test('an app without a `notify` says so, and shows nothing about it',{timeout:15000},async t => {
  const host = await start(t,{app:'tests/fixtures/pages/loans.shr',extra:['--notify','cat']});
  await until(host.log,() => host.log().includes('Nothing in this app has a `notify`'));
  const {body} = await send(host.url,'Demo lead',{op:'view',room:'main'});
  assert.equal(body.notifies,undefined);
  assert.equal(body.notices,undefined);
});
