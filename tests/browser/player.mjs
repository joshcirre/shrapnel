// Drive the real distributable. There is no app test double, server or bundler.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {mkdtemp, readFile, rm, writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {fileURLToPath, pathToFileURL} from 'node:url';
import {join} from 'node:path';
import {execFileSync} from 'node:child_process';
import {chromium, firefox, webkit} from 'playwright-core';
import axe from 'axe-core';
import {playerFile} from '../web-fixtures.mjs';

const root = fileURLToPath(new URL('../../',import.meta.url));
const url = process.env.PLAYER_URL || pathToFileURL(playerFile()).href;
const isLocalFile = url.startsWith('file:');
const browsers = {chromium, firefox, webkit};

async function choice(page,title) {
  // Nothing is done to what only slid under a mouse that rests.
  await page.mouse.move(0,0);
  return page.locator('button.choice').filter({hasText:title}).click();
}

async function download(page,label,directory) {
  await page.locator('#share').click();
  const event = page.waitForEvent('download');
  await page.getByText(label, {exact:true}).click();
  const item = await event;
  const path = join(directory,item.suggestedFilename());
  await item.saveAs(path);
  return path;
}

async function accessible(page) {
  const issues = await page.evaluate(async () => {
    const report = await window.axe.run(document, {
      runOnly: {type:'tag',values:['wcag2a','wcag2aa','wcag21a','wcag21aa']}
    });
    return report.violations.map(v => [v.id,v.nodes.map(n => [n.target,n.failureSummary])]);
  });
  assert.deepEqual(issues,[]);
}

