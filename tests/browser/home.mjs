// The page of a packaged app, for what only one person at home has.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {spawn,spawnSync} from 'node:child_process';
import {once} from 'node:events';
import {chmod,mkdir,mkdtemp,readFile,rm,stat} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {chromium,firefox,webkit} from 'playwright-core';
import axe from 'axe-core';
import {bin,browsers,root,send,start} from '../host.mjs';

const engines = browsers({chromium,firefox,webkit});
const mac = process.platform === 'darwin';

async function packaged(t, engine, program, {width = 900} = {}) {
  const dir = await mkdtemp(join(tmpdir(),'shrapnel-home-'));
  t.after(() => rm(dir,{recursive:true,force:true}));
  const app = join(dir,'Tab'), downloads = join(dir,'Downloads');
  await mkdir(downloads);
  const made = spawnSync(bin,['--app',program,'desktop','--out',app],{cwd:root,encoding:'utf8'});
  assert.equal(made.status,0,made.stderr);
  const child = spawn(app,['--no-window'],{stdio:['ignore','pipe','inherit'],
    env:{...process.env,HOME:dir,APPDATA:dir,XDG_DATA_HOME:dir}});
  t.after(async () => {
    if (child.exitCode === null && child.kill()) await once(child,'exit');
  });
  const [address] = await once(child.stdout,'data');
  const [url,key] = String(address).trim().split('/#key=');
  const auth = 'Bearer ' + key;
  const view = async () => (await send(url,auth,{op:'view'})).body;
  const browser = await engine.launch();
  t.after(() => browser.close());
  const page = await browser.newPage({viewport:{width,height:800}});
  const errors = [];
  t.after(() => assert.deepEqual(errors,[]));
  page.on('pageerror',error => errors.push(String(error)));
  page.setDefaultTimeout(8000);
  // It would open a window on this computer.
  const shown = [];
  await page.route('**/show',route => {
    shown.push(route.request().headers().authorization);
    return route.fulfill({status:200,contentType:'application/json',body:'{"ok":true}'});
  });
  await page.goto(`${url}/#key=${key}`);
  await page.locator('#screen > *').first().waitFor();
  return {page,view,url,auth,downloads,shown};
}
async function audit(page) {
  await page.evaluate(axe.source);
  const found = await page.evaluate(async () => {
    const report = await window.axe.run(document,{runOnly:{type:'tag',values:['wcag2a','wcag2aa','wcag21a','wcag21aa']}});
    return report.violations.map(v => [v.id,v.nodes.map(n => [n.target,n.failureSummary])]);
  });
  assert.deepEqual(found,[]);
}

for (const [name,engine] of engines) {
  test(name + ' · an app saves a copy of itself and says where it is',{timeout:60000},async t => {
    const {page,auth,downloads,shown} = await packaged(t,engine,'examples/tab/tab.shr');
    const dialog = page.getByRole('dialog',{name:'Save a copy'});
    const press = (text, where = dialog) => where.getByRole('button',{name:text,exact:true}).click();
    await press('Save a copy',page);
    await dialog.getByText('Whoever gets the file can read all of it').waitFor();
    await audit(page);

    // It shows that it is busy.
    let go;
    const held = new Promise(resolve => { go = resolve; });
    await page.route('**/copy',async route => { await held; await route.continue(); });
    await press('Save a copy');
    const busy = dialog.getByRole('button',{name:'Saving…'});
    await busy.waitFor();
    assert.equal(await busy.isDisabled(),true);
    go();
    await dialog.getByText('The copy is saved.').waitFor();
    await dialog.getByText('~/Downloads/Tab copy',{exact:true}).waitFor();
    assert((await stat(join(downloads,'Tab copy'))).size > 1e6);
    await audit(page);
    assert.equal(await dialog.getByRole('button',{name:'Show in Finder'}).count(),mac ? 1 : 0);
    if (mac) {
      await press('Show in Finder');
      while (!shown.length) await page.waitForTimeout(20);
      assert.deepEqual(shown,[auth]);
    }
    await press('Done');
    await dialog.waitFor({state:'hidden'});

    // Whoever goes on working hears about it on the page.
    await press('Save a copy',page);
    await press('Save a copy');
    await page.keyboard.press('Escape');
    await page.getByRole('status').getByText('The copy is saved as ~/Downloads/Tab copy 2').waitFor();

    // It says why there is none, and another press tries again.
    await page.unroute('**/copy');
    await page.route('**/copy',route => route.fulfill({status:500,contentType:'application/json',
      body:'{"code":"no_copy","error":"There is not enough room for a copy in ~/Downloads."}'}),{times:1});
    await press('Save a copy',page);
    await press('Save a copy');
    await dialog.getByText('There is not enough room for a copy in ~/Downloads.').waitFor();
    await press('Try again');
    await dialog.getByText('~/Downloads/Tab copy 3',{exact:true}).waitFor();
  });
}

for (const [name,engine] of engines) {
  test(name + ' · a file of the page goes to Downloads and never over another',{timeout:60000},async t => {
    const {page,view,downloads,shown} = await packaged(t,engine,'tests/fixtures/pages/payments.shr');
    const press = text => page.getByRole('button',{name:text,exact:true}).click();
    const said = page.locator('#said');
    await press('2026 for your accountant');
    await said.getByText('Saved in Downloads as payments-2026.csv',{exact:true}).waitFor();
    const first = await readFile(join(downloads,'payments-2026.csv'),'utf8');
    assert.ok(first.startsWith('\ufeffDay,Name,Amount\r\n'),first);
    await audit(page);
    assert.equal(await said.getByRole('button',{name:'Show in Finder'}).count(),mac ? 1 : 0);
    if (mac) {
      await press('Show in Finder');
      while (!shown.length) await page.waitForTimeout(20);
    }
    await press('2026 for your accountant');
    await said.getByText('Saved in Downloads as payments-2026 2.csv',{exact:true}).waitFor();
    assert.equal(await readFile(join(downloads,'payments-2026 2.csv'),'utf8'),first);

    // Without that folder it goes where the person's own files are.
    await rm(downloads,{recursive:true});
    await press('All for Excel');
    await said.getByText(/^Saved in shrapnel-home-.* as payments 3\.csv$/).waitFor();
    const home = join(downloads,'..');
    await chmod(home,0o500);
    try {
      await press('All for Excel');
      await page.locator('#error').getByText("This app can't save anything in ~/.").waitFor();
    } finally {
      await chmod(home,0o700);
    }
    assert.equal((await view()).at,0);
  });
}

