// Compare the actual distributable against the native agent interface.
import {playerFile} from './web-fixtures.mjs';
import {test} from 'node:test';
import {readFileSync, mkdtempSync, rmSync, writeFileSync} from 'node:fs';
import {execFileSync} from 'node:child_process';
import assert from 'node:assert/strict';
import {resolve} from 'node:path';
import {tmpdir} from 'node:os';

const page = readFileSync(playerFile(), 'utf8');
const extract = id => page.split('id="' + id + '">')[1].split('</script>')[0];
const manifest = JSON.parse(extract('manifest'));
const bytes = Buffer.from(extract('runtime'),'base64');
const module = new WebAssembly.Module(bytes);
const runtime = new WebAssembly.Instance(module,{}).exports;

function call(op, request) {
  const data = Buffer.from(JSON.stringify(request));
  const ptr = runtime.input(data.byteLength);
  assert.ok(ptr);
  new Uint8Array(runtime.memory.buffer, ptr, data.byteLength).set(data);
  const len = runtime.invoke(op);
  return JSON.parse(Buffer.from(runtime.memory.buffer,runtime.output(),len).toString('utf8'));
}

test('the single-file delivery uses an import-free interpreter and carries no local paths', () => {
  assert.deepEqual(WebAssembly.Module.imports(module), []);
  assert.equal(bytes.includes('/Users/'), false);
  assert.equal(bytes.includes('/home/'), false);
  assert.equal(page.includes(resolve('.')), false);
  assert.deepEqual(manifest.apps.map(app => app.workspace), ['Checkout','Handoff','Impact']);
  assert.equal(JSON.parse(extract('start')),null);
});

test('the example printed in the screen guide builds and replays outside Fire Drill', t => {
  const guide = readFileSync('docs/screens.md','utf8');
  const fenced = kind => guide.split('```' + kind + '\n')[1].split('\n```')[0];
  const dir = mkdtempSync(resolve(tmpdir(),'shrapnel-counter-'));
  t.after(() => rmSync(dir,{recursive:true,force:true}));
  const app = resolve(dir,'counter.shr');
  const build = (...args) => JSON.parse(execFileSync('target/debug/frag',['--app',app,...args]));
  writeFileSync(app,fenced('shrapnel'));
  writeFileSync(resolve(dir,'counter.seed.json'),fenced('json'));
  assert.deepEqual(build('check','--json').verified_examples,['Two clicks']);
  const final = build('play','--brief','1','1');
  assert.deepEqual(final.metrics,{Count:2});
  assert.deepEqual(final.origins,{Count:1});
  // Template data is embedded as JSON. It must never introduce a script tag.
  writeFileSync(app,fenced('shrapnel').replace('Count to two','</script><script>untrusted</script>'));
  const wasm = resolve(dir,'player.wasm');
  const out = resolve(dir,'counter.html');
  writeFileSync(wasm,bytes);
  build('pack','--wasm',wasm,'--out',out);
  assert.equal(readFileSync(out,'utf8').includes('<script>untrusted'),false);
});

