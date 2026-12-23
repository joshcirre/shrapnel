// `frag look` tells and draws what the page shows. It takes its pictures with a
// browser in the family of Chrome, so there is one here too.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync,spawn,spawnSync} from 'node:child_process';
import {once} from 'node:events';
import {existsSync,readFileSync,readdirSync} from 'node:fs';
import {mkdir,mkdtemp,rm,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {chromium} from 'playwright-core';
import {bin,browsers,root,start} from '../host.mjs';

const now = '2026-12-18T09:00';
const pages = 'tests/fixtures/pages/';
const env = {...process.env,SHRAPNEL_NOW:now,SHRAPNEL_BROWSER:chromium.executablePath()};

async function folder(t) {
  const dir = await mkdtemp(join(tmpdir(),'frag-looks-'));
  t.after(() => rm(dir,{recursive:true,force:true}));
  return dir;
}
function look(...args) {
  const {status,stdout,stderr} = spawnSync(bin,['look',...args],{cwd:root,env,encoding:'utf8'});
  assert.equal(status,0,stdout + stderr);
  return stdout;
}
// The words of the page in their order, without the names of buttons and fields.
function told(parts) {
  const words = [];
  for (const {kind,text,name,open,rows = [],tabs = [],parts:inside = []} of parts) {
    if (['title','heading','text','label','badge'].includes(kind)) words.push(text);
    if (kind === 'details') words.push(name);
    for (const {cells,parts:tools = []} of rows) words.push(...cells,...told(tools));
    for (const {open,parts:inside = []} of tabs) if (open) words.push(...told(inside));
    if (kind !== 'details' || open) words.push(...told(inside));
  }
  return words.map(text => text.replace(/\s+/g,' ').trim()).filter(Boolean);
}
const drawn = page => page.evaluate(() => {
  const parts = document.querySelectorAll(':is(#intro,#screen) :is(.title,.heading,.text,.label,.badge,summary,td[data-name])');
  return [...parts].filter(part => part.checkVisibility()).map(part => part.textContent.replace(/\s+/g,' ').trim()).filter(Boolean);
});
const size = file => [16,20].map(at => readFileSync(file).readUInt32BE(at));

for (const [name,engine] of browsers({chromium})) {
  const open = async (t, url) => {
    const browser = await engine.launch();
    t.after(() => browser.close());
    const page = await browser.newPage({viewport:{width:1100,height:800}});
    page.setDefaultTimeout(6000);
    await page.goto(url);
    await page.locator('#screen > *').first().waitFor();
    return page;
  };

  test(name + ' · the text has every word of the page, in its order',{timeout:60000},async t => {
    const apps = readdirSync(join(root,pages)).filter(file => file.endsWith('.shr'));
    let words = 0;
    for (const app of apps) {
      const {url,close} = await start(t,{app:pages + app,now});
      const page = await open(t,url);
      const {page:parts} = JSON.parse(look(pages + app,'--json','--all'));
      const expected = await drawn(page);
      assert.deepEqual(told(parts),expected,app);
      words += expected.length;
      await page.context().browser().close();
      await close();
    }
    assert.ok(apps.length > 20 && words > 200,words + ' words of ' + apps.length);
  });

  test(name + ' · a search leaves the same things and opens the same folds',{timeout:60000},async t => {
    const dir = await folder(t);
    const guests = join(dir,'guests.sqlite');
    const some = [['Ada O’Brien','06-12345678'],['Bo O\'Neill','06 12345678'],['Cas','(0294) 911 889'],['Ivo','+31 (0)6 22334455'],['Lou','Room 12 (2027-01-30)'],['José','Room (2031) 9'],['Łódź','1,250 kg']];
    look(pages + 'guests.shr',...some.flatMap(([name,phone]) => [`fill Book > Name: ${name}`,`fill Phone: ${phone}`,'press Book']),'--keep',guests);
    const boxes = join(dir,'boxes.sqlite');
    look(pages + 'archive.shr','press Give away: Trunk','--keep',boxes);
    for (const [db,label,typed] of [
      [guests,'Find a booking',['0612345678','06-12345678','06.12.34.56.78','12345','9491','0294911889','cas 94911','o\'neill','JOSE','lodz','1250','1234.50','€ 1,234.50','1234,50','2027-01-30','20270130','12 2027-01-30','9 2031','paid','cancel','(0294) 911-889','0622334455','ada nobody']],
      [boxes,'Find a box',['lamp','lamps','lamp chair','letters','2025','tin','box','inside','give','2026 blue','kept from','button']]
    ]) {
      const {url,close} = await start(t,{db,restart:true,now});
      const page = await open(t,url);
      const find = page.getByRole('searchbox',{name:label});
      for (const text of typed) {
        await find.fill('');
        await find.fill(text);
        const {page:parts} = JSON.parse(look(db,'--json','--all','find ' + text));
        assert.deepEqual(told(parts),await drawn(page),text);
        const {found,of} = parts.find(part => part.kind === 'search');
        const status = await page.locator('.search > [role=status]').textContent();
        assert.equal(status,found ? `${found} of ${of} shown` : `Nothing matches “${text}”.`);
      }
      await page.context().browser().close();
      await close();
    }
  });

  test(name + ' · a picture has the page as the steps left it',{timeout:60000},async t => {
    const dir = await folder(t);
    const file = name => join(dir,name + '.png');
    const app = pages + 'archive.shr';
    const steps = ['fill Add a box > Name: Box','fill What is in it: Lamps','press Add a box','open Kept','picture ' + file('kept'),
      'open Inside Box','picture ' + file('unfolded'),'find nothing','picture ' + file('searched'),'find',
      'picture ' + file('again'),'open Add','picture ' + file('add'),'fill Add a box > Name: Lid','picture ' + file('typed')];
    const said = look(app,...steps,'--picture',file('last'));
    const names = ['kept','unfolded','searched','add','typed'];
    const images = names.map(name => readFileSync(file(name)));
    for (const [i,image] of images.entries()) {
      assert.equal(size(file(names[i]))[0],820);
      assert.ok(images.slice(i + 1).every(other => !other.equals(image)),names[i]);
    }
    // The same page gives the same picture.
    assert.ok(readFileSync(file('again')).equals(images[1]));
    assert.ok(readFileSync(file('last')).equals(images[4]));
    const [width,height] = size(file('last'));
    assert.ok(said.endsWith(`Picture ${file('last')}, ${width} by ${height} pixels\n`),said);

    look(app,...steps.slice(0,3),'--width','phone','--picture',file('phone'));
    assert.equal(size(file('phone'))[0],390);
    const paper = look(pages + 'invoices.shr','press Print 2026-005','--print','--picture',file('paper'));
    assert.equal(size(file('paper'))[0],794);
    assert.match(paper,/^\[Print 2026-005\] puts its part of the page on paper\./);
  });

  test(name + ' · each of two prints with one name has its own picture',{timeout:60000},async t => {
    const dir = await folder(t);
    const app = join(dir,'app.shr');
    await writeFile(app,`app Lists

page "Lists":
    for who in ["Ana", "Bo"]:
        panel:
            heading who
            print "Print the list":
                text "For {who}"
`);
    const paper = (...steps) => {
      const file = join(dir,'paper.png');
      const said = look(app,...steps,'--print','--picture',file);
      return [said.split('\n')[0],readFileSync(file)];
    };
    const [[,first],[ana,ofAna],[bo,ofBo]] = [paper(),paper('press Ana > Print'),paper('press Bo > Print')];
    assert.ok(ofAna.equals(first) && !ofBo.equals(first));
    assert.match(ana,/^\[Print the list: Ana\] /);
    assert.match(bo,/^\[Print the list: Bo\] /);

    const {status,stdout} = spawnSync(bin,['look',app,'--picture',join(dir,'gone','x.png')],{cwd:root,env,encoding:'utf8'});
    assert.equal(status,1);
    assert.match(stdout,/\n- Ana\n/);
    assert.match(stdout,/\nNo picture .*x\.png\. Cannot write it: /);
  });

  test(name + ' · a picture of a long page stops where it can still be read',{timeout:60000},async t => {
    const dir = await folder(t);
    const file = join(dir,'long.png');
    const many = Array.from({length:60},(_,i) => [`fill Book > Name: Guest ${i}`,`fill Phone: ${i}`,'press Book']).flat();
    const said = look(pages + 'guests.shr',...many,'--picture',file);
    assert.deepEqual(size(file),[820,2400]);
    assert.match(said,/Picture .*, 820 by 2400 pixels\. That is the top of the page, which is \d{4,} long\. Another tab, or `find`, makes it shorter\n$/);
  });

  test(name + ' · nothing stays behind, also when it is killed',{timeout:60000,skip:process.platform === 'win32'},async t => {
    const dir = await folder(t);
    const own = join(dir,'own');
    await mkdir(own);
    const mine = {cwd:root,env:{...env,TMPDIR:own}};
    const args = ['look',pages + 'guests.shr','--picture',join(dir,'guests.png')];
    const browsersOf = () => execFileSync('ps',['axww','-o','command'],{encoding:'utf8',maxBuffer:1e8}).split('\n').filter(line => line.includes(own));
    const until = async (ready, what) => {
      for (const end = Date.now() + 10000; !ready();) {
        assert.ok(Date.now() < end,what);
        await new Promise(done => setTimeout(done,10));
      }
    };
    assert.equal(spawnSync(bin,args,mine).status,0);
    assert.ok(existsSync(join(dir,'guests.png')));
    assert.deepEqual([readdirSync(own),browsersOf()],[[],[]]);
    for (const signal of ['SIGKILL','SIGINT']) {
      const child = spawn(bin,args,{...mine,stdio:'ignore'});
      const gone = once(child,'exit');
      await until(() => readdirSync(own).some(name => existsSync(join(own,name,'DevToolsActivePort'))),'It starts no browser.');
      assert.ok(browsersOf().length > 0);
      child.kill(signal);
      await gone;
      await until(() => !readdirSync(own).length && !browsersOf().length,'Something is left after ' + signal);
    }
  });
}
