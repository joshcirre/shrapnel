// Play a short day at three customers' refund desks, through the real host.
// Usage: node examples/refunds/play.mjs NEW_FOLDER
import {spawn} from 'node:child_process';
import {randomBytes} from 'node:crypto';
import {once} from 'node:events';
import {mkdir} from 'node:fs/promises';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';

const here = fileURLToPath(new URL('./',import.meta.url));
const frag = process.env.FRAG || 'frag';
const out = process.argv[2];
if (!out) throw Error('Usage: node examples/refunds/play.mjs NEW_FOLDER');
await mkdir(out);

const refund = (who,buyer,dollars) => ({who,choice:buyer * 2 - 1,fields:{dollars}});
const request = (who,buyer,dollars) => ({who,choice:buyer * 2,fields:{dollars}});
const approve = who => ({who,approve:true});
const days = {
  contoso:['refunds.shr',[refund('Lee',3,20),refund('Lee',1,40)]],
  // Sam did not see that Lee had already refunded Mina.
  fabrikam:['refunds.shr',[refund('Lee',1,40),refund('Lee',3,20),refund('Sam',1,40)]],
  northwind:['northwind.shr',[refund('Lee',3,20),refund('Lee',1,40),request('Lee',1,40),approve('Ana')]]
};

for (const [customer,[app,steps]] of Object.entries(days)) {
  const keys = Object.fromEntries(['Lee','Sam','Ana'].map(id => [id,randomBytes(32).toString('hex')]));
  const members = Object.entries(keys).map(([id,key]) => ({id,key,role:'reviewer'}));
  const host = spawn(frag,['--app',join(here,app),'--db',join(out,customer + '.sqlite'),'serve','--port','0'],
    {env:{...process.env,SHRAPNEL_MEMBERS:JSON.stringify(members)},stdio:['ignore','ignore','pipe']});
  const url = await new Promise((resolve,reject) => {
    let log = '';
    host.on('error',reject);
    host.on('exit',() => reject(Error(log)));
    host.stderr.on('data',data => {
      log += data;
      const ready = log.match(/ready at (http:\/\/127\.0\.0\.1:\d+)\n/);
      if (ready) resolve(ready[1]);
    });
  });
  const send = async (who,body) => (await fetch(url + '/api',{method:'POST',
    headers:{authorization:'Bearer ' + keys[who],'content-type':'application/json'},body:JSON.stringify(body)})).json();
  console.log('\n' + customer);
  for (const [n,step] of steps.entries()) {
    const room = await send(step.who,{op:'view',room:'main'});
    const action = step.approve ? {kind:'approve',proposal:room.reviews[0].id} :
      {kind:'choose',choice:step.choice,fields:step.fields};
    const label = step.approve ? 'approves ' + room.reviews[0].label : room.choices[step.choice - 1].label + ' $' + step.fields.dollars;
    const reply = await send(step.who,{op:'change',id:'step-' + n,room:'main',at:room.at,action});
    console.log('  ' + step.who + ': ' + label + (reply.error ? ' · refused: ' + reply.error : ''));
  }
  host.kill();
  await once(host,'exit');
}
