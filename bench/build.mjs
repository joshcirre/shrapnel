// Use the current harness for both versions. A temporary Git archive keeps
// older Cargo locks and sources isolated from the developer's checkout.
import {execFileSync} from 'node:child_process';
import {copyFileSync, mkdirSync, mkdtempSync, rmSync} from 'node:fs';
import {cpus} from 'node:os';
import {join} from 'node:path';

export const run = (bin, args, opts = {}) => execFileSync(bin,args,{encoding:'utf8',...opts});
export const median = values => [...values].sort((a,b) => a-b)[Math.floor(values.length/2)];
export const environment = () => ({
  revision:run('git',['rev-parse','HEAD']).trim(),
  cpu:cpus()[0].model,arch:process.arch,os:process.platform,
  compiler:run('rustc',['--version']).trim()
});

export function archived(baseline,measure) {
  // Use the resolved object name in archive, even for a symbolic revision.
  const rev=run('git',['rev-parse','--verify','--end-of-options',baseline+'^{commit}']).trim();
  mkdirSync('target',{recursive:true});
  const temp = mkdtempSync('target/comparison-');
  try {
    const files = ['Cargo.toml','Cargo.lock','src','apps'];
    if (run('git',['ls-tree','--name-only',rev,'build.rs']).trim()) files.push('build.rs');
    const input = run('git',['archive',rev,...files],{encoding:'buffer',maxBuffer:16*1024*1024});
    run('tar',['-x','-C',temp],{input});
    return measure(temp);
  } finally {
    rmSync(temp,{recursive:true,force:true});
  }
}

export function binaries(baseline,example,measure) {
  const build = cwd => run('cargo',['build','--locked','--release','--example',example,'--target-dir','target'],{cwd});
  const out = join('target/release/examples',example);
  return archived(baseline,temp=>{
    mkdirSync(join(temp,'examples'));
    const harness = 'examples/'+example+'.rs';
    copyFileSync(harness,join(temp,harness));
    build(temp);
    build('.');
    return measure(join(temp,out),out);
  });
}
