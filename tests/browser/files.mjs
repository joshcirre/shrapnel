// A field that takes the text of a file: choosing one and dropping one, what the
// page makes of it, and everything a typed text survives too.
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

const app = 'tests/fixtures/pages/bank.shr';
const engines = browsers({chromium,firefox,webkit});
const lead = 'Demo lead';

async function show(t, engine, url, width = 800) {
  const browser = await engine.launch();
  t.after(() => browser.close());
  const page = await browser.newPage({viewport:{width,height:800},reducedMotion:'reduce'});
  const errors = [];
  t.after(() => assert.deepEqual(errors,[]));
  page.setDefaultTimeout(6000);
  page.on('pageerror',error => errors.push(String(error)));
  await page.goto(url);
  await page.locator('#screen > *').first().waitFor();
  return page;
}
async function open(t, engine, {width,program = app} = {}) {
  const {url} = await start(t,{app:program});
  return {url,page:await show(t,engine,url,width)};
}
async function folder(t) {
  const dir = await mkdtemp(join(tmpdir(),'shrapnel-files-'));
  t.after(() => rm(dir,{recursive:true,force:true}));
  return dir;
}
// The same program with something else in the place of a part of it.
async function changed(t, ...parts) {
  let source = await readFile(join(root,app),'utf8');
  for (const [from,to] of parts) {
    assert.ok(source.includes(from),from);
    source = source.replace(from,to);
  }
  const file = join(await folder(t),'bank.shr');
  await writeFile(file,source);
  return file;
}

const form = (page, label = 'Add the payments') => page.getByRole('form',{name:label,exact:true});
const chooser = (page, label) => form(page,label).getByRole('button',{name:/Choose (a|another) file$/});
const press = (page, label = 'Add the payments') => form(page,label).getByRole('button',{name:label,exact:true}).click();
// What is there in a moment, because a file has to be read first.
async function soon(node, words) {
  const now = () => node.evaluate(node => node.innerText);
  for (let i = 0; i < 100 && await now() !== words; i++) await new Promise(done => setTimeout(done,50));
  assert.equal(await now(),words);
}
const none = 'or drop it here';
const says = (page, words) => soon(form(page).locator('.chosen'),words);
const problem = (page, words) => soon(form(page).locator('.entry-field .entry-error'),words);
const text = page => form(page).locator('[data-field]').evaluate(node => node.value);
const payments = page => page.locator('.metric').filter({hasText:'Payments'}).locator('.value');
const count = (page, number) => payments(page).filter({hasText:new RegExp('^' + number + '$')}).waitFor();
const csv = (...lines) => ['Date;Amount',...lines,''].join('\n');
const made = (name, content) => ({name,mimeType:'text/csv',buffer:Buffer.from(content)});
async function pick(page, file, label) {
  const [panel] = await Promise.all([page.waitForEvent('filechooser'),chooser(page,label).click()]);
  await panel.setFiles(file);
}
// Somebody lets go of files there.
async function drop(page, target, files, isDirectory = false) {
  const data = await page.evaluateHandle(({files,isDirectory}) => {
    const data = new DataTransfer();
    for (const {name,content} of files) data.items.add(new File([content],name));
    window.DataTransferItem.prototype.webkitGetAsEntry = () => ({isDirectory});
    return data;
  },{files,isDirectory});
  for (const kind of ['dragover','drop']) await target.dispatchEvent(kind,{dataTransfer:data});
}
// Somebody else adds a payment.
async function addToo(url) {
  const {body} = await send(url,lead,{op:'view',room:'main'});
  const {number} = body.choices.find(({action}) => action === 'note');
  const {status} = await send(url,'Demo teammate',{op:'change',id:'other',room:'main',at:body.at,action:{kind:'choose',choice:number,fields:{line:'Too'}}});
  assert.equal(status,200);
}
// The changes that the page sends, one after the other. `until` holds them back.
async function sent(page) {
  const seen = [];
  const answers = {open:Promise.resolve(),broken:false};
  await page.route('**/api',async route => {
    const request = route.request().postDataJSON();
    if (request.op !== 'change') return route.continue();
    seen.push(request);
    if (answers.broken) return route.abort('failed');
    const response = await route.fetch();
    await answers.open;
    return route.fulfill({response});
  });
  answers.hold = () => { answers.open = new Promise(done => { answers.go = done; }); };
  return Object.assign(answers,{seen,files:() => seen.map(({action}) => action.fields.content)});
}
async function looks(page) {
  await page.evaluate(axe.source);
  const found = await page.evaluate(async () => {
    const report = await window.axe.run(document,{runOnly:{type:'tag',values:['wcag2a','wcag2aa','wcag21a','wcag21aa','best-practice']}});
    return report.violations.map(v => [v.id,v.nodes.map(n => [n.target,n.failureSummary])]);
  });
  assert.deepEqual(found,[]);
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth));
}