for (const app of manifest.apps) {
  test(app.workspace + ' · browser and native agent agree at every checkpoint', () => {
    const first = call(0, {source:app.source, seed:app.seed});
    const script = 'tests/fixtures/fire-drill/'+app.workspace.toLowerCase()+'.shr';
    let endings = 0;
    function visit(frame) {
      assert.equal(frame.error,undefined);
      const steps = frame.run.steps;
      assert.ok(steps.length <= 4);
      const args = steps.map(x => x.action + (x.args ? '=' + JSON.stringify(x.args) : ''));
      const cli = execFileSync('target/debug/frag',['--app',script,'play','--agent', ...args]);
      assert.deepEqual(frame,JSON.parse(cli.toString()));
      assert.deepEqual(first,call(1,{run:frame.run,at:0}));
      if (frame.choices.length === 0) endings++;
      for (const [index, choice] of frame.choices.entries()) {
        if (!choice.fields) {
          visit(call(1,{run:frame.run,choose:[choice.decision]}));
          continue;
        }
        // Open-ended input has no finite set of endings. Exercise each branch
        // at the boundaries of the useful window and across both count errors.
        const submit = fields => call(1,{run:frame.run,picks:[index+1],fields});
        const values = {accounts:2,minutes:10,message:'Two accounts.\nChecking again soon.'};
        assert.match(submit({...values,id:123}).error,/not an editable field/);
        assert.equal(submit({...values,minutes:1.5}).field,'minutes');
        assert.equal(submit({...values,message:'  '}).field,'message');
        assert.match(submit({...values,minutes:0}).error,/between 1 and 60/);
        for (const minutes of [1,4,5,10,15,16,60]) {
          for (const accounts of [0,2,500]) {
            const result = submit({...values,minutes,accounts});
            assert.equal(result.metrics['Count error'],Math.abs(2-accounts));
            assert.equal(result.metrics['Missed window'],Number(minutes < 5 || minutes > 15));
            assert.equal(result.metrics['Skipped grouping'],Number(!frame.run.steps[0].args.group));
            visit(result);
          }
        }
      }
    }
    visit(first);
    assert.equal(endings,{Checkout:28,Handoff:36,Impact:42}[app.workspace]);
    for (const run of Object.values(app.runs)) {
      const debrief = call(1,{run});
      assert.equal(debrief.choices.length,0);
      assert.ok(Object.keys(debrief.metrics).length);
    }
    assert.match(call(1,{run:{...first.run,fingerprint:"wrong"}}).error,/different workspace/);
    assert.match(call(1,{run:{...first.run,metrics:{}}}).error,/unknown field/);
    assert.match(call(1,{choose:[{action:'absent'}]}).error,/not offered/);
    assert.deepEqual(call(1,{}),first);
  });
}

test('a step in a browser says what it says on the command line', () => {
  const app = 'tests/fixtures/repairs/talk.shr';
  call(0,{source:readFileSync(app,'utf8'),seed:'{}'});
  const names = ['Ana','Bo'].map(name => ({name}));
  const first = call(2,{picks:[1],submissions:names.slice(0,1)});
  assert.deepEqual(first.said,['Hello Ana.','Ana']);
  const next = call(2,{run:first.run,picks:[1],submissions:names.slice(1)});
  assert.deepEqual(next.said,['Hello Ana.','Hello Bo.','Bo']);
  const native = JSON.parse(execFileSync('target/debug/frag',
    ['--app',app,'play','--agent','--brief',...names.map(name => '1='+JSON.stringify(name))]));
  assert.deepEqual(next,native);
  assert.ok(!('said' in call(2,{})));
  // What it said is not in the steps that somebody saves.
  assert.ok(!JSON.stringify(next.run).includes('Hello'));
});

test('typed forms and selected evidence survive a WebAssembly round trip', () => {
  const app = 'src/templates/inbox.shr';
  const code = readFileSync(app,'utf8');
  const seed = readFileSync('src/templates/inbox.seed.json','utf8');
  const human = call(0,{source:code,seed});
  const agent = call(2,{});
  assert.equal(human.facts,undefined);
  assert.deepEqual(agent.facts.Ticket.map(t=>t.number),[42,43]);
  assert.deepEqual(agent.choices[0].fields,human.choices[0].fields);
  assert.equal(agent.choices[0].fields[1].default,false);
  const answer = {team:'Payments',urgent:false};
  for (const op of [1,2]) {
    const submit = fields => call(op,{picks:[1],fields});
    assert.equal(submit({urgent:false}).field,'team');
    assert.equal(submit({...answer,team:'Other'}).field,'team');
    assert.equal(submit({...answer,urgent:'false'}).field,'urgent');
    assert.match(submit({...answer,id:43}).error,/not an editable/);
    const assigned = submit(answer);
    assert.equal(assigned.run.steps[0].args.urgent,false);
    assert.equal(assigned.metrics.Assigned,1);
    const end = call(op,{run:assigned.run,picks:[1],fields:{team:'Identity',urgent:true}});
    assert.deepEqual(end.metrics,{Assigned:2,Urgent:1});
    assert.deepEqual(end,call(op,{run:end.run}));
    const submissions = [answer,{team:'Identity',urgent:true}];
    assert.deepEqual(end,call(op,{picks:[1,1],submissions}));
    assert.match(call(op,{picks:[1],submissions}).error,/one submission/);
    assert.match(call(op,{picks:[1,1],submissions,fields:answer}).error,/one submission/);
    assert.deepEqual(end.run,JSON.parse(execFileSync('target/debug/frag',
      ['--app',app,'play','--agent','1='+JSON.stringify(answer),'1={"team":"Identity","urgent":true}'])).run);
  }
});

