import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {readFile} from 'node:fs/promises';
import {dirname,join} from 'node:path';
import {chromium, firefox, webkit} from 'playwright-core';
import axe from 'axe-core';
import {bin,drill,root,start,members,send} from '../host.mjs';
import {draft} from '../watch-contract.mjs';

async function open(t, engine = chromium) {
  const browser = await engine.launch();
  t.after(() => browser.close());
  const errors = [];
  t.after(() => assert.deepEqual(errors,[]));
  return async (url,width = 1260,prepare) => {
    const page = await browser.newPage({viewport:{width,height:900}});
    page.setDefaultTimeout(6000);
    page.on('pageerror',error => errors.push(String(error)));
    await prepare?.(page);
    await page.goto(url);
    return page;
  };
}
const click = (page,name) => page.getByRole('button',{name,exact:true}).first().click();
const visible = (page,name) => page.getByText(name,{exact:true}).first().waitFor();
async function audit(page) {
  await page.evaluate(axe.source);
  const result = await page.evaluate(async () => {
    const report = await window.axe.run(document,{
      runOnly:{type:'tag',values:['wcag2a','wcag2aa','wcag21a','wcag21aa']}
    });
    return report.violations.map(v => [v.id,v.nodes.map(n => [n.target,n.failureSummary])]);
  });
  assert.deepEqual(result,[]);
}
async function fits(page) {
  const width = await page.evaluate(() => [document.documentElement.scrollWidth,window.innerWidth]);
  assert.ok(width[0]<=width[1],width.join(' > '));
}

