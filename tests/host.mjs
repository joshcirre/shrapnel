// Start the real native server on an OS-assigned loopback port. Never use
// a developer's credentials or shared database in integration tests. It listens
// on loopback whatever a test asks for, or a firewall would open a dialog. Only the
// cloud test needs every address.
import {spawn} from 'node:child_process';
import {randomBytes} from 'node:crypto';
import {once} from 'node:events';
import {mkdtemp,readFile,rm,writeFile} from 'node:fs/promises';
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

// The app of the guide that asks who is there, with keys for people who use it.
export async function daysOff(t, people) {
  const guide = await readFile(join(root,'docs/syntax.md'),'utf8');
  const [app,rest] = guide.slice(guide.indexOf('app DaysOff')).split(/```\n\n/,2);
  const seed = guide.slice(guide.indexOf(rest)).split('```json\n')[1].split('```')[0];
  const dir = await mkdtemp(join(tmpdir(),'shrapnel-days-'));
  t.after(() => rm(dir,{recursive:true,force:true}));
  await writeFile(join(dir,'days.shr'),app);
  await writeFile(join(dir,'days.seed.json'),seed);
  return {app:join(dir,'days.shr'),
    keys:people.map(id => ({id,role:'reviewer',key:randomBytes(32).toString('hex')}))};
}

export async function start(t, {app = drill, db, keys, restart = false, binary = bin, cwd = root, postgres, cloud, port = 0, extra = [], now, list, more} = {}) {
  let temp;
  if (!db && !postgres) {
    temp = await mkdtemp(join(tmpdir(),'shrapnel-live-'));
    db = join(temp,'room.sqlite');
  }
  // Only cloud mode reads PORT. Keep local Postgres tests off the demo port.
  const args = postgres ? ['--app',app,'serve',...cloud ? ['--cloud'] : ['--postgres','--port','0']] :
    ['--app',restart ? db : app,...restart ? [] : ['--db',db],'serve','--port',String(port),...keys ? [] : list ? ['--members',list] : ['--demo'],...extra];
  const env = {...process.env,PORT:'0',...!cloud && {SHRAPNEL_LISTEN:'127.0.0.1'},...now && {SHRAPNEL_NOW:now},...more};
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

// The answer to what a page asks, for a test that changes it on the way. A view
// comes as a whole then, and not as what is different since the last one.
export const answerTo = route => route.fetch({postData:{...route.request().postDataJSON(),have:undefined}});

export async function send(url,authorization,body,headers = {}) {
  const response = await fetch(url+'/api',{
    method:'POST',headers:{authorization,'content-type':'application/json',...headers},
    body:typeof body === 'string' ? body : JSON.stringify(body),
    signal:AbortSignal.timeout(8000)
  });
  const text = await response.text();
  return {status:response.status,body:response.headers.get('content-type')?.includes('json') ? JSON.parse(text) : text};
}
