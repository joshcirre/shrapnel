// Generate the social image from the actual recovery screen, including the
// number of strips and the omitted block. Nothing is fetched from the web.
import {chromium} from 'playwright-core';
import {execFileSync} from 'node:child_process';
import {readFileSync,writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {poster} from './poster.mjs';

const root=fileURLToPath(new URL('../../',import.meta.url));
const asset=file=>join(root,'website','assets',file);
const site=join(root,'target/landing');
execFileSync('./website/build.sh',[],{cwd:root});
const browser=await chromium.launch();
try {
  const page=await browser.newPage({viewport:{width:1200,height:630},reducedMotion:'reduce'});
  await page.route('**/*',route=>{
    const url=new URL(route.request().url());
    if(url.origin!=='https://preview.test')return route.abort();
    const name=url.pathname;
    if(name==='/')return route.fulfill({path:join(site,'index.html')});
    if(name==='/assets/recovery.css')return route.fulfill({contentType:'text/css',
      body:readFileSync(asset('recovery.css'),'utf8')+'\n'+readFileSync(asset('preview.css'),'utf8')});
    if(!/^\/(assets|checks)\//.test(name))return route.abort();
    return route.fulfill({path:join(site,name)});
  });
  await page.goto('https://preview.test/');
  await page.locator('#incident[data-step=lost] .missing').waitFor({state:'attached'});
  await page.evaluate(()=>document.fonts.ready);
  const png=await page.screenshot();
  for(const [name,bytes] of [['shrapnel.svg',Buffer.from(poster)],['preview.png',png]]) {
    if(process.argv.includes('--write'))writeFileSync(asset(name),bytes);
    else if(!readFileSync(asset(name)).equals(bytes))throw new Error('Stale asset '+name+'. Review before using --write.');
    console.log('Verified '+name);
  }
} finally {
  await browser.close();
}