test('a file is read the way it was written',async () => {
  const source = await readFile(join(root,'src/player/files.js'),'utf8');
  const {readFile:read} = new Function('document',source + '\nreturn {readFile};')({addEventListener() {}});
  const said = 'Naam;Bedrag\nJosé;12,50\nŁukasz;€ 3\n';
  const plain = 'Naam;Bedrag\nJosé;12,50\n';
  const wide = (text, swap) => {
    const bytes = Buffer.from(text,'utf16le');
    return swap ? bytes.swap16() : bytes;
  };
  const mark = (...bytes) => Buffer.from(bytes);
  const crlf = said.replaceAll('\n','\r\n');
  for (const [name,bytes,text = said] of [
    ['UTF-8',Buffer.from(said)],
    ['UTF-8 with a mark',Buffer.concat([mark(0xef,0xbb,0xbf),Buffer.from(crlf)])],
    ['UTF-16 with a mark',Buffer.concat([mark(0xff,0xfe),wide(crlf)])],
    ['UTF-16 with a mark, the other way round',Buffer.concat([mark(0xfe,0xff),wide(said,true)])],
    ['UTF-16',wide(said)],
    ['UTF-16, the other way round',wide(crlf,true)],
    ['Windows-1252',Buffer.from(plain,'latin1'),plain],
    ['the euro of Windows-1252',Buffer.from([0x80,0x20,0x33]),'€ 3'],
    ['line ends of an old Mac',Buffer.from('a\rb\r'),'a\nb\n'],
    ['every kind of line end',Buffer.from('a\r\nb\rc\nd'),'a\nb\nc\nd'],
  ]) assert.equal(await read(new File([bytes],'payments.CSV'),['csv','txt'],655360),text,name);
  const refuses = (name, bytes, reason, endings = ['csv','txt']) =>
    assert.rejects(read(new File([bytes],name),endings,655360),{message:reason},name);
  const excel = mark(0x50,0x4b,3,4,0,0), old = mark(0xd0,0xcf,0x11,0xe0,0,0);
  const instead = name => '“' + name + '” is a spreadsheet. Open it, save it as CSV, and choose that file.';
  await refuses('December.xlsx',excel,instead('December.xlsx'));
  await refuses('December.numbers','x',instead('December.numbers'));
  await refuses('December.csv',excel,instead('December.csv'));
  await refuses('December.csv',old,instead('December.csv'));
  await refuses('December.xls',old,'“December.xls” is a spreadsheet. Open it, save it as .txt, and choose that file.',['txt']);
  await refuses('photo.png','x','Choose a file that ends in .csv or .txt. “photo.png” doesn’t.');
  await refuses('payments','x','Choose a file that ends in .csv, .tab or .txt. “payments” doesn’t.',['csv','tab','txt']);
  await refuses('December.csv','','“December.csv” is empty. Choose another file.');
  await refuses('December.csv',' \r\n\r\n','“December.csv” is empty. Choose another file.');
  await refuses('December.csv',mark(1,0,0,2,0,7,9,0,3),'There is no text in “December.csv”. Choose another file.');
  const split = ' Split it, for example by month, and send one part at a time.';
  await refuses('Year.csv','x'.repeat(700_000),'“Year.csv” has 700 KB, and about 500 KB fits.' + split);
  await refuses('Year.csv','x'.repeat(2_000_000),'“Year.csv” has 2000 KB, and about 500 KB fits.' + split);
  // Each quote and each line end takes twice the room when it is sent.
  await refuses('Year.csv','"a";"b"\n'.repeat(60_000),'“Year.csv” has 480 KB, and about 400 KB fits.' + split);
  // Also of a year that nobody has to read to its end to see that.
  await refuses('Year.csv','"a";"b"\n'.repeat(600_000),'“Year.csv” has 4800 KB, and about 400 KB fits.' + split);
  // Their computer counts an é there as one byte. A part of the size it says goes.
  const written = size => Buffer.from('é'.repeat(size),'latin1');
  await refuses('Year.csv',written(400_000),'“Year.csv” has 400 KB, and about 320 KB fits.' + split);
  assert.equal(await read(new File([written(320_000)],'part.csv'),['csv'],655360),'é'.repeat(320_000));
});

