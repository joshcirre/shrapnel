// cargo build --locked && node --test tests/search.mjs
// Reconstruct a real search on a host with no filesystem or native readers.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {shrapnelHost} from '../integrations/junior/host.mjs';
import {bin, root} from './host.mjs';

const wasmPath = process.env.SHRAPNEL_WASM || execFileSync(join(root,'frag'),['host-runtime'],{encoding:'utf8'}).trim();
const module = new WebAssembly.Module(readFileSync(wasmPath));
const fresh = () => shrapnelHost(module);
const saved = ({checkpoint}) => ({checkpoint, digest:checkpoint.digest});

test('the bgrep and Blaze investigation survives a fresh worker at every step', t => {
  const dir = mkdtempSync(join(tmpdir(),'search-offline-'));
  t.after(()=>rmSync(dir,{recursive:true,force:true}));
  const source = readFileSync(join(root,'apps/junior-search.shr'),'utf8');
  const trace = JSON.parse(readFileSync(join(root,'apps/junior-search.test.json')));
  let state = fresh().start(source,trace.call.action,trace.call.args);
  for (const {request,value} of trace.answers) {
    assert.deepEqual(state.wait,request);
    assert.throws(()=>fresh().resume(saved(state),{...request,binding:'other/v1'},value));
    assert.throws(()=>fresh().resume(saved(state),request,{...value,revision:'different'}));
    assert.throws(()=>fresh().resume(saved(state),request,{...value,hits:Array(33).fill(value.hits[0])}));
    state = fresh().resume(saved(state),request,value);
  }
  assert.deepEqual(state.wait,trace.wait);
  assert.throws(()=>fresh().resume(saved(state),trace.wait,true));
  writeFileSync(join(dir,'review.shrun'),JSON.stringify(state.checkpoint));
  for (const through of [0,1,2]) {
    const native = JSON.parse(execFileSync(bin,['recover','review.shrun','--preview','--through',String(through),
      '--expect-digest',state.checkpoint.digest],{cwd:dir,env:{PATH:'',HOME:dir}}));
    assert.deepEqual(fresh().inspect(saved(state),through),native);
    assert.equal(native.committed,false);
    assert.equal(native.reused,through);
    assert.deepEqual(native.wait,trace.answers[through]?.request ?? trace.wait);
  }
});

test('the Junior launcher keeps operator paths relative to the calling directory', t => {
  const dir = mkdtempSync(join(tmpdir(),'junior-search-'));
  t.after(()=>rmSync(dir,{recursive:true,force:true}));
  const repo = join(dir,'project files');
  mkdirSync(repo);
  const git = (...args) => execFileSync('git',['-c','user.name=Local','-c','user.email=test@example.invalid',...args],
    {cwd:repo,env:{HOME:dir,PATH:'/usr/bin:/bin'}});
  git('init','-q');
  writeFileSync(join(repo,'main.shr'),'workspace Demo {}');
  git('add','main.shr');
  git('commit','-qm','Example');
  const result = JSON.parse(execFileSync(process.execPath,[join(root,'examples/junior.mjs'),'search','Demo',
    '--root','project files','--save=decision.shrun','--json'],{cwd:dir,env:{SHRAPNEL_BIN:bin,HOME:dir,PATH:'/usr/bin:/bin'}}));
  rmSync(repo,{recursive:true});
  const checkpoint = JSON.parse(readFileSync(join(dir,'decision.shrun')));
  const review = fresh().inspect({checkpoint,digest:result.digest});
  assert.equal(review.wait.provider,'approval');
  assert.deepEqual(review.wait.args.reports[0].hits,[{path:'main.shr',line:1,enclosing:''}]);
});
