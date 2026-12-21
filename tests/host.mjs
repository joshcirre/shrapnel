// Start the real native server on an OS-assigned loopback port. Never use
// a developer's credentials or shared database in integration tests.
import {spawn} from 'node:child_process';
import {randomBytes} from 'node:crypto';
import {once} from 'node:events';
import {mkdtemp,rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';

export const root = fileURLToPath(new URL('../',import.meta.url));
export const bin = process.env.SHRAPNEL_BIN || join(root,'target/debug/frag');
export const drill = 'tests/fixtures/fire-drill/live.shr';
// BROWSERS=chromium,webkit leaves out the others.
const chosen = process.env.BROWSERS?.split(',');
export const browsers = all => Object.entries(all).filter(([name]) => !chosen || chosen.includes(name));

export function members({withExport=false} = {}) {
  return [['Lead','reviewer'],['Maya','reviewer'],['Junior','agent'],['Viewer','observer']]
    .map(([id,role]) => ({id,role,key:randomBytes(32).toString('hex'),
      ...(withExport && id === 'Lead' ? {can_export:true} : {})}));
}

export async function start(t, {app = drill, db, keys, restart = false, binary = bin, cwd = root, postgres, cloud, port = 0, extra = [], now} = {}) {
  let temp;
  if (!db && !postgres) {
    temp = await mkdtemp(join(tmpdir(),'shrapnel-live-'));
    db = join(temp,'room.sqlite');
  }
  // Only cloud mode reads PORT. Keep local Postgres tests off the demo port.
  const args = postgres ? ['--app',app,'serve',...cloud ? ['--cloud'] : ['--postgres','--port','0']] :
    ['--app',restart ? db : app,...restart ? [] : ['--db',db],'serve','--port',String(port),...keys ? [] : ['--demo'],...extra];
  const env = {...process.env,PORT:'0',...now && {SHRAPNEL_NOW:now}};
  if (postgres) Object.assign(env,postgres);
  else delete env.DATABASE_URL;
  if (keys) env.SHRAPNEL_MEMBERS = JSON.stringify(keys);
  else delete env.SHRAPNEL_MEMBERS;
  const child = spawn(binary,args, {
    cwd,env,stdio:['ignore','ignore','pipe']
  });
  const close = async () => {
    if (child.exitCode === null && child.signalCode === null && child.kill()) await once(child,'exit');
  };
  t.after(close);
  if (temp) t.after(() => rm(temp,{recursive:true,force:true}));
  let log = '';
  const url = await new Promise((resolve,reject) => {
    const timeout = setTimeout(() => reject(new Error('Timed out starting Shrapnel. ' + log)),10000);
    child.on('error',error => { clearTimeout(timeout); reject(error); });
    child.on('exit',code => { clearTimeout(timeout); reject(new Error('Server exited ' + code + ' ' + log)); });
    child.stderr.on('data',data => {
      log += data;
      const match = log.match(/ready at (http:\/\/127\.0\.0\.1:\d+)\n/);
      if (match) { clearTimeout(timeout); resolve(match[1]); }
    });
  });
  return {url,db,close,log:() => log};
}

export async function send(url,authorization,body,headers = {}) {
  const response = await fetch(url+'/api',{
    method:'POST',headers:{authorization,'content-type':'application/json',...headers},
    body:typeof body === 'string' ? body : JSON.stringify(body),
    signal:AbortSignal.timeout(8000)
  });
  const text = await response.text();
  return {status:response.status,body:response.headers.get('content-type')?.includes('json') ? JSON.parse(text) : text};
}