for (const [name,engine] of engines) {
  test(name + ' · closing the window asks about what they typed, and about nothing else',{timeout:60000},async t => {
    const {page,view} = await packaged(t,engine,'tests/fixtures/pages/shelf.shr');
    // What the window does, and what the page says back to it.
    const script = await readFile(join(root,'src/close.js'),'utf8');
    // It doesn't wait here until somebody has answered.
    const close = () => page.evaluate(script + '0');
    await page.evaluate(() => { window.told = []; window.ipc = {postMessage:word => told.push(word)}; });
    const said = async () => (await page.evaluate(() => told.splice(0))).join();
    const ask = page.getByRole('dialog',{name:'Leave without saving?'});
    const press = text => ask.getByRole('button',{name:text}).click();
    const title = page.getByLabel('Title');

    await close();
    assert.equal(await said(),'close');
    await title.fill('Dune');
    await close();
    await ask.getByText('What you typed on this page will be gone.').waitFor();
    // Closing it again while it asks changes nothing.
    await close();
    assert.equal(await said(),'wait,wait');
    await press('Keep editing');
    await ask.waitFor({state:'hidden'});
    assert.equal(await title.inputValue(),'Dune');
    await page.waitForTimeout(100);
    assert.equal(await said(),'');

    // Another dialog lies over the page.
    await page.getByRole('button',{name:'Save a copy'}).click();
    await page.getByRole('dialog',{name:'Save a copy'}).waitFor();
    await close();
    await press('Leave');
    await page.waitForFunction(() => told.length === 2);
    assert.equal(await said(),'wait,close');

    // What is being saved, and the entry behind it, are done first.
    const answers = await slowly(page);
    answers.hold();
    for (const text of ['Dune','Emma']) {
      await title.fill(text);
      await title.press('Enter');
    }
    await close();
    assert.equal(await said(),'wait');
    answers.go();
    await page.waitForFunction(() => told.length);
    assert.equal(await said(),'close');
    assert.equal(await ask.isVisible(),false);
    assert.equal((await view()).history.length,2);

    // Nobody should count on a copy that isn't there.
    let copied;
    const made = new Promise(done => { copied = done; });
    await page.route('**/copy',route => made.then(() => route.fulfill({json:{file:'Shelf copy'}})));
    await page.getByRole('button',{name:'Save a copy'}).click();
    await page.getByRole('dialog',{name:'Save a copy'}).getByRole('button',{name:'Save a copy'}).click();
    await close();
    await ask.getByText('The copy isn’t saved yet.',{exact:true}).waitFor();
    await press('Keep editing');
    await page.waitForTimeout(100);
    assert.equal(await said(),'wait');
    await close();
    copied();
    await page.waitForFunction(() => told.length === 2);
    assert.equal(await said(),'wait,close');

    // A page that says why the app can't open has nothing to ask.
    await page.goto('about:blank');
    await page.evaluate(() => { window.told = []; window.ipc = {postMessage:word => told.push(word)}; });
    await close();
    assert.equal(await said(),'close');
  });
}

