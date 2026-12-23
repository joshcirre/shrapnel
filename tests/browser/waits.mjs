// A fuse on a page: one person starts it, another sees what waits and answers.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {chromium,firefox,webkit} from 'playwright-core';
import {browsers,start} from '../host.mjs';

for (const [name,engine] of browsers({chromium,firefox,webkit})) {
  test(name + ' · a request waits on the page until someone else answers it',async t => {
    const {url} = await start(t,{app:'tests/fixtures/pages/assign.shr'});
    const browser = await engine.launch();
    t.after(() => browser.close());
    const errors = [];
    const [asks,answers] = await Promise.all(['teammate','lead'].map(async who => {
      const page = await browser.newPage();
      page.setDefaultTimeout(6000);
      page.on('pageerror',error => errors.push(String(error)));
      await page.goto(url + '?as=' + who);
      await page.getByText('0 to approve').waitFor();
      return page;
    }));
    const add = asks.getByRole('form',{name:'Add',exact:true});
    await add.getByLabel('Title').fill('Fix login');
    await add.getByRole('button',{name:'Add'}).click();
    await asks.getByText('Fix login: nobody yet').waitFor();
    const assign = async who => {
      const form = asks.getByRole('form',{name:'Assign Fix login',exact:true});
      await form.getByLabel('Who').fill(who);
      await form.getByRole('button').click();
    };

    // It shows up on the other screen by itself, and nothing has changed yet.
    await assign('Maya');
    await answers.getByText('Give Fix login to Maya?').waitFor();
    await answers.getByText('Fix login: nobody yet').waitFor();
    await answers.reload();
    await answers.getByRole('button',{name:'No',exact:true}).click();
    await asks.getByText('0 to approve').waitFor();
    await asks.getByText('Fix login: nobody yet').waitFor();

    await assign('Noor');
    await answers.getByText('Give Fix login to Noor?').waitFor();
    await answers.getByRole('button',{name:'Yes',exact:true}).click();
    await asks.getByText('Fix login: Noor').waitFor();
    await asks.getByText('0 to approve').waitFor();
    assert.deepEqual(errors,[]);
  });
}
