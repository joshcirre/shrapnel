// What somebody takes out of a page, such as an invoice on paper. The dialogs
// of the system stay shut. A page only has to ask for the right one.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdtemp,readFile,rm,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {pathToFileURL} from 'node:url';
import axe from 'axe-core';
import {chromium,firefox,webkit} from 'playwright-core';
import {browsers,root,send,start} from '../host.mjs';

const invoices = 'tests/fixtures/pages/invoices.shr';
const now = '2026-12-18T09:00';
const engines = browsers({chromium,firefox,webkit});

async function open(t, engine, {prepare,app = invoices,session = {},...options} = {}) {
  const {url} = await start(t,{app,now,...session});
  const browser = await engine.launch();
  t.after(() => browser.close());
  const page = await browser.newPage({viewport:{width:1100,height:800},...options});
  const errors = [];
  t.after(() => assert.deepEqual(errors,[]));
  page.setDefaultTimeout(6000);
  page.on('pageerror',error => errors.push(String(error)));
  // Nothing here may touch the printer or the clipboard of this computer.
  await page.addInitScript(() => {
    window.printed = [];
    window.print = () => window.printed.push(document.title);
    window.copied = [];
    Object.defineProperty(navigator,'clipboard',{configurable:true,value:{writeText:async text => { window.copied.push(text); }}});
  });
  await prepare?.(page);
  await page.goto(url);
  await page.locator('#screen > *').first().waitFor();
  return {page,url};
}
const press = (page,name) => page.getByRole('button',{name,exact:true}).click();
// The words that reach the printer.
async function onPaper(page) {
  await page.emulateMedia({media:'print'});
  const text = await page.evaluate(() => document.body.innerText);
  await page.emulateMedia({media:'screen'});
  return text;
}

for (const [name,engine] of engines) {
  test(name + ' · each part prints its own content and nothing to press',async t => {
    const {page,url} = await open(t,engine);
    const title = await page.title();
    await press(page,'Print 2026-004');
    assert.deepEqual(await page.evaluate(() => window.printed),['Invoice 2026-004']);
    const paper = await onPaper(page);
    for (const words of ['Kade Bicycles','Anna de Vries','€ 195.35','How to pay 2026-004','write 2026-004 with it']) assert.ok(paper.includes(words),words + '\n' + paper);
    for (const words of ['2026-005','Print 2026','Paid today','Change 2026','Everything you sent','Clients','Save']) assert.ok(!paper.includes(words),words + '\n' + paper);
    assert.equal(await page.locator('#paper').isVisible(),false);
    assert.equal(await page.locator('#screen details[open]').count(),0);

    // Somebody else changes the page while the dialog is open.
    await send(url,'Demo teammate',{op:'change',id:'other',room:'main',at:0,action:{kind:'choose',choice:4,fields:{client:'Anna Visser'}},
      offer:(await send(url,'Demo teammate',{op:'view',room:'main'})).body.choices[3].form_id});
    await page.locator('#screen').getByText('Anna Visser').first().waitFor();
    assert.ok((await onPaper(page)).includes('Anna de Vries'));

    // Back on the page, the next thing to print is something else.
    await press(page,'Print 2026-005');
    const next = await onPaper(page);
    assert.ok(next.includes('Café Zuid') && !next.includes('Anna'),next);
    await page.keyboard.press('Shift');
    assert.equal(await page.title(),title);
    const all = await onPaper(page);
    for (const words of ['Invoices','Everything you sent','Invoice 2026-004','Invoice 2026-005']) assert.ok(all.includes(words),words);
    for (const words of ['Paid today','Print 2026','Change 2026','Clients','Verify replay','History','drafts']) assert.ok(!all.includes(words),words);
  });

  test(name + ' · paper is white, whatever the page looks like',async t => {
    const {page} = await open(t,engine);
    await press(page,'Print 2026-004');
    await page.emulateMedia({media:'print'});
    const found = await page.evaluate(() => [...document.querySelectorAll('#paper, #paper *')]
      .filter(node => node.getClientRects().length)
      .map(node => getComputedStyle(node))
      .filter(style => !['rgba(0, 0, 0, 0)','rgb(255, 255, 255)'].includes(style.backgroundColor) || style.boxShadow !== 'none').length);
    assert.equal(found,0);
    // The amounts stand under each other.
    const ends = await page.locator('#paper .stack .fact .value').evaluateAll(list => list.map(node => Math.round(node.getBoundingClientRect().right)));
    assert.equal(ends.length,5);
    assert.equal(new Set(ends).size,1,ends.join(' '));
  });
}

