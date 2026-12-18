// Start a disposable local workerd. These tests never publish a Worker.
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {createServer} from 'node:net';

export const wrangler = process.env.WRANGLER_BIN || 'wrangler';
export const env = {...process.env,CI:'true',WRANGLER_SEND_METRICS:'false',WRANGLER_HIDE_BANNER:'true',NO_COLOR:'1'};
delete env.SHRAPNEL_MEMBERS;
delete env.ROOM_KEY;
export async function dev(dir) {
  const net = createServer().listen(0,'127.0.0.1');
  await once(net,'listening');
  const port = net.address().port;
  await new Promise(resolve=>net.close(resolve));
  const child = spawn(wrangler,['dev','--local','--ip','127.0.0.1','--port',String(port),'--config','wrangler.jsonc'],{
    cwd:dir,env,stdio:['ignore','pipe','pipe'],detached:true
  });
  async function close() {
    if (child.exitCode !== null || child.signalCode !== null || !child.pid) return;
    const done = once(child,'exit');
    process.kill(-child.pid,'SIGTERM');
    await done;
  }
  try {
    await new Promise((resolve,reject)=>{
      let log = '';
      const timer = setTimeout(()=>reject(new Error('Timed out waiting for Wrangler. '+log.slice(-500))),30000);
      const data = chunk => {
        log += chunk;
        if (log.includes('Ready on')) {clearTimeout(timer); resolve();}
      };
      child.stderr.on('data',data);
      child.stdout.on('data',data);
      child.on('error',error=>{clearTimeout(timer);reject(error);});
      child.on('exit',status=>{clearTimeout(timer);reject(new Error('Wrangler exited '+status+' '+log.slice(-500)));});
    });
    return {url:'http://127.0.0.1:'+port, close};
  } catch (e) {
    await close();
    throw e;
  }
}
