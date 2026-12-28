// What a page can ask and show: dates, amounts, rows to pick, questions, tabs,
// details, search and the clock. Runs against the real server.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {mkdtemp,readFile,rm,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {dirname,join} from 'node:path';
import {pathToFileURL} from 'node:url';
import {chromium,firefox,webkit} from 'playwright-core';
import axe from 'axe-core';
import {answerTo,browsers,root,send,start} from '../host.mjs';
import {loansFile,practiceSite} from '../web-fixtures.mjs';

const today = '2026-12-18T09:00';
const fields = 'tests/fixtures/pages/fields.shr';
const loans = 'tests/fixtures/pages/loans.shr';
const orders = 'tests/fixtures/pages/orders.shr';
const calls = 'tests/fixtures/pages/calls.shr';
const archive = 'tests/fixtures/pages/archive.shr';
const guests = 'tests/fixtures/pages/guests.shr';
const spent = 'tests/fixtures/pages/spent.shr';
const round = 'tests/fixtures/pages/round.shr';
const rooms = 'tests/fixtures/pages/rooms.shr';
const lead = 'Demo lead';

async function open(t, engine, url, {width = 1100,prepare,...options} = {}) {
  const browser = await engine.launch();
  t.after(() => browser.close());
  const page = await browser.newPage({viewport:{width,height:800},...options});
  const errors = [];
  t.after(() => assert.deepEqual(errors,[]));
  page.setDefaultTimeout(6000);
  page.on('pageerror',error => errors.push(String(error)));
  page.on('dialog',dialog => { errors.push('Asked outside the page: ' + dialog.message()); return dialog.dismiss(); });
  await prepare?.(page);
  await page.goto(url);
  await page.locator('#screen > *').first().waitFor();
  return page;
}
// Presses what a person would, straight at the server.
async function choose(url, action, values, pick = () => true) {
  const {body:view} = await send(url,lead,{op:'view',room:'main'});
  const item = view.choices.find(choice => choice.action === action && pick(choice));
  const {status,body} = await send(url,lead,{op:'change',id:action + '-' + view.at,room:'main',at:view.at,offer:item.offer,
    action:{kind:'choose',choice:item.number,fields:values}});
  assert.equal(status,200,JSON.stringify(body));
}
async function lend(url, item, {due = null,value = 8900,friend = 1} = {}) {
  await choose(url,'lend',{item,kind:'Tool',friend,since:'2026-12-01',due,note:null,value});
}
// Orders for two customers. The first `sent` of them are on their way.
async function order(url, names, sent = 0) {
  await choose(url,'meet',{name:'Émile',address:'Main Street 1\n1234 AB Utrecht'});
  await choose(url,'meet',{name:'Jan',address:'Side Street 2'});
  for (const [i,what] of names.entries()) {
    await choose(url,'draft',{customer:1 + i % 2,what,cents:3500 + i});
    if (i < sent) await choose(url,'send',undefined,choice => choice.detail === what);
  }
}
// Two clicks like a hand makes them, with time for the page to change between.
async function twice(page, locator, across = .5) {
  await locator.scrollIntoViewIfNeeded();
  const {x,y,width,height} = await locator.boundingBox();
  for (const clickCount of [1,2]) {
    await page.mouse.move(x + width * across,y + height / 2);
    await page.mouse.down({clickCount});
    await page.waitForTimeout(30);
    await page.mouse.up({clickCount});
    await page.waitForTimeout(150);
  }
}
const view = async url => (await send(url,lead,{op:'view',room:'main'})).body;
const form = (page,label) => page.getByRole('form',{name:label,exact:true});
const metric = (page,name) => page.locator('.metric').filter({hasText:name}).locator('.value');
const said = async (locator,text) => {
  await locator.filter({hasText:text}).first().waitFor();
};
const cursor = page => page.evaluate(() => document.activeElement.dataset?.field || document.activeElement.textContent || document.activeElement.tagName);
async function audit(page) {
  await page.evaluate(axe.source);
  const found = await page.evaluate(async () => {
    const report = await window.axe.run(document,{runOnly:{type:'tag',values:['wcag2a','wcag2aa','wcag21a','wcag21aa']}});
    return report.violations.map(v => [v.id,v.nodes.map(n => [n.target,n.failureSummary])]);
  });
  assert.deepEqual(found,[]);
}
async function fits(page) {
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth));
}

test('amounts and dates are read exactly or refused',async () => {
  const source = await readFile(join(root,'src/player/fields.js'),'utf8');
  const {decimal,readAmount,readMoment,readWhole} = new Function('CSS','window',
    source + '\nreturn {decimal,readAmount,readMoment,readWhole};')({supports:() => true},{});
  for (const [text,value] of Object.entries({'12':12,' 0012 ':12,'１２':12,'－１，２３４':-1234,'-3':-3,'−3':-3,'+3':3,'-0':0,'1,234':1234,'1 234 567':1234567,
    '-1,234,567':-1234567,'12\u202f345':12345,'9007199254740991':9007199254740991})) {
    assert.ok(Object.is(readWhole(text),value),text);
  }
  for (const text of ['12,5','12,50','1.5','1.234','12.0','1,23,456','1234,567','1 23','1e3','12abc','-','--3','','9007199254740993']) {
    assert.equal(readWhole(text),undefined,text);
  }
  for (const [text,cents] of Object.entries({
    '12':1200,'12.5':1250,'12.50':1250,' 12.50 ':1250,'-3':-300,'−3':-300,'+3':300,'.5':50,'0':0,'-0':0,
    '1,234.50':123450,'1,234':123400,'1,234,567.89':123456789,'0.29':29,'1.15':115,'90071992547409.91':9007199254740991,
    '49,95':4995,'1,5':150,'12,50':1250,',5':50,'-12,50':-1250,'1234,5':123450,'1.234,50':123450,'1.234,5':123450,'1.234.567,89':123456789,
    '１２．５０':1250,'1 234':123400,'1 234,50':123450,'-1\u202f234\u202f567.89':-123456789,'12\u00a0345,6':1234560,'1\u2009234':123400
  })) {
    assert.ok(Object.is(readAmount(text,2),cents),text);
  }
  for (const text of ['12,345,6','1234,567','12,50.00','1.234','12.345','-1.234','0,005','-012,345','1.23,50','1,234,50','1234.567,50','1,2,3']) {
    assert.throws(() => readAmount(text,2),/^Error: It isn’t clear which amount this is\. Write it as 1234\.50 or 1,234\.50\.$/,text);
  }
  for (const text of ['12.','.','-','€12','12 50','1 23','1 234 56','1234 567','1 234.','1e3','twelve','1.2.3','0x10','12,',',']) {
    assert.throws(() => readAmount(text,2),/^Error: Write only an amount, such as 12\.50\.$/,text);
  }
  for (const text of ['12.3456','1234.567','1,2345','0.345']) assert.throws(() => readAmount(text,2),/^Error: Use at most 2 digits after the point\.$/,text);
  assert.throws(() => readAmount('12.50',1),/^Error: Use at most 1 digit after the point\.$/);
  assert.throws(() => readAmount('99999999999999.99',2),/too large/);
  // With three digits, 1,234 is as likely to be one and a bit as a thousand.
  assert.throws(() => readAmount('1,234',3),/^Error: It isn’t clear which amount this is\. Write it as 1234\.500 or 1,234\.500\.$/);
  assert.equal(readAmount('1,234.5',3),1234500);
  assert.equal(readAmount('1.234',3),1234);
  assert.equal(readAmount('1,5',3),1500);
  assert.equal(readAmount('1 234',3),1234000);
  for (const [cents,text] of [[8900,'89.00'],[5,'0.05'],[-5,'-0.05'],[0,'0.00'],[-123456789,'-1,234,567.89']]) {
    assert.equal(decimal(cents,2),text);
  }
  assert.equal(decimal(1234,3),'1.234');
  for (const [kind,text,value] of [
    ['Date','2026-07-31','2026-07-31'],['Date','2026-7-1','2026-07-01'],['Date','2028-02-29','2028-02-29'],
    ['Time','14:05','14:05'],['Time','9:05','09:05'],
    ['DateTime','2026-07-31T14:05','2026-07-31T14:05:00'],['DateTime','2026-07-31 14:05:09','2026-07-31T14:05:09']
  ]) assert.equal(readMoment(kind,text),value);
  for (const [kind,text] of [['Date','2026-02-30'],['Date','2026-13-01'],['Date','2026-07'],['Date','31-07-2026'],['Date','31/7/2026'],
    ['Time','24:00'],['Time','12:60'],['Time','12'],['DateTime','2026-07-31'],['DateTime','2026-02-30 10:00']]) {
    assert.equal(readMoment(kind,text),undefined,text);
  }
  assert.throws(() => readMoment('Date','26-07-31'),/Write the year in full/);
});

test('the editor colors dates, amounts and the words of a page',async () => {
  const source = await readFile(join(root,'src/browser/syntax.js'),'utf8');
  const el = (tag,kind,...parts) => ({kind:kind.replace('tok-',''),text:parts.join(''),dataset:{},classList:{add() {}}});
  const line = new Function('el',source + ';return syntaxLine')(el);
  const kinds = (text,kind) => line(text).filter(part => part.kind === kind).map(part => part.text.trim());
  const player = await readFile(join(root,'src/player/render.js'),'utf8');
  const known = /\\b\(\?:([a-z|]+)\)\\b/.exec(player)[1].split('|');
  for (const word of ['var','where','by','desc','delete','tabs','tab','details','search','confirm','optional','decimals','lines','from','show','undo','redo','says',
    'me','final','suggest','primary','cli','http','call','gives','saves']) {
    assert.equal(kinds(word + ' x','keyword').join(),word,word);
    assert.ok(known.includes(word),'The player shows ' + word + ' as another word.');
  }
  assert.ok(line('today 2026-03-20').some(part => part.text === '2026-03-20' && part.kind));
  assert.equal(line('text "{loan.item} on {format(loan.due, "D MMM")}"').map(part => part.text ?? part).join(''),
    'text "{loan.item} on {format(loan.due, "D MMM")}"');
});

