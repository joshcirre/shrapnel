// Exercise the same wire protocol on native SQLite, Postgres and workerd.
// No dependency on a particular WebSocket implementation or a live account.
import assert from 'node:assert/strict';
import {randomBytes} from 'node:crypto';
import {request} from 'node:http';
import {setTimeout as delay} from 'node:timers/promises';
import {send} from './host.mjs';
import {watchSession} from '../integrations/realtime/session.mjs';

const protocol = 'shrapnel.watch.v1';
const endpoint = url => url.replace(/^http/,'ws') + '/watch';

export async function ticket(url, authorization) {
  const res = await fetch(url+'/watch',{method:'POST',headers:{authorization,origin:url}});
  assert.equal(res.status,200);
  assert.equal(res.headers.get('cache-control'),'no-store');
  const data = await res.json();
  assert.deepEqual(Object.keys(data),['ticket']);
  assert.match(data.ticket,/^[0-9a-f]{64}$/);
  return data.ticket;
}

// Raw upgrade for negative cases. Browsers intentionally hide HTTP status.
export function upgrade(url, key, {origin=url,query='',name=protocol}={}) {
  return new Promise((resolve,reject) => {
    const req = request(url+'/watch'+query,{headers:{
      origin,connection:'Upgrade',upgrade:'websocket','Sec-WebSocket-Version':13,
      'Sec-WebSocket-Key':randomBytes(16).toString('base64'),
      'Sec-WebSocket-Protocol':name+', ticket.'+key
    }});
    req.on('error',reject);
    req.on('response',res=>{res.resume(); resolve(res.statusCode);});
    req.on('upgrade',(res,socket)=>{socket.destroy();resolve(res.statusCode);});
    req.setTimeout(5000,()=>req.destroy(new Error('Upgrade timed out.')));
    req.end();
  });
}

export function listen(url,key) {
  const socket = new WebSocket(endpoint(url),[protocol,'ticket.'+key]);
  const log = [];
  const pending = [];
  const until = index => new Promise((resolve,reject)=>{
    const timer = setTimeout(()=>reject(new Error('Missing cursor at index '+index)),5000);
    pending[index] = () => {clearTimeout(timer);resolve(log[index]);};
    if (log.length > index) pending[index]();
  });
  const closed = new Promise(resolve=>socket.onclose = e=>resolve(e.code));
  socket.onmessage = event => {
    log.push(event.data);
    pending[log.length-1]?.();
  };
  return {socket,log,closed,until,async expect(index,cursor) {
    assert.deepEqual(JSON.parse(await until(index)),{cursor});
    assert.equal(socket.protocol,protocol);
  }};
}

export const draft = {op:'propose',at:0,choice:'notify',
  fields:{customers:2,minutes:10,message:'A private message to the reviewer.'}};

export async function checkExpiry(url,keys) {
  const auth = 'Bearer '+keys[0].key;
  const observer = listen(url,await ticket(url,auth));
  try {
    await observer.expect(0,0);
    const unused = await ticket(url,auth);
    // An unused ticket expires even if nobody else joins. A connection
    // already accepted with a different ticket stays valid while idle.
    await delay(15300);
    assert.equal(await upgrade(url,unused),401);
    assert.equal((await send(url,'Bearer '+keys[2].key,draft)).status,200);
    await observer.expect(1,1);
  } finally {observer.socket.close();}
}

export async function checkWatch(url,keys) {
  const [lead,,agent,viewer] = keys.map(k=>'Bearer '+k.key);
  const post = (headers,query='') => fetch(url+'/watch'+query,{method:'POST',headers});
  for (const authorization of ['', 'Demo lead','Bearer '+randomBytes(32).toString('hex')]) {
    assert.equal((await post({authorization})).status,401);
  }
  assert.equal((await post({authorization:lead,origin:'https://other.invalid'})).status,403);
  assert.equal((await post({authorization:lead},'?key=wrong')).status,400);
  assert.equal((await fetch(url+'/watch')).status,400);
  const token = await ticket(url,viewer);
  assert.equal(await upgrade(url,token,{origin:'https://other.invalid'}),403);
  assert.equal(await upgrade(url,token,{query:'?ticket=wrong'}),400);
  assert.equal(await upgrade(url,token,{name:'other'}),401);
  assert.equal(await upgrade(url,keys[0].key),401);

  const reader = listen(url,token);
  const delayed = await ticket(url,lead);
  const sub = watchSession({url,authorization:agent});
  let reviewer;
  try {
    await reader.expect(0,0);
    assert.equal(await upgrade(url,token),401);
    assert.equal((await send(url,agent,{...draft,op:'preview'})).body.committed,false);
    assert.equal((await send(url,viewer,draft)).status,403);
    assert.equal((await send(url,agent,draft)).body.reused,false);
    await reader.expect(1,1);
    // This ticket predates the commit. The new stream must see it.
    reviewer = listen(url,delayed);
    await reviewer.expect(0,1);
    assert.equal(await sub.waitAfter(0),1);
    assert.equal((await send(url,agent,draft)).body.reused,true);
    const approve = {op:'change',id:'confirm',room:'main',at:1,action:{kind:'approve',proposal:1}};
    assert.equal((await send(url,viewer,approve)).status,403);
    reader.socket.send(JSON.stringify(approve));
    assert.equal(await reader.closed,1008);
    assert.equal((await send(url,lead,{op:'view'})).body.metrics['Updates sent'],0);
    assert.equal((await send(url,lead,approve)).body.reused,false);
    assert.equal((await send(url,lead,approve)).body.reused,true);
    await reviewer.expect(1,2);
    assert.equal(await sub.waitAfter(1),2);
    // A fork gets its own room revision. The wire cursor stays global.
    const fork = {op:'change',id:'fork',room:'main',at:0,action:{kind:'fork',name:'different'}};
    assert.equal((await send(url,lead,fork)).status,200);
    await reviewer.expect(2,3);
    assert.equal(await sub.waitAfter(2),3);
    assert.equal((await send(url,agent,{op:'observe'})).body.at,2);
    const verified = (await send(url,lead,{op:'verify'})).body;
    assert.equal(verified.events,3);
    reviewer.socket.send('ping');
    assert.equal(await reviewer.until(3),'pong');
    assert.equal(reviewer.log.length,4);
    reviewer.socket.close(1000);
    assert.equal(await reviewer.closed,1000);
    return verified;
  } finally {
    sub.close();
    reader.socket.close();
    reviewer?.socket.close();
  }
}