const list = 'Number\tClient\tSent\n2026-004\tAnna de Vries\t2026-12-01\n2026-005\tCafé Zuid\t2026-12-14';
const spoken = page => page.waitForFunction(() => document.getElementById('announce').textContent).then(found => found.jsonValue());
// An address that a browser doesn't trust has no clipboard.
const shut = old => page => page.addInitScript(works => {
  Object.defineProperty(navigator,'clipboard',{value:undefined});
  document.execCommand = () => {
    if (works) window.copied.push(document.activeElement.value);
    return works;
  };
},old);

for (const [name,engine] of engines) {
  test(name + ' · a list goes on the clipboard with its lines and tabs',async t => {
    const {page} = await open(t,engine);
    await page.getByRole('tab',{name:'Clients'}).click();
    const copy = page.locator('.copy').first();
    const before = await copy.boundingBox();
    const saved = await page.locator('#rail').innerText();
    await copy.click();
    await page.locator('.copy',{hasText:'Copied'}).waitFor();
    assert.deepEqual(await page.evaluate(() => window.copied),[list]);
    assert.equal(await spoken(page),'Copied');
    assert.deepEqual(await copy.boundingBox(),before);
    await page.getByRole('button',{name:'Copy all'}).waitFor();
    // Nothing happened to the rows, and no number key presses it.
    assert.equal(await page.locator('#rail').innerText(),saved);
    assert.equal(await copy.getAttribute('aria-keyshortcuts'),null);
    assert.equal(await page.getByRole('button',{name:'Copy nothing'}).isDisabled(),true);
    // It says something else by the third press, but nothing moved.
    await copy.click({clickCount:3,delay:60});
    assert.equal((await page.evaluate(() => window.copied)).at(-1),list);
    assert.equal(await page.locator('#said').textContent(),'');
  });
  test(name + ' · without a clipboard there is the old way, then the window, then the person',async t => {
    const {page} = await open(t,engine,{prepare:shut(true)});
    await page.getByRole('tab',{name:'Clients'}).click();
    await press(page,'Copy all');
    assert.equal(await spoken(page),'Copied');
    assert.deepEqual(await page.evaluate(() => window.copied),[list]);
    assert.equal(await page.locator('.to-copy').count(),0);

    await page.evaluate(() => {
      document.execCommand = () => false;
      window.pbcopy = text => window.copied.push('window: ' + text);
    });
    await page.getByRole('button',{name:'Copy all'}).click();
    await page.waitForFunction(() => window.copied.length === 2);
    assert.equal(await page.evaluate(() => window.copied[1]),'window: ' + list);

    await page.evaluate(() => { delete window.pbcopy; });
    await page.getByRole('button',{name:'Copy all'}).click();
    const box = page.locator('.to-copy');
    await box.waitFor();
    assert.equal(await box.evaluate(node => node.value.slice(node.selectionStart,node.selectionEnd)),list);
    await page.getByRole('button',{name:'Copy it from the box'}).waitFor();
    await page.getByRole('button',{name:'Copy all'}).click();
    assert.equal(await box.count(),1);
  });
}

const payments = {app:'tests/fixtures/pages/payments.shr',acceptDownloads:true};
const dated = `app Bills

table bills { id: Int, due: Date, name: Text }

pub(web) spark add(name: Text):
    needs bills.write
    bills.insert(due: today(), name: name)

page "Bills":
    needs bills.read
    form "Add" -> add:
        field name "Name"
    save "Late" as "late.csv":
        table "Name", "Days late":
            for bill in bills where bill.due < today():
                row bill.name, today() - bill.due
    text "{bills.count()} bills"
`;
// What the next press puts in the folder for downloads.
async function taken(page, press) {
  const [file] = await Promise.all([page.waitForEvent('download'),press()]);
  return [file.suggestedFilename(),await readFile(await file.path(),'utf8')];
}
const year = '\ufeffDay,Name,Amount\r\n2026-01-03,BAKKER JANSEN,-4.39\r\n2026-02-14,"Flowers; ""red"", 12",98.00\r\n,Together,93.61\r\n';

