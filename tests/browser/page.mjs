// Run against the allowlisted Pages output or compare a live deployment
// byte for byte with the local build. No model, API key or server required.
import {before, test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {readFileSync, readdirSync, mkdtempSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';
import {chromium, firefox, webkit} from 'playwright-core';
import axe from 'axe-core';

const root = fileURLToPath(new URL('../../',import.meta.url));
const site = join(root,'target','landing');
const remote = process.env.LANDING_URL;
const origin = remote ? new URL(remote).origin : 'https://landing.test';
const engines = {chromium,firefox,webkit};
const files = new Map();
let headers, downloadHeaders;
const read = name => readFileSync(files.get(name),'utf8');
const cli = (...args) => JSON.parse(execFileSync(process.env.SHR_BIN || join(root,'target/debug/shrapnel'),[
  '--app','website/incident.shr','playback','website/incident.run.json',...args
],{cwd:root}));
const attachment = 'attachment; filename="shrapnel.html"';

before(() => {
  execFileSync('./website/build.sh',[],{cwd:root});
  const rules = readFileSync(join(site,'_headers'),'utf8').trim().split('\n\n');
  [headers, downloadHeaders] = rules.map(rule=>Object.fromEntries(rule.split('\n').slice(1).map(line=>{
    const i=line.indexOf(':');
    return [line.slice(0,i).trim(),line.slice(i+1).trim()];
  })));
  for (const entry of readdirSync(site,{recursive:true,withFileTypes:true})) {
    if (entry.name === '_headers' || !entry.isFile()) continue;
    const file = join(entry.parentPath,entry.name);
    files.set(file.slice(site.length).replace(/index\.html$/,''),file);
  }
});

test('only public screens, synthetic sample data and named assets are staged',async () => {
  assert.deepEqual([...files.keys()].sort(),[
    '/', '/404.html', '/assets/arrow.svg', '/assets/code.svg', '/assets/geist-license.txt',
    '/assets/geist.woff2', '/assets/lab.js', '/assets/mark.svg', '/assets/playback.wasm',
    '/assets/preview.png', '/assets/shrapnel.svg', '/assets/site.css', '/example.seed.json', '/example.shr.txt',
    '/example/', '/home.shr.txt','/incident.run.json','/incident.seed.json','/incident.shr.txt',
    '/method.txt','/notify.shr.txt','/portable/'
  ]);
  for (const name of ['home','example','incident','notify']) {
    assert.equal(read('/'+name+'.shr.txt'),readFileSync(join(root,'website',name+'.shr'),'utf8'));
  }
  assert.equal(downloadHeaders['Content-Disposition'],attachment);
  assert.match(read('/'),/property="og:image" content="https:\/\/shrapnel-lang\.pages\.dev\/assets\/preview\.png"/);
  const card=readFileSync(files.get('/assets/preview.png'));
  assert.deepEqual([card.readUInt32BE(16),card.readUInt32BE(20)],[1200,630]);
  assert.doesNotMatch(headers['Content-Security-Policy'],/'unsafe-inline'|'unsafe-eval'/);
  assert.match(read('/portable/'),/Content-Security-Policy/);
  assert.doesNotMatch(read('/portable/'),/<(script|link|img) [^>]*(src|href)="\//);
  if (!remote) return;
  for (const [url,file] of files) {
    const result = await fetch(origin+url,{signal:AbortSignal.timeout(20000)});
    assert.equal(result.status,200,url);
    assert.equal(result.headers.get('content-security-policy'),headers['Content-Security-Policy'],url);
    if (url==='/portable/') assert.equal(result.headers.get('content-disposition'),attachment);
    if (url==='/assets/playback.wasm') assert.match(result.headers.get('content-type'),/^application\/wasm/);
    assert.ok(Buffer.from(await result.arrayBuffer()).equals(readFileSync(file)),'Content differs at '+url);
  }
  const missing = await fetch(origin+'/missing-page',{signal:AbortSignal.timeout(10000)});
  assert.equal(missing.status,404);
});

test('native and zero-import Wasm agree at each checkpoint including an overridden reply',()=>{
  const wasm=new WebAssembly.Module(readFileSync(files.get('/assets/playback.wasm')));
  assert.deepEqual(WebAssembly.Module.imports(wasm),[]);
  const api=new WebAssembly.Instance(wasm).exports;
  assert.equal(api.shrapnel_playback_v1(),1);
  function invoke(op,value) {
    const bytes=Buffer.from(JSON.stringify(value));
    const ptr=api.input(bytes.length);
    new Uint8Array(api.memory.buffer,ptr,bytes.length).set(bytes);
    const length=api.invoke(op);
    return JSON.parse(Buffer.from(api.memory.buffer,api.output(),length).toString());
  }
  const data={source:read('/incident.shr.txt'),seed:read('/incident.seed.json'),recording:JSON.parse(read('/incident.run.json'))};
  const original=cli();
  assert.deepEqual(invoke(0,data),original);
  assert.equal(original.reused,3);
  assert.equal(original.wait.args.channel,'#identity');
  for (const through of [0,1,2,3]) {
    assert.deepEqual(invoke(1,{through}),cli('--through',String(through)));
  }
  const fork={through:2,answer:{team:'Checkout'}};
  const branch=invoke(1,fork);
  assert.deepEqual(branch,cli('--through','2','--answer',JSON.stringify(fork.answer)));
  assert.equal(branch.wait.args.channel,'#checkout');
  assert.equal(branch.reused,2);
  assert.match(invoke(1,{...fork,approval:original.wait}).error,/current preview/);
  assert.deepEqual(invoke(1,{...fork,approval:branch.wait}).effects,[
    {effect:'Chat.post',args:branch.wait.args,preview:true}
  ]);
  const bad=invoke(2,read('/notify.shr.txt').replace(' needs Chat.post',''));
  assert.equal(bad.location.line,7);
  assert.match(bad.error,/Must declare Chat.post/);
  assert.deepEqual(invoke(1,{}),original);
  assert.match(invoke(0,{...data,seed:data.seed.replace('4810 ms','4811 ms')}).error,/Divergent replay at step 1/);
  assert.match(invoke(1,{}).error,/Load a recording first/);
});

async function accessibility(page) {
  await page.evaluate(()=>document.fonts.ready);
  // Measure the settled interface, after the dialog entrance has faded in.
  await page.evaluate(()=>Promise.allSettled(document.getAnimations().map(a=>a.finished)));
  const issues = await page.evaluate(async () => (await window.axe.run(document,{
    runOnly:{type:'tag',values:['wcag2a','wcag2aa','wcag21a','wcag21aa']}
  })).violations.map(v=>[v.id,v.nodes.map(n=>[n.target,n.failureSummary])]));
  assert.deepEqual(issues,[]);
}
async function layout(page) {
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true,
    'Unexpected horizontal scrolling at '+page.viewportSize().width);
}
async function check(page,heading) {
  await page.waitForLoadState('load');
  await page.getByRole('heading',{level:1,name:heading}).waitFor();
  assert.equal(await page.getByRole('main').count(),1);
  await layout(page);
  assert.equal(await page.locator('script').count(),heading.startsWith('Build')?1:0);
}
async function save(page,control,into) {
  const event = page.waitForEvent('download');
  await control.click();
  const item = await event;
  const path = join(into,item.suggestedFilename());
  await item.saveAs(path);
  return path;
}
async function ready(page) {
  await page.locator('html[data-lab=ready]').waitFor();
  await page.evaluate(()=>document.fonts.ready);
}
const text=async(page,sel)=>(await page.locator(sel).innerText()).replace(/\s+/g,' ').trim();
const click=(page,name)=>page.getByRole('button',{name,exact:true}).click();
const dismiss=async page=>{
  await page.keyboard.press('Escape');
  await page.locator('dialog').waitFor({state:'detached'});
};

function launch(engine,label,fn) {
  test(engine+' · '+label,{timeout:remote?150000:60000},async t=>{
    const browser = await engines[engine].launch();
    t.after(()=>browser.close());
    const tmp=mkdtempSync(join(tmpdir(),'shrapnel-lab-'));
    t.after(()=>rmSync(tmp,{force:true,recursive:true}));
    const errors = [],requests=[];
    async function open(width,options={}) {
      const page=await browser.newPage({viewport:{width,height:850},...options});
      page.setDefaultTimeout(remote ? 18000 : 6000);
      page.on('pageerror',e=>errors.push(e.message));
      page.on('console',msg=>{if(msg.type()==='error') errors.push(msg.text().slice(0,250))});
      page.on('request',req=>{if(req.url().startsWith('http'))requests.push(req.url())});
      await page.route('**/*',route=>{
        const url=new URL(route.request().url());
        if(['blob:','file:','data:'].includes(url.protocol))return route.continue();
        const file=files.get(url.pathname);
        if(url.origin!==origin || !file) {
          errors.push(url.href);
          return route.abort();
        }
        const rules=url.pathname==='/portable/'?{...headers,...downloadHeaders}:headers;
        return remote?route.continue():route.fulfill({path:file,headers:rules});
      });
      if(options.javaScriptEnabled!==false)await page.addInitScript({content:axe.source});
      return page;
    }
    await fn({open,requests,tmp,engine});
    assert.deepEqual(errors,[]);
  });
}

async function staticScreen({open}) {
  const page=await open(320,{javaScriptEnabled:false});
  await page.goto(origin+'/');
  await check(page,'Build agents you can rewind.');
  assert.ok(await page.locator('img').evaluate(img=>img.naturalWidth>0));
  const replay=page.getByRole('link',{name:'Try a replay'});
  await replay.focus();
  await page.keyboard.press('Enter');
  await check(page,'Checkout timed out.');
  await page.getByRole('link',{name:'Retry payment'}).click();
  await check(page,'Charged twice.');
  assert.equal(await page.locator('main:visible .metric strong').last().textContent(),'1');
  await page.getByRole('link',{name:'Rewind one step'}).click();
  await check(page,'Checkout timed out.');
  await page.getByRole('link',{name:'Check receipt'}).click();
  await check(page,'One order. One charge.');
  assert.equal(await page.locator('main:visible .metric strong').last().textContent(),'0');
  const branch=page.url();
  await page.goBack();
  await check(page,'Checkout timed out.');
  const desktop=await open(1280);
  for(const [address,heading] of [
    [origin+'/','Build agents you can rewind.'],
    [origin+'/example/','Checkout timed out.'],
    [branch,'One order. One charge.']
  ]) {
    await desktop.goto(address);
    if(address===origin+'/')await ready(desktop);
    await check(desktop,heading);
    await accessibility(desktop);
  }
}


async function interactions({open,requests,tmp}) {
  const page=await open(1280);
  await page.goto(origin+'/');
  await ready(page);
  assert.equal(await text(page,'.stage-heading'),'Draft for #identity');
  assert.match(await text(page,'.proof'),/3 replies reused/);
  const afterLoad=requests.length;
  await page.locator('.ruler input').press('ArrowLeft');
  assert.equal(await text(page,'.position b'),'02');
  assert.match(await text(page,'.stage-heading'),/v91/);
  await page.locator('.sculpture').press('Home');
  assert.match(await text(page,'.stage-heading'),/timed out/);
  await page.locator('.checkpoint-button').first().press('ArrowRight');
  assert.match(await text(page,'.stage-heading'),/Token refresh took 4,810 ms/);
  await click(page,'Skip to draft');
  await click(page,'Approve preview');
  assert.match(await text(page,'.stage-note'),/No message was sent/);
  await click(page,'Fork to #checkout');
  assert.match(await text(page,'.stage-note'),/old approval was rejected/);
  assert.match(await text(page,'.stage-heading'),/#checkout/);
  assert.match(await text(page,'.audit'),/2 answers reused/);
  await click(page,'Approve preview');
  await page.keyboard.press('Backquote');
  const sharedURL=await page.getByLabel('checkpoint link',{exact:true}).inputValue();
  assert.equal(sharedURL,origin+'/#replay/checkout/3');
  assert.match(await page.getByLabel('command',{exact:true}).inputValue(),/--through 2 --answer '{"team":"Checkout"}'/);
  await page.locator('summary').click();
  const result=await page.locator('dialog code .line').allTextContents();
  assert.deepEqual(JSON.parse(result.join('\n')),cli('--through','2','--answer','{"team":"Checkout"}'));
  await accessibility(page);
  await dismiss(page);
  await click(page,'Show original');
  assert.equal(await text(page,'.stage-heading'),'Draft for #identity');
  assert.match(await text(page,'.audit'),/3 answers reused/);
  await page.getByRole('link',{name:'Read the recording'}).click();
  assert.equal(await page.locator('select').inputValue(),'incident.run.json');
  await click(page,'Change a timing by 1 ms');
  assert.match(await text(page,'.tamper-note'),/Divergent replay at step 1/);
  assert.match(await text(page,'.invalid'),/4811 ms/);
  await accessibility(page);
  await click(page,'Restore input');
  assert.equal(await page.locator('.tamper-note').isVisible(),false);
  await page.locator('select').selectOption('incident.shr');
  const copy=await save(page,page.getByRole('button',{name:'Save file'}),tmp);
  assert.equal(readFileSync(copy,'utf8'),read('/incident.shr.txt'));
  await dismiss(page);
  assert.match(await text(page,'.compiler-result'),/Compiled/);
  for(const [option,diagnostic] of [
    ['Remove permission',/Line 7 .* Must declare Chat\.post/],
    ['Change type',/Line 7 .* Expected Text, got Int/]
  ]) {
    await click(page,option);
    assert.match(await text(page,'.compiler-result'),diagnostic);
    assert.equal(await page.locator('.invalid').getAttribute('data-line'),'7');
    await click(page,'Fix code');
    assert.match(await text(page,'.compiler-result'),/Compiled/);
  }
  await click(page,'Edit the example');
  const editor=page.getByLabel('Shrapnel source',{exact:true});
  const notify=await editor.inputValue();
  assert.equal(notify,read('/notify.shr.txt'));
  await editor.fill(notify.replace(' needs Chat.post',''));
  await editor.press('Control+Enter');
  assert.match(await text(page,'.check-status'),/Line 7, column 19.*Must declare Chat.post/);
  await accessibility(page);
  const edited=notify.replace('workspace Notify','workspace NewExample');
  await editor.fill(edited);
  await click(page,'Check code');
  assert.match(await text(page,'.check-status'),/NewExample compiled.*Needs Chat.post/);
  await click(page,'View');
  assert.match(await text(page,'dialog code'),/workspace NewExample/);
  const saved=await save(page,page.getByRole('button',{name:'Save file'}),tmp);
  assert.equal(readFileSync(saved,'utf8'),edited);
  for(const program of ['home.shr','example.shr','incident.shr','notify.shr']){
    await page.locator('select').selectOption(program);
    await click(page,'Edit');
    assert.match(await text(page,'.check-status'),/compiled/);
  }
  assert.equal(await editor.inputValue(),edited);
  await click(page,'Reset');
  assert.equal(await editor.inputValue(),notify);
  await dismiss(page);
  assert.equal(await text(page,'.stage-heading'),'Draft for #identity');
  await click(page,'Run benchmark');
  await page.locator('.results strong').waitFor();
  assert.match(await text(page,'.results'),/100 verified · 300 replies reused · 0 new model calls/);
  assert.equal(await page.locator('.bars i').count(),10);
  await click(page,'1,000 runs');
  await click(page,'Run benchmark');
  await page.locator('.results strong').waitFor();
  assert.match(await text(page,'.results'),/1,000 verified · 3,000 replies reused · 0 new model calls/);
  assert.equal(await page.locator('.bars i').count(),100);
  const batch=page.getByRole('slider',{name:'Inspect benchmark batches'});
  if(await batch.isVisible()) {
    await batch.press('End');
    assert.match(await text(page,'.batch-caption'),/^1,000 replays .* total/);
    await batch.press('Home');
    assert.match(await text(page,'.batch-caption'),/^10 replays .* total/);
  } else {
    assert.match(await text(page,'.timing'),/below timer resolution/);
  }
  const timing=await save(page,page.getByRole('button',{name:'Save results'}),tmp);
  const {runs,reused,modelCalls,batches,mean,elapsed}=JSON.parse(readFileSync(timing,'utf8'));
  assert.deepEqual([runs,reused,modelCalls,batches.length],[1000,3000,0,100]);
  assert.ok(mean>=0 && mean===elapsed/runs);
  assert.deepEqual(requests.slice(afterLoad),[],'No networking during replay, compilation or timing');
  await page.locator('.history').click();
  await page.locator('.history-row').filter({hasText:'Forked to #checkout'}).click();
  assert.equal(await page.locator('.run-panel').getAttribute('data-approved'),'false');
  assert.match(await text(page,'.stage-heading'),/#checkout/);
  assert.equal(await page.locator('.plot').isVisible(),false);
  await click(page,'Remove permission');
  await page.locator('.history').click();
  assert.match(await text(page,'.history-log'),/From step 01/);
  await dismiss(page);
  await page.keyboard.press('?');
  await page.getByRole('heading',{name:'Things to try'}).waitFor();
  await dismiss(page);
  await click(page,'Enable sound effects');
  await click(page,'Mute sound effects');
  const other=await open(375,{reducedMotion:'reduce'});
  await other.goto(sharedURL);
  await ready(other);
  assert.match(await text(other,'.stage-heading'),/#checkout/);
  assert.equal(await other.locator('.run-panel').getAttribute('data-approved'),'false');
  assert.ok(await other.locator('#replay').evaluate(e=>e.getBoundingClientRect().top<80));
  await other.locator('.nav a').first().click();
  assert.equal(await other.locator('.fig-label').textContent(),'Reverse mode');
  await other.locator('.sculpture').click();
  assert.equal(await other.locator('.fig-label').textContent(),'Drag to rewind');
  await other.locator('.title button').click();
  assert.equal(await text(other,'.position b'),'00');
  await other.getByRole('link',{name:'Try the replay'}).click();
  assert.equal(await text(other,'.position b'),'03');
  await click(other,'Explore');
  await other.getByRole('dialog').getByRole('link',{name:'Benchmark'}).click();
  await other.waitForURL('**/#benchmark');
  for(const width of [320,360,375,390,430,600,768,820,900,1024,1440]) {
    await other.setViewportSize({width,height:850});
    await layout(other);
    const clipped=await other.evaluate(()=>Array.from(document.querySelectorAll(
      '.panel-bar,.run-shell,.stage-actions,.choices,.steps,.audit,.editor,.nav,.title,.transport'
    )).filter(n=>n.scrollWidth>n.clientWidth+1).map(n=>n.className));
    assert.deepEqual(clipped,[],'Clipped control at '+width+'px');
  }
}


async function portable({open,requests,tmp}) {
  const page=await open(1180);
  await page.goto(origin+'/');
  await ready(page);
  const original=await save(page,page.locator('#portable > a'),tmp);
  assert.ok(readFileSync(original).equals(readFileSync(files.get('/portable/'))));
  await click(page,'Fork to #checkout');
  await click(page,'Approve preview');
  await click(page,'Share or inspect this checkpoint');
  const fork=await save(page,page.getByRole('button',{name:'Download this checkpoint'}),tmp);
  assert.equal(readFileSync(fork,'utf8').replace(' data-checkpoint="checkout/3"','')===read('/portable/'),true);
  const loaded=requests.length;
  const offline=await open(390,{reducedMotion:'reduce'});
  await offline.context().setOffline(true);
  await offline.goto(pathToFileURL(fork).href);
  await ready(offline);
  await layout(offline);
  assert.match(await text(offline,'.stage-heading'),/#checkout/);
  assert.equal(await offline.locator('.run-panel').getAttribute('data-approved'),'false');
  await click(offline,'Show original');
  assert.equal(await text(offline,'.stage-heading'),'Draft for #identity');
  await click(offline,'Remove permission');
  assert.match(await text(offline,'.compiler-result'),/Must declare/);
  await click(offline,'Edit the example');
  assert.match(await text(offline,'.check-status'),/Must declare/);
  await click(offline,'Reset');
  assert.match(await text(offline,'.check-status'),/Notify compiled/);
  await dismiss(offline);
  await click(offline,'Run benchmark');
  await offline.locator('.results strong').waitFor();
  assert.match(await text(offline,'.results'),/300 replies reused/);
  await offline.getByRole('link',{name:'Read the code'}).click();
  assert.equal(await offline.locator('select').inputValue(),'incident.shr');
  await dismiss(offline);
  assert.deepEqual(requests.slice(loaded),[],'The single file works without any HTTP requests');
}

async function drag({open}) {
  const page=await open(1100);
  await page.goto(origin+'/');
  await ready(page);
  const {x,y,width,height}=await page.locator('.sculpture').boundingBox();
  const p=t=>[x+width*t,y+height*.6];
  await page.mouse.move(...p(.9));
  await page.mouse.down();
  await page.mouse.move(...p(.05),{steps:10});
  await page.mouse.up();
  await page.waitForFunction(()=>document.querySelector('.play').dataset.mode==='play');
  assert.equal(await text(page,'.position b'),'00');
  await click(page,'Play recording');
  await page.locator('.play[data-mode=pause]').waitFor();
  await click(page,'Pause recording');
  await page.locator('.play[data-mode=play]').waitFor();
  await click(page,'Play recording');
  await page.locator('.play[data-mode=back]').waitFor();
  assert.match(await text(page,'.proof'),/3 replies reused/);
  await page.locator('.title button').click();
  await page.locator('.play[data-mode=play]').waitFor();
  assert.equal(await text(page,'.position b'),'00');
}

async function unavailable({open}) {
  const page=await open(390);
  await page.addInitScript(()=>Object.defineProperty(globalThis,'WebAssembly',{value:undefined}));
  await page.goto(origin+'/');
  await page.locator('html[data-lab=unavailable]').waitFor();
  await layout(page);
  assert.equal(await page.locator('.enhanced').count(),0);
  assert.match(await text(page,'#replay .panel'),/4,810 ms/);
  await page.getByRole('link',{name:'Read the code'}).click();
  assert.equal(await page.locator('select').inputValue(),'incident.shr');
  assert.equal(await page.getByRole('button',{name:'Edit',exact:true}).count(),0);
  await dismiss(page);
  await page.getByRole('link',{name:'Try a replay'}).click();
  await check(page,'Checkout timed out.');
}

async function touch({open}) {
  const page=await open(390,{hasTouch:true,isMobile:true,deviceScaleFactor:2});
  await page.goto(origin+'/');
  await ready(page);
  await page.locator('.mobile-menu').tap();
  await page.getByRole('dialog').getByRole('link',{name:'Benchmark'}).tap();
  await page.getByRole('button',{name:'1,000 runs'}).tap();
  await page.getByRole('button',{name:'Run benchmark'}).tap();
  await page.locator('.results strong').waitFor();
  const batch=page.getByRole('slider',{name:'Inspect benchmark batches'});
  if(await batch.isVisible()) {
    await batch.tap();
    assert.match(await text(page,'.batch-caption'),/^\d+ replays .* total/);
  }
  // Some browsers expose coarse clocks. A measurement of zero must not
  // appear as an implausibly fast score or a made-up graph.
  await page.evaluate(()=>Object.defineProperty(performance,'now',{value:()=>0}));
  await page.getByRole('button',{name:'Run again'}).tap();
  await page.getByText('below timer resolution').waitFor();
  assert.equal(await page.locator('.bars').isVisible(),false);
}


// The public site is only one consumer. Build from unrelated .shr files in
// a separate directory with no Node, shell or package manager on the PATH.
function compileExample(dir, app, out) {
  const binary=resolve(root,process.env.SHR_BIN || 'target/debug/shrapnel');
  const result=JSON.parse(execFileSync(binary,['--app',join(dir,app+'.shr'),'site',
    '--out',out,'--wasm',files.get('/assets/playback.wasm')],{cwd:dir,env:{PATH:'',HOME:dir}}));
  const module=readFileSync(join(out,'assets/lab.js'),'utf8');
  const html=readFileSync(join(out,'index.html'),'utf8');
  assert.equal(result.bridge_bytes,Buffer.byteLength(module));
  assert.doesNotMatch(module,/incident\.shr|notify\.shr|#identity|#checkout|Chat\.post|Qwen3|4810 ms|4811 ms/);
  return {module,html,result};
}

test('changing Shrapnel inputs alters data, never browser code',t=>{
  const dir=mkdtempSync(join(tmpdir(),'shrapnel site '));
  t.after(()=>rmSync(dir,{recursive:true,force:true}));
  const app=join(dir,'editor.shr');
  const source=readFileSync(join(root,'examples/browser/editor.shr'),'utf8');
  const output=join(dir,'public');
  writeFileSync(app,source);
  const first=compileExample(dir,'editor',output);
  const sample='</template><script>throw 42</script>&';
  writeFileSync(app,source.replace('Try Shrapnel','Other demo')+'\n// '+sample+'\n');
  const next=compileExample(dir,'editor',output);
  assert.equal(next.module,first.module);
  assert.notEqual(next.html,first.html);
  assert.doesNotMatch(next.html,/<script>throw 42/);
  assert.equal((next.html.match(/<script\b/g)||[]).length,1);
  assert.match(next.html,/Other demo/);
  assert.doesNotMatch(next.module,/mountReplay|mountBenchmark|makeVoxels|createAudio|createVisit|mountTimeline|saveCheckpoint|openCheckpoint/);
  assert.deepEqual(readdirSync(join(output,'assets')).sort(),['lab.js','playback.wasm','site.css']);
  assert.ok(next.module.length<read('/assets/lab.js').length/2);
  const lab=read('/assets/lab.js');
  assert.doesNotMatch(lab,/incident\.shr|notify\.shr|#identity|#checkout|Chat\.post|Qwen3|4810 ms|4811 ms/);
  assert.ok(read('/portable/').includes('<script type="module">'+lab+'</script>'));
  assert.ok(!readdirSync(join(root,'website'),{recursive:true}).some(path=>/\.[cm]?js$/.test(path)));
});

async function otherSites({open,tmp,requests}) {
  const dir=join(root,'examples','browser');
  async function build(app) {
    const out=join(tmp,app);
    const {module}=compileExample(dir,app,out);
    assert.doesNotMatch(module,/Mint|Cobalt|swatch|makeVoxels|createAudio/);
    const page=await open(390,{reducedMotion:'reduce'});
    await page.context().setOffline(true);
    const url=pathToFileURL(join(out,'portable','index.html')).href;
    await page.goto(url);
    await ready(page);
    for(const width of [320,390]) {
      await page.setViewportSize({width,height:850});
      await layout(page);
      const small=await page.locator('button:visible, .nav a:visible').evaluateAll(nodes=>nodes.filter(node=>{
        const rect=node.getBoundingClientRect();
        return rect.width<44 || rect.height<44;
      }).map(node=>node.outerHTML.slice(0,140)));
      assert.deepEqual(small,[],app+' has small touch targets at '+width+'px');
    }
    await accessibility(page);
    return {page,module,url};
  }
  const {page:edit}=await build('editor');
  const editButton=edit.getByRole('button',{name:'Edit the example'});
  await editButton.focus();
  await editButton.press('Enter');
  const input=edit.getByLabel('Shrapnel source',{exact:true});
  assert.match(await input.inputValue(),/workspace Playground/);
  await input.fill('workspace Local { screen "Hello" { title "One" } }');
  await click(edit,'Check code');
  assert.match(await text(edit,'.check-status'),/Local compiled/);
  await input.fill('workspace Missing { screen "Oops" { title missing } }');
  await input.press('Control+Enter');
  assert.match(await text(edit,'.check-status'),/Unknown value missing/);
  await dismiss(edit);
  assert.equal(await edit.locator('.edit-example').evaluate(node=>node===document.activeElement),true);

  const {page,module,url}=await build('palette');
  assert.doesNotMatch(module,/mountCompiler/);
  assert.equal(await page.locator('.checkpoint-button').count(),2);
  assert.equal(await text(page,'.stage-heading'),'Mint palette');
  await click(page,'Approve preview');
  assert.equal(await text(page,'.stage-note'),'Preview saved.');
  await click(page,'Try Cobalt');
  assert.match(await text(page,'.stage-note'),/color changed/);
  assert.equal(await text(page,'.stage-heading'),'Cobalt palette');
  assert.match(await text(page,'.audit'),/^0 answers reused/);
  await click(page,'50 runs');
  await click(page,'Run benchmark');
  await page.locator('.results strong').waitFor();
  assert.match(await text(page,'.results'),/50 verified · 50 replies reused/);
  await page.goto(url+'#palette/cobalt/1');
  await page.locator('.run-panel[data-approved=false]').waitFor();
  await click(page,'Inspect this checkpoint');
  assert.match(await page.getByLabel('command',{exact:true}).inputValue(),/picker\.shr playback picker\.run\.json --through 0 --answer '\{"color":"Cobalt"\}'/);
  await dismiss(page);
  await page.goto(url+'#palette/mint/0');
  await page.getByRole('heading',{name:'Choose a color'}).waitFor();
  assert.deepEqual(requests,[]);
}


for(const engine of (process.env.BROWSERS||'chromium,firefox,webkit').split(',')) {
  launch(engine,'independent editor and palette sites work without a network',otherSites);
  launch(engine,'static example, disabled scripts, native history and accessibility',staticScreen);
  launch(engine,'keyboard, Wasm replay, fork, compiler, measurements, history and small screens',interactions);
  launch(engine,'the downloaded file preserves the branch, resets approval and works offline',portable);
  if(engine==='chromium') {
    launch(engine,'drag, pause and rewind the illustrated timeline',drag);
    launch(engine,'static answers and source stay available if the interpreter fails to load',unavailable);
  }
  if(engine!=='firefox')launch(engine,'touch timing inspection and a rounded browser clock',touch);
}