for (const [name,engine] of Object.entries({chromium,firefox,webkit})) {
  test(name+' · a healthy websocket replaces idle reads, catches up on reconnect and leaves history in place',async t => {
    const {url} = await start(t);
    const launch = await open(t,engine);
    const reads = [];
    const page = await launch(url+'?as=observer',390,async page=>{
      page.on('request',r=>{
        if (r.url() === url+'/api' && r.postDataJSON().op === 'view') reads.push(r.postDataJSON());
      });
      await page.addInitScript(()=>{
        window.cursors = [];
        window.WebSocket = class extends WebSocket {
          constructor(...args) {
            super(...args);
            window.peer = this;
            this.addEventListener('message',e=>{
              if (e.data !== 'pong') window.cursors.push(JSON.parse(e.data).cursor);
            });
          }
        };
      });
    });
    await page.waitForFunction(()=>window.cursors.length === 1);
    assert.equal(await page.evaluate(()=>window.peer.protocol),'shrapnel.watch.v1');
    await page.waitForTimeout(1250); // Cross a fallback tick.
    assert.equal(reads.length,1);
    await page.evaluate(()=>window.peer.close());
    assert.equal((await send(url,'Demo agent',draft)).status,200);
    await page.waitForFunction(()=>window.cursors.at(-1) === 1);
    await visible(page,'Ready for review');
    assert.equal(reads.at(-1).since,0);
    await page.goto(url+'?as=observer&at=0');
    await visible(page,'Checkpoint 0');
    await page.waitForFunction(()=>window.cursors[0] === 1);
    const before = reads.length;
    assert.equal((await send(url,'Demo lead',{op:'change',room:'main',at:1,id:'approve-1',
      action:{kind:'approve',proposal:1}})).status,200);
    await page.waitForFunction(()=>window.cursors.at(-1) === 2);
    assert.equal(reads.length,before);
    assert.equal(await page.locator('.step').textContent(),'Step 00');
  });

  test(name+' · change the evidence, revise, approve, rewind, fork and verify',async t => {
    const {url,db} = await start(t);
    const launch = await open(t,engine);
    const page = await launch(url,name==='webkit' ? 375 : 1260);
    await visible(page,'Review an agent draft');
    await fits(page);
    if (engine===chromium) await audit(page);
    await click(page,'View Shrapnel');
    await click(page,'Scenarios');
    assert.match(await page.locator('.source').textContent(),/expect stale/);
    await click(page,'Agent');
    assert.equal(JSON.parse(await page.locator('.source').textContent()).choices[0].action,'notify');
    await click(page,'Close');
    await click(page,'Run demo agent');
    await visible(page,'Ready for review');
    assert.match(await page.locator('.changes').textContent(),/Accounts reported.*2Updates sent.*1/);
    await page.locator('.choice').filter({hasText:'Receive a late batch'}).click();
    await visible(page,'Approval blocked');
    assert.equal(await page.getByRole('button',{name:'Approve',exact:true}).isDisabled(),true);
    assert.equal(await page.locator('.changes').count(),0);
    if (engine===chromium) await audit(page);
    await click(page,'Request fresh draft');
    await visible(page,'Ready for review');
    assert.match(await page.locator('.fields').textContent(),/3 customer accounts/);
    await click(page,'Approve');
    await visible(page,'Support has the update');
    await fits(page);
    await page.reload();
    await visible(page,'Support has the update');
    await page.locator('.log').filter({hasText:'Draft submitted'}).click();
    await visible(page,'Step 01');
    assert.equal(await page.locator('.actions').count(),0);
    assert.ok(await page.locator('.choice').first().isDisabled());
    await click(page,'Fork here');
    await click(page,'Create room');
    await visible(page,'Review an agent draft');
    assert.equal(await page.getByLabel('Room',{exact:true}).inputValue(),'take-1');
    await click(page,'Run demo agent');
    await visible(page,'Ready for review');
    // On-call ownership changed, but the draft did not read that record.
    await page.locator('.choice').filter({hasText:'Hand off to Maya'}).click();
    await visible(page,'On call · Maya');
    await click(page,'Approve');
    await visible(page,'Support has the update');
    assert.match(await page.locator('#screen').textContent(),/2 customer accounts/);
    await page.getByLabel('Room',{exact:true}).selectOption('main');
    await visible(page,'On call · Alex');
    assert.match(await page.locator('#screen').textContent(),/3 customer accounts/);
    await click(page,'Verify replay');
    await visible(page,'Replay verified');
    assert.match(await page.locator('dialog').textContent(),/8 events replayed across 2 rooms/);
    await page.locator('.verification summary').click();
    const hash = await page.locator('.proof code').last().textContent();
    assert.match(hash,/^[0-9a-f]{64}$/);
    await fits(page);
    await page.locator('.verification summary').click();
    if (engine===chromium) await audit(page);
    const download = page.waitForEvent('download');
    await click(page,'Download recording');
    const result = await download;
    const recording = join(dirname(db),result.suggestedFilename());
    await result.saveAs(recording);
    const data = JSON.parse(await readFile(recording,'utf8'));
    assert.equal(data.digest,hash);
    assert.equal(result.suggestedFilename(),'shrapnel-'+data.digest.slice(0,12)+'.json');
    assert.equal(data.steps.length,8);
    assert.equal(data.steps[4].request.action.name,'take-1');
    const args = ['--app',drill,'restore','--from',recording,'--out',db+'.restored.sqlite'];
    const original = JSON.parse(execFileSync(bin,['--app',db,'verify-session'],{cwd:root}));
    assert.deepEqual(JSON.parse(execFileSync(bin,args,{cwd:root})).journal,original);
    assert.equal(original.digest,data.digest);
    await fits(page);
  });
}

test('blocking WebSocket still leaves a working shared room',async t => {
  const {url} = await start(t);
  const page = await (await open(t))(url+'?as=observer',800,page=>
    page.addInitScript(()=>{window.WebSocket = undefined;}));
  await visible(page,'No pending drafts');
  assert.equal((await send(url,'Demo agent',draft)).status,200);
  await visible(page,'Ready for review');
});