for (const [name,engine] of engines) {
  test(name + ' · the latest changes go back one by one from the bar at the bottom',{timeout:90000},async t => {
    const {page,view,url} = await packaged(t,engine,'tests/fixtures/pages/shelf.shr');
    const title = page.getByLabel('Title'), books = page.locator('#screen .panel .heading');
    const [undo,redo] = ['Undo','Redo'].map(word => page.getByRole('button',{name:new RegExp('^' + word)}));
    const named = text => page.getByRole('button',{name:text,exact:true});
    const kinds = async () => (await view()).history.map(step => step.kind);
    const there = async names => {
      await page.waitForFunction(names => [...document.querySelectorAll('#screen .panel .heading')]
        .map(node => node.textContent).join() === names,names);
    };
    assert.equal(await undo.count() + await redo.count(),0);
    for (const text of ['Dune','Emma','Faust','Iliad','Walden']) {
      await title.fill(text);
      await title.press('Enter');
      await page.getByRole('heading',{name:text}).waitFor();
    }
    await named('Undo Add a book · Title: Walden').waitFor();
    assert.equal(await redo.getAttribute('aria-disabled'),'true');
    await title.fill('Ulys');
    for (const text of ['Emma','Iliad']) {
      await page.locator('.panel',{hasText:text}).getByRole('button',{name:'Give away'}).click();
      await page.getByRole('heading',{name:text}).waitFor({state:'detached'});
    }

    // It names what it takes back. Text in a form that has nothing to do with it
    // stays, with the cursor in it.
    await title.click();
    await page.keyboard.press('ArrowLeft');
    const left = await undo.boundingBox();
    await named('Undo Give away · Iliad').click();
    await there('Dune,Faust,Iliad,Walden');
    await page.locator('#said',{hasText:'Undid: Give away · Iliad'}).waitFor();
    assert.deepEqual((await kinds()).slice(-2),['applied','undone']);
    await page.keyboard.type('se');
    assert.equal(await title.inputValue(),'Ulyses');
    await audit(page);

    // Both stay where they are, so the next press is one more step back.
    await named('Redo Give away · Iliad').waitFor();
    assert.deepEqual(await undo.boundingBox(),left);
    await named('Undo Give away · Emma').click();
    await there('Dune,Emma,Faust,Iliad,Walden');
    assert.deepEqual(await undo.boundingBox(),left);
    await named('Redo Give away · Emma').waitFor();

    // It is there tomorrow too, and for the keyboard. Each press counts, and to
    // hold the key is one.
    await title.fill('');
    await page.goto(url);
    await redo.focus();
    await page.keyboard.press('Enter');
    await named('Redo Give away · Iliad').waitFor();
    await page.keyboard.press('Enter');
    await there('Dune,Faust,Walden');
    await page.waitForFunction(() => document.querySelectorAll('.undo')[1].getAttribute('aria-disabled') === 'true');
    // There is nothing more, and that isn't an undo.
    await page.keyboard.press('Enter');
    await page.waitForTimeout(300);
    assert.deepEqual((await kinds()).slice(-4),['undone','undone','redone','redone']);
    assert.equal(await page.locator('#error').textContent(),'');
    await undo.focus();
    await page.keyboard.down('Enter');
    await named('Undo Give away · Emma').waitFor();
    for (let i = 0; i < 4; i++) await page.keyboard.down('Enter');
    await page.keyboard.up('Enter');
    await page.waitForTimeout(300);
    assert.equal((await kinds()).length,12);
    for (const name of ['Add a book · Title: Walden','Add a book · Title: Iliad']) {
      await page.keyboard.press('Space');
      await named('Undo ' + name).waitFor();
    }
    await there('Dune,Emma,Faust,Iliad');

    // A new decision is the end of what was undone.
    await page.locator('.panel',{hasText:'Dune'}).getByRole('button',{name:'Lend'}).click();
    await named('Undo Lend · Dune').waitFor();
    assert.equal(await redo.getAttribute('aria-disabled'),'true');

    // The history tells all of it. A press that changed nothing has no undo of
    // its own, and the one before it still has.
    await page.getByRole('button',{name:'History'}).click();
    const told = page.locator('#history li strong');
    assert.deepEqual((await told.allTextContents()).slice(0,4),['Lend','Undid: Add a book','Undid: Give away','Undid: Give away']);
    const beside = await page.locator('#history li .caption').allTextContents();
    assert.deepEqual(beside.slice(0,3).map(text => text.split(' · ')[0]),['Dune','Title: Walden','Emma']);
    await page.getByRole('button',{name:'Hello'}).click();
    await page.locator('#said').getByText('Hello.',{exact:true}).waitFor();
    await page.locator('#history .note').getByText('Hello.',{exact:true}).waitFor();
    await named('Undo Lend · Dune').waitFor();
    // An attempt that was refused says which row it was, as the steps do.
    const dune = text => page.locator('#screen .panel',{hasText:'Dune'}).getByRole('button',{name:text}).click();
    await dune('Give away');
    await page.locator('#error',{hasText:'Get it back first.'}).waitFor();
    await dune('It is back');
    await page.locator('#history .refused',{hasText:'Refused · Give awayDuneGet it back first.'}).waitFor();

    // A long name leaves room for the rest of the bar on a phone.
    await title.fill('The Life and Opinions of Tristram Shandy');
    await title.press('Enter');
    const shandy = page.locator('#screen .panel',{hasText:'Tristram Shandy'});
    await shandy.getByRole('button',{name:'Give away'}).click();
    await shandy.waitFor({state:'detached'});
    await page.getByRole('button',{name:/^Undo Give away · The Life/}).waitFor();
    for (const width of [390,360,320]) {
      await page.setViewportSize({width,height:700});
      assert.equal(await page.evaluate(() => Math.max(0,document.documentElement.scrollWidth - innerWidth)),0,String(width));
      // What the bar says is never under the next thing in it.
      const ends = await page.locator('footer :is(button,#storage)').evaluateAll(nodes => nodes.filter(node => node.offsetWidth).map(node => {
        const {left,right,top,bottom} = node.getBoundingClientRect();
        return {left,right,top,bottom,over:node.scrollWidth - node.clientWidth};
      }));
      for (const one of ends) {
        assert(one.over <= 1 && one.right <= width,JSON.stringify([width,one]));
        for (const other of ends) {
          assert(one === other || one.right <= other.left + 1 || other.right <= one.left + 1 || one.bottom <= other.top + 1 || other.bottom <= one.top + 1,JSON.stringify([width,one,other]));
        }
      }
    }

    // The bar never hides the field or the button that the cursor is in.
    // Firefox leaves alone what is partly in view, as at the edge of a window.
    await page.setViewportSize({width:700,height:300});
    await page.evaluate(() => { scrollTo(0,0); document.activeElement.blur(); });
    for (let step = 0; step < 12; step++) {
      await page.keyboard.press('Tab');
      await page.waitForTimeout(150);
      const [edge,bar,inside] = await page.evaluate(partly => {
        const bar = document.querySelector('footer'), node = document.activeElement, box = node.getBoundingClientRect();
        return [partly ? box.top + 8 : box.bottom,bar.getBoundingClientRect().top,bar.contains(node) || node === document.body];
      },name === 'firefox');
      assert(inside || edge <= bar + 1,`${step}: ${edge} under ${bar}`);
    }
  });
}

for (const [name,engine] of engines) {
  test(name + ' · the cursor goes along to the form that Undo brings back',{timeout:60000},async t => {
    const {page,view} = await packaged(t,engine,'tests/fixtures/pages/quiz.shr');
    const at = async (front,typed = '') => {
      await page.locator('#screen').getByText(front,{exact:true}).waitFor();
      assert.deepEqual(await page.evaluate(() => [document.activeElement.dataset.field,document.activeElement.value]),['back',typed]);
    };
    const [undo,redo] = ['Undo','Redo'].map(word => page.getByRole('button',{name:new RegExp('^' + word)}));
    await page.getByLabel('What is it?').click();
    for (const word of ['one','two']) {
      await page.keyboard.type(word);
      await page.keyboard.press('Enter');
      await page.getByRole('button',{name:new RegExp('^Undo .*· What is it\\? ' + word + '$')}).waitFor();
    }
    await at('três');
    await undo.click();
    await at('dois');
    await undo.click();
    await at('um');
    await redo.click();
    await at('dois');
    await page.keyboard.type('zwei');
    await page.keyboard.press('Enter');
    await at('três');
    assert.equal((await view()).history.at(-1).filled,'What is it? zwei');
  });
}

