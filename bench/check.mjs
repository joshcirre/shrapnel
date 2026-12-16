// Check saved samples offline. A fast workload cannot hide a slower one.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {parseArgs} from 'node:util';
import {median} from './build.mjs';

const {values,positionals}=parseArgs({
  allowPositionals:true,
  options:{min:{type:'string',default:'10'},each:{type:'boolean'}}
});
const minimum=Number(values.min);
if(!positionals.length || !values.min.trim() || !(minimum>=0 && minimum<100)) {
  console.error('Usage: node bench/check.mjs [--min=10] [--each] <samples.json> ...');
  process.exit(2);
}
const saved=(before,after)=>100*(before-after)/before;
const percent=n=>n<minimum && Number(n.toFixed(2))>=minimum?'<'+minimum+'%':n.toFixed(2)+'%';
let missed=false;
for(const file of positionals) {
  try {
    const {results,rounds,baseline,revision}=JSON.parse(readFileSync(file,'utf8'));
    assert.ok(Number.isSafeInteger(rounds) && rounds>0 && rounds%2===1,'Expected an odd number of rounds');
    assert.ok(Array.isArray(results) && results.length,'No samples');
    console.log(file,baseline.slice(0,8)+' → '+revision.slice(0,8),'· time saved · target '+minimum+'%');
    function check(name,before,after) {
      for(const [label,side] of [['before',before],['after',after]]) {
        assert.ok(Array.isArray(side) && side.length===rounds && side.every(n=>Number.isFinite(n) && n>0),
          name+' needs '+rounds+' positive '+label+' samples');
      }
      const delta=saved(median(before),median(after));
      const pairs=before.map((n,i)=>saved(n,after[i]));
      const passes=pairs.filter(n=>n>=minimum).length;
      const ok=delta>=minimum && (!values.each || passes===rounds);
      missed ||= !ok;
      console.log(ok?'PASS':'MISS',name,percent(delta),'·',passes+'/'+rounds,'pairs met target · worst',percent(Math.min(...pairs)));
    }
    if(results[0].group) {
      // Each process times the in-memory revision loop in microseconds.
      assert.deepEqual(results.map(r=>r.group),['before','after']);
      check('journal',...results.map(r=>r.runs.map(run=>run.elapsed_us)));
    } else {
      for(const item of results) {
        assert.ok(typeof item.case==='string' && item.case,'Missing workload name');
        check(item.case,item.before_runs_ns,item.after_runs_ns);
      }
    }
  } catch(error) {
    console.error(file,error.message);
    process.exitCode=2;
  }
}
if(missed && !process.exitCode)process.exitCode=1;
