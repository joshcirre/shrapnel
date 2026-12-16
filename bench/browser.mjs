// Compare two Shrapnel interpreters through the exact landing-page bridge.
// Run ./website/build.sh and install tests/browser first. No server or network.
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {createRequire} from 'node:module';
import {homedir} from 'node:os';
import {resolve} from 'node:path';
import {deflateSync} from 'node:zlib';
import {archived,environment,median,run} from './build.mjs';

const require=createRequire(new URL('../tests/browser/package.json',import.meta.url));
const name=process.env.BROWSER||'chromium';
const engine=require('playwright-core')[name];
const baseline=process.argv[2]||'43006006ed3042935c184eb717ec7a8c3bb0d47f';
const rounds=5;
// Longer batches help when the browser rounds performance.now() to 1 ms.
const minBatchMs=Number(process.env.MIN_BATCH_MS??8);
const only=process.env.ONLY_CASE||null;
assert.ok(Number.isInteger(minBatchMs) && minBatchMs>=1 && minBatchMs<=1000);
const html=readFileSync('target/landing/index.html','utf8');
const template=html.match(/<template data-shrapnel[^>]*>[\s\S]*?<\/template>/)?.[0];
assert.ok(template,'Run ./website/build.sh first');
const bridge=readFileSync('src/browser/runtime.js','utf8');

function build(cwd) {
  const cargo=process.env.CARGO_HOME||resolve(homedir(),'.cargo');
  const flags=[
    process.env.CARGO_ENCODED_RUSTFLAGS||process.env.RUSTFLAGS?.replaceAll(' ','\x1f'),
    '--remap-path-prefix='+cargo+'=/cargo',
    '--remap-path-prefix='+resolve(cwd)+'=/shrapnel'
  ].filter(Boolean).join('\x1f');
  run('cargo',['build','--quiet','--locked','--profile','web','--lib','--no-default-features',
    '--features','playback','--target','wasm32-unknown-unknown','--target-dir','target/site-runtime'],
    {cwd,env:{...process.env,CARGO_ENCODED_RUSTFLAGS:flags}});
  return readFileSync(resolve(cwd,'target/site-runtime/wasm32-unknown-unknown/web/shrapnel.wasm'));
}

const modules={before:archived(baseline,build),after:build('.')};
const info=Object.fromEntries(Object.entries(modules).map(([k,data])=>[k,{
  bytes:data.length,deflate_bytes:deflateSync(data).length,sha256:createHash('sha256').update(data).digest('hex')
}]));
const cases=new Map();
const browser=await engine.launch();
try {
  const order=['before','after'];
  for(let round=0;round<rounds;round++) {
    for(const side of order) {
      const page=await browser.newPage();
      await page.context().setOffline(true);
      await page.setContent(template);
      await page.addScriptTag({content:bridge});
      console.error(name,round+1,'/',rounds,side);
      const samples=await page.evaluate(async ({wasm,minBatchMs,only})=>{
        window.LAB=JSON.parse(document.querySelector('template[data-shrapnel]').content.textContent);
        LAB.wasm=wasm;
        const engine=await loadInterpreter();
        const purchase=engine.player(LAB.comparison.file);
        const music=engine.player(LAB.timeline.instrument.file);
        const before=purchase({choose:LAB.comparison.before});
        const branch={run:before.run,at:before.run.steps.length-1,choose:[LAB.comparison.after]};
        const song={choose:LAB.timeline.instrument.phrase};
        const cases={
          replay:()=>engine.repeat(),
          fork:()=>engine.run(engine.total,true),
          checkout:()=>purchase(branch,true),
          melody:()=>music(song,true),
          check:()=>engine.check(LAB.files[LAB.comparison.file])
        };
        const measurements={};
        for(const [key,run] of Object.entries(cases)) {
          if(only && only!==key)continue;
          const expected=run();
          for(let i=0;i<50;++i)run();
          let result;
          function time(n) {
            const start=performance.now();
            for(let i=0;i<n;++i)result=run();
            return performance.now()-start;
          }
          let n=1;
          while(time(n)<minBatchMs && n<65536)n*=2;
          const times=Array.from({length:31},()=>Math.round(time(n)*1e6/n));
          if(JSON.stringify(result)!==JSON.stringify(expected))throw new Error(key+' was inconsistent');
          measurements[key]={result,times};
        }
        return measurements;
      },{wasm:deflateSync(modules[side]).toString('base64'),minBatchMs,only});
      assert.ok(Object.keys(samples).length,'Unknown ONLY_CASE');
      await page.close();
      for(const [key,{result,times}] of Object.entries(samples)) {
        if(!cases.has(key))cases.set(key,{expected:result,before:[],after:[]});
        const sample=cases.get(key);
        assert.deepEqual(result,sample.expected,key+' changed its output');
        const ns=median(times);
        assert.ok(ns>0,'Browser timer is too coarse');
        sample[side].push(ns);
      }
    }
    order.reverse();
  }
  const results=Array.from(cases,([key,{before,after}])=>({
    case:key,before_ns:median(before),after_ns:median(after),before_runs_ns:before,after_runs_ns:after
  }));
  console.log(JSON.stringify({baseline,...environment(),browser:name,version:browser.version(),
    profile_override:process.env.CARGO_PROFILE_WEB_OPT_LEVEL??null,min_batch_ms:minBatchMs,only,
    modules:info,rounds,sample:'median of 31 warm batch means, ns/op',results},null,2));
} finally {
  await browser.close();
}