for (const [name,engine] of engines) {
  test(name + ' · in a shared session only whoever made the change sees a way back',{timeout:60000},async t => {
    const {url} = await start(t,{app:'tests/fixtures/pages/shelf.shr'});
    const browser = await engine.launch();
    t.after(() => browser.close());
    const enter = async who => {
      const page = await browser.newPage({viewport:{width:1100,height:800}});
      page.setDefaultTimeout(6000);
      await page.goto(url + '/?as=' + who);
      await page.getByText('Books').waitFor();
      return page;
    };
    const [lead,maya] = [await enter('lead'),await enter('teammate')];
    const undo = page => page.getByRole('button',{name:/^Undo /});
    const redo = page => page.getByRole('button',{name:/^Redo /});
    await lead.getByLabel('Title').fill('Dune');
    await lead.keyboard.press('Enter');
    await undo(lead).waitFor();
    await maya.getByRole('heading',{name:'Dune'}).waitFor();
    assert.equal(await undo(maya).count(),0);

    // Somebody else decides. Now it is theirs, and gone for the first one.
    await maya.getByRole('button',{name:'Lend'}).click();
    await undo(maya).waitFor();
    await lead.locator('#screen').getByRole('button',{name:'It is back'}).waitFor();
    assert.equal(await undo(lead).count(),0);
    await undo(maya).click();
    await lead.locator('#screen').getByRole('button',{name:'Lend'}).waitFor();
    await lead.locator('#history strong',{hasText:'Undid: Lend'}).waitFor();
    await redo(maya).click();
    await lead.locator('#screen').getByRole('button',{name:'It is back'}).waitFor();
    await undo(maya).click();
    await lead.locator('#screen').getByRole('button',{name:'Lend'}).waitFor();

    // An older step has none, also one's own.
    await maya.locator('#history li button:not(:disabled)').first().click();
    await maya.getByText('Read only').waitFor();
    assert.equal(await undo(maya).count() + await redo(maya).count(),0);
  });
}

for (const [name,engine] of engines) {
  test(name + ' · the bar has one line, and a second one for the way back',{timeout:60000},async t => {
    const {page,url,auth} = await packaged(t,engine,'tests/fixtures/pages/shelf.shr');
    const sizes = width => page.setViewportSize({width,height:800}).then(() => page.evaluate(() =>
      ['footer','#storage','#past','#hand-out','.undo','.undo + .undo'].map(name => document.querySelector(name).getBoundingClientRect().toJSON())));
    const first = new Map();
    for (const width of [1100,700,420,320]) {
      const [footer,saved,past,copy,undo] = await sizes(width);
      first.set(width,[past.left,copy.left]);
      assert.ok(footer.height <= 41 && past.height >= 28 && undo.height === 0,width + JSON.stringify(footer));
      assert.ok(saved.right <= past.left && saved.top === past.top && past.top === copy.top && footer.right - copy.right < 10,String(width));
    }
    await page.getByRole('button',{name:'Hello'}).click();
    await page.getByRole('button',{name:'Close message'}).click();
    await page.getByLabel('Title').fill('Tristram Shandy');
    await page.keyboard.press('Enter');
    await page.getByRole('button',{name:'Undo Add a book · Title: Tristram Shandy'}).waitFor();
    for (const width of [1100,700,420,320]) {
      const [footer,saved,past,copy,undo,redo] = await sizes(width);
      assert.ok(footer.height <= 72 && footer.bottom === 800,width + JSON.stringify(footer));
      assert.ok([past,copy,undo,redo].every(({height}) => height >= 28),String(width));
      assert.deepEqual([past.left,copy.left],first.get(width));
      assert.equal(saved.top,past.top);
      // Each has half of the whole width, so a name is only cut where there is no room.
      assert.ok(undo.top >= past.bottom && undo.top === redo.top && Math.abs(undo.width - redo.width) < 1,String(width));
      assert.ok(undo.width + redo.width > footer.width - 20,String(width));
      assert.equal(await page.locator('.undo-what').first().evaluate(node => node.scrollWidth > node.clientWidth),width < 500);
    }
    // A finger needs more room than a mouse.
    const phone = await page.context().browser().newPage({viewport:{width:420,height:800},hasTouch:true,isMobile:name !== 'firefox'});
    await phone.goto(url + '/#key=' + auth.slice('Bearer '.length));
    await phone.getByRole('button',{name:/^Undo Add/}).waitFor();
    const [saved,...buttons] = await phone.locator('footer :is(#storage,button:visible)').evaluateAll(nodes => nodes.map(node => node.getBoundingClientRect().toJSON()));
    assert.ok(buttons.length === 4 && buttons.every(({height}) => height >= 44),JSON.stringify(buttons));
    assert.equal(saved.top,buttons[0].top);
  });

  test(name + ' · what the app says stands beside the buttons of the bar, and nothing moves',{timeout:60000},async t => {
    const {page} = await packaged(t,engine,'tests/fixtures/pages/shelf.shr');
    const title = page.getByLabel('Title'), said = page.locator('#said');
    for (const text of ['Dune','Emma','Faust','Iliad','Walden']) {
      await title.fill(text);
      await title.press('Enter');
      await page.getByRole('heading',{name:text}).waitFor();
    }
    const places = () => page.evaluate(() => ['footer','#past','#hand-out','.undo','#screen h2'].map(name => {
      const {top,bottom,left} = document.querySelector(name).getBoundingClientRect();
      return [top,bottom,left].map(Math.round);
    }));
    // The width of a window, of a narrow one, and of both at twice the size.
    for (const [width,height] of [[900,800],[420,700],[450,400],[360,420],[320,400]]) {
      await page.setViewportSize({width,height});
      await page.locator('#storage').waitFor();
      await page.evaluate(() => scrollTo(0,0));
      const before = await places();
      assert.equal(before[0][1],height,'The bar isn’t at the bottom.');
      await page.getByRole('button',{name:'Hello'}).click();
      await said.getByText('Hello.').waitFor();
      assert.deepEqual(await places(),before,String(width));
      assert.equal(await page.locator('#storage').isVisible(),false);
      if (width === 420) await audit(page);
      await page.getByRole('button',{name:'Close message'}).click();
      assert.equal(await page.evaluate(() => document.activeElement.id),'content');
      // A longer one makes the bar grow upwards, and its buttons stay.
      await page.locator('#said').evaluate(node => { node.innerHTML = '<div class="words"><p>' + 'The book is back. '.repeat(8) + '</p></div>'; });
      const [[top,bottom],...buttons] = await places();
      assert.ok(top < before[0][0] && bottom === height,String(width));
      assert.deepEqual(buttons.slice(0,3),before.slice(1,4),String(width));
      await page.locator('#said').evaluate(node => node.replaceChildren());
    }
    // A longer one takes room from the page, and what they had in sight moves up.
    await page.setViewportSize({width:360,height:420});
    const give = page.getByRole('button',{name:'Give away · Walden'});
    await give.evaluate(node => scrollBy(0,node.getBoundingClientRect().bottom - document.querySelector('footer').getBoundingClientRect().top + 4));
    await page.getByRole('button',{name:'Lend · Walden'}).click();
    await page.getByRole('button',{name:'It is back · Walden'}).waitFor();
    const {y} = await give.boundingBox();
    await give.click();
    await page.locator('#error').getByText('Get it back first.').waitFor();
    await page.waitForTimeout(100);
    const [edge,bar] = await Promise.all([give,page.locator('footer')].map(one => one.boundingBox()));
    assert.ok(edge.y + edge.height <= bar.y && edge.y <= y,JSON.stringify([y,edge,bar]));
  });
}