for (const [name,engine] of engines) {
  test(name + ' · a press gives the file of the page that they look at',async t => {
    const {page,url} = await open(t,engine,payments);
    const asked = [];
    page.on('request',request => {
      if (request.postData()?.includes('"file"')) asked.push(request.postDataJSON());
    });
    const save = page.locator('.copy').first(), before = await save.boundingBox();
    assert.equal(await save.getAttribute('title'),'payments-2026.csv');
    assert.equal(await save.getAttribute('aria-keyshortcuts'),null);
    // Two quick presses are one file.
    const files = [];
    page.on('download',file => files.push(file));
    assert.deepEqual(await taken(page,() => save.dblclick()),['payments-2026.csv',year]);
    await page.locator('.copy',{hasText:'Downloaded'}).waitFor();
    assert.equal(await spoken(page),'Downloaded');
    assert.deepEqual(await save.boundingBox(),before);
    assert.deepEqual([files.length,asked.length],[1,1]);
    await save.getByText('2026 for your accountant').waitFor();
    // The keyboard gets one as well, and stays there.
    await page.getByRole('button',{name:'All for Excel'}).focus();
    const [file,text] = await taken(page,() => page.keyboard.press('Enter'));
    assert.equal(file,'payments 3.csv');
    assert.ok(text.includes('\r\nBAKKER JANSEN;-4,39\r\n"Flowers; ""red"", 12";98,00\r\n'),text);
    assert.equal(await page.evaluate(() => document.activeElement.textContent),'Downloaded');
    const {at,history} = (await send(url,'Demo lead',{op:'view',room:'main'})).body;
    assert.deepEqual([at,history.length],[0,0]);

    // A mistake in one file says so, and the page goes on.
    const {choices:[{number}]} = (await send(url,'Demo teammate',{op:'view',room:'main'})).body;
    await send(url,'Demo teammate',{op:'change',id:'free',room:'main',at:0,
      action:{kind:'choose',choice:number,fields:{day:'2026-04-01',name:'Free',cents:0}}});
    await press(page,'Free');
    await page.locator('#error').getByText('There is no file, because of a mistake in the app. (').waitFor();
    assert.equal(await page.locator('.copy',{hasText:'Downloaded'}).count(),0);
    assert.equal((await taken(page,() => press(page,'All for Excel')))[0],'payments 4.csv');
    // What it said about the one before would only be about this one.
    assert.equal(await page.locator('#error').innerText(),'');
  });

  test(name + ' · a file of a page that is another one by now says so and draws that one',async t => {
    const {page} = await open(t,engine,payments);
    let changed = true;
    await page.route('**/api',route => {
      const body = route.request().postDataJSON();
      if (changed && body.op === 'file') body.file = 'another.csv';
      return route.continue({postData:JSON.stringify(body)});
    });
    const drawn = await page.locator('#screen').evaluateHandle(node => node.firstElementChild);
    await press(page,'2026 for your accountant');
    await page.locator('#error').getByText('This page changed in the meantime, so there is no file yet. Look at it again.').waitFor();
    await page.waitForFunction(node => !node.isConnected,drawn);
    changed = false;
    assert.deepEqual(await taken(page,() => press(page,'2026 for your accountant')),['payments-2026.csv',year]);
  });

  test(name + ' · a file has the date that they see, also when others went on',async t => {
    const dir = await mkdtemp(join(tmpdir(),'shrapnel-parts-'));
    t.after(() => rm(dir,{recursive:true,force:true}));
    const app = join(dir,'bills.shr'), db = join(dir,'bills.sqlite');
    await writeFile(app,dated);
    const add = (url,name) => async at => send(url,'Demo teammate',{op:'change',id:name,room:'main',at,
      action:{kind:'choose',choice:1,fields:{name}}});
    const before = await start(t,{app,db,now:'2026-12-17T09:00'});
    await add(before.url,'Rent')(0);
    await before.close();
    const {page,url} = await open(t,engine,{app,session:{db},acceptDownloads:true});
    const late = ['late.csv','\ufeffName,Days late\r\nRent,1\r\n'];
    // The page goes along while they type.
    await page.getByLabel('Name').fill('Water');
    assert.deepEqual(await taken(page,() => press(page,'Late')),late);
    await add(url,'Gas')(1);
    await page.getByText('2 bills').waitFor();
    assert.deepEqual(await taken(page,() => press(page,'Late')),late);
    // Another day is another page.
    await page.route('**/api',route => route.continue({postData:route.request().postData().replace('"now":"2026-12-18','"now":"2026-12-16')}));
    await press(page,'Late');
    await page.locator('#error').getByText('This page changed in the meantime, so there is no file yet.').waitFor();
    await page.unroute('**/api');
    await press(page,'Review changes');
    assert.deepEqual(await taken(page,() => press(page,'Late')),late);
    assert.equal(await page.getByLabel('Name').inputValue(),'Water');
  });
}

