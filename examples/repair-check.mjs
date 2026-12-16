// Optional live check. Use one Shrapnel agent to repair three tiny programs.
// A source or test file can run only if it exactly matches a reviewed version.
import assert from 'node:assert/strict';
import {execFileSync,spawnSync} from 'node:child_process';
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {root} from './local-model.mjs';
import {failure} from './recover.mjs';

const binary=resolve(process.env.SHRAPNEL_BIN || join(root,'target/dist/shrapnel'));
const fixture=name=>readFileSync(join(root,'examples/on-call',name),'utf8');
const cases=[
  {
    language:'JavaScript',source:'alerts.mjs',test:'check.mjs',failure,
    before:fixture('alerts.mjs'),after:fixture('expected/alerts.mjs'),
    checks:fixture('check.mjs'),command:[process.execPath,'check.mjs']
  },
  {
    language:'Python',source:'readings.py',test:'check.py',
    before:'def latest(readings):\n    return readings[0]\n',
    after:'def latest(readings):\n    return readings[-1]\n',
    checks:'from readings import latest\nassert latest([7]) == 7\nassert latest([5, 8, 3]) == 3, "Expected the last reading, 3"\n',
    failure:'Expected the last reading, 3',command:['python3','-B','check.py']
  },
  {
    language:'Rust',source:'price.rs',test:'check.rs',
    before:'pub fn subtotal(cents: u32, units: u32) -> u32 {\n    cents + units\n}\n',
    after:'pub fn subtotal(cents: u32, units: u32) -> u32 {\n    cents * units\n}\n',
    checks:'mod price;\nfn main() {\n    assert_eq!(price::subtotal(750, 4), 3000, "Four units at 750 cents should cost 3000");\n    assert_eq!(price::subtotal(100, 0), 0);\n}\n',
    failure:'Four units at 750 cents should cost 3000',command:['./check']
  }
];

function check(data,cwd,repaired) {
  assert.equal(readFileSync(join(cwd,data.source),'utf8'),repaired?data.after:data.before);
  assert.equal(readFileSync(join(cwd,data.test),'utf8'),data.checks);
  const options={cwd,encoding:'utf8',timeout:30000};
  // Resolve the pinned toolchain using the repository's rust-toolchain.toml.
  // Read the module and write its executable only in the temporary copy.
  if(data.language==='Rust')execFileSync('rustc',[
    '--edition=2024',join(cwd,data.test),'--out-dir',cwd
  ],{...options,cwd:root});
  const [command,...args]=data.command;
  const result=spawnSync(command,args,options);
  if(result.error)throw result.error;
  if(repaired)assert.equal(result.status,0,result.stderr);
  else {
    assert.notEqual(result.status,0);
    assert.ok(result.stderr.includes(data.failure),result.stderr);
  }
}

for(const data of cases) {
  const cwd=mkdtempSync(join(tmpdir(),'shrapnel-language-'));
  try {
    const options={cwd,encoding:'utf8',timeout:120000,env:{...process.env,SHRAPNEL_BIN:binary}};
    const call=(...args)=>JSON.parse(execFileSync(binary,args,options));
    writeFileSync(join(cwd,data.source),data.before);
    writeFileSync(join(cwd,data.test),data.checks);
    check(data,cwd,false);
    const run=JSON.parse(execFileSync(join(root,'junior'),[
      'repair',data.source,data.test,data.failure,'--db','first.sqlite','--checkpoints','steps','--json'
    ],options));
    assert.equal(run.wait.effect,'Review.approve');
    const recorded=JSON.parse(readFileSync(join(cwd,'steps/step-003.shrun')));
    rmSync(join(cwd,'first.sqlite'));
    // The original source stays in place so we can check it after approval.
    const [missing,...rest]=recorded.blocks;
    writeFileSync(join(cwd,'copy.shrun'),JSON.stringify({...recorded,blocks:rest.reverse()}));
    const restored=call('recover','copy.shrun','--out','copy.sqlite','--expect-digest',recorded.digest);
    assert.equal(restored.repaired_block,missing.index);
    assert.equal(restored.reused,2);
    assert.deepEqual(restored.wait,run.wait);
    const {before,after}=restored.wait.args;
    assert.equal(data.before.replace(before,()=>after),data.after,'Unexpected model edit. Stopping before approval.');
    const saved=(...args)=>call('--app','copy.sqlite',...args);
    assert.equal(saved('resume','1','--step','3','true').status,'completed');
    saved('export-files','--out','fixed');
    check(data,join(cwd,'fixed'),true);
    check(data,cwd,false);
    console.log(data.language+' · original fails · same two replies · corrected copy passes · original still fails');
  } finally {
    rmSync(cwd,{recursive:true,force:true});
  }
}
