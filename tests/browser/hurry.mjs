// Somebody in a hurry: the keyboard only, a phone, several notices at once, a
// connection that breaks and another person on the same page.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {chromium,firefox,webkit} from 'playwright-core';
import axe from 'axe-core';
import {readFile} from 'node:fs/promises';
import {join} from 'node:path';
import {pathToFileURL} from 'node:url';
import {answerTo,browsers,members,root,send,start} from '../host.mjs';
import {deskFile,roomsFile} from '../web-fixtures.mjs';

const app = 'tests/fixtures/pages/desk.shr';
const engines = browsers({chromium,firefox,webkit});
const phone = {viewport:{width:390,height:700},hasTouch:true};

async function open(t, engine, options = {}, program = app) {
  const {url} = await start(t,{app:program});
  const browser = await engine.launch();
  t.after(() => browser.close());
  const page = await browser.newPage({viewport:{width:1100,height:800},...options});
  const errors = [];
  t.after(() => assert.deepEqual(errors,[]));
  page.setDefaultTimeout(6000);
  page.on('pageerror',error => errors.push(String(error)));
  await page.goto(url);
  await page.locator('#screen > *').first().waitFor();
  return {page,url};
}
const entry = page => page.getByRole('form',{name:'Add a job'});
async function add(page, what, amount = '12.50') {
  await entry(page).getByLabel('Client').selectOption({label:'Anna'});
  await entry(page).getByLabel('What').fill(what);
  await entry(page).getByLabel('Amount').fill(amount);
  await entry(page).getByLabel('Amount').press('Enter');
}
// Somebody else does that.
async function payToo(url, what) {
  const {body} = await send(url,'Demo teammate',{op:'view',room:'main'});
  const {number} = body.choices.find(({action,detail}) => action === 'pay' && detail === what);
  const {status} = await send(url,'Demo teammate',{op:'change',id:'other-' + body.at,room:'main',at:body.at,action:{kind:'choose',choice:number}});
  assert.equal(status,200);
}
// Somebody else gives it another name.
async function rename(url, from, to) {
  const {body} = await send(url,'Demo teammate',{op:'view',room:'main'});
  const {number} = body.choices.find(({label}) => label === 'Save ' + from);
  const {status} = await send(url,'Demo teammate',{op:'change',id:'other-' + body.at,room:'main',at:body.at,action:{kind:'choose',choice:number,fields:{what:to}}});
  assert.equal(status,200);
}
// Somebody else presses that.
async function theirs(url, words) {
  const {body} = await send(url,'Demo teammate',{op:'view',room:'main'});
  const {number} = body.choices.find(({label,detail}) => [label,detail].join(' · ') === words);
  const {status} = await send(url,'Demo teammate',{op:'change',id:'other-' + body.at,room:'main',at:body.at,action:{kind:'choose',choice:number}});
  assert.equal(status,200);
}
// What a table of things in stock says about one of them.
const stock = 'tests/fixtures/pages/stock.shr';
const cells = async (url, name) => {
  const {body} = await send(url,'Demo lead',{op:'view',room:'main'});
  const rows = part => part.cells ? [part.cells] : (part.children || []).flatMap(rows);
  return body.elements.flatMap(rows).filter(([first]) => first === name).map(cells => cells.join(' | '));
};
const item = (page, name) => page.locator('.table-row').filter({has:page.getByRole('cell',{name,exact:true})});
// Answers to a change wait until the test lets them go.
async function slowly(page) {
  let open = Promise.resolve(), go;
  await page.route('**/api',async route => {
    if (route.request().postDataJSON().op !== 'change') return route.continue();
    const response = await route.fetch();
    await open;
    return route.fulfill({response});
  });
  return {hold() { open = new Promise(done => { go = done; }); },go() { go(); }};
}
// Presses in one place as a hand does them, with so many ms in between. The
// computer counts those of a mouse that are quick enough. `did` tells what came of
// it since they asked last.
const rooms = 'tests/fixtures/pages/rooms.shr';
async function counting(page, url, slow, touch = false) {
  const answers = slow && await slowly(page);
  const find = label => typeof label === 'string' ? page.getByRole('button',{name:new RegExp('^' + label)}).first() : label;
  const look = async () => (await send(url,'Demo lead',{op:'view',room:'main'})).body;
  let seen = (await look()).at;
  async function press(label, times, gap, count) {
    const button = find(label);
    await button.evaluate(node => node.scrollIntoView({block:'center'}));
    let spot, before;
    // What moved there before is old news.
    while (String(before) !== String(spot) || !spot) {
      const {x,y,width,height} = await button.boundingBox();
      before = spot;
      spot = [x + width / 2,y + height / 2];
      if (!touch) await page.mouse.move(...spot);
      await page.waitForTimeout(350);
    }
    if (slow) answers.hold();
    for (let i = 1; i <= times; i++) {
      const clickCount = count ?? i;
      if (touch) await page.touchscreen.tap(...spot);
      else {
        await page.mouse.down({clickCount});
        await page.mouse.up({clickCount});
      }
      await page.waitForTimeout(gap);
    }
    if (slow) answers.go();
    return spot;
  }
  async function did() {
    for (let calm = 0; calm < 4; await page.waitForTimeout(50)) {
      calm = await page.evaluate(() => document.body.classList.contains('saving')) ? 0 : calm + 1;
    }
    const {at,history} = await look(), since = history.slice(seen - at);
    if (seen === at) return [];
    seen = at;
    return since.map(({kind,label,detail}) => kind === 'undone' ? kind : label === 'Next month' ? detail : [label,detail].filter(Boolean).join(' '));
  }
  return {press,did};
}
const line = (page,what) => page.locator('.panel',{has:page.getByRole('heading',{name:what,exact:true})});
const box = (page,id) => page.evaluate(id => document.getElementById(id).getBoundingClientRect().toJSON(),id);
// What the cursor is on, and whether what the page says lies over it.
const cursor = page => page.evaluate(() => {
  const node = document.activeElement, place = document.getElementById('notices');
  const top = place.textContent.trim() ? place.getBoundingClientRect().top : innerHeight;
  return {name:node.dataset.field ?? node.textContent,covered:node.getBoundingClientRect().bottom > top && !node.closest('#notices') && node.matches('button,a,input,select,textarea,summary')};
});

// What they can press or type in, and see all of.
const inSight = page => page.evaluate(() => {
  const place = document.getElementById('notices');
  const top = place.textContent.trim() ? place.getBoundingClientRect().top : innerHeight;
  return [...document.querySelectorAll('#content :is(button,a,input,select,textarea,summary,.ask)')].filter(node => !place.contains(node)).filter(node => {
    const box = node.getBoundingClientRect();
    return box.height && box.top >= 0 && box.bottom <= top + 1;
  }).map(node => node.dataset.key ?? node.dataset.choice ?? node.textContent);
});
// What of that isn't in sight any more.
async function covered(page, before) {
  const now = await inSight(page);
  return before.filter(name => !now.includes(name));
}

test('a button is the same one if a person would say so',async () => {
  const source = await readFile(join(root,'src/player/render.js'),'utf8'), none = {addEventListener() {}};
  const {choiceKeys,signsOf,isSame} = new Function('document','window',source + '\nreturn {choiceKeys,signsOf,isSame};')(none,none);
  // The first button of a page. `form_id` is what it does.
  const first = (...choices) => {
    const keys = choiceKeys(choices);
    return signsOf({choices},keys).get(keys[0]);
  };
  const same = (one, other) => assert.ok(isSame(one,other),one.words), another = (one, other) => assert.ok(!isSame(one,other),one.words);
  same(first({label:'Next month',detail:'August 2026',form_id:'8'}),first({label:'Next month',detail:'September 2026',form_id:'9'}));
  same(first({label:'August →',form_id:'8'}),first({label:'September →',form_id:'9'}));
  same(first({label:'The rest is paid, € 45.00',form_id:'1'}),first({label:'The rest is paid, € 5.00',form_id:'1'}));
  another(first({label:'This month',form_id:'8'}),first({label:'Next month',form_id:'8'}));
  another(first({label:'Throw away',detail:'Anvil',form_id:'1'}),first({label:'Throw away',detail:'Bell',form_id:'2'}));
  another(first({label:'Add a job',form_id:'1'}),first({label:'Add a job',fields:[],form_id:'2'}));
  // Of the same row, or of another one.
  same(first({label:'Next step',detail:'Boil water',row:'a',form_id:'1'}),first({label:'Next step',detail:'Add rice',row:'a',form_id:'2'}));
  another(first({label:'Pay',row:'a',form_id:'1'}),first({label:'Pay',row:'b',form_id:'2'}));
  // One of these went, or there are other years to pick from.
  another(first({label:'Pay',form_id:'1'},{label:'Pay',form_id:'2'},{label:'Pay',form_id:'3'}),first({label:'Pay',form_id:'2'},{label:'Pay',form_id:'3'}));
  another(first({label:'1454',form_id:'1'},{label:'1554',form_id:'2'}),first({label:'1725',form_id:'3'},{label:'1825',form_id:'4'}));
});

