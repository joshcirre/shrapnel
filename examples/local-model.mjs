// A transport for `frag drive`. The Shrapnel program supplies the instructions,
// allowed inputs, output schema and stopping rules. No SDK or hosted API.
import {spawn} from 'node:child_process';
import {createInterface} from 'node:readline';
import {once} from 'node:events';
import {fileURLToPath} from 'node:url';
import {randomUUID} from 'node:crypto';
import {createServer} from 'node:net';
import {setTimeout as delay} from 'node:timers/promises';
import {resolve} from 'node:path';
import {stat} from 'node:fs/promises';

export const root = fileURLToPath(new URL('../',import.meta.url));
export const binary = process.env.SHRAPNEL_BIN || resolve(root,'frag');
export const defaultModel = resolve(root,'target/agent-model/Qwen3-4B-Instruct-2507-Q4_K_M.gguf');

function address(port) {
  if (!Number.isInteger(port) || port < 1 || port > 65535) throw new Error('Expected a local port number.');
  return 'http://127.0.0.1:' + port;
}

async function complete({port, key, alias}, request) {
  const inputs = Object.values(request.args);
  const content = inputs.length === 1 && typeof inputs[0] === 'string'
    ? inputs[0] : JSON.stringify(request.args);
  const result = await fetch(address(port) + '/v1/chat/completions', {
    method:'POST', redirect:'error', signal:AbortSignal.timeout(90000),
    headers:{'Content-Type':'application/json', ...(key && {Authorization:'Bearer ' + key})},
    body:JSON.stringify({
      model:alias || 'local',
      messages:[
        {role:'system',content:request.instruction},
        {role:'user',content}
      ],
      temperature:0, seed:42, max_tokens:320, stream:false,
      chat_template_kwargs:{enable_thinking:false},
      response_format:{type:'json_schema',json_schema:{name:'reply',strict:true,schema:request.schema}}
    })
  });
  if (!result.ok) throw new Error('Local model returned HTTP ' + result.status);
  const response = await result.json();
  const choice = response.choices?.[0];
  if (choice?.finish_reason !== 'stop' || typeof choice.message?.content !== 'string') {
    throw new Error('The model did not finish a structured answer.');
  }
  return JSON.parse(choice.message.content);
}

// Both the one-shot driver and the local desk use the same JSON lines.
// Only the driver decides when inference is allowed. A stop line releases
// the GGUF even if the user leaves the review screen open overnight.
async function bridge(args, {id, server, port, model, report}) {
  const driver = spawn(binary,args,{cwd:root,stdio:['pipe','pipe','inherit']});
  const closed = new Promise(resolve=>driver.once('close',resolve));
  let failure;
  driver.on('error',error=>{failure=error});
  driver.stdin.on('error',error=>{if (error.code !== 'EPIPE') driver.kill()});
  const lines = createInterface({input:driver.stdout,crlfDelay:Infinity})[Symbol.asyncIterator]();
  async function receive() {
    const line = await lines.next();
    if (line.done) return null;
    const event = JSON.parse(line.value);
    if ((id !== undefined && event.id !== id) ||
        !(event.kind === 'stop' || (event.kind === 'model' && event.request?.provider === 'model'))) {
      throw new Error('Unexpected driver event.');
    }
    return event;
  }
  let interrupted = false;
  function interrupt() {
    interrupted = true;
    driver.kill();
  }
  process.once('SIGINT',interrupt);
  process.once('SIGTERM',interrupt);
  process.once('exit',interrupt);
  let stop;
  try {
    for (let event = await receive(); event; event = await receive()) {
      if (event.kind === 'stop') {
        stop = event;
        continue;
      }
      const session = async active => {
        while (event?.kind === 'model') {
          const {request,id} = event;
          const value = await complete(active,request);
          report?.(request.effect,value);
          driver.stdin.write(JSON.stringify({id,step:request.step,value})+'\n');
          event = await receive();
        }
        stop = event;
      };
      try {
        if (server) await session(server);
        else await withModel({port,model},session);
      } catch (error) {
        if (id !== undefined || !event || event.kind !== 'model') throw error;
        console.error(error.message);
        driver.stdin.write(JSON.stringify({error:'Check the terminal and retry this step.'})+'\n');
      }
    }
    const code = await closed;
    if (failure) throw failure;
    if (!interrupted && (code !== 0 || (id !== undefined && !stop))) {
      throw new Error('Shrapnel stopped before finishing this run.');
    }
    return stop;
  } finally {
    process.off('SIGINT',interrupt);
    process.off('SIGTERM',interrupt);
    process.off('exit',interrupt);
    driver.stdin.end();
    if (driver.exitCode === null) driver.kill();
    await closed;
  }
}

