// Local runner for apps/junior.shr. No delivery credentials or approval API.
import {execFileSync} from 'node:child_process';
import {mkdirSync} from 'node:fs';
import {dirname, relative, resolve} from 'node:path';
import {parseArgs} from 'node:util';
import {binary, defaultModel, desk, drive, root} from './local-model.mjs';

const help = `Usage:
  ./junior ask 42 "What changed in the latest release?"
  ./junior continue RUN_ID
  ./junior dev
  ./junior import-trace FILE.json --db NEW.sqlite
  ./junior fetch-model   Download and verify Qwen3 4B Instruct (2.50 GB)

Options:
  --db FILE       Local journal, default .shrapnel/Junior.sqlite
  --model FILE    Local GGUF for llama-server (see docs/junior.md)
  --port PORT     Use an existing model server at 127.0.0.1 instead
  --listen PORT   Local review desk port for dev, default 7317
  --json          Print the full run as JSON on stdout

The default issues (42 and 43) are fictional. Import a local trace as issue 1
in a separate journal. All outgoing messages are previews.`;

function shr(...args) {
  const result = execFileSync(binary,args,{cwd:root,encoding:'utf8',stdio:['ignore','pipe','inherit'],maxBuffer:4194304});
  return JSON.parse(result);
}

function number(input) {
  const value = Number(input);
  if (!Number.isSafeInteger(value) || value < 1) throw new Error('Expected a positive integer.');
  return value;
}

async function main() {
  const {values, positionals} = parseArgs({
    options: {db:{type:'string'},model:{type:'string'},port:{type:'string'},listen:{type:'string'},json:{type:'boolean'},help:{type:'boolean',short:'h'}},
    allowPositionals:true
  });
  if (values.help || !positionals.length) return console.log(help);
  if (positionals[0] === 'fetch-model') {
    if (positionals.length !== 1 || Object.keys(values).length) throw new Error(help);
    process.umask(0o077);
    return (await import('./junior-model.mjs')).install();
  }
  if (values.port !== undefined && values.model !== undefined) throw new Error('Choose --model or --port.');
  const port = values.port === undefined ? undefined : number(values.port);
  const model = resolve(values.model ?? defaultModel);
  const db = resolve(values.db ?? resolve(root,'.shrapnel/Junior.sqlite'));
  if (!db.endsWith('.sqlite')) throw new Error('Use a .sqlite journal.');
  const journal = relative(process.cwd(),db);
  if (/[\u0000-\u001f\u007f-\u009f]/.test(journal)) throw new Error('Use a file name without control characters.');
  const file = /^[A-Za-z0-9_./-]+$/.test(journal) ? journal : "'" + journal.replaceAll("'","'\\''") + "'";
  const [verb,identifier,question] = positionals;
  process.umask(0o077);
  if (verb === 'import-trace') {
    if (!values.db || positionals.length !== 2 || values.listen !== undefined ||
        values.port !== undefined || values.model !== undefined) throw new Error(help);
    const {importTrace} = await import('./junior-trace.mjs');
    const report = importTrace(identifier,db,shr);
    if (values.json) return console.log(JSON.stringify(report));
    console.log('Saved the two longest of '+report.spans+' recorded child spans as issue 1 in '+JSON.stringify(db));
    console.log('Inspect   ./junior ask 1 "Which recorded span was slowest, and how long did it take?" --db '+file);
    console.log('Review    ./junior dev --db '+file);
    return;
  }
  if (verb === 'dev' && positionals.length === 1 && !values.json) {
    const listen = values.listen === '0' ? 0 : number(values.listen ?? '7317');
    mkdirSync(dirname(db),{recursive:true});
    return desk({app:'apps/junior.shr',db,listen,port,model});
  }
  if (values.listen !== undefined) throw new Error('--listen is only available with dev.');
  const start = verb === 'ask' && positionals.length === 3 && question.trim().length > 0;
  if (!start && !(verb === 'continue' && positionals.length === 2)) throw new Error(help);
  const n = number(identifier);
  const display = (value) => JSON.stringify(value,null,2);
  const saved = (...args) => shr('--app',db,...args);
  if (start) mkdirSync(dirname(db),{recursive:true});
  const run = start
    ? shr('--app','apps/junior.shr','--db',db,'call','investigate',JSON.stringify({id:n,question}))
    : saved('runs',String(n));
  const {id} = run;
  if (run.wait?.provider === 'model') {
    try {
      await drive({db,id,port,model});
    } catch (error) {
      console.error('Run '+id+' is saved. To retry, use ./junior continue '+id+' --db '+file+' with your model options.');
      throw error;
    }
  }
  const result = saved('runs',String(id));
  if (values.json) console.log(display(result));
  else {
    console.log('Run '+id+' · '+result.status+' · '+JSON.stringify(journal));
    for (const {request,value} of result.entry.answers ?? []) {
      console.log(request.step,request.effect,JSON.stringify(value));
    }
    if (result.wait?.provider === 'approval') {
      const {step,args} = result.wait;
      console.log('\nReview the local preview for',JSON.stringify(args.channel));
      // Keep terminal controls from untrusted inputs escaped.
      console.log(JSON.stringify(args.body).slice(1,-1).replaceAll('\\n','\n'));
      const command = './shr --app '+file+' resume '+id+' --step '+step;
      console.log('\nRecord locally   '+command+' true');
      console.log('Decline          '+command+' false');
    }
    if (result.failure) console.error('Stopped with '+result.failure);
    console.log('Verify offline   ./shr --app '+file+' replay '+id);
  }
  if (result.failure) process.exitCode = 1;
}

try { await main() } catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
