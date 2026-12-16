// Optional asset refresh. The social image is a Shrapnel screen. Capture
// only its declared local inputs and leave publication to the site build.
import {chromium} from 'playwright-core';
import {execFileSync} from 'node:child_process';
import {readFileSync,writeFileSync,mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {poster} from './poster.mjs';

const root=fileURLToPath(new URL('../../',import.meta.url));
const asset=file=>join(root,'website','assets',file);
const dir=mkdtempSync(join(tmpdir(),'shrapnel-preview-'));
const browser=await chromium.launch();
try {
  const card=join(dir,'preview.html');
  execFileSync(process.env.SHR_BIN||join(root,'shr'),[
    '--app','website/preview.shr','page','--out',card,'--stylesheet','/assets/preview.css'
  ],{cwd:root});
  const page=await browser.newPage({viewport:{width:1200,height:630},javaScriptEnabled:false});
  await page.route('**/*',route=>{
    const url=new URL(route.request().url());
    if(url.origin!=='https://preview.test')return route.abort();
    if(url.pathname==='/')return route.fulfill({path:card});
    if(url.pathname==='/assets/shrapnel.svg')return route.fulfill({body:poster,contentType:'image/svg+xml'});
    const name=url.pathname.slice('/assets/'.length);
    if(!['preview.css','geist.woff2','mark.svg'].includes(name))return route.abort();
    return route.fulfill({path:asset(name)});
  });
  await page.goto('https://preview.test/');
  await page.evaluate(()=>document.fonts.ready);
  const png=await page.screenshot();
  for(const [name,bytes] of [['shrapnel.svg',Buffer.from(poster)],['preview.png',png]]) {
    if(process.argv.includes('--write'))writeFileSync(asset(name),bytes);
    else if(!readFileSync(asset(name)).equals(bytes))throw new Error('Stale asset '+name+'. Review before using --write.');
    console.log('Verified '+name);
  }
} finally {
  await browser.close();
  rmSync(dir,{recursive:true,force:true});
}
