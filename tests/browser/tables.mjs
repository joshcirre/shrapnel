// A table with named columns, the way somebody reads it, looks in it, works in
// it and puts it on paper. Wide and on a phone.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import axe from 'axe-core';
import {chromium,firefox,webkit} from 'playwright-core';
import {execFileSync} from 'node:child_process';
import {mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {bin,browsers,root,send,start} from '../host.mjs';

const app = 'tests/fixtures/pages/hours.shr';
const engines = browsers({chromium,firefox,webkit});

// On a wide screen, what there is to review takes half of it.
async function open(t, engine, width = 800, program = app) {
  const {url} = await start(t,{app:program,now:'2026-12-18T09:00'});
  const browser = await engine.launch();
  t.after(() => browser.close());
  const page = await browser.newPage({viewport:{width,height:800},reducedMotion:'reduce'});
  const errors = [];
  t.after(() => assert.deepEqual(errors,[]));
  page.setDefaultTimeout(6000);
  page.on('pageerror',error => errors.push(String(error)));
  await page.addInitScript(() => { window.print = () => {}; });
  await page.goto(url);
  await page.locator('#screen > *').first().waitFor();
  return {page,url};
}
async function audit(page) {
  await page.evaluate(axe.source);
  const found = await page.evaluate(async () => (await window.axe.run(document)).violations.map(({id,nodes}) => [id,nodes.map(node => node.html)]));
  assert.deepEqual(found,[]);
}
const fits = async page => assert.deepEqual(await page.evaluate(() => [document.documentElement.scrollWidth <= innerWidth,
  [...document.querySelectorAll('.table')].flatMap(table => {
    const edge = table.getBoundingClientRect().right + 1;
    return [...table.querySelectorAll('td')].filter(cell => cell.offsetWidth && cell.getBoundingClientRect().right > edge).map(cell => cell.textContent);
  })]),[true,[]]);
const row = (page, name) => page.locator('#screen .table-row').filter({has:page.getByRole('cell',{name,exact:true})}).first();
const tab = (page, name) => page.getByRole('tab',{name}).click();
const shown = list => list.evaluateAll(rows => rows.filter(row => row.offsetHeight).map(row => row.querySelector('td').textContent));
// Where the words of each of these are, without the room around them.
const words = (locator, part) => locator.evaluateAll((nodes, part) => nodes.map(node => {
  const range = document.createRange();
  range.selectNodeContents(node);
  return Math.round(range.getBoundingClientRect()[part]);
}),part);
const box = locator => locator.evaluate(node => { const {left,right,top,bottom} = node.getBoundingClientRect(); return {left,right,top,bottom}; });

for (const [name,engine] of engines) {
  test(name + ' · a screen reader hears a table, and amounts stand under each other',async t => {
    const {page} = await open(t,engine);
    const table = page.getByRole('table').first();
    assert.deepEqual(await table.getByRole('columnheader').allTextContents(),['What','Hours','Amount','Actions']);
    const first = table.getByRole('row').nth(2);
    assert.deepEqual((await first.getByRole('cell').allTextContents()).slice(0,3),
      ['Four rental bicycles for a weekend, with helmets and locks','10','€ 1,250.00']);
    const ends = await words(table.locator('tr > :nth-child(3)'),'right');
    assert.equal(new Set(ends).size,1,ends.join());
    // The buttons are on one line at the end, and no number key presses one.
    const tools = await Promise.all(['.compact','summary >> nth=0','summary >> nth=1'].map(part => box(row(page,'Four rental bicycles for a weekend, with helmets and locks').locator(part))));
    assert.equal(new Set(tools.map(({top,bottom}) => Math.round((top + bottom) / 2))).size,1,JSON.stringify(tools));
    assert.equal(await table.locator('[aria-keyshortcuts]').count(),0);
    await fits(page);
    if (name === 'chromium') await audit(page);

    // What somebody can press has its words on the line of the values, also
    // after an icon. The last line is bold and not red, or it looks late.
    await tab(page,'Other');
    for (const [client,press] of [['Oak and Sons','More'],['Elm','Copy']]) {
      const [left,right] = await words(row(page,client).locator('td:first-child, .tools span:not(.sr-only)'),'bottom');
      assert.ok(Math.abs(left - right) < 2,press + ' ' + [left,right]);
    }
    const looks = client => row(page,client).locator('td').first().evaluate(cell => { const {color,fontWeight} = getComputedStyle(cell); return [color,fontWeight > 600]; });
    const [[plain,light],[total,bold]] = [await looks('Elm'),await looks('Both')];
    assert.deepEqual([total,light,bold],[plain,false,true]);
    const paint = client => row(page,client).locator('.copy').evaluate(button => getComputedStyle(button).color);
    assert.notEqual((await looks('Oak and Sons'))[0],plain);
    assert.equal(await paint('Oak and Sons'),await paint('Elm'));
  });

  test(name + ' · on a phone each row is a block with the names in it',async t => {
    const {page} = await open(t,engine,360);
    const line = row(page,'Design');
    assert.equal((await line.innerText()).replace(/\s+/g,' ').replace(/Hours |Amount /g,''),'Design 3 € 240.00 Remove · Design Change');
    // A style writes the names, so ask that.
    const names = () => line.locator('tr:not(.more) > td').evaluateAll(cells => cells.map(cell => {
      const {content,display} = getComputedStyle(cell,'::before');
      return display !== 'none' && content.startsWith('"') && content.split('"')[1].trim();
    }));
    assert.deepEqual(await names(),[false,'Hours','Amount',false]);
    assert.equal(await page.getByRole('table').first().getByRole('columnheader').count(),4);
    assert.ok(await line.evaluate(node => node.offsetHeight < 110));
    // The last amount is next to the name of the row, at the right.
    const [first,last] = await Promise.all(['td >> nth=0','.sum'].map(part => box(line.locator(part))));
    const edge = await box(page.locator('#screen .table').first());
    assert.ok(Math.abs(first.bottom - last.bottom) < 4 && Math.abs(last.right - edge.right) < 2,JSON.stringify([first,last,edge]));
    for (const width of [360,320,480,620,760,1000]) {
      await page.setViewportSize({width,height:800});
      await fits(page);
    }
    await tab(page,'Other');
    for (const width of [360,320,480,620,760,1000]) {
      await page.setViewportSize({width,height:800});
      await fits(page);
      // Two columns are a table on any screen.
      assert.equal(await page.locator('#screen .tab:not([hidden]) .table').first().locator('td').first().evaluate(cell => getComputedStyle(cell).display),'table-cell');
    }
    // After its place in a list, a row is still about a word.
    await page.setViewportSize({width:360,height:800});
    const word = row(page,'a faca');
    const [place,known,wrong,means] = await Promise.all(['1','a faca','50%','knife'].map(name => box(word.getByRole('cell',{name,exact:true}))));
    assert.ok(place.right < known.left && known.left < 60 && wrong.left > known.left && Math.abs(wrong.bottom - known.bottom) < 4 && means.top >= known.bottom,JSON.stringify([place,known,wrong,means]));

    await page.setViewportSize({width:800,height:800});
    await tab(page,'Lines');
    assert.deepEqual(await names(),[false,false,false,false]);
    await page.setViewportSize({width:360,height:800});
    if (name === 'chromium') await audit(page);
  });

  test(name + ' · a search looks at every value, and an empty table goes away',async t => {
    const {page} = await open(t,engine);
    const search = page.getByRole('searchbox');
    const table = page.locator('#screen .tab:not([hidden]) .table');
    const rows = table.locator('.table-row');
    const everything = await rows.count();
    for (const [words,found] of [['zuid',6],['1250.00',6],['design 3',6],['€ 25',12],['shorter',6]]) {
      await search.fill(words);
      assert.equal((await shown(rows)).length,found,words);
    }
    // The names of columns and buttons are the same for all of them.
    for (const words of ['amount','remove','change']) {
      await search.fill(words);
      assert.equal(await table.isVisible(),false,words);
      await page.getByText('Nothing matches “' + words + '”.').waitFor();
    }
    await search.fill('');
    assert.equal((await shown(rows)).length,everything);
  });

  test(name + ' · what opens at the end of a row gets the width of the table',async t => {
    const {page,url} = await open(t,engine);
    const line = row(page,'Design');
    const table = await box(page.locator('#screen .table').first());
    // The page can move up, so that they see the form. It can still be on its way,
    // so both numbers are from one moment.
    const place = () => line.locator('.compact').evaluate(node => {
      const {left,top} = node.getBoundingClientRect();
      return [left,top + window.scrollY].map(Math.round);
    });
    const before = await place();
    await line.getByText('Change').click();
    const form = line.getByRole('form',{name:'Save'});
    await form.waitFor();
    const around = await box(form);
    assert.ok(Math.abs(around.left - table.left) < 2 && Math.abs(around.right - table.right) < 2,JSON.stringify([around,table]));
    assert.ok(around.top >= (await box(line.locator('.compact'))).bottom);
    assert.deepEqual(await place(),before);

    // It stays open, with what they type, while somebody else changes the page.
    await form.getByLabel('What').fill('Design and');
    const view = (await send(url,'Demo teammate',{op:'view',room:'main'})).body;
    const other = view.choices.find(choice => choice.label === 'Remove' && choice.detail === 'Printing');
    const reply = await send(url,'Demo teammate',{op:'change',id:'other',room:'main',at:view.at,offer:other.offer,action:{kind:'choose',choice:other.number}});
    assert.equal(reply.status,200,JSON.stringify(reply.body));
    await page.waitForFunction(() => ![...document.querySelectorAll('#screen td')].some(cell => cell.textContent === 'Printing'));
    assert.equal(await form.getByLabel('What').inputValue(),'Design and');
    await form.getByLabel('What').fill('Design and more');
    await form.getByLabel('Hours').fill('0');
    await page.keyboard.press('Enter');
    await form.getByText('Write how many hours.').waitFor();
    await form.getByLabel('Hours').fill('4');
    await page.keyboard.press('Enter');
    const saved = row(page,'Design and more');
    await saved.waitFor();
    // Done, so it closes, and the cursor is where somebody opened it.
    assert.equal(await saved.locator('.more:visible').count(),0);
    assert.deepEqual(await page.evaluate(() => [document.activeElement.tagName,document.activeElement.textContent]),['SUMMARY','Change']);
    await page.keyboard.press('Enter');
    await saved.getByRole('form',{name:'Save'}).waitFor();
    // The form is what they opened it for, and a second Enter is a slip.
    const field = () => page.waitForFunction(() => document.activeElement.dataset.field === 'what');
    await field();
    await page.keyboard.press('Enter');
    await field();
    await saved.locator('summary').press('Enter');
    await saved.getByRole('form',{name:'Save'}).waitFor({state:'hidden'});
  });

  test(name + ' · a question about a row stands below it',async t => {
    const {page} = await open(t,engine);
    const line = row(page,'Design');
    const button = line.getByRole('button',{name:'Remove · Design',exact:true});
    const place = await box(page.locator('#screen .table').first());
    const {x,y,width,height} = await button.boundingBox();
    // The second half of a double click answers nothing.
    await page.mouse.dblclick(x + width / 2,y + height / 2);
    const question = line.getByRole('group',{name:'Remove Design?'});
    await question.waitFor();
    const around = await box(question);
    assert.ok(Math.abs(around.left - place.left) < 2 && Math.abs(around.right - place.right) < 2,JSON.stringify([around,place]));
    await page.keyboard.press('Escape');
    assert.equal(await question.count(),0);
    assert.equal(await line.locator('.more').count(),1);
    assert.ok(await button.evaluate(node => node === document.activeElement));
    await button.click();
    await question.getByRole('button',{name:'Remove'}).click();
    await page.locator('#said').getByText('Removed.').waitFor();
    assert.equal(await row(page,'Design').count(),0);
  });

  test(name + ' · a new row that is out of sight is pointed out',async t => {
    const {page} = await open(t,engine);
    const form = page.getByRole('form',{name:'Add'});
    await form.getByLabel('What').fill('Website');
    await form.getByLabel('Price').fill('12.50');
    await page.keyboard.press('Enter');
    const notice = page.locator('#said');
    await notice.filter({hasText:'New: Website'}).waitFor();
    // The name alone could be one that was there before.
    assert.equal((await notice.innerText()).split('\n')[0].replaceAll('\u00a0',' '),'New: Website · 1 · € 12.50');
    await notice.getByRole('button',{name:'Show'}).click();
    const line = row(page,'Website');
    assert.ok(await line.evaluate(node => { const {top,bottom} = node.getBoundingClientRect(); return node === document.activeElement && top >= 0 && bottom <= innerHeight; }));
  });

  // Capitals and Chinese are wider than small letters, and buttons don't
  // wrap.
  test(name + ' · a table has the room that it needs, also on a static page',{timeout:60000},async t => {
    const wide = 'tests/fixtures/pages/wide.shr';
    const {page} = await open(t,engine,360,wide);
    const dir = mkdtempSync(join(tmpdir(),'shrapnel-still-'));
    t.after(() => rmSync(dir,{recursive:true,force:true}));
    execFileSync(bin,['--app',wide,'page','--out',join(dir,'wide.html')],{cwd:root});
    const still = await page.context().browser().newPage();
    await still.goto('file://' + join(dir,'wide.html'));
    const shapes = page => page.locator('.table:visible').evaluateAll(tables => tables.map(table => [table,...table.querySelectorAll('th,td')]
      .map(node => [...node.classList].join(' '))));
    const live = await shapes(page);
    assert.equal(live.length,7);
    // The words wrap before the buttons have to go below them.
    assert.equal(live[3][0],'table upto-280');
    for (const [at,table] of (await shapes(still)).entries()) {
      // A static page shows what a button is about, so it needs more room.
      if (at !== 2) assert.deepEqual(table,live[at]);
    }
    for (const one of [page,still]) for (let width = 340; width < 1100; width += 40) {
      await one.setViewportSize({width,height:800});
      await fits(one);
    }
  });

  // Each letter too many is there sixteen times. `fits` would not see a table
  // that is a block for no reason, so the last one and the first one tell that.
  test(name + ' · the days of a month have the room that they need',{timeout:60000},async t => {
    const month = 'tests/fixtures/pages/month.shr';
    const {page} = await open(t,engine,760,month);
    const dir = mkdtempSync(join(tmpdir(),'shrapnel-still-'));
    t.after(() => rmSync(dir,{recursive:true,force:true}));
    execFileSync(bin,['--app',month,'page','--out',join(dir,'month.html')],{cwd:root});
    const still = await page.context().browser().newPage();
    await still.goto('file://' + join(dir,'month.html'));
    const shapes = page => page.locator('.table').evaluateAll(tables => tables.map(table => [...table.classList].join(' ')));
    assert.deepEqual(await shapes(page),await shapes(still));
    for (const one of [page,still]) for (let width = 340; width < 1100; width += 20) {
      await one.setViewportSize({width,height:800});
      await fits(one);
    }
    const days = () => still.locator('.table').evaluateAll(tables => [tables[0],tables.at(-1)].map(table =>
      [getComputedStyle(table.querySelector('td')).display,table.querySelector('th:last-child').offsetHeight > 30]));
    assert.deepEqual(await days(),[['table-cell',false],['table-cell',false]]);
    // The name of a day takes two lines before the table has to go.
    await still.setViewportSize({width:760,height:800});
    assert.deepEqual(await days(),[['table-cell',true],['table-cell',false]]);
    // A sheet of A4 between its margins is 673 wide, and this page has 24 of its
    // own at each side.
    await still.setViewportSize({width:721,height:900});
    await still.emulateMedia({media:'print'});
    await fits(still);
  });

  test(name + ' · paper has the rows, what was folded, and nothing to press',async t => {
    const {page} = await open(t,engine,360);
    await tab(page,'Invoice');
    await page.getByRole('button',{name:'Print the invoice'}).click();
    // As wide as a sheet of A4 between its margins.
    await page.setViewportSize({width:673,height:900});
    await page.emulateMedia({media:'print'});
    const paper = page.locator('#paper');
    const text = await paper.innerText();
    for (const words of ['Invoice 12','What','€ 1,250.00','Two people came along.','Together']) assert.ok(text.includes(words),words + '\n' + text);
    assert.ok(!text.includes('Print'),text);
    assert.equal(await paper.locator('button,details,.more:not(:has(.text))').count(),0);
    const styles = await paper.locator('.table').evaluate(table => ['thead','tbody','td'].map(part => {
      const {display,breakInside} = getComputedStyle(table.querySelector(part));
      return part === 'tbody' ? display + ' ' + breakInside : display;
    }));
    assert.deepEqual(styles,['table-header-group','table-row-group avoid','table-cell']);
    // Without its buttons there is no column for them either.
    assert.equal(await paper.locator('.end:visible').count(),0);
    await fits(page);
  });
}
