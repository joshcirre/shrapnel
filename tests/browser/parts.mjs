// What somebody takes out of a page, such as an invoice on paper. The dialogs
// of the system stay shut. A page only has to ask for the right one.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {join} from 'node:path';
import axe from 'axe-core';
import {chromium,firefox,webkit} from 'playwright-core';
import {browsers,root,send,start} from '../host.mjs';

const invoices = 'tests/fixtures/pages/invoices.shr';
const now = '2026-12-18T09:00';
const engines = browsers({chromium,firefox,webkit});

async function open(t, engine, {prepare,app = invoices,...options} = {}) {
  const {url} = await start(t,{app,now});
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
    assert.deepEqual(shown.map(text => text.replace(/\u00a0/g,' ')),['€ 401.45','-€ 264.45','40,145 g','$401.45','€ 401.45']);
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
    assert.deepEqual(await drawn(),[[90,true,'€ 900.00'],[0,true,'€ 0.00'],[100,true,'€ 25.00']]);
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

test('everybody can read and reach these parts',{skip:!browsers({chromium}).length},async t => {
  for (const width of [1100,360]) {
    const {page} = await open(t,chromium,{viewport:{width,height:800},prepare:shut(false)});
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