test('an amount in a file reads as one in a field, in a browser and on the command line', t => {
  const source = readFileSync('src/player/fields.js','utf8');
  const {readAmount} = new Function('CSS','window',source + '\nreturn {readAmount};')({supports:() => true},{});
  const signs = ['','-','+','−'];
  const starts = ['','0','5','12','012','123','1234','1,234','1.234','1 234','1\u202f234','1234 567','1,23','12,34,567','1,234,567','1.234.567',
    '1 234 567','1.234,567','1,234.567','1 234,567','１２','x','9007199254740','9007199254741',
    // Rust and JavaScript don't take the same letters for a space.
    '\ufeff12','\ufeff 1\ufeff234','\u008512','1\u0085234'];
  const ends = ['','.',',',...['0','5','50','005','500','5000','50 ','5,0','5.0'].flatMap(rest => ['.' + rest,',' + rest])];
  const texts = signs.flatMap(sign => starts.flatMap(start => ends.map(end => sign + start + end)));
  // All that somebody can write with these in at most five letters.
  let short = [''];
  for (let length = 0; length < 5; length++) {
    short = short.flatMap(text => [...'10,.- '].map(letter => text + letter));
    texts.push(...short);
  }
  texts.push('12\ufeff','12\u0085','12\ufeff-');
  // Only a file has its sign at the end.
  const field = (text,digits) => {
    const [,size,sign] = /^(.*\S)([-+−])$/.exec(text.trim()) || [];
    try { return String(readAmount(sign ? sign + size : text,digits)); } catch { return 'none'; }
  };
  const dir = mkdtempSync(resolve(tmpdir(),'shrapnel-amounts-'));
  t.after(() => rmSync(dir,{recursive:true,force:true}));
  const app = resolve(dir,'amounts.shr');
  const file = '\ufeffDate;Name\r\n31-7-2026;"Café ""De; Kroon"""\n\n1-8-2026;"Kees\r12"\r9-8-2026;"Jo\n';
  const seed = JSON.stringify({files:[{id:1,text:file}],typed:texts.map((text,at) => ({id:at + 1,text}))});
  writeFileSync(resolve(dir,'amounts.seed.json'),seed);
  for (const digits of [1,2,3]) {
    const code = `app Amounts

table files { id: Int, text: Text }
table typed { id: Int, text: Text }

page "Amounts":
    needs files.read, typed.read
    for file in files:
        for cells in read_csv(file.text):
            heading "{cells[1]} {read_date(cells[0], "D-M-YYYY") ?? date(2000, 1, 1)}"
    for one in typed:
        let cents = read_decimal(one.text, ${digits})
        if cents == none:
            text "none"
        else:
            text "{cents}"
`;
    writeFileSync(app,code);
    const frame = call(0,{source:code,seed});
    const native = execFileSync('target/debug/frag',['--app',app,'play'],{maxBuffer:1 << 26});
    assert.deepEqual(frame,JSON.parse(native));
    const [cells,amounts] = ['heading','text'].map(kind => frame.elements.filter(part => part.kind === kind).map(part => part.text));
    assert.deepEqual(cells,['Name 2000-01-01','Café "De; Kroon" 2026-07-31','Kees\n12 2026-08-01','"Jo 2026-08-09']);
    const wrong = texts.map((text,at) => [text,amounts[at],field(text,digits)]).filter(([,file,typed]) => file !== typed);
    assert.deepEqual(wrong,[],digits + ' digits');
    assert.ok(amounts.filter(text => text !== 'none').length > 1000);
  }
});