for (const [name,engine] of engines) {
  test(name + ': somebody chooses a file and sends it',async t => {
    const {page,url} = await open(t,engine);
    const {seen} = await sent(page);
    await says(page,none);
    // It says so if they forget.
    await press(page);
    await problem(page,'Choose a file for “The file from your bank”.');
    assert.equal(await page.evaluate(() => document.activeElement.innerText),'Choose a file');
    const name = 'betalingen <b>.csv', content = csv('2026-12-01;12,50 José','2026-12-02;7,25');
    await pick(page,made(name,content.replaceAll('\n','\r\n')));
    await problem(page,'');
    await says(page,'betalingen <b>.csv, 3 lines\nDate;Amount');
    assert.equal(await page.locator('#announce').textContent(),'betalingen <b>.csv, 3 lines');
    assert.equal(await text(page),content);
    // The text is nowhere else, and nobody has to wade through it.
    assert.equal(await page.evaluate(() => document.documentElement.outerHTML.includes('7,25')),false);
    await press(page);
    await count(page,2);
    assert.equal(seen.length,1);
    assert.equal(seen[0].action.fields.content,content);
    assert.ok(!JSON.stringify(seen).includes('betalingen'));
    // Ready for the next one.
    await says(page,none);
    assert.equal(await text(page),'');
    assert.match(await page.locator('#history').innerText(),/3 lines/);
    assert.equal(await page.evaluate(() => document.querySelector('#history').innerHTML.includes('7,25')),false);
    // What the app refuses stays, and so does its name.
    await pick(page,made('leeg.csv',csv()));
    await press(page);
    await form(page).getByText('There are no payments in this file.').waitFor();
    await says(page,'leeg.csv, 1 line\nDate;Amount');
    // Another file that can't be read takes nothing away.
    await pick(page,made('foto.png','x'));
    await problem(page,'Choose a file that ends in .csv or .txt. “foto.png” doesn’t.');
    await says(page,'leeg.csv, 1 line\nDate;Amount');
    await form(page).getByRole('button',{name:'Remove leeg.csv'}).click();
    await problem(page,'');
    await says(page,none);
    const {body} = await send(url,lead,{op:'view',room:'main'});
    assert.equal(body.at,1);
  });

  test(name + ': a file goes with the keyboard alone',async t => {
    const {page} = await open(t,engine);
    // A browser has to know first that somebody listens. A key is quicker than that.
    let panels = 0;
    page.on('filechooser',() => panels++);
    // On a Mac, Tab goes only to fields in WebKit, unless somebody asks for more.
    const tab = engine === webkit ? 'Alt+Tab' : 'Tab';
    const at = () => page.evaluate(() => document.activeElement.id.split('-').at(-1));
    await page.getByLabel('Payment',{exact:true}).focus();
    for (let i = 0; i < 4 && await at() !== 'choose'; i++) await page.keyboard.press(tab);
    const [panel] = await Promise.all([page.waitForEvent('filechooser'),page.keyboard.press('Enter')]);
    await panel.setFiles(made('a.csv',csv('one')));
    await form(page).getByText('a.csv, 2 lines').waitFor();
    assert.equal(await at(),'choose');
    await page.keyboard.press(tab);
    await page.keyboard.press(tab);
    await page.keyboard.press('Enter');
    await count(page,1);
    // The cursor waits for the next file, and one Enter too many opens nothing.
    assert.equal(await at(),'choose');
    await page.keyboard.press('Enter');
    await page.waitForTimeout(200);
    assert.equal(panels,1);
    const [next] = await Promise.all([page.waitForEvent('filechooser'),page.keyboard.press('Enter')]);
    await next.setFiles(made('b.csv',csv('two')));
    await form(page).getByText('b.csv, 2 lines').waitFor();
    // The same goes for the space bar, pressed twice.
    await form(page).getByRole('button',{name:'Add the payments',exact:true}).focus();
    await page.keyboard.press('Space');
    await page.keyboard.press('Space');
    await count(page,2);
    await page.waitForTimeout(200);
    assert.equal(panels,2);
    assert.equal(await at(),'choose');
    await page.waitForTimeout(1000);
    await Promise.all([page.waitForEvent('filechooser'),page.keyboard.press('Space')]);
  });

  test(name + ': a chosen file survives what a typed text survives',async t => {
    const {page,url} = await open(t,engine);
    const answers = await sent(page);
    // The page is drawn again behind the panel where they look for a file.
    answers.hold();
    await page.getByLabel('Payment',{exact:true}).fill('By hand');
    await page.getByLabel('Payment',{exact:true}).press('Enter');
    const [panel] = await Promise.all([page.waitForEvent('filechooser'),chooser(page).click()]);
    const before = await form(page).elementHandle();
    answers.go();
    await count(page,1);
    assert.equal(await before.evaluate(node => node.isConnected),false);
    await panel.setFiles(made('a.csv',csv('one','two')));
    await form(page).getByText('a.csv, 3 lines').waitFor();
    // Somebody else adds one, and they look at that first.
    await addToo(url);
    await page.getByRole('button',{name:'Review changes'}).click();
    await count(page,2);
    await says(page,'a.csv, 3 lines\nDate;Amount');
    // No answer. The same request goes again.
    answers.broken = true;
    await press(page);
    await page.getByRole('button',{name:'Try again'}).waitFor();
    await says(page,'a.csv, 3 lines\nDate;Amount');
    answers.broken = false;
    await page.getByRole('button',{name:'Try again'}).click();
    await count(page,4);
    const tries = answers.seen.slice(1);
    assert.ok(tries.length > 1);
    for (const request of tries) assert.deepEqual(request,tries[0]);
    assert.equal(tries[0].action.fields.content,csv('one','two'));
    // The next ones wait for their turn, and nobody reads all of them.
    answers.seen.length = 0;
    answers.hold();
    for (const name of ['b','c','d']) {
      await pick(page,made(name + '.csv',csv(name)));
      await press(page);
    }
    assert.equal(await page.locator('#waiting p').textContent(),'Next: “c.csv, 2 lines”, “d.csv, 2 lines”');
    answers.go();
    await count(page,7);
    assert.deepEqual(answers.files(),['b','c','d'].map(name => csv(name)));
    await says(page,none);
    // Going back in time asks first.
    await pick(page,made('e.csv',csv('five')));
    await page.getByRole('button',{name:'The start'}).click();
    await page.getByRole('button',{name:'Keep editing'}).click();
    await says(page,'e.csv, 2 lines\nDate;Amount');
  });

  test(name + ': a file that takes long to read is waited for',async t => {
    const {page} = await open(t,engine);
    const {seen} = await sent(page);
    // It can be on a slow disk, or still have to come from somewhere.
    await page.evaluate(() => {
      const read = File.prototype.arrayBuffer;
      window.ready = Promise.resolve();
      File.prototype.arrayBuffer = async function () {
        await window.ready;
        return read.call(this);
      };
    });
    const hold = () => page.evaluate(() => { window.ready = new Promise(done => { window.go = done; }); });
    const go = () => page.evaluate(() => window.go());
    await pick(page,made('a.csv',csv('one')));
    await says(page,'a.csv, 2 lines\nDate;Amount');
    // What they chose last goes, and never the one before it.
    await hold();
    await pick(page,made('b.csv',csv('one','two')));
    await press(page);
    await problem(page,'“b.csv” is still being read. Press again in a moment.');
    await go();
    await says(page,'b.csv, 3 lines\nDate;Amount');
    await problem(page,'');
    // One that they took out doesn't come back.
    await hold();
    await pick(page,made('c.csv',csv('three')));
    await form(page).getByRole('button',{name:'Remove b.csv'}).click();
    await go();
    await page.waitForTimeout(200);
    await says(page,none);
    await pick(page,made('d.csv',csv('one','two')));
    await says(page,'d.csv, 3 lines\nDate;Amount');
    await press(page);
    await count(page,2);
    assert.deepEqual(seen.map(({action}) => action.fields.content),[csv('one','two')]);
  });

  test(name + ': why a file was refused stays on a page that changes right after',async t => {
    const {page} = await open(t,engine);
    const answers = await sent(page);
    answers.hold();
    await pick(page,made('a.csv',csv('one')));
    await says(page,'a.csv, 2 lines\nDate;Amount');
    await press(page);
    await pick(page,made('photo.png','x'));
    const why = 'Choose a file that ends in .csv or .txt. “photo.png” doesn’t.';
    await problem(page,why);
    answers.go();
    await count(page,1);
    await says(page,none);
    await problem(page,why);
    // In the past there is nothing to choose, and after that it is over.
    await page.getByRole('button',{name:'The start'}).click();
    await count(page,0);
    await problem(page,'');
    await page.getByRole('button',{name:/^Latest/}).click();
    await count(page,1);
    await problem(page,'');
  });

  test(name + ': a file whose form is gone is named, and can be copied',async t => {
    const program = await changed(t,
      ['    form "Add the payments" -> add_file:\n        field content','    if payments.count() == 0:\n        form "Add the payments" -> add_file:\n            field content']);
    const {page,url} = await open(t,engine,{program});
    await pick(page,made('a.csv',csv('7.25')));
    await says(page,'a.csv, 2 lines\nDate;Amount');
    await addToo(url);
    await page.getByRole('button',{name:'Review changes'}).click();
    await count(page,1);
    const lost = page.locator('#lost');
    assert.equal(await lost.locator('p').textContent(),'You typed “The file from your bank: a.csv, 2 lines” in a form that is gone.');
    assert.equal(await page.evaluate(() => document.documentElement.outerHTML.includes('7.25')),false);
    await page.evaluate(() => Object.defineProperty(navigator,'clipboard',{value:{writeText:async text => { window.copied = text; }}}));
    await lost.getByRole('button',{name:'Copy'}).click();
    await lost.getByRole('button',{name:'Copied'}).waitFor();
    assert.equal(await page.evaluate(() => window.copied),csv('7.25'));
  });

  test(name + ': a file can be dropped on the page',async t => {
    const {page,url} = await open(t,engine);
    const field = form(page).locator('.file');
    const one = [{name:'a.csv',content:csv('one')}];
    await drop(page,field,one);
    await form(page).getByText('a.csv, 2 lines').waitFor();
    // Anywhere, as long as one field for it is there to be seen.
    await drop(page,page.getByRole('heading',{name:'Payments'}),[{name:'b.csv',content:csv('one','two')}]);
    await form(page).getByText('b.csv, 3 lines').waitFor();
    assert.equal(await page.locator('.over').count(),0);
    for (const [files,isFolder,why] of [
      [[...one,...one],false,'Drop one file at a time.'],
      [[{name:'December',content:''}],true,'“December” is a folder. Open it, and choose a file in it.'],
    ]) {
      await drop(page,field,files,isFolder);
      await form(page).locator('.entry-error').filter({hasText:why}).waitFor();
      await says(page,'b.csv, 3 lines\nDate;Amount');
    }
    // With two of them it has to be on one of them.
    await page.locator('summary').filter({hasText:'Letters'}).click();
    await drop(page,page.locator('#intro'),one);
    await page.locator('#said p').filter({hasText:'Drop the file on “The file from your bank” or “Letter”.'}).waitFor();
    await says(page,'b.csv, 3 lines\nDate;Amount');
    const letter = page.getByRole('textbox',{name:'Letter',exact:true});
    await drop(page,letter,[{name:'letter.txt',content:'Dear Anna,\n\nThank you.\n'}]);
    await form(page,'Keep the letter').getByText('letter.txt, 3 lines').waitFor();
    // There the text itself can be repaired.
    assert.equal(await letter.inputValue(),'Dear Anna,\n\nThank you.\n');
    await letter.press('End');
    await letter.pressSequentially('!');
    await form(page,'Keep the letter').getByText(none).waitFor();
    // What they typed there themselves can still be copied after that.
    await letter.fill('Dear Bob,\n\nAn hour of work.');
    await drop(page,letter,[{name:'other.txt',content:'Another one'}]);
    await form(page,'Keep the letter').getByText('other.txt, 1 line').waitFor();
    const lost = page.locator('#lost');
    assert.equal(await lost.locator('p').textContent(),'You typed “Letter: 3 lines”, and a file took its place.');
    await page.evaluate(() => Object.defineProperty(navigator,'clipboard',{value:{writeText:async text => { window.copied = text; }}}));
    await lost.getByRole('button',{name:'Copy'}).click();
    await lost.getByRole('button',{name:'Copied'}).waitFor();
    assert.equal(await page.evaluate(() => window.copied),'Dear Bob,\n\nAn hour of work.');
    assert.equal(page.url(),url + '/');
    // A text that they drag is not a file.
    assert.equal(await letter.evaluate(node => {
      const dataTransfer = new DataTransfer();
      dataTransfer.setData('text/plain','moved');
      return node.dispatchEvent(new DragEvent('drop',{dataTransfer,bubbles:true,cancelable:true}));
    }),true);
  });

  test(name + ': a page without a field for a file stays where it is',async t => {
    const {page} = await open(t,engine,{program:'tests/fixtures/pages/fields.shr'});
    const before = await page.locator('#content').innerText();
    const kept = await page.locator('#content').evaluate(node => ['dragover','drop'].map(kind => {
      const dataTransfer = new DataTransfer();
      dataTransfer.items.add(new File(['x'],'a.csv'));
      return node.dispatchEvent(new DragEvent(kind,{dataTransfer,bubbles:true,cancelable:true}));
    }));
    assert.deepEqual(kept,[false,false]);
    assert.equal(await page.locator('#content').innerText(),before);
  });

  test(name + ': a field for a file looks like the rest, on a phone as well',async t => {
    // A page with one question asks it in a dark panel.
    const dark = await changed(t,
      ['    form "Add one payment" -> note:\n        field line "Payment"\n',''],
      ['    form "Add the payments" -> add_file:\n        field content',
        '    panel:\n        form "Add the payments" -> add_file:\n            field content']);
    for (const program of [app,dark]) for (const width of [420,1100]) {
      const {page} = await open(t,engine,{width,program});
      assert.equal(await page.locator('.interactive .file').count(),program === dark ? 1 : 0);
      await page.locator('summary').filter({hasText:'Letters'}).click();
      await looks(page);
      await pick(page,made('payments-of-december-2026-savings-account.csv',csv('x'.repeat(300))));
      await pick(page,made('letter.txt','Dear Anna,\n'),'Keep the letter');
      await form(page,'Keep the letter').getByText('letter.txt, 1 line').waitFor();
      await looks(page);
      await pick(page,made('photo.png','x'));
      await pick(page,made('photo.png','x'),'Keep the letter');
      await problem(page,'Choose a file that ends in .csv or .txt. “photo.png” doesn’t.');
      await looks(page);
      // As high as the other fields, and as wide.
      const boxes = await page.locator('#screen .entry-field > :is(textarea:not([hidden]),.file)').evaluateAll(nodes => nodes.map(node => {
        const {width,height} = node.getBoundingClientRect();
        return {width,height,form:node.closest('.entry').getBoundingClientRect().width};
      }));
      for (const {width,height,form} of boxes) assert.ok(Math.abs(width - form) < 1 && height >= 44,JSON.stringify(boxes));
    }
  });

  test(name + ': half a megabyte goes, and more says so',async t => {
    const {page,url} = await open(t,engine);
    const line = i => '2026-12-01;' + String(i).padEnd(185,'x');
    const large = csv(...Array.from({length:2500},(_, i) => line(i)));
    assert.ok(large.length > 490_000 && large.length < 500_000);
    await pick(page,made('year.csv',large));
    await form(page).getByText('year.csv, 2501 lines').waitFor();
    await press(page);
    await payments(page).filter({hasText:'2500'}).waitFor({timeout:30000});
    await says(page,none);
    await pick(page,made('years.csv',large + large));
    await problem(page,'“years.csv” has 986 KB, and about 500 KB fits. Split it, for example by month, and send one part at a time.');
    // Somebody else gets a page as small as before.
    const {body} = await send(url,lead,{op:'view',room:'main'});
    assert.ok(JSON.stringify(body).length < 40_000);
  });

  test(name + ': two files that are too much together',async t => {
    const program = await changed(t,
      ['add_file(content: Text):','add_file(content: Text, more: Text):'],
      ['file csv, txt\n','file csv, txt\n        field more "The one after it" file csv\n'],
      ['12.50\\n2026-12-02;7.25\\n")','12.50\\n2026-12-02;7.25\\n", "x")']);
    const {page} = await open(t,engine,{program});
    for (const at of [0,1]) {
      const [panel] = await Promise.all([page.waitForEvent('filechooser'),chooser(page).nth(at).click()]);
      await panel.setFiles(made(at + '.csv','x'.repeat(400_000)));
      await form(page).getByText(at + '.csv, 1 line').waitFor();
    }
    await press(page);
    await form(page).getByText('This has 801 KB in all, and about 500 KB fits. Send less at once.').waitFor();
  });

  test(name + ': a file in a form with more to fill in',async t => {
    const program = await changed(t,
      ['add_file(content: Text):','add_file(content: Text, who: Text):'],
      ['file csv, txt\n','file csv, txt\n        field who "From"\n'],
      ['12.50\\n2026-12-02;7.25\\n")','12.50\\n2026-12-02;7.25\\n", "Anna")']);
    const {page} = await open(t,engine,{program});
    const who = page.getByLabel('From',{exact:true});
    await pick(page,made('a.csv',csv('one')));
    await says(page,'a.csv, 2 lines\nDate;Amount');
    await who.fill('Anna');
    await who.press('Enter');
    await count(page,1);
    // The next one begins with the file.
    assert.equal(await page.evaluate(() => document.activeElement.innerText),'Choose a file');
    await pick(page,made('b.csv',csv('two')));
    await says(page,'b.csv, 2 lines\nDate;Amount');
    await press(page);
    assert.equal(await page.evaluate(() => document.activeElement.dataset.field),'who');
    await says(page,'b.csv, 2 lines\nDate;Amount');
  });
}

