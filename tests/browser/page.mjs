// Run against the allowlisted Pages output or compare a live deployment
// byte for byte with the local build. No model, API key or server required.
import {before, test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdirSync, readFileSync, readdirSync, mkdtempSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';
import {chromium, firefox, webkit} from 'playwright-core';
import axe from 'axe-core';
import {makeVoxels,scene,pickVoxel} from '../../src/browser/geometry.js';

const root = fileURLToPath(new URL('../../',import.meta.url));
const site = join(root,'target','landing');
const remote = process.env.LANDING_URL;
const origin = remote ? new URL(remote).origin : 'https://landing.test';
const engines = {chromium,firefox,webkit};
const files = new Map();
let headers, downloadHeaders;
const read = name => readFileSync(files.get(name),'utf8');
const cli = (...args) => JSON.parse(execFileSync(process.env.SHR_BIN || join(root,'target/debug/frag'),[
  '--app','website/incident.shr','playback','website/incident.run.json',...args
],{cwd:root}));
const agent = (app,...args) => JSON.parse(execFileSync(process.env.SHR_BIN || join(root,'target/debug/frag'),[
  '--app','website/'+app+'.shr','play','--agent','--brief',...args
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
    '/', '/404.html', '/agent.shr.txt', '/agent.txt', '/assets/arrow.svg', '/assets/code.svg', '/assets/drill.svg', '/assets/geist-license.txt',
    '/assets/geist.woff2', '/assets/lab.js', '/assets/mark.svg', '/assets/playback.wasm',
    '/assets/preview.png', '/assets/recovery.css','/assets/recovery.js', '/assets/rollout.svg', '/assets/seats.svg', '/assets/shrapnel.svg', '/assets/site.css', '/assets/triage.svg', '/assets/wordmark.svg',
    '/checks/after/alerts.mjs','/checks/after/check.mjs','/checks/before/alerts.mjs','/checks/before/check.mjs',
    '/compare.seed.json', '/compare.shr.txt', '/compare/', '/compare/try/',
    '/demos.shr.txt', '/demos/', '/demos/box-office/', '/demos/fire-drill/', '/demos/rollout/', '/demos/triage/',
    '/example.seed.json', '/example.shr.txt', '/example.shrun',
    '/example/', '/fixed.seed.json', '/fixed.shr.txt', '/home.shr.txt','/incident.run.json','/incident.seed.json','/incident.shr.txt',
    '/lab.shr.txt','/lab/', '/melody.shr.txt','/method.txt','/notify.shr.txt','/portable/',
    '/shipping.run.json','/shipping.seed.json','/shipping.shr.txt','/shipping.ts.txt'
  ]);
  for (const name of ['home','lab','compare','demos','example','fixed','incident','melody','notify','shipping']) {
    assert.equal(read('/'+name+'.shr.txt'),readFileSync(join(root,'website',name+'.shr'),'utf8'));
  }
  assert.equal(read('/shipping.ts.txt'),readFileSync(join(root,'website/shipping.ts'),'utf8'));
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
    if (url==='/shipping.ts.txt') assert.match(result.headers.get('content-type'),/^text\/plain/);
    assert.ok(Buffer.from(await result.arrayBuffer()).equals(readFileSync(file)),'Content differs at '+url);
  }
  const missing = await fetch(origin+'/missing-page',{signal:AbortSignal.timeout(10000)});
  assert.equal(missing.status,404);
});

test('the shipping comparison matches both SQLite implementations after reopening',()=>{
  // Run the fixtures read-only. An intentional change requires recording again.
  execFileSync(process.execPath,['examples/shipping.mjs'],{cwd:root,
    env:{...process.env,SHRAPNEL_BIN:process.env.SHR_BIN||join(root,'target/debug/frag')}});
  for (const file of ['compare.seed.json','shipping.run.json','shipping.seed.json']) {
    assert.equal(read('/'+file),readFileSync(join(root,'website',file),'utf8'));
  }
});

test('the public run is missing a real block and recovers the same workflow in Wasm and SQLite',t=>{
  const raw=read('/example.shrun');
  const checkpoint=JSON.parse(raw);
  const digest=JSON.parse(readFileSync(join(root,'examples/on-call/review.shrun'),'utf8')).digest;
  assert.equal(checkpoint.blocks.length,10);
  assert.equal(checkpoint.hashes.length,11);
  assert.deepEqual(checkpoint.blocks.map(b=>b.index),[10,9,8,7,6,5,4,2,1,0]);
  assert.equal(read('/agent.shr.txt'),readFileSync(join(root,'apps/repair.shr'),'utf8'));
  const manifest=JSON.parse(read('/').match(/<template data-shrapnel>(.*?)<\/template>/s)[1]);
  assert.deepEqual(manifest.checkpoint,checkpoint);
  assert.equal(manifest.recovery.digest,digest);
  const invoke=interpreter();
  const tmp=mkdtempSync(join(tmpdir(),'shrapnel-checkpoint-'));
  t.after(()=>rmSync(tmp,{force:true,recursive:true}));
  const recover=(...args)=>JSON.parse(execFileSync(process.env.SHR_BIN||join(root,'target/debug/frag'),
    ['recover',files.get('/example.shrun'),'--expect-digest',digest,...args],{cwd:tmp}));
  for(let through=0;through<=2;through++) {
    const web=invoke(7,{checkpoint,digest,through});
    const native=recover('--preview','--through',String(through));
    assert.deepEqual(web,native);
    assert.equal(web.reused,through);
    assert.equal(web.repaired_block,3);
    assert.equal(web.committed,false);
    assert.equal(web.wait.effect,['Model.diagnose','Model.fix','Review.approve'][through]);
    if(through===2) {
      assert.equal(web.state.files[1].fields.content,read('/checks/before/alerts.mjs'));
      assert.equal(web.preview.state.files[1].fields.content,read('/checks/after/alerts.mjs'));
      assert.equal(web.state.files[2].fields.content,read('/checks/after/check.mjs'));
      assert.equal(read('/checks/before/check.mjs'),read('/checks/after/check.mjs'));
      assert.deepEqual(recover('--out','copy.sqlite').wait,web.wait);
    }
  }
  assert.match(invoke(7,{checkpoint,digest:'wrong'}).error,/digest/);
  checkpoint.blocks.pop();
  assert.match(invoke(7,{checkpoint,digest}).error,/More than one/);
});

function interpreter() {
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
  return invoke;
}

test('native and zero-import Wasm agree at each checkpoint including an overridden reply',()=>{
  const invoke=interpreter();
  const data={source:read('/incident.shr.txt'),seed:read('/incident.seed.json'),recording:JSON.parse(read('/incident.run.json'))};
  const original=cli();
  assert.deepEqual(invoke(0,data),original);
  assert.equal(original.reused,3);
  assert.equal(original.wait.args.channel,'#identity');
  const compared=invoke(6,data.source.replace('return "#identity"','return "#checkout"'));
  assert.equal(compared.reused,3);
  assert.equal(compared.matches,false);
  assert.deepEqual(compared.original,original.wait);
  assert.deepEqual(compared.wait.args,{...original.wait.args,channel:'#checkout'});
  assert.match(invoke(6,data.source.replace('Choose the team','Select the team')).error,/Divergent replay at step 3/);
  assert.deepEqual(invoke(6,data.source),cli('--compare','website/incident.shr'));
  assert.equal(invoke(6,data.source).matches,true);
  assert.deepEqual(invoke(1,{}),original);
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
  assert.match(invoke(6,data.source).error,/Load a recording first/);
});

test('the web, Wasm agent and native CLI agree before and after a retry fix',()=>{
  const invoke=interpreter();
  assert.match(invoke(4,{}).error,/Load an example/);
  const load=app=>invoke(3,{source:read('/'+app+'.shr.txt'),seed:read('/'+app+'.seed.json')});
  assert.equal(load('example'),null);
  const first=invoke(4,{picks:[1]});
  const second=invoke(4,{run:first.run,at:0,picks:[2]});
  assert.deepEqual(first.metrics,agent('example','1').metrics);
  assert.deepEqual(second.metrics,agent('example','2').metrics);
  assert.deepEqual([first.metrics['Total charged'],second.metrics['Total charged']],[96,48]);
  assert.deepEqual(invoke(5,{run:first.run}),agent('example','1'));
  assert.deepEqual(invoke(5,{run:second.run}),agent('example','2'));
  assert.equal(load('fixed'),null);
  assert.ok(invoke(4,{run:first.run}).error,'A foreign fingerprint is rejected');
  for(const [index,choice] of [first,second].entries()) {
    const actual=invoke(5,{choose:choice.run.steps});
    assert.deepEqual(actual,agent('fixed',String(index+1)));
    assert.deepEqual(invoke(4,{run:actual.run}).metrics,actual.metrics);
    assert.equal(actual.metrics['Total charged'],48);
    assert.equal(actual.metrics['Duplicate charges'],0);
  }
  assert.ok(invoke(3,{source:'broken',seed:'{}'}).error);
  assert.match(invoke(5,{}).error,/Load an example/);
});