export function drive({db,checkpoints,...options}) {
  const args = ['--app',db,'drive',String(options.id)];
  if (checkpoints) args.push('--checkpoints',checkpoints);
  return bridge(args,options);
}

export function desk({app,db,listen,...options}) {
  return bridge(['--app',app,'--db',db,'dev','--port',String(listen),'--model-stdio'],options);
}

// Start a private, short-lived llama.cpp server only when a model file was
// requested. An explicit local port instead uses the caller's existing server.
export async function withModel({port,model}, task) {
  if (port !== undefined) {
    address(port);
    return task({port});
  }
  if (!await stat(model).then(s => s.isFile(), () => false)) {
    throw new Error('No local GGUF at ' + model + '. Run ./junior fetch-model or pass --model FILE or --port PORT.');
  }
  const socket = createServer().listen(0,'127.0.0.1');
  await once(socket,'listening');
  port = socket.address().port;
  await new Promise(resolve => socket.close(resolve));
  // A fresh alias checks that a competing process didn't bind the port
  // before the child started. The ephemeral key never touches the journal.
  const alias = randomUUID();
  const key = randomUUID();
  const child = spawn('llama-server',[
    '--model',resolve(model),'--alias',alias,'--host','127.0.0.1','--port',String(port),
    '--offline','--no-webui','--jinja','--reasoning','off','--parallel','1','--ctx-size','4096'
  ],{
    stdio:'ignore',
    env:{PATH:process.env.PATH,HOME:process.env.HOME,TMPDIR:process.env.TMPDIR,LLAMA_API_KEY:key}
  });
  let error;
  child.on('error',e=>{error = e});
  let done = false;
  const closed = new Promise(resolve=>child.once('close',()=>{done=true;resolve()}));
  function cleanup() { if (!done) child.kill('SIGTERM') }
  const interrupt = () => { cleanup(); process.exit(130) };
  process.once('exit',cleanup);
  process.once('SIGINT',interrupt);
  process.once('SIGTERM',interrupt);
  try {
    const deadline = Date.now() + 90000;
    while (Date.now() < deadline) {
      if (error) throw new Error('Cannot start llama-server. Install llama.cpp and check PATH. '+error.message);
      if (done) throw new Error('llama-server exited during startup. Check the GGUF and llama.cpp version.');
      const response = await fetch(address(port) + '/v1/models',{
        redirect:'error',signal:AbortSignal.timeout(1500),headers:{Authorization:'Bearer '+key}
      }).catch(()=>null);
      if (response?.ok) {
        const info = await response.json();
        if (!info.data?.some(row=>row.id===alias)) throw new Error('Unexpected local model server.');
        return await task({port,alias,key});
      }
      await response?.body?.cancel();
      await delay(100);
    }
    throw new Error('Timed out starting llama-server.');
  } finally {
    cleanup();
    const timer = setTimeout(()=>{ if (!done) child.kill('SIGKILL') },3000);
    await closed;
    clearTimeout(timer);
    process.off('exit',cleanup);
    process.off('SIGINT',interrupt);
    process.off('SIGTERM',interrupt);
  }
}
