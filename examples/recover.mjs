// Reproduce the complete, public example. Never execute arbitrary exports.
// The before, after and test must match the reviewed files byte for byte.
import assert from 'node:assert/strict';
import {execFileSync,spawnSync} from 'node:child_process';
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {fileURLToPath,pathToFileURL} from 'node:url';

const here = fileURLToPath(new URL('./on-call/',import.meta.url));
const repo = resolve(here,'../..');
const bytes = name => readFileSync(join(here,name));
export const example = JSON.parse(bytes('review.shrun'));
export const failure = '5 errors: expected true, received false';

export function damage(drop = 3) {
  const blocks = example.blocks.filter(({index})=>index !== drop).reverse();
  assert.equal(blocks.length,example.hashes.length-1);
  return JSON.stringify({...example,blocks});
}

export function verify(binary,measure=(_,fn)=>fn(),drop=3) {
  const cwd = mkdtempSync(join(tmpdir(),'junior-recovery-'));
  try {
    const options = {cwd,encoding:'utf8',timeout:15000};
    const cli = (...args)=>JSON.parse(execFileSync(binary,args,options));
    const saved = (...args)=>cli('--app','copy.sqlite',...args);
    writeFileSync(join(cwd,'damaged.shrun'),damage(drop));
    const restored = measure('recover',()=>cli('recover','damaged.shrun','--out','copy.sqlite','--expect-digest',example.digest));
    assert.equal(restored.repaired_block,drop);
    assert.equal(restored.reused,2);
    assert.equal(restored.wait.effect,'Review.approve');
    const intact=measure('open-sqlite',()=>saved('runs','1'));
    assert.deepEqual(intact.wait,restored.wait);
    const replay = measure('replay',()=>saved('replay','1'));
    assert.equal(replay.verified,true);
    assert.deepEqual(replay.run.wait,restored.wait);
    assert.equal(replay.run.entry.call.args.failure,failure);
    const sealed = measure('save-run',()=>saved('save-run','1','--out','saved.shrun'));
    assert.equal(sealed.digest,example.digest);
    const check = (folder,expected)=>{
      const exported=measure('export-files',()=>saved('export-files','--out',folder));
      assert.deepEqual(exported.files,['alerts.mjs','check.mjs']);
      assert.deepEqual(readFileSync(join(cwd,folder,'alerts.mjs')),bytes(expected));
      assert.deepEqual(readFileSync(join(cwd,folder,'check.mjs')),bytes('check.mjs'));
      return measure('node-'+folder,()=>spawnSync(process.execPath,[folder+'/check.mjs'],options));
    };
    const before = check('before','alerts.mjs');
    assert.equal(before.status,1);
    assert.ok(before.stderr.includes('Error: '+failure));
    const accepted = measure('resume',()=>saved('resume','1','--step','3','true'));
    assert.equal(accepted.status,'completed');
    const after = check('after','expected/alerts.mjs');
    assert.equal(after.status,0,after.stderr);
    assert.equal(saved('replay','1').verified,true);
    assert.deepEqual(readFileSync(join(cwd,'before/alerts.mjs')),bytes('alerts.mjs'));
    return restored;
  } finally {
    rmSync(cwd,{recursive:true,force:true});
  }
}

if (process.argv[1] && import.meta.url===pathToFileURL(process.argv[1]).href) {
  if (!process.env.SHRAPNEL_BIN) execFileSync(join(repo,'frag'),['--version']);
  const binary=resolve(process.env.SHRAPNEL_BIN || join(repo,'target/debug/frag'));
  const result=verify(binary);
  console.log('Recovered Junior from '+(result.blocks-1)+' of '+result.blocks+' data shards and one parity shard.');
  console.log('Replayed two saved model answers. No new inference.');
  console.log('Before approval   '+failure);
  console.log('- '+result.wait.args.before+'\n+ '+result.wait.args.after);
  console.log('After approval    3/3 checks passed on the copy. The original still fails.');
}