for (const [name,engine] of browsers({chromium,firefox,webkit})) {
  test(name + ' · a form says what is missing at each field, and sends dates, amounts and empty values',{timeout:60000},async t => {
    const {url} = await start(t,{app:fields,now:today});
    const requests = [];
    const page = await open(t,engine,url,{prepare:page => page.on('request',request => {
      if (request.url() === url + '/api' && request.postDataJSON().op === 'change') requests.push(request.postDataJSON());
    })});
    const visit = form(page,'Add a visit');
    const field = key => visit.locator('[data-field=' + key + ']');
    const problem = key => visit.locator('.entry-field').filter({has:page.locator('[data-field=' + key + ']')}).locator('.entry-error').textContent();
    const add = visit.getByRole('button',{name:'Add a visit'});
    assert.deepEqual(await Promise.all(['day','at','seen','cents','count','title','host'].map(key => field(key).evaluate(input => input.type))),
      ['date','time','datetime-local','text','text','textarea','select-one']);
    assert.deepEqual(await Promise.all(['cents','count'].map(key => field(key).getAttribute('inputmode'))),['decimal','numeric']);
    assert.deepEqual(await field('host').locator('option').allTextContents(),['Choose…','Ana']);
    assert.deepEqual(await field('size').locator('option').allTextContents(),['Choose…','Small','Very Large']);
    const optional = await visit.locator('.entry-field').filter({has:page.locator('.optional')}).locator('label').allTextContents();
    assert.deepEqual(optional,['Notes','About','Kind','End','Rate','Host']);

    await add.click();
    assert.equal(await cursor(page),'title');
    for (const [key,text] of [['title','Enter text'],['size','Choose a listed option'],['day','Enter a date'],['at','Enter a time'],
      ['seen','Enter a date and a time'],['cents','Enter an amount'],['count','Enter a whole number'],['sure','Choose yes or no']]) {
      assert.match(await problem(key),new RegExp('^' + text),key);
    }
    for (const key of ['notes','about','kind','end','rate','host']) assert.equal(await problem(key),'',key);

    await field('title').fill('Ana’s visit');
    await field('size').selectOption('Very_Large');
    await field('day').fill('2026-12-20');
    await field('at').fill('14:05');
    await field('seen').fill('2026-12-18T08:30');
    await field('count').fill('13');
    await field('sure').selectOption('false');
    // It is never read as 125, and it stays there to correct.
    await field('count').click();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('12,5');
    await page.keyboard.press('Enter');
    assert.equal(await problem('count'),'Enter a whole number for “Count”.');
    assert.equal(await field('count').inputValue(),'12,5');
    await field('count').fill('1,013');
    await page.keyboard.press('ArrowDown');
    assert.equal(await field('count').inputValue(),'1012');
    await field('count').fill('13');
    for (const [text,message] of [['12.3456','Use at most 2 digits after the point.'],['12.345','It isn’t clear which amount this is. Write it as 1234.50 or 1,234.50.']]) {
      await field('cents').fill(text);
      await add.click();
      assert.ok((await problem('cents')).startsWith(message));
      assert.equal(await field('cents').inputValue(),text);
      assert.equal(await cursor(page),'cents');
    }
    assert.equal(requests.length,0);
    await field('cents').fill('1,234.5');
    await field('host').selectOption({label:'Ana'});
    await field('host').selectOption({label:'Choose…'});
    await add.click();
    // The program says no. Everything stays as it was typed.
    await said(visit.locator('[role=alert]'),'Not thirteen.');
    assert.equal(await field('title').inputValue(),'Ana’s visit');
    await field('count').fill('3');
    await add.click();
    await page.getByRole('heading',{name:'Ana’s visit'}).waitFor();
    assert.deepEqual(requests.at(-1).action.fields,{title:'Ana’s visit',notes:'',about:'',size:'Very_Large',kind:null,
      day:'2026-12-20',end:null,at:'14:05',seen:'2026-12-18T08:30:00',cents:123450,rate:null,count:3,host:null,sure:false});
    await page.getByText('1,234.50',{exact:true}).first().waitFor();
    assert.equal(await field('title').inputValue(),'');
    if (name === 'chromium') await audit(page);
    await page.setViewportSize({width:420,height:800});
    await fits(page);
  });

  test(name + ' · dates can be typed where a browser has no picker',{timeout:60000},async t => {
    const {url} = await start(t,{app:fields,now:today});
    // WebKitGTK leaves these as plain text boxes.
    const page = await open(t,engine,url,{prepare:page => page.addInitScript(() => {
      const {get,set} = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'type');
      Object.defineProperty(HTMLInputElement.prototype,'type',{get,set(type) { set.call(this,/^(date|time)/.test(type) ? 'text' : type); }});
    })});
    const visit = form(page,'Add a visit');
    const field = key => visit.locator('[data-field=' + key + ']');
    const problem = key => visit.locator('.entry-field').filter({has:page.locator('[data-field=' + key + ']')}).locator('.entry-error').textContent();
    assert.deepEqual(await Promise.all(['day','at','seen'].map(key => field(key).getAttribute('placeholder'))),
      ['2026-07-31','14:05','2026-07-31 14:05']);
    assert.equal(await form(page,'Give a tip').locator('[data-field=day]').inputValue(),'2026-12-18');
    for (const [key,value] of [['title','Typed'],['cents','5'],['count','1'],['at','9:05'],['seen','2026-12-18 08:30']]) await field(key).fill(value);
    await field('size').selectOption('Small');
    await field('sure').selectOption('true');
    for (const text of ['2026-12','2026-02-30','20/12/2026','tomorrow']) {
      await field('day').fill(text);
      await page.keyboard.press('Enter');
      assert.equal(await problem('day'),'Enter a date, such as 2026-07-31.',text);
      assert.equal(await field('day').inputValue(),text);
    }
    await field('end').fill('soon');
    await field('day').fill('2026-12-20');
    await page.keyboard.press('Enter');
    assert.equal(await problem('end'),'Enter a date, such as 2026-07-31.');
    await field('end').fill('');
    await page.keyboard.press('Enter');
    await page.getByRole('heading',{name:'Typed'}).waitFor();
    const {row} = {row:(await view(url)).elements.at(-1)};
    assert.match(JSON.stringify(row),/2026-12-20/);
  });

  test(name + ' · one line grows, Shift+Enter adds a line and a bigger box keeps Enter for itself',{timeout:60000},async t => {
    const {url} = await start(t,{app:fields,now:today});
    const page = await open(t,engine,url);
    const visit = form(page,'Add a visit');
    const field = key => visit.locator('[data-field=' + key + ']');
    const height = key => field(key).evaluate(node => node.offsetHeight);
    const one = await height('title');
    assert.ok(one < 50,'one line is ' + one);
    assert.ok(await height('notes') > one + 30);
    await field('title').fill('A title with more words than fit on one line of this form, because somebody wanted to say all of it at once here');
    assert.ok(await height('title') > one + 10);
    await field('title').fill('One');
    assert.equal(await height('title'),one);
    await page.keyboard.press('Shift+Enter');
    await page.keyboard.type('Two');
    assert.ok(await height('title') > one + 10);
    await field('notes').fill('First');
    await page.keyboard.press('Enter');
    await page.keyboard.type('Second');
    assert.equal(await field('notes').inputValue(),'First\nSecond');
    for (const [key,value] of [['day','2026-12-20'],['at','14:05'],['seen','2026-12-18T08:30'],['cents','5'],['count','1']]) await field(key).fill(value);
    await field('size').selectOption('Small');
    await field('sure').selectOption('true');
    await field('notes').focus();
    await page.keyboard.press('Control+Enter');
    const heading = page.locator('#screen .heading');
    await heading.waitFor();
    assert.equal(await heading.textContent(),'One\nTwo');
    assert.equal(await page.locator('#screen .panel .text').textContent(),'First\nSecond');
  });

  test(name + ' · a question is asked in the page',{timeout:60000},async t => {
    const {url} = await start(t,{app:fields,now:today});
    const page = await open(t,engine,url);
    const clear = page.locator('button.compact.danger');
    const question = page.locator('.ask');
    await clear.focus();
    await page.keyboard.press('Enter');
    await question.waitFor();
    assert.match(await question.textContent(),/^Clear every tip\?/);
    assert.equal(await cursor(page),'Cancel');
    assert.equal(await clear.isVisible(),false);
    assert.equal(await question.getByRole('button',{name:'Clear the tips'}).evaluate(node => node.className),'solid danger');
    if (name === 'chromium') await audit(page);
    await page.keyboard.press('Escape');
    await question.waitFor({state:'detached'});
    assert.ok(await clear.evaluate(node => node === document.activeElement));

    await page.keyboard.press('Enter');
    await question.waitFor();
    await page.keyboard.press('Enter');
    await question.waitFor({state:'detached'});
    assert.equal((await view(url)).at,0);

    const big = form(page,'Give a big tip');
    await big.getByLabel('Big tip').fill('20.500');
    await big.getByRole('button',{name:'Give a big tip'}).click();
    await said(big.locator('.entry-error'),'It isn’t clear which amount this is');
    assert.equal(await question.count(),0);
    await big.getByLabel('Big tip').fill('20,5');
    await page.keyboard.press('Enter');
    await said(question,'Give this big tip?');
    assert.equal(await cursor(page),'Cancel');
    await page.keyboard.press('Escape');
    assert.equal(await cursor(page),'cents');
    assert.equal(await big.getByLabel('Big tip').inputValue(),'20.50');
    await page.keyboard.press('Enter');
    await question.getByRole('button',{name:'Give a big tip'}).click();
    await said(metric(page,'Total'),'20.50');
    await clear.click();
    await question.getByRole('button',{name:'Clear the tips'}).click();
    await said(metric(page,'Total'),'0.00');
  });

  test(name + ' · the way out of a question is not the word for the answer',async t => {
    const {url} = await start(t,{app:guests});
    const page = await open(t,engine,url);
    const ask = page.locator('.ask');
    await page.getByRole('button',{name:'Cancel this booking · Cas'}).click();
    assert.deepEqual(await ask.getByRole('button').allTextContents(),['Go back','Cancel this booking']);
    assert.equal(await cursor(page),'Go back');
    await page.keyboard.press('Enter');
    await ask.waitFor({state:'detached'});
    assert.equal((await view(url)).at,0);
  });

  test(name + ' · two quick Enters make one entry, and the next one can be typed right away',{timeout:60000},async t => {
    const {url} = await start(t,{app:loans,now:today});
    const page = await open(t,engine,url);
    // There is nobody to lend to yet.
    const who = form(page,'Lend something').getByLabel('Who');
    assert.deepEqual(await who.locator('option').allTextContents(),['Nothing to choose from yet']);
    await page.getByRole('button',{name:'Lend something'}).click();
    await page.getByText('There is nothing to choose for “Who” yet.').waitFor();
    await page.getByRole('tab',{name:'Friends'}).click();
    for (const friend of ['Ana','Bo','Cleo']) {
      // Nothing is clicked here. The cursor comes back by itself.
      if (friend === 'Ana') await form(page,'Add a friend').getByLabel('Name').click();
      await page.keyboard.type(friend);
      await page.keyboard.press('Enter');
      await page.keyboard.press('Enter');
      await page.getByText(friend + ' has 0').waitFor();
      await page.keyboard.press('Enter');
      await page.waitForFunction(() => document.activeElement.dataset.field === 'name');
    }
    assert.equal((await view(url)).at,3);
    assert.deepEqual(await who.locator('option').allTextContents(),['Choose…','Ana','Bo','Cleo']);
    assert.equal(await form(page,'Add a friend').getByLabel('Name').inputValue(),'');

    // Every field has a value here, so a second Enter could send it again.
    const tips = await start(t,{app:fields,now:today});
    const other = await open(t,engine,tips.url);
    const tip = form(other,'Give a tip').getByLabel('Tip',{exact:true});
    await tip.fill('7.5');
    await other.keyboard.press('Enter');
    await other.keyboard.press('Enter');
    await said(metric(other,'Total'),'7.50');
    await other.keyboard.press('Enter');
    await other.waitForTimeout(300);
    assert.equal((await view(tips.url)).at,1);
    assert.equal(await tip.inputValue(),'5.00');
    assert.notEqual(await cursor(other),'cents');
  });

  test(name + ' · what they type right after Enter goes to the next question, at any pace',{timeout:60000},async t => {
    const words = ['one','two','three','four','five','six'];
    const told = ['um','dois','três','quatro','cinco','seis'].map((front,at) => 'What is ' + front + '? ' + words[at]);
    for (const [gap,slow] of [[0,0],[40,0],[0,300],[40,300]]) {
      const {url} = await start(t,{app:round});
      const page = await open(t,engine,url);
      await page.route('**/api',async route => {
        if (!slow || route.request().postDataJSON().op !== 'change') return route.continue();
        const response = await route.fetch();
        await page.waitForTimeout(slow);
        return route.fulfill({response});
      });
      await page.waitForFunction(() => document.activeElement.dataset.field === 'typed');
      for (const key of words.flatMap(word => [...word,'Enter']).concat('s','e')) {
        await page.keyboard.press(key);
        if (gap) await page.waitForTimeout(gap);
      }
      await page.getByRole('heading',{name:'sete'}).waitFor();
      const {at,history} = await view(url);
      assert.deepEqual([at,history.map(({filled}) => filled)],[6,told],gap + ' ' + slow);
      const field = page.getByLabel('What is sete?');
      assert.equal(await field.inputValue(),'se');
      assert.equal((await page.locator('#notices').innerText()).trim(),'');
      // They go on behind those letters, and the next Enter counts.
      await page.keyboard.type('ven');
      assert.equal(await field.inputValue(),'seven');
      await page.keyboard.press('Enter');
      await page.getByRole('heading',{name:'oito'}).waitFor();
      assert.equal((await view(url)).history.at(-1).filled,'What is sete? seven');
    }
  });

  test(name + ' · what they type right after Enter goes nowhere else',{timeout:60000},async t => {
    const {url} = await start(t,{app:round});
    const page = await open(t,engine,url);
    let go, held = Promise.resolve();
    await page.route('**/api',async route => {
      if (route.request().postDataJSON().op !== 'change') return route.continue();
      const response = await route.fetch();
      await held;
      return route.fulfill({response});
    });
    const field = page.locator('[data-field=typed]');
    const lost = page.locator('#lost');
    const heading = name => page.getByRole('heading',{name,exact:true}).waitFor();
    // Sends that, and does the rest before the answer is there.
    const meanwhile = async (text,rest,send = () => page.keyboard.press('Enter')) => {
      await field.fill(text);
      held = new Promise(done => { go = done; });
      await send();
      await page.waitForFunction(() => document.body.classList.contains('saving'));
      await rest();
      go();
      await page.waitForFunction(() => !document.body.classList.contains('saving'));
    };
    const isGone = async (words,left) => {
      await lost.getByText('You typed “' + words + '” in a form that is gone.').waitFor();
      assert.equal(await field.inputValue(),left);
      await lost.getByRole('button',{name:'Close message'}).click();
    };
    // Not if it was refused.
    await meanwhile('no',() => page.keyboard.type('abcd'));
    await page.getByText('Write more than that.').waitFor();
    await heading('um');
    assert.equal(await field.inputValue(),'no');
    await page.locator('#waiting').getByText('Not saved yet: “abcd”').waitFor();
    await page.getByRole('button',{name:'Discard'}).click();
    // Not if they clicked elsewhere, or sent it with the mouse.
    await meanwhile('one',async () => {
      await page.keyboard.type('abcd');
      await page.locator('h1.title').click();
    });
    await heading('dois');
    await isGone('What is um? abcd','');
    await meanwhile('two',async () => {
      await field.focus();
      await page.keyboard.type('abcd');
    },() => page.getByRole('button',{name:'Check',exact:true}).click());
    await heading('três');
    await isGone('What is dois? abcd','');
    // Not where something is there already, or where it is for another action.
    for (let i = 3; i < 8; i++) await meanwhile('word ' + i,() => {});
    await meanwhile('eight',() => page.keyboard.type('abcd'));
    await heading('beber');
    await isGone('What is oito? abcd','to ');
    await page.getByLabel('How sure are you?').fill('very');
    await meanwhile('to drink',() => page.keyboard.type('abcd'));
    await heading('dez');
    await lost.getByText('abcd” in a form that is gone.').waitFor();
    assert.equal(await field.inputValue(),'');
    await lost.getByRole('button',{name:'Close message'}).click();
    await meanwhile('ten',async () => {
      await page.keyboard.type('abcd');
      await page.keyboard.press('Enter');
      await page.keyboard.type('efgh');
    });
    await heading('o mar');
    // Only the one that they saw goes with the next thing that they save.
    await lost.getByText('You typed “What is dez? abcd”').waitFor();
    assert.equal(await field.inputValue(),'');
    await meanwhile('the sea',() => {});
    await heading('doze');
    await isGone('What is dez? efgh','');
    const {at,history} = await view(url);
    assert.deepEqual([at,...history.slice(-2).map(({filled}) => filled)],[11,'What is dez? ten','Tell something about it: the sea']);
  });

  test(name + ' · tabs, details and a search stay as they were when the page changes',{timeout:60000},async t => {
    const {url} = await start(t,{app:loans,now:today});
    await choose(url,'befriend',{name:'José'});
    await lend(url,'Cordless drill',{due:'2026-12-15'});
    await lend(url,'Tent',{value:123450});
    const page = await open(t,engine,url);
    const tab = name => page.getByRole('tab',{name});
    const panels = page.locator('.search .panel');
    assert.equal(await tab('Out').getAttribute('aria-selected'),'true');
    await tab('Out').focus();
    for (const [key,expected] of [['ArrowRight','Came back'],['ArrowRight','Friends'],['ArrowRight','Out'],['ArrowLeft','Friends'],['Home','Out'],['End','Friends']]) {
      await page.keyboard.press(key);
      assert.equal(await cursor(page),expected);
      assert.equal(await page.getByRole('tab',{selected:true}).textContent(),expected);
      assert.equal(await page.getByRole('tabpanel').count(),1);
    }
    // The other tabs are one Tab press away, and the panel comes next.
    assert.equal(await page.locator('[role=tab][tabindex="0"]').count(),1);
    await tab('Out').click();

    // Compact buttons side by side. What they are about is for a screen reader.
    const back = page.locator('button.compact').filter({hasText:'It\'s back'}).first();
    assert.equal(await page.locator('.row button kbd').count(),0);
    assert.ok(await back.evaluate(node => node.offsetHeight < 46 && node.offsetWidth < 140));
    assert.equal(await page.getByRole('button',{name:'It\'s back · Cordless drill from José'}).count(),1);
    assert.equal(await page.locator('button.compact.danger').count(),2);

    const find = page.getByRole('searchbox',{name:'Find a loan'});
    await find.fill('JOSE drill');
    assert.deepEqual(await panels.evaluateAll(nodes => nodes.map(node => node.hidden)),[false,true]);
    await find.fill('1234.50');
    assert.deepEqual(await panels.evaluateAll(nodes => nodes.map(node => node.hidden)),[true,false]);
    // On every button, so it says nothing about a loan.
    await find.fill('week');
    await page.getByText('Nothing matches “week”.').waitFor();
    await find.fill('tent');
    // Not a form, so an update comes in, and the cursor stays.
    await lend(url,'Tent pegs',{value:100});
    await page.waitForFunction(() => document.querySelectorAll('.search .panel').length === 3);
    assert.equal(await find.inputValue(),'tent');
    assert.ok(await find.evaluate(node => node === document.activeElement));
    assert.equal(await panels.filter({visible:true}).count(),2);
    await page.keyboard.type(' pegs');
    assert.equal(await panels.filter({visible:true}).count(),1);
    await page.getByRole('button',{name:'Clear'}).click();
    assert.equal(await find.inputValue(),'');
    assert.equal(await panels.filter({visible:true}).count(),3);
    await find.fill('drill');

    const edit = page.locator('details').filter({hasText:'Edit Cordless drill'});
    await edit.locator('summary').click();
    await lend(url,'Axe');
    await page.waitForFunction(() => document.querySelectorAll('.search .panel').length === 4);
    assert.equal(await edit.evaluate(node => node.open),true);
    assert.equal(await page.locator('details[open]').count(),1);
    const save = form(page,'Save Cordless drill');
    await save.getByLabel('What').fill('Cordless drill, blue');
    await page.keyboard.press('Enter');
    await page.getByRole('heading',{name:'Cordless drill, blue'}).waitFor();
    assert.equal(await page.locator('details[open]').count(),0);
    assert.equal(await find.inputValue(),'drill');

    // A digit can be meant for a field here, so it presses nothing.
    const at = (await view(url)).at;
    assert.equal(await page.locator('kbd,[aria-keyshortcuts]').count(),0);
    await page.locator('h1.title').click();
    for (const key of '123456789') await page.keyboard.press(key);
    await page.waitForTimeout(200);
    assert.equal((await view(url)).at,at);
    await page.getByRole('button',{name:'Feeling lucky'}).click();
    await page.waitForFunction(() => document.querySelectorAll('.search .panel').length === 5);
    assert.equal(await panels.filter({visible:true}).count(),1);
    await find.fill('');
    if (name === 'chromium') await audit(page);
    await page.setViewportSize({width:420,height:800});
    await fits(page);
    if (name === 'chromium') await audit(page);
  });

  test(name + ' · a list is compact, and the one decision on a page stands out',{timeout:60000},async t => {
    const {url} = await start(t,{app:orders,now:today});
    await order(url,['a chair','a table','a lamp','a shelf'],2);
    const touch = name !== 'firefox';
    const page = await open(t,engine,url);
    // As wide as in a window of its own. In the frame after that the page makes
    // room for the bar at the bottom.
    await page.evaluate(() => new Promise(done => {
      document.body.classList.add('personal');
      requestAnimationFrame(() => requestAnimationFrame(done));
    }));
    const box = locator => locator.evaluate(node => { const {x,y,width,height} = node.getBoundingClientRect(); return {x,y,width,height}; });
    const card = page.locator('.panel',{has:page.getByRole('heading',{name:'Jan, a shelf'})});
    const black = node => getComputedStyle(node).backgroundColor === 'rgb(34, 37, 34)';
    for (const panel of await page.locator('#screen .panel').filter({visible:true}).all()) {
      const {height} = await box(panel);
      assert.ok(height > 60 && height < 120,String(height));
      assert.equal(await panel.evaluate(black),false);
    }
    // Buttons and what is folded away share a line, and the name of a thing
    // shares one with what there is to know about it.
    const summary = label => card.locator('summary',{hasText:label});
    const copy = card.getByRole('button',{name:'Copy'});
    const middle = async locator => { const {y,height} = await box(locator); return y + height / 2; };
    for (const label of ['Change','Address','Sums']) assert.ok(Math.abs(await middle(summary(label)) - await middle(copy)) < 3,label);
    assert.ok(Math.abs(await middle(card.locator('.fact .value').first()) - await middle(card.getByRole('heading'))) < 4);

    // What opens comes below the line. Nothing moves under the pointer.
    const place = locator => locator.evaluate(node => {
      const [a,b] = [node,node.closest('.panel')].map(one => one.getBoundingClientRect());
      return [a.x - b.x,a.y - b.y].map(Math.round).join();
    });
    const before = await place(summary('Change'));
    await summary('Change').click();
    const what = card.getByLabel('What');
    await what.waitFor();
    assert.equal(await place(summary('Change')),before);
    assert.ok((await box(what)).y > (await box(summary('Sums'))).y + 30);
    assert.ok((await box(what)).width > 400);
    await summary('Address').click();
    assert.equal(await place(summary('Change')),before);
    await card.getByRole('button',{name:'Delete'}).click();
    await page.locator('.ask').waitFor();
    if (name === 'chromium') await audit(page);
    await page.keyboard.press('Escape');

    if (touch) {
      const small = await open(t,engine,url,{width:420,hasTouch:true,isMobile:true});
      for (const target of await small.locator('#screen :is(button,summary)').filter({visible:true}).all()) {
        const {height} = await box(target);
        assert.ok(height >= 40,await target.textContent() + ' ' + height);
      }
      for (const panel of await small.locator('#screen .panel').filter({visible:true}).all()) {
        const {height} = await box(panel);
        assert.ok(height < 240,String(height));
      }
      await fits(small);
      if (name === 'chromium') await audit(small);
    }

    // One question at a time keeps its large card, without numbers next to a field.
    await page.getByRole('button',{name:'Check the totals · One by one'}).click();
    const question = page.locator('#screen > .panel');
    await question.waitFor();
    assert.equal(await question.evaluate(black),true);
    assert.equal(await question.locator('button.choice').count(),1);
    const {at} = await view(url);
    assert.equal(await page.locator('kbd,[aria-keyshortcuts]').count(),0);
    await page.locator('h1.title').click();
    for (const key of '123') await page.keyboard.press(key);
    await page.waitForTimeout(200);
    assert.equal((await view(url)).at,at);
    if (name === 'chromium') await audit(page);
  });

  test(name + ' · the cursor goes to what comes next after somebody’s own press',{timeout:60000},async t => {
    const {url} = await start(t,{app:orders,now:today});
    await order(url,['a chair','a table','a lamp']);
    const page = await open(t,engine,url);
    const at = async () => (await view(url)).at;
    const check = page.getByRole('button',{name:/^Check the totals/});
    const total = page.getByLabel('What was the total?');
    const reaches = field => page.waitForFunction(name => document.activeElement.dataset?.field === name,field);
    // Sent with the mouse. WebKit leaves the cursor outside of the form then.
    await page.getByRole('tab',{name:'Customers'}).click();
    const add = form(page,'Add a customer');
    await add.getByLabel('Name').fill('Zoe');
    await add.getByLabel('Address').fill('Hill 3');
    await add.getByRole('button').click();
    await page.getByRole('heading',{name:'Zoe'}).waitFor();
    await reaches('name');
    await page.getByRole('tab',{name:'Orders'}).click();
    await check.click();
    await total.waitFor();
    await reaches('total');
    await page.keyboard.type('35');
    assert.equal(await total.inputValue(),'35');
    await page.keyboard.press('Enter');
    await page.getByRole('heading',{name:'Order 2 of 3'}).waitFor();
    await reaches('total');
    const answered = await at();
    await page.keyboard.press('Enter');
    await page.waitForTimeout(200);
    assert.equal(await at(),answered);
    assert.equal(await total.inputValue(),'');
    // A button beside the field leaves the cursor where it was, for the mouse.
    const skip = page.getByRole('button',{name:/^I don't know/});
    await skip.click();
    await page.getByRole('heading',{name:'Order 3 of 3'}).waitFor();
    await reaches('total');
    await skip.focus();
    await page.keyboard.press('Enter');
    await page.getByRole('heading',{name:'Order 4 of 3'}).waitFor();
    assert.match(await cursor(page),/^I don't know/);
    await page.getByRole('button',{name:/^Stop/}).click();
    await check.waitFor();
    // A key opened the form. The same key once more is a slip, not an answer.
    await check.focus();
    await page.keyboard.press('Enter');
    await reaches('total');
    const started = await at();
    await page.keyboard.press('Enter');
    await page.waitForTimeout(200);
    assert.equal(await at(),started);
    assert.equal(await page.locator('[aria-invalid]').count(),0);

    // Somebody else's press moves nothing.
    await page.locator('h1.title').click();
    await choose(url,'stop');
    await check.waitFor();
    await choose(url,'check');
    await total.waitFor();
    await page.waitForTimeout(200);
    assert.equal(await page.evaluate(() => !!document.activeElement.closest('.entry')),false);
  });

  test(name + ' · something new that is out of sight is pointed out',{timeout:60000},async t => {
    const {url} = await start(t,{app:orders,now:today});
    await order(url,['a chair','a table','a lamp','a shelf','a bench','a stool','a desk','a bed','a box']);
    const page = await open(t,engine,url,{reducedMotion:'reduce'});
    const notice = page.locator('#said');
    const fresh = what => page.locator('.panel').filter({has:page.getByRole('heading',{name:'Émile, ' + what,exact:true})}).first();
    const near = locator => locator.evaluate(node => { const {top,bottom} = node.getBoundingClientRect(); return top >= 0 && bottom <= innerHeight; });
    const box = page.locator('details',{hasText:'New order'});
    const folded = () => box.evaluate(node => !node.open && node.contains(document.activeElement));
    const draft = async (what, before) => {
      const entry = form(page,'Start a draft');
      await box.locator('summary').click();
      await entry.getByLabel('Customer').selectOption({label:'Émile'});
      await entry.getByLabel('What').fill(what);
      // Real keys bring the form into sight, as with a person.
      await entry.getByLabel('Amount').pressSequentially('12.50');
      await before?.();
      await page.keyboard.press('Enter');
    };
    await draft('a sofa');
    await said(notice,'New: Émile, a sofa');
    // The form folds away, with the cursor where the next one starts.
    assert.equal(await folded(),true);
    assert.equal(await near(fresh('a sofa')),false);
    if (name === 'chromium') await audit(page);
    await notice.getByRole('button',{name:'Show'}).click();
    assert.equal(await near(fresh('a sofa')),true);
    assert.ok(await fresh('a sofa').evaluate(node => node === document.activeElement));
    assert.equal(await notice.textContent(),'');

    // It can also be hidden by what they are looking for, and goes away by itself
    // once they see it.
    await page.getByRole('searchbox').fill('Jan');
    await draft('a rug');
    // They typed, so the mouse comes there again.
    await page.mouse.move(5,5);
    await notice.getByRole('button',{name:'Show'}).click();
    await fresh('a rug').waitFor();
    assert.equal(await page.getByRole('searchbox').inputValue(),'');
    await draft('a clock');
    await said(notice,'New: Émile, a clock');
    await fresh('a clock').scrollIntoViewIfNeeded();
    await page.waitForFunction(() => !document.querySelector('#said').textContent);

    // The name of the form was at the edge of the window, and isn't under it.
    await page.setViewportSize({width:1100,height:560});
    const field = box.locator('summary');
    await draft('a lamp',() => field.evaluate(node => scrollBy(0,node.getBoundingClientRect().bottom - innerHeight + 30)));
    await said(notice,'New: Émile, a lamp');
    assert.equal(await folded(),true);
    const [under,over] = [await field.boundingBox(),await notice.boundingBox()];
    assert.ok(under.y + under.height <= over.y,JSON.stringify([under,over]));
    await page.setViewportSize({width:1100,height:800});

    // A number that changes is not new, and neither is what they see already.
    await page.evaluate(() => scrollTo(0,0));
    await page.getByRole('button',{name:'Send it · a chair'}).click();
    await said(page.locator('#screen .heading'),'Sent');
    await page.getByRole('tab',{name:'Customers'}).click();
    const customer = form(page,'Add a customer');
    await customer.getByLabel('Name').fill('Zoë');
    await customer.getByLabel('Address').fill('Canal 3');
    await customer.evaluate(node => node.scrollIntoView({block:'end'}));
    await customer.getByRole('button').click();
    await page.getByRole('heading',{name:'Zoë'}).waitFor();
    assert.equal(await notice.textContent(),'');
  });

  test(name + ' · only what they just added is called new',{timeout:60000},async t => {
    const {url} = await start(t,{app:'tests/fixtures/pages/tasks.shr'});
    const page = await open(t,engine,url,{reducedMotion:'reduce'});
    const notice = page.locator('#said');
    const press = label => page.getByRole('button',{name:label,exact:true}).click();
    const decided = async at => {
      while ((await view(url)).at !== at) await page.waitForTimeout(50);
      await page.waitForFunction(at => document.querySelector('#announce').textContent.includes('Step ' + at),at);
      return (await notice.innerText()).split(/\s+/).join(' ');
    };
    // The next form takes the cursor. One row can be on the page twice.
    await page.getByLabel('Name',{exact:true}).fill('Paint');
    await page.keyboard.press('Enter');
    assert.equal(await decided(1),'New: Paint Show');
    await page.waitForFunction(() => document.activeElement.dataset.field === 'name');
    await notice.getByRole('button',{name:'Show'}).click();
    assert.equal(await page.evaluate(() => document.activeElement.textContent),'Paint');
    await page.evaluate(() => scrollTo(0,0));

    // Something else changed, or took the place of another, or there are two.
    await press('Finish · Paint');
    assert.doesNotMatch(await decided(2),/New|Back/);
    await page.getByLabel('Next name').fill('Sand');
    await page.keyboard.press('Enter');
    assert.equal(await decided(3),'New: Sand Show');
    await press('Repeat · Sand');
    assert.doesNotMatch(await decided(4),/New|Back/);
    await press('Add a pair');
    assert.doesNotMatch(await decided(5),/New|Back/);
    await press('Scrap · Left');
    assert.doesNotMatch(await decided(6),/New|Back/);
    await page.getByRole('button',{name:/^Undo/}).click();
    assert.equal(await decided(7),'Undid: Scrap · Left Back: Left Show');
  });

  test(name + ' · what leads to the new row still does when another button does the same by now',{timeout:60000},async t => {
    const {url} = await start(t,{app:'tests/fixtures/pages/bills.shr'});
    const page = await open(t,engine,url,{reducedMotion:'reduce'});
    const show = page.locator('#said').getByRole('button',{name:'Show'});
    await page.getByLabel('Name').fill('Wifi');
    await page.keyboard.press('Enter');
    await show.waitFor();
    // Then “Pay the next one” is for that row as well.
    const {at,choices} = await view(url);
    const {number} = choices.find(({label}) => label === 'Pay the next one');
    const {status} = await send(url,'Demo teammate',{op:'change',id:'other',room:'main',at,action:{kind:'choose',choice:number}});
    assert.equal(status,200);
    await page.getByRole('heading',{name:'Paid Gas'}).waitFor({state:'attached'});
    // It looks twice a second whether they are there by now.
    await page.waitForTimeout(700);
    await show.click();
    assert.equal(await page.evaluate(() => document.activeElement.querySelector('.heading').textContent),'Wifi');
  });

  test(name + ' · the page does not repeat what the app says, and a row that moved is not new',{timeout:60000},async t => {
    const {url} = await start(t,{app:guests});
    const page = await open(t,engine,url,{reducedMotion:'reduce'});
    const words = async () => (await page.locator('#said').innerText()).split(/\s+/).join(' ');
    const done = at => page.waitForFunction(at => document.querySelector('#announce').textContent.includes('Step ' + at),at);
    const book = async (who, at) => {
      await page.getByLabel('Name',{exact:true}).fill(who);
      await page.getByLabel('Phone').fill('None');
      await page.keyboard.press('Enter');
      await done(at);
    };
    await book('Ida',1);
    assert.equal(await words(),'Ida has a room. Show');
    await page.locator('#said').getByRole('button',{name:'Show'}).click();
    assert.equal(await page.evaluate(() => document.activeElement.querySelector('.heading').textContent),'Ida');
    // What the app said stays as long as it would have without that.
    assert.equal(await words(),'Ida has a room.');

    await page.getByRole('button',{name:'Cancel this booking · Cas'}).click();
    await page.locator('.ask').getByRole('button',{name:'Cancel this booking'}).click();
    await done(2);
    await page.getByRole('heading',{name:'Gone: Cas'}).waitFor();
    assert.equal(await words(),'');

    // In sight there is nothing to lead to.
    await page.setViewportSize({width:1100,height:3000});
    await book('Jo',3);
    assert.equal(await words(),'Jo has a room.');
    assert.deepEqual(await page.locator('#history .note').allTextContents(),['Jo has a room.','Ida has a room.']);
  });

  test(name + ' · what they typed is mentioned when the page took it out of sight, and only then',{timeout:60000},async t => {
    const {url} = await start(t,{app:'tests/fixtures/pages/tasks.shr'});
    for (let i = 0; i < 2; i++) await choose(url,'pair');
    const page = await open(t,engine,url,{reducedMotion:'reduce'});
    const notice = page.locator('#said');
    const field = () => page.getByLabel('New name for Right').first();
    const press = async label => {
      const at = (await view(url)).at;
      await page.getByRole('button',{name:label,exact:true}).evaluate(node => node.click());
      await page.waitForFunction(at => document.querySelector('#announce').textContent.includes('Step ' + at),at + 1);
    };
    // Other forms keep their text too. They are where they were.
    await page.getByLabel('Name',{exact:true}).fill('Later');
    await field().fill('Wrong');
    await field().scrollIntoViewIfNeeded();
    await press('Add four');
    assert.equal((await notice.innerText()).split(/\s+/).join(' '),'What you typed in “Rename Right” is still there. Show');
    await notice.getByRole('button',{name:'Show'}).click();
    assert.ok(await field().evaluate(node => node === document.activeElement && node.getBoundingClientRect().top > 0));
    assert.equal(await field().inputValue(),'Wrong');
    assert.equal(await notice.textContent(),'');
    // Nothing is left of this one.
    await field().fill(' ');
    await press('Add four');
    assert.equal(await notice.textContent(),'');
  });

  test(name + ' · what the page says leads to another tab too, and to what is folded there',{timeout:60000},async t => {
    const {url} = await start(t,{app:archive,now:today});
    const page = await open(t,engine,url,{reducedMotion:'reduce'});
    const notice = page.locator('#said');
    const openTabs = async () => (await page.getByRole('tab',{selected:true}).filter({visible:true}).allTextContents()).join(' | ');
    const words = async () => (await notice.innerText()).split(/\s+/).join(' ');
    // What they press takes the row away, with what they typed in it.
    await page.locator('summary').filter({hasText:'Kept from 2025'}).click();
    const trunk = page.locator('.table-row',{hasText:'Trunk'});
    await trunk.locator('summary').click();
    const field = page.getByLabel('What is in it').filter({visible:true});
    await field.fill('Only coats');
    await trunk.getByRole('button',{name:'Give away'}).click();
    await notice.getByRole('button',{name:'Show'}).waitFor();
    assert.equal(await words(),'What you typed in “Save Trunk” is still there. Show');
    await notice.getByRole('button',{name:'Show'}).click();
    assert.equal(await openTabs(),'Gone | 2025');
    assert.ok(await field.evaluate(node => node === document.activeElement && node.value === 'Only coats'));
    assert.equal(await notice.textContent(),'');

    // They are in another tab by the time that an entry is refused.
    let answer;
    const asked = new Promise(done => { answer = done; });
    await page.route('**/api',async route => {
      const response = await route.fetch();
      if (route.request().postDataJSON().op === 'change') await asked;
      return route.fulfill({response});
    });
    await page.getByRole('tab',{name:'Add'}).click();
    await page.getByLabel('Name',{exact:true}).fill('Tin');
    await field.fill('Pins');
    await page.keyboard.press('Enter');
    await page.getByRole('tab',{name:'Kept'}).click();
    answer();
    await notice.getByRole('button',{name:'Show'}).waitFor();
    assert.equal(await words(),'Tin is there already. Show');
    assert.equal(await page.locator('#announce').textContent(),'Tin is there already.');
    await notice.getByRole('button',{name:'Show'}).click();
    assert.equal(await openTabs(),'Add');
    assert.ok(await page.getByLabel('Name',{exact:true}).evaluate(node => node === document.activeElement && node.value === 'Tin'));
    await page.locator('.entry-error',{hasText:'Tin is there already.'}).filter({visible:true}).waitFor();
    assert.equal(await notice.textContent(),'');
  });

  test(name + ' · a search looks inside tabs and groups, at what tells things apart',{timeout:60000},async t => {
    const {url} = await start(t,{app:orders,now:today});
    await order(url,['a chair','a table','a lamp','a shelf'],2);
    await choose(url,'paid',undefined,choice => choice.detail === 'a table');
    const page = await open(t,engine,url);
    const find = page.getByRole('searchbox',{name:'Find an order'});
    const shown = async () => (await page.locator('.search .heading').filter({visible:true}).allTextContents()).join(' | ');
    const status = page.locator('.search > [role=status]');
    const all = 'Sent | Émile, a chair | Jan, a table | Drafts | Émile, a lamp | Jan, a shelf';
    assert.equal(await shown(),all);
    for (const [typed,left,count] of [
      ['emile','Sent | Émile, a chair | Drafts | Émile, a lamp',2],['JAN','Sent | Jan, a table | Drafts | Jan, a shelf',3],
      ['shelf','Drafts | Jan, a shelf',1],['35,02','Drafts | Émile, a lamp',1],['jan 35.01','Sent | Jan, a table',2],
      // In an address that is folded away, and a whole word on a badge.
      ['utrecht','Sent | Émile, a chair | Drafts | Émile, a lamp',2],['draft','Drafts | Émile, a lamp | Jan, a shelf',2],['dec','Sent | Émile, a chair',1]
    ]) {
      await find.fill(typed);
      assert.equal(await shown(),left,typed);
      assert.equal(await status.textContent(),count + ' of 5 shown',typed);
    }
    assert.equal(await page.getByText('These are on their way.').isVisible(),true);
    await find.fill('lamp');
    assert.equal(await page.getByText('These are on their way.').isVisible(),false);
    // Captions, buttons, half a badge and names of folded parts find nothing.
    for (const typed of ['days','copy','dra','sums','address','delete','drafts']) {
      await find.fill(typed);
      await page.getByText('Nothing matches “' + typed + '”.').waitFor();
      assert.equal(await shown(),'',typed);
    }
    // The other tab has none of these, and says where they are.
    await find.fill('émile');
    await page.getByRole('tab',{name:'Paid'}).click();
    assert.equal(await shown(),'');
    const elsewhere = page.locator('.elsewhere').filter({visible:true});
    assert.equal(await elsewhere.innerText().then(text => text.replace(/\s+/g,' ')),'Nothing here. 2 in All of them');
    if (name === 'chromium') await audit(page);
    await find.fill('');
    assert.equal(await shown(),'Jan, a table');
    await page.getByRole('tab',{name:'All of them'}).click();
    assert.equal(await shown(),all);
  });

  test(name + ' · each bar in a grid has room of its own',async t => {
    const {url} = await start(t,{app:guests});
    const page = await open(t,engine,url);
    for (const width of [1100,700,420,320]) {
      await page.setViewportSize({width,height:800});
      const bars = await page.locator('.grid > .bar').evaluateAll(nodes => nodes.map(node => [node,...node.children].map(part => {
        const {left,top,right,bottom} = part.getBoundingClientRect();
        return [left,top,right,bottom].map(Math.round);
      })));
      assert.equal(bars.length,3);
      const apart = ([a,b,c,d], [e,f,g,h]) => c <= e || g <= a || d <= f || h <= b;
      for (const [[left,top,right,bottom],...parts] of bars) {
        for (const [a,b,c,d] of parts) assert.ok(a >= left && b >= top && c <= right && d <= bottom && c - a > 40,width + JSON.stringify(bars));
      }
      const parts = bars.flatMap(([,...parts]) => parts);
      for (const [i,part] of parts.entries()) assert.ok(parts.slice(i + 1).every(other => apart(part,other)),width + JSON.stringify(bars));
    }
  });

  test(name + ' · too much at once is not called a mistake in the app',async t => {
    const {url} = await start(t,{app:guests});
    const page = await open(t,engine,url);
    // Too many steps, and too many letters.
    for (const [name,more] of [['Plan','every day'],['Write','to everybody']]) {
      await page.getByRole('button',{name:name + ' · ' + more}).click();
      await said(page.locator('#error'),'That was too much to do at once, so nothing was changed. Try it in smaller parts.');
      assert.doesNotMatch(await page.locator('#error').textContent(),/mistake|budget|lists/);
      await page.reload();
      const line = page.locator('#history li',{hasText:'Didn’t work · ' + name});
      await line.waitFor();
      assert.equal(await line.locator('.note').textContent(),'That was too much to do at once.');
    }
  });

  test(name + ' · a page that is full says so, and not to do less at once',async t => {
    const folder = await mkdtemp(join(tmpdir(),'shrapnel-full-'));
    t.after(() => rm(folder,{recursive:true,force:true}));
    const app = join(folder,'full.shr');
    await writeFile(app,`app Full

table rows { id: Int, name: Text }

pub(web) spark add(name: Text):
    needs rows.write
    rows.insert(name: name)

page "Full":
    needs rows.read
    title "Full"
    form "Add it" -> add:
        field name "Name"
    metric "Rows" rows.count()
    // One row is no work, and two are too much.
    for n in 1 to (rows.count() - 1) * 9007199254740991:
        if n == 0:
            text "Never"
`);
    const {url} = await start(t,{app});
    const page = await open(t,engine,url);
    const add = async () => {
      await page.getByLabel('Name').fill('One more');
      await form(page,'Add it').getByRole('button',{name:'Add it'}).click();
    };
    await add();
    await said(metric(page,'Rows'),'1');
    await add();
    await page.getByText('There is no room for that on the page, so nothing was changed. Delete something that you don’t need any more, or add less.').waitFor();
    // Nothing they typed is gone, so a reload would ask. Look from another window.
    assert.equal(await page.getByLabel('Name').inputValue(),'One more');
    const later = await open(t,engine,url);
    const line = later.locator('#history li',{hasText:'Didn’t work · Add it'});
    await line.waitFor();
    assert.equal(await line.locator('.note').textContent(),'There was no room for that on the page.');
  });

  test(name + ' · a search finds a number and a name however they are written',async t => {
    const {url} = await start(t,{app:guests});
    const page = await open(t,engine,url);
    const find = page.getByRole('searchbox',{name:'Find a booking'});
    const shown = async () => (await page.locator('.search .heading').filter({visible:true}).allTextContents()).join(' | ');
    const [mobile,home] = ['Ada O’Brien | Bo O\'Neill','Cas | Dee'];
    for (const [typed,left] of [
      ['0612345678',mobile],['06-12345678',mobile],['06 12345678',mobile],['06.12.34.56.78',mobile],['12345',mobile],
      ['0294911889',home],['0294 911889',home],['0294/911-889',home],['cas 94911',home.slice(0,3)],
      ["O'Brien",'Ada O’Brien'],['o’neill','Bo O\'Neill'],
      // Four digits aren't a number yet, and an amount and a day are no part of one.
      ['9491',''],['123450',''],['122026',''],['20261230',''],['412345',''],['2026-12-30','Eva']
    ]) {
      await find.fill(typed);
      assert.equal(await shown(),left,typed);
    }
  });

  test(name + ' · brackets in a number are no different from a space',async t => {
    const {url} = await start(t,{app:guests});
    for (const [who,phone] of [['Ivo','(0294) 122 509'],['Jan','0294-122509'],['Kim','+31 (0)6 22334455'],['Lou','Room 12 (2027-01-30)'],['Mia','Room (2031) 9']]) await choose(url,'book',{name:who,phone});
    const page = await open(t,engine,url);
    const find = page.getByRole('searchbox',{name:'Find a booking'});
    for (const [typed,left] of [
      ['0294122509','Ivo | Jan'],['0294 122 509','Ivo | Jan'],['(0294) 122 509','Ivo | Jan'],['(0294)122509','Ivo | Jan'],['(0294)-122509','Ivo | Jan'],['0294/(122)509','Ivo | Jan'],['(0294122509)','Ivo | Jan'],
      ['ivo (0294) 122509','Ivo'],['0622334455','Kim'],['+31 (0)6 22334455','Kim'],
      // Each part has too few digits to be a number by itself.
      ['0294-12 25 09','Ivo | Jan'],['02-94 12 25 09','Ivo | Jan'],['0294 12.25 09','Ivo | Jan'],['02/94.12-25 (09)','Ivo | Jan'],['029 412 2509','Ivo | Jan'],
      ['jan 02-94 12 25 09','Jan'],['+31 (0)6-22 33 44 55','Kim'],['06-22 33 44 55','Kim'],['06-22 33 44 56',''],
      // Digits with a space between them can be two things.
      ['12 2027-01-30','Lou'],['9 2031','Mia'],
      // A day is still no part of a number, and four digits aren't one.
      ['20270130',''],['1220270130',''],['2027-01-30','Lou'],['(2027-01-30)','Lou'],['(2031)','Mia'],['(2031) 9','Mia'],['(2027)','']
    ]) {
      await find.fill(typed);
      assert.equal((await page.locator('.search .heading').filter({visible:true}).allTextContents()).join(' | '),left,typed);
    }
  });

  test(name + ' · a search opens what is folded around a match, and leads to another tab',{timeout:60000},async t => {
    const {url} = await start(t,{app:archive,now:today});
    const page = await open(t,engine,url);
    const find = page.getByRole('searchbox',{name:'Find a box'});
    const opened = async () => (await page.locator('.search details[open] > summary').filter({visible:true}).allTextContents()).join(' | ');
    const rows = async () => (await page.locator('.search :is(.table-row tr:not(.more),.panel)').filter({visible:true}).locator('td:first-child,.heading').allTextContents()).join(' | ');
    const elsewhere = page.locator('.elsewhere').filter({visible:true});
    const status = page.locator('.search > [role=status]');
    const older = page.locator('summary').filter({hasText:'Kept from 2025'});
    assert.equal(await opened(),'');
    assert.equal(await rows(),'Blue box | Tin');

    // A list that is folded away opens with only what matches in it.
    await find.fill('trunk');
    assert.equal(await opened(),'Kept from 2025');
    assert.equal(await rows(),'Trunk');
    assert.equal(await status.textContent(),'1 of 6 shown');
    // So does a part of a thing, where only that has the word.
    for (const [typed,folds,left] of [['coats','Kept from 2025 | Inside','Trunk'],['letters','Inside Blue box','Blue box'],['blue','','Blue box'],['blue letters','Inside Blue box','Blue box']]) {
      await find.fill(typed);
      assert.equal(await opened(),folds,typed);
      assert.equal(await rows(),left,typed);
    }
    // Not in a long list, where somebody would lose the overview.
    await find.fill('a');
    assert.equal(await opened(),'Kept from 2025');
    await find.fill('');
    assert.equal(await opened(),'');
    assert.equal(await rows(),'Blue box | Tin');

    // What somebody opened stays open, and what they folded stays folded.
    await older.click();
    await find.fill('crate');
    assert.equal(await rows(),'Crate');
    await find.fill('');
    assert.equal(await opened(),'Kept from 2025');
    assert.equal(await rows(),'Blue box | Tin | Crate | Trunk');
    await older.click();
    await find.fill('tru');
    assert.equal(await opened(),'Kept from 2025');
    await older.click();
    await find.fill('trunk');
    assert.equal(await opened(),'');
    await choose(url,'add',{name:'Sack',year:2026,holds:'Trunk keys'});
    await page.getByRole('heading',{name:'Sack'}).waitFor();
    assert.equal(await opened(),'Inside Sack');
    await older.click();
    assert.equal(await rows(),'Sack | Trunk');
    await find.fill('');
    await older.click();
    assert.equal(await opened(),'');

    // It stays while the page is made again, and where somebody works in it.
    await find.fill('plates');
    await choose(url,'add',{name:'Jar',year:2025,holds:'Plates too'});
    await page.waitForFunction(() => [...document.querySelectorAll('.table-row td:first-child')].some(cell => cell.textContent === 'Jar'));
    assert.equal(await rows(),'Crate | Jar');
    assert.equal(await opened(),'Kept from 2025 | Inside | Inside');
    const holds = form(page,'Save Jar').getByLabel('What is in it');
    await holds.fill('Plates and cups');
    await find.fill('');
    assert.equal(await opened(),'Kept from 2025 | Inside');
    assert.equal(await holds.inputValue(),'Plates and cups');
    await holds.press('Enter');
    await page.waitForFunction(() => document.querySelectorAll('.search details[open]').length < 2);
    assert.equal((await view(url)).at,3);

    // Another tab has it, also one that is in a tab.
    await find.fill('maps');
    assert.equal(await rows(),'');
    assert.equal(await elsewhere.innerText().then(text => text.replace(/\s+/g,' ')),'Nothing here. 1 in Gone');
    assert.equal(await status.textContent(),'1 of 8 shown. Nothing here. 1 in Gone');
    if (name === 'chromium') await audit(page);
    await elsewhere.getByRole('button').click();
    assert.equal(await rows(),'Suitcase');
    assert.equal(await page.evaluate(() => document.activeElement.textContent),'2025');
    assert.equal(await elsewhere.count(),0);
    await find.fill('');
    assert.equal(await rows(),'Suitcase');
    await find.fill('tin');
    assert.equal(await elsewhere.innerText().then(text => text.replace(/\s+/g,' ')),'Nothing here. 1 in Kept');
    await page.getByRole('tab',{name:'Add'}).click();
    assert.equal(await elsewhere.innerText().then(text => text.replace(/\s+/g,' ')),'Nothing here. 1 in Kept');
    await find.fill('nowhere');
    assert.equal(await elsewhere.count(),0);
    assert.equal(await status.textContent(),'Nothing matches “nowhere”.');
    await find.fill('');
    await form(page,'Add a box').waitFor();
    await page.setViewportSize({width:360,height:800});
    await find.fill('tin');
    await fits(page);
  });

  test(name + ' · a text that is too long says how many of its letters fit',{timeout:60000},async t => {
    const {url} = await start(t,{app:orders,now:today});
    const page = await open(t,engine,url);
    await page.getByRole('tab',{name:'Customers'}).click();
    const add = form(page,'Add a customer');
    const address = add.getByLabel('Address');
    const said = add.locator('.entry-field .entry-error').filter({hasText:'too long'});
    // Typing so much takes a browser seconds. Pasting doesn't.
    const paste = text => address.evaluate((node, text) => {
      node.value = text;
      node.dispatchEvent(new Event('input',{bubbles:true}));
    },text);
    // Accents and Chinese take more room than other letters. People count letters.
    for (const [who,line,letters] of [['Ana','o pão da manhã é água\n',70000],['Li','漢字',30000]]) {
      const list = line.repeat(Math.ceil(letters / line.length)).slice(0,letters).trim();
      await add.getByLabel('Name').fill(who);
      await paste(list);
      await add.getByRole('button',{name:'Add a customer'}).click();
      await said.waitFor();
      const [,all,fit] = (await said.textContent()).match(/^This text is too long to save at once\. It has ([\d,]+) letters, and about ([\d,]+) fit\. Save it in parts\.$/).map(text => Number(text.replace(',','')));
      assert.equal(all,list.length);
      assert.ok(fit > 20000 - 500 && fit < letters,String(fit));
      assert.equal(await address.inputValue(),list);
      const at = (await view(url)).at;
      await paste(list.slice(0,fit));
      await add.getByRole('button',{name:'Add a customer'}).click();
      await page.getByRole('heading',{name:who,exact:true}).waitFor();
      assert.equal((await view(url)).at,at + 1);
    }
  });

  test(name + ' · a folded part next to a text keeps its name on one line',{timeout:60000},async t => {
    const {url} = await start(t,{app:archive,now:today});
    const page = await open(t,engine,url);
    const row = page.locator('#screen > .row');
    const change = row.locator('summary');
    const words = row.getByText('6 boxes');
    for (const width of [1100,400]) {
      await page.setViewportSize({width,height:800});
      const [text,name] = [await words.boundingBox(),await change.boundingBox()];
      assert.ok(name.height < 40 && name.x > text.x + text.width && name.y < text.y + text.height,JSON.stringify([width,text,name]));
      // What is in it has the whole width, and not only that of its name.
      await change.click();
      const [inside,all] = [await row.locator('.inside').boundingBox(),await row.boundingBox()];
      assert.ok(inside.y > name.y && Math.abs(inside.width - all.width) < 8,JSON.stringify([width,inside,all]));
      await change.click();
    }
  });

  test(name + ' · line breaks are shown, and an amount stays in one piece',{timeout:60000},async t => {
    const {url} = await start(t,{app:orders,now:today});
    await order(url,['a chair','a table']);
    await choose(url,'draft',{customer:1,what:'a house',cents:123456789});
    const page = await open(t,engine,url);
    const lines = locator => locator.evaluate(node => {
      const range = document.createRange();
      range.selectNodeContents(node);
      return new Set([...range.getClientRects()].map(({top}) => Math.round(top))).size;
    });
    for (const width of [1100,420,320]) {
      await page.setViewportSize({width,height:800});
      await page.getByRole('tab',{name:'Orders'}).click();
      for (const value of await page.locator('.metric .value').all()) {
        assert.equal(await lines(value),1);
        assert.ok(await value.evaluate(node => node.scrollWidth <= node.parentElement.clientWidth));
      }
      await page.getByRole('tab',{name:'Customers'}).click();
      const card = page.locator('.panel',{has:page.getByRole('heading',{name:'Émile'})});
      assert.equal(await lines(card.locator('.text')),2);
      assert.deepEqual(await card.locator('.fact .value').evaluateAll(nodes => nodes.map(node => node.textContent)),['2','€ 1,234,602.89','€ 1,234,602.89']);
      for (const value of await card.locator('.fact .value').all()) assert.equal(await lines(value),1);
      const [first,second] = await card.locator('.grid > .fact .name').evaluateAll(nodes => nodes.map(node => Math.round(node.getBoundingClientRect().top)));
      assert.ok(Math.abs(first - second) < 4);
      await fits(page);
    }
    // The name of a long line gives way, not the amount.
    await page.getByRole('tab',{name:'Orders'}).click();
    const house = page.locator('.panel',{has:page.getByRole('heading',{name:'Émile, a house'})});
    await house.locator('summary',{hasText:'Sums'}).click();
    const long = house.locator('.inside .fact').first();
    await long.waitFor();
    assert.ok(await lines(long.locator('.name')) > 1);
    assert.equal(await lines(long.locator('.value')),1);
  });

  test(name + ' · the history says which one it was, when, and in plain words',{timeout:60000},async t => {
    const {url} = await start(t,{app:orders,now:today});
    await order(url,['a chair','a table'],2);
    for (const what of ['a chair','a table']) await choose(url,'paid',undefined,choice => choice.detail === what);
    await choose(url,'check');
    // The same answer as after an update, with one attempt that was stopped.
    const prepare = page => page.route('**/api',async route => {
      const response = await answerTo(route), body = await response.json();
      const last = body.history?.at(-1);
      if (last) {
        Object.assign(last,{kind:'upgraded',label:'The app was updated to version 3',detail:undefined,when:'2026-12-19T08:05:00'});
        body.refused = [{at:last.at - 1,actor:last.actor,kind:'choose',label:'Copy',reason:'Not a third one.',when:'2025-12-31T17:30:12'}];
        // An update used to say noon, whenever it was.
        Object.assign(body.history[0],{kind:'upgraded',label:'The app was updated to version 2',detail:undefined,filled:undefined,when:'2026-12-18T12:00:00'});
      }
      await route.fulfill({response,json:body});
    });
    const page = await open(t,engine,url,{prepare});
    const lines = () => page.locator('#history li').evaluateAll(nodes => nodes.map(node => [...node.querySelectorAll('strong,.caption,.note')].map(part => part.textContent)));
    const all = await lines();
    const who = 'Lead · reviewer';
    assert.deepEqual(all.slice(0,4),[
      ['The app was updated to version 3',who + ' · 19 December, 08:05'],
      ['Refused · Copy',who + ' · 31 December 2025, 17:30','Not a third one.'],
      ['Paid today','a table · ' + who + ' · 18 December, 09:00'],
      ['Paid today','a chair · ' + who + ' · 18 December, 09:00']
    ]);
    assert.deepEqual(all.slice(-2),[['The app was updated to version 2',who + ' · 18 December'],['The start','Before the first change']]);
    assert.doesNotMatch(await page.locator('body').innerText(),/checkpoint/i);
    await page.setViewportSize({width:420,height:800});
    const times = page.locator('#history time');
    assert.deepEqual(await times.evaluateAll(nodes => nodes.map(node => node.getClientRects().length)),Array(await times.count()).fill(1));
    await fits(page);
    if (name === 'chromium') await audit(page);
  });

  test(name + ' · what can be done again is said in the words of the page',{timeout:60000},async t => {
    const {url} = await start(t,{app:loans,now:today});
    await choose(url,'befriend',{name:'José'});
    const lent = more => ({item:'Drill',kind:'Tool',friend:1,since:'2026-12-01',due:null,note:null,value:0,...more});
    // The same answer as after an update.
    const offers = [lent(),lent({item:'A drill with a very long cable',due:'2027-01-05'}),
      lent({item:'My drill with cable',value:123456789})];
    const prepare = page => page.route('**/api',async route => {
      const response = await answerTo(route), body = await response.json();
      const lend = body.choices?.find(({action}) => action === 'lend');
      if (lend) body.unfinished = offers.map((fields,at) => ({number:at + 1,label:'Lend it',choice:lend.number,fields,fault:true}));
      await route.fulfill({response,json:body});
    });
    const page = await open(t,engine,url,{prepare});
    const line = page.locator('#unfinished');
    assert.equal(await line.locator('p').textContent(),'“Lend it · Drill, Tool, José, 1 December, 0.00” and 2 more didn’t work earlier. Now they do.');
    await line.getByRole('button',{name:'Show'}).click();
    // A day and an amount are there as a whole, or not at all.
    assert.deepEqual(await page.locator('.offer strong').allTextContents(),[
      '“Lend it · Drill, Tool, José, 1 December, 0.00”',
      '“Lend it · A drill with a very long cable, Tool, José…”',
      '“Lend it · My drill with cable, Tool, José, 1 December…”'
    ]);
    const all = await page.locator('.offer p:nth-of-type(2)').allTextContents();
    assert.deepEqual(all.slice(0,2),[
      'What: Drill, Kind: Tool, Who: José, Since: 1 December, Due back: Left empty, Note: Left empty, Worth: 0.00',
      'What: A drill with a very long cable, Kind: Tool, Who: José, Since: 1 December, Due back: 5 January 2027, Note: Left empty, Worth: 0.00'
    ]);
    assert.ok(all[2].endsWith('Worth: 1,234,567.89'),all[2]);
    // Not every language has spaces, and a long text takes no longer.
    const meeting = 'あしたの会議は午後3時に始まりますので、'.repeat(4);
    offers.splice(0,3,lent({item:meeting}),lent({item:'x'.repeat(150000)}),lent({item:'Two seats for Jo on the last tram of 30 June 40512'}));
    await page.reload();
    await line.getByRole('button',{name:'Show'}).click();
    assert.deepEqual(await page.locator('.offer strong').allTextContents(),[
      '“Lend it · ' + meeting.slice(0,49) + '…”','“Lend it · ' + 'x'.repeat(49) + '…”','“Lend it · Two seats for Jo on the last tram of 30 June…”'
    ]);
  });

  test(name + ' · a double click decides once, or twice on a button that stays',{timeout:60000},async t => {
    const {url} = await start(t,{app:calls,now:today});
    for (const what of ['Milk','Bread','Eggs']) await choose(url,'call',{who:null,what,minutes:1});
    const page = await open(t,engine,url);
    const steps = async () => (await view(url)).at;
    const button = (label,detail) => page.getByRole('button',{name:label + ' · ' + detail});
    // Bread moves under the pointer when Milk is done.
    await twice(page,button('Done','Milk'));
    await page.getByRole('heading',{name:'Milk'}).waitFor({state:'detached'});
    assert.equal(await steps(),4);
    await page.getByRole('heading',{name:'Bread'}).waitFor();
    // Every field has a value, so the form could be sent twice.
    await twice(page,page.getByRole('button',{name:'The same again'}));
    await said(metric(page,'Minutes'),'8');
    assert.equal(await steps(),5);
    // The question opens, and no click lands on its answer.
    for (const across of [.1,.5,.9]) {
      await twice(page,page.locator('button.danger').filter({hasText:'Forget every call'}),across);
      const ask = page.locator('.ask');
      await ask.getByText('Forget every call?').waitFor();
      await page.keyboard.press('Escape');
      await ask.waitFor({state:'detached'});
    }
    assert.equal(await steps(),5);
    // The same button is still there after the first one, with a text that counts.
    await twice(page,button('Longer','Eggs, 1 so far'));
    await button('Longer','Eggs, 3 so far').waitFor();
    assert.equal(await steps(),7);
  });

  test(name + ' · a form is empty as soon as it is sent, and full again when that fails',{timeout:60000},async t => {
    const {url} = await start(t,{app:calls,now:today});
    const page = await open(t,engine,url);
    const meet = form(page,'Meet somebody').getByLabel('Name');
    const friend = name => page.getByRole('heading',{name,exact:true});
    // Holds what is sent until they have typed more.
    let go;
    await page.route('**/api',async route => {
      if (route.request().postDataJSON().op !== 'change') return route.continue();
      if (await new Promise(resolve => { go = resolve; })) return route.continue();
      await route.fulfill({status:409,json:{error:'Not now.',code:'refused'}});
    });
    const meanwhile = async (text,works) => {
      go = undefined;
      await page.keyboard.press('Enter');
      assert.equal(await meet.inputValue(),'');
      await page.keyboard.type(text);
      while (!go) await page.waitForTimeout(10);
      go(works);
    };
    await meet.click();
    await page.keyboard.type('Ana');
    await meanwhile('B',true);
    await friend('Ana').waitFor();
    await page.keyboard.type('o');
    await meanwhile('Cl',true);
    await friend('Bo').waitFor();
    await page.keyboard.type('eo');
    await meanwhile('Dirk',true);
    await friend('Cleo').waitFor();
    assert.equal(await page.getByRole('button',{name:/^Gone/}).count(),3);

    // It comes back. What was typed since is another entry, not a part of it.
    await meanwhile('Eva',false);
    await page.getByText('Not now.').waitFor();
    assert.equal(await meet.inputValue(),'Dirk');
    assert.match(await page.locator('#waiting').textContent(),/^Not saved yet: “Eva”/);
    await page.getByRole('button',{name:'Discard'}).click();
    await meet.fill('Dirk Jan');
    assert.equal((await view(url)).at,3);

    // Also when a rule says no, with each field as it was.
    await page.unroute('**/api');
    const call = page.getByRole('form',{name:'Add a call'}).first();
    await call.getByLabel('Who').selectOption({label:'Bo'});
    await call.getByLabel('What').fill('Nothing');
    await call.getByLabel('Minutes').fill('12');
    await page.keyboard.press('Enter');
    await page.getByText('Write what it was about.').waitFor();
    assert.deepEqual(await call.locator('[data-field]').evaluateAll(nodes => nodes.map(node => node.selectedOptions?.[0].text ?? node.value)),['Bo','Nothing','12']);
  });

  test(name + ' · the open tab stays open when the numbers in the names change',{timeout:60000},async t => {
    const {url} = await start(t,{app:calls,now:today});
    const page = await open(t,engine,url);
    await page.getByRole('tab',{name:'Week 32'}).click();
    for (const [i,what] of ['Emma','Ulysses'].entries()) {
      const call = page.getByRole('form',{name:'Add a call'});
      await call.getByLabel('What').fill(what);
      await call.getByLabel('Minutes').fill('3');
      await page.keyboard.press('Enter');
      await page.getByRole('tab',{name:'Week 32 (' + (i + 1) + ')',selected:true}).waitFor();
    }
    assert.deepEqual(await page.getByRole('tab').allTextContents(),['Week 30 (0)','Week 31 (0)','Week 32 (2)']);
  });

  test(name + ' · a fold stays where it is when its first row goes, and goes along with its own row',{timeout:60000},async t => {
    const {url} = await start(t,{app:spent});
    const page = await open(t,engine,url);
    const tab = name => page.getByRole('tab',{name,exact:true}).click();
    const within = (place,what) => place.locator('summary').filter({hasText:new RegExp('^' + what + '$')}).filter({visible:true}).first();
    const line = (name,list = page) => list.locator('.table-row').filter({has:page.getByRole('cell',{name,exact:true})}).filter({visible:true}).first();
    // What is open, with the words of the rows or the panel around it.
    const opened = async (...expected) => {
      const folds = () => page.locator('details[open]:visible').evaluateAll(nodes => nodes.map(node => {
        const words = [node.querySelector('summary').textContent];
        for (let place = node; place = place.parentElement.closest('.table-row,.panel,.row,.search');) {
          words.unshift(place.matches('.search') ? 'Find' : place.querySelector('td,.heading,.text').textContent);
        }
        return words.join(' > ');
      }));
      for (let tries = 0; tries < 40 && String(await folds()) !== String(expected); tries++) await page.waitForTimeout(50);
      assert.deepEqual(await folds(),expected);
    };
    const at = async () => (await view(url)).at;
    // Presses that, and waits until it is there.
    const press = async button => {
      const before = await at();
      await button.click();
      for (let tries = 0; tries < 40 && await at() === before; tries++) await page.waitForTimeout(50);
      assert.equal(await at(),before + 1);
      await page.waitForFunction(() => !document.body.classList.contains('saving'));
    };
    const car = line('Car');
    const moveTo = async (name,category) => {
      await within(line(name,car),'Change').click();
      await opened('Car > Payments','Car > ' + name + ' > Change');
      await line(name,car).getByLabel('Category').selectOption({label:category});
      await press(line(name,car).getByRole('button',{name:'Move'}));
    };
    await within(car,'Payments').click();
    await opened('Car > Payments');
    // The first one goes to another list, also if that one comes earlier on the
    // page, and back again. The last one leaves an open list without anything.
    for (const [name,category] of [['Fuel','Fun'],['Parking','Books']]) {
      await moveTo(name,category);
      await opened('Car > Payments');
      assert.equal(await line(name,car).count(),0);
    }
    const search = page.locator('.search');
    await within(line('Fuel',search),'Change').click();
    await opened('Car > Payments','Find > Fuel > Change');
    await line('Fuel',search).getByLabel('Category').selectOption({label:'Car'});
    await press(line('Fuel',search).getByRole('button',{name:'Move'}));
    await opened('Car > Payments');
    await within(line('Fuel',car),'Change').click();
    await within(line('Fuel',car),'More').click();
    await press(line('Fuel',car).getByRole('button',{name:/^Remove/}));
    await opened('Car > Payments');
    await moveTo('Tyres','Fun');
    await opened('Car > Payments');
    assert.equal(await car.locator('.table').count(),0);

    // A number in the name makes no difference, and neither does a list that
    // wasn't there before.
    for (let i = 0; i < 2; i++) await page.getByRole('button',{name:/^Undo/}).click();
    await tab('Counted');
    const panel = name => page.locator('.panel').filter({has:page.getByRole('heading',{name,exact:true})});
    const next = list => list.getByRole('button',{name:/^Next category/}).first();
    await within(panel('Books'),'Payments \\(1\\)').click();
    await opened('Books > Payments (1)');
    await press(next(panel('Books')));
    await within(panel('Car'),'Payments \\(3\\)').click();
    await opened('Car > Payments (3)');
    await within(panel('Fun'),'Payments \\(1\\)').click();
    await press(next(panel('Car')));
    await opened('Car > Payments (2)','Fun > Payments (2)');
    await press(next(panel('Fun')));
    await opened('Car > Payments (2)','Fun > Payments (1)');

    // Only a number tells these places apart, and then it goes along with its row.
    await tab('In order');
    const own = name => page.locator('.tab:not([hidden]) .row').filter({has:page.getByText(name,{exact:true})});
    await within(own('Parking'),'Edit').click();
    await opened('Parking > Edit');
    await press(own('Parking').getByRole('button',{name:/^Up/}));
    assert.equal((await own('Parking').innerText()).split('\n')[0],'1.');
    await opened('Parking > Edit');
    await press(own('Cinema').getByRole('button',{name:/^Up/}));
    await opened('Parking > Edit');
    // Renamed by somebody else.
    await page.locator('h1.title').click();
    await choose(url,'rename',{name:'Garage'},choice => choice.detail === 'Parking');
    await opened('Garage > Edit');
  });

  test(name + ' · a fold goes along with its row where only a number tells the places apart',async t => {
    const {url} = await start(t,{app:spent});
    const page = await open(t,engine,url);
    await page.getByRole('tab',{name:'In two parts'}).click();
    const own = name => page.locator('.tab:not([hidden]) .row').filter({has:page.getByText(name,{exact:true})});
    const opened = () => page.locator('.tab:not([hidden]) .row:has(details[open])').evaluateAll(rows => rows.map(row => row.querySelector('.text').textContent).join());
    await own('Fuel').locator('summary').click();
    // The first one has a button that is in every row. Then Fuel leaves the panel,
    // and last comes one that has nothing to decide.
    for (const [i,name] of ['Parking','Tyres','Cinema'].entries()) {
      assert.equal(await opened(),'Fuel');
      await own(name).getByRole('button',{name:/^Up/}).click();
      await own('Fuel').getByText(i + 2 + '.',{exact:true}).waitFor();
    }
    assert.equal(await opened(),'Fuel');
  });

  test(name + ' · text about a row that is gone is shown, and so is a row that was picked',{timeout:60000},async t => {
    const {url} = await start(t,{app:calls,now:today});
    for (const friend of ['Ana','Bo','Cleo']) await choose(url,'meet',{name:friend});
    const page = await open(t,engine,url);
    const call = () => page.getByRole('form',{name:'Add a call'});
    const who = () => call().getByLabel('Who');
    const gone = friend => choose(url,'gone',undefined,choice => choice.detail === friend);
    await who().selectOption({label:'Bo'});
    await call().getByLabel('What').fill('Call back');
    await call().getByLabel('Minutes').fill('4');
    await form(page,'Rename Bo').getByLabel('New name').fill('Robert');
    await gone('Bo');
    await page.getByRole('button',{name:'Review changes'}).click();
    await page.locator('#lost').getByText('Robert').waitFor();
    const lost = page.locator('.entry-error').filter({hasText:'“Bo” is no longer in the list. Choose again.'});
    await lost.waitFor();
    assert.equal(await who().getAttribute('aria-invalid'),'true');
    assert.equal(await who().evaluate(node => node.selectedOptions[0].text),'Bo');
    if (name === 'chromium') await audit(page);
    // It is never sent as nobody.
    const at = (await view(url)).at;
    await call().getByRole('button',{name:'Add a call'}).click();
    await page.locator('.entry-error').filter({hasText:'Choose one of the list'}).waitFor();
    assert.equal((await view(url)).at,at);
    await who().selectOption({label:'Ana'});
    await call().getByRole('button',{name:'Add a call'}).click();
    await page.getByRole('heading',{name:'Call back'}).waitFor();
    assert.equal(await page.locator('.badge').filter({hasText:'Nobody'}).count(),0);

    // One person alone, who takes the row away while the form still has it.
    await who().selectOption({label:'Cleo'});
    await form(page,'Rename Cleo').getByLabel('New name').fill('Cleopatra');
    await page.getByRole('button',{name:'Gone · Cleo'}).click();
    await page.locator('#lost').getByText('Cleopatra').waitFor();
    assert.equal(await who().evaluate(node => node.selectedOptions[0].text),'Cleo');
    await page.locator('.entry-error').filter({hasText:'“Cleo” is no longer in the list.'}).waitFor();
  });

  test(name + ' · a few words that have no form any more go with the next thing they save, and more of them stay',{timeout:60000},async t => {
    const {url} = await start(t,{app:rooms});
    const page = await open(t,engine,url);
    const lost = page.locator('#lost');
    const about = words => lost.getByText('You typed “About Anemone: ' + words + '” in a form that is gone.');
    const few = 'The window is stuck, and so is the door.', more = few + '!';
    assert.equal(few.length,40);
    for (const words of [more,few]) {
      await page.getByRole('button',{name:'Clean · Anemone',exact:true}).click();
      await page.locator('summary',{hasText:'Remarks about Anemone'}).click();
      await page.getByLabel('About Anemone').fill(words);
      await page.getByRole('button',{name:/^Undo/}).click();
      await about(words).waitFor();
    }
    // It doesn't go while they only look around or type.
    await page.locator('summary',{hasText:'Remarks about Iris'}).click();
    await page.getByLabel('About Iris').fill('A towel');
    await page.waitForTimeout(300);
    await about(few).waitFor();
    await page.keyboard.press('Enter');
    await about(more).waitFor();
    await page.getByText('Iris: A towel').first().waitFor();
    await page.getByRole('button',{name:'Next month'}).click();
    await page.getByRole('heading',{name:'Month 2'}).waitFor();
    await about(more).waitFor();
    await lost.getByRole('button',{name:'Close message'}).click();
    assert.equal((await lost.textContent()).trim(),'');
  });

  test(name + ' · a wheel scrolls the page and leaves a number alone',{timeout:60000},async t => {
    const {url} = await start(t,{app:calls,now:today});
    for (const friend of ['Ana','Bo','Cleo','Dirk','Els','Finn']) await choose(url,'meet',{name:friend});
    const page = await open(t,engine,url);
    const minutes = page.getByRole('form',{name:'Add a call'}).getByLabel('Minutes');
    await minutes.click();
    await page.keyboard.type('12');
    for (let i = 0; i < 4; i++) {
      await page.mouse.wheel(0,100);
      await page.waitForTimeout(60);
    }
    assert.equal(await minutes.inputValue(),'12');
    await page.waitForFunction(() => scrollY > 100);
  });

  test(name + ' · a press in a list leaves a small screen where it was',{timeout:60000},async t => {
    const {url} = await start(t,{app:calls,now:today});
    for (let i = 1; i < 9; i++) await choose(url,'call',{who:null,what:'Call ' + i,minutes:1});
    const page = await open(t,engine,url,{width:390});
    const longer = page.getByRole('button',{name:/^Longer · Call 8,/});
    await longer.scrollIntoViewIfNeeded();
    const top = () => page.evaluate(() => Math.round(scrollY));
    const before = await top();
    assert.ok(before > 200);
    await longer.click();
    await page.getByRole('button',{name:'Longer · Call 8, 2 so far'}).waitFor();
    await page.waitForTimeout(400);
    assert.ok(Math.abs(await top() - before) < 5,before + ' became ' + await top());
    // The words on a badge and at a bar wrap.
    await page.setViewportSize({width:320,height:800});
    await fits(page);
  });

  test(name + ' · a page with only buttons keeps its large cards and number keys',{timeout:60000},async t => {
    const {url} = await start(t,{app:'examples/frag/counter.shr',now:today});
    const page = await open(t,engine,url);
    const button = page.locator('.panel.interactive button.choice');
    assert.equal(await button.locator('kbd').textContent(),'1');
    assert.equal(await button.getAttribute('aria-keyshortcuts'),'1');
    await page.locator('#brand').click();
    await page.keyboard.press('2');
    await page.keyboard.press('1');
    await said(metric(page,'Sparks'),'1');
    assert.equal((await view(url)).at,1);
  });

  test(name + ' · amounts read as amounts on the page and in a review',{timeout:60000},async t => {
    const {url} = await start(t,{app:fields,now:today});
    await choose(url,'tip',{cents:123450,day:'2026-12-18'});
    const page = await open(t,engine,url + '?as=agent');
    await said(metric(page,'Total'),'1,234.50');
    assert.match(await page.locator('.bar').getAttribute('title'),/^0\.00–1,234\.50/);
    const tip = form(page,'Suggest a tip');
    await tip.getByLabel('Suggested tip').fill('0.5');
    await tip.getByRole('button',{name:'Preview impact'}).click();
    await page.locator('#dialog').getByText('1,235.00').waitFor();
    await page.keyboard.press('Escape');
    await tip.getByRole('button',{name:'Suggest a tip'}).click();
    await page.locator('.step').getByText('Step 02').waitFor();
    await page.goto(url);
    const reviews = page.locator('#reviews');
    await reviews.getByText('1,235.00').waitFor();
    await reviews.getByText('0.50',{exact:true}).waitFor();
    assert.doesNotMatch(await reviews.innerText(),/123500|123450/);
  });

  test(name + ' · the page follows the clock, also after a computer slept',{timeout:60000},async t => {
    const first = await start(t,{app:loans,now:'2026-12-18T23:58'});
    await choose(first.url,'befriend',{name:'Ana'});
    await lend(first.url,'Tent',{due:'2026-12-18'});
    const port = new URL(first.url).port;
    const requests = [];
    const page = await open(t,engine,first.url,{timezoneId:'Asia/Kolkata',prepare:async page => {
      await page.clock.install({time:new Date('2026-12-18T23:58:00+05:30')});
      page.on('request',request => {
        if (request.url() === first.url + '/api') requests.push({headers:request.headers(),body:request.postDataJSON()});
      });
    }});
    await page.getByText('0 days left').waitFor();
    assert.equal(requests[0].headers['x-shrapnel-offset'],'330');
    assert.equal((await view(first.url)).lasts,120);

    // Somebody is in the middle of a form while the day changes.
    await page.getByRole('tab',{name:'Friends'}).click();
    const friend = form(page,'Add a friend').getByLabel('Name');
    await friend.fill('Bo');
    await first.close();
    await start(t,{app:loans,db:first.db,port,now:'2026-12-19T08:00'});
    const label = page.locator('#intro .label');
    assert.equal(await label.textContent(),'Friday, 18 December');
    // Timers stand still in a closed laptop. Only the clock on the wall moves.
    await page.clock.setSystemTime(new Date('2026-12-19T08:00:00+05:30'));
    await page.clock.runFor(8000);
    await page.locator('#refresh').getByText('It’s a new day. Your edits will be kept.').waitFor();
    assert.equal(await label.textContent(),'Friday, 18 December');
    assert.equal(await friend.inputValue(),'Bo');
    if (name === 'chromium') await audit(page);
    await page.getByRole('button',{name:'Show today'}).click();
    await page.waitForFunction(() => document.querySelector('#intro .label').textContent === 'Saturday, 19 December');
    assert.equal(await page.locator('#said').textContent(),'');
    assert.equal(await friend.inputValue(),'Bo');
    assert.equal(await page.getByRole('tab',{selected:true}).textContent(),'Friends');
    await friend.press('Enter');
    await page.getByText('Bo has 0').waitFor();
    assert.match(requests.filter(({body}) => body.op === 'change').at(-1).body.offer,/./);
    await page.getByRole('tab',{name:'Out'}).click();
    await page.getByText('1 day late').waitFor();
  });

  test(name + ' · nothing is saved from yesterday’s page, and the text stays',{timeout:60000},async t => {
    const first = await start(t,{app:fields,now:'2026-12-18T23:58'});
    const page = await open(t,engine,first.url);
    await form(page,'Give a tip').getByLabel('Tip',{exact:true}).fill('7.50');
    await form(page,'Write about 18 December').getByLabel('Diary').fill('Snow at last');
    await first.close();
    const {url} = await start(t,{app:fields,db:first.db,port:new URL(first.url).port,now:'2026-12-19T08:00'});
    // The computer’s own clock did not move, so only the server knows.
    await page.getByRole('button',{name:'Write about 18 December'}).click();
    const note = page.locator('#said');
    await note.getByText('It’s a new day, so this page changed. Nothing was saved yet. What you typed is still here. Take another look first.').waitFor();
    assert.doesNotMatch(await page.locator('body').innerText(),/new evidence/i);
    assert.equal((await view(url)).at,0);
    const write = form(page,'Write about 19 December');
    assert.equal(await write.getByLabel('Diary').inputValue(),'Snow at last');
    const tip = form(page,'Give a tip');
    assert.equal(await tip.getByLabel('Tip',{exact:true}).inputValue(),'7.50');
    // Suggested dates follow the day. Nobody typed those.
    assert.equal(await tip.getByLabel('Tip day').inputValue(),'2026-12-19');
    if (name === 'chromium') await audit(page);
    // It has another day in its name. Nobody reads that at once.
    await page.waitForTimeout(700);
    await write.getByRole('button').click();
    await page.locator('#screen').getByText('Snow at last').waitFor();
    assert.equal(await page.locator('.fact .name').textContent(),'2026-12-19');
    assert.equal(await note.textContent(),'');
    assert.equal(await tip.getByLabel('Tip',{exact:true}).inputValue(),'7.50');
  });

  test(name + ' · a minute that goes by disturbs nobody and needs no second press',{timeout:60000},async t => {
    const app = 'tests/fixtures/pages/tick.shr';
    const first = await start(t,{app,now:'2026-12-18T09:00'});
    const page = await open(t,engine,first.url,{prepare:page => page.clock.install({time:new Date('2026-12-18T09:00:00')})});
    const title = page.locator('h1.title');
    const port = new URL(first.url).port;
    await first.close();
    const second = await start(t,{app,db:first.db,port,now:'2026-12-18T09:01'});
    await page.clock.setSystemTime(new Date('2026-12-18T09:01:05'));
    await page.clock.runFor(8000);
    await page.waitForFunction(() => document.querySelector('h1.title').textContent === 'It is 09:01');

    await page.getByLabel('Note').fill('Tea');
    await second.close();
    await start(t,{app,db:first.db,port,now:'2026-12-18T09:03'});
    await page.clock.setSystemTime(new Date('2026-12-18T09:03:05'));
    await page.clock.runFor(8000);
    assert.equal(await title.textContent(),'It is 09:01');
    assert.equal(await page.locator('#refresh').textContent(),'');
    assert.equal(await page.getByLabel('Note').inputValue(),'Tea');
    await page.getByLabel('Note').press('Enter');
    await page.locator('.fact').getByText('Tea').waitFor();
    assert.equal(await page.locator('.fact .name').textContent(),'09:03');
    assert.equal(await title.textContent(),'It is 09:03');
    await page.getByRole('button',{name:'Clock in'}).click();
    await page.locator('.fact').getByText('In',{exact:true}).waitFor();
  });

  test(name + ' · a button that names the day asks for another look the next morning',{timeout:60000},async t => {
    const app = 'tests/fixtures/pages/tick.shr';
    const first = await start(t,{app,now:'2026-12-18T17:00'});
    const page = await open(t,engine,first.url);
    const port = new URL(first.url).port;
    const move = async (host,now) => { await host.close(); return start(t,{app,db:first.db,port,now}); };
    const out = page.locator('#screen').getByRole('button',{name:/Clock out on/});
    await page.getByLabel('Note').fill('Half a sen');
    const later = await move(first,'2026-12-18T17:12');
    await out.filter({hasText:'Friday'}).click();
    await page.locator('.fact').filter({hasText:'17:12'}).waitFor();
    await move(later,'2026-12-19T08:00');
    await out.filter({hasText:'Friday'}).click();
    await page.locator('#said').getByText('It’s a new day, so this page changed. Nothing was saved yet.').waitFor();
    assert.equal((await view(first.url)).at,1);
    assert.equal(await page.getByLabel('Note').inputValue(),'Half a sen');
    await out.filter({hasText:'Saturday'}).click();
    await page.locator('.fact').filter({hasText:'08:00'}).waitFor();
  });

  test(name + ' · a run in a file keeps the moment it was played',{timeout:60000},async t => {
    const url = pathToFileURL(loansFile()).href;
    const at = moment => ({prepare:page => page.clock.setFixedTime(new Date(moment))});
    const page = await open(t,engine,url,at('2026-12-18T09:00:00'));
    const label = page.locator('#intro .label');
    assert.equal(await label.textContent(),'Friday, 18 December');
    await page.getByRole('tab',{name:'Friends'}).click();
    const friend = form(page,'Add a friend').getByLabel('Name');
    await friend.fill('Ana');
    await page.keyboard.press('Enter');
    await page.getByText('Ana has 0').waitFor();
    await page.keyboard.type('Bo');
    await page.keyboard.press('Enter');
    await page.keyboard.press('Enter');
    await page.getByText('Bo has 0').waitFor();
    await page.getByRole('button',{name:'Feeling lucky'}).click();
    await page.getByText('Ana has 1').waitFor();
    await page.getByRole('tab',{name:'Out'}).click();
    const lucky = await page.locator('.search .heading').textContent();
    const [event] = await Promise.all([page.waitForEvent('download'),(async () => {
      await page.locator('#share').click();
      await page.getByText('Save a playable copy',{exact:true}).click();
    })()]);
    const copy = join(await mkdtemp(join(tmpdir(),'shrapnel-run-')),'loans.html');
    t.after(() => rm(dirname(copy),{recursive:true,force:true}));
    await event.saveAs(copy);

    const later = await open(t,engine,pathToFileURL(copy).href,at('2027-03-02T20:00:00'));
    assert.equal(await later.locator('#intro .label').textContent(),'Friday, 18 December');
    assert.equal(await later.locator('.search .heading').textContent(),lucky);
    await later.getByRole('button',{name:/^Run 01/}).click();
    await later.getByText('New run',{exact:true}).click();
    await later.waitForFunction(() => document.querySelector('#intro .label').textContent === 'Tuesday, 2 March');
  });

  test(name + ' · what they chose in a form that is gone has its name',{timeout:60000},async t => {
    const {url} = await start(t,{app:'tests/fixtures/pages/lend.shr'});
    const page = await open(t,engine,url);
    const entry = form(page,'Lend Drill');
    await entry.getByLabel('Who').selectOption('Bo');
    const box = entry.getByLabel('Box');
    assert.deepEqual(await box.locator('option').allTextContents(),['Choose…','Small','Very Large','Fits in no box']);
    await box.selectOption('Very Large');
    await entry.getByLabel('Until when?').fill('May');
    await choose(url,'lose');
    const note = page.locator('#refresh');
    await note.getByText('Your edits will be kept.').waitFor();
    await note.getByRole('button').click();
    const typed = page.locator('#lost');
    await typed.getByText('You typed “Who: Bo · Box: Very Large · Until when? May” in a form that is gone.').waitFor();

    const other = form(page,'Lend Tent');
    await other.getByLabel('Who').selectOption('Bo');
    await other.getByLabel('Box').selectOption('Fits in no box');
    assert.equal(await other.getByLabel('Box').inputValue(),'Odd');
    await other.getByLabel('Until when?').fill('Soon');
    await other.getByRole('button').click();
    await page.locator('#said').getByText('Box: Fits in no box',{exact:true}).waitFor();

    // They have the time to read it, also after the next press, and take it along.
    await page.evaluate(() => Object.defineProperty(navigator,'clipboard',{value:{writeText:async text => { window.copied = text; }}}));
    await typed.getByRole('button',{name:'Copy'}).click();
    await typed.getByText('Copied').waitFor();
    assert.equal(await page.evaluate(() => window.copied),'Who: Bo\nBox: Very Large\nUntil when? May');
    await page.reload();
    await page.locator('#screen > *').first().waitFor();
    assert.equal(await typed.textContent(),'');
  });

  test(name + ' · a practice room asks the visitor’s clock',{timeout:60000},async t => {
    const page = await open(t,engine,pathToFileURL(join(practiceSite(),'loans/index.html')).href,{prepare:async page => {
      await page.clock.install({time:new Date('2026-12-18T23:59:30')});
    }});
    const label = page.locator('#intro .label');
    assert.equal(await label.textContent(),'Friday, 18 December');
    await page.getByRole('tab',{name:'Friends'}).click();
    await form(page,'Add a friend').getByLabel('Name').fill('Ana');
    await page.keyboard.press('Enter');
    await page.getByText('Ana has 0').waitFor();
    await page.getByRole('button',{name:'Feeling lucky'}).click();
    await page.getByText('Ana has 1').waitFor();
    // The way back is here too.
    await page.getByRole('button',{name:'Undo Feeling lucky'}).click();
    await page.getByText('Ana has 0').waitFor();
    assert.equal(await page.locator('.practice a').textContent(),'Back to site');
    await page.clock.runFor(95000);
    await page.waitForFunction(() => document.querySelector('#intro .label').textContent === 'Saturday, 19 December');
    assert.equal(await page.getByRole('tab',{selected:true}).textContent(),'Friends');
  });
}

test('forced colors show which tab is open and how full a bar is',{timeout:60000},async t => {
  const {url} = await start(t,{app:calls,now:today});
  await choose(url,'again',{minutes:300});
  const page = await open(t,chromium,url,{forcedColors:'active'});
  const colors = selector => page.locator(selector).first().evaluate(node => {
    const {backgroundColor,color,outlineStyle} = getComputedStyle(node);
    return {backgroundColor,color,outlineStyle};
  });
  const [chosen,closed] = [await colors('.tab-name[aria-selected=true]'),await colors('.tab-name[aria-selected=false]')];
  assert.notEqual(chosen.backgroundColor,closed.backgroundColor);
  assert.notEqual(chosen.color,closed.color);
  assert.notEqual((await colors('.fill')).backgroundColor,(await colors('.track')).backgroundColor);
  assert.notEqual((await colors('.track')).outlineStyle,'none');
});
