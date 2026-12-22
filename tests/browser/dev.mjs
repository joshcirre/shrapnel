// The workspace page of `frag dev`, driven with the values its forms take.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {mkdtemp,rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {chromium,firefox,webkit} from 'playwright-core';
import {bin,browsers,root} from '../host.mjs';

async function dev(t, app) {
  const directory = await mkdtemp(join(tmpdir(),'shrapnel-dev-'));
  const child = spawn(bin,['--app',app,'--db',join(directory,'dev.sqlite'),'dev','--port','0'],
    {cwd:root,stdio:['ignore','ignore','pipe']});
  t.after(async () => {
    if (child.exitCode === null && child.kill()) await once(child,'exit');
    await rm(directory,{recursive:true,force:true});
  });
  const [log] = await once(child.stderr,'data');
  return log.toString().match(/http:\/\/127\.0\.0\.1:\d+/)[0];
}

for (const [name,engine] of browsers({chromium,firefox,webkit})) {
  test(name + ' · the dev page takes dates, amounts and empty values, and says when a row is deleted',{timeout:40000},async t => {
    const url = await dev(t,'tests/fixtures/pages/costs.shr');
    const browser = await engine.launch();
    t.after(() => browser.close());
    const page = await browser.newPage({viewport:{width:1000,height:900}});
    page.setDefaultTimeout(6000);
    const errors = [];
    page.on('pageerror',error => errors.push(String(error)));
    await page.goto(url);
    await page.getByText('Paid · Empty').first().waitFor();
    assert.doesNotMatch(await page.locator('#content').innerText(),/null/);

    await page.getByRole('button',{name:'+ Add'}).click();
    const field = label => page.locator('dialog').getByLabel(new RegExp('^' + label));
    const says = label => field(label).evaluate(input => input.validationMessage);
    assert.deepEqual(await Promise.all(['Day','Paid','At','Seen','Cents'].map(label => field(label).getAttribute('type'))),
      ['date','date','time','datetime-local','text']);
    await field('What').fill('Dinner');
    await field('Cents').fill('12.500');
    const preview = part => page.locator(part).getByRole('button',{name:'Preview changes'}).click();
    await preview('dialog');
    assert.match(await says('Cents'),/It isn’t clear which amount this is\. Write it as 1234\.50 or 1,234\.50/);
    await field('Cents').fill('1,234.5');
    assert.match(await says('Day'),/Enter a date/);
    assert.equal(await says('Paid'),'');
    await field('Day').fill('2026-08-01');
    await field('At').fill('19:30');
    await preview('dialog');
    await page.getByRole('heading',{name:'Add on main'}).waitFor();
    const changes = await page.locator('dialog .field').allTextContents();
    assert.ok(changes.includes('Cents→123450'),changes.join(' | '));
    assert.ok(changes.includes('Day→2026-08-01'),changes.join(' | '));
    assert.ok(changes.includes('Paid→Empty'),changes.join(' | '));
    // They see a mistake there, and go back to what they typed.
    await page.locator('dialog').getByRole('button',{name:'Back'}).click();
    assert.equal(await field('Day').inputValue(),'2026-08-01');
    await preview('dialog');
    await page.getByRole('heading',{name:'Add on main'}).waitFor();
    await page.keyboard.press('Escape');
    assert.equal(await field('What').inputValue(),'Dinner');
    await preview('dialog');
    await page.getByRole('button',{name:'Save to main'}).click();
    await page.locator('#detail').getByRole('heading',{name:'Dinner'}).waitFor();

    await page.locator('#detail').getByLabel('Paid').fill('2026-08-02');
    await preview('#detail');
    await page.getByRole('button',{name:'Save to main'}).click();
    await page.locator('#detail').getByText('Paid · 2026-08-02').waitFor();

    await page.locator('#detail').getByLabel('Action').selectOption('remove');
    await preview('#detail');
    await page.locator('dialog').getByText('Deleted',{exact:true}).waitFor();
    await page.locator('dialog del').getByText('Dinner').waitFor();
    if (process.env.SHOTS) await page.screenshot({path:join(process.env.SHOTS,'dev-deleted-' + name + '.png')});
    await page.getByRole('button',{name:'Save to main'}).click();
    await page.locator('#detail').getByRole('heading',{name:'Lunch'}).waitFor();
    assert.equal(await page.locator('.row').count(),2);
    await page.getByRole('button',{name:'History'}).click();
    await page.locator('summary').first().click();
    await page.locator('#content').getByText('Deleted',{exact:true}).first().waitFor();
    assert.deepEqual(errors,[]);
  });
}
