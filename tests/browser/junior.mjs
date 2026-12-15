import {test} from 'node:test';
import assert from 'node:assert/strict';
import {spawn, execFileSync} from 'node:child_process';
import {once} from 'node:events';
import {mkdtemp,rm} from 'node:fs/promises';
import {createServer} from 'node:http';
import {join} from 'node:path';
import {tmpdir} from 'node:os';
import {chromium, firefox, webkit} from 'playwright-core';
import axe from 'axe-core';
import {bin,root} from '../host.mjs';

async function desk(t) {
  const dir = await mkdtemp(join(tmpdir(),'junior-review-'));
  const db = join(dir,'desk.sqlite');
  const history = [];
  const replies = [{intent:'Question',source:'Trace'},null,
    {needs_deployment:true,needs_ownership:false,needs_timing:false},
    {answerable:true,metric:'latency <script>bad()</script>',baseline:'BeforeRelease'}];
  const model = createServer(async (req,res)=>{
    let body = '';
    for await (const chunk of req) body += chunk;
    history.push(JSON.parse(body).messages);
    const value = replies.shift();
    if (!value) {
      res.writeHead(503).end();
      return;
    }
    res.writeHead(200,{'Content-Type':'application/json'});
    res.end(JSON.stringify({choices:[{finish_reason:'stop',message:{content:JSON.stringify(value)}}]}));
  });
  model.listen(0,'127.0.0.1');
  await once(model,'listening');
  const command = spawn('./junior',['dev','--listen','0','--db',db,'--port',String(model.address().port)],{
    cwd:root,env:{...process.env,SHRAPNEL_BIN:bin}
  });
  const closed = once(command,'close');
  t.after(async()=>{
    command.kill();
    await closed;
    model.closeAllConnections();
    model.close();
    await rm(dir,{recursive:true,force:true});
  });
  let log='';
  const origin=await new Promise((resolve,reject)=>{
    command.stderr.on('data',chunk=>{
      log+=chunk;
      const match=log.match(/http:\/\/127\.0\.0\.1:\d+/);
      if(match)resolve(match[0]);
    });
    command.once('close',()=>reject(new Error(log)));
    command.once('error',reject);
  });
  return {origin,history,run:()=>JSON.parse(execFileSync(bin,['--app',db,'runs','1']))};
}

for (const engine of (process.env.BROWSERS || 'chromium,firefox,webkit').split(',')) {
  test(engine+' · a failed lookup resumes from the review desk and the model cannot approve', {timeout:35000}, async t=>{
    const {origin,history,run}=await desk(t);
    const browser=await ({chromium,firefox,webkit})[engine].launch();
    t.after(()=>browser.close());
    const page=await browser.newPage({viewport:{width:390,height:850}});
    page.setDefaultTimeout(7000);
    await page.addInitScript({content:axe.source});
    const errors=[];
    page.on('pageerror',e=>errors.push(e.message));
    const click=name=>page.getByRole('button',{name,exact:true}).first().click();
    await page.goto(origin);
    const question=page.getByLabel('What should Junior investigate?');
    assert.match(await question.inputValue(),/deployment/);
    await page.getByRole('button',{name:/CSV export 811/}).click();
    assert.match(await question.inputValue(),/team owns the queue/);
    await page.getByRole('button',{name:/Checkout timed out/}).click();
    assert.match(await question.inputValue(),/deployment/);
    await question.fill('What was slow, and what was deployed?');
    await click('Preview request');
    assert.equal(history.length,0);
    await click('Ask local model');
    await page.getByText(/Model unavailable/).first().waitFor();
    assert.equal(run().wait.step,2);
    assert.equal(history.length,2);
    await page.reload();
    await click('Runs (1)');
    await click('Ask local model');
    await page.getByRole('button',{name:'Approve',exact:true}).waitFor();
    assert.deepEqual(history[1],history[2]);
    assert.equal(history.length,4);
    const pending=run();
    assert.equal(pending.wait.provider,'approval');
    assert.match(pending.wait.args.body,/4810 ms/);
    assert.match(pending.wait.args.body,/identity v91/);
    assert.match(await page.locator('#content').innerText(),/<script>bad\(\)<\/script>/);
    assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);
    const issues=await page.evaluate(async ()=>(await window.axe.run(document,{
      runOnly:{type:'tag',values:['wcag2a','wcag2aa','wcag21a','wcag21aa']}
    })).violations.map(v=>v.id));
    assert.deepEqual(issues,[]);
    const stale = await page.request.post(origin+'/api',{
      headers:{'X-Shrapnel':'local'},data:{op:'drive',id:1,step:4}
    });
    assert.equal(stale.status(),400);
    assert.deepEqual(run(),pending);
    await click('Approve');
    await page.getByText(/finished at checkpoint/).first().waitFor();
    assert.deepEqual(run().entry.effects[0],{effect:'Chat.post',args:pending.wait.args,preview:true});
    await click('Verify replay');
    await page.getByText('Replay verified',{exact:true}).waitFor();
    assert.equal(history.length,4);
    assert.deepEqual(errors,[]);
  });
}
