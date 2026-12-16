// Render a link preview using the same headline, font and poster as the page.
// Only needed when refreshing the checked-in PNG. No network or dev server.
import {createRequire} from 'node:module';
import {readFileSync} from 'node:fs';
import {fileURLToPath} from 'node:url';
const {chromium}=createRequire(new URL('../tests/browser/package.json',import.meta.url))('playwright-core');
const asset=name=>new URL('assets/'+name,import.meta.url);
const uri=(name,mime)=>'data:'+mime+';base64,'+readFileSync(asset(name)).toString('base64');
const home=readFileSync(new URL('home.shr',import.meta.url),'utf8');
const title=JSON.parse(home.match(/\btitle (".*")/)[1]);
const answers=JSON.parse(readFileSync(new URL('incident.run.json',import.meta.url))).answers.length;
const browser=await chromium.launch();
try {
  const page=await browser.newPage({viewport:{width:1200,height:630}});
  await page.context().setOffline(true);
  await page.setContent(`<!doctype html>
    <style>
      @font-face { font-family:Geist;src:url("${uri('geist.woff2','font/woff2')}");font-weight:100 900 }
      *{box-sizing:border-box;margin:0}
      body{background:#f9f9f6;color:#1b1c1a;padding:74px 68px;font-family:Geist,sans-serif}
      header{display:flex;align-items:center;gap:12px;font-size:34px;font-weight:680;letter-spacing:-.055em}
      h1{font-size:82px;font-weight:610;line-height:1.005;letter-spacing:-.07em;white-space:pre-line;margin:91px 0 0 -4px}
      p{font-size:25px;font-weight:430;color:#52544d;letter-spacing:-.028em;margin:30px 0 0}
      footer{position:absolute;left:70px;bottom:77px;font:17px monospace;letter-spacing:-.02em;
        display:flex;align-items:center;gap:14px;color:#555750}
      footer::before{content:"";width:34px;height:17px;background:repeating-linear-gradient(-55deg,#f75a12 0 3px,transparent 3px 7px)}
      .hero{position:absolute;right:12px;top:80px;width:579px}
    </style>
    <header><img width="47" src="${uri('mark.svg','image/svg+xml')}">Shrapnel</header>
    <h1></h1><p>A programming language for AI agents.</p>
    <footer>${answers} replies reused · 0 new model calls</footer>
    <img class="hero" src="${uri('shrapnel.svg','image/svg+xml')}">`);
  await page.evaluate(async title=>{
    document.querySelector('h1').textContent=title;
    await document.fonts.ready;
    await Promise.all([...document.images].map(img=>img.decode()));
  },title);
  await page.screenshot({path:fileURLToPath(asset('preview.png'))});
} finally {
  await browser.close();
}