test('a file that was refused can go after an update',async t => {
  const dir = await folder(t);
  const source = await readFile(join(root,app),'utf8');
  const strict = source.replace('    require added > 0','    require added < 2 else "One at a time."\n    require added > 0')
    .replace('2026-12-02;7.25\\n','').replace('2 payments','1 payments').replace('"Payments" == 2','"Payments" == 1');
  const program = join(dir,'bank.shr'), db = join(dir,'room.sqlite');
  await writeFile(program,strict);
  const before = await start(t,{app:program,db});
  const page = await show(t,chromium,before.url);
  await pick(page,made('a.csv',csv('one','two')));
  await press(page);
  await form(page).getByText('One at a time.').waitFor();
  await before.close();
  await writeFile(program,source);
  const upgrade = (...more) => JSON.parse(execFileSync(process.env.SHRAPNEL_BIN || join(root,'target/debug/frag'),['--app',program,'upgrade',db,'--by','Ana','--json',...more]));
  assert.ok(upgrade('--approve',upgrade().approve).applied);
  await start(t,{db,restart:true,port:Number(new URL(before.url).port)});
  await page.reload();
  const offer = page.locator('#unfinished');
  assert.equal(await offer.locator('p').textContent(),'“Add the payments · 3 lines” was turned away earlier. Now the app allows it.');
  await offer.getByRole('button',{name:'Show'}).click();
  await page.getByRole('button',{name:'Do it now'}).click();
  await count(page,2);
});