for (const [name,engine] of engines) {
  test(name + ' · a file is about whoever its button names, also a minute later',async t => {
    const dir = await mkdtemp(join(tmpdir(),'shrapnel-parts-'));
    t.after(() => rm(dir,{recursive:true,force:true}));
    // A practice room has its clock and its server in the tab.
    execFileSync(join(root,'frag'),['--app','examples/browser/editor.shr','site','--practice','/shifts/=tests/fixtures/pages/shifts.shr','--out',join(dir,'site')],{cwd:root});
    const browser = await engine.launch();
    t.after(() => browser.close());
    const page = await browser.newPage({acceptDownloads:true});
    page.setDefaultTimeout(6000);
    await page.clock.install({time:new Date(2026,11,20,14,0,20)});
    await page.goto(pathToFileURL(join(dir,'site/shifts/index.html')).href);
    const add = async (name,ends) => {
      await page.getByLabel('Name').fill(name);
      await page.getByLabel('Until').fill(ends);
      await press(page,'Add');
      await page.getByRole('heading',{name}).waitFor();
    };
    await add('Ann','14:01');
    await add('Bo','23:58');
    await page.getByLabel('Name').fill('Cy');
    // The page isn't of this minute yet, as after a computer slept.
    await page.clock.pauseAt(new Date(2026,11,20,14,0,50));
    await page.clock.setSystemTime(new Date(2026,11,20,14,1,20));
    const hours = line => ['hours.csv','\ufeffName,Ends\r\n' + line + '\r\n'];
    assert.deepEqual(await taken(page,() => press(page,'Hours of Ann')),hours('Ann,14:01'));
    assert.deepEqual(await taken(page,() => press(page,'Hours of Bo')),hours('Bo,23:58'));
    // Then it is, also while they type.
    await page.clock.runFor(120000);
    await page.getByRole('button',{name:'Hours of Ann'}).waitFor({state:'detached'});
    assert.equal(await page.getByLabel('Name').inputValue(),'Cy');
    assert.deepEqual(await taken(page,() => press(page,'Hours of Bo')),hours('Bo,23:58'));
  });
}

test('an invoice fits on one sheet',{skip:!browsers({chromium}).length},async t => {
  const {page} = await open(t,chromium);
  await press(page,'Print 2026-004');
  const pdf = (await page.pdf({format:'A4'})).toString('latin1');
  assert.equal(pdf.match(/\/Type\s*\/Page\b/g).length,1);
});

for (const [name,engine] of engines) {
  test(name + ' · a number says what it counts on one line',async t => {
    const {page} = await open(t,engine,{viewport:{width:360,height:800}});
    const shown = await page.locator('#screen .metric .value, #screen .bar .duration').allInnerTexts();
    assert.deepEqual(shown.map(text => text.replace(/\u00a0/g,' ')),['€ 401.45','-€ 264.45','40,145 g','$401.45','€ 401.45 / € 1,000.00']);
    assert.equal(await page.locator('#screen .bar').getAttribute('title'),'€ 0.00–€ 401.45 / € 1,000.00');
    const lines = await page.locator('#screen .metric .value, #screen .bar .duration').evaluateAll(list =>
      list.map(node => node.offsetHeight / parseFloat(getComputedStyle(node).lineHeight)));
    assert.ok(lines.every(many => many < 1.5),lines.join(' '));
  });
}