for (const [name,engine] of engines) {
  test(name + ' · two things that the app says leave room for the page in the smallest window',{timeout:60000},async t => {
    const {page} = await packaged(t,engine,'tests/fixtures/pages/tasks.shr',{width:360});
    await page.setViewportSize({width:360,height:420});
    const task = 'Ask the neighbours whether they can feed the cat and water the plants while we are away';
    await page.getByLabel('Name',{exact:true}).fill(task);
    await page.keyboard.press('Enter');
    await page.getByLabel('New name for').fill('Ask them in time, and write down where the food is and how often it gets some');
    await page.getByRole('button',{name:/^Undo Add/}).click();
    await page.locator('#said').getByText('Undid: Add').waitFor();
    await page.locator('#lost').getByText('in a form that is gone.').waitFor();
    const {y} = await page.locator('footer').boundingBox();
    assert.ok(y > 150,'Only ' + y + ' pixels are left.');
    // What is cut short can be read with the keyboard too.
    const cut = await page.locator('#notices .words').evaluateAll(all => all.map(node => [node.scrollHeight > node.clientHeight,node.tabIndex]));
    assert.ok(cut.length === 2 && cut.some(([more]) => more) && cut.every(([more,tab]) => tab === (more ? 0 : -1)),JSON.stringify(cut));
    // A usual window at twice the size shows both in full, if they are no longer than this.
    for (const width of [550,640]) {
      await page.setViewportSize({width,height:400});
      const rooms = await page.locator('#notices .words').evaluateAll(all => all.map(node => {
        node.firstElementChild.textContent = 'This page changed in the meantime, so this wasn’t saved. Look at what is new, then try again.';
        return [node.scrollHeight,node.clientHeight];
      }));
      assert.ok(rooms.length === 2 && rooms.every(([all,seen]) => seen > 40 && all <= seen),width + JSON.stringify(rooms));
    }
  });

  test(name + ' · a question that they left open takes neither the cursor nor the bar along',{timeout:60000},async t => {
    const {page} = await packaged(t,engine,'tests/fixtures/pages/guests.shr',{width:420});
    const end = () => page.evaluate(() => scrollTo(0,document.body.scrollHeight));
    const field = page.getByLabel('Who walks in');
    await page.getByRole('button',{name:'Cancel this booking · Cas'}).click();
    await end();
    await field.fill('Ida');
    const {y} = await field.boundingBox();
    await page.keyboard.press('Enter');
    await page.getByRole('heading',{name:'Ida',exact:true}).waitFor();
    await page.locator('.ask').waitFor();
    assert.equal(await page.evaluate(() => document.activeElement.labels?.[0].textContent),'Who walks in');
    assert.ok(Math.abs((await field.boundingBox()).y - y) < 3);
    // The page is shorter after this.
    await end();
    await page.getByRole('button',{name:'Undo Let in · Who walks in: Ida'}).click();
    await page.getByRole('heading',{name:'Ida',exact:true}).waitFor({state:'detached'});
    await page.locator('.ask').waitFor();
    await page.waitForTimeout(300);
    assert.equal(await page.evaluate(() => Math.round(innerHeight - document.querySelector('footer').getBoundingClientRect().bottom)),0);
  });

  test(name + ' · an app starts where they type, and what they open stays above the bar',{timeout:60000},async t => {
    const shelf = await packaged(t,engine,'tests/fixtures/pages/shelf.shr');
    await shelf.page.waitForFunction(() => document.activeElement.dataset.field === 'title');
    assert.equal(await shelf.page.evaluate(() => window.scrollY),0);

    // Two forms that need something are two places to start.
    const {page,url,auth} = await packaged(t,engine,'tests/fixtures/pages/party.shr');
    assert.equal(await page.evaluate(() => document.activeElement.dataset.field),undefined);
    for (const [at,name] of ['Ana','Bo','Cleo','Dirk'].entries()) {
      const {status} = await send(url,auth,{op:'change',room:'main',id:'add-' + at,at,action:{kind:'choose',choice:1,fields:{name,seats:2,note:'One more'}}});
      assert.equal(status,200);
    }
    await page.reload();
    const summary = page.locator('summary').last();
    await summary.waitFor();
    const places = () => page.evaluate(() => {
      const name = [...document.querySelectorAll('summary')].at(-1);
      const place = node => node.getBoundingClientRect();
      return {top:place(name).top,left:place(document.querySelector('footer')).top - place(name.parentNode.querySelector('.inside')).bottom,field:document.activeElement.value};
    });
    // Its name is the last thing above the bar.
    await summary.evaluate(node => window.scrollBy(0,node.getBoundingClientRect().bottom - document.querySelector('footer').getBoundingClientRect().top + 4));
    await summary.click();
    await page.waitForFunction(() => document.activeElement.value === 'Dirk');
    const {top,left} = await places();
    assert.ok(top > 100 && left >= 0,JSON.stringify([top,left]));
    await page.keyboard.type('Dora');
    await page.keyboard.press('Enter');
    await page.getByRole('heading',{name:'Dora · 2'}).waitFor();
  });

  test(name + ' · the bar doesn’t get a press from a hand that was there before it',{timeout:60000},async t => {
    // They press twice, or only came there for that button when the bar grew.
    for (const [late,twice] of [[1200,true],[700,false],[2300,true]]) {
      const {page,view} = await packaged(t,engine,'tests/fixtures/pages/rooms.shr');
      await page.setViewportSize({width:900,height:400});
      // With the first thing to undo it gets a line more, and covers what was above it.
      const clean = page.getByRole('button',{name:'Clean · Edelweiss',exact:true}), past = page.getByRole('button',{name:'History',exact:true});
      await clean.evaluate(node => window.scrollBy(0,node.getBoundingClientRect().bottom - document.querySelector('footer').getBoundingClientRect().top + 4));
      const one = await clean.boundingBox(), two = await past.boundingBox();
      const left = Math.max(one.x,two.x), right = Math.min(one.x + one.width,two.x + two.width);
      assert.ok(right - left > 4,JSON.stringify([one,two]));
      const spot = [(left + right) / 2,one.y + one.height / 2];
      const press = async () => { await page.mouse.down(); await page.mouse.up(); };
      await page.waitForTimeout(700);
      await page.mouse.move(...spot);
      if (twice) await press();
      else await page.getByRole('button',{name:/^Next month/}).press('Enter');
      await page.getByRole('button',{name:/^Undo/}).waitFor();
      await page.waitForTimeout(late);
      assert.equal(await page.evaluate(([x,y]) => document.elementFromPoint(x,y).closest('button')?.id,spot),'past');
      await press();
      if (late < 2000) {
        await page.locator('#said').getByText('The page moved just then, so this press did nothing. Press again if you want “History”.').waitFor();
        assert.equal(await past.getAttribute('aria-expanded'),'false');
        await page.waitForTimeout(600);
        await press();
      }
      await page.waitForFunction(() => document.getElementById('past').ariaExpanded === 'true');
      assert.equal((await view()).at,1);
    }
  });

  test(name + ' · an earlier page has no word about steps',{timeout:60000},async t => {
    const {page} = await packaged(t,engine,'tests/fixtures/pages/tasks.shr');
    await page.getByRole('button',{name:'Add a pair'}).click();
    await page.getByRole('button',{name:'Undo Add a pair'}).waitFor();
    await page.getByRole('button',{name:'History'}).click();
    const history = page.locator('#history'), rail = page.locator('#rail');
    await history.getByText('Add a pair').waitFor();
    assert.doesNotMatch(await history.innerText(),/step/i);
    await history.getByRole('button',{name:/The start/}).click();
    await rail.getByText('This is how it was').waitFor();
    assert.doesNotMatch(await rail.innerText() + await history.innerText(),/step|latest/i);
    if (name === 'chromium') await audit(page);
    await rail.getByRole('button',{name:'Back to now'}).click();
    await page.getByRole('button',{name:'Undo Add a pair'}).waitFor();
  });

  test(name + ' · a screen reader hears what is wrong with an entry, and nothing twice',{timeout:60000},async t => {
    const {page} = await packaged(t,engine,'tests/fixtures/pages/tasks.shr');
    const field = page.getByLabel('Name',{exact:true}), heard = page.locator('#announce');
    const wrong = page.locator('.entry-error').filter({hasText:'Enter text for “Name”.'});
    // Going to the field reads out what is wrong with it.
    await page.getByRole('button',{name:'Add',exact:true}).click();
    await wrong.waitFor();
    assert.ok(await field.evaluate(node => node === document.activeElement));
    assert.equal(await heard.textContent(),'');
    // The cursor is there already.
    await field.fill(' ');
    await page.keyboard.press('Enter');
    await wrong.waitFor();
    assert.equal(await heard.textContent(),'Enter text for “Name”.');
    await field.fill('Feed the cat');
    await page.keyboard.press('Enter');
    const undo = page.getByRole('button',{name:'Undo Add · Name: Feed the cat'});
    await undo.waitFor();
    // Another text than its name would be read out after that.
    assert.equal(await undo.getAttribute('title'),'Undo Add · Name: Feed the cat');
    assert.equal(await page.getByRole('button',{name:'Redo'}).getAttribute('title'),'');
  });

  test(name + ' · what changed from outside can be looked at, whatever they pressed before',{timeout:60000},async t => {
    const {page,url,auth,view} = await packaged(t,engine,'tests/fixtures/pages/tasks.shr');
    const look = page.getByRole('button',{name:'Review changes'}), name = text => page.getByLabel('New name for ' + text,{exact:true});
    const pair = page.getByRole('button',{name:'Add a pair',exact:true});
    const rename = async (from, to) => {
      const {at,choices} = await view(), {number,offer} = choices.find(({label}) => label === 'Rename ' + from);
      const {status} = await send(url,auth,{op:'change',room:'main',id:'outside-' + at,at,offer,action:{kind:'choose',choice:number,fields:{name:to}}});
      assert.equal(status,200);
    };
    await pair.click();
    await name('Right').fill('half');
    // Something else is only shown.
    await rename('Left','Lift');
    await name('Lift').waitFor();
    assert.equal(await look.count(),0);
    await rename('Right','Wrong');
    await look.waitFor();
    await page.getByRole('button',{name:'Finish · Right',exact:true}).click();
    await page.locator('#error').getByText('Look at what is new, then try again.').waitFor();
    await look.click();
    await look.waitFor({state:'detached'});
    assert.equal(await page.locator('#error').innerText(),'');
    assert.equal(await name('Wrong').inputValue(),'half');
    // What they press that is still there goes, and they hear about the rest.
    await rename('Wrong','Right');
    await look.waitFor();
    await pair.click();
    await page.locator('#said').getByText('Check what you typed before you send it.').waitFor();
    assert.equal(await name('Right').last().inputValue(),'half');
    // Two of the newest three, and two of all four.
    await page.getByRole('heading',{name:'Right'}).nth(3).waitFor();
  });
}