test('an interrupted download starts again at the same verified prefix',async t => {
  const {url} = await start(t);
  const page = await (await open(t))(url,320);
  await click(page,'Run demo agent');
  await visible(page,'Ready for review');
  await click(page,'Verify replay');
  await visible(page,'Replay verified');
  const requests = [];
  await page.route('**/api',async route => {
    const body = route.request().postDataJSON();
    if (body.op !== 'recording') return route.continue();
    requests.push(body);
    if (requests.length === 1) return route.abort('failed');
    await route.continue();
  });
  const files = [];
  page.on('download',file => files.push(file));
  await click(page,'Download recording');
  await visible(page,'The room did not respond. Check your connection.');
  assert.equal(files.length,0);
  const completed = page.waitForEvent('download');
  await click(page,'Download recording');
  await completed;
  assert.equal(files.length,1);
  assert.deepEqual(requests[0],requests[1]);
  await fits(page);
});

test('independent agent and reviewer preserve edits, guard against stale fields and exchange feedback',async t => {
  const {url} = await start(t);
  const launch = await open(t);
  const human = await launch(url);
  const agent = await launch(url+'?as=agent',390);
  await visible(agent,'Draft an update for support');
  const message = agent.getByLabel('Message',{exact:true});
  const minutes = agent.getByLabel('Next update in minutes');
  const count = agent.getByLabel('Customer accounts',{exact:true});
  assert.equal(await count.inputValue(),'2');
  await message.fill('CSV export failed. <b>Checking</b>.');
  await click(agent,'Preview impact');
  await visible(agent,'Preview impact · Step 0');
  assert.match(await agent.locator('dialog .changes').textContent(),/Accounts reported.*2Updates sent.*1/);
  assert.match(await agent.locator('dialog pre').textContent(),/CSV export failed. <b>Checking/);
  assert.equal(await agent.locator('dialog pre b').count(),0);
  assert.equal(await human.locator('.step').textContent(),'Step 00');
  await fits(agent);
  await audit(agent);
  await click(agent,'Close');
  assert.equal(await message.inputValue(),'CSV export failed. <b>Checking</b>.');
  await minutes.fill('40');
  await click(agent,'Preview impact');
  await agent.locator('form .entry-error:not(:empty)').first().waitFor();
  assert.match(await agent.locator('#screen form').textContent(),/5 to 15/);
  await click(agent,'Request approval');
  await agent.locator('form .entry-error:not(:empty)').first().waitFor();
  assert.match(await agent.locator('#screen form').textContent(),/5 to 15/);
  await minutes.fill('15');
  await human.locator('.choice').filter({hasText:'Receive a late batch'}).click();
  await click(agent,'Review changes');
  await visible(agent,'Orbit Supply');
  assert.equal(await count.inputValue(),'3');
  assert.equal(await minutes.inputValue(),'15');
  assert.equal(await message.inputValue(),'CSV export failed. <b>Checking</b>.');
  await message.press('Control+Enter');
  await visible(human,'Ready for review');
  assert.equal(await human.locator('.fields b').count(),0);
  assert.equal(await agent.locator('.actions').count(),0);
  await click(agent,'Preview impact');
  await visible(agent,'Preview impact · Step 2');
  assert.match(await agent.locator('dialog').textContent(),/would replace draft #2/);
  await click(agent,'Close');
  assert.equal(await agent.locator('.step').textContent(),'Step 02');
  await click(human,'Return draft');
  await human.locator('#answer').fill('Please specify the customer count.');
  await click(human.locator('dialog'),'Return draft');
  await visible(agent,'Please specify the customer count.');
  await fits(agent);
  await audit(agent);
  await click(agent,'Request approval');
  await visible(human,'Ready for review');
  await click(human,'Approve');
  await visible(agent,'Support has the update');
});

test('the browser can recover an acknowledged write whose HTTP response never arrived',async t => {
  const {url} = await start(t);
  const launch = await open(t);
  const page = await launch(url);
  const seen = [];
  await page.route('**/api',async route => {
    const input = route.request().postDataJSON();
    if (input.op !== 'change') return route.continue();
    seen.push(input.id);
    if (seen.length > 2) return route.continue();
    // Commit on the real server, then drop the response at the client.
    assert.equal((await route.fetch()).status(),200);
    await route.abort('failed');
  });
  await click(page,'Run demo agent');
  await click(page,'Recover receipt');
  await visible(page,'Ready for review');
  assert.equal(seen.length,3);
  assert.equal(new Set(seen).size,1);
  assert.equal(await page.locator('.step').textContent(),'Step 01');
});

test('keyed observer has no write controls, key or hidden evidence in the document or URL',async t => {
  const keys = members();
  const {url} = await start(t,{keys});
  const launch = await open(t);
  const page = await launch(url,320);
  await visible(page,'Join a shared room');
  await page.getByLabel('Participant key').fill('wrong');
  await click(page,'Join room');
  await visible(page,'A valid session credential is required.');
  const observer = keys.at(-1);
  await page.getByLabel('Participant key').fill(observer.key);
  await click(page,'Join room');
  await visible(page,'Viewer · observer');
  assert.equal(await page.locator('.choice,#screen form,.demo,.fork,.actions').count(),0);
  assert.ok(!page.url().includes(observer.key));
  assert.ok(!(await page.content()).includes(observer.key));
  assert.equal(await page.locator('#key').inputValue(),'');
  await fits(page);
  await click(page,'Sign out');
  assert.equal(await page.getByText('Exports are failing').count(),0);
  await page.reload();
  await visible(page,'Join a shared room');
});

test('two identically labelled forms retain only edits for the same record', async t => {
  const {url} = await start(t,{app:'src/templates/inbox.shr'});
  const launch = await open(t);
  const agent = await launch(url+'?as=agent',375);
  const lead = await launch(url,1220);
  const team = page => page.getByLabel('Team',{exact:true});
  const urgent = page => page.getByLabel('Urgent',{exact:true});
  await visible(agent,'Ticket #43');
  await fits(agent);
  await audit(agent);
  await click(lead,'View Shrapnel');
  await click(lead,'Drills');
  assert.match(await lead.locator('.source').textContent(),/drill "A teammate/);
  await click(lead,'Page');
  assert.match(await lead.locator('.source').textContent(),/^page "Triage":/);
  await click(lead,'Close');
  assert.equal(await urgent(agent).first().inputValue(),'false');
  assert.equal(await urgent(agent).last().inputValue(),'true');
  await click(agent,'Assign ticket');
  await visible(agent,'Choose a listed option for “Team”.');
  assert.equal(await team(agent).first().getAttribute('aria-invalid'),'true');
  await team(agent).last().selectOption('Identity');
  await team(agent).first().selectOption('Payments');
  // The first form goes away. An index or shared label would put Payments
  // on the second ticket, losing the independent Identity draft.
  await team(lead).first().selectOption('Payments');
  await click(lead,'Assign ticket');
  await click(agent,'Review changes');
  await visible(agent,'Assigned to Payments');
  assert.equal(await team(agent).count(),1);
  assert.equal(await team(agent).inputValue(),'Identity');
  assert.equal(await urgent(agent).inputValue(),'true');
  await urgent(agent).selectOption('false');
  await click(agent,'Assign ticket');
  await agent.locator('form .entry-error:not(:empty)').first().waitFor();
  assert.match(await agent.locator('#screen form').textContent(),/ten or more customers/);
  await urgent(agent).selectOption('true');
  await click(agent,'Assign ticket');
  await visible(lead,'Ready for review');
  assert.match(await lead.locator('#reviews').textContent(),/#43 · 27 affected/);
  assert.match(await lead.locator('.fields').textContent(),/TeamIdentityUrgentYes/);
  await click(lead,'Approve');
  await visible(lead,'All tickets assigned');
  await audit(lead);
  await lead.goto(url+'?at=0');
  await visible(lead,'Read only');
  assert.ok(await team(lead).first().isDisabled());
  assert.ok(await urgent(lead).last().isDisabled());
});