for (const [name,engine] of engines) {
  test(name + ' · a bar draws what fits, and says the real numbers',async t => {
    const {page} = await open(t,engine,{app:'tests/fixtures/pages/goals.shr'});
    // How much of it is full, and where that ends.
    const drawn = () => page.locator('#screen .bar').evaluateAll(bars => bars.map(bar => {
      const [track,fill] = [bar.querySelector('.track'),bar.querySelector('.fill')].map(node => node.getBoundingClientRect());
      return [Math.round(fill.width / track.width * 100),fill.right <= track.right + .5,bar.querySelector('.duration').textContent.replace(/\u00a0/g,' ')];
    }));
    assert.deepEqual(await drawn(),[[90,true,'€ 900.00 / € 1,000.00'],[0,true,'€ 0.00 / € 500.00'],[100,true,'€ 25.00']]);
    for (const [goal,amount,now] of [['Bike','300','€ 1,200.00'],['Trip','-50','-€ 50.00']]) {
      const form = page.locator('form',{has:page.getByRole('button',{name:'Put aside for ' + goal})});
      await form.getByLabel('How much').fill(amount);
      await form.getByRole('button').click();
      await page.locator('#screen .bar .duration',{hasText:now}).waitFor();
    }
    assert.deepEqual((await drawn()).map(([part]) => part),[100,0,100]);
    assert.equal(await page.locator('#screen .bar').first().getAttribute('title'),'€ 0.00–€ 1,200.00 / € 1,000.00');
  });
}

// Nothing here reaches the network, mail or a phone.
const closed = async page => {
  await page.context().route('https://**',route => route.fulfill({contentType:'text/html',body:'Outside'}));
  await page.addInitScript(() => {
    window.asked = [];
    window.ipc = {postMessage:text => window.asked.push(text)};
  });
};
const letter = 'mailto:anna@example.com?subject=Invoice%202026-004&body=Dear%20Anna%20de%20Vries,%0D%0A%0D%0A';
const map = 'https://example.com/map?q=Kerkstraat%2012%0D%0A1017%20GC%20Amsterdam';

for (const [name,engine] of engines) {
  test(name + ' · a link opens next to the page, and no address is no link',async t => {
    const {page,url} = await open(t,engine,{prepare:closed});
    await page.getByRole('tab',{name:'Clients'}).click();
    const links = page.locator('#screen a.link');
    assert.deepEqual(await links.evaluateAll(list => list.map(link => [link.textContent,link.getAttribute('href'),link.target])),[
      ['anna@example.com',letter,''],
      ['Map for 2026-004',map,'_blank'],
      ['Map for 2026-005','https://example.com/map?q=Zuidplein%203%0D%0A3083%20CW%20Rotterdam','_blank'],
      ['Help','https://example.com/help','_blank'],
    ]);
    const [other] = await Promise.all([page.waitForEvent('popup'),links.nth(1).click()]);
    await other.waitForLoadState();
    assert.equal(other.url(),map);
    assert.equal(await other.evaluate(() => window.opener),null);
    assert.ok(page.url().startsWith(url));
    // Paper can't be pressed.
    await page.emulateMedia({media:'print'});
    assert.equal(await links.first().evaluate(link => getComputedStyle(link).textDecorationLine),'none');
  });

  test(name + ' · the window of an app hands a link to the computer',async t => {
    const script = await readFile(join(root,'src/window.js'),'utf8');
    const {page,url} = await open(t,engine,{prepare:async page => {
      await closed(page);
      await page.addInitScript(script);
    }});
    let windows = 0;
    page.on('popup',() => windows++);
    await page.getByRole('tab',{name:'Clients'}).click();
    const links = page.locator('#screen a.link');
    assert.deepEqual(await page.evaluate(() => window.asked),[]);
    await links.nth(0).click();
    await links.nth(1).click({modifiers:['Shift']});
    await links.nth(3).focus();
    await page.keyboard.press('Enter');
    assert.deepEqual(await page.evaluate(() => window.asked),['open ' + letter,'open ' + map,'open https://example.com/help']);
    // Only a person can do it.
    await links.nth(3).evaluate(link => {
      document.addEventListener('click',event => event.preventDefault(),{once:true});
      link.click();
    });
    assert.equal(await page.evaluate(() => window.asked.length),3);
    assert.equal(windows,0);
    assert.ok(page.url().startsWith(url));
  });
}

