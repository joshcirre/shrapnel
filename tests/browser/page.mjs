// Serve the allowlisted Pages output through Playwright's request router.
// With LANDING_URL, exercise the actual deployment with the same assertions.
import {before, test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {readFileSync, readdirSync} from 'node:fs';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {chromium, firefox, webkit} from 'playwright-core';
import axe from 'axe-core';

const root = fileURLToPath(new URL('../../',import.meta.url));
const site = join(root,'target','landing');
const remote = process.env.LANDING_URL;
const origin = remote ? new URL(remote).origin : 'https://landing.test';
const engines = {chromium,firefox,webkit};
const files = new Map();
let headers;

before(() => {
  execFileSync('./website/build.sh',[],{cwd:root});
  headers = Object.fromEntries(readFileSync(join(site,'_headers'),'utf8').trim().split('\n').slice(1)
    .map(line => {
      const i = line.indexOf(':');
      return [line.slice(0,i).trim(),line.slice(i+1).trim()];
    }));
  for (const entry of readdirSync(site,{recursive:true,withFileTypes:true})) {
    if (entry.name === '_headers' || !entry.isFile()) continue;
    const file = join(entry.parentPath,entry.name);
    files.set(file.slice(site.length).replace(/index\.html$/,''),file);
  }
});

test('only public screens, synthetic sample data and named assets are staged',async () => {
  assert.deepEqual([...files.keys()].sort(),[
    '/', '/404.html', '/assets/arrow.svg', '/assets/code.svg', '/assets/geist-license.txt',
    '/assets/geist.woff2', '/assets/mark.svg', '/assets/shrapnel.svg', '/assets/site.css',
    '/example.seed.json', '/example.shr.txt', '/example/', '/home.shr.txt'
  ]);
  for (const name of ['home','example']) {
    assert.deepEqual(readFileSync(files.get('/'+name+'.shr.txt')),readFileSync(join(root,'website',name+'.shr')));
  }
  if (!remote) return;
  for (const [url,file] of files) {
    const result = await fetch(origin+url,{signal:AbortSignal.timeout(20000)});
    assert.equal(result.status,200,url);
    assert.equal(result.headers.get('content-security-policy'),headers['Content-Security-Policy']);
    const actual = Buffer.from(await result.arrayBuffer());
    assert.ok(actual.equals(readFileSync(file)),'Content differs at '+url);
  }
  const missing = await fetch(origin+'/missing-page',{signal:AbortSignal.timeout(10000)});
  assert.equal(missing.status,404);
});

for (const engine of (process.env.BROWSERS || 'chromium,firefox,webkit').split(',')) {
  test(engine+' · replay works with scripts disabled, keyboard, back and deep links',{timeout:60000},async t => {
    const browser = await engines[engine].launch();
    t.after(() => browser.close());
    const errors = [];
    async function open(width,javaScriptEnabled) {
      const page = await browser.newPage({viewport:{width,height:810},javaScriptEnabled});
      page.setDefaultTimeout(remote ? 15000 : 4000);
      page.on('pageerror',e=>errors.push(e.message));
      page.on('console',msg=>{if (msg.type()==='error') errors.push(msg.text())});
      await page.route('**/*',route => {
        const url = new URL(route.request().url());
        const file = files.get(url.pathname);
        if (url.origin !== origin || !file) {
          errors.push(url.href);
          return route.abort();
        }
        return remote ? route.continue() : route.fulfill({path:file,headers});
      });
      if (javaScriptEnabled) await page.addInitScript({content:axe.source});
      return page;
    }
    async function check(page,heading) {
      await page.waitForLoadState('load');
      await page.getByRole('heading',{level:1,name:heading}).waitFor();
      assert.equal(await page.getByRole('main').count(),1);
      assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth <= innerWidth),true);
      assert.equal(await page.locator('script').count(),0);
    }
    const page = await open(320,false);
    await page.goto(origin+'/');
    await check(page,'Build agents you can rewind.');
    assert.ok(await page.locator('img').evaluate(img=>img.naturalWidth>0));
    const replay = page.getByRole('link',{name:'Try a replay'});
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
    const branch = page.url();
    await page.goBack();
    await check(page,'Checkout timed out.');
    const desktop = await open(1280,true);
    for (const [address,heading] of [
      [origin+'/','Build agents you can rewind.'],
      [origin+'/example/','Checkout timed out.'],
      [branch,'One order. One charge.']
    ]) {
      await desktop.goto(address);
      await check(desktop,heading);
      await desktop.evaluate(()=>document.fonts.ready);
      const issues = await desktop.evaluate(async () => (await window.axe.run(document,{
        runOnly:{type:'tag',values:['wcag2a','wcag2aa','wcag21a','wcag21aa']}
      })).violations.map(v=>[v.id,v.nodes.map(n=>[n.target,n.failureSummary])]));
      assert.deepEqual(issues,[]);
    }
    assert.deepEqual(errors,[]);
  });
}
