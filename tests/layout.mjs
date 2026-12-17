// Hand an indented fuse between the stateless Wasm host and the native CLI.
// No live providers, approvals or network calls.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {shrapnelHost} from '../integrations/junior/host.mjs';
import {bin, root} from './host.mjs';

const load = path => readFileSync(join(root,path),'utf8');
const wasm = process.env.SHRAPNEL_WASM || execFileSync(join(root,'frag'),['host-runtime'],{encoding:'utf8'}).trim();
const module = new WebAssembly.Module(readFileSync(wasm));
const fresh = () => shrapnelHost(module);
const saved = checkpoint => ({checkpoint, digest:checkpoint.digest});

test('an indented fuse survives a lost shard, a new worker and a native replay', t => {
  const dir = mkdtempSync(join(tmpdir(),'frag-layout-'));
  t.after(()=>rmSync(dir,{recursive:true,force:true}));
  const source = load('examples/frag/dispatch.shr');
  const seed = load('examples/frag/dispatch.seed.json');
  const {call,answers,wait} = JSON.parse(load('examples/frag/dispatch.test.json'));
  const first = fresh().start(source,call.action,call.args,seed);
  assert.deepEqual(first.wait,answers[0].request);
  const next = fresh().resume(saved(first.checkpoint),first.wait,answers[0].value);
  assert.deepEqual(next.wait,wait);
  assert.ok(next.checkpoint.runtime.requires.includes('layout/v1'));
  const omitted = next.checkpoint.blocks.shift().index;
  next.checkpoint.blocks.reverse();
  const report = fresh().inspect(saved(next.checkpoint));
  assert.equal(report.repaired_block,omitted);
  assert.deepEqual(report.wait,wait);
  assert.throws(()=>fresh().resume(saved(next.checkpoint),wait,true),/bound read/);
  writeFileSync(join(dir,'review.shrun'),JSON.stringify(next.checkpoint));
  const native = JSON.parse(execFileSync(bin,[
    'recover','review.shrun','--expect-digest',next.checkpoint.digest,'--json'
  ],{cwd:dir,env:{PATH:''}}));
  assert.deepEqual(native.wait,wait);
  assert.equal(native.repaired_block,omitted);
  assert.equal(native.committed,false);
});

test('the indented agent starter reproduces the original brace-based review', () => {
  const pinned = JSON.parse(load('examples/junior-check/review.shrun'));
  const report = fresh().compare(saved(pinned),load('src/templates/agent.shr'));
  assert.equal(report.matches,true);
  assert.notEqual(report.original.source_digest,report.candidate.source_digest);
  assert.equal(report.committed,false);
});