for (const [name,engine] of engines) {
  test(name + ' · panels in a grid begin at one height, and an amount stays whole',async t => {
    const {page} = await open(t,engine,{app:'tests/fixtures/pages/run.shr',viewport:{width:900,height:800}});
    const panels = await page.locator('.grid > .panel').evaluateAll(all => all.map(node => {
      const [box,heading,text] = [node,...node.querySelectorAll('.heading,.text')].map(part => part.getBoundingClientRect());
      return [box.top,heading.top - box.top,text.top - heading.bottom < 12];
    }));
    assert.equal(panels.length,3);
    for (const place of panels) assert.deepEqual(place,panels[0]);
    // Each line ends where a number does.
    const lines = await page.locator('.bar .duration').evaluateAll(all => all.map(node => {
      const [text,range] = [node.firstChild,document.createRange()];
      let last, said = '';
      for (let at = 0; at < text.length; at += 1) {
        range.setStart(text,at);
        range.setEnd(text,at + 1);
        const {top} = range.getBoundingClientRect();
        if (last !== undefined && top > last + 4) said += '|';
        last = top;
        said += text.data[at];
      }
      return said.replace(/\u00a0/g,' ');
    }));
    assert.deepEqual(lines,['€ 25.00 / |€ 200.00','€ 12,345.00 / |€ 15,000.00','€ 120.00 / |€ 100.00']);
  });
}

