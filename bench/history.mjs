// Run the identical scan-and-revise workload in fresh processes.
// /usr/bin/time reports bytes on macOS and KiB with GNU time on Linux.
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {binaries, environment, median} from './build.mjs';

const baseline = process.argv[2] || 'f2f9f934e4215a6670190dd97e74eb6dd60e6d99';
const rounds = 5;
const darwin = process.platform === 'darwin';
assert.ok(darwin || process.platform === 'linux','Requires BSD or GNU /usr/bin/time.');
function sample(binary) {
  const timer = spawnSync('/usr/bin/time',[darwin ? '-l' : '-v',binary],
    {encoding:'utf8',env:{...process.env,LC_ALL:'C'}});
  assert.equal(timer.status,0,timer.error?.message || timer.stderr);
  const size = timer.stderr.match(darwin ? /(\d+)\s+maximum resident set size/ :
    /Maximum resident set size \(kbytes\):\s*(\d+)/);
  assert.ok(size,timer.stderr);
  const result = JSON.parse(timer.stdout);
  return {...result,peak_rss_bytes:Number(size[1])*(darwin ? 1 : 1024)};
}

binaries(baseline,'revisions',(before,after) => {
  const data = {before:[],after:[]};
  let reference;
  for (let round = 0; round < rounds; round++) {
    const binaries = Object.entries({before,after});
    for (const [name,exe] of round % 2 ? binaries.reverse() : binaries) {
      const {elapsed_us,peak_rss_bytes,...run} = sample(exe);
      reference ??= run;
      assert.deepEqual(run,reference,'Both runs must retain identical journal evidence.');
      data[name].push({elapsed_us,peak_rss_bytes});
    }
  }
  const results = Object.entries(data).map(([group,runs]) => ({
    group, elapsed_us:median(runs.map(r => r.elapsed_us)),
    peak_rss_bytes:median(runs.map(r => r.peak_rss_bytes)), runs
  }));
  console.log(JSON.stringify({baseline,...environment(),...reference,rounds,results},null,2));
});
