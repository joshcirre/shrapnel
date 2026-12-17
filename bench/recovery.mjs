// Whole processes on a local disk. No browser clock, remote API or simulated
// inference. --live measures the installed model both loaded and from startup.
import assert from 'node:assert/strict';
import {execFileSync,spawnSync} from 'node:child_process';
import {mkdtempSync,readFileSync,rmSync,statSync} from 'node:fs';
import {arch,cpus,platform,release,tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {parseArgs} from 'node:util';
import {fileURLToPath} from 'node:url';
import {damage,example,failure,verify} from '../examples/recover.mjs';

const root=fileURLToPath(new URL('../',import.meta.url));

const {values:{runs,live,tool}}=parseArgs({options:{
  runs:{type:'string',default:'33'},live:{type:'string',default:'0'},tool:{type:'string',default:'0'}
}});
const count=Number(runs), inferences=Number(live), inspections=Number(tool);
assert.ok(Number.isInteger(count) && count>0 && count<=10000);
assert.ok(Number.isInteger(inferences) && inferences>=0 && inferences<=100);
assert.ok(Number.isInteger(inspections) && inspections>=0 && inspections<=100000);
const binary=resolve(process.env.SHRAPNEL_BIN || join(root,'target/dist/frag'));
process.env.SHRAPNEL_BIN=binary;
const {drive,withModel,defaultModel}=await import('../examples/local-model.mjs');
const cli=(...args)=>JSON.parse(execFileSync(binary,args,{cwd:root,encoding:'utf8'}));
const capture=db=>cli('--app','apps/repair.shr','capture','--root','examples/on-call','--out',db,'alerts.mjs','check.mjs');
const samples=new Map();
function record(name,start) {
  const duration=performance.now()-start;
  if(!samples.has(name))samples.set(name,[]);
  samples.get(name).push(duration);
}
function measure(name,fn) {
  const start=performance.now();
  const result=fn();
  record(name,start);
  return result;
}
function stats(times) {
  const sorted=times.toSorted((a,b)=>a-b);
  const at=p=>Number(sorted[Math.ceil(p*times.length)-1].toFixed(3));
  return {runs:times.length,median_ms:at(.5),p95_ms:at(.95)};
}
const label=execFileSync(binary,['--version'],{encoding:'utf8'}).trim();
const expected=verify(binary).wait;
for(let i=0;i<count;i++) {
  const result=verify(binary,measure,i%example.hashes.length);
  assert.deepEqual(result.wait,expected);
  const dir=mkdtempSync(join(tmpdir(),'shrapnel-capture-'));
  try {
    const baseline=measure('capture',()=>capture(join(dir,'copy.sqlite')));
    assert.deepEqual(baseline.files,['alerts.mjs','check.mjs']);
  } finally { rmSync(dir,{recursive:true,force:true}); }
}
if(inspections) {
  const {shrapnelRecoveryPlugin}=await import('../integrations/junior/index.mjs');
  const wasm=readFileSync(join(root,'target/site-runtime/wasm32-unknown-unknown/web/shrapnel.wasm'));
  const checkpoint=damage();
  const {inspect}=shrapnelRecoveryPlugin({wasm,checkpoint,digest:example.digest}).hooks.tools();
  const query=()=>inspect.execute(inspect.prepareArguments({through:2}));
  await query();
  for(let i=0;i<inspections;i++) {
    const start=performance.now();
    const result=await query();
    record('junior-inspect',start);
    assert.equal(result.next,expected.effect);
    assert.equal(result.repairedBlock,3);
    for(const key of ['before','after','path'])assert.equal(result.proposed[key],expected.args[key]);
  }
}
const sameEdit={};
async function fresh(server) {
  const dir=mkdtempSync(join(tmpdir(),'junior-fresh-'));
  const db=join(dir,'run.sqlite');
  const variant=server?'loaded-model':'new-model-process';
  try {
    const start=performance.now();
    capture(db);
    cli('--app',db,'call','repair',JSON.stringify({source_id:1,test_id:2,failure}));
    await drive({db,id:1,server,model:defaultModel});
    const result=cli('--app',db,'runs','1');
    record(variant,start);
    assert.equal(result.wait?.effect,'Review.approve');
    assert.equal(result.entry.answers.length,2);
    const same=['before','after','path'].every(key=>result.wait.args[key]===expected.args[key]);
    sameEdit[variant]=(sameEdit[variant]||0)+Number(same);
  } finally { rmSync(dir,{recursive:true,force:true}); }
}
let llamaBuild;
if(inferences) {
  const version=spawnSync('llama-server',['--version'],{encoding:'utf8'});
  if(version.error)throw version.error;
  llamaBuild=(version.stdout+version.stderr).match(/\bbuild (\d+)/)?.[1];
  for(let i=0;i<inferences;i++) await fresh();
  await withModel({model:defaultModel},async server=>{
    for(let i=0;i<inferences;i++) await fresh(server);
  });
}
console.log(JSON.stringify({
  host:{cpu:cpus()[0].model,arch:arch(),os:platform(),kernel:release(),node:process.version,cli:label},
  checkpoint:{sha256:example.digest,bytes:statSync(join(root,'examples/on-call/review.shrun')).size,
    blocks:example.hashes.length,lost:1,reused:2,model_calls:0},
  verified_copies:count,
  live:inferences?{model:'Qwen3 4B Instruct 2507 Q4_K_M',llama_build:llamaBuild,calls_per_run:2,same_edit:sameEdit}:null,
  timings:Object.fromEntries([...samples].map(([name,values])=>[name,stats(values)]))
},null,2));
