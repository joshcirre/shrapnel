// A transport and SQLite adapter only. The presenter, agents, decisions,
// checks and replay all use the same Rust code as the native host.
import {DurableObject} from 'cloudflare:workers';
import module from './shrapnel.wasm';
import program from './program.json';
import web from './web.json';

const encoder = new TextEncoder();
const decoder = new TextDecoder('utf-8',{fatal:true});
function response(status,type,body) {
  return new Response(body,{status,headers:{
    'Content-Type':type+'; charset=utf-8','Content-Security-Policy':web.policy,
    'Referrer-Policy':'no-referrer','X-Content-Type-Options':'nosniff','Cache-Control':'no-store'
  }});
}
function json(status,value) { return response(status,'application/json',JSON.stringify(value)); }
function unavailable() {
  return json(503,{code:'unavailable',error:'Session storage is unavailable. Retry with the same request ID.'});
}
function check(ok) {
  if (!ok) throw new Error('Session identity or journal mismatch');
}

function runtime() {
  const wasm = new WebAssembly.Instance(module,{}).exports;
  check(wasm.shrapnel_room_v1() === 1);
  return (op,value) => {
    const bytes = encoder.encode(typeof value === 'string' ? value : JSON.stringify(value));
    const pointer = wasm.input(bytes.length);
    check(pointer);
    new Uint8Array(wasm.memory.buffer,pointer,bytes.length).set(bytes);
    const length = wasm.invoke(op);
    const result = JSON.parse(decoder.decode(new Uint8Array(wasm.memory.buffer,wasm.output(),length)));
    check(!result.error);
    return result;
  };
}

async function readBody(request) {
  if (Number(request.headers.get('Content-Length')) > web.maxRequest) return null;
  if (!request.body) return '';
  const reader = request.body.getReader();
  const buffer = new Uint8Array(web.maxRequest);
  let position = 0;
  for (;;) {
    const {done,value} = await reader.read();
    if (done) return decoder.decode(buffer.subarray(0,position));
    if (position + value.length > buffer.length) {
      await reader.cancel();
      return null;
    }
    buffer.set(value,position);
    position += value.length;
  }
}

export class SharedRoom extends DurableObject {
  constructor(ctx,env) {
    super(ctx,env);
    this.host = undefined;
  }

  load() {
    const call = runtime();
    const {fingerprint} = call(0,{image:program.image,members:this.env.SHRAPNEL_MEMBERS});
    check(fingerprint === program.fingerprint);
    const {sql} = this.ctx.storage;
    this.ctx.storage.transactionSync(() => {
      // Use the native schema so a consistent SQLite snapshot can also be
      // verified by the CLI without a JavaScript adapter.
      sql.exec('CREATE TABLE IF NOT EXISTS session(id INTEGER PRIMARY KEY CHECK(id=1),fingerprint TEXT NOT NULL,image TEXT NOT NULL,head INTEGER NOT NULL,digest TEXT NOT NULL)');
      sql.exec('CREATE TABLE IF NOT EXISTS turns(seq INTEGER PRIMARY KEY CHECK(seq>0),event TEXT NOT NULL)');
      const saved = sql.exec('SELECT fingerprint,head,digest FROM session WHERE id=1').toArray()[0];
      const {records,origin} = program;
      if (!saved) {
        check(sql.exec('SELECT COUNT(*) AS n FROM turns').one().n === 0);
        sql.exec('INSERT INTO session VALUES(1,?,?,?,?)',fingerprint,JSON.stringify(program.image),records.length,origin);
        for (const [i,record] of records.entries()) sql.exec('INSERT INTO turns VALUES(?,?)',i+1,record);
      }
      const meta = saved || {fingerprint,head:records.length,digest:origin};
      check(meta.fingerprint === fingerprint && meta.head >= records.length);
      check(sql.exec('SELECT COUNT(*) AS n FROM turns').one().n === meta.head);
      let head = 0;
      let digest = fingerprint;
      // Bound each host transfer. Event strings are handed directly to Rust
      // so the JS host never has to reinterpret arguments or numeric values.
      let batch = [];
      const flush = () => {
        const result = call(1,'[' + batch.join(',') + ']');
        check(result.head === head);
        digest = result.digest;
        batch = [];
        if (head === records.length) check(digest === origin);
      };
      if (!records.length) check(origin === fingerprint);
      for (const {seq,event} of sql.exec('SELECT seq,event FROM turns ORDER BY seq')) {
        check(seq === ++head);
        batch.push(event);
        if (batch.length === 8 || head === records.length) flush();
      }
      if (batch.length) flush();
      check(head === meta.head && digest === meta.digest);
    });
    this.host = call;
  }

  dispatch(input) {
    // No await between consulting the current snapshot and committing it.
    // If SQLite fails the entire speculative Wasm instance is dropped.
    if (!this.host) this.load();
    const {reply,append,verify} = this.host(2,input);
    if (verify) {
      this.host = undefined;
      this.load();
      return json(200,this.host(3,{}));
    }
    if (append) {
      const {seq,digest,record} = append;
      const {sql} = this.ctx.storage;
      this.ctx.storage.transactionSync(() => {
        sql.exec('INSERT INTO turns VALUES(?,?)',seq,record);
        const saved = sql.exec('UPDATE session SET head=?,digest=? WHERE id=1 AND head=? RETURNING head',
          seq,digest,seq-1).one();
        check(saved.head === seq);
      });
    }
    return json(reply.status,reply.body);
  }

  async fetch(request) {
    const authorization = request.headers.get('Authorization') || '';
    const isJSON = request.headers.get('Content-Type')?.split(';')[0].trim().toLowerCase() === 'application/json';
    let body;
    try { body = await readBody(request); }
    catch { return json(400,{code:'bad_request',error:'Send UTF-8 JSON.'}); }
    if (body === null) return json(413,{code:'too_large',error:'A session request can use at most 16 KiB.'});
    try {
      return this.dispatch({authorization,body,json:isJSON});
    } catch {
      this.host = undefined;
      return unavailable();
    }
  }
}

export default {
  async fetch(request,env) {
    const url = new URL(request.url);
    const origin = request.headers.get('Origin');
    if (origin && origin !== url.origin) return response(403,'text/plain','Invalid origin');
    if (request.method === 'GET') {
      switch (url.pathname) {
        case '/': return response(200,'text/html',web.html);
        case '/app.js': return response(200,'text/javascript',web.script);
        case '/style.css': return response(200,'text/css',web.style);
        case '/config': return json(200,{demo:false});
        case '/health': return json(200,{ok:true});
      }
    }
    if (request.method === 'POST' && url.pathname === '/api') {
      if (!request.headers.get('Authorization')) {
        return json(401,{code:'unauthorized',error:'A valid session credential is required.'});
      }
      if (!env.SHRAPNEL_MEMBERS) return unavailable();
      try { return await env.ROOM.getByName('session').fetch(request); }
      catch { return unavailable(); }
    }
    return response(404,'text/plain','Not found');
  }
};
