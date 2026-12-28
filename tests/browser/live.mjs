import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdtemp,readFile,rm,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {dirname,join} from 'node:path';
import {chromium, firefox, webkit} from 'playwright-core';
import axe from 'axe-core';
import {bin,browsers,daysOff,drill,root,start,members,send} from '../host.mjs';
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

for (const [name,engine] of browsers({chromium,firefox,webkit})) {
  test(name+' · after the first page only what changed comes, and all of it again from a host that forgot',async t => {
    const {url,db,close} = await start(t);
    const launch = await open(t,engine);
    const page = await launch(url);
    await visible(page,'Fire Drill');
    const answered = () => page.waitForResponse(async response => response.url() === url+'/api' &&
      response.request().postDataJSON().op === 'view' && !(await response.json()).unchanged).then(response => response.json());
    // As somebody sees it who opens the page now.
    const alike = async () => {
      const other = await launch(url);
      const [a,b] = await Promise.all([page,other].map(async page => {
        await page.waitForFunction(() => document.querySelector('#screen').children.length);
        return page.locator('#screen').innerText();
      }));
      assert.equal(a,b);
      await other.close();
    };
    const late = {op:'change',room:'main',at:0,id:'late',action:{kind:'choose',choice:'late_batch'}};
    const [first] = await Promise.all([answered(),send(url,'Demo teammate',late)]);
    assert.ok(first.change && !first.view);
    await alike();
    await close();
    const again = await start(t,{db,restart:true,port:Number(new URL(url).port)});
    const [second] = await Promise.all([answered(),send(url,'Demo agent',{op:'propose',at:1,choice:1,
      fields:{customers:3,minutes:10,message:'Looking into CSV exports.'}})]);
    assert.ok(second.view && !second.change);
    await visible(page,'Ready for review');
    await alike();
    await again.close();
  });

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

test('verifying a room where nothing happened yet says so and no more',async t => {
  const {url} = await start(t);
  const page = await (await open(t))(url,800);
  await click(page,'Verify replay');
  await visible(page,'Replay verified');
  assert.equal(await page.locator('#dialog-body > .text').textContent(),'0 events replayed across 1 room.');
  assert.doesNotMatch(await page.locator('dialog').textContent(),/undefined/);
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
  await visible(page,'There is no answer. Check your connection.');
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
  await click(page,'Try again');
  await visible(page,'Ready for review');
  assert.equal(seen.length,3);
  assert.equal(new Set(seen).size,1);
  assert.equal(await page.locator('.step').textContent(),'Step 01');
});

test('what an action says stays on the page of whoever did it, until they go on',async t => {
  const {url} = await start(t,{app:'tests/fixtures/repairs/repairs.shr'});
  const launch = await open(t,webkit);
  const lead = await launch(url,390);
  const maya = await launch(url+'?as=teammate',1100);
  const said = page => page.locator('#said p').allTextContents();
  const status = page => page.locator('#said p').first();
  const takeIn = async (page,item,today) => {
    await page.getByLabel('What',{exact:true}).fill(item);
    await page.getByLabel('Whose').fill('Ana');
    await page.getByLabel('Today').selectOption(today);
    await click(page,'Take in');
  };
  await takeIn(lead,'<b>bike</b>','true');
  await status(lead).waitFor();
  assert.deepEqual(await said(lead),['That is € 10.00 more, for today.','Write 1 on the <b>bike</b>.']);
  await audit(lead);
  await fits(lead);
  // It never covers the end of the page.
  await lead.evaluate(() => window.scrollTo(0,document.documentElement.scrollHeight));
  const [end,top] = await lead.evaluate(() => [document.querySelector('footer').getBoundingClientRect().bottom,
    document.querySelector('#notices').getBoundingClientRect().top]);
  assert.ok(end <= top,end+' under '+top);

  // Somebody else sees the bike and hears nothing. What they do leaves it here.
  await visible(maya,'<b>bike</b> · Ana');
  assert.deepEqual(await said(maya),[]);
  await maya.getByLabel('Work',{exact:true}).fill('Chain');
  await maya.getByLabel('Price').fill('24.50');
  await click(maya,'Add work 1');
  await status(maya).waitFor();
  assert.deepEqual(await said(maya),['That makes € 34.50.']);
  await visible(lead,'Chain');
  assert.equal((await said(lead)).length,2);

  // What they typed elsewhere is still there for everybody to see.
  await lead.getByLabel('What',{exact:true}).fill('kettle');
  await lead.getByLabel('Work',{exact:true}).fill('Tyre');
  await lead.getByLabel('Price').fill('5');
  await click(lead,'Add work 1');
  await lead.locator('#said').getByText('That makes € 39.50.').waitFor();
  assert.deepEqual(await said(lead),['That makes € 39.50.']);
  await click(lead,'Close message');
  assert.deepEqual(await said(lead),[]);
  assert.equal(await lead.evaluate(() => document.activeElement.id),'content');
  assert.equal(await lead.getByLabel('What',{exact:true}).inputValue(),'kettle');

  // A rule says no, and the last sentence is gone.
  await lead.getByLabel('Work',{exact:true}).fill('Bell');
  await lead.getByLabel('Price').fill('1');
  await click(lead,'Add work 1');
  await status(lead).waitFor();
  await lead.getByLabel('Work',{exact:true}).fill('Gift');
  await lead.getByLabel('Price').fill('-1');
  await click(lead,'Add work 1');
  await lead.getByText('€ -1.00 is no price.').waitFor();
  assert.deepEqual(await said(lead),[]);
  await lead.getByLabel('Price').fill('2');
  await click(lead,'Add work 1');
  await status(lead).waitFor();

  // An earlier step is another page.
  assert.deepEqual(await said(maya),['That makes € 34.50.']);
  await maya.locator('#history button').last().click();
  await visible(maya,'Read only');
  assert.deepEqual(await said(maya),[]);
});

test('what an action said is gone for the next participant in a demo',async t => {
  const {url} = await start(t,{app:'tests/fixtures/repairs/repairs.shr'});
  const page = await (await open(t))(url);
  await page.getByLabel('What',{exact:true}).fill('bike');
  await page.getByLabel('Whose').fill('Ana');
  await page.getByLabel('Today').selectOption('false');
  await click(page,'Take in');
  await page.locator('#said').getByText('Write 1 on the bike.').waitFor();
  assert.match(await page.locator('#announce').textContent(),/bike/);
  await page.getByLabel('Demo participant').selectOption('observer');
  await page.getByRole('button',{name:'Take in',exact:true}).waitFor({state:'detached'});
  assert.equal(await page.locator('#said p').count(),0);
  assert.doesNotMatch(await page.locator('#announce').textContent(),/bike/);
});

test('a lost answer and a draft bring what was said to the right person',async t => {
  const {url} = await start(t,{app:'tests/fixtures/repairs/repairs.shr'});
  const launch = await open(t);
  const lead = await launch(url);
  const said = async (page,text) => {
    await page.locator('#said p').filter({hasText:text}).waitFor();
    assert.equal(await page.locator('#said p').count(),1);
  };
  let lost = 0;
  await lead.route('**/api',async route => {
    if (route.request().postDataJSON().op !== 'change' || ++lost > 2) return route.continue();
    assert.equal((await route.fetch()).status(),200);
    await route.abort('failed');
  });
  await lead.getByLabel('What',{exact:true}).fill('bike');
  await lead.getByLabel('Whose').fill('Ana');
  await lead.getByLabel('Today').selectOption('false');
  await click(lead,'Take in');
  await click(lead,'Try again');
  await said(lead,'Write 1 on the bike.');
  await lead.getByRole('button',{name:/^Finish/}).click();
  await said(lead,'Tell Ana that the bike is ready.');
  await lead.getByRole('button',{name:/^Collect/}).click();
  await said(lead,'Ana pays € 0.00.');

  const agent = await launch(url+'?as=agent');
  await click(agent,'Clear');
  await visible(lead,'Ready for review');
  assert.equal(await agent.locator('#said p').count(),0);
  await click(lead,'Approve');
  await said(lead,'The bike of Ana is gone from the list.');
  assert.equal(await agent.locator('#said p').count(),0);
});

test('keyed observer has no write controls, key or hidden evidence in the document or URL',async t => {
  const keys = members();
  const {url} = await start(t,{keys,extra:['--rooms']});
  const launch = await open(t);
  const page = await launch(url,320);
  await visible(page,'Open the link that you got, or enter your key here. This device remembers it until you sign out.');
  await page.getByLabel('Your key').fill('wrong');
  await click(page,'Sign in');
  await visible(page,'That isn’t a whole key. Copy all of it, or open the link that you got.');
  await page.getByLabel('Your key').fill('0'.repeat(64));
  await click(page,'Sign in');
  await visible(page,'This key doesn’t work any more. Ask for a new link.');
  const observer = keys.at(-1);
  await page.getByLabel('Your key').fill(observer.key);
  await click(page,'Sign in');
  await visible(page,'Viewer · observer');
  assert.equal(await page.locator('.choice,#screen form,.demo,.fork,.actions').count(),0);
  assert.ok(!page.url().includes(observer.key));
  assert.ok(!(await page.content()).includes(observer.key));
  assert.equal(await page.locator('#key').inputValue(),'');
  await fits(page);
  await click(page,'Sign out');
  assert.equal(await page.getByText('Exports are failing').count(),0);
  await page.reload();
  await page.getByLabel('Your key').waitFor();
});

test('pressing a button keeps what you typed in another form, and only the form you send starts over',async t => {
  const {url} = await start(t,{app:'examples/tab/tab.shr'});
  const page = await (await open(t))(url);
  const field = name => page.getByLabel(name,{exact:true});
  const typed = async () => [await field('What was it for?').inputValue(),await field('Dollars').inputValue()];
  await field('What was it for?').fill('Rent for May');
  await field('Dollars').fill('900');
  await field('Name').fill('Priya');
  await click(page,'Add a person');
  await page.getByRole('button',{name:'Priya is away'}).waitFor();
  assert.equal(await field('Name').inputValue(),'');
  assert.deepEqual(await typed(),['Rent for May','900']);
  await click(page,'Priya is away');
  await page.getByRole('button',{name:'Priya is back'}).waitFor();
  assert.deepEqual(await typed(),['Rent for May','900']);
  // They see that. Nobody has to tell them.
  assert.equal(await page.locator('#said').textContent(),'');
  // A copy of the room has its own page, and their text would be gone. The
  // question is part of the page: a packaged app on a Mac has no confirm().
  page.on('dialog',() => assert.fail('Asked outside the page'));
  await click(page,'Fork room');
  await visible(page,'Leave without saving?');
  assert.equal(await page.evaluate(() => document.activeElement.textContent),'Keep editing');
  await page.keyboard.press('Escape');
  assert.deepEqual(await typed(),['Rent for May','900']);
  await click(page,'Fork room');
  await click(page,'Keep editing');
  assert.deepEqual(await typed(),['Rent for May','900']);

  // The form that was sent starts over, also after a reply that never arrived.
  let tries = 0;
  await page.route('**/api',async route => {
    if (route.request().postDataJSON().op !== 'change' || tries > 1) return route.continue();
    tries += 1;
    assert.equal((await route.fetch()).status(),200);
    await route.abort('failed');
  });
  await field('Name').fill('Tom');
  await click(page,'Add a bill');
  await page.getByRole('button',{name:'Try again'}).waitFor();
  await field('Dollars').fill('9000');
  await click(page,'Try again');
  await page.getByRole('button',{name:'Split Rent for May'}).waitFor();
  assert.deepEqual(await typed(),['','']);
  assert.equal(await field('Name').inputValue(),'Tom');
  assert.equal(await page.locator('.step').textContent(),'Step 03');
});

for (const [name,engine] of browsers({chromium,firefox,webkit})) {
  test(name+' · somebody can type on while an earlier change is being saved',async t => {
    const {url} = await start(t,{app:'examples/tab/tab.shr'});
    const page = await (await open(t,engine))(url);
    const field = name => page.getByLabel(name,{exact:true});
    const step = async number => {
      await page.waitForFunction(text => document.querySelector('.step').textContent === text,'Step 0' + number);
    };
    // Hold each reply until they have typed something more.
    let arrive;
    await page.route('**/api',async route => {
      if (route.request().postDataJSON().op !== 'change') return route.continue();
      const response = await route.fetch();
      await new Promise(resolve => { arrive = resolve; });
      await route.fulfill({response});
    });
    const meanwhile = async (act,keys,number) => {
      arrive = undefined;
      await act();
      if (keys) await page.keyboard.type(keys);
      while (!arrive) await page.waitForTimeout(10);
      arrive();
      await step(number);
    };
    await field('Name').fill('Priya');
    await meanwhile(async () => {
      await click(page,'Add a person');
      await field('Dollars').click();
    },'91',1);
    // A digit that misses the field would press the first button instead.
    await page.keyboard.type('12');
    assert.equal(await field('Dollars').inputValue(),'9112');
    await field('What was it for?').fill('Rent');
    await field('What was it for?').evaluate(input => input.setSelectionRange(0,0));
    // Press it without moving the cursor.
    const away = page.getByRole('button',{name:'Priya is away'});
    await meanwhile(() => away.evaluate(button => button.click()),'May ',2);
    await page.keyboard.type('and June ');
    assert.equal(await field('What was it for?').inputValue(),'May and June Rent');

    // A minus sign alone is no number yet. It stays, so that -5 doesn't become 5.
    await field('What was it for?').fill('Refund');
    await meanwhile(async () => {
      await page.getByRole('button',{name:'Priya is back'}).evaluate(button => button.click());
      await field('Dollars').fill('');
      await field('Dollars').click();
    },'-',3);
    await page.keyboard.type('5');
    assert.equal(await field('Dollars').inputValue(),'-5');
    assert.equal(await field('What was it for?').inputValue(),'Refund');
    // Back in the form that is being saved, for the next bill.
    await field('Dollars').fill('900');
    await meanwhile(async () => {
      await click(page,'Add a bill');
      await field('What was it for?').click();
    },'',4);
    await page.keyboard.type('12 eggs');
    await page.waitForTimeout(300);
    await step(4);
  });

  test(name+' · a form that was sent is not sent again by the next key',async t => {
    const {url} = await start(t,{app:'examples/refunds/refunds.shr'});
    const launch = await open(t,engine);
    const [page,other] = [await launch(url),await launch(url+'?as=teammate')];
    const dollars = page => page.getByLabel('Dollars',{exact:true});
    const step = page => page.locator('.step').textContent();
    const suggested = await dollars(page).first().inputValue();
    assert.ok(Number(suggested) > 5);
    await dollars(page).first().fill('5');
    await page.keyboard.press('Enter');
    await page.waitForFunction(() => document.querySelector('.step').textContent === 'Step 01');
    // It suggests a value again. A second Enter would send that, and a digit
    // would press a button.
    await page.keyboard.press('Enter');
    await page.keyboard.type('12');
    await page.waitForTimeout(400);
    assert.equal(await step(page),'Step 01');

    // Somebody selects the next value to replace it while this one is saved.
    let arrive;
    await page.route('**/api',async route => {
      if (route.request().postDataJSON().op !== 'change') return route.continue();
      const response = await route.fetch();
      await new Promise(resolve => { arrive = resolve; });
      await route.fulfill({response});
    });
    await dollars(page).first().fill('3');
    await page.keyboard.press('Enter');
    await dollars(page).last().press('ControlOrMeta+a');
    const next = await dollars(page).last().inputValue();
    while (!arrive) await page.waitForTimeout(10);
    arrive();
    await page.waitForFunction(() => document.querySelector('.step').textContent === 'Step 02');
    await page.keyboard.type('6');
    assert.equal(await dollars(page).last().inputValue(),next);
    await page.unroute('**/api');

    // Somebody about to replace a value keeps their place when others act, and the
    // page shows what that was.
    await dollars(page).first().click();
    await dollars(page).first().press('ControlOrMeta+a');
    await dollars(other).last().fill('6');
    await dollars(other).last().press('Enter');
    await page.waitForFunction(() => document.querySelector('.step').textContent === 'Step 03');
    await page.keyboard.type('7');
    assert.equal(await dollars(page).first().inputValue(),'7');

    // Their form is still the same, so Enter sends it, and a second one is a slip.
    const refunds = await launch(url);
    await dollars(refunds).first().click();
    await dollars(other).last().fill('2');
    await dollars(other).last().press('Enter');
    await refunds.waitForFunction(() => document.querySelector('.step').textContent === 'Step 04');
    for (let i = 0; i < 2; i++) {
      await refunds.keyboard.press('Enter');
      await refunds.waitForFunction(() => document.querySelector('.step').textContent === 'Step 05');
    }
    await refunds.waitForTimeout(300);
    assert.equal(await step(refunds),'Step 05');
  });
}

test('an entry that an update made possible is saved once',async t => {
  const dir = await mkdtemp(join(tmpdir(),'shrapnel-finish-'));
  t.after(() => rm(dir,{recursive:true,force:true}));
  const source = await readFile(join(root,'examples/tab/tab.shr'),'utf8');
  const [insert,drills] = [/dollars: dollars, each: 0/,/^drill[^]*?(?=^page)/m];
  const app = join(dir,'tab.shr');
  const fixed = source.replace(drills,'');
  await writeFile(join(dir,'tab.seed.json'),'{"people":[],"bills":[]}');
  await writeFile(app,fixed.replace(insert,'dollars: dollars, each: dollars / bills.count()'));
  const db = join(dir,'room.sqlite');
  const before = await start(t,{app,db});
  const page = await (await open(t))(before.url);
  const field = name => page.getByLabel(name,{exact:true});
  const typed = async () => [await field('What was it for?').inputValue(),await field('Dollars').inputValue()];
  for (const [what,dollars] of [['Gas','40'],['Rent','900']]) {
    await field('What was it for?').fill(what);
    await field('Dollars').fill(dollars);
    await click(page,'Add a bill');
    const refused = page.locator('.entry-error',{hasText:'a mistake in the app'});
    await refused.waitFor();
    if (what === 'Gas') await refused.evaluate(node => { node.textContent = ''; });
  }
  assert.deepEqual(await typed(),['Rent','900']);
  await before.close();
  await writeFile(app,fixed);
  const upgrade = (...more) => JSON.parse(execFileSync(bin,['--app',app,'upgrade',db,'--by','Ana','--json',...more]));
  assert.ok(upgrade('--approve',upgrade().approve).applied);
  await start(t,{db,restart:true,port:Number(new URL(before.url).port)});
  const offer = page.locator('#unfinished');
  await offer.locator('p').waitFor({timeout:20000});
  assert.deepEqual(await typed(),['Rent','900']);
  // One line, where it moves nothing. What they entered is behind it.
  assert.equal(await offer.locator('p').textContent(),'“Add a bill · Rent, 900” and 1 more didn’t work earlier. Now they do.');
  await offer.getByRole('button',{name:'Show'}).click();
  await page.locator('.offer',{hasText:'Rent'}).getByRole('button',{name:'Do it now'}).click();
  await page.getByRole('button',{name:'Split Rent'}).waitFor();
  assert.deepEqual(await typed(),['','']);
  // The other one is still there, and it asks whether that was the same.
  await page.setViewportSize({width:320,height:700});
  assert.equal(await offer.locator('p').textContent(),'“Add a bill · Gas, 40” didn’t work earlier because of a mistake in the app. Now it does.');
  await fits(page);
  const top = async () => (await page.locator('#screen').boundingBox()).y;
  const place = await top();
  await offer.getByRole('button',{name:'Close message'}).click();
  assert.equal(await offer.textContent(),'');
  assert.equal(await top(),place);
  await page.reload();
  await offer.getByRole('button',{name:'Show'}).click();
  const more = page.locator('.offer',{hasText:'Gas'});
  await more.getByRole('button',{name:'Do this one too'}).waitFor();
  await fits(page);
  await more.getByRole('button',{name:'Don’t offer this again'}).click();
  await more.waitFor({state:'detached'});
  assert.equal(await page.locator('#dialog').evaluate(node => node.open),false);
  assert.equal(await offer.textContent(),'');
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

for (const [name,engine] of browsers({chromium,firefox,webkit})) {
  test(name + ' · a quick press still counts when a button that does the same comes or goes',async t => {
    const {url} = await start(t,{app:'tests/fixtures/pages/months.shr'});
    const browser = await engine.launch();
    t.after(() => browser.close());
    const page = await browser.newPage();
    page.setDefaultTimeout(6000);
    await page.goto(url);
    // The second one while the first is being saved.
    const press = names => page.evaluate(names => names.forEach(name =>
      [...document.querySelectorAll('[data-choice]')].find(node => node.textContent.includes(name)).click()),names);
    const step = number => page.locator('.step').getByText('Step ' + number,{exact:true}).waitFor();
    await step('00');
    // The month before is this month. Then it isn't, and the next time it is again.
    await press(['Next month','This month']);
    await step('02');
    await press(['Next month','This month']);
    await step('04');
    const {body} = await send(url,'Demo lead',{op:'view',room:'main'});
    assert.deepEqual(body.history.map(({label}) => label),['Next month','This month','Next month','This month']);
  });
}

// Three people with keys of their own, each with a phone or a computer.
const counter = 'tests/fixtures/door/counter.shr';
async function shared(t, engine, options = {}, origin) {
  const keys = options.keys ?? members();
  const {url} = await start(t,{app:counter,...options,keys});
  const browser = await engine.launch(options.launch?.(url));
  t.after(() => browser.close());
  const errors = [];
  t.after(() => assert.deepEqual(errors,[]));
  const base = origin?.(url) ?? url;
  const device = async (settings = {}) => {
    const context = await browser.newContext({viewport:{width:1000,height:800},...settings});
    return async (path = '') => {
      const page = await context.newPage();
      page.setDefaultTimeout(6000);
      page.on('pageerror',error => errors.push(String(error)));
      await page.goto(base + path);
      return page;
    };
  };
  const as = async (number, settings) => {
    const page = await (await device(settings))('/#key=' + keys[number].key);
    await page.locator('#screen > *').first().waitFor();
    return page;
  };
  const view = async (number = 0) => (await send(url,'Bearer ' + keys[number].key,{op:'view',room:'main'})).body;
  return {keys,url,base,device,as,view};
}
const orders = page => page.locator('.metric .value').textContent();
const press = (page, name) => page.locator('#screen').getByRole('button',{name}).first().click();
const signedIn = (page, name) => page.locator('#who').getByText(name,{exact:true}).waitFor();

for (const [name,engine] of browsers({chromium,firefox,webkit})) {
  test(name + ' · a link signs somebody in, and Sign out forgets that everywhere',async t => {
    const {keys,url,device} = await shared(t,engine);
    const [lead,maya] = keys.map(({key}) => key);
    const open = await device();
    const page = await open('/#key=' + lead);
    await signedIn(page,'Lead');
    const stored = page => page.evaluate(() => [location.href,localStorage.getItem('key'),document.documentElement.outerHTML.includes(localStorage.getItem('key') ?? '?')]);
    assert.deepEqual(await stored(page),[url + '/',lead,false]);
    assert.equal(await page.title(),'Counter');
    // The key isn't in what the back button goes to, and a reload stays signed in.
    await page.reload();
    await signedIn(page,'Lead');
    await page.goto(url + '/?at=0');
    await page.getByRole('button',{name:'Order Steak'}).waitFor();
    const other = await open();
    await signedIn(other,'Lead');
    // A link of somebody else asks first, also in the address of an open page.
    const follow = key => other.evaluate(key => { location.hash = 'key=' + key; },key);
    await follow(maya);
    await other.getByText('You are signed in as Lead on this device.').waitFor();
    assert.equal(other.url(),url + '/');
    await click(other,'Stay Lead');
    await other.reload();
    await signedIn(other,'Lead');
    await follow(maya);
    await click(other,'Go on as Maya');
    await signedIn(other,'Maya');
    // The other tab is the same person on the same device.
    await signedIn(page,'Maya');
    // A message can cut a long link short, and that is what they copy.
    await follow(maya.slice(0,20) + '…');
    await visible(other,'That isn’t a whole link. You are still signed in as Maya.');
    await follow('0'.repeat(64));
    await visible(other,'That link doesn’t work any more. You are still signed in as Maya.');
    await click(other,'Sign out');
    for (const tab of [page,other]) {
      await tab.getByLabel('Your key').waitFor();
      assert.equal(await tab.getByText('Open orders').count(),0);
      assert.equal(await tab.evaluate(() => localStorage.length + document.cookie.length),0);
    }
    await page.goBack().catch(() => {});
    await page.goto(url);
    await page.getByLabel('Your key').waitFor();
    // They can also paste the whole link.
    await page.getByLabel('Your key').fill(url + '/#key=' + maya);
    await page.keyboard.press('Enter');
    await signedIn(page,'Maya');
  });

  test(name + ' · people see the page of the app, and nothing that is for its maker',async t => {
    const {as,keys,url} = await shared(t,engine);
    const lead = await as(0), maya = await as(1,{viewport:{width:320,height:700}}), agent = await as(2), viewer = await as(3);
    await maya.getByText('Prices').click();
    await maya.getByLabel('Price of Soup').fill('7.50');
    await click(maya,'Another price for Soup');
    await visible(maya,'Sent. It isn’t done until somebody else approves it.');
    await visible(lead,'Waits for you');
    await visible(lead,'Maya asks');
    await visible(maya,'It isn’t done until somebody else approves it.');
    await press(agent,'Order Steak');
    await lead.getByRole('button',{name:'Approve'}).nth(1).waitFor();
    await click(lead,'History');
    const words = page => page.evaluate(() => document.body.innerText);
    for (const page of [lead,maya,agent,viewer]) {
      assert.doesNotMatch(await words(page),/participant|reviewer|observer|\broom|\bdraft|\bstep\b|\bfork|verify|checkpoint|proposal|#\d|shrapnel/i);
      await fits(page);
      await audit(page);
    }
    // A copy that somebody makes over HTTP shows nobody a list of them.
    assert.equal((await send(url,'Bearer ' + keys[0].key,{op:'change',id:'copy',room:'main',at:0,action:{kind:'fork',name:'copy'}})).status,200);
    await lead.waitForTimeout(700);
    assert.equal(await lead.locator('#rooms').isVisible(),false);
    // Only who can approve it has something to do with it.
    assert.deepEqual([await viewer.locator('.review').count(),await maya.locator('.review').count(),await lead.locator('.review').count()],[0,2,2]);
    await lead.locator('.review',{hasText:'Soup'}).getByRole('button',{name:'Send back'}).click();
    await lead.getByLabel('What should be different?').fill('Seven is enough');
    await lead.getByRole('dialog').getByRole('button',{name:'Send back'}).click();
    await visible(maya,'Lead sent this back');
    await visible(maya,'Seven is enough');
    await lead.locator('.review',{hasText:'Steak'}).getByRole('button',{name:'Approve'}).click();
    await lead.waitForFunction(() => document.querySelector('.metric .value').textContent === '1');
    assert.match(await lead.locator('#history').innerText(),/Approved: Order Steak[^]*Sent back: Another price for Soup[^]*Seven is enough[^]*Asked: Order Steak[^]*Junior/);
    assert.equal(await viewer.getByRole('button',{name:'Undo'}).count(),0);
  });

  test(name + ' · people hear in their own words what became of something that waits',async t => {
    const {as} = await shared(t,engine);
    const lead = await as(0), maya = await as(1);
    const words = page => page.evaluate(() => document.body.innerText);
    // A form that is done folds away, also when what it asked for waits.
    const ask = async price => {
      await maya.getByText('Prices').click();
      await maya.getByLabel('Price of Soup').fill(price);
      await click(maya,'Another price for Soup');
    };
    await ask('7.50');
    const card = lead.locator('.review');
    await card.getByRole('button',{name:'Approve'}).waitFor();
    // The soup that it was about is another row now.
    await press(lead,'Order Soup');
    for (const [page,then] of [[lead,'Send it back, and Maya can ask again.'],[maya,'Look at the page of now, and ask again.']]) {
      await visible(page,'Something changed, so this can’t be approved any more');
      await visible(page,then);
      assert.doesNotMatch(await words(page),/proposal|record|dishes|#\d/);
    }
    assert.equal(await card.getByRole('button',{name:'Approve'}).isEnabled(),false);
    await ask('8.00');
    await visible(maya,'Sent. It takes the place of what you asked before, and isn’t done until somebody else approves it.');
    await lead.waitForFunction(() => document.querySelectorAll('.review').length === 1 && !document.querySelector('.review.stale'));
    // It is done now, and the page of whoever asked no longer says that it waits.
    await click(lead,'Approve');
    await visible(maya,'Lead approved this: Another price for Soup');
    assert.doesNotMatch(await words(maya),/isn’t done until/);
  });

  test(name + ' · whoever pressed on an older page gets it, as long as that is still there',async t => {
    const {as,view} = await shared(t,engine);
    const lead = await as(0), maya = await as(1);
    // Nothing new reaches Maya.
    let away = true;
    await maya.route('**/watch',route => route.abort());
    await maya.route('**/api',route => away && route.request().postDataJSON().since !== undefined ? route.abort() : route.continue());
    await maya.reload();
    await maya.getByRole('button',{name:'Order Steak'}).waitFor();
    for (const dish of ['Soup','Soup']) await press(lead,'Order ' + dish);
    await lead.waitForFunction(() => document.querySelector('.metric .value').textContent === '2');
    assert.equal(await orders(maya),'0');
    await press(maya,'Order Steak');
    await maya.waitForFunction(() => document.querySelector('.metric .value').textContent === '3');
    // The button said how many there were, and that is another number now.
    await press(lead,'Order Steak');
    await lead.waitForFunction(() => document.querySelector('.metric .value').textContent === '4');
    await press(maya,'Order Steak');
    await visible(maya,'This page changed in the meantime, so this wasn’t saved. Look at what is new, then try again.');
    assert.equal(await orders(maya),'4');
    assert.equal((await view()).at,4);
  });

  test(name + ' · the page goes along while somebody types',async t => {
    const {as} = await shared(t,engine);
    const lead = await as(0), maya = await as(1);
    const note = maya.getByLabel('Note',{exact:true}), state = () => note.evaluate(node =>
      [node.value,node.selectionStart,node.selectionEnd,node === document.activeElement,Math.round(node.getBoundingClientRect().top)]);
    await note.click();
    await maya.keyboard.type('The oven is hot');
    for (let i = 0; i < 3; i++) await maya.keyboard.press('Shift+ArrowLeft');
    const before = await state();
    assert.deepEqual(before.slice(0,4),['The oven is hot',12,15,true]);
    await press(lead,'Order Steak');
    await maya.getByRole('button',{name:'Steak is ready'}).waitFor();
    assert.equal(await orders(maya),'1');
    assert.deepEqual(await state(),before);
    await maya.keyboard.type('cold');
    // So does whoever goes through the page with the keyboard.
    // Their own press puts the cursor back in the first form, once it is saved.
    await lead.waitForFunction(() => document.querySelector('.metric .value').textContent === '1');
    await lead.getByRole('button',{name:'Sign out'}).focus();
    await press(maya,'Order Steak');
    await lead.waitForFunction(() => document.querySelector('.metric .value').textContent === '2');
    assert.equal(await lead.evaluate(() => document.activeElement.textContent),'Sign out');
    // What the form says about itself stays as well.
    await click(maya,'Leave a note');
    const missing = maya.locator('.entry-error:not(:empty)');
    await missing.waitFor();
    const says = await missing.textContent();
    await press(lead,'Order Soup');
    await maya.getByRole('button',{name:'Soup is ready'}).waitFor();
    assert.equal(await missing.textContent(),says);
    await maya.getByLabel('Your name').fill('Maya');
    await maya.keyboard.press('Enter');
    await visible(lead,'Maya: The oven is cold');
    // Only what they are typing in themselves needs another look.
    await maya.getByText('Prices').click();
    await maya.getByLabel('Price of Soup').fill('1234.50');
    lead.on('dialog',dialog => dialog.accept());
    await lead.getByRole('button',{name:'Sold out'}).nth(1).click();
    await visible(maya,'This page has changed. Your edits will be kept.');
    assert.equal(await maya.getByLabel('Price of Soup').inputValue(),'1234.50');
    await click(maya,'Review changes');
    await maya.locator('#lost').getByText('You typed “Price of Soup: 1234.50” in a form that is gone.').waitFor();
  });

  for (const hasTouch of [false,true]) {
    test(name + ' · quick taps on one button count each time, and never on something else · ' + (hasTouch ? 'a finger' : 'a mouse'),async t => {
      const {as,view} = await shared(t,engine);
      const page = await as(0,{hasTouch});
      const twice = async button => {
        const {x,y,width,height} = await button.boundingBox();
        const spot = [x + width / 2,y + height / 2];
        if (!hasTouch) await page.mouse.move(...spot);
        await page.waitForTimeout(700);
        for (const clickCount of [1,2]) {
          if (hasTouch) await page.touchscreen.tap(...spot);
          else {
            await page.mouse.down({clickCount});
            await page.mouse.up({clickCount});
          }
          await page.waitForTimeout(90);
        }
        await page.waitForTimeout(500);
      };
      const done = async () => (await view()).history.map(({kind,label}) => kind === 'undone' ? kind : label);
      await twice(page.getByRole('button',{name:'Order Steak'}));
      assert.deepEqual(await done(),['Order Steak','Order Steak']);
      // It is gone after the first one, and another one may be there.
      await twice(page.getByRole('button',{name:'Steak is ready'}));
      assert.deepEqual((await done()).slice(2),['Steak is ready']);
      // This takes something away, and the next dish comes in its place.
      await twice(page.getByRole('button',{name:'Sold out'}).first());
      assert.deepEqual((await done()).slice(3),['Sold out']);
      await twice(page.getByRole('button',{name:'Undo'}));
      assert.deepEqual((await done()).slice(4),['undone','undone']);
      assert.doesNotMatch(await page.locator('#said').innerText(),/did nothing|wasn’t done/);
    });
  }
}

test('an app that asks who is there has a page for each, and tells nobody what the others did',async t => {
  const {app,keys} = await daysOff(t,['Maya','Jo','Zoë van der Berg']);
  const {as} = await shared(t,chromium,{app,keys});
  const pages = [];
  for (const [at,{id}] of keys.entries()) {
    const page = await as(at,{viewport:{width:[1260,390,700][at],height:800}});
    await signedIn(page,id);
    await click(page,'History');
    pages.push(page);
  }
  const [maya,jo,zoe] = pages;
  await jo.getByLabel('Day',{exact:true}).fill('2027-08-03');
  await click(jo,'Ask for a day');
  await visible(jo,'3 August');
  await visible(maya,'3 August');
  const agree = maya.getByRole('button',{name:/^Agree/});
  await agree.waitFor();
  assert.equal(await jo.getByRole('button',{name:/^Agree/}).count(),0);
  assert.equal(await jo.getByRole('button',{name:/^Undo/}).count(),1);
  await agree.click();
  await visible(maya,'Maya agreed');
  await visible(jo,'Maya agreed');
  // Nobody can take that back, nor what came before it.
  for (const page of pages) assert.equal(await page.getByRole('button',{name:/^Undo/}).count(),0);
  // Something happened, and what that was is not for her.
  await zoe.locator('#history').getByText('Somebody else').first().waitFor();
  assert.doesNotMatch(await zoe.locator('body').innerText(),/\bJo\b|Maya|August|Agree/);
  assert.match(await jo.locator('#history').innerText(),/Ask for a day/);
  assert.doesNotMatch(await jo.locator('#history').innerText(),/Maya|Agree/);
  for (const page of pages) {
    await audit(page);
    await fits(page);
  }
});

test('where each has a page of their own, only whoever asked hears what became of it',async t => {
  const {as} = await shared(t,chromium,{app:'tests/fixtures/door/wishes.shr'});
  const lead = await as(0), maya = await as(1), viewer = await as(3);
  const ask = async what => {
    await maya.getByLabel('What',{exact:true}).fill(what);
    await click(maya,'Ask for it');
  };
  for (const page of [lead,maya,viewer]) await click(page,'History');
  await ask('A bell');
  await visible(lead,'Maya asks');
  await click(lead,'Send back');
  await lead.getByLabel('What should be different?').fill('Which one?');
  await lead.getByRole('dialog').getByRole('button',{name:'Send back'}).click();
  await visible(maya,'Lead sent this back');
  await ask('A brass bell');
  await lead.locator('.review').getByRole('button',{name:'Approve'}).click();
  await visible(maya,'Lead approved this: Ask for it');
  await visible(maya,'A brass bell');
  // Something was asked and answered, in the words for people.
  await viewer.locator('#history').getByText('Approved',{exact:true}).waitFor();
  const words = await viewer.evaluate(() => document.body.innerText);
  assert.match(words,/Approved[^]*Asked[^]*Sent back[^]*Asked/);
  assert.doesNotMatch(words,/Maya|Lead|bell|draft/i);
});

test('a network without HTTPS has links and live updates',async t => {
  // No key and no app data ever leaves this computer: the name goes to loopback.
  const {as,url} = await shared(t,chromium,{extra:['--lan=127.0.0.1','--host','kitchen.test'],
    launch:() => ({args:['--host-resolver-rules=MAP kitchen.test 127.0.0.1']})},url => url.replace('127.0.0.1','kitchen.test'));
  const lead = await as(0), maya = await as(1);
  assert.equal(await maya.evaluate(() => [location.hostname,isSecureContext,!!navigator.clipboard].join()),'kitchen.test,false,false');
  const reads = [];
  maya.on('request',request => { if (request.url().endsWith('/api')) reads.push(request.postDataJSON().op); });
  await maya.waitForTimeout(2500);
  assert.deepEqual(reads,[]);
  await press(lead,'Order Steak');
  await maya.getByRole('button',{name:'Steak is ready'}).waitFor();
  assert.deepEqual(reads,['view']);
  assert.ok(url.startsWith('http://127.0.0.1:'));
});

test('a member who left is signed out at once, and a new link brings them back',async t => {
  const dir = await mkdtemp(join(tmpdir(),'shrapnel-members-'));
  t.after(() => rm(dir,{recursive:true,force:true}));
  const list = join(dir,'members.json');
  const frag = (...args) => execFileSync(bin,['keys','--out',list,...args]);
  frag('Ana','Zoë van der Berg');
  const {url} = await start(t,{app:counter,list});
  const launch = await open(t,chromium);
  const link = async name => '/#key=' + JSON.parse(await readFile(list,'utf8')).find(({id}) => id === name).key;
  const page = await launch(url + await link('Zoë van der Berg'),390);
  await signedIn(page,'Zoë van der Berg');
  await fits(page);
  // A keypad has a key as well, and nothing to look at.
  frag('--add','--device','Keypad');
  await page.goto(url + await link('Keypad'));
  await visible(page,'That key is for a device, which has no page. You are still signed in as Zoë van der Berg.');
  // Letters without the dashes, as somebody types them from paper.
  const typed = (await link('Ana')).slice(6).replaceAll('0','o').replaceAll('1','l');
  frag('--remove','Zoë van der Berg');
  await visible(page,'This key doesn’t work any more. Ask for a new link.');
  assert.equal(await page.evaluate(() => localStorage.length),0);
  assert.doesNotMatch(await page.locator('body').innerHTML(),/Zoë|Steak/);
  await page.getByLabel('Your key').fill(typed.replaceAll('-',' ').toUpperCase());
  await page.keyboard.press('Enter');
  await signedIn(page,'Ana');
  await click(page,'Sign out');
  await page.getByLabel('Your key').fill((await link('Keypad')).slice(6));
  await page.keyboard.press('Enter');
  await visible(page,'This key is for a device, which has no page. Ask for a link of your own.');
  assert.equal(await page.evaluate(() => localStorage.length),0);
  frag('--add','Zoë van der Berg');
  await page.goto(url + await link('Zoë van der Berg'));
  await signedIn(page,'Zoë van der Berg');
  await click(page,'Sign out');
  // Somebody can have written keys of their own.
  const [words,signs] = ['Frog-Lamp-Moon-Tree-Cake-Ship-Bird','0123456789-0123456789-0123456789-+&#%'];
  await writeFile(list,JSON.stringify([{id:'Ana',role:'reviewer',key:words},{id:'Ben',role:'reviewer',key:signs}]));
  frag('--links',url);
  const own = (await readFile(join(dir,'members.links.txt'),'utf8')).match(/^http.*$/gm);
  for (const [who,key] of [['Ana',words],['Ben',own[1]],['Ben',signs]]) {
    await page.getByLabel('Your key').fill(key);
    await page.keyboard.press('Enter');
    await signedIn(page,who);
    await click(page,'Sign out');
  }
});

test('after an update of the app nobody has to call whoever runs it any more',async t => {
  const dir = await mkdtemp(join(tmpdir(),'shrapnel-update-'));
  t.after(() => rm(dir,{recursive:true,force:true}));
  const app = join(dir,'counter.shr'), db = join(dir,'team.sqlite'), keys = members();
  const source = await readFile(join(root,counter),'utf8');
  await writeFile(app,source.replace('"Sold out"','"No more"'));
  await writeFile(join(dir,'counter.seed.json'),await readFile(join(root,counter.replace('.shr','.seed.json')),'utf8'));
  const before = await start(t,{app:counter,db,keys});
  const page = await (await open(t))(before.url + '/#key=' + keys[0].key);
  await page.getByRole('button',{name:'Order Steak'}).waitFor();
  const upgrade = (...more) => JSON.parse(execFileSync(bin,['--app',app,'upgrade',db,'--by','Ana','--json',...more]));
  assert.ok(upgrade('--approve',upgrade().approve).applied);
  await press(page,'Order Steak');
  const told = page.locator('#error',{hasText:'Tell whoever runs it.'});
  await told.waitFor();
  await before.close();
  await start(t,{db,restart:true,keys,port:Number(new URL(before.url).port)});
  await page.getByRole('button',{name:'No more'}).first().waitFor({timeout:20000});
  assert.equal(await told.count(),0);
});

test('without an answer a link is kept for the next try',async t => {
  const {device,keys} = await shared(t,chromium);
  const context = await device(), page = await context();
  await page.getByLabel('Your key').waitFor();
  let away = true;
  await page.route('**/api',route => away ? route.abort() : route.continue());
  await page.evaluate(key => { location.hash = 'key=' + key; },keys[0].key);
  await visible(page,'There is no answer. Check your connection.');
  assert.doesNotMatch(page.url(),/key/);
  await click(page,'Try again');
  await visible(page,'There is no answer. Check your connection.');
  away = false;
  await page.reload();
  await signedIn(page,'Lead');
  // They can still see that it doesn't answer now.
  away = true;
  await page.route('**/watch',route => route.abort());
  await page.reload();
  await visible(page,'There is no answer. Check your connection.');
  away = false;
  await click(page,'Try again');
  await signedIn(page,'Lead');
  assert.equal(await page.locator('#error').innerText(),'');
});