test('musical block IDs have stable positions, hit targets and pitch evidence',()=>{
  const cells=makeVoxels();
  assert.deepEqual(cells.map(c=>c.id).sort((a,b)=>a-b),Array.from({length:729},(_,i)=>i+1));
  const full=scene(cells,1),hidden=new Set();
  const at={x:252,y:244};
  const front=pickVoxel(full,at,hidden);
  assert.equal(front.id,369);
  hidden.add(front.id);
  const behind=scene(cells,1,0,null,hidden);
  assert.notEqual(pickVoxel(behind,at,hidden).id,front.id);
  assert.equal(pickVoxel(full,{x:50,y:10},hidden,8),null);
  const invoke=interpreter();
  invoke(3,{source:read('/melody.shr.txt'),seed:'{}'});
  const block=id=>({picks:[1],fields:{block:id}});
  const frame=invoke(5,block(front.id));
  assert.deepEqual(frame,agent('melody','1={"block":369}'));
  assert.deepEqual(frame.facts.Note,[{block:369,pitch:67}]);
  for(const id of [0,730,369])assert.ok(invoke(5,{run:frame.run,...block(id)}).error);
  const changed=invoke(5,{run:frame.run,at:0,...block(729)});
  assert.deepEqual(changed.facts.Note,[{block:729,pitch:84}]);
  assert.deepEqual(invoke(5,{run:frame.run}),frame);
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

const demos = [
  ['fire-drill','Play Fire Drill','Checkout is timing out',['Checkout','Handoff','Impact']],
  ['box-office','Pick seats','A night at the Glasshouse',['BoxOffice']],
  ['triage','Open the inbox','Route incoming tickets',['Triage']],
  ['rollout','Plan a rollout','Plan a gradual rollout',['Rollout']]
];

async function recoverJunior({open,requests,engine}) {
  const page=await open(1280,{reducedMotion:'reduce'});
  await page.goto(origin+'/');
  await ready(page);
  assert.equal(await page.locator('main>.section:visible').count(),1);
  assert.equal(await page.locator('.document .piece').count(),11);
  assert.equal(await page.locator('.document .missing').count(),1);
  assert.equal(await page.locator('.document .missing').getAttribute('data-block'),'3');
  assert.equal(await page.locator('canvas,#benchmark,#checkout').count(),0);
  assert.equal(await page.getByRole('link',{name:'Demos',exact:true}).getAttribute('href'),'/demos/');
  assert.equal(await page.locator('a[href^="https://github.com/joshcirre/shrapnel"]').count(),0);
  for(const width of [320,360,390,480,640,750,751,900,1024,1280]) {
    await page.setViewportSize({width,height:850});
    await layout(page);
    const cta=await page.locator('.primary').boundingBox();
    assert.ok(cta.width>132&&cta.height>=44);
  }
  await accessibility(page);
  await page.getByRole('link',{name:'How it works'}).click();
  await page.locator('dialog[open]').waitFor();
  assert.match(await text(page,'dialog[open]'),/Rust, Go or Blood/);
  assert.match(await text(page,'dialog[open]'),/issue <- Model.diagnose/);
  assert.equal(await page.locator('dialog[open] a[href="/home.shr.txt"]').count(),1);
  assert.equal(await page.locator('dialog[open] a[href="/lab/#replay"]').count(),1);
  await accessibility(page);
  await page.keyboard.press('Escape');
  await page.getByRole('link',{name:'Run locally'}).click();
  assert.match(await text(page,'dialog[open]'),/frag boom/);
  assert.match(await text(page,'dialog[open]'),/frag test --flak/);
  assert.equal(await page.locator('dialog[open] a[href="/portable/"]').count(),1);
  assert.equal(await page.locator('dialog[open] a[href="/example.shrun"]').count(),1);
  await click(page,'Close');
  await page.waitForLoadState('networkidle');
  const afterLoad=requests.length;
  await page.getByRole('button',{name:'Recover Junior'}).press('Enter');
  await page.locator('#incident[data-step="review"]').waitFor();
  assert.match(await text(page,'#incident .caption'),/2 saved answers reused/);
  await click(page,'Failure');
  assert.match(await text(page,'#incident .caption'),/Before the first model call/);
  await click(page,'Replay diagnosis');
  assert.match(await text(page,'#incident .stack .text'),/false for 5 errors/);
  await click(page,'Replay the fix');
  assert.match(await page.locator('#incident .outcome').textContent(),/errors >= 5/);
  await accessibility(page);
  await click(page,'Test the fix');
  await page.getByRole('heading',{name:'The fix works.'}).waitFor();
  assert.deepEqual(await page.locator('.cases tbody tr').allTextContents(),['4QuietPassPass','5PageFailPass','6PagePassPass']);
  await accessibility(page);
  assert.equal(requests.length,afterLoad,'recovery and tests must work after disconnect');
  await click(page,'Replay');
  await page.locator('label.paper').click();
  await page.locator('#incident[data-step="review"]').waitFor();
  assert.match(await page.locator('#receipt').textContent(),/fifth error and every error after that/);
  await click(page,'Start over');
  await page.setViewportSize({width:320,height:680});
  for(const action of ['Recover Junior','Diagnosis','Fix','Test the fix','Replay']) {
    await click(page,action);
    await layout(page);
  }
  await page.getByRole('link',{name:'Lab',exact:true}).click();
  await page.waitForURL(origin+'/lab/');
  await ready(page);
  if(engine==='chromium') {
    const old=await open(900);
    await old.goto(origin+'/#replay/checkout/3');
    await old.waitForURL(origin+'/lab/#replay/checkout/3');
    await ready(old);
    assert.match(await text(old,'.stage-heading'),/#checkout/);
    const staticPage=await open(340,{javaScriptEnabled:false});
    await staticPage.goto(origin+'/');
    await layout(staticPage);
    assert.match(await text(staticPage,'#incident .panel'),/return errors > 5/);
    assert.ok(await staticPage.locator('#language').isVisible());
    const failure=await open(940);
    await failure.route(origin+'/',route=>route.fulfill({contentType:'text/html',headers,body:read('/').replace(
      /<template data-shrapnel>(.*?)<\/template>/s,(_,data)=>{
        const lab=JSON.parse(data);lab.checkpoint.blocks.pop();
        return '<template data-shrapnel>'+JSON.stringify(lab).replaceAll('<','\\u003c')+'</template>';
      })}));
    await failure.goto(origin+'/');
    await ready(failure);
    await click(failure,'Recover Junior');
    await failure.locator('#incident[data-step="broken"]').waitFor();
    assert.equal(await failure.locator('.cases').count(),0);
    assert.equal(await failure.getByRole('button',{name:'Test the fix'}).count(),0);
  }
}

test('each published Shrapnel program and seed runs independently of the repository',t=>{
  const tmp=mkdtempSync(join(tmpdir(),'shrapnel-programs-'));
  t.after(()=>rmSync(tmp,{recursive:true,force:true}));
  for (const [slug,,,workspaces] of demos) {
    const html=read('/demos/'+slug+'/');
    assert.doesNotMatch(html,/unsafe-inline|\/Users\/|\/home\/|<script[^>]* src=/);
    const pack=JSON.parse(html.match(/id="manifest">([^<]+)<\/script>/)[1]);
    assert.equal(pack.gallery,'/demos/');
    assert.deepEqual(pack.apps.map(app=>app.workspace),workspaces);
    for(const app of pack.apps) {
      writeFileSync(join(tmp,app.workspace+'.shr'),app.source);
      writeFileSync(join(tmp,app.workspace+'.seed.json'),app.seed);
      assert.ok(Object.keys(app.runs).length);
    }
  }
  const out=execFileSync(process.env.SHR_BIN||join(root,'target/debug/frag'),['test',tmp,'--json'],{cwd:tmp});
  assert.equal(JSON.parse(out).failed,0);
});

async function shipping({open,engine}) {
  const seed=JSON.parse(read('/compare.seed.json'));
  const page=await open(1280,{reducedMotion:'reduce'});
  const main=page.getByRole('main');
  const link=(name)=>main.getByRole('link',{name,exact:true});
  const label=()=>main.locator('.panel .heading').allTextContents();
  const values=()=>main.locator('.split > .stack:first-child .fact strong').allTextContents();
  const cases=origin+'/compare/#cases';
  await page.goto(origin+'/lab/');
  await ready(page);
  await page.getByRole('link',{name:'Try the shipping label'}).click();
  await check(page,'Would you ship this?');
  assert.deepEqual(await label(),['Ada Lee','14 Maple St']);
  await accessibility(page);
  for(const width of [320,360,390,425,511,642,670,671,780,781,854,995,1024,1280]) {
    await page.setViewportSize({width,height:850});
    await layout(page);
    const clipped=await main.locator('.grid, .row, .code, .fact, .button').evaluateAll(items=>
      items.filter(n=>n.scrollWidth>n.clientWidth+1).map(n=>n.textContent.slice(0,35)));
    assert.deepEqual(clipped,[],'Clipped comparison at '+width+'px');
  }
  await link('Approve the old label').press('Enter');
  await check(page,'The old label is on hold.');
  assert.deepEqual(await values(),['Wrong label','Held','Held','Held','Held']);
  await accessibility(page);
  const first=page.url();
  await link('See the fresh draft').click();
  await check(page,'Check the new label.');
  assert.deepEqual(await label(),['Ada Lee','41 Maple St']);
  await page.goBack();
  assert.equal(page.url(),first);
  assert.deepEqual(await label(),['Ada Lee','14 Maple St']);
  await page.goForward();
  await link('Approve this draft').click();
  await check(page,'One label approved.');
  assert.deepEqual(await label(),['Ada Lee','41 Maple St']);
  await link('Add delivery').click();
  await page.waitForURL('**/compare/#delivery');
  await main.getByRole('link',{name:/Approve just the label/}).click();
  await check(page,'The price can change.');
  assert.deepEqual(await values(),Array(5).fill('Approved'));
  await link('Include delivery').click();
  await check(page,'The $9 quote is out of date.');
  assert.deepEqual(await values(),['Old price','Old price','Held','Held','Held']);
  assert.deepEqual(await main.locator('.notice .fact strong').allTextContents(),['$9','$29']);
  await page.reload();
  await check(page,'The $9 quote is out of date.');
  await accessibility(page);
  await link('See the code').click();
  await page.waitForURL('**/compare/#code');
  await check(page,'Would you ship this?');
  assert.equal(await link('Read shipping.ts').getAttribute('href'),'/shipping.ts.txt');
  assert.equal(await link('Read shipping.shr').getAttribute('href'),'/shipping.shr.txt');
  if(engine==='chromium') {
    const normalized=s=>s.replace(/\s+/g,'');
    const excerpts=await main.locator('#code .code').allTextContents();
    for(const [i,file] of ['/shipping.ts.txt','/shipping.shr.txt','/shipping.ts.txt'].entries()) {
      assert.ok(normalized(read(file)).includes(normalized(excerpts[i])),file+' excerpt drifted');
    }
  }
  await page.setViewportSize({width:390,height:850});
  await link('See all eight tests').click();
  for(const row of seed.cases) {
    await page.waitForURL(cases);
    const expected=[row.order,row.text,row.request,row.versions,row.shrapnel];
    const option=link(row.title);
    assert.deepEqual(await option.locator('..').locator('.fact strong').allTextContents(),expected);
    await option.click();
    assert.deepEqual(await values(),expected);
    await layout(page);
    if(row.repriced) {
      await link('All eight tests').click();
    } else if(row.shrapnel==='Approved') {
      assert.equal(await link('See the fresh draft').count(),0);
      await link('Try another edit').click();
    } else {
      await link('See the fresh draft').click();
      assert.deepEqual(await label(),[row.name,row.street]);
      await link('Approve this draft').click();
      await check(page,'One label approved.');
      assert.ok((await main.innerText()).includes(row.events+' saved steps'));
      await link('All eight tests').click();
    }
  }
  const small=await open(320,{javaScriptEnabled:false});
  await small.goto(origin+'/compare/#delivery');
  await small.getByRole('link',{name:/Approve label and delivery/}).click();
  await check(small,'The $9 quote is out of date.');
  await small.getByRole('link',{name:'Try just the label'}).click();
  await check(small,'The price can change.');
  await small.getByRole('link',{name:'Rewind one step'}).click();
  await check(small,'The $9 quote is out of date.');
  await small.getByRole('link',{name:'All eight tests'}).click();
  await small.waitForURL(cases);
  await check(small,'Would you ship this?');
  // Follow the separate, held-out order even when scripts are disabled.
  await small.goto(origin+'/compare/#replay');
  await small.getByRole('link',{name:'Replay the saved order'}).click();
  await check(small,'The screen says $31. The booking says $29.');
  const current=small.getByRole('main');
  assert.deepEqual(await current.locator('.notice .fact strong').allTextContents(),['$31','$29']);
  assert.ok((await current.innerText()).includes('Step 5 · Courier.book'));
  const {release}=JSON.parse(read('/shipping.run.json'));
  assert.deepEqual(await current.locator('.code').allTextContents(),[release.capped,release.call]);
  await small.getByRole('link',{name:'Remove the cap and replay'}).click();
  await check(small,'All six steps match again.');
  assert.deepEqual(await current.locator('.notice .fact strong').allTextContents(),['$31','$31']);
  await small.getByRole('link',{name:'Rewind one step'}).click();
  await check(small,'The screen says $31. The booking says $29.');
  await page.setViewportSize({width:1120,height:850});
  await page.getByRole('link',{name:'Replay an order',exact:true}).click();
  await page.waitForURL('**/compare/#replay');
  await link('Replay the saved order').click();
  await check(page,'The screen says $31. The booking says $29.');
  await accessibility(page);
  await link('Remove the cap and replay').click();
  await link('Open the original order').click();
  await page.getByRole('heading',{name:'Label approved',exact:true}).waitFor();
  assert.equal(await page.locator('#rail .step').innerText(),'Step 06');
  assert.equal(await page.locator('#screen .metric').filter({hasText:'Delivery approved ($)'}).locator('.value').textContent(),'31');
  await layout(page);
}

async function resume({open,tmp,engine}) {
  const seed=JSON.parse(read('/compare.seed.json'));
  const recordings=JSON.parse(readFileSync(join(root,'website','shipping.recordings.json'),'utf8'));
  const page=await open(engine==='firefox'?1280:390);
  const seen=new Set();
  for(const row of seed.cases) {
    await page.goto(origin+'/compare/#cases');
    await page.getByRole('link',{name:row.title,exact:true}).click();
    const resume=page.getByRole('link',{name:'Open this draft',exact:true});
    const path=await resume.getAttribute('href');
    assert.ok(path.startsWith('/compare/try/#run-'));
    assert.equal(await page.getByRole('link',{name:'Edit a copy',exact:true}).getAttribute('href'),path);
    const name=path.split('#run-')[1];
    seen.add(name);
    const pending=recordings[name];
    assert.ok(pending,row.title);
    await resume.click();
    await page.waitForURL(origin+path);
    const review=page.locator('.review');
    const approve=review.getByRole('button',{name:'Approve',exact:true});
    await review.waitFor();
    assert.equal(await approve.isEnabled(),row.shrapnel==='Approved');
    assert.ok((await text(page,'#practice-note')).startsWith('Replayed '+pending.events+' step'));
    assert.equal(await page.locator('#open-run').isVisible(),false);
    if(row.reason) {
      assert.ok(await review.locator('.draft-data dd').isVisible());
      assert.match(await text(page,'.review .draft-data dd'),/Ada Lee · 14 Maple St/);
      if(row.shrapnel==='Extra review') {
        assert.equal(await review.locator('.current-data').count(),0);
        assert.match(await text(page,'.review'),/details still match/);
      } else {
        assert.ok(await review.locator('.current-data dd').isVisible());
        const current=await text(page,'.review .current-data dd');
        assert.ok(current.includes(row.street)&&current.includes(row.name));
        if(row.delivery)assert.ok(current.includes('$29 delivery'));
      }
      await review.getByText('Why was it blocked?').click();
      assert.ok((await text(page,'.review')).includes(row.reason));
    }
    await layout(page);
    if(row.id===1)await accessibility(page);
    // The exact native SQLite prefix, including every event digest, should
    // round-trip from the browser before this visitor takes a different path.
    await click(page,'Verify replay');
    await page.getByRole('heading',{name:'Replay verified'}).waitFor();
    const file=await save(page,page.getByRole('button',{name:'Download recording'}),tmp);
    assert.deepEqual(JSON.parse(readFileSync(file,'utf8')),pending);
    await page.keyboard.press('Escape');
    if(row.shrapnel!=='Approved') await click(page,'Request fresh draft');
    await review.getByText('Ready for review').waitFor();
    await approve.click();
    await page.getByRole('heading',{name:'Label approved',exact:true}).waitFor();
    const result=await text(page,'#screen');
    assert.ok(result.includes(row.street)&&result.includes(row.name),row.title);
    if(row.delivery) {
      const price=page.locator('#screen .metric').filter({hasText:'Delivery approved ($)'});
      assert.equal(await price.locator('.value').textContent(),String(row.cost));
    }
  }
  assert.deepEqual([...seen,'receipt'].sort(),Object.keys(recordings).sort());
  assert.deepEqual(recordings.receipt,JSON.parse(readFileSync(join(root,'examples','shipping-order.json'),'utf8')));
  // A new fragment must not replace an active room or load arbitrary input.
  await page.evaluate(()=>{location.hash='run-nickname'});
  await page.getByText(/Your work is still here/).waitFor();
  await page.getByRole('heading',{name:'Label approved',exact:true}).waitFor();
  await page.goto(origin+'/compare/');
  await page.goto(origin+'/compare/try/#run-constructor');
  await page.getByText(/Recording unavailable/).waitFor();
  assert.equal(await page.locator('#rail .step').innerText(),'Step 00');
}

async function practice({open,tmp,engine,requests}) {
  const site=origin+'/compare/try/';
  const page=await open(1280);
  await page.goto(origin+'/compare/');
  await page.getByRole('link',{name:'Run the app',exact:true}).click();
  await page.waitForURL(site);
  const started=async view=>{
    await view.getByText('8 tests passed',{exact:true}).waitFor();
    await view.getByRole('heading',{name:'Shipping label',exact:true}).waitFor();
    await layout(view);
  };
  await started(page);
  await accessibility(page);
  assert.equal(await page.locator('#back').getAttribute('href'),'/compare/');
  const ship=async(view,street)=>{
    await view.getByRole('button',{name:'Run demo agent',exact:true}).first().click();
    const review=view.locator('.review');
    const approve=review.getByRole('button',{name:'Approve',exact:true});
    await review.getByText('Ready for review').waitFor();
    assert.match(await text(view,'.review'),/Ada Lee · 14 Maple St/);
    await view.getByLabel('New street',{exact:true}).fill(street);
    await click(view,'Correct delivery address');
    await review.getByText('Approval blocked').waitFor();
    assert.equal(await approve.isDisabled(),true);
    assert.ok((await text(view,'#screen')).includes(street));
    assert.equal(await text(view,'.review .draft-data dd'),'Ada Lee · 14 Maple St');
    assert.equal(await text(view,'.review .current-data dd'),'Ada Lee · '+street);
    if(view===page)await accessibility(view);
    await click(view,'Request fresh draft');
    await review.getByText('Ready for review').waitFor();
    assert.ok((await text(view,'.review')).includes(street));
    await approve.click();
    await view.getByRole('heading',{name:'Label approved',exact:true}).waitFor();
    assert.ok((await text(view,'#screen')).includes(street));
    await layout(view);
  };
  const before=requests.length;
  await page.context().setOffline(true);
  await ship(page,'25 Birch Rd');
  await page.locator('.log').filter({hasText:'Draft submitted'}).click();
  await click(page,'Fork here');
  await click(page,'Create room');
  await page.getByText('Review an agent draft').waitFor();
  assert.equal(await page.getByLabel('Room',{exact:true}).inputValue(),'take-1');
  assert.ok((await text(page,'#screen')).includes('14 Maple St'));
  await page.locator('.choice').filter({hasText:'Include delivery'}).click();
  await page.getByText('Delivery included',{exact:true}).waitFor();
  await click(page,'Run demo agent');
  await page.locator('.review').getByText('Ready for review').waitFor();
  assert.ok((await text(page,'.review')).includes('$9 delivery'));
  await page.getByLabel('New quote',{exact:true}).fill('33');
  await click(page,'Change delivery quote');
  await page.getByText('Approval blocked').waitFor();
  assert.match(await text(page,'.review .draft-data dd'),/\$9 delivery/);
  assert.match(await text(page,'.review .current-data dd'),/\$33 delivery/);
  await click(page,'Request fresh draft');
  await page.getByText('Ready for review').waitFor();
  assert.ok((await text(page,'.review')).includes('$33 delivery'));
  await click(page,'Approve');
  await page.getByRole('heading',{name:'Label approved'}).waitFor();
  await page.getByLabel('Room',{exact:true}).selectOption('main');
  await page.locator('#screen').getByText('25 Birch Rd').first().waitFor();
  await click(page,'Verify replay');
  await page.getByRole('heading',{name:'Replay verified'}).waitFor();
  assert.match(await text(page,'dialog'),/10 events replayed across 2 rooms/);
  const recording=await save(page,page.getByRole('button',{name:'Download recording'}),tmp);
  const file=JSON.parse(readFileSync(recording,'utf8'));
  const app=await save(page,page.getByRole('button',{name:'Save app.shr'}),tmp);
  const data=await save(page,page.getByRole('button',{name:'Save app.seed.json'}),tmp);
  assert.equal(readFileSync(app,'utf8'),read('/shipping.shr.txt'));
  assert.deepEqual(JSON.parse(readFileSync(data,'utf8')),JSON.parse(read('/shipping.seed.json')));
  const bin=process.env.SHR_BIN||join(root,'target/debug/frag');
  const restored=JSON.parse(execFileSync(bin,['--app',app,'restore','--from',recording,
    '--out',join(tmp,'shipping.sqlite')],{cwd:tmp}));
  assert.equal(restored.journal.digest,file.digest);
  assert.equal(restored.journal.events,10);
  assert.equal(requests.length,before);
  await page.context().setOffline(false);
  await page.reload();
  await started(page);
  assert.ok(!(await text(page,'#screen')).includes('25 Birch Rd'));
  await page.context().setOffline(true);
  const picker=page.locator('#recording-file');
  const load=async input=>picker.setInputFiles({
    name:'test.json',mimeType:'application/json',buffer:Buffer.from(JSON.stringify(input))
  });
  await load({...file,steps:file.steps.slice(1)});
  await page.locator('#error').getByText(/Incomplete recording/).waitFor();
  await load({...file,fingerprint:'0'.repeat(64)});
  await page.locator('#error').getByText(/original program/).waitFor();
  const edited=structuredClone(file);
  edited.steps.at(-1).digest='0'.repeat(64);
  await load(edited);
  await page.locator('#error').getByText(/Cannot restore event 10/).waitFor();
  assert.equal(await page.locator('#rail .step').innerText(),'Step 00');
  await picker.setInputFiles(recording);
  await page.locator('#screen').getByText('25 Birch Rd').first().waitFor();
  assert.ok(await page.locator('#open-run').isHidden());
  await picker.setInputFiles(recording);
  await page.locator('#error').getByText(/without losing your work/).waitFor();
  await click(page,'Verify replay');
  await page.getByRole('heading',{name:'Replay verified'}).waitFor();
  await page.locator('.verification summary').click();
  assert.equal(await page.locator('.proof code').last().textContent(),file.digest);
  await click(page,'Close');
  await page.getByLabel('Room',{exact:true}).selectOption('take-1');
  assert.match(await text(page,'#screen'),/\$33/);
  if(engine==='chromium') {
    await click(page,'View Shrapnel');
    await click(page,'Scenarios');
    assert.match(await text(page,'dialog'),/A courier booking depends on its quote/);
    await click(page,'Close');
  }
  const portable=await open(360);
  await portable.context().setOffline(true);
  const saved=join(tmp,'shipping-desk.html');
  writeFileSync(saved,read('/compare/try/'));
  const offline=requests.length;
  await portable.goto(pathToFileURL(saved).href);
  await started(portable);
  await ship(portable,'18 Spruce St');
  assert.equal(requests.length,offline);
}

async function gallery({open,engine}) {
  const page=await open(1280);
  await page.goto(origin+'/lab/');
  await ready(page);
  await page.getByRole('link',{name:'Demos',exact:true}).click();
  await check(page,'Try it two ways.');
  if(engine==='chromium') await accessibility(page);
  for(const width of [320,390,720,768,1001,1280]) {
    await page.setViewportSize({width,height:850});
    await layout(page);
    assert.ok(await page.locator('.grid .panel').evaluateAll(cards=>cards.length===4 && cards.every(card=>{
      const img=card.querySelector('img'), a=img.getBoundingClientRect(), b=card.querySelector('.text').getBoundingClientRect();
      return img.naturalWidth>0 && (a.bottom<=b.top || a.right<=b.left || a.left>=b.right);
    })),'Gallery art overlaps the description at '+width);
  }
  for (const [slug,action,title] of demos) {
    await page.getByRole('link',{name:action,exact:true}).click();
    await page.getByRole('heading',{level:1,name:title}).waitFor();
    assert.equal(page.url(),origin+'/demos/'+slug+'/');
    if(engine==='chromium') await accessibility(page);
    await page.setViewportSize({width:320,height:850});
    await layout(page);
    if(slug==='fire-drill') {
      await page.locator('.choice').filter({hasText:'Check provider receipts'}).click();
      await page.getByText('Payment captured',{exact:true}).waitFor();
      await page.locator('#library').click();
      assert.equal(await page.locator('.menu-item').count(),3);
      await page.locator('.menu-item').filter({hasText:'Release handoff'}).click();
      await page.locator('.choice').filter({hasText:'Look up #418'}).click();
      await page.locator('#library').click();
      await page.locator('.menu-item').filter({hasText:'Impact report'}).click();
      await page.locator('.choice').filter({hasText:'Group failures by account'}).click();
      await page.getByLabel('Customer accounts affected').waitFor();
    } else if(slug==='triage') {
      const ticket=page.locator('form').filter({hasText:'#43'});
      await ticket.getByLabel('Team').selectOption('Identity');
      await ticket.getByLabel('Urgent').selectOption('false');
      await ticket.locator('button').click();
      assert.match(await ticket.innerText(),/Mark issues affecting ten or more customers as urgent/);
      await ticket.getByLabel('Urgent').selectOption('true');
      await ticket.locator('button').click();
      await page.getByLabel('Team').selectOption('Payments');
      await click(page,'Assign ticket');
      await page.getByRole('heading',{name:'All tickets assigned'}).waitFor();
    } else if(slug==='rollout') {
      await click(page,'Set Search to 50%');
      await click(page,'Set Checkout to 10%');
      await click(page,'Review rollout');
      await click(page,'Compare runs');
      assert.match(await text(page,'.results'),/Pause both releases/);
      assert.equal(await page.locator('.different').count(),2);
      await page.keyboard.press('Escape');
    } else {
      assert.equal(await page.locator('.choice').count(),8);
      for (const grid of await page.locator('.grid').all()) {
        if(!await grid.locator('.choice').count())continue;
        assert.equal(await grid.evaluate(g=>new Set([...g.children].map(n=>n.offsetTop)).size),1);
      }
    }
    await layout(page);
    await page.getByRole('link',{name:'All demos'}).click();
    await check(page,'Try it two ways.');
    await page.setViewportSize({width:1280,height:850});
  }
  const small=await open(390);
  await small.goto(origin+'/lab/');
  await ready(small);
  await click(small,'Explore');
  await small.locator('dialog a[href="/demos/"]').click();
  await check(small,'Try it two ways.');
}

async function tickets({open,tmp,requests,engine}) {
  const page=await open(1152);
  const url=origin+'/demos/box-office/';
  await page.goto(url);
  await click(page,'C2');
  assert.equal(await page.getByRole('button',{name:'C2',exact:true}).count(),0);
  await click(page,'View Shrapnel');
  await click(page,'Agent');
  const brief=JSON.parse(await page.locator('.source').innerText());
  assert.deepEqual(brief.run.steps,[{action:'pick',args:{id:10}}]);
  if(engine==='chromium')await accessibility(page);
  const code=await save(page,page.getByText('BoxOffice.shr',{exact:true}),tmp);
  const seed=await save(page,page.getByText('BoxOffice.seed.json',{exact:true}),tmp);
  assert.equal(seed,code.replace(/\.shr$/,'.seed.json'));
  await page.keyboard.press('Escape');
  await click(page,'Share run');
  const data=await save(page,page.getByText('Export run data',{exact:true}),tmp);
  const play=(...args)=>JSON.parse(execFileSync(process.env.SHR_BIN||join(root,'target/debug/frag'),
    ['--app',code,'play','--agent','--brief','--from',data,...args],{cwd:tmp}));
  assert.deepEqual(brief,play());
  const result=join(tmp,'booking.json');
  const booked=play('pick={"id":11}','confirm','--save',result);
  assert.deepEqual(booked.metrics,{'Seats together':2,'Total ($)':40});
  await page.locator('#file').setInputFiles(result);
  await page.getByRole('heading',{name:'Two seats reserved'}).waitFor();
  await click(page,'Checkpoint 0 · Start');
  await click(page,'A1');
  await click(page,'A2');
  await click(page,'Reserve both seats');
  await click(page,'Compare runs');
  assert.match(await text(page,'.different'),/Total \(\$\) 88 40/);
  await page.keyboard.press('Escape');
  // Exercise the manual clipboard fallback and import the exact fragment in a fresh browser.
  await page.evaluate(()=>Object.defineProperty(navigator,'clipboard',{value:undefined}));
  await click(page,'Share run');
  await page.getByText('Copy checkpoint link',{exact:true}).click();
  const link=await page.getByLabel('Checkpoint link').inputValue();
  assert.ok(link.startsWith(url+'#run='));
  const joined=await open(390);
  await joined.goto(link);
  await joined.getByRole('heading',{name:'Two seats reserved'}).waitFor();
  assert.equal(joined.url(),url);
  assert.match(await text(joined,'.grid .metric:first-child'),/88/);
  await click(joined,'Share run');
  const file=await save(joined,joined.getByText('Save a playable copy',{exact:true}),tmp);
  const offline=await open(390);
  await offline.context().setOffline(true);
  const before=requests.length;
  await offline.goto(pathToFileURL(file).href);
  await offline.getByRole('heading',{name:'Two seats reserved'}).waitFor();
  assert.equal(await offline.locator('a.gallery').count(),0);
  await click(offline,'Try another choice');
  await click(offline,'Reserve both seats');
  await offline.getByRole('heading',{name:'Two seats reserved'}).waitFor();
  assert.equal(requests.length,before);
}


async function slowInterpreter({open,requests}) {
  for(const width of [1440,390]) {
    const page=await open(width);
    const start=requests.length;
    // Hold the real module until the static poster and links have been laid out.
    const gate=Promise.withResolvers();
    await page.route('**/assets/playback.wasm',async route=>{
      await gate.promise;
      if(width===390 && !remote) {
        // Older static servers don't label Wasm for streaming compilation.
        return route.fulfill({path:files.get('/assets/playback.wasm'),contentType:'application/octet-stream'});
      }
      await route.fallback();
    });
    const positions=()=>page.evaluate(()=>['#intro .title','#intro .row a','#intro .image','#checkout']
      .map(selector=>{
        const {x,y}=document.querySelector(selector).getBoundingClientRect();
        return [x,y].map(Math.round);
      }));
    let before;
    try {
      await page.goto(origin+'/lab/',{waitUntil:'domcontentloaded'});
      // WebKit's fonts.ready can wait for every preload, including our gate.
      await page.evaluate(()=>document.fonts.load('400 16px Geist'));
      await page.locator('html[data-lab=loading]').waitFor();
      before=await positions();
    } finally {
      gate.resolve();
    }
    await ready(page);
    assert.deepEqual(await positions(),before,'loading the instrument moved the page at '+width+'px');
    for(const file of ['playback.wasm','geist.woff2']) {
      assert.equal(requests.slice(start).filter(url=>url.endsWith('/'+file)).length,1,
        file+' should be downloaded only once');
    }
    const offset=selector=>page.locator(selector).evaluate(button=>{
      const {x,y}=button.getBoundingClientRect();
      const panel=button.closest('.panel').getBoundingClientRect();
      return [x-panel.x,y-panel.y].map(Math.round);
    });
    const inspect=await offset('.agent-data');
    await click(page,'Rewind and check the receipt');
    assert.deepEqual(await offset('.agent-data'),inspect);
    const review=await offset('.run-shell .stage-actions');
    for(const step of await page.locator('.checkpoint-button').all()) {
      await step.click();
      assert.deepEqual(await offset('.run-shell .stage-actions'),review);
    }
    const fix=await offset('.review-body .action');
    await click(page,'Test the fix');
    assert.deepEqual(await offset('.review-body .action'),fix);
    await page.locator('.timing-details summary').click();
    const run=await offset('.bench-body .action');
    // A 125 µs clock tick over ten replays should display 12.5 µs each.
    // The other tests use the browser clock and verify the exported numbers.
    await page.evaluate(()=>{
      let now=performance.now();
      Object.defineProperty(performance,'now',{value:()=>now+=.125});
    });
    await click(page,'Run benchmark');
    await page.locator('.results strong').waitFor();
    assert.equal(await text(page,'.timing strong'),'1.25 ms');
    assert.equal(await text(page,'.timing .detail'),'12.5 µs each');
    assert.deepEqual(await offset('.bench-body .action'),run);
    const copy=await offset('.prompt-actions .action');
    for(const task of ['Build an app','Build an agent','Fix checkout']) {
      await click(page,task);
      assert.deepEqual(await offset('.prompt-actions .action'),copy);
      assert.equal(await page.locator('.prompt-panel code>span:visible').count(),1);
    }
    await page.close();
  }
}

async function staticScreen({open,requests}) {
  const page=await open(320,{javaScriptEnabled:false});
  await page.goto(origin+'/lab/');
  await check(page,'Build software you can rewind.');
  assert.ok(!requests.some(url=>url.endsWith('.wasm')),'static pages do not need the interpreter');
  assert.match(await text(page,'#benchmark .panel'),/Draft after the update\s*#checkout.*Draft after the fix\s*#identity/);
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
    [origin+'/lab/','Build software you can rewind.'],
    [origin+'/example/','Checkout timed out.'],
    [branch,'One order. One charge.']
  ]) {
    await desktop.goto(address);
    if(address===origin+'/lab/')await ready(desktop);
    await check(desktop,heading);
    await accessibility(desktop);
  }
}


async function interactions({open,requests,tmp}) {
  const page=await open(1280);
  await page.goto(origin+'/lab/');
  await ready(page);
  assert.equal(await text(page,'.stage-heading'),'Draft for #identity');
  assert.match(await text(page,'.proof'),/3 replies reused/);
  const afterLoad=requests.length;
  await click(page,'Agent replay');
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
  await click(page,'Try #checkout');
  assert.match(await text(page,'.stage-note'),/old approval was rejected/);
  assert.match(await text(page,'.stage-heading'),/#checkout/);
  assert.match(await text(page,'.audit'),/2 answers reused/);
  await click(page,'Approve preview');
  await page.keyboard.press('Backquote');
  const sharedURL=await page.getByLabel('checkpoint link',{exact:true}).inputValue();
  assert.equal(sharedURL,origin+'/lab/#replay/checkout/3');
  assert.match(await page.getByLabel('command',{exact:true}).inputValue(),/--through 2 --answer '{"team":"Checkout"}'/);
  await page.locator('dialog summary').click();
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
  await page.getByLabel('Source file',{exact:true}).selectOption('shipping.ts');
  assert.equal(await page.getByRole('button',{name:'Edit',exact:true}).count(),0);
  const reference=await save(page,page.getByRole('button',{name:'Save file'}),tmp);
  assert.equal(readFileSync(reference,'utf8'),read('/shipping.ts.txt'));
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
  for(const program of ['lab.shr','example.shr','fixed.shr','incident.shr','melody.shr','notify.shr']){
    await page.locator('select').selectOption(program);
    await click(page,'Edit');
    assert.match(await text(page,'.check-status'),/compiled/);
  }
  assert.equal(await editor.inputValue(),edited);
  await click(page,'Reset');
  assert.equal(await editor.inputValue(),notify);
  await dismiss(page);
  assert.equal(await text(page,'.stage-heading'),'Draft for #identity');
  assert.match(await text(page,'#benchmark .heading'),/Did the AI pick the wrong team/);
  assert.doesNotMatch(await text(page,'#benchmark .stack'),/µs|Chromium|%|benchmarks?/i);
  const destinations=()=>page.locator('.review-facts dd').allTextContents();
  assert.deepEqual(await destinations(),['Identity','#identity','#checkout']);
  assert.equal(await text(page,'.review-badge'),'Wrong channel');
  assert.equal(await page.locator('.timing').isVisible(),false);
  await click(page,'Show code');
  assert.match(await text(page,'.review-code del'),/Team.Identity .*return "#checkout"/);
  assert.match(await text(page,'.review-code ins'),/Team.Identity .*return "#identity"/);
  await click(page,'Test the fix');
  assert.equal(await text(page,'.review-badge'),'Right channel');
  assert.deepEqual(await destinations(),['Identity','#checkout','#identity']);
  assert.match(await text(page,'.review-note'),/saved answer/);
  await accessibility(page);
  await click(page,'Show the bug');
  assert.deepEqual(await destinations(),['Identity','#identity','#checkout']);
  await click(page,'Hide code');
  await click(page,'Test the fix');
  await page.locator('.timing-details summary').click();
  await click(page,'Run benchmark');
  await page.locator('.results strong').waitFor();
  assert.match(await text(page,'.results'),/All 100 checks passed. Shrapnel made no new AI calls/);
  assert.equal(await page.locator('.bars i').count(),10);
  await click(page,'1,000 runs');
  await click(page,'Run benchmark');
  await page.locator('.results strong').waitFor();
  assert.match(await text(page,'.results'),/All 1,000 checks passed. Shrapnel made no new AI calls/);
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
  await page.locator('.history').click();
  await page.locator('.history-row').filter({hasText:'Show the bug'}).click();
  assert.equal(await page.locator('.plot').isVisible(),false);
  assert.deepEqual(await destinations(),['Identity','#identity','#checkout']);
  await page.locator('.history').click();
  await page.locator('.history-row').filter({hasText:'Verified 1,000 replays'}).click();
  assert.deepEqual(await destinations(),['Identity','#checkout','#identity']);
  assert.match(await text(page,'.results'),/All 1,000 checks passed/);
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
  await click(page,'Mute sound effects');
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
  assert.equal(await other.locator('.fig-label').textContent(),'Pick a block');
  await other.locator('.title button').click();
  assert.equal(await text(other,'.position b'),'00');
  await click(other,'Play recording');
  assert.equal(await text(other,'.position b'),'03');
  await click(other,'Explore');
  await other.getByRole('dialog').getByRole('link',{name:'Test a fix'}).click();
  await other.waitForURL('**/#benchmark');
  await click(other,'Show code');
  await other.locator('.timing-details summary').click();
  for(const width of [320,360,375,390,430,600,768,820,900,1024,1440]) {
    await other.setViewportSize({width,height:850});
    await layout(other);
    const clipped=await other.evaluate(()=>Array.from(document.querySelectorAll(
      '.panel-bar,.run-shell,.stage-actions,.choices,.steps,.audit,.editor,.nav,.title,.transport,.review-code,.review-body'
    )).filter(n=>n.scrollWidth>n.clientWidth+1).map(n=>n.className));
    assert.deepEqual(clipped,[],'Clipped control at '+width+'px');
  }
}


async function checkoutLab({open,requests,tmp}) {
  const page=await open(1280,{reducedMotion:'reduce'});
  // Keep the test isolated from the operating system clipboard.
  await page.addInitScript(()=>Object.defineProperty(navigator,'clipboard',{
    value:{writeText(value){window.copied=value}}
  }));
  await page.goto(origin+'/lab/');
  await ready(page);
  const loaded=requests.length;
  await page.locator('.nav').getByRole('link',{name:'Checkout',exact:true}).click();
  await page.waitForURL('**/#checkout');
  const totals=()=>page.locator('.comparison-total').allTextContents();
  assert.deepEqual(await totals(),['$96','—']);
  assert.deepEqual(await page.locator('.comparison-action').allTextContents(),['Retry payment','Check receipt']);
  await click(page,'Rewind and check the receipt');
  assert.deepEqual(await totals(),['$96','$48']);
  await accessibility(page);
  await click(page,'See agent view');
  const json=async()=>JSON.parse((await page.locator('dialog code .line').allTextContents()).join('\n'));
  assert.deepEqual(await json(),agent('example'));
  for(const [button,index] of [['Original','1'],['Your copy','2']]) {
    await click(page.getByRole('dialog'),button);
    const actual=await json();
    assert.deepEqual(actual,agent('example',index));
    const path=await save(page,page.getByRole('button',{name:'Save run'}),tmp);
    assert.deepEqual(JSON.parse(readFileSync(path,'utf8')),actual.run);
    assert.deepEqual(agent('example','--from',path),actual);
    assert.ok((await page.getByLabel('agent command',{exact:true}).inputValue()).endsWith(' --from example-'+index+'.json'));
  }
  await accessibility(page);
  await dismiss(page);
  await click(page,'Test a safer retry');
  assert.deepEqual(await page.locator('.patch-results td').allTextContents(),['$96','$48','$48','$48']);
  await accessibility(page);
  await click(page,'Read fixed.shr');
  assert.equal(await page.locator('select').inputValue(),'fixed.shr');
  assert.match(await text(page,'dialog code'),/if order.charges > 0/);
  await dismiss(page);
  assert.deepEqual(await totals(),['$96','$48']);
  await click(page,'Start over');
  assert.deepEqual(await totals(),['$96','—']);
  await page.locator('.history').click();
  await page.locator('.history-row').filter({hasText:'Tested fixed.shr'}).click();
  assert.deepEqual(await totals(),['$96','$48']);
  await click(page,'Build an agent');
  await click(page,'Test a safer retry');
  await page.getByRole('dialog').getByRole('link',{name:'Build with AI'}).click();
  await page.waitForURL('**/#build');
  assert.match(await text(page,'.prompt-panel code'),/Reproduce the \$96/);
  for(const [task,match,paths] of [
    ['Fix checkout',/Reproduce the \$96/,['example.shr','example.seed.json']],
    ['Build an app',/seat picker/,['example.shr','example.seed.json']],
    ['Build an agent',/support agent/,['incident.shr','incident.seed.json','incident.run.json']]
  ]) {
    await click(page,task);
    assert.match(await text(page,'.prompt-panel code'),match);
    await click(page,'Copy agent prompt');
    const prompt=await page.evaluate(()=>window.copied);
    assert.match(prompt,match);
    for(const name of [...paths,'agent.txt']) {
      const contents=read('/'+name+(name.endsWith('.shr')?'.txt':''));
      assert.ok(prompt.includes('--- '+name+' ---\n'+contents.trimEnd()));
    }
    assert.doesNotMatch(prompt,/--- fixed\.shr ---|--- home\.shr ---/);
    await click(page,'View full prompt');
    assert.equal(await page.getByLabel('Full agent prompt').inputValue(),prompt);
    const saved=await save(page,page.getByRole('button',{name:'Save prompt'}),tmp);
    assert.equal(readFileSync(saved,'utf8'),prompt);
    await dismiss(page);
  }
  await page.setViewportSize({width:320,height:720});
  await page.evaluate(()=>navigator.clipboard.writeText=()=>Promise.reject(new Error('blocked')));
  await click(page,'Copy agent prompt');
  const selected=page.getByLabel('Full agent prompt');
  assert.ok(await selected.evaluate(e=>e.readOnly && e.selectionEnd===e.value.length && e.selectionStart===0));
  await layout(page);
  await accessibility(page);
  await dismiss(page);
  assert.deepEqual(requests.slice(loaded),[]);
}

const score=page=>page.locator('.score button[data-block]').evaluateAll(buttons=>buttons.map(b=>({
  block:Number(b.dataset.block),pitch:Number(b.dataset.pitch)
})));
const cubePoint=async(page,u,v)=>{
  const {x,y,width,height}=await page.locator('.sculpture canvas').boundingBox();
  return [x+width*u/600,y+height*v/488];
};

async function playMusic({open,requests,tmp}) {
  const page=await open(1180,{reducedMotion:'reduce'});
  await page.goto(origin+'/lab/');
  await ready(page);
  const loaded=requests.length;
  const cube=page.locator('.sculpture');
  await page.locator('.sculpture.has-frame').waitFor();
  const initial=await cube.locator('canvas').evaluate(c=>c.toDataURL());
  const press=key=>cube.press(key);
  assert.match(await text(page,'.music-guide'),/runs on Shrapnel/);
  assert.equal(await page.locator('.music-share').isVisible(),false);
  await page.mouse.click(...await cubePoint(page,252,244));
  const first=await score(page);
  assert.deepEqual(first,[{block:369,pitch:67}]);
  assert.match(await text(page,'.music-guide'),/put its block back/);
  await click(page,'Share tune');
  assert.equal(await page.getByLabel('melody link',{exact:true}).inputValue(),origin+'/lab/#music/369');
  await dismiss(page);
  await page.waitForFunction(before=>document.querySelector('.sculpture canvas').toDataURL()!==before,initial);
  await page.locator('.music-slot').first().click();
  assert.deepEqual(await score(page),[]);
  await page.waitForFunction(before=>document.querySelector('.sculpture canvas').toDataURL()===before,initial);
  await click(page,'Switch to take A');
  await click(page,'Stop playback');
  assert.deepEqual(await score(page),first);
  await press('1');
  await press('2');
  const original=await score(page);
  assert.deepEqual(original.map(n=>n.pitch),[67,60,64]);
  await click(page,'Rewind one note');
  assert.match(await text(page,'.music-guide'),/is saved/);
  await press('5');
  assert.match(await text(page,'.music-guide'),/to compare/);
  const changed=await score(page);
  assert.deepEqual(changed.map(n=>n.pitch),[67,60,72]);
  await click(page,'Switch to take A');
  await click(page,'Stop playback');
  assert.deepEqual(await score(page),original);
  await click(page,'Switch to take B');
  await click(page,'Stop playback');
  assert.deepEqual(await score(page),changed);
  await page.locator('.music-slot').nth(1).click();
  assert.deepEqual(await score(page),[changed[0],changed[2]],'A middle note can be returned');
  await accessibility(page);
  await click(page,'How the cube works');
  const link=await page.getByLabel('melody link',{exact:true}).inputValue();
  assert.equal(link,origin+'/lab/#music/'+[changed[0].block,changed[2].block].join('.'));
  const path=await save(page,page.getByRole('button',{name:'Save melody'}),tmp);
  const actual=agent('melody','--from',path);
  assert.deepEqual(actual.facts.Note,await score(page));
  await accessibility(page);
  await click(page,'Read melody.shr');
  assert.equal(await page.locator('select').inputValue(),'melody.shr');
  await dismiss(page);
  await press('Backspace');
  assert.deepEqual(await score(page),first);
  await press('ArrowRight');
  assert.equal(await page.locator('.selected-key').count(),1);
  await press('Enter');
  assert.equal(await page.locator('.selected-key').count(),0);
  assert.equal((await score(page)).length,2);
  await page.locator('.title button').click();
  assert.deepEqual(await score(page),[]);
  await press('1');
  assert.equal((await score(page)).length,1);
  await page.locator('.history').click();
  await page.locator('.history-row').filter({hasText:'Put C4 back'}).last().click();
  assert.deepEqual(await score(page),actual.facts.Note);
  assert.deepEqual(requests.slice(loaded),[]);
  const other=await open(390,{reducedMotion:'reduce'});
  await other.goto(link);
  await ready(other);
  assert.deepEqual(await score(other),actual.facts.Note);
  assert.equal(await other.locator('.music-slot.sounding').count(),0,'Opening a link is silent');
  for(const bad of ['0','730','1.1','1.2.3.4.5.6.7.8.9','001','..','one']) {
    await other.goto(origin+'/lab/#music/'+bad);
    assert.deepEqual(await score(other),actual.facts.Note);
  }
  await click(other,'Put all blocks back');
  assert.deepEqual(await score(other),[]);
  await click(other,'Play tune');
  await other.locator('.instrument[data-length="8"]').waitFor();
  await other.getByRole('button',{name:'Play your melody',exact:true}).waitFor();
  const full=await score(other);
  assert.deepEqual(full.map(n=>n.pitch),[60,64,67,69,72,69,67,64]);
  await other.locator('.sculpture').press('7');
  assert.equal((await score(other)).length,8);
  assert.deepEqual((await score(other)).slice(0,7),full.slice(0,7));
  await layout(other);
  await click(other,'Agent replay');
  assert.equal(await other.locator('.instrument').isVisible(),false);
  await click(other,'Play music');
  assert.equal((await score(other)).length,8);
}


async function synthAndDrag({open}) {
  const page=await open(1200);
  // Tap the audio bus and silence the physical output. This exercises actual
  // Web Audio rendering, including the envelopes, with no speakers required.
  await page.addInitScript(()=>{
    const connect=AudioNode.prototype.connect;
    window.signals=[];
    AudioNode.prototype.connect=function(target,...rest) {
      if(target!==this.context.destination)return connect.call(this,target,...rest);
      const analyser=this.context.createAnalyser();
      const sink=this.context.createGain();
      sink.gain.value=0;
      connect.call(this,analyser);
      connect.call(analyser,sink);
      connect.call(sink,target);
      const signal={peak:0,device:this.context};
      window.signals.push(signal);
      const samples=new Float32Array(analyser.fftSize);
      function read() {
        if(signal.device.state==='closed')return;
        analyser.getFloatTimeDomainData(samples);
        for(const amplitude of samples) signal.peak=Math.max(signal.peak,Math.abs(amplitude));
        requestAnimationFrame(read);
      }
      read();
      return target;
    };
  });
  await page.goto(origin+'/lab/');
  await ready(page);
  await page.locator('.sculpture.has-frame').waitFor();
  const [x,y]=await cubePoint(page,252,244);
  await page.mouse.move(x,y);
  assert.equal(await page.evaluate(()=>window.signals.length),0);
  await page.mouse.down();
  await page.mouse.move(x+55,y+55,{steps:5});
  assert.equal((await score(page)).length,0,'Lifting does not commit a choice');
  const painted=()=>page.locator('.flight-layer').evaluate(c=>{
    const pixels=c.getContext('2d').getImageData(0,0,c.width,c.height).data;
    return pixels.some((v,i)=>i%4===3&&v>0);
  });
  await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
  assert.ok(await painted());
  await page.mouse.up();
  assert.deepEqual(await score(page),[{block:369,pitch:67}]);
  await page.waitForFunction(()=>window.signals[0]?.peak>.01);
  assert.ok(await page.evaluate(()=>window.signals[0].peak<1));
  // Turn the same block around during the flight back to its slot.
  await page.locator('.music-slot').first().click();
  await page.waitForFunction(()=>{
    const c=document.querySelector('.flight-layer');
    return !c.getContext('2d').getImageData(0,0,c.width,c.height).data.some(v=>v);
  });
  assert.deepEqual(await score(page),[]);
  await page.mouse.move(x,y);
  await page.mouse.down();
  await page.mouse.move(x-45,y-40,{steps:5});
  await page.mouse.move(x,15,{steps:5});
  await page.mouse.up();
  assert.deepEqual(await score(page),[],'Dropping outside cancels the lift');
  // Inspect the first return frame of a *settled* note. Hiding its mini
  // canvas before measuring it would start the flight at the page origin.
  await page.locator('.sculpture').press('1');
  const atSlot=await page.locator('.music-slot').first().evaluate(slot=>{
    const layer=document.querySelector('.flight-layer');
    const rect=layer.getBoundingClientRect(),note=slot.querySelector('canvas').getBoundingClientRect();
    const x=Math.round((note.x+note.width/2-rect.x)*layer.width/rect.width);
    const y=Math.round((note.y+note.height/2-rect.y)*layer.height/rect.height);
    const frames=[],raf=window.requestAnimationFrame;
    const t=performance.now();
    try {
      window.requestAnimationFrame=cb=>frames.push(cb);
      slot.dispatchEvent(new MouseEvent('click',{detail:1,bubbles:true}));
    } finally {window.requestAnimationFrame=raf}
    for(const frame of frames)frame(t);
    return layer.getContext('2d').getImageData(x,y,1,1).data[3]>0;
  });
  assert.ok(atSlot,'A settled note returns from its own slot');
  assert.deepEqual(await score(page),[]);
  await click(page,'Mute sound effects');
  await page.waitForFunction(()=>window.signals[0]?.device.state==='closed');
  await page.locator('.sculpture').press('1');
  await page.locator('.sculpture').press('2');
  await click(page,'Play your melody');
  await click(page,'Stop playback');
  assert.equal(await page.evaluate(()=>window.signals.length),1,'Muted notes do not reopen a device');
  await click(page,'Enable sound effects');
  await click(page,'Play your melody');
  await page.waitForFunction(()=>window.signals[1]?.peak>.01);
  await click(page,'Mute sound effects');
  await page.waitForFunction(()=>window.signals[1]?.device.state==='closed');
  await click(page,'Stop playback');
  await page.emulateMedia({reducedMotion:'reduce'});
  await page.mouse.click(x,y);
  assert.equal((await score(page)).length,3);
  assert.equal(await painted(),false);
  assert.equal(await page.locator('.music-slot.flying').count(),0);
}


async function portable({open,requests,tmp}) {
  const page=await open(1180);
  await page.goto(origin+'/lab/');
  await ready(page);
  const original=await save(page,page.locator('#portable > a'),tmp);
  assert.ok(readFileSync(original).equals(readFileSync(files.get('/portable/'))));
  await click(page,'Try #checkout');
  await click(page,'Approve preview');
  await click(page,'Share or inspect this checkpoint');
  const fork=await save(page,page.getByRole('button',{name:'Download this checkpoint'}),tmp);
  assert.equal(readFileSync(fork,'utf8').replace(' data-checkpoint="checkout/3"','')===read('/portable/'),true);
  const loaded=requests.length;
  const offline=await open(390,{reducedMotion:'reduce'});
  await offline.addInitScript(()=>Object.defineProperty(Uint8Array,'fromBase64',{value:undefined}));
  await offline.context().setOffline(true);
  await offline.goto(pathToFileURL(fork).href);
  await ready(offline);
  await layout(offline);
  assert.match(await text(offline,'.stage-heading'),/#checkout/);
  assert.equal(await offline.locator('.run-panel').getAttribute('data-approved'),'false');
  await offline.locator('.sculpture').press('1');
  await offline.locator('.sculpture').press('3');
  assert.deepEqual((await score(offline)).map(n=>n.pitch),[60,67]);
  await click(offline,'Save tune');
  assert.equal(await offline.getByLabel('melody link',{exact:true}).count(),0);
  const melody=await save(offline,offline.getByRole('button',{name:'Save melody'}),tmp);
  assert.deepEqual(agent('melody','--from',melody).facts.Note,await score(offline));
  await dismiss(offline);
  await click(offline,'Rewind and check the receipt');
  await click(offline,'Test a safer retry');
  assert.deepEqual(await offline.locator('.patch-results td').allTextContents(),['$96','$48','$48','$48']);
  await dismiss(offline);
  await click(offline,'Build an agent');
  await click(offline,'View full prompt');
  assert.match(await offline.getByLabel('Full agent prompt').inputValue(),/--- incident.run.json ---/);
  await dismiss(offline);
  assert.match(await text(offline,'.stage-heading'),/#checkout/);
  await click(offline,'Show original');
  assert.equal(await text(offline,'.stage-heading'),'Draft for #identity');
  await click(offline,'Remove permission');
  assert.match(await text(offline,'.compiler-result'),/Must declare/);
  await click(offline,'Edit the example');
  assert.match(await text(offline,'.check-status'),/Must declare/);
  await click(offline,'Reset');
  assert.match(await text(offline,'.check-status'),/Notify compiled/);
  await dismiss(offline);
  await click(offline,'Test the fix');
  assert.equal(await text(offline,'.review-badge'),'Right channel');
  assert.equal(await text(offline,'.review-facts div:last-child dd'),'#identity');
  await offline.locator('.timing-details summary').click();
  await click(offline,'Run benchmark');
  await offline.locator('.results strong').waitFor();
  assert.match(await text(offline,'.results'),/All 100 checks passed. Shrapnel made no new AI calls/);
  await offline.getByRole('link',{name:'Read the code'}).click();
  assert.equal(await offline.locator('select').inputValue(),'incident.shr');
  await dismiss(offline);
  assert.deepEqual(requests.slice(loaded),[],'The single file works without any HTTP requests');
}

async function drag({open}) {
  const page=await open(1100);
  await page.goto(origin+'/lab/');
  await ready(page);
  await click(page,'Agent replay');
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
  await page.goto(origin+'/lab/');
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
  await page.goto(origin+'/lab/');
  await ready(page);
  await page.locator('.sculpture.has-frame').waitFor();
  await page.touchscreen.tap(...await cubePoint(page,252,244));
  assert.deepEqual(await score(page),[{block:369,pitch:67}]);
  await page.locator('.music-slot').first().tap();
  assert.deepEqual(await score(page),[]);
  await page.locator('.music-slot').nth(1).tap();
  assert.equal((await score(page)).length,1);
  await page.locator('.music-rewind').tap();
  assert.deepEqual(await score(page),[]);
  await page.locator('.comparison-actions .action').tap();
  assert.deepEqual(await page.locator('.comparison-total').allTextContents(),['$96','$48']);
  await page.locator('.comparison-actions .action').tap();
  assert.equal(await page.locator('.patch-results tbody tr').count(),2);
  await page.getByRole('button',{name:'Close',exact:true}).tap();
  await page.locator('.mobile-menu').tap();
  await page.getByRole('dialog').getByRole('link',{name:'Test a fix'}).tap();
  await page.getByRole('button',{name:'Test the fix'}).tap();
  assert.equal(await text(page,'.review-badge'),'Right channel');
  await page.locator('.timing-details summary').tap();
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
  const binary=resolve(root,process.env.SHR_BIN || 'target/debug/frag');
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

async function independentWidgets({open,tmp,requests}) {
  // Compile the published snippets themselves to exercise optional features
  // without the landing page's recording, editor, styles or navigation.
  const docs=readFileSync(join(root,'docs/browser.md'),'utf8');
  const snippets=docs.split('```text\n').slice(1).map(chunk=>chunk.split('```')[0]);
  const snippet=prefix=>{
    const code=snippets.find(s=>s.startsWith(prefix));
    assert.ok(code,'Missing example '+prefix);
    return code;
  };
  mkdirSync(join(tmp,'assets'));
  for(const file of ['assets/shrapnel.svg','melody.shr','example.shr','example.seed.json','fixed.shr','fixed.seed.json','agent.txt']) {
    writeFileSync(join(tmp,file),readFileSync(join(root,'website',file)));
  }
  const build=async(name,source)=>{
    writeFileSync(join(tmp,name+'.shr'),source);
    const out=join(tmp,name);
    const {module}=compileExample(tmp,name,out);
    assert.doesNotMatch(module,/function mountReplay|function mountCompiler|function mountBenchmark/);
    const page=await open(320,{reducedMotion:'reduce'});
    await page.context().setOffline(true);
    await page.goto(pathToFileURL(join(out,'portable','index.html')).href);
    await ready(page);
    await layout(page);
    return page;
  };
  const box=await build('keys',snippet('workspace MusicBox'));
  assert.equal(await box.locator('.music-mode').count(),0);
  await box.locator('.sculpture.has-frame').press('2');
  assert.equal((await score(box)).length,1);
  await click(box,'Rewind one note');
  await click(box,'Switch to take A');
  assert.equal((await score(box)).length,1);
  await layout(box);
  await accessibility(box);
  const order=await build('proof',[
    'workspace Proof { screen "Order" { title "Sample order"',
    'section "order" { panel { heading "Order" label "Timeout" caption "Simulation" } }',
    'section "project" { panel { code raw "Fix this sample." } }',
    '} browser {',snippet('sources "example.shr"'),'} }'
  ].join('\n'));
  await click(order,'Check the receipt');
  assert.deepEqual(await order.locator('.comparison-total').allTextContents(),['$96','$48']);
  await click(order,'Test the fix');
  assert.equal(await order.locator('.patch-results tbody tr').count(),2);
  await dismiss(order);
  await click(order,'Review');
  assert.match(await text(order,'.prompt-panel code'),/Explain why/);
  await layout(order);
  await accessibility(order);
  assert.deepEqual(requests,[]);
}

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
  assert.match(await text(page,'.results'),/All 50 checks passed. Shrapnel made no new AI calls/);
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
  launch(engine,'recover Junior, rewind, review and check a copy in the browser',recoverJunior);
  launch(engine,'shipping comparison, all six labels, two quote choices and approval history',shipping);
  launch(engine,'resume each SQLite draft in the browser and verify all eight histories',resume);
  launch(engine,'practice room works offline, forks, checks the changed price and restores into native SQLite',practice);
  launch(engine,'demo gallery, three incidents, seat map, typed forms and release comparison',gallery);
  launch(engine,'demo run travels between the browser, a native agent and a disconnected copy',tickets);
  launch(engine,'the documented instrument and checkout work as independent sites',independentWidgets);
  launch(engine,'independent editor and palette sites work without a network',otherSites);
  launch(engine,'static example, disabled scripts, native history and accessibility',staticScreen);
  launch(engine,'the first screen stays still while loading the instrument',slowInterpreter);
  launch(engine,'keyboard, Wasm replay, fork, compiler, measurements, history and small screens',interactions);
  launch(engine,'checkout replay, revised code and agent prompt files',checkoutLab);
  launch(engine,'the cube plays a forkable melody and shares a native run',playMusic);
  launch(engine,'the downloaded file preserves the branch, resets approval and works offline',portable);
  if(engine==='chromium') {
    launch(engine,'the synth renders real audio and block gestures can be cancelled',synthAndDrag);
    launch(engine,'drag, pause and rewind the illustrated timeline',drag);
    launch(engine,'static answers and source stay available if the interpreter fails to load',unavailable);
  }
  if(engine!=='firefox')launch(engine,'touch timing inspection and a rounded browser clock',touch);
}