// The day on the page is what makes the app keep the time.
const day = ['        metric "Payments" payments.count()','        label "{today()}"\n        metric "Payments" payments.count()'];
// It can't read a line of seven letters.
const mistake = ['        if trim(line) != ""','        let each = 100 / (len(line) - 7)\n        if trim(line) != ""'];

test('what was wrong with a file is not for the next participant in a demo',async t => {
  const {page} = await open(t,chromium);
  await pick(page,made('Salary.xlsx','one'));
  await problem(page,'“Salary.xlsx” is a spreadsheet. Open it, save it as CSV, and choose that file.');
  await page.getByLabel('Demo participant').selectOption('teammate');
  await page.waitForURL(/as=teammate/);
  await problem(page,'');
  assert.equal(await chooser(page).getAttribute('aria-invalid'),null);
  assert.doesNotMatch(await page.locator('body').innerText(),/Salary/);
});

test('somebody hears what a report has of their file',async t => {
  const {page} = await open(t,chromium,{program:await changed(t,mistake,
    ['    letters.insert(','    let each = 100 / (len(name) - 7)\n    letters.insert('])});
  await page.route('**/api',async route => {
    const response = await route.fetch(), body = await response.json();
    // Only a packaged app with an address for them sends reports.
    return route.fulfill({response,json:body.code === 'app_fault' ? {...body,reported:true} : body});
  });
  const says = async (label, words) => {
    await press(page,label);
    await form(page,label).getByText('This didn’t work because of a mistake in the app. Nothing was changed. The app’s maker gets a report with ' + words + '. (Division by zero)').waitFor();
  };
  await pick(page,made('a.csv',csv('2026-12-01;12,50','the end')));
  await says('Add the payments','the days and amounts in your file, but no names, account numbers or notes');
  await page.getByText('Letters',{exact:true}).last().click();
  await form(page,'Keep the letter').getByLabel('Name').fill('Quokkas');
  await says('Keep the letter','the numbers and dates involved, but nothing you wrote as text');
});

