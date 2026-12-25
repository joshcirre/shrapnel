// What a page notifies somebody of while they look at something else.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {chromium,firefox,webkit} from 'playwright-core';
import {browsers,start} from '../host.mjs';

// No browser shows a real one in a test. This one writes down what it is asked.
const pretend = ({permission}) => {
  window.shown = [];
  window.Notification = class {
    static permission = permission;
    static requestPermission() {
      this.permission = 'granted';
      return Promise.resolve('granted');
    }
    constructor(title, {body}) { window.shown.push([title,body]); }
    close() {}
  };
  let behind = false;
  Object.defineProperty(document,'hidden',{get:() => behind});
  document.hasFocus = () => !behind;
  window.look = away => {
    behind = away;
    document.dispatchEvent(new Event('visibilitychange'));
  };
};

for (const [name,engine] of browsers({chromium,firefox,webkit})) {
  test(name + ' · a page behind others notifies of what is new, and only once',async t => {
    const {url} = await start(t,{app:'tests/fixtures/pages/plants.shr'});
    const browser = await engine.launch();
    t.after(() => browser.close());
    const errors = [];
    const open = async () => {
      // Each has a device of their own.
      const page = await (await browser.newContext()).newPage();
      page.setDefaultTimeout(6000);
      page.on('pageerror',error => errors.push(String(error)));
      await page.addInitScript(pretend,{permission:'default'});
      await page.goto(url);
      await page.getByRole('form',{name:'Add',exact:true}).waitFor();
      return page;
    };
    const [desk,phone] = [await open(),await open()];
    const add = async plant => {
      const form = desk.getByRole('form',{name:'Add',exact:true});
      await form.getByLabel('Name').fill(plant);
      await form.getByLabel('Next').fill('2026-01-01');
      await form.getByRole('button',{name:'Add'}).click();
      await desk.getByText(plant + ', 2026-01-01').waitFor();
    };
    const shown = page => page.evaluate(() => window.shown);
    const titled = title => phone.waitForFunction(title => document.title === title,title);

    // Nobody is asked before they press something, and until then the tab says it.
    const bell = phone.getByRole('button',{name:'Get notifications'});
    await bell.waitFor();
    await phone.evaluate(() => look(true));
    await add('fern');
    await titled('(1) Plants · main');
    assert.deepEqual(await shown(phone),[]);
    await phone.evaluate(() => look(false));
    await titled('Plants · main');
    await phone.getByText('fern, 2026-01-01').waitFor();

    await bell.click();
    await phone.locator('#said').getByText('You’ll get a notification').waitFor();
    assert.equal(await bell.isVisible(),false);
    await phone.evaluate(() => look(true));
    await add('moss');
    await titled('(1) Plants · main');
    assert.deepEqual(await shown(phone),[['Plants','Water the moss.']]);

    // The page they come back to has it, and says nothing again. Nor does a new one.
    await phone.evaluate(() => look(false));
    await phone.getByText('moss, 2026-01-01').waitFor();
    await phone.reload();
    await phone.getByText('moss, 2026-01-01').waitFor();
    assert.deepEqual(await shown(phone),[]);

    // With the page in front of them a line on it is enough.
    await add('ivy');
    await phone.locator('#said').getByText('Water the ivy.').waitFor();
    assert.deepEqual(await shown(phone),[]);
    // Whoever did it sees that it is there.
    assert.equal(await desk.locator('#said').getByText('Water the ivy.').count(),0);
    assert.deepEqual(errors,[]);
  });
}
