import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {mkdtempSync,rmSync,writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import test from 'node:test';
import {fileURLToPath} from 'node:url';

const cwd=fileURLToPath(new URL('../',import.meta.url));
const check=(...args)=>spawnSync(process.execPath,['bench/check.mjs',...args],{cwd,encoding:'utf8'});

test('read both the interpreter and the journal sample formats',()=>{
  const native=check('--each','bench/runtime/native.json','bench/runtime/journal.json');
  assert.equal(native.status,0,native.stderr);
  assert.match(native.stdout,/PASS journal .* 5\/5/);
});

test('evaluate unrounded samples, check paired rounds on request and reject incomplete input',t=>{
  const tmp=mkdtempSync(join(tmpdir(),'shrapnel-timing-'));
  t.after(()=>rmSync(tmp,{recursive:true,force:true}));
  const file=join(tmp,'samples.json');
  const write=after=>writeFileSync(file,JSON.stringify({
    baseline:'old',revision:'new',rounds:3,
    results:[
      {case:'replay',before_runs_ns:[100,100,100],after_runs_ns:[20,20,20]},
      {case:'editor',before_runs_ns:[100,100,100],after_runs_ns:after}
    ]
  }));
  write([89,90,110]);
  assert.equal(check(file).status,0);
  assert.equal(check('--min=10.1',file).status,1);
  assert.equal(check('--each',file).status,1);
  write([110,109,112]);
  const slower=check(file);
  assert.equal(slower.status,1);
  assert.match(slower.stdout,/PASS replay/);
  assert.match(slower.stdout,/MISS editor -/);
  write([90.001,90.001,90.001]);
  assert.equal(check(file).status,1);
  assert.match(check(file).stdout,/MISS editor <10%/);
  write([79,80]);
  assert.equal(check(file).status,2);
  assert.equal(check('--min=invalid',file).status,2);
});
