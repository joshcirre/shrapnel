// Local runner for apps/junior.shr. No delivery credentials or approval API.
import {execFileSync,spawnSync} from 'node:child_process';
import {mkdirSync} from 'node:fs';
import {dirname, relative, resolve} from 'node:path';
import {parseArgs} from 'node:util';
import {binary, defaultModel, desk, drive, root} from './local-model.mjs';

const help = `Usage:
  ./junior incident [--out NEW_DIR]          Replay a captured checkout and test Junior's repair
  ./junior check --demo [--try CompareParent]  Reopen a failed GitHub check
  ./junior search TEXT [PATH...] [--save FILE.shrun]  Search a local Git commit and pause for review
  ./junior ask 42 "What changed in the latest release?"
  ./junior repair SOURCE TEST "Failure message" --root DIR --db NEW.sqlite
  ./junior continue RUN_ID
  ./junior dev
  ./junior import-trace FILE.json --db NEW.sqlite
  ./junior fetch-model   Download and verify Qwen3 4B Instruct (2.50 GB)

Options:
  --db FILE       Local journal, default .shrapnel/Junior.sqlite
  --root DIR      Git root for search or directory for repair's two files (default cwd)
  --save FILE     Write a portable checkpoint before approval
  --checkpoints DIR  Save at each model step and review in a new directory
  --model FILE    Local GGUF for llama-server (see docs/junior.md)
  --port PORT     Use an existing model server at 127.0.0.1 instead
  --listen PORT   Local review desk port for dev, default 7317
  --json          Print the full run as JSON on stdout

Repair passes both selected files and the failure to your local model.
It never runs your tests or changes the original files.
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
  if (process.argv[2] === 'search') {
    // Resolve operator paths before invoking a custom SHRAPNEL_BIN or
    // the old checkout-relative launcher. Both can change directories.
    const args = process.argv.slice(3);
    const pathOptions = new Set(['root','bgrep','blaze','save','out']);
    const options = Object.fromEntries([...pathOptions,'rev','limit','ext'].map(key=>[key,{type:'string'}]));
    const {tokens,values} = parseArgs({args,options,strict:false,tokens:true,allowPositionals:true});
    for (const token of tokens) {
      if (token.kind !== 'option' || !pathOptions.has(token.name) || typeof token.value !== 'string') continue;
      if (token.inlineValue) args[token.index] = '--'+token.name+'='+resolve(token.value);
      else args[token.index+1] = resolve(token.value);
    }
    if (values.root === undefined) args.unshift('--root',process.cwd());
    const result = spawnSync(binary,['search',...args],{stdio:'inherit'});
    if (result.error) throw result.error;
    process.exitCode = result.status ?? 1;
    return;
  }
  if (process.argv[2] === 'incident') {
    const {incident} = await import('./incident/run.mjs');
    return incident(process.argv.slice(3));
  }
  if (process.argv[2] === 'check') {
    const {check} = await import('./junior-check.mjs');
    return check(process.argv.slice(3));
  }
  const {values, positionals} = parseArgs({
    options: {db:{type:'string'},root:{type:'string'},save:{type:'string'},checkpoints:{type:'string'},
      model:{type:'string'},port:{type:'string'},listen:{type:'string'},json:{type:'boolean'},help:{type:'boolean',short:'h'}},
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
  if (values.root !== undefined && verb !== 'repair') throw new Error('--root is only available with repair.');
  if (values.save !== undefined && (!values.save || !['repair','ask','continue'].includes(verb))) throw new Error(help);
  if (values.checkpoints !== undefined && (!values.checkpoints || !['repair','ask','continue'].includes(verb))) throw new Error(help);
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
  const repair = verb === 'repair' && positionals.length === 4 && positionals[3].trim().length > 0 && values.db;
  if (!start && !repair && !(verb === 'continue' && positionals.length === 2)) throw new Error(help);
  const n = repair ? 1 : number(identifier);
  const display = (value) => JSON.stringify(value,null,2);
  const saved = (...args) => shr('--app',db,...args);
  if (start || repair) mkdirSync(dirname(db),{recursive:true});
  let run;
  if (repair) {
    shr('--app','apps/repair.shr','capture','--root',resolve(values.root ?? '.'),'--out',db,'--',identifier,question);
    run = saved('call','repair',JSON.stringify({source_id:1,test_id:2,failure:positionals[3]}));
  } else {
    run = start
      ? shr('--app','apps/junior.shr','--db',db,'call','investigate',JSON.stringify({id:n,question}))
      : saved('runs',String(n));
  }
  const {id} = run;
  if (run.wait?.provider === 'model') {
    try {
      await drive({db,id,port,model,checkpoints:values.checkpoints && resolve(values.checkpoints)});
    } catch (error) {
      console.error('Run '+id+' is saved. To retry, use ./junior continue '+id+' --db '+file+' with your model options.');
      throw error;
    }
  }
  const result = saved('runs',String(id));
  if (values.save) result.saved = saved('save-run',String(id),'--out',resolve(values.save));
  if (values.json) console.log(display(result));
  else {
    console.log('Run '+id+' · '+result.status+' · '+JSON.stringify(journal));
    for (const {request,value} of result.entry.answers ?? []) {
      console.log(request.step,request.effect,JSON.stringify(value));
    }
    if (result.wait?.provider === 'approval') {
      const {step,args} = result.wait;
      if (args.path) {
        console.log('\nReview the change to',JSON.stringify(args.path));
        console.log('-',JSON.stringify(args.before));
        console.log('+',JSON.stringify(args.after));
      } else {
        console.log('\nReview the local preview for',JSON.stringify(args.channel));
        // Keep terminal controls from untrusted inputs escaped.
        console.log(JSON.stringify(args.body).slice(1,-1).replaceAll('\\n','\n'));
      }
      const command = './frag --app '+file+' resume '+id+' --step '+step;
      console.log('\nRecord locally   '+command+' true');
      console.log('Decline          '+command+' false');
    }
    if (result.failure) console.error('Stopped with '+result.failure);
    if (result.saved) console.log('Checkpoint      ',JSON.stringify(result.saved));
    console.log('Verify offline   ./frag --app '+file+' replay '+id);
  }
  if (result.failure) process.exitCode = 1;
}

try { await main() } catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