for (const engine of (process.env.BROWSERS || 'chromium,firefox,webkit').split(',')) {
  test(engine + ' · offline play, forks, comparison, cross-process and HTML handoff', {timeout:60000}, async t => {
    const tmp = await mkdtemp(join(tmpdir(),'shrapnel-test-'));
    t.after(() => rm(tmp,{force:true,recursive:true}));
    const browser = await browsers[engine].launch();
    t.after(() => browser.close());
    const issues = [];
    async function open(site) {
      const p = await browser.newPage({viewport:{width:1280,height:880}});
      if (engine === 'chromium') await p.addInitScript({content:axe.source});
      p.setDefaultTimeout(4000);
      p.on('pageerror',e => issues.push(e.message));
      p.on('request',req => {
        if (req.url().startsWith('http') && req.resourceType() !== 'document') issues.push(req.url());
      });
      if (site.startsWith('file:')) await p.context().setOffline(true);
      await p.goto(site);
      await p.locator('h1').waitFor();
      return p;
    }

    const page = await open(url);
    assert.equal(await page.locator('.choice').count(),3);
    assert.doesNotMatch(await page.locator('#screen').innerText(),/captured|Reconcile/);
    if (engine === 'chromium') await accessible(page);
    await page.keyboard.press('3');
    await page.getByText('Charged twice').waitFor();
    await choice(page,'Send both drafts');
    await page.getByText('One customer paid twice.').waitFor();
    if (engine === 'chromium') await accessible(page);
    await page.getByRole('button',{name:'Compare runs'}).click();
    assert.equal(await page.locator('.different').count(),3);
    assert.match(await page.locator('.results').innerText(),/Check receipts first/);
    if (engine === 'chromium') await accessible(page);
    await page.keyboard.press('Escape');
    await page.locator('.metric').filter({hasText:'Duplicate charges'}).click();
    await page.locator('.rewind').waitFor();
    await choice(page,'Check provider receipts');
    assert.match(await page.locator('.run-selector').innerText(),/02/);
    await page.getByText('Payment captured').waitFor();
    await choice(page,'Reconcile by operation ID');
    await choice(page,'Send unchanged drafts');
    await page.getByText('Both customers paid once.').waitFor();
    await page.getByRole('button',{name:'Compare runs'}).click();
    assert.equal(await page.locator('.comparison table th').nth(2).innerText(),'Run 01');
    await page.locator('#dismiss').click();

    // Rewind from a completed run. The export must contain exactly its prefix.
    await page.locator('.point').nth(1).click();
    const data = await download(page,'Export run data',tmp);
    const json = JSON.parse(await readFile(data,'utf8'));
    assert.deepEqual(json.steps,[{action:'receipts'}]);
    const copy = await download(page,'Save a playable copy',tmp);
    const received = await open(pathToFileURL(copy).href);
    assert.equal(await received.locator('.point').count(),2);
    assert.equal(await received.locator('.rewind').count(),0);
    await received.getByText('Payment captured').waitFor();
    assert.equal(await received.locator('.choice').count(),4);

    const agentRun = join(tmp,'agent.json');
    const native = JSON.parse(execFileSync(join(root,'target/debug/frag'),[
      '--app',join(root,'tests/fixtures/fire-drill/checkout.shr'),'play','--agent',
      '--from',data,'settle={"method":"Reconcile"}','deliver={"which":"Unchanged"}','--save',agentRun
    ]));
    assert.equal(native.metrics['Duplicate charges'],0);
    await received.locator('#file').setInputFiles(agentRun);
    await received.getByText('Both customers paid once.').waitFor();
    await received.locator('#file').setInputFiles({
      name:'invalid.json',mimeType:'application/json',buffer:Buffer.from(JSON.stringify({...json,fingerprint:'other'}))
    });
    await received.locator('#said').filter({hasText:'different workspace'}).waitFor();
    await received.getByText('Both customers paid once.').waitFor();
    if (!isLocalFile) {
      const hash = '#run=' + Buffer.from(JSON.stringify(json)).toString('base64');
      const linked = await open(url+hash);
      await linked.getByText('Payment captured').waitFor();
      assert.equal(await linked.locator('.point').count(),2);
      assert.equal(linked.url(),url);
    }

    await page.locator('#library').click();
    await page.locator('.menu-item').filter({hasText:'Release handoff'}).click();
    await choice(page,'Look up #418');
    await choice(page,'Report #418 as merged');
    await choice(page,'Look up #419');
    assert.match(await page.locator('#screen').innerText(),/503 Service/);
    await choice(page,'Flag #419 as unverified');
    await page.getByText('The team knows what to trust.').waitFor();
    await page.locator('#source').click();
    await page.getByRole('button',{name:'Agent',exact:true}).click();
    const visible = JSON.parse(await page.locator('.source').innerText());
    assert.equal(visible.run.steps.length,4);
    assert.deepEqual(visible.choices,[]);
    await page.keyboard.press('Escape');
    if ((await page.locator('#storage').innerText()).includes('Saved')) {
      await page.reload();
      await page.getByText('The team knows what to trust.').waitFor();
    }

    // The same form and bindings are produced for humans and text agents.
    await page.locator('.next-app').click();
    await choice(page,'Group failures by account');
    const accounts = page.getByLabel('Customer accounts affected');
    const minutes = page.getByLabel('Minutes until your next update');
    const message = page.getByLabel('Message to support');
    const post = page.getByRole('button',{name:'Post simulated update',exact:true});
    await post.click();
    assert.equal(await accounts.getAttribute('aria-invalid'),'true');
    assert.ok(await accounts.evaluate(el=>document.activeElement === el));
    await page.keyboard.press('2');
    assert.equal(await accounts.inputValue(),'2');
    assert.equal(await accounts.getAttribute('aria-invalid'),null);
    await minutes.fill('80');
    const note = "Two customers affected.\nKeep <script> and </script> as text. ✓";
    await message.fill(note);
    await minutes.press('Enter');
    await page.locator('.entry-error').filter({hasText:'between 1 and 60'}).waitFor();
    assert.equal(await message.inputValue(),note);
    assert.equal(await page.locator('.point').count(),2);
    if (engine === 'chromium') await accessible(page);
    await minutes.fill('20');
    await message.press('Control+Enter');
    await page.getByText('The team needs a different check-in time.').waitFor();
    assert.equal(await page.locator('.notice .text').innerText(),note);
    const withMessage = await download(page,'Save a playable copy',tmp);
    const readBack = await open(pathToFileURL(withMessage).href);
    assert.equal(await readBack.locator('.notice .text').innerText(),note);
    await page.locator('.metric').filter({hasText:'Missed window'}).click();
    assert.equal(await minutes.inputValue(),'20');
    assert.equal(await message.inputValue(),note);
    await minutes.fill('10');
    await post.click();
    await page.getByText('Your numbers match the evidence.').waitFor();
    assert.match(await page.locator('.run-selector').innerText(),/02/);
    await page.getByRole('button',{name:'Compare runs'}).click();
    assert.deepEqual(await page.locator('.changed-answer').allTextContents(),['10','20']);
    assert.equal(await page.locator('.submitted dd').nth(2).textContent(),note);
    if (engine === 'chromium') await accessible(page);
    await page.keyboard.press('Escape');

    // Use fresh browser storage on phone widths.
    const mobile = await open(url);
    for (const width of [320,360,390,768,801,1024]) {
      await mobile.setViewportSize({width,height:760});
      const overflow = await mobile.evaluate(() => document.body.scrollWidth > innerWidth);
      assert.equal(overflow,false,'overflow at '+width);
    }
    await mobile.setViewportSize({width:390,height:800});
    await mobile.locator('.jump-choices').click();
    assert.ok(await mobile.locator('.choice').first().evaluate(e => e.getBoundingClientRect().bottom < innerHeight));
    await choice(mobile,'Inspect the retry queue');
    await mobile.locator('.mobile-trail').click();
    await mobile.locator('.menu-item').filter({hasText:'Checkpoint 0'}).click();
    assert.equal(await mobile.locator('.choice').count(),3);
    await mobile.locator('#library').click();
    await mobile.locator('.menu-item').filter({hasText:'Impact report'}).click();
    await choice(mobile,'Draft from the alert');
    await mobile.locator('.jump-choices').click();
    assert.ok(await mobile.locator('.entry input').first().evaluate(e => e.getBoundingClientRect().bottom < innerHeight));
    assert.ok(await mobile.locator('.entry textarea').evaluate(e => parseFloat(getComputedStyle(e).fontSize) >= 16));
    assert.equal(await mobile.evaluate(()=>document.body.scrollWidth > innerWidth),false);
    assert.deepEqual(issues,[]);
  });
}