for (const [name,engine] of engines) {
  test(name + ' · what the page says has one place, and never lies over the cursor',async t => {
    const {page} = await open(t,engine,phone);
    const said = page.locator('#said');
    const before = await inSight(page);
    await add(page,'a brand new job','0');
    await said.getByRole('button',{name:'Show'}).waitFor();
    await said.getByText('This one is for free.').waitFor();
    assert.deepEqual(await covered(page,before),[]);
    if (name === 'chromium') {
      await page.evaluate(axe.source);
      assert.deepEqual(await page.evaluate(async () => (await window.axe.run()).violations.map(({id,nodes}) => [id,nodes.map(node => node.html)])),[]);
      let covered = 0;
      for (let i = 0; i < 30; i++) {
        await page.keyboard.press('Tab');
        covered += (await cursor(page)).covered;
      }
      assert.equal(covered,0);
      // Without their colors, only a line keeps them apart from the page behind.
      await page.emulateMedia({forcedColors:'active'});
      assert.equal(await page.locator('#notices').evaluate(node => getComputedStyle(node).outlineStyle),'solid');
      await page.emulateMedia({forcedColors:'none'});
    }
    // They print the page while it is there.
    await page.emulateMedia({media:'print'});
    assert.ok(!(await page.evaluate(() => document.body.innerText)).includes('for free'));
    await page.emulateMedia({media:'screen'});

    // The field for the next entry was just above the edge of the window.
    await said.getByRole('button',{name:'Show'}).click();
    await said.getByRole('button',{name:'Show'}).waitFor({state:'detached'});
    await page.getByRole('button',{name:'Close message'}).click();
    await entry(page).getByLabel('Client').selectOption({label:'Anna'});
    await entry(page).getByLabel('What').fill('another');
    await entry(page).getByLabel('Amount').fill('1');
    await page.evaluate(() => {
      const field = document.querySelector('.entry [data-field=client]');
      scrollBy(0,field.getBoundingClientRect().bottom - innerHeight + 40);
    });
    await entry(page).getByLabel('Amount').focus();
    await page.evaluate(() => {
      const field = document.querySelector('.entry [data-field=client]');
      scrollBy(0,field.getBoundingClientRect().bottom - innerHeight + 40);
    });
    await page.keyboard.press('Enter');
    await page.locator('#said').getByText('Anna has').waitFor();
    assert.deepEqual(await cursor(page),{name:'client',covered:false});
  });

  test(name + ' · what they only have to notice goes away by itself, and not while they read it',async t => {
    const {page} = await open(t,engine);
    await page.clock.install();
    const said = page.locator('#said'), pass = seconds => page.clock.runFor(seconds * 1000);
    const hide = hidden => page.evaluate(value => Object.defineProperty(document,'hidden',{value,configurable:true}),hidden);
    await add(page,'a rug','0');
    await said.getByText('This one is for free.').waitFor();
    // A hundred letters take longer than a word.
    await pass(6);
    assert.match(await said.textContent(),/for free/);
    await said.hover();
    await pass(60);
    await page.mouse.move(5,5);
    await page.getByRole('button',{name:'Close message'}).focus();
    await pass(60);
    await page.locator('h1.title').click();
    await hide(true);
    await pass(60);
    assert.match(await said.textContent(),/for free/);
    await hide(false);
    await pass(30);
    assert.equal(await said.textContent(),'');
    // The next decision takes it away as well.
    await add(page,'a vase');
    await said.getByText('Anna has').waitFor();
    await page.getByRole('button',{name:'Paid · a chair'}).click();
    await line(page,'a chair').waitFor({state:'detached'});
    assert.equal(await said.textContent(),'');
  });

  test(name + ' · a notice waits for whoever went to it, and not for a mouse that was there before',async t => {
    const {page} = await open(t,engine);
    await page.clock.install();
    const said = page.locator('#said'), pass = seconds => page.clock.runFor(seconds * 1000);
    const spot = async () => {
      const {x,y,width,height} = await said.boundingBox();
      return [x + width / 2,y + height / 2];
    };
    await add(page,'a rug','0');
    await said.getByText('This one is for free.').waitFor();
    await page.mouse.move(...await spot());
    await pass(60);
    assert.match(await said.textContent(),/for free/);
    await page.mouse.move(5,5);
    const [x,y] = await spot();
    await pass(30);
    assert.equal(await said.textContent(),'');
    // Now the mouse is there first.
    await page.mouse.move(x,y);
    await pass(1);
    await add(page,'a vase','0');
    await said.getByText('This one is for free.').waitFor();
    assert.ok(await said.evaluate(node => node.matches(':hover')));
    await pass(30);
    assert.equal(await said.textContent(),'');
  });

  test(name + ' · two letters in a form that is gone are no loss, and more of them are',async t => {
    const {page} = await open(t,engine,{},rooms);
    await page.clock.install();
    const said = page.locator('#said'), lost = page.locator('#lost');
    for (const [words,kept] of [['ab',false],['The window is stuck.',true]]) {
      await page.getByRole('button',{name:'Clean · Anemone',exact:true}).click();
      await page.locator('summary',{hasText:'Remarks about Anemone'}).click();
      await page.getByLabel('About Anemone').fill(words);
      await page.getByRole('button',{name:/^Undo/}).click();
      const box = kept ? lost : said;
      await box.getByText('You typed “About Anemone: ' + words + '” in a form that is gone.').waitFor();
      assert.equal(await (kept ? said : lost).getByText('You typed').count(),0);
      await page.mouse.move(5,5);
      await page.clock.runFor(60000);
      assert.equal(await box.textContent() !== '',kept,words);
    }
  });

  test(name + ' · a page with one thing to fill in starts there',async t => {
    const field = page => page.evaluate(() => [document.activeElement.dataset.field ?? document.activeElement.tagName,window.scrollY]);
    const {page,url} = await open(t,engine,{},rooms);
    await page.waitForFunction(() => document.activeElement.matches('[data-field]'));
    assert.deepEqual(await field(page),['text',0]);
    // Somebody else can go on, and an Enter before they typed has nothing to say.
    const {body} = await send(url,'Demo teammate',{op:'view',room:'main'});
    const {number} = body.choices.find(({label}) => label === 'Next month');
    await send(url,'Demo teammate',{op:'change',id:'other',room:'main',at:body.at,action:{kind:'choose',choice:number}});
    await page.getByRole('heading',{name:'Month 2'}).waitFor();
    assert.deepEqual(await field(page),['text',0]);
    await page.keyboard.press('Enter');
    assert.equal(await page.locator('.entry-error:not(:empty)').count(),0);
    await page.keyboard.type('The tap drips.');
    await page.keyboard.press('Enter');
    await page.locator('#screen').getByText('The tap drips.').waitFor();

    // Not on a phone, where that opens the keyboard, not where they don't see it,
    // and not if there is more than one.
    for (const [options,program] of [[phone,rooms],[{viewport:{width:1100,height:400}},rooms],[{},'tests/fixtures/pages/lend.shr']]) {
      const {page} = await open(t,engine,options,program);
      await page.waitForTimeout(300);
      assert.deepEqual(await field(page),['MAIN',0],program + JSON.stringify(options));
    }
  });

  test(name + ' · what somebody opens comes into sight, with its name, and a form gets the cursor',async t => {
    const {page,url} = await open(t,engine,{viewport:{width:1100,height:460}},rooms);
    const summary = page.locator('summary',{hasText:'Remarks about Iris'});
    const fold = page.locator('details',{has:summary});
    // Its name is the last thing in sight.
    const low = () => summary.evaluate(node => window.scrollBy(0,node.getBoundingClientRect().bottom - window.innerHeight + 4));
    const seen = () => fold.evaluate(node => {
      const {top} = node.querySelector('summary').getBoundingClientRect(), {bottom} = node.querySelector('.inside').getBoundingClientRect();
      const place = document.getElementById('notices');
      return {top:Math.round(top),below:Math.round(bottom - (place.textContent.trim() ? place.getBoundingClientRect().top : window.innerHeight)),
        field:document.activeElement.dataset.field,typed:document.activeElement.value};
    });
    const click = async () => {
      const {x,y} = await summary.boundingBox();
      await page.mouse.click(x + 20,y + 10);
    };
    await low();
    await click();
    await page.waitForFunction(() => document.activeElement.dataset.field === 'text' && document.activeElement.closest('details'));
    let {top,below} = await seen();
    assert.ok(top > 100 && below <= 0,JSON.stringify([top,below]));
    // What they typed there stays as it is when they fold it and open it again.
    await page.keyboard.type('It is cold');
    await summary.click();
    assert.equal(await fold.evaluate(node => node.open),false);
    await summary.press('Enter');
    await page.waitForFunction(() => document.activeElement.value === 'It is cold');
    await page.keyboard.type('.');
    assert.equal((await seen()).typed,'It is cold.');
    await page.keyboard.press('Enter');
    await fold.getByText('Iris: It is cold.',{exact:true}).waitFor();

    // More than fits begins with its name.
    for (let i = 0; i < 9; i++) {
      const {body} = await send(url,'Demo teammate',{op:'view',room:'main'});
      const {number} = body.choices.find(({label}) => label === 'Write down');
      const reply = await send(url,'Demo teammate',{op:'change',id:'note-' + i,room:'main',at:body.at,action:{kind:'choose',choice:number,fields:{text:'Note ' + i}}});
      assert.equal(reply.status,200);
    }
    await page.reload();
    await summary.waitFor();
    await low();
    await click();
    await page.waitForFunction(() => document.activeElement.dataset.field === 'text' && document.activeElement.closest('details'));
    ({top,below} = await seen());
    assert.ok(top >= 0 && top < 12 && below > 0,JSON.stringify([top,below]));

    // A browser says a little later that it opened. Whoever is in another field
    // by then stays there.
    await summary.click();
    await fold.evaluate(node => new Promise(done => {
      node.addEventListener('toggle',() => setTimeout(done));
      node.querySelector('summary').click();
      document.querySelector('[data-field=what]').focus();
    }));
    assert.equal((await seen()).field,'what');
  });

  test(name + ' · a screen reader hears each thing once',async t => {
    const {page,url} = await open(t,engine);
    await page.evaluate(() => {
      window.heard = [];
      new MutationObserver(changes => {
        const regions = new Set(changes.filter(({addedNodes}) => addedNodes.length).map(({target}) => target.closest('[role=status],[role=alert],[aria-live]')));
        for (const region of regions) if (region?.textContent.trim()) heard.push(region.textContent);
      }).observe(document.body,{childList:true,subtree:true});
    });
    const heard = async text => (await page.evaluate(() => heard)).filter(one => one.includes(text)).length;
    await add(page,'a rug','0');
    await page.locator('#said').getByText('This one is for free.').waitFor();
    assert.deepEqual([await heard('Anna has'),await heard('This one is for free.'),await heard('New: a rug')],[1,1,0]);
    // Nobody knows whether this one was saved, and what comes after it waits.
    let broken = true;
    await page.route('**/api',route => broken && route.request().postDataJSON().op === 'change' ? route.abort('failed') : route.continue());
    await page.getByRole('button',{name:'Paid · a chair'}).click();
    await page.getByRole('button',{name:'Try again'}).waitFor();
    assert.equal(await heard('It isn’t clear whether this was saved.'),1);
    broken = false;
    await page.getByRole('button',{name:'Try again'}).click();
    await line(page,'a chair').waitFor({state:'detached'});
    // Somebody else goes on while they are typing. The page only shows that.
    await entry(page).getByLabel('What').fill('a vase');
    await payToo(url,'a lamp');
    await line(page,'a lamp').waitFor({state:'detached'});
    assert.equal(await heard('This page has changed.'),0);
    // Until it is about what they are typing in.
    await line(page,'a bench').getByText('Change it').click();
    await line(page,'a bench').getByLabel('New name').fill('a long bench');
    await rename(url,'a bench','a sofa');
    await page.locator('#refresh').getByText('This page has changed. Your edits will be kept.').waitFor();
    const news = page.waitForResponse(async answer => answer.url().endsWith('/api') && (await answer.json()).at === 5);
    await payToo(url,'a stool');
    await news;
    await page.waitForTimeout(200);
    assert.equal(await heard('This page has changed.'),1);
  });

  test(name + ' · the keyboard of a phone hides nothing that the page says',async t => {
    const {page} = await open(t,engine,phone);
    await page.evaluate(() => {
      const view = Object.assign(new EventTarget(),{scale:1,height:innerHeight,offsetTop:0});
      Object.defineProperty(window,'visualViewport',{value:view,configurable:true});
    });
    // It comes up under their thumbs, and the window stays as tall as it was.
    const what = entry(page).getByLabel('What');
    await what.focus();
    await page.evaluate(() => { visualViewport.height = 380; });
    await add(page,'a rug');
    await page.locator('#said').getByText('Anna has').waitFor();
    const said = await box(page,'notices');
    assert.ok(said.bottom <= 380 && said.top > 100,JSON.stringify(said));
    assert.deepEqual(await cursor(page),{name:'client',covered:false});
    await page.evaluate(() => { visualViewport.height = innerHeight; });
    await add(page,'a vase');
    await page.waitForFunction(() => document.getElementById('notices').getBoundingClientRect().bottom > 600);
  });

  test(name + ' · a run in a file says it all in one place too, also in a dialog',async t => {
    const browser = await engine.launch();
    t.after(() => browser.close());
    const page = await browser.newPage(phone);
    page.setDefaultTimeout(6000);
    await page.goto(pathToFileURL(deskFile()).href);
    await add(page,'a rug');
    await line(page,'a rug').waitFor();
    await page.getByRole('button',{name:/Checkpoints$/}).click();
    await page.locator('.menu-item').filter({hasText:'Start'}).click();
    // Another choice there is a new run, and the app has something to say as well.
    await add(page,'a clock');
    await page.locator('#said').getByText('Forked at checkpoint 0').waitFor();
    await page.locator('#said').getByText('Anna has').waitFor();
    await page.getByRole('button',{name:'Close message'}).click();
    await page.getByRole('button',{name:/Checkpoints$/}).click();
    await page.locator('#file').setInputFiles({name:'run.json',mimeType:'application/json',buffer:Buffer.from('no')});
    await page.locator('dialog #said').getByText('Choose a valid JSON run.').waitFor();
    const [inside,list] = [await box(page,'notices'),await box(page,'dialog-body')];
    assert.ok(inside.bottom <= 700 && inside.top >= list.bottom - 1 && inside.width < 390,JSON.stringify([inside,list]));
  });

  test(name + ' · a look at an earlier step of a run leaves what they typed',async t => {
    const browser = await engine.launch();
    t.after(() => browser.close());
    const page = await browser.newPage();
    page.setDefaultTimeout(6000);
    await page.goto(pathToFileURL(deskFile()).href);
    const what = entry(page).getByLabel('What');
    const typed = () => what.inputValue();
    const [rewind,latest] = ['Rewind one checkpoint','Back to latest'].map(name => page.getByRole('button',{name}));
    await add(page,'a rug');
    await line(page,'a rug').waitFor();
    await what.fill('a clock');
    await rewind.click();
    assert.equal(await typed(),'a rug');
    await what.fill('another rug');
    await latest.click();
    assert.equal(await typed(),'a clock');
    // What they typed at the start waits there, also after another step.
    await add(page,'a clock');
    await line(page,'a clock').waitFor();
    assert.equal(await typed(),'');
    await rewind.click();
    assert.equal(await typed(),'a clock');
    await rewind.click();
    assert.equal(await typed(),'another rug');
  });

  test(name + ' · with the keyboard, the next line comes after one that is done',async t => {
    const {page} = await open(t,engine);
    const tab = name === 'webkit' ? 'Alt+Tab' : 'Tab';
    await page.getByRole('button',{name:'Paid · a bench'}).focus();
    await page.keyboard.press('Enter');
    await line(page,'a bench').waitFor({state:'detached'});
    // A second Enter is a slip. It pays for nothing.
    await page.keyboard.press('Enter');
    await page.keyboard.press(tab);
    assert.equal((await cursor(page)).name,'Paid · a stool');
    // The last one of the list. The page gets shorter, and stays at its end.
    await page.evaluate(() => scrollTo(0,document.documentElement.scrollHeight));
    await page.getByRole('button',{name:'Paid · a door'}).focus();
    await page.keyboard.press('Enter');
    await line(page,'a door').waitFor({state:'detached'});
    assert.equal(await page.evaluate(() => Math.round(document.documentElement.scrollHeight - innerHeight - scrollY)),0);
    await page.keyboard.press(tab);
    assert.equal((await cursor(page)).name,'Paid · a box');
    assert.equal(await page.locator('#screen .panel').count(),8);

    // The only one that a search found. Tab goes on in the page, and not with
    // the links above it.
    await page.goto((await start(t,{app:stock})).url);
    const search = page.getByRole('searchbox');
    await search.fill('egg');
    await page.getByRole('button',{name:'Sold · Egg cup'}).focus();
    await page.keyboard.press('Enter');
    await page.getByText('Nothing matches “egg”.').waitFor();
    await page.getByRole('button',{name:'Undo Sold · Egg cup'}).waitFor();
    assert.equal(await page.evaluate(() => document.activeElement.id),'content');
  });

  test(name + ' · what they press while something is being saved waits for its turn, once',async t => {
    const {page,url} = await open(t,engine);
    const at = async () => (await send(url,'Demo lead',{op:'view',room:'main'})).body.at;
    let broken = false;
    await page.route('**/api',async route => {
      if (route.request().postDataJSON().op === 'change') await new Promise(done => setTimeout(done,400));
      return broken ? route.abort('failed') : route.continue();
    });
    const pay = async (...names) => {
      // The mouse goes there each time. One that rests is another story.
      for (const what of names) {
        await page.mouse.move(5,5);
        await page.getByRole('button',{name:'Paid · ' + what}).click();
      }
    };
    const toast = page.locator('#said');
    await pay('a chair','a chair','a lamp','a lamp','a bench');
    await line(page,'a bench').waitFor({state:'detached'});
    await line(page,'a lamp').waitFor({state:'detached'});
    assert.equal(await at(),3);
    // A form can come before it too.
    await add(page,'a rug');
    await pay('a desk');
    await line(page,'a desk').waitFor({state:'detached'});
    await line(page,'a rug').waitFor();
    assert.equal(await at(),5);
    // What they pressed on top of something that failed isn't done, and they hear it.
    broken = true;
    await pay('a bed','a box');
    await toast.getByText('This wasn’t done: “Paid · a box”. Press it again if you still want that.').waitFor();
    broken = false;
    await page.getByRole('button',{name:'Try again'}).click();
    await line(page,'a bed').waitFor({state:'detached'});
    assert.equal(await line(page,'a box').count(),1);
    assert.equal(await at(),6);
    // The button says something else after the first one.
    await line(page,'a box').getByText('Change it').click();
    await line(page,'a box').getByLabel('New name').fill('a crate');
    await line(page,'a box').getByLabel('New name').press('Enter');
    await pay('a box');
    await toast.getByText('The page changed, so this wasn’t done: “Paid · a box”. Look at it again.').waitFor();
    assert.equal(await line(page,'a crate').count(),1);
    assert.equal(await at(),7);
    // Somebody else did something in between, and their button is still the same.
    const reading = page.waitForRequest(request => request.postDataJSON()?.op === 'view');
    await page.route('**/api',async route => {
      if (route.request().postDataJSON().op === 'view' && await at() === 8) await payToo(url,'a stool');
      return route.fallback();
    });
    await pay('a table','a shelf');
    await reading;
    await line(page,'a shelf').waitFor({state:'detached'});
    assert.equal(await line(page,'a stool').count(),0);
    assert.equal(await at(),10);
    // Now it isn't.
    await page.route('**/api',async route => {
      if (route.request().postDataJSON().op === 'view' && await at() === 11) await rename(url,'a door','a gate');
      return route.fallback();
    });
    await pay('a rug','a door');
    await toast.getByText('wasn’t done: “Paid · a door”').waitFor();
    assert.equal(await line(page,'a gate').count(),1);
    assert.equal(await at(),12);
    // It was midnight in between, and a button can be about today.
    const midnight = async route => {
      if (route.request().postDataJSON().op !== 'view') return route.fallback();
      const response = await answerTo(route);
      const view = await response.json(), another = item => ({...item,offer:item.offer.replace(/^[^.]*/,'2026-12-19')});
      return route.fulfill({response,json:view.choices ? {...view,choices:view.choices.map(another),now:'2026-12-19T00:00:00'} : view});
    };
    await page.route('**/api',midnight);
    await pay('a crate','a gate');
    await toast.getByText('wasn’t done: “Paid · a gate”').waitFor();
    assert.equal(await at(),13);
    // It stays until somebody has read it, and goes on.
    await page.waitForTimeout(4000);
    assert.match(await toast.innerText(),/a gate/);
    await page.unroute('**/api',midnight);
    await rename(url,'a gate','a hatch');
    await line(page,'a hatch').waitFor();
    assert.match(await toast.innerText(),/a gate/);
    await pay('a hatch');
    await line(page,'a hatch').waitFor({state:'detached'});
    assert.equal(await toast.textContent(),'');
  });

  // Answers come at once, or only when somebody pressed all of it. What they do
  // is the same.
  for (const slow of [false,true]) for (const touch of [false,true]) {
    const how = (slow ? 'slow' : 'fast') + ' answers, ' + (touch ? 'a finger' : 'a mouse');
    test(name + ' · each quick press on a button counts, and two are one where that isn’t so clear · ' + how,async t => {
      const {page,url} = await open(t,engine,{hasTouch:touch},rooms);
      const {press,did} = await counting(page,url,slow,touch);
      for (const [button,times,gap,done] of [
        ['Next month',2,120,['Month 2','Month 3']],
        ['Next month',4,60,['Month 4','Month 5','Month 6','Month 7']],
        ['Add 1',5,120,Array(5).fill('Add 1')],
        // The next room is there by then, and the next press counts again.
        ['Clean',2,200,['Clean Anemone']],
        ['Copy',2,60,['Copy','Copy']],
        ['Copy',3,60,['Copy','Copy','Copy']],
        // On a form, two are a slip. One that says it all by itself is like a button
        // for whoever goes on.
        ['Order',2,60,['Order']],
        ['Order',4,60,['Order','Order','Order','Order']],
        ['Undo',2,60,['undone','undone']],
        ['Undo',3,120,['undone','undone','undone']],
        ['Redo',4,60,Array(4).fill('Order')]
      ]) {
        await press(button,times,gap);
        assert.deepEqual(await did(),done,[button,times,gap].join(' '));
        assert.doesNotMatch(await page.locator('#said').textContent(),/press|done/);
      }
    });
  }

  for (const slow of [false,true]) {
    test(name + ' · whoever goes on still gets that button when another one like it went · ' + (slow ? 'slow' : 'fast') + ' answers',async t => {
      const {page,url} = await open(t,engine,{},'tests/fixtures/pages/months.shr');
      // Somebody else changes the page, and the cursor stays on the second one.
      const second = page.getByRole('button',{name:'Add 1'}).nth(1);
      await second.focus();
      await theirs(url,'Next month · ');
      await page.getByRole('heading',{name:'Month 8'}).waitFor();
      assert.equal(await second.evaluate(node => node === document.activeElement),true);
      const {press,did} = await counting(page,url,slow);
      await press(second,5,120);
      assert.deepEqual(await did(),Array(5).fill('Add 1'));
      await page.waitForFunction(() => document.querySelectorAll('#screen .panel')[0].querySelectorAll('button').length === 1);
    });
  }

  test(name + ' · whoever goes on gets the same button in another month, and not another number to pick from',async t => {
    const {page,url} = await open(t,engine,{},'tests/fixtures/pages/years.shr');
    const {press,did} = await counting(page,url,false);
    await press('September',5,120);
    assert.deepEqual(await did(),['September →','October →','November →','December →','January →']);
    // The answers of the next question are others.
    await press('1454',3,120);
    assert.deepEqual(await did(),['1454']);
    await page.locator('#said').getByText('The page moved just then, so this press did nothing. Press again if you want “1725”.').waitFor();
    await press('1725',1,120);
    assert.deepEqual(await did(),['1725']);
  });

  test(name + ' · nothing is done to what a page brings under a finger when it scrolls by itself',async t => {
    const {page,url} = await open(t,engine,{...phone,viewport:{width:390,height:600}},'tests/fixtures/pages/steps.shr');
    // This starts at nought, and then the page was drawn just now.
    await page.clock.install();
    await page.clock.fastForward(1000);
    const {did} = await counting(page,url,false,true);
    const tap = (spot, times, gap) => [...Array(times)].reduce(done => done.then(async () => {
      await page.touchscreen.tap(...spot);
      await page.waitForTimeout(gap);
    }),Promise.resolve());
    const under = ([x,y]) => page.evaluate(([x,y]) => document.elementFromPoint(x,y).closest('button')?.textContent,[x,y]);
    // `to` is how far below the top of the window.
    const low = async (name, to) => {
      const node = page.locator('#screen').getByRole('button',{name});
      await node.evaluate((node, to) => window.scrollBy(0,node.getBoundingClientRect().top - to),to);
      await page.waitForTimeout(700);
      const {x,y,width,height} = await node.boundingBox();
      return [x + width / 2,y + height / 2];
    };
    // It ends with the window, so the question needs more room.
    await tap(await low('Clear',556),1,700);
    const {x,y,width,height} = await page.locator('.ask').getByRole('button',{name:'Clear'}).boundingBox();
    const spot = [x + width / 2,y + height * .8];
    await page.locator('.ask').getByRole('button',{name:'Cancel'}).tap();
    await low('Clear',556);
    await tap(spot,2,150);
    assert.deepEqual([await under(spot),await did()],['Clear',[]]);
    await page.locator('.ask').getByRole('button',{name:'Cancel'}).tap();

    // A page with another title starts at its top.
    const there = await page.locator('#intro').evaluate(node =>
      document.querySelectorAll('#screen button')[4].getBoundingClientRect().top - node.getBoundingClientRect().top);
    const next = await low('Next',there);
    await tap(next,2,120);
    await page.getByRole('heading',{name:'Weigh'}).waitFor();
    assert.deepEqual([await under(next),await did()],['Throw away · Easel',['Next']]);
    // Too slow for a double tap, and too quick to have seen that.
    await low('Next',there);
    await page.clock.pauseAt(await page.evaluate(() => Date.now()) + 1000);
    await tap(next,1,0);
    await page.getByRole('heading',{name:'Send'}).waitFor();
    await page.clock.runFor(550);
    // Chromium counts taps itself, on a clock of its own.
    await page.waitForTimeout(550);
    await tap(next,1,0);
    await page.locator('#said').getByText('Press again if you want “Throw away · Easel”.').waitFor();
    assert.deepEqual(await did(),['Next']);
  });

  test(name + ' · a press on what just slid there says why it did nothing, and the next one counts',async t => {
    const {page,url} = await open(t,engine,{},rooms);
    await page.clock.install();
    const {press,did} = await counting(page,url,false);
    const said = page.locator('#said');
    const word = 'The page moved just then, so this press did nothing. Press again if you want “Clean · Bluebell”.';
    // Half a second is too long for a double click.
    const spot = await press('Clean',1,0);
    await page.getByRole('button',{name:'Clean · Anemone',exact:true}).waitFor({state:'detached'});
    const click = async clickCount => { await page.mouse.down({clickCount}); await page.mouse.up({clickCount}); };
    const cursor = () => page.evaluate(() => document.activeElement.textContent.slice(0,40));
    const before = await cursor();
    await click(1);
    await said.getByText(word).waitFor();
    assert.deepEqual([await did(),await cursor()],[['Clean Anemone'],before]);
    // The second half of a double click isn't the next press.
    await click(2);
    await page.waitForTimeout(200);
    assert.deepEqual(await did(),[]);
    await click(1);
    await page.getByRole('button',{name:'Clean · Bluebell',exact:true}).waitFor({state:'detached'});
    assert.deepEqual(await did(),['Clean Bluebell']);
    // The last one says it once more, and then the words go away by themselves.
    await click(1);
    await said.getByText('“Clean · Crocus”').waitFor();
    assert.deepEqual(await page.evaluate(([x,y]) => document.elementFromPoint(x,y).closest('button').textContent,spot),'Clean · Crocus');
    await page.clock.runFor(30000);
    assert.equal(await said.textContent(),'');
    assert.deepEqual(await did(),[]);

    // Whoever goes on too fast for the rows hears that as well.
    await press('Clean',3,30);
    await said.getByText('“Clean · Daisy”').waitFor();
    assert.deepEqual(await did(),['Clean Crocus']);
    // Of three quick ones, the first is for the row that went. The others are one.
    const third = page.getByRole('button',{name:'Add 1'}).nth(1);
    const {x,y,width,height} = await third.boundingBox();
    await page.mouse.move(x + width / 2,y + height / 2);
    await page.clock.runFor(1500);
    await theirs(url,'Clean · Daisy');
    await page.getByRole('button',{name:'Clean · Daisy',exact:true}).waitFor({state:'detached'});
    await click(1);
    await said.getByText('“Add 1”').waitFor();
    for (const clickCount of [2,3]) await click(clickCount);
    assert.deepEqual(await did(),['Clean Daisy']);
    await page.clock.runFor(350);
    await click(4);
    assert.deepEqual(await did(),['Add 1']);

    // The last one of a list leaves nothing there.
    await press('Clean · Heather',1,0);
    await page.getByRole('button',{name:'Clean · Heather',exact:true}).waitFor({state:'detached'});
    await click(1);
    const nothing = () => page.waitForFunction(() => document.querySelector('#said .words')?.textContent === 'The page moved just then, so this press did nothing.');
    await nothing();
    assert.deepEqual(await did(),['Clean Heather']);
    // Also if they only come there after it went.
    const last = page.getByRole('button',{name:/^Clean/}).last();
    const place = await last.boundingBox();
    await page.mouse.move(5,5);
    await last.press('Enter');
    while ((await did()).length !== 1) await page.waitForTimeout(20);
    await page.mouse.move(place.x + 20,place.y + 20);
    await click(1);
    await nothing();
    assert.deepEqual(await did(),[]);
    // Going on where the message was isn’t about the page.
    await press(page.getByRole('button',{name:'Close message'}),3,60);
    assert.equal(await said.textContent(),'');
    // A double click is one press, also if the second half lands on nothing.
    await press(last,2,60);
    assert.equal((await did()).length,1);
    assert.equal(await said.textContent(),'');
    // Three on a word select it, whatever they pressed before.
    await page.clock.runFor(1500);
    await press(page.getByRole('heading',{name:'Month 1'}),3,60);
    assert.equal(await said.textContent(),'');

    // A button that stays where it is counts every time.
    await press('Next month',4,0,1);
    await page.getByRole('heading',{name:'Month 5'}).waitFor();
    assert.deepEqual(await did(),['Month 2','Month 3','Month 4','Month 5']);
    assert.equal(await said.textContent(),'');
  });

  test(name + ' · a press counts again when they can have read why the last one did nothing',async t => {
    const {page,url} = await open(t,engine,{hasTouch:true},rooms);
    // What the page began before that goes by the real clock.
    await page.waitForTimeout(700);
    await page.clock.install();
    const {did} = await counting(page,url,false);
    await page.clock.pauseAt(await page.evaluate(() => Date.now()) + 1000);
    const clean = name => page.getByRole('button',{name:'Clean · ' + name,exact:true});
    const said = page.locator('#said .words'), words = 'The page moved just then, so this press did nothing. Press again if you want “';
    const middle = async node => {
      const {x,y,width,height} = await node.boundingBox();
      return [x + width / 2,y + height / 2];
    };
    const spot = await middle(clean('Anemone'));
    const click = async clickCount => {
      await page.mouse.down({clickCount});
      await page.clock.runFor(50);
      await page.mouse.up({clickCount});
    };
    const goes = async name => {
      await page.clock.runFor(1000);
      await theirs(url,'Clean · ' + name);
      await clean(name).waitFor({state:'detached'});
    };
    // Somebody else takes a row away, and they go on pressing every 90 ms: as the
    // computer counts that, where it doesn't, and with a finger. With a mouse they
    // hear why when the button comes up, and what counts is when the next press began.
    const cursor = () => page.evaluate(() => document.activeElement.textContent.slice(0,40));
    const tap = async () => { await page.touchscreen.tap(...spot); await page.clock.runFor(50); };
    for (const [one,next,press,times] of [['Anemone','Bluebell',click,5],['Crocus','Daisy',() => click(1),5],['Edelweiss','Foxglove',tap,4]]) {
      await page.mouse.move(...spot);
      await goes(one);
      const before = await cursor();
      for (let i = 1; i <= times; i++) {
        await press(i);
        assert.equal(await said.textContent(),words + 'Clean · ' + next + '”.');
        assert.equal(await cursor(),before);
        await page.clock.runFor(40);
      }
      assert.deepEqual(await did(),['Clean ' + one]);
      await press(times + 1);
      await clean(next).waitFor({state:'detached'});
      assert.deepEqual(await did(),['Clean ' + next]);
    }
    // What they typed meanwhile goes at once.
    const [x,y] = await middle(page.getByRole('button',{name:'Write down'}));
    await page.mouse.move(x,y + (await middle(clean('Gentian')))[1] - (await middle(clean('Heather')))[1]);
    await goes('Gentian');
    await click(1);
    assert.equal(await said.textContent(),words + 'Write down”.');
    await page.clock.runFor(10);
    await page.getByLabel('Note').fill('Later');
    await click(1);
    await page.locator('#screen').getByText('Later',{exact:true}).waitFor();
    assert.deepEqual(await did(),['Clean Gentian','Write down']);
  });

  test(name + ' · whoever goes on slowly doesn’t get the next row, and hears why',async t => {
    const {page,url} = await open(t,engine,{},rooms);
    await page.clock.install();
    const {press,did} = await counting(page,url,false);
    const said = page.locator('#said');
    const gone = name => page.getByRole('button',{name:'Clean · ' + name,exact:true}).waitFor({state:'detached'});
    const click = async clickCount => { await page.mouse.down({clickCount}); await page.mouse.up({clickCount}); };
    const goOn = async () => {
      for (const clickCount of [2,3]) {
        await page.clock.runFor(400);
        await click(clickCount);
      }
    };
    // The third one comes a while after the row went.
    const slowly = async name => {
      await page.clock.runFor(1000);
      await press('Clean · ' + name,1,0);
      await gone(name);
      await goOn();
    };
    await slowly('Anemone');
    await said.getByText('Press again if you want “Clean · Bluebell”.').waitFor();
    assert.deepEqual(await did(),['Clean Anemone']);
    // Also if the first one did nothing, and one more row went after it.
    await page.clock.runFor(1500);
    await theirs(url,'Clean · Bluebell');
    await gone('Bluebell');
    await click(1);
    await said.getByText('Press again if you want “Clean · Crocus”.').waitFor();
    await theirs(url,'Clean · Crocus');
    await gone('Crocus');
    await goOn();
    await said.getByText('Press again if you want “Clean · Daisy”.').waitFor();
    assert.deepEqual(await did(),['Clean Bluebell','Clean Crocus']);
    await slowly('Heather');
    await page.waitForFunction(() => document.querySelector('#said .words').textContent === 'The page moved just then, so this press did nothing.');
    assert.deepEqual(await did(),['Clean Heather']);
  });

  test(name + ' · a hand that was on its way gets what was there when they looked',async t => {
    const {page,url} = await open(t,engine,{},rooms);
    await page.clock.install();
    const {did} = await counting(page,url,false);
    await page.clock.pauseAt(await page.evaluate(() => Date.now()) + 1000);
    const spot = async node => {
      const {x,y,width,height} = await node.boundingBox();
      return [x + width / 2,y + height / 2];
    };
    const clean = name => page.getByRole('button',{name:'Clean · ' + name,exact:true});
    const click = async spot => {
      await page.mouse.move(...spot);
      await page.mouse.down();
      await page.mouse.up();
    };
    // Every row slides up when one goes. The hand is on its way by then, or sets out
    // so many ms later, and comes `late` ms after that.
    const answers = await slowly(page);
    const down = async (first, aim, late, out = 0) => {
      const [x,y] = await spot(aim);
      answers.hold();
      await click(await spot(clean(first)));
      if (!out) await page.mouse.move(x - 99,y);
      answers.go();
      await clean(first).waitFor({state:'detached'});
      await page.clock.runFor(out);
      for (let ms = late - out; ms > 0; ms -= 10) {
        await page.mouse.move(x - 10 - ms / 5,y);
        await page.clock.runFor(10);
      }
      await click([x,y]);
    };
    await down('Anemone',clean('Crocus'),100);
    await clean('Crocus').waitFor({state:'detached'});
    assert.deepEqual(await did(),['Clean Anemone','Clean Crocus']);
    await page.clock.runFor(1000);
    const note = page.getByLabel('Note');
    await down('Bluebell',note,100);
    await page.keyboard.type('Back at six.');
    assert.equal(await note.inputValue(),'Back at six.');
    await note.fill('');
    await page.clock.runFor(1000);
    // Now they can have seen either of them, and after that only what is there.
    await down('Daisy',clean('Foxglove'),250);
    await page.locator('#said').getByText('Press again if you want “Clean · Gentian”.').waitFor();
    assert.deepEqual(await did(),['Clean Bluebell','Clean Daisy']);
    await page.clock.runFor(1000);
    await down('Edelweiss',clean('Foxglove'),450);
    await clean('Gentian').waitFor({state:'detached'});
    assert.deepEqual(await did(),['Clean Edelweiss','Clean Gentian']);
    await page.clock.runFor(1000);
    await down('Foxglove',clean('Heather'),150,60);
    await clean('Heather').waitFor({state:'detached'});
    assert.deepEqual(await did(),['Clean Foxglove','Clean Heather']);
    // They came for the button of one form, and a field of the next one is there.
    await page.getByRole('button',{name:/^Undo/}).press('Enter');
    await clean('Heather').waitFor();
    await page.clock.runFor(1000);
    await down('Heather',page.getByRole('button',{name:'Write down'}),250);
    await page.locator('#said').getByText('The page moved just then, so this press did nothing.').waitFor();
    assert.equal(await page.evaluate(() => document.activeElement.dataset.field),'what');
    assert.deepEqual(await did(),['undone','Clean Heather']);
  });

  test(name + ' · a hand that set out before anybody can have seen the change doesn’t get the next row',async t => {
    const {page,url} = await open(t,engine,{},rooms);
    await page.clock.install();
    const {did} = await counting(page,url,false);
    await page.clock.pauseAt(await page.evaluate(() => Date.now()) + 1000);
    const clean = name => page.getByRole('button',{name:'Clean · ' + name,exact:true});
    const middle = async node => {
      const {x,y,width,height} = await node.boundingBox();
      return [Math.round(x + width / 2),Math.round(y + height / 2)];
    };
    const click = async () => { await page.mouse.down(); await page.mouse.up(); };
    // They set out `out` ms after the row went, to where the other one was when they
    // pressed, and come down there `late` ms after it went.
    const down = async (first, then, out, late) => {
      const from = await middle(clean(first)), to = await middle(clean(then));
      await page.mouse.move(...from);
      await click();
      await clean(first).waitFor({state:'detached'});
      for (let ms = 10; ms <= late; ms += 10) {
        await page.clock.runFor(10);
        // WebKit also sends one for a mouse that rests, when the page changed.
        if (ms === 90) await page.evaluate(([clientX,clientY]) => document.elementFromPoint(clientX,clientY)
          .dispatchEvent(new PointerEvent('pointermove',{clientX,clientY,pointerType:'mouse',bubbles:true})),from);
        const part = Math.max(0,ms - out) / (late - out);
        if (ms >= out) await page.mouse.move(from[0] + (to[0] - from[0]) * part + ms % 20 / 10,from[1] + (to[1] - from[1]) * part);
      }
      await click();
    };
    const said = name => page.locator('#said').getByText('Press again if you want “Clean · ' + name + '”.').waitFor();
    await down('Anemone','Crocus',180,330);
    await said('Daisy');
    assert.deepEqual(await did(),['Clean Anemone']);
    await page.clock.runFor(1000);
    // Nobody corrects a quick hand on its way either.
    await down('Bluebell','Daisy',190,420);
    await said('Edelweiss');
    assert.deepEqual(await did(),['Clean Bluebell']);
    await page.clock.runFor(1000);
    await down('Crocus','Edelweiss',110,190);
    await clean('Edelweiss').waitFor({state:'detached'});
    assert.deepEqual(await did(),['Clean Crocus','Clean Edelweiss']);
    await page.clock.runFor(1000);
    // Whoever sets out later saw what is there now.
    await down('Daisy','Gentian',300,390);
    await clean('Heather').waitFor({state:'detached'});
    assert.deepEqual(await did(),['Clean Daisy','Clean Heather']);
  });

  test(name + ' · a hand doesn’t get a row in between when a list closed up twice',async t => {
    const {page,url} = await open(t,engine,{hasTouch:true},rooms);
    await page.clock.install();
    const {did} = await counting(page,url,false);
    await page.clock.pauseAt(await page.evaluate(() => Date.now()) + 1000);
    const clean = name => page.getByRole('button',{name:'Clean · ' + name,exact:true});
    const gone = name => clean(name).waitFor({state:'detached'});
    const middle = async node => {
      const {x,y,width,height} = await node.boundingBox();
      return [Math.round(x + width / 2),Math.round(y + height / 2)];
    };
    const click = async () => { await page.mouse.down(); await page.mouse.up(); };
    // Somebody else takes the second one away `then` ms after the first one went. They
    // set out `out` ms after that one for where `goal` was, and come down there at `late`.
    const down = async (first, second, goal, press, out, then, late) => {
      const from = await middle(clean(first)), to = await middle(clean(goal));
      await page.mouse.move(...from);
      await page.clock.runFor(1000);
      await press();
      await gone(first);
      for (let ms = 10; ms <= late; ms += 10) {
        await page.clock.runFor(10);
        if (ms === then) {
          await theirs(url,'Clean · ' + second);
          await gone(second);
        }
        const part = Math.max(0,ms - out) / (late - out);
        if (ms >= out) await page.mouse.move(from[0] + ms % 20 / 10,from[1] + (to[1] - from[1]) * part);
      }
      await click();
    };
    const said = name => page.locator('#said').getByText('Press again if you want “Clean · ' + name + '”.').waitFor();
    await down('Anemone','Bluebell','Crocus',() => theirs(url,'Clean · Anemone'),150,130,250);
    await said('Edelweiss');
    assert.deepEqual(await did(),['Clean Anemone','Clean Bluebell']);
    await down('Crocus','Daisy','Edelweiss',click,60,330,420);
    await said('Gentian');
    assert.deepEqual(await did(),['Clean Crocus','Clean Daisy']);
    // A finger can't have been for the page in between, if that was there for a moment.
    await page.clock.runFor(1000);
    const spot = await middle(clean('Foxglove'));
    for (const name of ['Edelweiss','Foxglove']) {
      await theirs(url,'Clean · ' + name);
      await gone(name);
      await page.clock.runFor(name === 'Edelweiss' ? 100 : 190);
    }
    await page.touchscreen.tap(...spot);
    await said('Heather');
    assert.deepEqual(await did(),['Clean Edelweiss','Clean Foxglove']);
  });

  test(name + ' · a hand that saw a list close up gets that row if the list closes up again',async t => {
    const {page,url} = await open(t,engine,{},rooms);
    await page.clock.install();
    const {did} = await counting(page,url,false);
    await page.clock.pauseAt(await page.evaluate(() => Date.now()) + 1000);
    const clean = name => page.getByRole('button',{name:'Clean · ' + name,exact:true});
    const middle = async node => {
      const {x,y,width,height} = await node.boundingBox();
      return [Math.round(x + width / 2),Math.round(y + height / 2)];
    };
    const click = async () => { await page.mouse.down(); await page.mouse.up(); };
    const from = await middle(clean('Anemone'));
    await page.mouse.move(...from);
    await click();
    await clean('Anemone').waitFor({state:'detached'});
    const to = await middle(clean('Daisy'));
    for (let ms = 10; ms <= 340; ms += 10) {
      await page.clock.runFor(10);
      if (ms === 300) {
        await theirs(url,'Clean · Bluebell');
        await clean('Bluebell').waitFor({state:'detached'});
      }
      if (ms >= 260) await page.mouse.move(to[0] + ms % 20 / 10,from[1] + (to[1] - from[1]) * (ms - 250) / 90);
    }
    await click();
    await clean('Daisy').waitFor({state:'detached'});
    assert.deepEqual(await did(),['Clean Anemone','Clean Bluebell','Clean Daisy']);
  });

  test(name + ' · a hand that set out when their answer closed a question doesn’t get another row',async t => {
    const {page,url} = await open(t,engine,{viewport:{width:1100,height:1400}},stock);
    await page.clock.install();
    const {did} = await counting(page,url,false);
    await page.clock.pauseAt(await page.evaluate(() => Date.now()) + 1000);
    const button = name => page.getByRole('button',{name,exact:true});
    const middle = async node => {
      const {x,y,width,height} = await node.boundingBox();
      return [x + width / 2,y + height / 2];
    };
    const answers = await slowly(page);
    await button('Delete · Anchor').press('Enter');
    await page.clock.runFor(1000);
    const spot = await middle(button('Sold · Candle')), yes = await middle(page.locator('.ask .danger'));
    answers.hold();
    await page.mouse.move(...yes);
    await page.mouse.down();
    await page.mouse.up();
    await page.locator('.ask').waitFor({state:'detached'});
    await page.clock.runFor(60);
    for (let ms = 250; ms >= 0; ms -= 10) {
      await page.mouse.move(spot[0] + (yes[0] - spot[0]) * ms / 250,spot[1] + (yes[1] - spot[1]) * ms / 250);
      await page.clock.runFor(10);
    }
    await page.mouse.down();
    await page.mouse.up();
    answers.go();
    await page.locator('#said').getByText('Press again if you want “Sold · Egg cup”.').waitFor();
    assert.deepEqual(await did(),['Delete Anchor']);
  });

  test(name + ' · a hand gets what was there when they looked after the page made room and went back',async t => {
    const {page,url} = await open(t,engine,{viewport:{width:1100,height:500}},rooms);
    await page.clock.install();
    await page.clock.fastForward(1000);
    const {did} = await counting(page,url,false);
    await page.clock.pauseAt(await page.evaluate(() => Date.now()) + 1000);
    const next = page.getByRole('button',{name:/^Next month/});
    const room = page.getByRole('button',{name:'Clean · Crocus',exact:true});
    const top = () => page.evaluate(() => window.scrollY);
    await page.getByLabel('Note').fill('Back at six.');
    await page.evaluate(() => window.scrollTo(0,0));
    await page.clock.runFor(1000);
    const answers = await slowly(page);
    answers.hold();
    await page.getByLabel('Note').press('Enter');
    await next.evaluate(node => node.focus({preventScroll:true}));
    await page.evaluate(() => window.scrollTo(0,0));
    answers.go();
    await page.locator('#said').getByText('Back at six.').waitFor();
    assert.notEqual(await top(),0);
    await page.clock.runFor(1000);
    const {x,y,width,height} = await room.boundingBox();
    await next.press('Enter');
    await page.getByRole('heading',{name:'Month 2'}).waitFor();
    assert.equal(await top(),0);
    for (let far = 100; far >= 0; far -= 10) {
      await page.mouse.move(x + width / 2 - far,y + height / 2);
      await page.clock.runFor(10);
    }
    await page.mouse.down();
    await page.mouse.up();
    assert.deepEqual(await did(),['Write down','Month 2','Clean Crocus']);
  });

  test(name + ' · a hand doesn’t get another row because somebody else was quicker',async t => {
    const {page,url} = await open(t,engine,{},rooms);
    await page.clock.install();
    const {did} = await counting(page,url,false);
    await page.clock.pauseAt(await page.evaluate(() => Date.now()) + 1000);
    const clean = name => page.getByRole('button',{name:'Clean · ' + name,exact:true});
    const down = async (first, aim) => {
      const {x,y,width,height} = await aim.boundingBox();
      await page.mouse.move(x,y - 200);
      await theirs(url,first);
      await page.getByRole('button',{name:first,exact:true}).waitFor({state:'detached'});
      for (let i = 9; i >= 0; i--) {
        await page.mouse.move(x + width / 2,y + height / 2 - i * 20);
        if (i) await page.clock.runFor(50);
      }
      await page.mouse.down();
      await page.mouse.up();
    };
    const said = words => page.locator('#said').getByText(words).waitFor();
    await down('Clean · Anemone',clean('Crocus'));
    await said('Press again if you want “Clean · Daisy”.');
    assert.deepEqual(await did(),['Clean Anemone']);
    await page.clock.runFor(1000);
    // Below the last row there is something else by now.
    await down('Clean · Bluebell',clean('Heather'));
    await said(/^The page moved just then, so this press did nothing\.$/);
    assert.deepEqual(await did(),['Clean Bluebell']);
    await page.clock.runFor(1000);
    // What is folded away isn't in the way of what stays in its place.
    await page.setViewportSize({width:390,height:800});
    const folds = page.locator('#screen summary');
    for (let i = 0; i < 2; i++) {
      await folds.first().click();
      await page.clock.runFor(1000);
    }
    await down('Next month · Month 2',folds.last());
    assert.equal(await folds.last().evaluate(node => node.parentNode.open),true);
  });

  test(name + ' · what they press while the page looks again isn’t done later',async t => {
    const {page,url} = await open(t,engine,{},rooms);
    const {did} = await counting(page,url,false);
    let quicker = () => theirs(url,'Clean · Anemone'), go;
    const looks = new Promise(done => { go = done; });
    await page.route('**/api',async route => {
      if (route.request().postDataJSON().op !== 'change') await looks;
      else if (quicker) await quicker();
      quicker = undefined;
      return route.continue();
    });
    const clean = name => page.getByRole('button',{name:'Clean · ' + name,exact:true});
    const asked = page.waitForRequest(request => request.method() === 'POST' && request.postDataJSON().op === 'view');
    await clean('Anemone').click();
    await asked;
    await page.waitForTimeout(700);
    await clean('Daisy').click();
    go();
    await page.locator('#error').getByText('This page changed in the meantime').waitFor();
    await page.locator('#said').getByText('This wasn’t done: “Clean · Daisy”. Press it again if you still want that.').waitFor();
    await page.getByRole('button',{name:/^Next month/}).click();
    assert.deepEqual(await did(),['Clean Anemone','Month 2']);
  });

  test(name + ' · a click in a field that just slid away goes there, also with a mouse that rests',async t => {
    const {page,url} = await open(t,engine,{},rooms);
    const {did} = await counting(page,url,false);
    const note = page.getByLabel('Note');
    const {x,y,width,height} = await note.boundingBox();
    await page.mouse.click(x + width / 2,y + height / 2);
    await page.waitForTimeout(600);
    for (const name of ['Anemone','Bluebell']) {
      const button = page.getByRole('button',{name:'Clean · ' + name,exact:true});
      await button.press('Enter');
      await button.waitFor({state:'detached'});
    }
    for (const clickCount of [1,2]) {
      await page.mouse.down({clickCount});
      await page.mouse.up({clickCount});
    }
    await page.keyboard.type('Back at six.');
    assert.equal(await note.inputValue(),'Back at six.');
    // Later it is for what is there.
    await page.waitForTimeout(700);
    await page.mouse.down({clickCount:1});
    await page.mouse.up({clickCount:1});
    assert.notEqual(await page.evaluate(() => document.activeElement.dataset.field),'text');
    assert.deepEqual(await did(),['Clean Anemone','Clean Bluebell']);
  });

  test(name + ' · a press on the rim of a button counts',async t => {
    const {page,url} = await open(t,engine,{},rooms);
    const {did} = await counting(page,url,false);
    const button = page.getByRole('button',{name:/^Next month/});
    const done = [];
    for (const [side,across,down] of [['left',0,.5],['right',1,.5],['top',.5,0],['bottom',.5,1]]) {
      const {x,y,width,height} = await button.boundingBox();
      const inner = (from, size, part) => from + size * part + (part === 0 ? 1 : part === 1 ? -1 : 0);
      await page.mouse.move(inner(x,width,across),inner(y,height,down));
      await page.mouse.down();
      // It shrinks meanwhile.
      await page.waitForTimeout(200);
      await page.mouse.up();
      if ((await did()).length === 1) done.push(side);
      await page.mouse.move(5,5);
      await page.waitForTimeout(650);
    }
    assert.deepEqual(done,['left','right','top','bottom']);
    // Whoever goes away from it lets it be, also if the page changes meanwhile.
    const answers = await slowly(page);
    const leave = async node => {
      const {x,y,height} = await node.boundingBox();
      await page.mouse.move(x + 1,y + height / 2);
      await page.mouse.down();
      if (node !== button) {
        answers.go();
        await page.getByRole('heading',{name:'Month 6'}).waitFor();
      }
      await page.mouse.move(x - 12,y + height / 2);
      await page.mouse.up();
    };
    await leave(button);
    assert.deepEqual(await did(),[]);
    answers.hold();
    await button.click();
    await leave(page.getByRole('button',{name:'Clean · Crocus',exact:true}));
    assert.deepEqual(await did(),['Month 6']);
  });

  test(name + ' · the space bar counts as well if the page changes before it comes up',async t => {
    const {page,url} = await open(t,engine,{},rooms);
    const {did} = await counting(page,url,false);
    const answers = await slowly(page);
    await page.getByRole('button',{name:/^Next month/}).focus();
    answers.hold();
    await page.keyboard.press('Space');
    await page.keyboard.down('Space');
    answers.go();
    await page.getByRole('heading',{name:'Month 2'}).waitFor();
    await page.keyboard.up('Space');
    assert.deepEqual(await did(),['Month 2','Month 3']);
  });

  test(name + ' · a fold opens if the page changes while they press it, and not another one with that name',async t => {
    const {page,url} = await open(t,engine,{viewport:{width:1100,height:1400}},stock);
    const fold = name => item(page,name).locator('details');
    await fold('Bell').locator('summary').hover();
    await page.mouse.down();
    await theirs(url,'Sold · Fork');
    await item(page,'Fork').waitFor({state:'detached'});
    await page.mouse.up();
    await item(page,'Bell').locator('details[open]').waitFor();
    assert.equal(await page.locator('.table-row details[open]').count(),1);
    // Three quick ones open it, close it and open it again.
    const {press} = await counting(page,url,false);
    await press(fold('Candle').locator('summary'),3,120);
    assert.equal(await fold('Candle').evaluate(node => node.open),true);
  });

  test(name + ' · they hear that a button went while they pressed it, unless they did that themselves',async t => {
    const {page,url} = await open(t,engine,{},stock);
    const answers = await slowly(page);
    const sold = name => page.getByRole('button',{name:'Sold · ' + name,exact:true}), said = page.locator('#said');
    const hold = async (name, go) => {
      await sold(name).hover();
      await page.mouse.down();
      await go();
      await sold(name).waitFor({state:'detached'});
      await page.mouse.up();
    };
    await hold('Fork',() => theirs(url,'Sold · Fork'));
    await said.getByText('The page changed, so this wasn’t done: “Sold · Fork”.').waitFor();
    await page.getByRole('button',{name:'Close message'}).click();
    answers.hold();
    await sold('Bell').click();
    await hold('Bell',() => answers.go());
    await page.waitForTimeout(100);
    assert.equal(await said.textContent(),'');
  });

  test(name + ' · what came under a mouse that rests is there for them after a moment, also if the page changes again',async t => {
    const {page,url} = await open(t,engine,{},rooms);
    await page.clock.install();
    const {did} = await counting(page,url,false);
    await page.clock.pauseAt(await page.evaluate(() => Date.now()) + 1000);
    const clean = name => page.getByRole('button',{name:'Clean · ' + name,exact:true});
    const go = async name => {
      await theirs(url,'Clean · ' + name);
      await clean(name).waitFor({state:'detached'});
      await page.clock.runFor(700);
    };
    const press = async () => {
      await theirs(url,'Next month · Month ' + ++month);
      await page.getByRole('heading',{name:'Month ' + month,exact:true}).waitFor();
      await page.mouse.down();
      await page.mouse.up();
    };
    let month = 1;
    await clean('Bluebell').hover();
    await go('Anemone');
    await press();
    await clean('Crocus').waitFor({state:'detached'});
    assert.deepEqual(await did(),['Clean Anemone','Month 2','Clean Crocus']);
    // The mouse is on one field now, and on the next one when some rooms are gone.
    const [note,what,one,two] = await Promise.all([page.getByLabel('Note'),page.getByLabel('What'),clean('Bluebell'),clean('Daisy')].map(node => node.boundingBox()));
    const many = Math.round((what.y - note.y) / (two.y - one.y));
    const beside = what.y - note.y - many * (two.y - one.y);
    await page.mouse.move(note.x + 20,note.y + note.height / 2 + beside / 2);
    for (const name of ['Bluebell','Daisy','Edelweiss','Foxglove'].slice(0,many)) await go(name);
    await press();
    assert.equal(await page.evaluate(() => document.activeElement.dataset.field),'what');
  });

  test(name + ' · a field takes the cursor at once, and a form with what they typed there goes, whatever slid away',async t => {
    const {page,url} = await open(t,engine,{},rooms);
    await page.clock.install();
    const {did} = await counting(page,url,false);
    await page.clock.pauseAt(await page.evaluate(() => Date.now()) + 1000);
    const button = name => page.getByRole('button',{name,exact:true});
    const press = async clickCount => { await page.mouse.down({clickCount}); await page.mouse.up({clickCount}); };
    const under = () => page.evaluate(([x,y]) => document.elementFromPoint(x,y).closest('button,[data-field]')?.textContent,[x,y]);
    const {x,y} = await button('Clean · Heather').evaluate(node => {
      const {left,width,top,height} = node.getBoundingClientRect();
      return {x:left + width / 2,y:top + height / 2};
    });
    await page.mouse.move(x,y);
    await page.getByRole('button',{name:/^Next month/}).focus();
    await page.clock.runFor(1500);
    // It is above the field once two rooms are gone, and above the button of that
    // form after the next one.
    for (const name of ['Anemone','Bluebell']) {
      await theirs(url,'Clean · ' + name);
      await button('Clean · ' + name).waitFor({state:'detached'});
    }
    assert.equal(await under(),'');
    await press(1);
    await page.keyboard.type('Later');
    assert.equal(await page.getByLabel('Note').inputValue(),'Later');
    assert.equal(await page.locator('#said').textContent(),'');
    await button('Clean · Crocus').press('Enter');
    await button('Clean · Crocus').waitFor({state:'detached'});
    assert.equal(await under(),'Write down');
    await press(1);
    await page.locator('#screen').getByText('Later',{exact:true}).waitFor();
    assert.deepEqual(await did(),['Clean Anemone','Clean Bluebell','Clean Crocus','Write down']);
  });

  test(name + ' · a question that came up under their hand isn’t answered by the same hand',async t => {
    const {page,url} = await open(t,engine,phone,'tests/fixtures/pages/years.shr');
    const button = page.getByRole('button',{name:'Forget my answers'}), question = page.getByText('Forget all of them?');
    await button.evaluate(node => node.scrollIntoView({block:'center'}));
    const before = await button.boundingBox();
    await button.click();
    await question.waitFor();
    const answer = await button.boundingBox();
    await page.getByRole('button',{name:'Cancel'}).click();
    const spot = [answer.x + answer.width / 2,(Math.max(before.y,answer.y) + before.y + before.height) / 2];
    assert.ok(answer.y < before.y + before.height - 2,JSON.stringify([before,answer]));
    await page.clock.install();
    const click = async clickCount => {
      await page.clock.runFor(400);
      await page.mouse.down({clickCount});
      await page.mouse.up({clickCount});
    };
    await page.mouse.move(...spot);
    await page.clock.runFor(1000);
    for (const clickCount of [1,2,3]) await click(clickCount);
    assert.ok(await question.isVisible());
    const at = async () => (await send(url,'Demo lead',{op:'view',room:'main'})).body.at;
    assert.equal(await at(),0);
    await click(1);
    await question.waitFor({state:'detached'});
    while (await at() !== 1) await page.waitForTimeout(50);
  });

  test(name + ' · a finger gets what was there when they looked as well',async t => {
    const {page,url} = await open(t,engine,{hasTouch:true},rooms);
    await page.clock.install();
    const {did} = await counting(page,url,false,true), answers = await slowly(page);
    await page.clock.pauseAt(await page.evaluate(() => Date.now()) + 1000);
    const clean = name => page.getByRole('button',{name:'Clean · ' + name,exact:true});
    const down = async (first, then, late) => {
      const [one,two] = [await clean(first).boundingBox(),await clean(then).boundingBox()];
      await page.touchscreen.tap(one.x + 20,one.y + 20);
      await clean(first).waitFor({state:'detached'});
      await page.clock.runFor(late);
      await page.touchscreen.tap(two.x + 20,two.y + 20);
    };
    await down('Anemone','Crocus',100);
    await clean('Crocus').waitFor({state:'detached'});
    assert.deepEqual(await did(),['Clean Anemone','Clean Crocus']);
    await page.clock.runFor(1000);
    await down('Bluebell','Edelweiss',250);
    await page.locator('#said').getByText('Press again if you want “Clean · Foxglove”.').waitFor();
    assert.deepEqual(await did(),['Clean Bluebell']);
    // Two changes right after each other. What they saw is the page in between.
    await page.clock.runFor(1000);
    await clean('Daisy').tap();
    await clean('Daisy').waitFor({state:'detached'});
    await page.clock.runFor(250);
    const {x,y} = await clean('Gentian').boundingBox();
    await page.getByRole('button',{name:/^Undo/}).tap();
    await clean('Daisy').waitFor();
    await page.clock.runFor(120);
    await page.touchscreen.tap(x + 20,y + 20);
    await clean('Gentian').waitFor({state:'detached'});
    assert.deepEqual(await did(),['Clean Daisy','undone','Clean Gentian']);
    // A finger never comes down on the very same spot.
    await page.clock.runFor(1000);
    const daisy = await clean('Daisy').boundingBox();
    answers.hold();
    await page.touchscreen.tap(daisy.x + 20,daisy.y + 20);
    await page.clock.runFor(200);
    answers.go();
    await clean('Daisy').waitFor({state:'detached'});
    // One that comes from somewhere else has to wait a little longer.
    await page.clock.runFor(370);
    // Chromium counts taps by a clock of its own.
    await page.waitForTimeout(550);
    await page.touchscreen.tap(daisy.x + 30,daisy.y + 28);
    await clean('Edelweiss').waitFor({state:'detached'});
    await page.getByRole('button',{name:/^Undo/}).press('Enter');
    await clean('Edelweiss').waitFor();
    assert.deepEqual(await did(),['Clean Daisy','Clean Edelweiss','undone']);
    // One that only scrolled from there didn't press yet.
    await page.clock.runFor(1000);
    const spot = await clean('Foxglove').evaluate(node => {
      const {left,top} = node.getBoundingClientRect(), at = {clientX:left + 20,clientY:top + 20,pointerType:'touch',bubbles:true};
      for (const kind of ['pointerdown','pointercancel']) node.dispatchEvent(new PointerEvent(kind,at));
      return [left + 20,top + 20];
    });
    await page.touchscreen.tap(...spot);
    await clean('Foxglove').waitFor({state:'detached'});
    assert.deepEqual(await did(),['Clean Foxglove']);
    // It isn't there any more either, so the next time it comes down anew.
    await page.clock.runFor(1000);
    const there = await clean('Heather').evaluate(node => {
      const {left,top} = node.getBoundingClientRect(), at = {clientX:left + 20,clientY:top - 10,pointerType:'touch',bubbles:true};
      for (const kind of ['pointerdown','pointercancel']) document.body.dispatchEvent(new PointerEvent(kind,at));
      window.scrollBy(0,30);
      return [left + 20,top - 10];
    });
    await page.clock.runFor(1500);
    assert.equal(await page.evaluate(([x,y]) => document.elementFromPoint(x,y).closest('button')?.textContent,there),'Clean · Heather');
    await theirs(url,'Clean · Edelweiss');
    await clean('Edelweiss').waitFor({state:'detached'});
    await page.clock.runFor(100);
    await page.touchscreen.tap(...there);
    await clean('Heather').waitFor({state:'detached'});
    assert.deepEqual(await did(),['Clean Edelweiss','Clean Heather']);
  });

  test(name + ' · the page stays where they scrolled to while a form was being saved',async t => {
    const {page} = await open(t,engine,{viewport:{width:1100,height:500}},rooms);
    const answers = await slowly(page);
    const note = page.getByLabel('Note');
    await note.click({button:'right'});
    const send = async (words, how) => {
      await note.fill(words);
      answers.hold();
      await how();
      // Firefox brings the cursor into sight a moment after a key.
      await page.waitForTimeout(100);
      await page.evaluate(() => window.scrollTo(0,0));
      await page.mouse.move(300,300,{steps:9});
      answers.go();
      await page.locator('#screen').getByText(words,{exact:true}).waitFor();
      await page.locator('body:not(.saving)').waitFor();
      assert.deepEqual([await page.evaluate(() => window.scrollY),await note.evaluate(node => node === document.activeElement)],[0,true]);
    };
    await send('Back at six.',() => page.getByRole('button',{name:'Write down'}).click());
    await send('Back at ten.',() => page.keyboard.press('Enter'));
  });

  test(name + ' · the next draft isn’t approved by the same hand that approved the one before',async t => {
    const keys = [...members(),{...members()[2],id:'Rookie'}];
    const {url} = await start(t,{app:'tests/fixtures/pages/letters.shr',keys});
    for (const {id,key} of [keys[2],keys[4]]) {
      const {body} = await send(url,'Bearer ' + key,{op:'view',room:'main'});
      const action = {kind:'choose',choice:body.choices[id === 'Rookie' ? 1 : 0].number};
      assert.equal((await send(url,'Bearer ' + key,{op:'change',id,room:'main',at:body.at,action})).status,200);
    }
    const browser = await engine.launch();
    t.after(() => browser.close());
    const page = await browser.newPage();
    page.setDefaultTimeout(6000);
    await page.goto(url);
    await page.getByLabel('Your key').fill(keys[0].key);
    await page.keyboard.press('Enter');
    const approve = page.getByRole('button',{name:'Approve'});
    const drafts = page.locator('.review');
    await drafts.nth(1).waitFor();
    const {x,y,width,height} = await approve.first().boundingBox();
    await page.mouse.move(x + width / 2,y + height / 2);
    await page.waitForTimeout(700);
    for (const clickCount of [1,2,3]) {
      await page.mouse.down({clickCount});
      await page.mouse.up({clickCount});
      if (clickCount === 1) await drafts.nth(1).waitFor({state:'detached'});
    }
    await page.locator('#said').getByText('Press again if you want “Approve”.').waitFor();
    assert.equal(await drafts.count(),1);
    await page.waitForTimeout(350);
    await page.mouse.down({clickCount:4});
    await page.mouse.up({clickCount:4});
    await drafts.first().waitFor({state:'detached'});
  });

  test(name + ' · a question that stays doesn’t take the cursor from where they went on',async t => {
    const {page} = await open(t,engine,{},rooms);
    await page.getByRole('button',{name:'Clean · Anemone',exact:true}).click();
    const fold = page.locator('#screen summary').first();
    await fold.click();
    await page.getByRole('button',{name:/^Keep/}).first().click();
    const note = page.getByLabel('Note');
    for (const words of ['One','Two']) {
      await note.focus();
      await page.keyboard.type(words);
      await page.keyboard.press('Enter');
      await page.locator('#screen').getByText(words,{exact:true}).first().waitFor();
      assert.deepEqual([await page.locator('.ask').count(),await note.evaluate(node => node === document.activeElement)],[1,true]);
    }
    const add = page.getByRole('button',{name:/^Add 1/}).first();
    await add.focus();
    for (let i = 0; i < 3; i++) await page.keyboard.press('Enter');
    await page.locator('body:not(.saving)').waitFor();
    assert.deepEqual([await page.locator('.ask').count(),await add.evaluate(node => node === document.activeElement)],[1,true]);
    // Enter that is held closes a fold once, and an arrow goes on down the page.
    const hold = async (key, times) => {
      for (let i = 0; i < times; i++) {
        await page.keyboard.down(key);
        await page.waitForTimeout(40);
      }
      await page.keyboard.up(key);
    };
    await fold.focus();
    await hold('Enter',4);
    assert.equal(await page.locator('#screen details').first().evaluate(node => node.open),false);
    await page.setViewportSize({width:1100,height:300});
    await add.focus();
    const from = await page.evaluate(() => window.scrollY);
    await hold('ArrowDown',8);
    await page.waitForFunction(from => window.scrollY > from + 100,from);
  });

  test(name + ' · a run in a file counts presses in the same way',async t => {
    const browser = await engine.launch();
    t.after(() => browser.close());
    const page = await browser.newPage({viewport:{width:1100,height:800}});
    await page.goto(pathToFileURL(roomsFile()).href);
    const done = async () => (await page.locator('.checkpoints .point').allTextContents()).slice(1);
    const press = async (label, clickCounts, gap) => {
      const button = page.locator('#screen').getByRole('button',{name:new RegExp('^' + label)}).first();
      const {x,y,width,height} = await button.boundingBox();
      await page.mouse.move(x + width / 2,y + height / 2);
      await page.waitForTimeout(700);
      for (const clickCount of clickCounts) {
        await page.mouse.down({clickCount});
        await page.mouse.up({clickCount});
        await page.waitForTimeout(gap);
      }
    };
    await page.getByRole('heading',{name:'Month 1'}).waitFor();
    await press('Next month',[1,2,3,4],60);
    await page.getByRole('heading',{name:'Month 5'}).waitFor();
    await press('Clean',[1,2],60);
    assert.deepEqual(await done(),[...Array(4).fill('Next month'),'Clean']);
    await press('Clean',[1,1],60);
    const said = page.locator('#said');
    await said.getByText('so this press did nothing. Press again if you want “Clean · Crocus”.').waitFor();
    await press('Add 1',[1,2,3],0);
    assert.deepEqual((await done()).slice(4),['Clean','Clean','Add 1','Add 1','Add 1']);
  });

  test(name + ' · the cursor stays where one press left it, whatever the second half lands on',async t => {
    const {page,url} = await open(t,engine,{},rooms);
    const {press,did} = await counting(page,url,false);
    const cursor = () => page.evaluate(() => {
      const node = document.activeElement;
      return node.tagName + ' ' + (node.getAttribute('aria-label') ?? node.textContent).slice(0,40);
    });
    for (const button of ['Next month','Add 1','Copy','Undo','Keep']) {
      if (button === 'Keep') await page.locator('#screen summary').first().click();
      await press(button,1,0);
      await did();
      const once = await cursor();
      await press(button === 'Keep' ? 'Cancel' : 'Undo',1,0);
      await did();
      await page.mouse.move(5,5);
      await press(button,2,120);
      await did();
      assert.equal((await cursor()).replace(/\d+/g,'#'),once.replace(/\d+/g,'#'),button);
      if (button === 'Keep') await page.locator('.ask').getByText('Keep “').waitFor();
    }
  });

  test(name + ' · a form that says something new always goes, and a key counts each time',async t => {
    const {page,url} = await open(t,engine,{},rooms);
    const {press,did} = await counting(page,url,false);
    const note = page.getByRole('form',{name:'Write down'}), text = note.getByLabel('Note');
    const submit = note.getByRole('button');
    await submit.scrollIntoViewIfNeeded();
    const {x,y,width,height} = await submit.boundingBox();
    // Their hands are quicker than half a second, and the mouse stays there.
    await page.mouse.move(x + width / 2,y + height / 2);
    for (const [i,words] of ['One','Two','Three'].entries()) {
      await text.fill(words);
      await page.mouse.down({clickCount:i + 1});
      await page.mouse.up({clickCount:i + 1});
    }
    await page.locator('#screen').getByText('Three',{exact:true}).waitFor();
    assert.deepEqual(await did(),['Write down','Write down','Write down']);
    const {body} = await send(url,'Demo lead',{op:'view',room:'main'});
    assert.deepEqual(body.elements.map(({text}) => text).slice(-5,-2),['One','Two','Three']);
    // That goes once, also if the form says something by itself after that.
    await page.getByRole('form',{name:'Order'}).getByLabel('What').fill('soap');
    await press('Order',3,120);
    await page.locator('#screen').getByText('Order soap',{exact:true}).waitFor();
    assert.deepEqual(await did(),['Order']);

    // What they press and send while something is being saved goes in that order.
    const answers = await slowly(page);
    answers.hold();
    await page.getByRole('button',{name:'Clean · Bluebell'}).click();
    await page.getByRole('button',{name:/^Next month/}).click();
    await text.fill('Four');
    await text.press('Enter');
    await page.getByRole('button',{name:'Clean · Daisy'}).click();
    await text.fill('Five');
    await text.press('Enter');
    answers.go();
    await page.locator('#screen').getByText('Five',{exact:true}).waitFor();
    assert.deepEqual(await did(),['Clean Bluebell','Month 2','Write down','Clean Daisy','Write down']);

    // Each Enter is for the page that the one before it left. Held down, it is one.
    answers.hold();
    const next = page.getByRole('button',{name:/^Next month/});
    await next.focus();
    for (let i = 0; i < 3; i++) await page.keyboard.press('Enter');
    answers.go();
    await page.getByRole('heading',{name:'Month 5'}).waitFor();
    assert.deepEqual(await did(),['Month 3','Month 4','Month 5']);
    assert.ok(await next.evaluate(node => node === document.activeElement));
    await page.keyboard.down('Enter');
    for (let i = 0; i < 3; i++) await page.keyboard.down('Enter');
    await page.keyboard.up('Enter');
    await page.getByRole('heading',{name:'Month 6'}).waitFor();
    await page.waitForTimeout(200);
    assert.deepEqual(await did(),['Month 6']);
    await press('Next month',1,0);
    assert.deepEqual(await did(),['Month 7']);
  });

  test(name + ' · nothing is done to what slides under a mouse that rests',async t => {
    const {page,url} = await open(t,engine);
    const answers = await slowly(page);
    const at = async () => (await send(url,'Demo lead',{op:'view',room:'main'})).body.at;
    const paid = what => page.getByRole('button',{name:'Paid · ' + what});
    const under = () => page.evaluate(([x,y]) => document.elementFromPoint(x,y).closest('button')?.textContent,spot);
    let spot;
    const goTo = async button => {
      await button.scrollIntoViewIfNeeded();
      const {x,y,width,height} = await button.boundingBox();
      spot = [x + width / 2,y + height / 2];
      await page.mouse.move(...spot,{steps:4});
    };
    const click = async () => { await page.mouse.down(); await page.mouse.up(); };
    // It took a while, so they press again, and once more when the next one is there.
    await paid('a chair').evaluate(node => node.scrollIntoView({block:'center'}));
    await goTo(paid('a chair'));
    answers.hold();
    await click();
    await page.waitForTimeout(700);
    await click();
    answers.go();
    await line(page,'a chair').waitFor({state:'detached'});
    const next = await under();
    assert.match(next,/^Paid · /);
    await click();
    await page.waitForTimeout(300);
    assert.equal(await under(),next);
    assert.equal(await at(),1);
    // By now they can have seen it.
    await page.waitForTimeout(500);
    await click();
    await page.waitForFunction(text => ![...document.querySelectorAll('button')].some(node => node.textContent === text),next);
    assert.equal(await at(),2);
    // A key has rules of its own.
    const focused = paid('a desk');
    await focused.focus();
    await page.keyboard.press('Enter');
    await line(page,'a desk').waitFor({state:'detached'});
    assert.equal(await at(),3);

    // Whoever goes down the list gets what they went to, also if the list moves
    // before they press, or while they do.
    for (const [first,then,down] of [['a bench','a stool',false],['a bed','a box',true]]) {
      const before = await at();
      answers.hold();
      await paid(first).evaluate(node => node.scrollIntoView({block:'center'}));
      await goTo(paid(first));
      await click();
      await goTo(paid(then));
      if (down) await page.mouse.down();
      answers.go();
      await line(page,first).waitFor({state:'detached'});
      if (!down) await page.mouse.down();
      await page.mouse.up();
      await line(page,then).waitFor({state:'detached'});
      await page.waitForTimeout(300);
      assert.equal(await at(),before + 2);
    }
  });

  test(name + ' · whoever ticks off the top of a list at a calm pace gets each of them',async t => {
    const {page,url} = await open(t,engine,{hasTouch:true},rooms);
    await page.waitForTimeout(700);
    await page.clock.install();
    const {did} = await counting(page,url,false);
    await page.clock.pauseAt(await page.evaluate(() => Date.now()) + 1000);
    const clean = name => page.getByRole('button',{name:'Clean · ' + name,exact:true});
    const gone = name => clean(name).waitFor({state:'detached'});
    const told = async name => {
      await page.locator('#said').getByText('Press again if you want “Clean · ' + name + '”.').waitFor();
      await page.clock.runFor(1000);
    };
    const {x,y,width,height} = await clean('Anemone').boundingBox(), spot = [x + width / 2,y + height / 2];
    const mouse = async (clickCount = 1) => { await page.mouse.down({clickCount}); await page.mouse.up({clickCount}); };
    const finger = async () => {
      // Chromium counts taps by a clock of its own.
      await page.waitForTimeout(550);
      await page.touchscreen.tap(...spot);
    };
    await page.mouse.move(...spot);
    await mouse();
    await gone('Anemone');
    for (const [name,press,pace] of [['Bluebell',mouse,360],['Crocus',finger,550]]) {
      await page.clock.runFor(pace);
      await press();
      await gone(name);
    }
    assert.deepEqual(await did(),['Clean Anemone','Clean Bluebell','Clean Crocus']);
    // Nobody has seen the next one yet.
    await page.clock.runFor(300);
    await mouse();
    await told('Daisy');
    await mouse();
    await gone('Daisy');
    // The computer says that these belong to the press before.
    for (const clickCount of [2,3]) {
      await page.clock.runFor(450);
      await mouse(clickCount);
    }
    await told('Edelweiss');
    assert.deepEqual(await did(),['Clean Daisy']);
    // Somebody else took this one away.
    await theirs(url,'Clean · Edelweiss');
    await gone('Edelweiss');
    await page.clock.runFor(550);
    await mouse();
    await told('Foxglove');
    // And this one right after they took one away themselves.
    await mouse();
    await gone('Foxglove');
    await page.clock.runFor(100);
    await theirs(url,'Clean · Gentian');
    await gone('Gentian');
    await page.clock.runFor(450);
    await mouse();
    await told('Heather');
    assert.deepEqual(await did(),['Clean Edelweiss','Clean Foxglove','Clean Gentian']);
  });

  test(name + ' · whoever ticks off a list doesn’t get a later row because somebody else took the next one',async t => {
    const {page,url} = await open(t,engine,{},rooms);
    await page.waitForTimeout(700);
    await page.clock.install();
    const {did} = await counting(page,url,false), answers = await slowly(page);
    await page.clock.pauseAt(await page.evaluate(() => Date.now()) + 1000);
    const clean = name => page.getByRole('button',{name:'Clean · ' + name,exact:true});
    const {x,y,width,height} = await clean('Anemone').boundingBox();
    const press = async () => { await page.mouse.down(); await page.mouse.up(); };
    await page.mouse.move(x + width / 2,y + height / 2);
    // Both are gone when the answer comes.
    answers.hold();
    await press();
    while ((await send(url,'Demo lead',{op:'view',room:'main'})).body.at < 1) await page.waitForTimeout(20);
    await theirs(url,'Clean · Bluebell');
    answers.go();
    await clean('Bluebell').waitFor({state:'detached'});
    await page.clock.runFor(450);
    await press();
    await page.locator('#said').getByText('Press again if you want “Clean · Crocus”.').waitFor();
    assert.deepEqual(await did(),['Clean Anemone','Clean Bluebell']);
  });

  test(name + ' · another button in the next row has to be seen first',async t => {
    const {page,url} = await open(t,engine,{},'tests/fixtures/pages/shelf.shr');
    const book = name => page.locator('.panel',{has:page.getByRole('heading',{name,exact:true})});
    for (const title of ['Emma','Ivanhoe']) {
      await page.getByLabel('Title').fill(title);
      await page.getByLabel('Title').press('Enter');
      await book(title).waitFor();
    }
    await book('Ivanhoe').getByRole('button',{name:/^Lend/}).press('Enter');
    await book('Ivanhoe').getByRole('button',{name:/^It is back/}).waitFor();
    await page.waitForTimeout(700);
    await page.clock.install();
    const {did} = await counting(page,url,false);
    await page.clock.pauseAt(await page.evaluate(() => Date.now()) + 1000);
    const {x,y,height} = await book('Emma').getByRole('button',{name:/^Give away/}).boundingBox();
    const press = async () => { await page.mouse.down(); await page.mouse.up(); };
    await page.mouse.move(x + 8,y + height / 2);
    await press();
    await book('Emma').waitFor({state:'detached'});
    await page.clock.runFor(450);
    await press();
    await page.locator('#said').getByText('Press again if you want “It is back · Ivanhoe”.').waitFor();
    assert.deepEqual(await did(),['Give away Emma']);
  });

  test(name + ' · what the page says doesn’t get a press from a hand that was there before it',async t => {
    const {page} = await open(t,engine,{...phone,viewport:{width:390,height:600}},rooms);
    await page.waitForTimeout(700);
    await page.clock.install();
    await page.clock.pauseAt(await page.evaluate(() => Date.now()) + 1000);
    const said = page.locator('#said'), show = said.getByRole('button',{name:'Show'});
    const copy = async () => {
      await page.locator('#screen').getByRole('button',{name:'Copy'}).first().press('Enter');
      await show.waitFor();
    };
    await copy();
    const {x,y,width,height} = await show.boundingBox(), spot = [x + width / 2,y + height / 2];
    const close = () => page.getByRole('button',{name:'Close message'}).press('Enter');
    await close();
    const tap = () => page.touchscreen.tap(...spot);
    const hands = [[tap,tap],[
      async () => { await page.mouse.move(5,5); await page.mouse.move(...spot); },
      async () => { await page.mouse.down(); await page.mouse.up(); }
    ]];
    for (const [rest,press] of hands) for (const late of [700,1900,2100]) {
      await page.evaluate(() => window.scrollTo(0,0));
      await page.waitForTimeout(100);
      await rest();
      await page.clock.runFor(1000);
      await copy();
      await page.clock.runFor(late);
      // Chromium counts taps by a clock of its own.
      await page.waitForTimeout(550);
      await press();
      if (late < 2000) {
        await said.getByText('The page moved just then, so this press did nothing. Press again if you want “Show”.').waitFor();
        await close();
      } else await show.waitFor({state:'detached'});
    }
  });

  test(name + ' · nothing is done to what slides after the wheel brought them there',async t => {
    const {page,url} = await open(t,engine);
    const at = async () => (await send(url,'Demo lead',{op:'view',room:'main'})).body.at;
    const box = () => page.getByRole('button',{name:'Paid · a shelf'}).boundingBox();
    const {x,y,width,height} = await box(), spot = [x + width / 2,400];
    const under = () => page.evaluate(([x,y]) => document.elementFromPoint(x,y).closest('button')?.textContent,spot);
    const click = async () => { await page.mouse.down(); await page.mouse.up(); };
    await page.mouse.move(...spot);
    await page.mouse.wheel(0,Math.round(y + height / 2 - 400));
    await page.waitForTimeout(1200);
    assert.equal(await under(),'Paid · a shelf');
    await payToo(url,'a chair');
    await line(page,'a chair').waitFor({state:'detached'});
    const next = await under();
    assert.match(next,/^Paid · (?!a shelf)/);
    await click();
    await page.waitForTimeout(300);
    assert.equal(await at(),1);
    // By now they can have seen it.
    await page.waitForTimeout(500);
    await click();
    await page.getByRole('button',{name:next,exact:true}).waitFor({state:'detached'});
    assert.equal(await at(),2);
  });

  test(name + ' · the same button stays under a mouse that rests, whatever the page says',async t => {
    const {page,url} = await open(t,engine);
    const press = async () => { await page.mouse.down(); await page.mouse.up(); };
    const under = ([x,y]) => page.evaluate(([x,y]) => document.elementFromPoint(x,y).closest('button')?.textContent,[x,y]);
    const middle = async button => {
      const {x,y,width,height} = await button.boundingBox();
      return [x + width / 2,y + height / 2];
    };
    const at = number => page.locator('.step').getByText('Step 0' + number).waitFor();
    // Each says something, and that takes room where the page was.
    for (const [i,what] of ['a vase','a rug','a clock'].entries()) {
      await add(page,what,'0');
      await at(i + 1);
    }
    await page.locator('#said').getByText('This one is for free.').waitFor();
    // Undo is at the top of the page. They go back three times, and don't move.
    const undo = page.getByRole('button',{name:/^Undo /});
    const spot = await middle(undo);
    await page.mouse.move(...spot);
    for (let i = 4; i < 7; i++) {
      assert.match(await under(spot),/^Undo /);
      await press();
      await at(i);
      await page.locator('#said').getByText('Undid: Add a job').waitFor();
      await page.waitForTimeout(700);
    }
    const {history} = (await send(url,'Demo lead',{op:'view',room:'main'})).body;
    assert.deepEqual(history.slice(-3).map(({kind}) => kind),['undone','undone','undone']);
  });

  test(name + ' · nothing is done to what slides when the page gets shorter by itself',async t => {
    const {page,url} = await open(t,engine,{viewport:{width:1100,height:460}},stock);
    await page.clock.install();
    const at = async () => (await send(url,'Demo lead',{op:'view',room:'main'})).body.at;
    await page.getByLabel('Name',{exact:true}).fill('Abacus');
    await page.keyboard.press('Enter');
    await page.locator('#said').getByText('New: Abacus').waitFor();
    // The page is at its end, and the mouse rests on a row there.
    await page.evaluate(() => window.scrollTo(0,document.documentElement.scrollHeight));
    const {x,y,width,height} = await page.getByRole('button',{name:'Sold · Fork'}).boundingBox();
    const spot = [x + width / 2,y + height / 2];
    const under = () => page.evaluate(([x,y]) => document.elementFromPoint(x,y).closest('button')?.textContent,spot);
    await page.mouse.move(...spot);
    assert.equal(await under(),'Sold · Fork');
    for (let i = 0; i < 80 && await page.locator('#said').textContent(); i++) await page.clock.runFor(250);
    assert.equal(await page.locator('#said').textContent(),'');
    // Another row lies there now, and nobody has seen that yet.
    assert.match(await under(),/^Sold · (?!Fork)/);
    await page.mouse.down();
    await page.mouse.up();
    assert.equal(await at(),1);
    await page.clock.runFor(1000);
    const next = await under();
    await page.mouse.down();
    await page.mouse.up();
    await page.getByRole('button',{name:next,exact:true}).waitFor({state:'detached'});
    assert.equal(await at(),2);
  });

  test(name + ' · a question stays while the press before it is being saved, and nothing lies over it',async t => {
    const {page} = await open(t,engine,phone);
    let save;
    const saving = new Promise(done => { save = done; });
    await page.route('**/api',async route => {
      if (route.request().postDataJSON().op === 'change') await saving;
      return route.continue();
    });
    const ask = page.locator('.ask');
    const answer = name => ask.getByRole('button',{name});
    const place = async () => (await answer('Delete').boundingBox()).y;
    await page.getByRole('button',{name:'Paid · a table'}).click();
    await page.getByRole('button',{name:'Delete · a bench'}).click();
    await ask.getByText('Delete a bench?').waitFor();
    const before = await place();
    save();
    await line(page,'a table').waitFor({state:'detached'});
    await ask.getByText('Delete a bench?').waitFor();
    assert.ok(Math.abs(await place() - before) < 2,'it moved');
    assert.equal((await cursor(page)).name,'Cancel');
    await answer('Cancel').click();
    assert.equal((await cursor(page)).name,'Delete · a bench');

    // They made something that ended up far below, and closed what was said.
    await add(page,'a rug');
    await page.locator('#said').getByRole('button',{name:'Show'}).waitFor();
    const remove = page.getByRole('button',{name:'Delete · a shelf'});
    await remove.evaluate(node => scrollBy(0,node.getBoundingClientRect().bottom - innerHeight + 110));
    await remove.click();
    const [notice,button] = [await box(page,'notices'),await answer('Delete').boundingBox()];
    assert.ok(notice.height > 20 && button.y + button.height <= notice.top,JSON.stringify([notice,button]));
    await answer('Delete').click();
    await line(page,'a shelf').waitFor({state:'detached'});
  });

  test(name + ' · nothing lies over a question, and Escape and Cancel take it back',async t => {
    const {page,url} = await open(t,engine);
    const ask = page.locator('.ask');
    const free = async () => assert.deepEqual(await page.evaluate(() => {
      const within = (node, {x,y,width,height}) => node.contains(document.elementFromPoint(x + width / 2,y + height / 2));
      const node = document.querySelector('.ask'), {top,bottom} = node.getBoundingClientRect();
      const parts = [...node.querySelectorAll('.question,button')].filter(part => !within(part,part.getBoundingClientRect()));
      return [top >= 0 && bottom <= innerHeight,parts.map(part => part.textContent)];
    }),[true,[]]);
    const jobs = ['a table','a lamp','a bench','a stool','a desk','a bed'];
    for (const personal of [false,true]) {
      await page.evaluate(personal => document.body.classList.toggle('personal',personal),personal);
      // The last one is how much fits in a small window at 200 %.
      for (const [width,height] of [[1100,800],[420,700],[550,400]]) {
        await page.setViewportSize({width,height});
        const remove = page.getByRole('button',{name:'Delete · a shelf',exact:true});
        // Opens it right above what the page says.
        const question = async () => {
          await remove.evaluate(node => {
            const bar = [...document.querySelectorAll('.personal footer,#notices')].find(node => node.offsetHeight);
            scrollBy(0,node.getBoundingClientRect().bottom + 8 - (bar?.getBoundingClientRect().top ?? innerHeight));
          });
          await remove.click();
          await ask.getByText('Delete a shelf?').waitFor();
          await free();
        };
        const back = async () => {
          await ask.waitFor({state:'detached'});
          assert.deepEqual(await cursor(page),{name:'Delete · a shelf',covered:false});
        };
        await add(page,'a rug','0');
        await page.locator('#said').getByText('This one is for free.').waitFor();
        await question();
        // They clicked beside it first.
        await ask.locator('.question').click();
        await page.keyboard.press('Escape');
        await back();
        await page.getByRole('button',{name:'Close message'}).first().click();

        // Somebody else does something else while it is open.
        await question();
        const job = jobs.shift(), news = page.waitForResponse(answer => answer.url().endsWith('/api'));
        await payToo(url,job);
        await news;
        await page.waitForTimeout(100);
        await free();
        assert.deepEqual([await line(page,job).count(),await page.locator('#refresh').textContent()],[1,'']);
        await ask.getByRole('button',{name:'Cancel'}).click();
        await back();
        // Nothing holds it up now, so the page takes that in.
        await line(page,job).waitFor({state:'detached'});
      }
    }
    assert.ok(await line(page,'a shelf').isVisible());
  });

  test(name + ' · a question about a row of a table stays during a save too',async t => {
    const {page,url} = await open(t,engine,{},stock);
    const answers = await slowly(page);
    const press = name => page.getByRole('button',{name,exact:true}).click();
    const ask = page.locator('.ask');
    answers.hold();
    await press('Sold · Anchor');
    await press('Delete · Bell');
    answers.go();
    await item(page,'Anchor').waitFor({state:'detached'});
    await ask.getByText('Delete Bell?').waitFor();
    assert.equal(await page.locator('#error').textContent(),'');
    assert.equal((await cursor(page)).name,'Cancel');
    await press('Delete');
    await item(page,'Bell').waitFor({state:'detached'});
    assert.deepEqual([await cells(url,'Bell'),(await cells(url,'Candle')).length],[[],1]);
  });

  test(name + ' · a question comes back where others do the same, and in a form that nobody typed in',async t => {
    const {page,url} = await open(t,engine,{},'tests/fixtures/pages/months.shr');
    const answers = await slowly(page);
    const press = name => page.getByRole('button',{name,exact:true}).click();
    const ask = page.locator('.ask'), month = number => page.getByRole('heading',{name:'Month ' + number,exact:true}).waitFor();
    // The month before is June too, and then it isn't.
    for (const [name,question,next] of [['Back to June','Back to June?',8],['Count on','Count on?',9]]) {
      answers.hold();
      await press('Next month');
      await press(name);
      answers.go();
      await month(next);
      await ask.getByText(question).waitFor();
      assert.deepEqual([await page.locator('#said').textContent(),(await cursor(page)).name],['','Cancel']);
    }
    await ask.getByRole('button',{name:'Count on'}).click();
    await page.locator('.step').getByText('Step 03',{exact:true}).waitFor();
    assert.equal((await send(url,'Demo lead',{op:'view',room:'main'})).body.history.at(-1).filled,'How many: 10');
    assert.equal(await ask.count(),0);
  });

  test(name + ' · a press on top of one that the clock held up is done as well',async t => {
    const {page} = await open(t,engine);
    let minute, pressed;
    await page.route('**/api',async route => {
      const {op,at} = route.request().postDataJSON();
      // A page that shows the time is read again when it is a minute later.
      if (op === 'change' && !minute) {
        minute = true;
        return route.fulfill({status:409,json:{code:'stale_checkpoint',error:'The page changed with the time.',revision:at}});
      }
      if (op === 'view' && minute && !pressed) {
        pressed = true;
        await page.getByRole('button',{name:'Paid · a table'}).click();
      }
      return route.continue();
    });
    await page.getByRole('button',{name:'Paid · a chair'}).click();
    await line(page,'a table').waitFor({state:'detached'});
    assert.equal(await line(page,'a chair').count(),0);
    assert.ok(pressed);
  });

  test(name + ' · an entry that waited takes nothing back, and never goes on a page they haven’t seen',async t => {
    const {page,url} = await open(t,engine,{},stock);
    const answers = await slowly(page);
    const add = page.getByRole('form',{name:'Add an item'}), keys = page.keyboard;
    const change = (name, label) => page.getByRole('form',{name:'Save ' + name}).getByLabel(label);
    const waiting = page.locator('#waiting');

    // The number that the page suggests goes on counting.
    answers.hold();
    await add.getByLabel('Name').click();
    for (const name of ['Gong','Harp']) {
      await keys.type(name);
      await keys.press('Enter');
    }
    answers.go();
    await item(page,'Harp').waitFor();
    assert.deepEqual([await cells(url,'Gong'),await cells(url,'Harp')],[['Gong | 1.00 | 7 | '],['Harp | 1.00 | 8 | ']]);

    // Twice in the form of one row. The second one leaves what the first one did.
    await item(page,'Bell').getByText('Change').click();
    answers.hold();
    await change('Bell','Note').fill('Copper');
    await keys.press('Enter');
    await change('Bell','New price').fill('11.00');
    await keys.press('Enter');
    answers.go();
    await item(page,'Bell').getByRole('cell',{name:'11.00'}).waitFor();
    assert.deepEqual(await cells(url,'Bell'),['Bell | 11.00 | 1 | Copper']);

    // Somebody else changes that row in between. They look at it first.
    answers.hold();
    await add.getByLabel('Name').fill('Iron');
    await keys.press('Enter');
    await item(page,'Drum').getByText('Change').click();
    await change('Drum','Note').fill('Loud');
    await keys.press('Enter');
    const {body} = await send(url,'Demo teammate',{op:'view',room:'main'});
    const {number} = body.choices.find(({label}) => label === 'Save Drum');
    await send(url,'Demo teammate',{op:'change',id:'other',room:'main',at:body.at,
      action:{kind:'choose',choice:number,fields:{name:'Drum',cents:99900,stock:1,note:null}}});
    answers.go();
    await waiting.getByText('This page changed in the meantime. Not saved yet: “Loud”').waitFor();
    assert.deepEqual(await cells(url,'Drum'),['Drum | 999.00 | 1 | ']);
    await waiting.getByRole('button',{name:'Save now'}).click();
    await item(page,'Drum').getByRole('cell',{name:'Loud'}).waitFor();
    assert.deepEqual(await cells(url,'Drum'),['Drum | 999.00 | 1 | Loud']);

    // Somebody else takes the row away. Its form is gone, and that doesn't hold
    // up what comes after it.
    const other = async (label, detail) => {
      const {body} = await send(url,'Demo teammate',{op:'view',room:'main'});
      const {number} = body.choices.find(choice => choice.label === label && choice.detail === detail);
      await send(url,'Demo teammate',{op:'change',id:label + detail,room:'main',at:body.at,action:{kind:'choose',choice:number}});
    };
    answers.hold();
    await add.getByLabel('Name').fill('Jar');
    await keys.press('Enter');
    await item(page,'Fork').getByText('Change').click();
    await change('Fork','Note').fill('Bent');
    await keys.press('Enter');
    await add.getByLabel('Name').fill('Kite');
    await keys.press('Enter');
    await other('Delete','Fork');
    answers.go();
    // One thing at a time, and the other one after that.
    await page.locator('#lost').getByText('You typed “Note: Bent” in a form that is gone.').waitFor();
    assert.equal(await waiting.isVisible(),false);
    await page.locator('#lost').getByRole('button',{name:'Close message'}).click();
    assert.equal(await waiting.locator('p').innerText(),'This page changed in the meantime. Not saved yet: “Kite”');
    await waiting.getByRole('button',{name:'Save now'}).focus();
    await keys.press('Enter');
    await item(page,'Kite').waitFor();
    assert.equal(await waiting.textContent(),'');
    assert.equal(await page.evaluate(() => document.activeElement.id),'content');
  });

  test(name + ' · what they sent stays in sight until the page has it, and can be told from what they type next',async t => {
    const {page,url} = await open(t,engine,{},'tests/fixtures/pages/book.shr');
    const answers = await slowly(page), keys = page.keyboard;
    const details = page.getByRole('form',{name:'Save your details'}), hours = page.getByRole('form',{name:'Add hours'});
    const says = form => form.locator('[data-field]').evaluateAll(nodes => nodes.map(node => node.value || node.placeholder));
    const saving = () => page.locator('#connection').getByText('Saving').waitFor();
    const me = async () => Object.values((await send(url,'Demo lead',{op:'view',room:'main'})).body.choices[0].fields).map(field => field.default);
    const lines = () => page.locator('#screen').getByText(/ at \d+$/).allTextContents();
    const step = number => page.locator('.step').getByText('Step 0' + number).waitFor();

    // The first time, when all of it was empty, and then when one of them changes.
    answers.hold();
    await details.getByLabel('Name').click();
    for (const text of ['Anna','Dam 1','Delft']) {
      await keys.type(text);
      if (text !== 'Delft') await keys.press('Tab');
    }
    await keys.press('Enter');
    await saving();
    assert.deepEqual(await says(details),['Anna','Dam 1','Delft']);
    // A second Enter is a slip.
    await keys.press('Enter');
    await page.waitForTimeout(400);
    assert.deepEqual(await says(details),['Anna','Dam 1','Delft']);
    assert.equal(await page.locator('#waiting').textContent(),'');
    // What they type now doesn't end up behind it.
    await keys.type('Bo');
    assert.deepEqual(await says(details),['Bo','Dam 1','Delft']);
    await keys.press('Backspace');
    await keys.press('Backspace');
    answers.go();
    await step(1);
    assert.deepEqual(await says(details),['Anna','Dam 1','Delft']);
    answers.hold();
    await details.getByLabel('Street').fill('Kade 2');
    await keys.press('Enter');
    await saving();
    assert.deepEqual(await says(details),['Anna','Kade 2','Delft']);
    // They go back to what it was. That is another change, and it waits.
    await details.getByLabel('Street').fill('Dam 1');
    await keys.press('Enter');
    await page.locator('#waiting').getByText('Next: “Dam 1”').waitFor();
    assert.deepEqual(await says(details),['Anna','Dam 1','Delft']);
    answers.go();
    await step(3);
    assert.deepEqual(await me(),['Anna','Dam 1','Delft']);

    // A refusal. Nothing of it is saved, so nobody can close the window on it.
    answers.hold();
    await details.getByLabel('City').fill('Nowhere');
    await keys.press('Enter');
    await saving();
    answers.go();
    await page.getByText('There is no such city.').waitFor();
    assert.deepEqual(await says(details),['Anna','Dam 1','Nowhere']);
    const asks = () => page.evaluate(() => !dispatchEvent(new Event('beforeunload',{cancelable:true})));
    assert.equal(await asks(),true);
    await details.getByLabel('City').fill('Delft');
    assert.equal(await asks(),false);

    // Each field suggests something. What they type next counts, also if it says
    // what was just sent, and the rest follows the page.
    answers.hold();
    await hours.getByLabel('Minutes').fill('90');
    await keys.press('Enter');
    await saving();
    assert.deepEqual(await says(hours),['Painting','90','40']);
    const instead = async text => {
      await page.evaluate(() => document.activeElement.select());
      await keys.type(text);
    };
    await hours.getByLabel('What').click();
    await instead('Tiling');
    await keys.press('Tab');
    await keys.type('90');
    await keys.press('Enter');
    await page.locator('#waiting').getByText('Next: “Tiling · 90”').waitFor();
    // And a third one, which they are still typing when the second one goes.
    await keys.press('Shift+Tab');
    await instead('Cleaning');
    await keys.press('Tab');
    await keys.type('90');
    answers.go();
    await step(5);
    await page.waitForFunction(() => document.getElementById('connection').textContent === 'Live');
    assert.deepEqual(await lines(),['Painting, 90 at 40','Tiling, 90 at 41']);
    assert.deepEqual(await says(hours),['Cleaning','90','42']);
    await keys.press('Enter');
    await step(6);
    assert.deepEqual(await lines(),['Painting, 90 at 40','Tiling, 90 at 41','Cleaning, 90 at 42']);
    assert.deepEqual(await says(hours),['Painting','60','43']);

    // The rest is what they see, as long as nothing else comes in between.
    answers.hold();
    await hours.getByLabel('What').click();
    await instead('Roofing');
    await keys.press('Enter');
    await saving();
    await hours.getByLabel('Minutes').fill('15');
    await keys.press('Enter');
    await page.locator('#waiting').getByText('Next: “15”').waitFor();
    assert.deepEqual(await says(hours),['Roofing','15','43']);
    answers.go();
    await step(8);
    assert.deepEqual((await lines()).slice(3),['Roofing, 60 at 43','Roofing, 15 at 44']);
  });

  test(name + ' · an entry that waited can be thrown away, or sent later, without a trace of it',async t => {
    const {page,url} = await open(t,engine,{},'tests/fixtures/pages/book.shr');
    const answers = await slowly(page), keys = page.keyboard, waiting = page.locator('#waiting');
    const details = page.getByRole('form',{name:'Save your details'}), hours = page.getByRole('form',{name:'Add hours'});
    const says = form => form.locator('[data-field]').evaluateAll(nodes => nodes.map(node => node.value));
    const steps = async () => (await send(url,'Demo lead',{op:'view',room:'main'})).body.at;
    const refused = async () => {
      answers.hold();
      await details.getByLabel('Name').fill('Anna');
      await details.getByLabel('Street').fill('Dam 1');
      await details.getByLabel('City').fill('Nowhere');
      await keys.press('Enter');
      await hours.getByLabel('Minutes').fill('45');
      await keys.press('Enter');
      await waiting.getByText('Next: “45”').waitFor();
      assert.deepEqual(await says(hours),['Painting','45','40']);
      answers.go();
      await waiting.getByText('Not saved yet: “45”').waitFor();
    };
    await refused();
    await waiting.getByRole('button',{name:'Discard'}).click();
    assert.deepEqual(await says(hours),['Painting','60','40']);
    assert.deepEqual(await says(details),['Anna','Dam 1','Nowhere']);
    await refused();
    await waiting.getByRole('button',{name:'Save now'}).click();
    await page.locator('#screen').getByText('Painting, 45 at 40').waitFor();
    assert.deepEqual(await says(hours),['Painting','60','41']);
    assert.deepEqual(await says(details),['Anna','Dam 1','Nowhere']);
    assert.equal(await steps(),1);

    // No answer came. It is sent once, whatever they press.
    let broken = true;
    await page.route('**/api',route => broken && route.request().postDataJSON().op === 'change' ? route.abort() : route.fallback());
    await hours.getByLabel('Minutes').fill('30');
    await keys.press('Enter');
    await page.getByText('It isn’t clear whether this was saved.').waitFor();
    assert.deepEqual(await says(hours),['Painting','30','41']);
    broken = false;
    await page.getByRole('button',{name:'Try again'}).click();
    await page.locator('#screen').getByText('Painting, 30 at 41').waitFor();
    assert.deepEqual(await says(hours),['Painting','60','42']);
    assert.equal(await steps(),2);
  });

  test(name + ' · nothing they press while something is being saved goes away without a word',async t => {
    // A digit waits for its turn as a click does.
    const {page,url} = await open(t,engine,{},'tests/fixtures/pages/marks.shr');
    const history = async () => (await send(url,'Demo lead',{op:'view',room:'main'})).body.history;
    const answers = await slowly(page);
    answers.hold();
    for (const digit of '1123') await page.keyboard.press(digit);
    answers.go();
    await page.locator('#screen').getByText('blue',{exact:true}).waitFor();
    assert.deepEqual((await history()).map(step => step.label),['Red','Red','Green','Blue']);

    // What was there to undo isn't the latest any more, so that can't wait.
    const undo = page.getByRole('button',{name:/^Undo/});
    answers.hold();
    await page.getByRole('button',{name:'Red',exact:true}).click();
    await undo.click();
    const word = page.locator('#said').getByText('The one before is still being saved. Try this again in a moment.');
    await word.waitFor();
    answers.go();
    await page.getByRole('button',{name:'Undo Red',exact:true}).waitFor();
    assert.equal((await history()).length,5);
    // The button can be gone by the time that it is its turn.
    await page.goto((await start(t,{app:stock})).url);
    answers.hold();
    for (const name of ['Sold · Anchor','Delete · Bell','Delete','Sold · Bell','Sold · Candle']) {
      await page.getByRole('button',{name,exact:true}).click();
    }
    answers.go();
    await page.locator('#said').getByText('The page changed, so this wasn’t done: “Sold · Bell”. Look at it again.').waitFor();
    await item(page,'Candle').waitFor({state:'detached'});
    assert.equal(await page.locator('#error').textContent(),'');
    // Also if it is the one that they just pressed.
    answers.hold();
    for (let i = 0; i < 2; i++) await page.getByRole('button',{name:'Sold · Drum',exact:true}).click();
    answers.go();
    await page.locator('#said').getByText('The page moved just then, so this press did nothing.',{exact:true}).waitFor();
    assert.equal(await item(page,'Drum').count(),0);
    await page.goto(url);
    // Two quick clicks go two steps back, and so do two that aren't, also if each
    // takes long. There is nothing to say about one that has nothing left to undo.
    answers.hold();
    await undo.dblclick();
    answers.go();
    await page.locator('#said').getByText('Undid: Blue').waitFor();
    await page.getByRole('button',{name:'Undo Green',exact:true}).waitFor();
    assert.deepEqual((await history()).slice(4).map(step => step.kind),['applied','undone','undone']);
    answers.hold();
    for (let i = 0; i < 2; i++) await undo.click();
    answers.go();
    await page.locator('#said').getByText('Undid: Red').waitFor();
    await page.getByRole('button',{name:'Undo Red',exact:true}).waitFor();
    assert.deepEqual((await history()).slice(5).map(step => step.label),['Red','Blue','Green','Red']);
    answers.hold();
    for (let i = 0; i < 2; i++) await undo.click();
    answers.go();
    await page.getByRole('button',{name:'Redo Red',exact:true}).waitFor();
    await page.locator('#said').getByText('Undid: Red').waitFor();
    assert.equal(await page.locator('#said .words').textContent(),'Undid: Red');
    assert.equal((await history()).length,10);
  });

  test(name + ' · after a broken connection nothing is done twice, or lost without a word',async t => {
    const {page} = await open(t,engine);
    const what = entry(page).getByLabel('What');
    let broken = true;
    await page.route('**/api',route => broken ? route.abort('failed') : route.continue());
    await add(page,'a rug');
    const again = page.getByRole('button',{name:'Try again'});
    await again.waitFor();
    assert.equal(await page.locator('#error p').textContent(),'It isn’t clear whether this was saved. Try again. It won’t be done twice.');
    assert.equal(await what.inputValue(),'a rug');
    await what.fill('a clock');
    await what.press('Enter');
    await entry(page).getByText('It isn’t clear yet whether your last change was saved.').waitFor();
    await again.click();
    await page.waitForFunction(() => document.getElementById('connection').textContent === 'Disconnected');
    assert.equal(await what.inputValue(),'a clock');
    // It stays in reach from everywhere on the page.
    await line(page,'a door').scrollIntoViewIfNeeded();
    const reach = await again.boundingBox();
    assert.ok(reach.y > 0 && reach.y + reach.height <= 800,JSON.stringify(reach));
    broken = false;
    await again.click();
    await line(page,'a rug').waitFor();
    const typed = page.locator('#lost');
    const words = 'What you sent first is saved now. What you typed after that isn’t: “What: a clock”.';
    assert.equal(await typed.locator('p').textContent(),words);
    assert.equal(await what.inputValue(),'');
    assert.equal(await page.getByRole('heading',{name:'a rug'}).count(),1);
    // It stays until they close it, also when they go on.
    await page.getByRole('button',{name:'Paid · a chair'}).click();
    await line(page,'a chair').waitFor({state:'detached'});
    assert.equal(await typed.locator('p').textContent(),words);
    if (name === 'chromium') {
      await page.evaluate(axe.source);
      assert.deepEqual(await page.evaluate(async () => (await window.axe.run()).violations.map(({id,nodes}) => [id,nodes.map(node => node.html)])),[]);
    }
    await typed.getByRole('button',{name:'Close'}).click();
    assert.equal(await typed.textContent(),'');

    // What they did after it waits for them, and they can read that. Nothing
    // goes before it is clear whether the first one was saved.
    let go;
    const answer = new Promise(done => { go = done; });
    await page.unroute('**/api');
    await page.route('**/api',route => answer.then(() => broken ? route.abort('failed') : route.continue()));
    broken = true;
    await add(page,'a lamp');
    await entry(page).getByLabel('Client').selectOption({label:'Anna'});
    await what.fill('a vase');
    await entry(page).getByLabel('Amount').fill('9.00');
    await line(page,'a door').getByText('Change it').click();
    await line(page,'a door').getByLabel('New name').fill('a blue door');
    await page.getByRole('button',{name:'Paid · a door'}).click();
    go();
    await again.waitFor();
    const waiting = page.locator('#waiting');
    assert.equal(await page.locator('#error p').textContent(),'It isn’t clear whether this was saved. Try again. It won’t be done twice. “Anna · a vase · 9.00” isn’t saved yet either.');
    assert.equal(await waiting.textContent(),'');
    broken = false;
    await again.click();
    await line(page,'a lamp').waitFor();
    assert.match(await page.locator('#said').textContent(),/^This wasn’t done: “Paid · a door”\. Press it again if you still want that\./);
    assert.equal(await waiting.locator('p').innerText(),'Not saved yet: “Anna · a vase · 9.00”');
    await waiting.getByRole('button',{name:'Save now'}).click();
    await line(page,'a vase').waitFor();
    assert.equal(await line(page,'a door').getByLabel('New name').inputValue(),'a blue door');
  });

  test(name + ' · somebody far down the page hears that it changed, and can do something',async t => {
    const {page,url} = await open(t,engine,phone);
    await line(page,'a door').getByText('Change it').click();
    const field = line(page,'a door').getByLabel('New name');
    await field.fill('a red door');
    const before = await inSight(page);
    // Something else doesn't stop them.
    await payToo(url,'a chair');
    await line(page,'a chair').waitFor({state:'detached'});
    assert.equal(await field.inputValue(),'a red door');
    await rename(url,'a door','a gate');
    const look = page.getByRole('button',{name:'Review changes'});
    await look.waitFor();
    const bar = await box(page,'refresh');
    assert.ok(bar.top >= 500 && bar.bottom <= 700,JSON.stringify(bar));
    assert.deepEqual((await covered(page,before)).filter(key => !/chair/.test(key)),[]);
    await field.press('Enter');
    await line(page,'a door').getByText('This page changed in the meantime, so this wasn’t saved.').waitFor();
    await look.click();
    await look.waitFor({state:'detached'});
    const now = line(page,'a gate').getByLabel('New name');
    assert.equal(await now.inputValue(),'a red door');
    await now.press('Enter');
    await line(page,'a red door').waitFor();
  });

  test(name + ' · what they have to try again stays in reach when the page changed as well',async t => {
    const {page,url} = await open(t,engine,phone);
    await line(page,'a door').getByText('Change it').click();
    const field = line(page,'a door').getByLabel('New name');
    await field.fill('a red door');
    await rename(url,'a door','a gate');
    const look = page.getByRole('button',{name:'Review changes'});
    await look.waitFor();
    let broken = true;
    await page.route('**/api',route => broken ? route.abort('failed') : route.continue());
    await field.press('Enter');
    const again = page.getByRole('button',{name:'Try again'});
    await again.waitFor();
    await look.waitFor({state:'hidden'});
    await again.click({trial:true});
    broken = false;
    await again.click();
    await page.locator('#error').getByText('This page changed in the meantime, so this wasn’t saved.').waitFor();
    assert.equal(await field.inputValue(),'a red door');
    await look.click();
    await look.waitFor({state:'detached'});
    await line(page,'a gate').getByLabel('New name').press('Enter');
    await line(page,'a red door').waitFor();
  });

  test(name + ' · what they send and what waits goes through when somebody else did something else',async t => {
    const {page,url} = await open(t,engine);
    let go;
    const sent = new Promise(done => { go = done; });
    await page.route('**/api',async route => {
      if (route.request().postDataJSON().op === 'change') await sent;
      await route.continue();
    });
    await add(page,'a rug');
    await add(page,'a vase');
    await payToo(url,'a chair');
    go();
    for (const what of ['a rug','a vase']) await line(page,what).waitFor();
    assert.equal(await line(page,'a chair').count(),0);
    assert.equal(await page.locator('#waiting').textContent() + await page.locator('#error').textContent(),'');
  });

  test(name + ' · what waits can be saved after somebody else changed the page',async t => {
    const {page,url} = await open(t,engine);
    let go;
    const sent = new Promise(done => { go = done; });
    await page.route('**/api',async route => {
      if (route.request().postDataJSON().op === 'change') await sent;
      await route.continue();
    });
    await line(page,'a door').getByText('Change it').click();
    await line(page,'a door').getByLabel('New name').fill('a red door');
    await line(page,'a door').getByLabel('New name').press('Enter');
    await add(page,'a vase');
    await rename(url,'a door','a gate');
    go();
    await line(page,'a door').getByText('This page changed in the meantime, so this wasn’t saved.').waitFor();
    // As long as they haven't seen what is new, nothing can go.
    const look = page.getByRole('button',{name:'Review changes'}), save = page.getByRole('button',{name:'Save now'});
    await look.waitFor();
    assert.equal(await save.isVisible(),false);
    await look.click();
    await line(page,'a gate').waitFor();
    assert.equal(await page.locator('#waiting p').innerText(),'Not saved yet: “Anna · a vase · 12.50”');
    await save.click();
    await line(page,'a vase').waitFor();
    const name = line(page,'a gate').getByLabel('New name');
    assert.equal(await name.inputValue(),'a red door');
    await name.press('Enter');
    await line(page,'a red door').waitFor();
  });

  test(name + ' · long words fit, and a link is only as wide as its words',async t => {
    const {page} = await open(t,engine,phone);
    for (const width of [1100,390,320]) {
      await page.setViewportSize({width,height:700});
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth),String(width));
      const [badge,link] = await line(page,'a chair').locator('.badge,.link').evaluateAll(nodes => nodes.map(node => node.getBoundingClientRect().width));
      assert.ok(badge < 80 && link < 150,[badge,link].join());
    }
  });

  test(name + ' · the browser asks before Back takes away what they typed',async t => {
    const {page,url} = await open(t,engine);
    const asked = [];
    page.on('dialog',dialog => { asked.push(dialog.type()); return dialog.dismiss(); });
    await page.reload();
    const what = entry(page).getByLabel('What');
    await what.click();
    await page.keyboard.type('a rug');
    await page.reload({timeout:1500}).catch(() => {});
    assert.deepEqual(asked,['beforeunload']);
    assert.equal(await what.inputValue(),'a rug');
    // A link to another app leaves the page where it is. Nothing opens this one.
    await page.locator('a.link').first().evaluate(link => { link.href = 'x-opens-nothing:1'; });
    await page.locator('a.link').first().click({noWaitAfter:true});
    await page.waitForTimeout(300);
    assert.equal(asked.length,1);
    // Nothing is typed, so there is nothing to ask.
    await what.fill('');
    await page.goto(url + '/#again');
    await page.reload();
    await what.waitFor();
    assert.equal(asked.length,1);
    // The second one still waits for the first.
    await page.route('**/api',async route => {
      if (route.request().postDataJSON().op === 'change') await new Promise(done => setTimeout(done,2000));
      return route.continue();
    });
    await page.getByRole('button',{name:'Paid · a chair'}).click();
    await page.getByRole('button',{name:'Paid · a lamp'}).click();
    await page.reload({timeout:1000}).catch(() => {});
    assert.equal(asked.length,2);
    await line(page,'a lamp').waitFor({state:'detached'});
    assert.equal(await line(page,'a chair').count(),0);
  });

  test(name + ' · signing out asks about what they typed',async t => {
    const keys = members();
    const {url} = await start(t,{app,keys});
    const browser = await engine.launch();
    t.after(() => browser.close());
    const page = await browser.newPage();
    page.setDefaultTimeout(6000);
    await page.goto(url);
    await page.getByLabel('Your key').fill(keys[0].key);
    await page.keyboard.press('Enter');
    const what = entry(page).getByLabel('What');
    await what.fill('a rug');
    const out = page.getByRole('button',{name:'Sign out'});
    await out.click();
    await page.getByRole('button',{name:'Keep editing'}).click();
    assert.equal(await what.inputValue(),'a rug');
    await out.click();
    await page.getByRole('button',{name:'Leave'}).click();
    await page.getByLabel('Your key').waitFor();
    assert.doesNotMatch(await page.locator('body').innerHTML(),/a rug/);
    // They press it while something is being saved, and walk away.
    await page.route('**/api',async route => {
      if (route.request().postDataJSON().op === 'change') await new Promise(done => setTimeout(done,400));
      return route.continue();
    });
    await page.getByLabel('Your key').fill(keys[0].key);
    await page.keyboard.press('Enter');
    await page.getByRole('button',{name:'Paid · a chair'}).click();
    await page.getByRole('button',{name:'Paid · a lamp'}).click();
    await out.click();
    await page.getByLabel('Your key').waitFor();
    assert.equal(await page.locator('#error').innerText(),'');
    await page.getByLabel('Your key').fill(keys[1].key);
    await page.keyboard.press('Enter');
    await page.getByRole('button',{name:'Paid · a bench'}).waitFor();
    assert.equal(await page.getByRole('button',{name:/Paid · a (chair|lamp)/}).count(),0);
    // Nobody knows whether this one was saved, and it is still in its form.
    await page.route('**/api',route => route.request().postDataJSON().op === 'change' ? route.abort('failed') : route.continue());
    await add(page,'a vase');
    await page.getByRole('button',{name:'Try again'}).waitFor();
    // The mouse still rests there from the last time.
    await page.mouse.move(5,5);
    await out.click();
    await page.getByRole('button',{name:'Keep editing'}).click();
    assert.equal(await what.inputValue(),'a vase');
    await out.click();
    await page.getByRole('button',{name:'Leave'}).click();
    await page.getByLabel('Your key').waitFor();
  });

  test(name + ' · an amount is found as the page writes it',async t => {
    const {page} = await open(t,engine);
    for (const looked of ['€ 1,234.55','€1,234.55','€1234.55','1.234,55','1234.55','chair 1234,50','1 234,50']) {
      await page.getByRole('searchbox').fill(looked);
      assert.equal(await page.locator('#screen .panel:visible').count(),1,looked);
    }
  });
}