test('two files that failed are told apart after an update',async t => {
  const fixed = await changed(t,day);
  const program = await changed(t,day,mistake);
  const db = join(await folder(t),'room.sqlite');
  const before = await start(t,{app:program,db,now:'2026-12-20T09:05:00'});
  const page = await show(t,chromium,before.url);
  const month = number => [1,2,3].map(day => '2026-' + number + '-0' + day + ';12,50');
  for (const number of ['09','11']) {
    await pick(page,made(number + '.csv',csv(...month(number),'the end')));
    await press(page);
    await form(page).getByText('This didn’t work because of a mistake in the app. Nothing was changed. (Division by zero)').waitFor();
  }
  await pick(page,made('10.csv',csv(...month('10'))));
  await press(page);
  await count(page,3);
  await page.getByLabel('Payment',{exact:true}).fill('By hand');
  await press(page,'Add one payment');
  await count(page,4);
  await before.close();

  const upgrade = (...more) => JSON.parse(execFileSync(process.env.SHRAPNEL_BIN || join(root,'target/debug/frag'),['--app',fixed,'upgrade',db,'--by','Ana','--json',...more]));
  assert.ok(upgrade('--approve',upgrade().approve).applied);
  await start(t,{db,restart:true,port:Number(new URL(before.url).port)});
  await page.reload();
  await page.locator('#unfinished').getByRole('button',{name:'Show'}).click();
  const offers = page.locator('dialog .offer');
  assert.deepEqual(await offers.evaluateAll(all => all.map(offer => [...offer.querySelectorAll('p.text')].map(line => line.innerText))),['11','09'].map(number => [
    '“Add the payments · 5 lines” didn’t work on 20 December, 09:05 because of a mistake in the app. That is fixed.',
    'The file from your bank: 5 lines, such as “2026-' + number + '-01;12,50”',
    'You have done this since, with The file from your bank: 4 lines, 1 of them the same. Was that the same one?']));
  await looks(page);
});