test('a standalone queue renders enum and boolean controls offline and reopens the exact choices',async t => {
  const tmp = await mkdtemp(join(tmpdir(),'shrapnel-typed-'));
  t.after(() => rm(tmp,{force:true,recursive:true}));
  const raw = await readFile(playerFile(),'utf8');
  const wasm = join(tmp,'offline.wasm');
  const path = join(tmp,'triage.html');
  const bytes = Buffer.from(raw.split('id="runtime">')[1].split('</script>')[0],'base64');
  await writeFile(wasm,bytes);
  execFileSync(join(root,'target/debug/frag'),['--app','src/templates/inbox.shr','pack','--wasm',wasm,'--out',path],{cwd:root});
  const browser = await chromium.launch();
  t.after(() => browser.close());
  const page = await browser.newPage({viewport:{width:375,height:860}});
  await page.addInitScript({content:axe.source});
  page.setDefaultTimeout(5000);
  await page.context().setOffline(true);
  await page.goto(pathToFileURL(path).href);
  const team = page.getByLabel('Team',{exact:true}).first();
  const urgent = page.getByLabel('Urgent',{exact:true}).first();
  const assign = page.getByRole('button',{name:'Assign ticket',exact:true}).first();
  assert.equal(await urgent.inputValue(),'false');
  await page.locator('#source').click();
  assert.match(await page.locator('.source').textContent(),/^page "Triage":/);
  await page.getByRole('button',{name:'Program',exact:true}).click();
  assert.ok((await page.locator('.source .keyword').allTextContents()).includes('spark'));
  assert.match(await page.locator('dialog[open]').textContent(),/frag --app Triage.shr play/);
  await page.keyboard.press('Escape');
  await accessible(page);
  await team.selectOption('Payments');
  await assign.click();
  await page.getByText('Assigned to Payments').waitFor();
  assert.equal(await urgent.inputValue(),'true');
  await team.selectOption('Identity');
  await assign.click();
  await page.getByRole('heading',{name:'All tickets assigned',exact:true}).waitFor();
  await page.locator('.mobile-trail').click();
  await page.locator('.menu-item').filter({hasText:'Checkpoint 0'}).click();
  assert.equal(await team.inputValue(),'Payments');
  assert.equal(await urgent.inputValue(),'false');
});

async function standalone(t, app) {
  const tmp = await mkdtemp(join(tmpdir(),'shrapnel-typed-'));
  t.after(() => rm(tmp,{force:true,recursive:true}));
  const raw = await readFile(playerFile(),'utf8');
  const [wasm,path] = [join(tmp,'offline.wasm'),join(tmp,'app.html')];
  await writeFile(wasm,Buffer.from(raw.split('id="runtime">')[1].split('</script>')[0],'base64'));
  execFileSync(join(root,'target/debug/frag'),['--app',app,'pack','--wasm',wasm,'--out',path],{cwd:root});
  const browser = await chromium.launch();
  t.after(() => browser.close());
  const page = await browser.newPage();
  page.setDefaultTimeout(5000);
  await page.goto(pathToFileURL(path).href);
  return page;
}