// Answers to a change wait until the test lets them go.
async function slowly(page, sent = () => {}) {
  let open = Promise.resolve(), go = () => {};
  await page.route('**/api',async route => {
    const {op,id,action} = route.request().postDataJSON();
    if (op !== 'change') return route.continue();
    const lost = sent(id,action);
    const response = await route.fetch();
    await open;
    await new Promise(resolve => setTimeout(resolve,100));
    return lost ? route.abort() : route.fulfill({response});
  });
  return {hold() { open = new Promise(resolve => { go = resolve; }); },go() { go(); }};
}
for (const [name,engine] of engines) {
  test(name + ' · an app does not say that something is saved as long as it is not',{timeout:60000},async t => {
    const {page} = await packaged(t,engine,'tests/fixtures/pages/tasks.shr');
    const answers = await slowly(page), line = page.getByText('Saved on this computer',{exact:true});
    const seen = () => line.evaluate(node => getComputedStyle(node).visibility);
    await line.waitFor();
    answers.hold();
    await page.getByLabel('Name',{exact:true}).fill('Feed the cat');
    await page.keyboard.press('Enter');
    // Nothing flickers when it goes as quick as usual.
    await page.waitForTimeout(200);
    assert.equal(await seen(),'visible');
    await page.waitForTimeout(1200);
    assert.equal(await seen(),'hidden');
    answers.go();
    await page.getByRole('button',{name:/^Undo Add/}).waitFor();
    assert.equal(await seen(),'visible');
  });

  test(name + ' · the next entries wait while one is being saved, and each goes once',{timeout:90000},async t => {
    const {url} = await start(t,{app:'tests/fixtures/pages/party.shr'});
    const browser = await engine.launch();
    t.after(() => browser.close());
    const page = await browser.newPage({viewport:{width:900,height:800}});
    page.setDefaultTimeout(9000);
    const errors = [];
    t.after(() => assert.deepEqual(errors,[]));
    page.on('pageerror',error => errors.push(String(error)));
    // Some answers never arrive.
    const sent = [];
    let lost = 0;
    const answers = await slowly(page,(id,action) => {
      sent.push([id,action.fields?.name ?? action.choice]);
      return lost > 0 && lost--;
    });
    const names = () => sent.map(([,name]) => name);
    const guests = async () => (await send(url,'Demo lead',{op:'view',room:'main'})).body.elements
      .filter(part => part.kind === 'panel').map(part => part.children[0].text);
    const field = label => page.getByLabel(label,{exact:true}), keys = page.keyboard;
    const waiting = page.locator('#waiting');
    const cursor = () => page.evaluate(() => document.activeElement.dataset.field);
    await page.goto(url + '/?as=lead');
    await field('Name').click();

    // Nobody looks up in between. A second Enter is still a slip.
    answers.hold();
    for (const text of ['Ana','Bo','Cleo']) {
      await keys.type(text);
      await keys.press('Enter');
      await keys.press('Enter');
    }
    await keys.type('Da');
    assert.equal(await waiting.textContent(),'Next: “Bo”, “Cleo”');
    assert.equal(await field('Name').inputValue(),'Da');
    answers.go();
    await page.getByRole('heading',{name:'Cleo'}).waitFor();
    assert.equal(await waiting.textContent(),'');
    await keys.type('n');
    assert.equal(await field('Name').inputValue(),'Dan');
    // The last field sends it. The next entry starts in the first one.
    await field('Seats').fill('4');
    await keys.press('Enter');
    assert.equal(await cursor(),'name');
    await keys.type('Eva');
    await keys.press('Enter');
    await page.getByRole('heading',{name:'Eva'}).waitFor();
    assert.deepEqual(await guests(),['Ana · 2','Bo · 2','Cleo · 2','Dan · 4','Eva · 2']);
    assert.deepEqual(names(),['Ana','Bo','Cleo','Dan','Eva']);
    assert.equal(new Set(sent.map(([id]) => id)).size,5);

    // After a refusal nothing goes by itself, and nothing is gone.
    answers.hold();
    await keys.type('Ana');
    await keys.press('Enter');
    await keys.type('Finn');
    await keys.press('Enter');
    answers.go();
    await page.getByText('Ana is already on the list.').waitFor();
    assert.equal(await field('Name').inputValue(),'Ana');
    assert.match(await waiting.textContent(),/^Not saved yet: “Finn”/);
    await audit(page);
    await page.waitForTimeout(600);
    assert.deepEqual(names().slice(5),['Ana']);
    // Leaving would lose it.
    await field('Name').fill('');
    await page.locator('#history li button').last().click();
    await page.getByRole('button',{name:'Keep editing'}).click();
    await field('Name').fill('Ana');
    await page.getByRole('button',{name:'Save now'}).click();
    await page.getByRole('heading',{name:'Finn'}).waitFor();
    assert.equal(await waiting.textContent(),'');
    assert.equal(await field('Name').inputValue(),'Ana');

    // One that asks first isn't sent unasked. The question doesn't wait.
    answers.hold();
    await field('Name').fill('Gus');
    await keys.press('Enter');
    await field('Message').fill('Bring cake.');
    await keys.press('Enter');
    const ask = page.locator('.ask');
    await ask.getByText('Write this to everybody?').waitFor();
    answers.go();
    await page.getByRole('heading',{name:'Gus'}).waitFor();
    await ask.getByRole('button',{name:'Cancel'}).click();
    assert.equal(await field('Message').inputValue(),'Bring cake.');
    await field('Message').fill('');

    // With the answer lost, the next one waits until that is cleared up. Then
    // the list is full, and its form is gone.
    lost = 2;
    answers.hold();
    await field('Name').fill('Hugo');
    await keys.press('Enter');
    await keys.type('Ida');
    await keys.press('Enter');
    answers.go();
    const recover = page.getByRole('button',{name:/Recover receipt|Try again/});
    await recover.waitFor();
    await page.locator('#error').getByText('It won’t be done twice. “Ida” comes after that.').waitFor();
    assert.equal(await waiting.textContent(),'');
    await recover.click();
    await page.getByRole('heading',{name:'Hugo'}).waitFor();
    await page.locator('#lost').getByText('You typed “Name: Ida” in a form that is gone.').waitFor();
    assert.equal(await waiting.textContent(),'');
    assert.equal((await guests()).filter(name => name.startsWith('Hugo')).length,1);
  });
}