test('a standalone page has room for a small file, and says so',async t => {
  const dir = await folder(t);
  const file = join(dir,'bank.html');
  execFileSync(join(root,'frag'),['--app',app,'pack','--title','Bank','--out',file],{cwd:root});
  const page = await show(t,webkit,pathToFileURL(file).href);
  await pick(page,made('year.csv','x'.repeat(300_000)));
  await problem(page,'“year.csv” has 300 KB, and about 250 KB fits. Split it, for example by month, and send one part at a time.');
  const large = csv('y'.repeat(150_000));
  await pick(page,made('may.csv',large));
  await press(page);
  await count(page,1);
  await pick(page,made('june.csv',large + 'z'));
  await press(page);
  await form(page).getByText('A run holds up to 256 KB, and this would be more. Start a new run, or send less at once.').waitFor();
  assert.equal(await text(page),large + 'z');
  // Going back shows what they sent there. It belongs to that form alone.
  await page.getByRole('button',{name:'Rewind one checkpoint'}).click();
  await says(page,'may.csv, 2 lines\nDate;Amount');
  assert.equal(await page.evaluate(() => document.documentElement.outerHTML.includes('yyyy')),false);
  await page.getByLabel('Payment',{exact:true}).fill('By hand');
  await press(page,'Add one payment');
  await count(page,1);
  await says(page,none);
});

test('a practice room takes a file as well',async t => {
  const out = join(await folder(t),'practice');
  execFileSync(join(root,'frag'),['--app','examples/browser/editor.shr','site','--practice','/bank/=' + app,'--out',out],{cwd:root});
  const page = await show(t,chromium,pathToFileURL(join(out,'bank/index.html')).href);
  await pick(page,made('year.csv',csv('x'.repeat(490_000))));
  await press(page);
  await count(page,1);
  assert.match(await page.locator('#history').innerText(),/2 lines/);
});