const tools = 'tests/fixtures/pages/tools.shr';
const panel = (page,tool) => page.locator('.panel').filter({has:page.getByRole('heading',{name:tool,exact:true})});
for (const [name,engine] of engines) {
  test(name + ' · a field suggests what was there before, and takes something else',async t => {
    const {page,url} = await open(t,engine,{app:tools});
    const opened = () => page.locator('summary',{hasText:'Lend a tool'}).click();
    const texts = field => field.evaluate(node => [...node.list.options].map(({value}) => value));
    const tool = page.getByLabel('Tool',{exact:true}), who = page.getByLabel('Who has it',{exact:true});
    await opened();
    assert.deepEqual([await texts(tool),await texts(who)],[['drill','Ladder'],['Ben','Chris']]);
    assert.equal(await tool.getAttribute('type'),'text');
    await tool.fill('Saw');
    await who.pressSequentially('Émile');
    await page.keyboard.press('Enter');
    await panel(page,'Saw').waitFor();

    // Next time it is one of them.
    await opened();
    assert.deepEqual([await texts(tool),await texts(who)],[['drill','Ladder','Saw'],['Ben','Chris','Émile']]);
    await press(page,'Lend it');
    await page.locator('.entry-field',{has:tool}).locator('[id$=-error]:visible').waitFor();

    // One Enter sends what they typed, also while the browser shows a text like it.
    await tool.fill('Plane');
    await who.click();
    await page.keyboard.type('Ben',{delay:40});
    await page.waitForTimeout(300);
    await page.keyboard.press('Enter');
    await panel(page,'Plane').locator('.text',{hasText:'Ben'}).waitFor();

    // A long list is on the page once, for all forms that have it.
    for (let at = 2; at < 10; at += 1) {
      const {status} = await send(url,'Demo teammate',{op:'change',room:'main',at,id:'more-' + at,action:{kind:'choose',choice:'lend',fields:{tool:'Tool ' + at,who:'Person ' + at}}});
      assert.equal(status,200);
    }
    await page.reload();
    await panel(page,'Tool 9').waitFor();
    for (const row of ['Ladder','Saw']) await panel(page,row).locator('summary',{hasText:'Hand it on'}).click();
    const now = page.getByLabel('Who has it now');
    assert.deepEqual(await now.evaluateAll(all => all.map(node => node.list.options.length)),[12,12]);
    assert.equal(await now.evaluateAll(all => new Set(all.map(node => node.list)).size),1);

    // A text of two lines keeps them, although people pick from single ones.
    const names = 'Dana\nand Eva';
    const {body} = await send(url,'Demo teammate',{op:'view',room:'main'});
    const {number:choice} = body.choices.find(({action,detail}) => action === 'hand_on' && detail === 'Ladder');
    const {status} = await send(url,'Demo teammate',{op:'change',room:'main',at:body.at,id:'two',action:{kind:'choose',choice,fields:{who:names}}});
    assert.equal(status,200);
    await page.reload();
    await panel(page,'Ladder').locator('.text',{hasText:'Dana'}).waitFor();
    await panel(page,'Ladder').locator('summary',{hasText:'Hand it on'}).click();
    assert.equal(await now.first().inputValue(),names);
  });

  test(name + ' · a form that is done folds away, unless it shows what it added',async t => {
    const {page} = await open(t,engine,{app:tools});
    const box = (row,label) => row.locator('details').filter({has:page.locator('summary',{hasText:label})});
    const ladder = panel(page,'Ladder'), hand = box(ladder,'Hand it on'), remarks = box(ladder,'Remarks');
    await hand.locator('summary').click();
    // The heading of the panel says it already.
    assert.equal(await hand.locator('.detail').count(),0);
    await hand.getByLabel('Who has it now').fill('Dana');
    await page.keyboard.press('Enter');
    await ladder.locator('.text',{hasText:'Dana'}).waitFor();
    assert.equal(await hand.evaluate(node => node.open),false);
    assert.equal(await page.evaluate(() => document.activeElement.textContent),'Hand it on');

    await remarks.locator('summary').click();
    for (const words of ['Asked for it.','Comes on Friday.']) {
      await remarks.getByRole('textbox').fill(words);
      await remarks.getByRole('button',{name:'Add a remark'}).click();
      await remarks.locator('.text',{hasText:words}).waitFor();
      assert.equal(await remarks.evaluate(node => node.open),true);
      assert.equal(await remarks.getByRole('textbox').inputValue(),'');
    }
  });

  test(name + ' · each part of a panel has its place and its colour',async t => {
    for (const width of [1100,390]) {
      const {page} = await open(t,engine,{app:tools,viewport:{width,height:900}});
      const ladder = panel(page,'Ladder');
      const style = (locator,name) => locator.evaluate((node,name) => getComputedStyle(node)[name],name);
      const [heading,who] = [ladder.locator('.heading'),ladder.locator('.text').first()];
      const [above,below] = [await heading.boundingBox(),await who.boundingBox()];
      assert.ok(below.y >= above.y + above.height && Math.abs(below.x - above.x) < 1,'a short text stands below its heading');
      const [line,note] = await Promise.all(['.heading','.caption'].map(part => panel(page,'drill').locator(part).boundingBox()));
      assert.ok(note.y < line.y + line.height && note.x > line.x + 40,'a short caption stands at the end of its line');

      // Late is said by the edge and the heading. The rest can be read as ever.
      const drill = panel(page,'Drill');
      for (const [part,name,same] of [['.heading','color',false],['.text','color',true],['.bar .duration','color',true],['summary','color',true]])
        assert.equal(await style(ladder.locator(part).first(),name) === await style(drill.locator(part).first(),name),same,part);
      assert.notEqual(await style(ladder,'borderTopColor'),await style(drill,'borderTopColor'));

      // A remark is a box, on the page and in a panel.
      const lies = await page.locator('.notice').evaluateAll(all => all.map(node => {
        const color = node => getComputedStyle(node).backgroundColor;
        let around = node.parentElement;
        while (/, 0\)|transparent/.test(color(around))) around = around.parentElement;
        return [color(node) !== color(around),getComputedStyle(node).boxShadow !== 'none'].join();
      }));
      assert.deepEqual([...new Set(lies)],['true,true']);

      // One of the two is filled, and they are as easy to press.
      const [main,other] = ['Got it back','Call Ben'].map(name => ladder.locator('button',{hasText:name}));
      assert.notEqual(await style(main,'backgroundColor'),await style(other,'backgroundColor'));
      assert.deepEqual(await page.locator('#screen .metric .value').allInnerTexts(),['24,992']);
      assert.deepEqual(await page.locator('#screen .bar .duration').allInnerTexts(),['411 / 30','10 / 30']);
      await page.close();
    }
  });
}

