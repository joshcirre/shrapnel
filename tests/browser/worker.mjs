// Check both sides of a real browser handshake against the generated
// Worker. The local emulator and the credentials live only for this test.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdtemp,rm,writeFile} from 'node:fs/promises';
import {join} from 'node:path';
import {chromium,webkit} from 'playwright-core';
import {root,bin,drill,members,send} from '../host.mjs';
import {dev} from '../workerd.mjs';
import {draft} from '../watch-contract.mjs';

async function joinRoom(engine,url,member,browsers) {
  const browser = await engine.launch();
  browsers.push(browser);
  const page = await browser.newPage({viewport:{width:390,height:844}});
  page.setDefaultTimeout(6000);
  await page.addInitScript(()=>{
    window.received = [];
    window.WebSocket = class extends WebSocket {
      constructor(...args) {
        super(...args);
        this.addEventListener('message',event=>{
          if (event.data !== 'pong') window.received.push(JSON.parse(event.data));
        });
        this.addEventListener('close',event=>{window.disconnected = [event.code,event.wasClean];});
      }
    };
  });
  await page.goto(url);
  await page.getByLabel('Your key').fill(member.key);
  await page.getByRole('button',{name:'Sign in'}).click();
  await page.waitForFunction(()=>window.received.length === 1);
  assert.ok(!page.url().includes(member.key));
  return page;
}

test('Worker delivers one draft to two browsers and acknowledges both sign-outs',{timeout:60000},async ()=>{
  const dir = await mkdtemp(join(root,'target/browser-worker-'));
  const keys = members();
  const browsers = [];
  let local;
  try {
    execFileSync(bin,['--app',drill,'worker','--rooms','--out',dir],{cwd:root});
    await writeFile(join(dir,'.dev.vars'),"SHRAPNEL_MEMBERS='"+JSON.stringify(keys)+"'\n",{mode:0o600});
    local = await dev(dir);
    const lead = await joinRoom(chromium,local.url,keys[0],browsers);
    const observer = await joinRoom(webkit,local.url,keys[3],browsers);
    const pages = [lead,observer];
    assert.equal((await send(local.url,'Bearer '+keys[2].key,draft)).status,200);
    await Promise.all(pages.map(p=>p.getByText('Ready for review',{exact:true}).waitFor()));
    await lead.getByRole('button',{name:'Approve',exact:true}).click();
    for (const page of pages) {
      await page.getByText('Draft approved',{exact:true}).first().waitFor();
      assert.deepEqual(await page.evaluate(()=>window.received),[{cursor:0},{cursor:1},{cursor:2}]);
      await page.getByRole('button',{name:'Sign out'}).click();
      await page.waitForFunction(()=>window.disconnected);
      assert.deepEqual(await page.evaluate(()=>window.disconnected),[1000,true]);
    }
  } finally {
    await Promise.all(browsers.map(browser=>browser.close()));
    await local?.close();
    await rm(dir,{recursive:true,force:true});
  }
});