for (const [name,engine] of engines) {
  test(name + ' · whoever types on while something is saved goes on in the same field',{timeout:60000},async t => {
    const {url} = await start(t,{app:'tests/fixtures/pages/party.shr'});
    const browser = await engine.launch();
    t.after(() => browser.close());
    const page = await browser.newPage({viewport:{width:900,height:800}});
    page.setDefaultTimeout(9000);
    const errors = [];
    t.after(() => assert.deepEqual(errors,[]));
    page.on('pageerror',error => errors.push(String(error)));
    const answers = await slowly(page);
    const field = label => page.getByLabel(label,{exact:true}), keys = page.keyboard;
    const waiting = page.locator('#waiting');
    const entry = async (...words) => {
      for (const [at,word] of words.entries()) {
        if (at) await keys.press('Tab');
        await keys.type(word);
      }
    };
    const form = () => Promise.all(['Name','Seats'].map(label => field(label).inputValue()));
    const there = guest => page.getByRole('heading',{name:guest,exact:true}).waitFor();
    await page.goto(url + '/?as=lead');
    await field('Name').click();

    // In the middle of a number, also while the one before it goes first.
    answers.hold();
    await entry('Ana');
    await keys.press('Enter');
    await entry('Bo','4');
    await keys.press('Enter');
    await entry('Cleo','3');
    answers.go();
    await there('Ana · 2');
    await keys.type('1');
    await there('Bo · 4');
    await keys.type('5');
    assert.deepEqual(await form(),['Cleo','315']);
    // They only came to the field. What they type replaces what it says.
    answers.hold();
    await keys.press('Enter');
    await entry('Dan','');
    answers.go();
    await there('Cleo · 315');
    await keys.type('40');
    assert.deepEqual(await form(),['Dan','40']);
    await keys.press('Enter');
    await there('Dan · 40');

    // The last one is refused. The next one is kept, and none of it ends up
    // with the one before.
    answers.hold();
    await entry('Ana');
    await keys.press('Enter');
    await entry('Eva','5');
    answers.go();
    await page.getByText('Ana is already on the list.').waitFor();
    await keys.type('0');
    assert.deepEqual(await form(),['Ana','2']);
    assert.match(await waiting.textContent(),/^Not saved yet: “Eva · 5”/);
    await page.waitForTimeout(400);
    await waiting.getByRole('button',{name:'Save now'}).click();
    await there('Eva · 5');
    assert.deepEqual(await form(),['Ana','2']);

    // A form that needs nothing says that it can't go yet, instead of nothing.
    answers.hold();
    await field('Name').fill('Finn');
    await keys.press('Enter');
    await page.locator('summary').first().click();
    await field('New name').press('Enter');
    await page.locator('#said').getByText('The one before is still being saved. Send this in a moment.').waitFor();
    answers.go();
    await there('Finn · 2');
    const {body} = await send(url,'Demo lead',{op:'view',room:'main'});
    assert.equal(body.at,6);
  });

  test(name + ' · whoever goes to Undo doesn’t press what lies under the bar',{timeout:60000},async t => {
    const {page,view} = await packaged(t,engine,'tests/fixtures/pages/rooms.shr');
    await page.getByRole('button',{name:'Clean · Anemone',exact:true}).click();
    await page.route('**/api',async route => {
      if (route.request().postDataJSON().op !== 'change') return route.continue();
      const response = await route.fetch();
      await page.waitForTimeout(200);
      return route.fulfill({response});
    });
    await page.setViewportSize({width:900,height:400});
    const {x,y,width,height} = await page.getByRole('button',{name:/^Undo/}).boundingBox();
    const order = page.getByRole('button',{name:'Order',exact:true});
    await order.evaluate((node, to) => window.scrollBy(0,node.getBoundingClientRect().top - to),y);
    const under = await order.boundingBox();
    assert.ok(Math.abs(under.y - y) < 1 && under.x < x + width);
    const [left,top] = [Math.max(x,under.x) + 9,y + height / 2];
    // The page changes while the hand is on its way.
    await page.getByRole('button',{name:/^Next month/}).evaluate(node => node.focus({preventScroll:true}));
    await page.keyboard.press('Enter');
    for (let i = 30; i >= 0; i--) {
      await page.mouse.move(left + 9 * i,top - 9 * i);
      await page.waitForTimeout(8);
    }
    await page.mouse.down();
    await page.mouse.up();
    await page.waitForTimeout(700);
    const {history} = await view();
    assert.deepEqual(history.map(({kind,label}) => kind === 'undone' ? kind : label),['Clean','Next month','undone']);
  });
}

test('a shared session offers no copy',{timeout:30000},async t => {
  const {url} = await start(t,{app:'examples/tab/tab.shr'});
  const browser = await webkit.launch();
  t.after(() => browser.close());
  const page = await browser.newPage();
  await page.goto(url);
  await page.locator('#screen > *').first().waitFor();
  assert.equal(await page.getByText('Save a copy').isVisible(),false);
  for (const path of ['/copy','/save','/show']) {
    assert.equal((await fetch(url + path,{method:'POST',headers:{authorization:'Demo lead'}})).status,404);
  }
});