test('everybody can read and reach these parts',{skip:!browsers({chromium}).length},async t => {
  for (const [width,app] of [[1100],[360],[1100,tools],[360,tools]]) {
    const {page} = await open(t,chromium,{app,viewport:{width,height:800},prepare:shut(false)});
    const audit = async () => {
      const found = await page.evaluate(async () => (await window.axe.run(document,{
        runOnly:{type:'tag',values:['wcag2a','wcag2aa','wcag21a','wcag21aa','wcag22aa']}
      })).violations.map(v => [v.id,v.nodes.map(n => [n.target,n.failureSummary])]));
      assert.deepEqual(found,[]);
      const [whole,seen] = await page.evaluate(() => [document.documentElement.scrollWidth,window.innerWidth]);
      assert.ok(whole <= seen,whole + ' > ' + seen);
    };
    await page.evaluate(axe.source);
    await audit();
    for (const fold of app ? await page.locator('summary').all() : []) await fold.click();
    await audit();
    if (app) continue;
    await page.getByRole('tab',{name:'Clients'}).click();
    await press(page,'Copy all');
    await page.locator('.to-copy').waitFor();
    await audit();
  }
});

test('a page writes an amount as Rust does, for agents and static pages',async () => {
  const source = await readFile(join(root,'src/player/fields.js'),'utf8');
  const {measured} = new Function('CSS','window',source + '\nreturn {measured};')({supports:() => true},{});
  // `a_number_says_what_it_counts` has the same list.
  for (const [number,places,unit,text] of [
    [125000,2,'€','€ 1,250.00'],
    [-1366,2,'€','-€ 13.66'],
    [1250,2,'$','$12.50'],
    [-5,2,'US$','-US$0.05'],
    [3000,undefined,'¥','¥3,000'],
    [1250,2,'EUR','12.50 EUR'],
    [-1250,undefined,'kg','-1,250 kg'],
    [100,undefined,'¢','100 ¢'],
    [21,undefined,'%','21 %'],
  ]) assert.equal(measured(number,places,unit),text);
});

test('a page writes the end of a bar as Rust does, for drills',async () => {
  const files = await Promise.all(['fields','render'].map(name => readFile(join(root,`src/player/${name}.js`),'utf8')));
  const only = /function barText\(.*?\n}\n/s.exec(files[1])[0];
  const {barText} = new Function('CSS','window',files[0] + only + '\nreturn {barText};')({supports:() => true},{});
  // `a_bar_from_zero_says_of_how_much` has the same list.
  for (const [from,to,of,unit,text,wanted,decimals] of [
    [0,88,304,'','Pages','88 / 304'],
    [0,1200,30400,'pages','x','1,200 / 30,400 pages'],
    [0,40,100,'%','x','40 %'],
    [0,12,20,'of 20','x','12 of 20'],
    [0,5,0,'','x','5'],
    [0,1200,30400,'','1200 of 30400 pages','1,200'],
    [0,1200,30400,'','Pages, at most 30,400.','1,200'],
    [0,1200,30400,'','Pages of 304','1,200 / 30,400'],
    [8,1200,3000,'ms','x','1,192 ms'],
    [0,1250,200000,'€','x','€ 12.50 / € 2,000.00',2],
  ]) assert.equal(barText({from,to,of,unit,text,decimals}).replaceAll('\u00a0',' '),wanted);
  assert.equal(barText({from:0,to:3,of:9,unit:'l',text:'x'},true),'3 l');
});
