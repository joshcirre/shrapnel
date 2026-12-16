// Run from the repository root. Use the same Rust program, inputs and
// toolchain on both sides. Archive a fixed baseline without touching Git HEAD.
import assert from 'node:assert/strict';
import {binaries,environment,median,run} from './build.mjs';

const baseline = process.argv[2] || '12f24dce66a54eff8be0485d1f4ff34b7a471ea5';
const rounds = 5;
binaries(baseline,'measure',(before,after) => {
  const cases = new Map();
  let order;
  for (let round = 0; round < rounds; ++round) {
    const programs = [['before',before],['after',after]];
    for (const [group,binary] of round % 2 ? programs.reverse() : programs) {
      console.error('Round',round+1,'/',rounds,group);
      // Both versions resolve all input paths against this checkout.
      const {results} = JSON.parse(run(binary,[]));
      order ??= results.map(r => r.case);
      assert.deepEqual(results.map(r => r.case),order);
      for (const r of results) {
        assert.equal(r.samples_ns.length,31);
        assert.ok(r.median_ns > 0);
        if (!cases.has(r.case)) cases.set(r.case,{case:r.case,before:[],after:[]});
        cases.get(r.case)[group].push(r.median_ns);
      }
    }
  }
  const results = [...cases.values()].map(({before,after,...rest}) => ({
    ...rest,before_ns:median(before),after_ns:median(after),before_runs_ns:before,after_runs_ns:after
  }));
  console.log(JSON.stringify({baseline,...environment(),rounds,
    sample:'median of 31 warm batch means, ns/op',results},null,2));
});