test('a standalone page shows what a step says until the next one',async t => {
  const page = await standalone(t,'tests/fixtures/repairs/talk.shr');
  const said = () => page.locator('#said p').allTextContents();
  const add = async name => {
    await page.getByLabel('Name').fill(name);
    await page.getByRole('button',{name:'Add',exact:true}).click();
    await page.locator('#said p').filter({hasText:'Hello ' + name}).waitFor();
  };
  await add('Ana');
  assert.deepEqual(await said(),['Hello Ana.','Ana']);
  assert.equal(await page.getByRole('status').filter({hasText:'Hello'}).count(),1);
  await page.evaluate(axe.source);
  await accessible(page);
  await add('Bo');
  assert.deepEqual(await said(),['Hello Ana.','Hello Bo.','Bo']);
  // Going back is no step, and neither is opening the page again.
  await page.getByRole('button',{name:'Rewind one checkpoint'}).click();
  assert.deepEqual(await said(),[]);
  await add('Cy');
  await page.reload();
  await page.locator('.metric').waitFor();
  assert.deepEqual(await said(),[]);
});

test('a standalone page makes the file of the step that is shown',async t => {
  const page = await standalone(t,'tests/fixtures/pages/payments.shr');
  const take = async label => {
    const [file] = await Promise.all([page.waitForEvent('download'),page.getByRole('button',{name:label,exact:true}).click()]);
    return [file.suggestedFilename(),await readFile(await file.path(),'utf8')];
  };
  const [name,before] = await take('2026 for your accountant');
  assert.equal(name,'payments-2026.csv');
  assert.ok(before.startsWith('\ufeffDay,Name,Amount\r\n2026-01-03,BAKKER JANSEN,-4.39\r\n'),before);
  await page.locator('.copy',{hasText:'Downloaded'}).waitFor();
  for (const [field,value] of [['Day','2026-05-01'],['Name','Free'],['Amount','0']]) await page.getByLabel(field).fill(value);
  await page.getByRole('button',{name:'Add',exact:true}).click();
  await page.getByRole('button',{name:'Free',exact:true}).click();
  await page.locator('#said').getByText('Division by zero').waitFor();
  assert.ok((await take('2026 for your accountant'))[1].includes('\r\n2026-05-01,Free,0.00\r\n'));
  await page.getByRole('button',{name:'Rewind one checkpoint'}).click();
  assert.deepEqual(await take('2026 for your accountant'),[name,before]);
});

test('a button in a standalone page keeps what you typed in another form',async t => {
  const page = await standalone(t,'examples/tab/tab.shr');
  const field = name => page.getByLabel(name,{exact:true});
  const typed = async () => [await field('What was it for?').inputValue(),await field('Dollars').inputValue()];
  const press = name => page.getByRole('button',{name,exact:true}).click();
  await field('Name').fill('Priya');
  await field('What was it for?').fill('Rent');
  await field('Dollars').fill('900');
  await press('Add a person');
  await press('Priya is away');
  await page.getByRole('button',{name:'Priya is back'}).waitFor();
  assert.equal(await field('Name').inputValue(),'');
  assert.deepEqual(await typed(),['Rent','900']);
  await press('Add a bill');
  await page.getByRole('button',{name:'Split Rent'}).waitFor();
  assert.deepEqual(await typed(),['','']);
  // Going back fills the form with the earlier answers. They belong together.
  await press('Rewind one checkpoint');
  assert.deepEqual(await typed(),['Rent','900']);
  await field('Dollars').fill('950');
  await press('Priya is back');
  await page.getByRole('button',{name:'Priya is away',exact:true}).waitFor();
  assert.deepEqual(await typed(),['Rent','950']);
  assert.match(await page.locator('#said').textContent(),/^Forked at checkpoint 2 · Run 02$/);
});

test('a standalone page says which of two buttons that do the same somebody pressed',async t => {
  const page = await standalone(t,'tests/fixtures/pages/months.shr');
  await page.getByRole('button',{name:'This month'}).click();
  await page.getByRole('heading',{name:'Month 6',exact:true}).waitFor();
  const steps = () => page.locator('.point').allTextContents();
  assert.deepEqual(await steps(),['Start','This month']);
  await page.reload();
  await page.locator('.point').last().waitFor();
  assert.deepEqual(await steps(),['Start','This month']);
});
