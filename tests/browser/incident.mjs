import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdtempSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {after, before, test} from 'node:test';
import {pathToFileURL} from 'node:url';
import axe from 'axe-core';
import {chromium, firefox, webkit} from 'playwright-core';
import {bin, root} from '../host.mjs';

const dir = mkdtempSync(join(tmpdir(),'shrapnel-offline-review-'));
const output = join(dir,'checkout');
const url = pathToFileURL(join(output,'review.html')).href;
let report;
before(() => {
  report = JSON.parse(execFileSync(join(root,'junior'),['incident','--out',output,'--json'],{
    cwd:root,env:{...process.env,SHRAPNEL_BIN:bin},encoding:'utf8',
  }));
});
after(() => rmSync(dir,{recursive:true,force:true}));

for (const name of (process.env.BROWSERS || 'chromium,firefox,webkit').split(',')) {
  test(name+' · a portable review needs no network or app script', {timeout:30000}, async t => {
    const browser = await ({chromium,firefox,webkit})[name].launch();
    t.after(() => browser.close());
    const requests = [];
    for (const [width,colorScheme] of [[320,'dark'],[1080,'light']]) {
      const page = await browser.newPage({
        viewport:{width,height:820},colorScheme,offline:true,javaScriptEnabled:false,
      });
      page.on('request',request => {
        if (!request.url().startsWith('file:')) requests.push(request.url());
      });
      page.setDefaultTimeout(3500);
      await page.goto(url);
      const fits = () => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth);
      assert.equal(await fits(),true);
      assert.equal(await page.locator('script,form,button,iframe').count(),0);
      assert.equal(await page.locator('h1').textContent(),'The retry would charge another $48.');
      assert.deepEqual(await page.locator('.panel .text').allTextContents(),['$48 extra','$0 extra']);
      assert.deepEqual(await page.locator('#checks .grid .text').allTextContents(),['$0','$48','$0','$0']);
      assert.equal(await page.locator('#first').isVisible(),false);
      await page.getByRole('link',{name:'Why the first edit failed'}).click();
      await page.locator('#first').waitFor({state:'visible'});
      assert.equal(await page.locator('#first code').textContent(),'if '+report.rounds[0].condition);
      assert.equal(await fits(),true);
      await page.getByRole('link',{name:'Back to the proposed patch'}).click();
      await page.locator('#first').waitFor({state:'hidden'});
      assert.equal(await page.locator('#patch code').last().textContent(),'+  if '+report.after);
      await page.getByRole('link',{name:'View replay details'}).click();
      await page.locator('#details').waitFor({state:'visible'});
      assert.deepEqual(await page.locator('#details strong').allTextContents(),
        [report.eventId,report.runId,report.digest,report.agentDigest,report.candidateDigest]);
      assert.equal(await fits(),true);
      await page.getByRole('link',{name:'Back to order #42'}).click();
      await page.locator('#details').waitFor({state:'hidden'});
      await page.close();
    }
    assert.deepEqual(requests,[]);

    // Inject only the test auditor, in a separate context from the no-JS proof.
    for (const colorScheme of ['light','dark']) {
      const page = await browser.newPage({colorScheme,offline:true});
      await page.addInitScript({content:axe.source});
      await page.goto(url+'#details');
      const issues = await page.evaluate(async () =>
        (await window.axe.run(document,{
          runOnly:{type:'tag',values:['wcag2a','wcag2aa','wcag21a','wcag21aa','wcag22aa']},
        })).violations.map(v => [v.id,v.nodes.map(n => n.target)])
      );
      assert.deepEqual(issues,[]);
      await page.close();
    }
  });
}
