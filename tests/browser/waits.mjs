// A fuse on a page: one person starts it, another sees what waits and answers.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {chromium,firefox,webkit} from 'playwright-core';
import {mkdtemp,rm,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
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

for (const [name,engine] of browsers({chromium,firefox,webkit})) {
  test(name + ' · the page says that a model gave no answer that fits',async t => {
    const dir = await mkdtemp(join(tmpdir(),'shrapnel-asks-'));
    t.after(() => rm(dir,{recursive:true,force:true}));
    const app = join(dir,'desk.shr'), answer = join(dir,'answer.mjs');
    await writeFile(app,`app Desk

table tickets { id: Int, title: Text, owner: Text = "" }
struct Pick { name: Text }
signal Ask.suggest(title: Text) -> Pick
wire Ask.suggest = model "Pick a teammate."

pub(web) spark add(title: Text) needs tickets.write:
    tickets.insert(title: title)

pub(web) fuse assign(ticket: Int) needs tickets.write, Ask.suggest:
    pick <- Ask.suggest(tickets.get(ticket).title)
    require pick.name != "" else "Name somebody."
    tickets.update(ticket, owner: pick.name)

page "Desk":
    for ticket in tickets:
        text "{ticket.title}: {ticket.owner}"
        button "Find" -> assign(ticket.id)
    form "Add" -> add:
        field title "Title"
`);
    await writeFile(answer,'console.log(JSON.stringify({name:""}))');
    const {url} = await start(t,{app,extra:['--answer',`"${process.execPath}" "${answer}"`]});
    const browser = await engine.launch();
    t.after(() => browser.close());
    const page = await browser.newPage();
    page.setDefaultTimeout(9000);
    const errors = [];
    page.on('pageerror',error => errors.push(String(error)));
    await page.goto(url);
    const field = page.getByLabel('Title');
    await field.fill('Fix login');
    await page.getByRole('button',{name:'Add'}).click();
    await page.getByRole('button',{name:'Find'}).click();
    // It comes without a step, also while they type something else.
    await field.fill('Another one');
    const notice = page.locator('#unanswered');
    await notice.getByText('An answer to “Assign · Fix login” didn’t fit: Name somebody. It tries again by itself.').waitFor();
    assert.equal(await field.inputValue(),'Another one');
    await notice.getByRole('button',{name:'Close'}).click();
    await notice.getByText('Name somebody.').waitFor({state:'detached'});
    assert.deepEqual(errors,[]);
  });
}
