// An app on somebody's computer, its mistakes in Sentry, and the release that
// finishes what they were doing. Sentry is a local stand-in.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {spawn,spawnSync} from 'node:child_process';
import {once} from 'node:events';
import {chmod,mkdir,mkdtemp,readFile,readdir,rm,stat,writeFile} from 'node:fs/promises';
import {createServer} from 'node:http';
import {DatabaseSync} from 'node:sqlite';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {bin,root} from './host.mjs';

const app = 'examples/tab/tab.shr';
const fixed = 'examples/tab/v2/tab.shr';
const frag = (...args) => spawnSync(bin,args,{cwd:root,encoding:'utf8'});

async function folder(t) {
  const dir = await mkdtemp(join(tmpdir(),'shrapnel-desktop-'));
  t.after(() => rm(dir,{recursive:true,force:true}));
  return dir;
}

// Each event with its attached report, as Sentry would store them. An event
// that arrives twice counts once, because an app can stop before it notes that
// the first one arrived.
async function sentry(t) {
  const state = {status:200,asked:0,events:[],paths:new Set()};
  const server = createServer(async (request,response) => {
    const parts = [];
    for await (const part of request) parts.push(part);
    state.asked++;
    if (state.status === 200) {
      let rest = Buffer.concat(parts);
      const header = () => {
        const end = rest.indexOf(10), value = JSON.parse(rest.subarray(0,end));
        rest = rest.subarray(end + 1);
        return value;
      };
      const event = {id:header().event_id};
      while (rest.length) {
        const {type,length} = header();
        event[type] = rest.subarray(0,length).toString();
        rest = rest.subarray(length + 1);
      }
      if (!state.events.some(({id}) => id === event.id)) state.events.push(event);
      state.paths.add(request.url);
      assert.match(request.headers['x-sentry-auth'],/sentry_key=abc123/);
    }
    response.writeHead(state.status,state.status === 302 ? {location:'/elsewhere'} : {}).end('{}');
  }).listen(0,'127.0.0.1');
  await once(server,'listening');
  t.after(() => { server.closeAllConnections(); server.close(); });
  state.dsn = `http://abc123@127.0.0.1:${server.address().port}/42`;
  return state;
}

function pack(out,program,...extra) {
  const made = frag('--app',program,'desktop','--out',out,...extra);
  assert.equal(made.status,0,made.stderr);
  return out;
}

// Without a folder it uses its own, in the home of whoever runs it.
async function open(t,program,data,home,now) {
  const child = spawn(program,[...data ? ['--data',data] : [],'--no-window'],{stdio:['ignore','pipe','pipe'],
    env:{...process.env,...home && {HOME:home,APPDATA:home,XDG_DATA_HOME:home},...now && {SHRAPNEL_NOW:now}}});
  const close = async () => {
    if (child.exitCode === null && child.signalCode === null && child.kill()) await once(child,'exit');
  };
  t.after(close);
  let log = '';
  child.stderr.on('data',part => { log += part; });
  const address = await new Promise((resolve,reject) => {
    child.on('exit',code => reject(new Error('The app stopped with ' + code + ' ' + log)));
    child.stdout.once('data',part => resolve(String(part).trim()));
  });
  const [url,key] = address.split('/#key=');
  const ask = async (body,authorization = 'Bearer ' + key) => {
    const response = await fetch(url + '/api',{method:'POST',body:JSON.stringify(body),
      headers:{authorization,'content-type':'application/json'},signal:AbortSignal.timeout(8000)});
    return {status:response.status,body:await response.json()};
  };
  const view = async () => (await ask({op:'view'})).body;
  let count = 0;
  const choose = async (label,fields = {}) => {
    const now = await view();
    const choice = now.choices.find(choice => choice.label === label);
    assert(choice,'No ' + label);
    return ask({op:'change',id:`${Date.now()}-${count++}`,room:'main',at:now.at,
      action:{kind:'choose',choice:choice.number,fields}});
  };
  const config = async () => (await fetch(url + '/config')).json();
  const hand = async (authorization = 'Bearer ' + key) => {
    const response = await fetch(url + '/copy',{method:'POST',headers:{authorization},signal:AbortSignal.timeout(20000)});
    return {status:response.status,body:await response.json()};
  };
  const save = async (body,authorization = 'Bearer ' + key) => {
    const response = await fetch(url + '/save',{method:'POST',body:JSON.stringify({op:'file',...body}),
      headers:{authorization,'content-type':'application/json'},signal:AbortSignal.timeout(8000)});
    return {status:response.status,body:await response.json()};
  };
  return {ask,view,choose,config,close,hand,save,log:() => log};
}

async function until(check) {
  for (let wait = 0; wait < 100; wait++) {
    if (check()) return;
    await new Promise(resolve => setTimeout(resolve,50));
  }
  assert.fail('Nothing arrived.');
}

test('a mistake on one computer becomes a report that runs, and the fix finishes the work',
  {timeout:60000},async t => {
    const dir = await folder(t), maker = await sentry(t), data = join(dir,'data');
    const first = pack(join(dir,'one','Tab'),app,'--sentry',maker.dsn);

    maker.status = 503;
    let tab = await open(t,first,data);
    assert.equal((await tab.ask({op:'view'},'Bearer wrong')).status,401);
    await tab.choose('Add a person',{name:'Priya Raman'});
    await tab.choose('Add a bill',{what:'Rent on Elm Street',dollars:900});
    await tab.choose('Priya Raman is away');
    const failed = await tab.choose('Split Rent on Elm Street');
    assert.equal(failed.status,422);
    assert.equal(failed.body.code,'app_fault');
    // Nothing changed, and a rule the person ran into isn't a mistake.
    assert.equal((await tab.view()).at,3);
    assert.equal((await tab.choose('Add a bill',{what:'Nothing',dollars:0})).body.code === 'app_fault',false);
    await tab.close();
    assert.equal(maker.events.length,0);

    // It failed while Sentry was out of reach. Opening the app again sends it, once.
    maker.status = 200;
    tab = await open(t,first,data);
    await until(() => maker.events.length);
    await tab.close();
    await (await open(t,first,data)).close();
    assert.equal(maker.events.length,1);
    assert.deepEqual([...maker.paths],['/api/42/envelope/']);
    const [{event,attachment}] = maker.events;
    for (const text of [event,attachment]) {
      for (const private_ of ['Priya','Raman','Elm']) assert(!text.includes(private_),private_);
    }
    const shown = JSON.parse(event);
    const version = spawnSync(first,['--version'],{encoding:'utf8'}).stdout;
    assert.equal(version,`${shown.release} (${shown.dist})\n`);
    assert.equal(shown.exception.values[0].type,'Division by zero');
    assert.equal(shown.exception.values[0].stacktrace.frames.at(-1).vars.people,0);

    const report = join(dir,'shrapnel-report.json');
    await writeFile(report,attachment);
    const same = frag('reproduce',report,'--json');
    assert.equal(same.status,0,same.stderr);
    assert.equal(JSON.parse(same.stdout).reports[0].error,'Division by zero');
    // No program was tried, so nothing here is fixed or not.
    assert.equal(JSON.parse(same.stdout).ok,null);
    assert.match(frag('reproduce',report,'--text').stdout,/No program was tried/);
    assert.equal(frag('--app',app,'reproduce',report,'--json').status,1);
    const tried = frag('--app',fixed,'reproduce',report,'--json');
    assert.equal(tried.status,0,tried.stdout);
    assert.equal(JSON.parse(tried.stdout).reports[0].now.result,'works');

    // The same rows, the new program, and an offer to finish what failed.
    const second = pack(join(dir,'two','Tab'),fixed,'--sentry',maker.dsn);
    tab = await open(t,second,data);
    let view = await tab.view();
    assert.equal(view.history.at(-1).kind,'upgraded');
    assert.equal(view.unfinished.length,1);
    const [offer] = view.unfinished;
    const done = await tab.ask({op:'change',id:'again',room:'main',at:view.at,
      action:{kind:'choose',choice:offer.choice,fields:offer.fields}});
    assert.equal(done.status,200,JSON.stringify(done.body));
    view = await tab.view();
    assert.equal(view.metrics["Split so far"],900);
    assert.equal(view.unfinished?.length ?? 0,0);
    await tab.close();

    // A copy they forgot to replace doesn't take them back.
    tab = await open(t,first,data);
    assert.equal((await tab.view()).metrics["Split so far"],900);
    assert.equal((await tab.view()).at,view.at);
    await tab.close();
    assert.equal(maker.events.length,1);
  });

// Nobody is home, and somebody splits the bill.
async function failing(tab,what = 'Rent') {
  await tab.choose('Add a person',{name:'Ana'});
  await tab.choose('Add a bill',{what,dollars:900});
  await tab.choose('Ana is away');
  assert.equal((await tab.choose('Split ' + what)).body.code,'app_fault');
}

test('a report waits for an answer it can trust, and is not sent forever',
  {timeout:60000},async t => {
    const dir = await folder(t), maker = await sentry(t);
    const program = pack(join(dir,'Tab'),app,'--sentry',maker.dsn);
    for (const [status,again] of [[302,true],[429,true],[500,true],[400,false],[413,false]]) {
      const data = join(dir,'data' + status);
      Object.assign(maker,{status,asked:0,events:[]});
      let tab = await open(t,program,data);
      await failing(tab);
      await until(() => maker.asked);
      await tab.close();
      // A redirect is not followed. A report that is too big goes without its rows.
      assert.equal(maker.asked,status === 413 ? 2 : 1,String(status));
      maker.status = 200;
      tab = await open(t,program,data);
      if (again) await until(() => maker.events.length);
      else await new Promise(resolve => setTimeout(resolve,400));
      await tab.close();
      assert.equal(maker.events.length,again ? 1 : 0,String(status));
    }
  });

test('one failure that Sentry refuses does not bring back the others',
  {timeout:30000},async t => {
    const dir = await folder(t), maker = await sentry(t);
    maker.status = 403;
    const tab = await open(t,pack(join(dir,'Tab'),app,'--sentry',maker.dsn),join(dir,'data'));
    await failing(tab);
    await until(() => maker.asked);
    const split = async () => {
      const failed = await tab.choose('Split Rent');
      assert.equal(failed.body.code,'app_fault');
      assert.equal(failed.body.reported,true);
    };
    for (let n = 0; n < 8; n++) {
      await tab.choose('Add a bill',{what:'Bill ' + n,dollars:n});
      await split();
    }
    await new Promise(resolve => setTimeout(resolve,600));
    assert.equal(maker.asked,1);
    await tab.close();
  });

test('somebody can turn down an offer, and a copy of their session has none',
  {timeout:60000},async t => {
    const dir = await folder(t), maker = await sentry(t), data = join(dir,'data');
    const session = join(data,'app.sqlite');
    let tab = await open(t,pack(join(dir,'one'),app),data);
    await failing(tab);
    await tab.close();
    const copy = pack(join(dir,'Copy'),session,'--with-data','--sentry',maker.dsn);
    const later = pack(join(dir,'two'),fixed);
    tab = await open(t,later,data);
    const [offer] = (await tab.view()).unfinished;
    assert.equal(offer.label,'Split Rent');
    await tab.ask({op:'dismiss',number:offer.number});
    assert.equal((await tab.view()).unfinished?.length ?? 0,0);
    await tab.close();
    tab = await open(t,later,data);
    assert.equal((await tab.view()).unfinished?.length ?? 0,0);
    await tab.close();

    // What failed for one person is not somebody else's to finish or to send.
    const other = await open(t,copy,join(dir,'other'));
    assert.equal((await other.view()).unfinished?.length ?? 0,0);
    await new Promise(resolve => setTimeout(resolve,300));
    assert.equal(maker.asked,0);
    assert.equal((await other.choose('Split Rent')).body.reported,true);
    await until(() => maker.events.length);
    await other.close();
  });

test('an app writes a file next to the ones that are there, and only for its person',
  {timeout:30000},async t => {
    const dir = await folder(t), downloads = join(dir,'Downloads'), mac = process.platform === 'darwin';
    await mkdir(downloads);
    const tab = await open(t,pack(join(dir,'Tab'),'tests/fixtures/pages/payments.shr'),join(dir,'data'),dir);
    const file = {at:0,number:1,file:'payments-2026.csv'};
    assert.equal((await tab.save(file,'Bearer wrong')).status,401);
    for (const [other,status] of [[{number:2},409],[{file:'../other.csv'},409],[{at:1},404]]) {
      assert.equal((await tab.save({...file,...other})).status,status,JSON.stringify(other));
    }
    assert.deepEqual(await readdir(downloads),[]);
    const {text} = (await tab.ask({op:'file',...file})).body;
    for (const name of ['payments-2026.csv','payments-2026 2.csv','payments-2026 3.csv']) {
      assert.deepEqual(await tab.save(file),{status:200,body:{file:name,folder:'Downloads',can_show:mac}});
      assert.equal(await readFile(join(downloads,name),'utf8'),text);
    }
    assert.equal((await tab.view()).at,0);
  });

test('an app writes the file of the minute that its person looks at',{timeout:30000},async t => {
  const dir = await folder(t), data = join(dir,'data');
  await mkdir(join(dir,'Downloads'));
  const app = pack(join(dir,'Shifts'),'tests/fixtures/pages/shifts.shr');
  const before = await open(t,app,data,dir,'2026-12-20T14:00');
  for (const [name,ends] of [['Ann','14:01'],['Bo','23:58']]) await before.choose('Add',{name,ends});
  const {now} = await before.view();
  await before.close();
  // The clock stands still for as long as an app is open here.
  const later = await open(t,app,data,dir,'2026-12-20T14:01');
  const file = {at:2,number:1,file:'hours.csv'};
  for (const [seen,line] of [[now,'Ann,14:01'],[(await later.view()).now,'Bo,23:58']]) {
    const saved = await later.save({...file,now:seen});
    assert.equal(saved.status,200,JSON.stringify(saved.body));
    assert.equal(await readFile(join(dir,'Downloads',saved.body.file),'utf8'),'\ufeffName,Ends\r\n' + line + '\r\n');
  }
  assert.equal((await later.save({...file,now:'2026-12-20T14:02:00'})).status,409);
});

test('people can skip releases when each has every answer so far',
  {timeout:60000},async t => {
    const dir = await folder(t);
    const source = await readFile(join(root,fixed),'utf8');
    const write = async (name,text) => { await writeFile(join(dir,name),text); return join(dir,name); };
    const two = source.replace('home: Bool }','home: Bool, floor: Int }')
      .replace('home: true)','home: true, floor: 1)');
    const three = two.replace('each: Int }','each: Int, paid: Bool }').replace('each: 0)','each: 0, paid: false)');
    const made = (name,program,...rows) => pack(join(dir,name),program,'--id','Tab',
      ...rows.flatMap(row => ['--fill',row]));
    const first = made('one',app);
    const second = made('two',await write('two.shr',two),'people.floor=1');
    const third = made('three',await write('three.shr',three),'people.floor=1','bills.paid=false');
    for (const path of [[first,second,third],[first,third],[third,first]]) {
      const data = join(dir,'data' + path.length + path.indexOf(third));
      for (const [index,program] of path.entries()) {
        const tab = await open(t,program,data);
        if (!index) {
          await tab.choose('Add a person',{name:'Ana'});
          await tab.choose('Add a bill',{what:'Rent',dollars:900});
        }
        assert.equal(tab.log(),'');
        assert.equal((await tab.choose('Split Rent')).status,200);
        await tab.close();
      }
      assert.equal(frag('--app',join(data,'app.sqlite'),'verify-session').status,0);
    }
  });

test('a release knows what people on every earlier one need',
  {timeout:60000},async t => {
    const dir = await folder(t);
    const source = await readFile(join(root,app),'utf8');
    const write = async (name,text) => { await writeFile(join(dir,name),text); return join(dir,name); };
    const column = name => source.replace('home: Bool }',`home: Bool, ${name}: Int }`)
      .replace('home: true)',`home: true, ${name}: 2)`).replace('heading p.name',`heading "{p.name} {p.${name}}"`);
    const two = await write('two.shr',column('floor'));
    // It is renamed, and the mistake is gone.
    const three = await write('three.shr',column('level').replace('    return dollars / people',
      '    if people == 0:\n        return dollars\n    return dollars / people'));
    const file = name => join(dir,name);
    const first = pack(file('one'),app,'--id','Ours');
    const second = pack(file('two'),two,'--after',first,'--fill','people.floor=1');
    const rename = ['--after',second,'--fill','people.level=@floor','--drop','people.floor'];
    const third = pack(file('three'),three,...rename);
    const made = JSON.parse(frag('--app',three,'desktop','--out',file('again'),...rename).stdout);
    assert.match(made.data_folder,/Ours$/);
    assert.equal(made.version,3);
    assert.deepEqual(made.left_behind,{'people.floor':'Copied to people.level.'});
    const blank = ['--after',second,'--fill','people.level=0','--drop','people.floor'];
    const lost = JSON.parse(frag('--app',three,'desktop','--out',file('blank'),...blank).stdout);
    assert.deepEqual(lost.left_behind,
      {'people.floor':'Not copied. The new version doesn\'t show what people entered here.'});
    // It says so when only some rows or only older ones get something.
    const spare = source.replace('home: Bool }','home: Bool, spare: Text, nick: Text? }')
      .replace('home: true)','home: true, spare: name)');
    const before = pack(file('spare'),await write('spare.shr',spare),'--id','Ours');
    let count = 0;
    const behind = async (text,...args) => {
      const out = file('next ' + count++);
      return JSON.parse(frag('--app',await write('next.shr',text),'desktop','--after',before,'--out',out,...args).stdout).left_behind;
    };
    const filled = spare.replace('spare: Text, nick: Text?','nick: Text').replace('spare: name','nick: name');
    assert.deepEqual(await behind(filled,'--fill','people.nick=@spare','--drop','people.spare'),
      {'people.spare':'Copied to people.nick where that was empty. Where it wasn\'t, nobody sees this value anymore.'});
    // A column that stays as it is needs no answer, so this one goes nowhere.
    const same = filled.replace('nick: Text }','nick: Text? }');
    assert.deepEqual(await behind(same,'--fill','people.nick=@spare','--drop','people.spare'),
      {'people.spare':'Not copied. The new version doesn\'t show what people entered here.'});
    assert.deepEqual(await behind(spare,'--fill','people.spare="none"','--drop','people.spare'),
      {'people.spare':'Everybody keeps their own value. This answer is only for rows from before the last release.'});
    const version = spawnSync(third,['--version'],{encoding:'utf8'});
    // Another package of the same program. Only the number tells them apart.
    const [,release,build] = version.stdout.match(/^(\S+) \((\d+)\)\n$/);
    assert.equal(release,made.release);
    assert.equal(lost.release,made.release);
    assert(Number(build) < made.build && made.build < lost.build);

    const seen = {};
    for (const [name,path] of Object.entries({skipped:[first,third],all:[first,second,third],late:[second,third]})) {
      for (const [index,program] of path.entries()) {
        const tab = await open(t,program,file(name));
        if (!index) await failing(tab);
        assert.equal(tab.log(),'');
        const view = await tab.view();
        if (program === third) {
          seen[name] = JSON.stringify(view.elements).match(/Ana \d/)[0];
          assert.equal(view.history.at(-1).label,'The app was updated to version 3');
          assert.equal(view.unfinished[0].label,'Split Rent');
        }
        await tab.close();
      }
      assert.equal(frag('--app',join(file(name),'app.sqlite'),'verify-session').status,0);
      const told = frag('history',file(name),'--text').stdout.match(/Update · .*/g);
      assert.deepEqual(told,(name === 'all' ? [2,3] : [3]).map(n => 'Update · The app was updated to version ' + n));
    }
    assert.deepEqual(seen,{skipped:'Ana 1',all:'Ana 1',late:'Ana 2'});

    // A report from the first release, and the same person's data, take the same options.
    const report = file('report.json');
    assert.equal(frag('report',join(file('skipped'),'app.sqlite'),'1','--out',report).status,0);
    const tried = frag('--app',three,'reproduce',report,...rename,'--json');
    assert.equal(tried.status,0,tried.stderr + tried.stdout);
    assert.equal(JSON.parse(tried.stdout).reports[0].now.result,'works');
    const own = await open(t,first,file('own'));
    await own.choose('Add a person',{name:'Ana'});
    await own.close();
    const preview = frag('--app',three,'upgrade',join(file('own'),'app.sqlite'),...rename,'--json');
    assert.equal(preview.status,0,preview.stderr);
    assert.deepEqual(JSON.parse(preview.stdout).filled,{'people.level':{value:1}});
    // So does a search for mistakes that begins with them.
    const hunt = (...args) => frag('--app',three,'hunt',file('own'),'--tries','50','--json',...args);
    assert.match(hunt('--fill','people.level=@floor').stderr,/people has no column floor to copy/);
    assert.equal(JSON.parse(hunt(...rename).stdout).start,'session');

    // It hears about a missing answer before anybody else does.
    const refused = (pattern,program,...args) => {
      const out = frag('--app',program,'desktop','--out',file('no'),...args);
      assert.notEqual(out.status,0);
      assert.match(out.stderr,pattern);
    };
    refused(/--fill 'people.level=0'|people.level=@floor/,three,'--after',second);
    refused(/have their data in Ours/,three,...rename,'--id','Tab');
    refused(/not missing from the new program/,three,...rename,'--drop','people.home');
    refused(/was not made by frag desktop/,three,'--after',bin);
    refused(/is Tab, another app/,await write('pad.shr',source.replace('app Tab','app Pad')),'--after',second);
  });

test('a release is tried on the rows that somebody has before anybody gets it',
  {timeout:60000},async t => {
    const dir = await folder(t), file = name => join(dir,name);
    const first = pack(file('one'),app);
    const tab = await open(t,first,file('data'));
    await tab.choose('Add a bill',{what:'Quokka food',dollars:900});
    const source = await readFile(join(root,fixed),'utf8');
    const button = '            button "Split {b.what}" -> split(b.id)\n';
    // It only fails for somebody with a bill of this name.
    const wrong = source.replace(button,button + '            if b.what == "Quokka food":\n                form "Split the gas" -> split:\n                    field bill "Bill"\n');
    await writeFile(file('two.shr'),wrong);
    const make = (program,...args) => frag('--app',program,'desktop','--after',first,'--out',file('two'),...args);
    const before = await readFile(file('data/app.sqlite'));
    const refused = make(file('two.shr'),'--try',file('data'));
    assert.equal(refused.status,1);
    assert.match(JSON.parse(refused.stderr).error,
      /data would stay on the earlier version\. The new page cannot open these rows\. Two choices offer the same decision/);
    assert.deepEqual((await readdir(dir)).sort(),['data','one','two.shr']);
    for (const [args,reason] of [
      [['--try',dir],/has no data of an app/],
      [['--try',file('gone')],/Cannot find/],
      [['--try',file('two.shr')],/With the rows in .*two\.shr/],
    ]) assert.match(make(join(root,fixed),...args).stderr,reason);
    assert.match(frag('--app',fixed,'desktop','--out',file('two'),'--try',file('data')).stderr,/--after/);

    // It can stay open, and nothing happens to it.
    const made = make(join(root,fixed),'--try',file('data'),'--try',file('data/app.sqlite'));
    assert.equal(made.status,0,made.stderr);
    assert.deepEqual(JSON.parse(made.stdout).opens,[file('data'),file('data/app.sqlite')]);
    assert.deepEqual(await readFile(file('data/app.sqlite')),before);
    assert(!(await readFile(file('two'))).includes('Quokka'));
    await tab.close();
    const next = await open(t,file('two'),file('data'));
    assert.equal(next.log(),'');
    await next.close();
    // The folder of an app will do to look further from there.
    const hunt = frag('--app',file('data'),'hunt','--tries','200','--json');
    assert.equal(JSON.parse(hunt.stdout).start,'session',hunt.stderr);
  });

test('the first start happens once, in a folder of its own',
  {timeout:60000},async t => {
    const dir = await folder(t), program = pack(join(dir,'Tab'),app), data = join(dir,'data');
    // Somebody who double-clicks twice gets two windows on one session.
    const [one,two] = await Promise.all([open(t,program,data),open(t,program,data)]);
    await one.choose('Add a person',{name:'Ana'});
    assert.equal((await two.view()).at,1);
    await Promise.all([one.close(),two.close()]);
    if (process.platform !== 'win32') {
      const mode = async file => (await stat(file)).mode & 0o777;
      assert.equal(await mode(data),0o700);
      assert.equal(await mode(join(data,'app.sqlite')),0o600);
    }
    // Another app leaves it alone.
    const before = await readFile(join(data,'app.sqlite'));
    const pad = join(dir,'pad.shr');
    await writeFile(pad,(await readFile(join(root,app),'utf8')).replace('app Tab','app Pad'));
    const other = pack(join(dir,'Other'),pad);
    const start = (...args) => spawnSync(other,args,{encoding:'utf8',timeout:8000});
    const wrong = start('--data',data,'--no-window');
    assert.equal(wrong.status,1);
    assert.match(wrong.stderr,/the data of another app called Tab/);
    assert.deepEqual(await readFile(join(data,'app.sqlite')),before);
    assert.match(start('--no-windows').stderr,/not --no-windows/);
    const help = start('--help');
    assert.equal(help.status,0);
    assert.match(help.stdout,/--data DIR/);
  });

// A drill that fails by now shows whether anybody still runs it. The rest of
// the program stays the same, and so does its fingerprint.
test('the drills run once for each package that opens somebody\'s rows',
  {timeout:60000},async t => {
    const dir = await folder(t), data = join(dir,'data'), source = join(dir,'notes.shr');
    await writeFile(source,`app Notes

table notes { id: Int, what: Text }

pub(web) spark add(what: Text):
    needs notes.write
    notes.insert(what: what)

drill "One more":
    human add("Tea")
    expect "Notes" == 1

page "Notes":
    needs notes.read
    metric "Notes" notes.count()
    form "Add" -> add:
        field what "What"
`);
    const first = pack(join(dir,'Notes'),source), made = await readFile(first);
    const begun = await open(t,first,data);
    assert.equal((await begun.choose('Add',{what:'Salt'})).status,200);
    await begun.close();
    const right = '\\"Notes\\" == 1', wrong = '\\"Notes\\" == 2';
    const db = new DatabaseSync(join(data,'app.sqlite'));
    assert.equal(db.prepare('UPDATE session SET image=replace(image,?,?)').run(right,wrong).changes,1);
    db.close();
    // What takes the place of something is as long, so the rest stays where it is.
    const patch = (old,now) => {
      const at = made.lastIndexOf(old);
      assert(at > 0 && old.length === now.length,old);
      made.write(now,at);
    };
    patch(right,wrong);
    const same = join(dir,'Same'), next = join(dir,'Next');
    await writeFile(same,made,{mode:0o755});
    for (let start = 0; start < 2; start++) {
      const again = await open(t,same,data);
      assert.equal((await again.view()).metrics.Notes,1);
      await again.close();
    }
    // Another package can have another Frag, so it runs them, and each time
    // until they pass.
    const [,number] = /"released":(\d+)/.exec(made.toString('latin1',made.lastIndexOf('"released":')));
    patch(`"released":${number}`,`"released":${+number + 1}`);
    await writeFile(next,made,{mode:0o755});
    for (let start = 0; start < 2; start++) {
      await assert.rejects(open(t,next,data),/Drill One more, step 2/);
    }
    // The rows are still there for the one that passed.
    await (await open(t,same,data)).close();
  });

// The check is on both sides. A package made earlier opens newer data, and it
// would send that program to its own maker.
test('two makers with one name never see each other\'s app',
  {timeout:60000},async t => {
    const dir = await folder(t), source = await readFile(join(root,app),'utf8');
    const [us,them] = [await sentry(t),await sentry(t)];
    const write = async (name,text) => { await writeFile(join(dir,name),text); return join(dir,name); };
    const seed = JSON.parse(await readFile(join(root,app.replace('.shr','.seed.json')),'utf8'));
    const shelf = await write('shelf.shr',`app Tab

table jars { id: Int, size: Int }

page "Shelf":
    needs jars.read
    metric "Jars" jars.count()
`);
    await write('shelf.seed.json','{"jars":[]}');
    const theirs = pack(join(dir,'Theirs'),shelf,'--sentry',them.dsn);
    const ours = pack(join(dir,'Ours'),app,'--sentry',us.dsn);
    const data = join(dir,'data');
    let tab = await open(t,ours,data);
    await tab.choose('Add a person',{name:'Ana'});
    await tab.close();
    const before = await readFile(join(data,'app.sqlite'));
    const wrong = spawnSync(theirs,['--data',data,'--no-window'],{encoding:'utf8',timeout:8000});
    assert.equal(wrong.status,1);
    assert.match(wrong.stderr,/the data of another app called Tab/);
    assert.deepEqual(await readFile(join(data,'app.sqlite')),before);

    // Our own next release has other names for everything, and we forgot to say
    // what becomes of the rows. Nobody is locked out, and we hear about it.
    const renamed = source.replaceAll('people','guests').replaceAll('bills','costs');
    const next = await write('next.shr',renamed);
    await write('next.seed.json',JSON.stringify({guests:seed.people,costs:seed.bills}));
    tab = await open(t,pack(join(dir,'Next'),next,'--sentry',us.dsn),data);
    assert.match(JSON.stringify(await tab.view()),/Ana/);
    assert.equal((await tab.config()).held,true);
    await until(() => us.events.length);
    await tab.close();
    assert.match(JSON.parse(us.events[0].event).message,/--drop bills --drop people/);
    assert.equal(them.asked,0);
  });

test('a package keeps its place from release to release',
  {timeout:30000},async t => {
    const dir = await folder(t);
    const made = (...args) => frag('--app',...args);
    const folderOf = out => JSON.parse(out.stdout).data_folder;
    const one = made(app,'desktop','--out',join(dir,'Tab 1'));
    const two = made(fixed,'desktop','--out',join(dir,'Tab 2'));
    assert.equal(folderOf(one),folderOf(two));
    assert.match(folderOf(one),/Tab$/);
    assert.notEqual(JSON.parse(one.stdout).release,JSON.parse(two.stdout).release);
    assert.match(folderOf(made(app,'desktop','--out',join(dir,'Tab 3'),'--id','Ours')),/Ours$/);
    const refused = (pattern,...args) => {
      const out = made(...args);
      assert.notEqual(out.status,0);
      assert.match(out.stderr,pattern);
    };
    refused(/already exists/,app,'desktop','--out',join(dir,'Tab 1'));
    refused(/plain name/,app,'desktop','--out',join(dir,'Tab 4'),'--id','../Tab');
    refused(/is a draft/,'examples/refunds/refunds.shr','desktop','--out',join(dir,'Drill'));
    refused(/people.flor/,app,'desktop','--out',join(dir,'Tab 4'),'--fill','people.flor=1');
    assert.deepEqual((await readdir(dir)).sort(),['Tab 1','Tab 2','Tab 3']);
  });

test('a report from a stranger can only say what it says',
  {timeout:30000},async t => {
    const dir = await folder(t), data = join(dir,'data');
    const tab = await open(t,pack(join(dir,'Tab'),app),data);
    await failing(tab);
    await tab.close();
    const file = name => join(dir,name + '.json');
    assert.equal(frag('report',join(data,'app.sqlite'),'1','--out',file('good')).status,0);
    const good = JSON.parse(await readFile(file('good'),'utf8'));
    await writeFile(file('odd'),JSON.stringify({...good,before:[{action:'\u001b[2Jjoin',args:{}}]}));
    await writeFile(file('deep'),'['.repeat(200000));
    await writeFile(file('empty'),'');
    const shown = frag('reproduce',file('odd'),'--text');
    assert(!shown.stdout.includes('\u001b[2J'),shown.stdout);
    // One bad file says nothing about the others.
    const all = frag('--app',fixed,'reproduce',file('deep'),file('good'),file('empty'),'--json');
    assert.equal(all.status,1);
    const {reports} = JSON.parse(all.stdout);
    assert(reports[0].problem && reports[2].problem);
    assert.equal(reports[1].now.result,'works');
    const piped = spawnSync('sh',['-c','"$0" reproduce "$1" --text | head -n 1',bin,file('good')],{cwd:root,encoding:'utf8'});
    assert.doesNotMatch(piped.stderr,/panic|Broken pipe/);
  });

test('an update that does not fit leaves the person on the version they had and says why',
  {timeout:60000},async t => {
    const dir = await folder(t), maker = await sentry(t), data = join(dir,'data');
    let tab = await open(t,pack(join(dir,'one'),app,'--sentry',maker.dsn),data);
    await tab.choose('Add a person',{name:'Priya Raman'});
    await tab.close();

    // A new column with no value for the rows that are already there.
    const wider = join(dir,'tab.shr');
    const source = await readFile(join(root,fixed),'utf8');
    await writeFile(wider,source.replace('home: Bool }','home: Bool, floor: Int }')
      .replace('home: true)','home: true, floor: 1)'));
    tab = await open(t,pack(join(dir,'two'),wider,'--sentry',maker.dsn),data);
    assert.match(tab.log(),/still runs its earlier version/);
    assert.equal((await tab.view()).at,1);
    await tab.choose('Add a bill',{what:'Gas',dollars:30});
    await until(() => maker.events.length);
    const told = JSON.parse(maker.events[0].event);
    assert.match(told.message,/did not fit someone's data.*people\.floor/);
    // It names the version they still have, not only the one that didn't fit.
    assert.match(told.tags.from,/^tab@/);
    assert.notEqual(told.tags.from,told.release);
    assert.equal(told.dist,told.tags.update);
    assert.equal((await tab.config()).held,true);
    assert(!maker.events[0].event.includes('Priya'));
    await tab.close();

    // A copy of it stays on that version too, and its rows move on with the rest.
    const copy = join(dir,'Copy'), beside = join(dir,'beside');
    assert.equal(spawnSync(join(dir,'two'),['--data',data,'--copy',copy],{encoding:'utf8'}).status,0);
    let other = await open(t,copy,beside);
    assert.equal((await other.view()).at,2);
    assert.equal((await other.config()).held,true);
    await other.close();
    other = await open(t,pack(join(dir,'next'),wider,'--fill','people.floor=1'),beside);
    assert.equal((await other.view()).at,3);
    assert.equal((await other.config()).held,false);
    await other.close();

    tab = await open(t,pack(join(dir,'three'),wider,'--fill','people.floor=1'),data);
    const view = await tab.view();
    assert.equal(view.history.at(-1).kind,'upgraded');
    assert.equal(view.at,3);
    assert.equal((await tab.config()).held,false);
    await tab.close();
  });

test('one file can carry an app with everything that happened in it',
  {timeout:60000},async t => {
    const dir = await folder(t);
    const tab = await open(t,pack(join(dir,'Tab'),app),join(dir,'data'));
    await tab.choose('Add a person',{name:'Ana'});
    await tab.choose('Add a bill',{what:'Gas',dollars:30});
    await tab.choose('Split Gas');
    const session = join(dir,'data','app.sqlite');
    assert.match(frag('--app',session,'desktop','--out',join(dir,'Copy')).stderr,/--with-data/);
    // The original can stay open.
    const copy = await open(t,pack(join(dir,'Copy'),session,'--with-data'),join(dir,'other'));
    const there = await copy.view(), here = await tab.view();
    assert.equal(there.at,3);
    assert.deepEqual(there.metrics,here.metrics);
    assert.equal((await copy.ask({op:'view',room:'main',at:1})).body.metrics['Split so far'],0);
    // From here each goes its own way.
    await copy.choose('Add a bill',{what:'Rent',dollars:900});
    await copy.choose('Split Rent');
    assert.equal((await copy.view()).metrics['Split so far'],930);
    assert.equal((await tab.view()).metrics['Split so far'],30);
    await copy.close();
    const again = await open(t,join(dir,'Copy'),join(dir,'other'));
    assert.equal((await again.view()).metrics['Split so far'],930);
    for (const open of [tab,again]) await open.close();
    assert.equal(frag('--app',join(dir,'other','app.sqlite'),'verify-session').status,0);
  });

test('an app can make a copy of itself with everything in it',
  {timeout:60000},async t => {
    const dir = await folder(t), maker = await sentry(t), ana = join(dir,'ana'), ben = join(dir,'ben');
    for (const home of [ana,ben]) await mkdir(join(home,'Downloads'),{recursive:true});
    const first = pack(join(dir,'Tab'),app,'--sentry',maker.dsn);
    const early = spawnSync(first,['--data',join(dir,'new'),'--copy',join(dir,'Early')],{encoding:'utf8'});
    assert.match(early.stderr,/nothing to copy yet/);

    let tab = await open(t,first,null,ana);
    await tab.choose('Add a person',{name:'Ana'});
    await tab.choose('Add a bill',{what:'Gas',dollars:30});
    assert.equal((await tab.hand('Bearer wrong')).status,401);
    const [one,two] = [await tab.hand(),await tab.hand()].map(({body}) => body.file.replace('~',ana));
    assert.equal(one,join(ana,'Downloads','Tab copy'));
    assert.equal(two,join(ana,'Downloads','Tab copy 2'));
    await tab.choose('Split Gas');

    // Somebody who never had the app goes on from there, in its usual place.
    let there = await open(t,one,null,ben);
    assert.equal((await there.view()).at,2);
    await there.choose('Add a bill',{what:'Rent',dollars:900});
    await there.close();
    there = await open(t,one,null,ben);
    assert.equal((await there.view()).at,3);
    await there.close();
    // So the maker's next release reaches them.
    const second = pack(join(dir,'two','Tab'),fixed,'--after',first,'--sentry',maker.dsn);
    there = await open(t,second,null,ben);
    // The update is a step of its own.
    assert.equal((await there.view()).at,4);
    assert.equal((await there.view()).metrics['Split so far'],0);
    // A copy of the copy has what happened since.
    const third = (await there.hand()).body.file.replace('~',ben);
    await there.close();

    // It never opens or replaces rows that were here already, its own or another copy's.
    for (const [file,at] of [[two,2],[third,4]]) {
      const beside = await open(t,file,null,ana);
      assert.equal((await beside.view()).at,at,file);
      await beside.choose('Add a person',{name:'Cy'});
      await beside.close();
      const again = await open(t,file,null,ana);
      assert.equal((await again.view()).at,at + 1,file);
      await again.close();
    }
    assert.equal((await tab.view()).at,3);
    await tab.close();

    const run = (program,...args) => spawnSync(program,args,{encoding:'utf8',env:{...process.env,HOME:ana,APPDATA:ana,XDG_DATA_HOME:ana}});
    const made = spawnSync(first,['--copy',join(dir,'Last')],{encoding:'utf8',env:{...process.env,HOME:ana,APPDATA:ana,XDG_DATA_HOME:ana}});
    assert.match(made.stdout,/has everything that is in Tab now/);
    const last = await open(t,join(dir,'Last'),join(dir,'final'));
    assert.equal((await last.view()).metrics['Split so far'],30);
    await last.close();

    // Names that a person chooses, and one that is taken.
    const odd = join(dir,"It's a \"Tab\" of 2.5");
    assert.equal(run(first,'--copy',odd).status,0);
    for (const program of [odd,join(dir,'Again')]) {
      const there = await open(t,program,join(dir,'odd'));
      assert.equal((await there.view()).at,3);
      await there.close();
      if (program === odd) assert.equal(run(odd,'--data',join(dir,'odd'),'--copy',join(dir,'Again')).status,0);
    }
    const before = await stat(odd);
    assert.match(run(first,'--copy',odd).stderr,/already exists. Move it away first/);
    assert.equal((await stat(odd)).mtimeMs,before.mtimeMs);
    assert.match(run(first,'--copy',join(dir,'a:b')).stderr,/Give the copy a name/);

    // It stays where it began, also when what it stood beside is gone or damaged.
    const place = (await readdir(ana,{recursive:true})).find(path => path.endsWith(join('Tab','app.sqlite')));
    for (const gone of [true,false]) {
      if (gone) await rm(join(ana,place,'..'),{recursive:true});
      else {
        await mkdir(join(ana,place,'..'));
        await writeFile(join(ana,place),'no rows here');
      }
      for (const file of [two,gone ? third : join(dir,'Last')]) {
        const still = await open(t,file,null,ana);
        assert.equal((await still.view()).at,{[two]:3,[third]:5}[file] ?? 3,file);
        await still.close();
      }
    }
    assert.equal(await readFile(join(ana,place),'utf8'),'no rows here');
    assert.equal(maker.events.length,0);
  });

test('a copy does without what the disk lost and nobody needs, and says if somebody does',
  {timeout:60000},async t => {
    const dir = await folder(t), first = pack(join(dir,'Tab'),app), file = join(dir,'data','app.sqlite');
    const tab = await open(t,first,join(dir,'data'));
    await tab.choose('Add a person',{name:'Ana'});
    await tab.choose('Add a bill',{what:'Gas',dollars:30});
    assert.equal((await tab.choose('Add a bill',{what:'Nothing',dollars:0})).status,422);
    await tab.close();
    const db = new DatabaseSync(file), page = name => db.prepare('SELECT rootpage FROM sqlite_schema WHERE name=?').get(name).rootpage;
    const size = db.prepare('PRAGMA page_size').get().page_size, [own,decisions] = [page('refusals'),page('turns')];
    db.close();
    const lose = async at => writeFile(file,(await readFile(file)).fill(0,(at - 1) * size,at * size));
    const copy = (name,env) => spawnSync(first,['--data',join(dir,'data'),'--copy',join(dir,name)],{encoding:'utf8',env:{...process.env,...env}});

    const gone = join(dir,'gone'), nowhere = copy('Nowhere',{TMPDIR:gone,TMP:gone,TEMP:gone});
    assert.equal(nowhere.status,1);
    assert.doesNotMatch(nowhere.stderr,/can't be read anymore/);
    await lose(own);
    const made = copy('Copy');
    assert.equal(made.status,0,made.stderr);
    const there = await open(t,join(dir,'Copy'),join(dir,'there'));
    assert.equal((await there.view()).at,2);
    await there.close();
    await lose(decisions);
    const none = copy('None');
    assert.equal(none.status,1);
    assert.match(none.stderr,/Some of what this app saved can't be read anymore, so there is no copy\. Keep .*app\.sqlite, because everything else is in there\.\n$/);
    await assert.rejects(stat(join(dir,'None')));
  });

test('a copy of a copy counts on, and one that can\'t be in Downloads is beside it',
  {timeout:60000,skip:process.platform === 'win32'},async t => {
    const dir = await folder(t), home = join(dir,'home'), downloads = join(home,'Downloads');
    await mkdir(downloads,{recursive:true});
    let program = pack(join(dir,'Tab'),app);
    for (const [at,name] of ['Tab copy','Tab copy 2','Tab copy 3'].entries()) {
      const tab = await open(t,program,null,home);
      assert.equal((await tab.view()).at,at);
      await tab.choose('Add a person',{name:'Ana ' + at});
      const {status,body} = await tab.hand();
      assert.equal(status,200);
      assert.equal(body.file,'~/Downloads/' + name);
      assert.equal(body.can_show,process.platform === 'darwin' ? true : undefined);
      await tab.close();
      program = join(downloads,name);
    }
    const tab = await open(t,program,null,home);
    await chmod(downloads,0o500);
    const own = await tab.hand();
    await chmod(home,0o500);
    const nowhere = await tab.hand();
    for (const folder of [home,downloads]) await chmod(folder,0o700);
    assert.equal(own.body.file,'~/Tab copy');
    assert.equal(nowhere.status,500);
    assert.match(nowhere.body.error,/^Nothing can be saved in /);
    // It left nothing half done, and goes on.
    assert.deepEqual((await readdir(home)).filter(name => name.startsWith('.frag')),[]);
    assert.equal((await tab.choose('Add a person',{name:'Cy'})).status,200);
    await tab.close();
  });

test('copies made while somebody works each have one moment of it',
  {timeout:60000},async t => {
    const dir = await folder(t), home = join(dir,'home');
    await mkdir(join(home,'Downloads'),{recursive:true});
    const tab = await open(t,pack(join(dir,'Tab'),app),join(dir,'data'),home);
    let done = false;
    const working = (async () => {
      for (let n = 0; !done; n++) assert.equal((await tab.choose('Add a person',{name:'Ana ' + n})).status,200);
    })();
    const files = [];
    while (files.length < 3) files.push((await tab.hand()).body.file.replace('~',home));
    done = true;
    await working;
    let last = -1;
    for (const [n,file] of files.entries()) {
      const copy = await open(t,file,join(dir,'copy' + n));
      const {at} = await copy.view();
      assert(at >= last,at + ' after ' + last);
      last = at;
      await copy.close();
    }
    assert(last <= (await tab.view()).at);
    await tab.close();
  });

test('an old copy of the app says when only a newer one can read the rows',
  {timeout:30000},async t => {
    const dir = await folder(t), program = pack(join(dir,'Tab'),app), data = join(dir,'data'), file = join(data,'app.sqlite');
    const first = await open(t,program,data);
    await first.choose('Add a person',{name:'Ana'});
    await first.close();
    const kept = await readFile(file);
    const edits = {
      program:`UPDATE session SET image=replace(image,'page \\"Tab\\"','widget \\"Tab\\"')`,
      event:`UPDATE turns SET event=replace(event,'{"seq"','{"mood":1,"seq"')`,
    };
    for (const edit of Object.values(edits)) {
      const db = new DatabaseSync(file);
      assert.equal(db.prepare(edit).run().changes,1);
      db.close();
      const before = await readFile(file);
      await assert.rejects(open(t,program,data),/A newer version of this app was open here before.*Open the newer one again/);
      assert.deepEqual(await readFile(file),before);
      await writeFile(file,kept);
    }
    // Damage is something else.
    await writeFile(file,kept.subarray(0,kept.length / 2));
    await assert.rejects(open(t,program,data),error => /malformed/.test(error) && !/newer/.test(error));
  });

test('a macOS app carries its program as a signed resource',
  {timeout:30000,skip:process.platform !== 'darwin'},async t => {
    const dir = await folder(t);
    const made = pack(join(dir,'Tab.app'),app);
    const check = spawnSync('codesign',['--verify','--strict',made],{encoding:'utf8'});
    assert.equal(check.status,0,check.stderr);
    const tab = await open(t,join(made,'Contents/MacOS/Tab'),join(dir,'data'));
    assert.equal((await tab.choose('Add a person',{name:'Ana'})).status,200);
    await tab.close();
    const copy = join(dir,'Copy.app');
    const handed = spawnSync(join(made,'Contents/MacOS/Tab'),['--data',join(dir,'data'),'--copy',copy],{encoding:'utf8'});
    assert.equal(handed.status,0,handed.stderr);
    assert.equal(spawnSync('codesign',['--verify','--strict',copy]).status,0);
    const there = await open(t,join(copy,'Contents/MacOS/Copy'),join(dir,'there'));
    assert.equal((await there.view()).at,1);
    await there.close();
    assert.equal(frag('--app',app,'desktop','--out',made).status === 0,false);
  });

test('an app that asks for the date gets its update the next day, finishes the work and can go back',
  {timeout:60000},async t => {
    t.after(() => delete process.env.SHRAPNEL_NOW);
    const on = day => { process.env.SHRAPNEL_NOW = day; };
    const dir = await folder(t), data = join(dir,'data'), session = join(data,'app.sqlite');
    const source = await readFile(join(root,'tests/fixtures/lending/lending.shr'),'utf8');
    const write = async (name,text) => { await writeFile(join(dir,name),text); return join(dir,name); };
    const later = 'max(loan.due, today()) + days';
    assert(source.includes(later));
    // It fails on the day that something is due, and on no other.
    const one = await write('one.shr',source.replace(later,'today() + days + 10 / (loan.due - today()) * 0'));
    const two = await write('two.shr',source.replace('note: Text?, value: Int\n','note: Text?, value: Int, reminded: Date?\n'));
    const first = pack(join(dir,'first'),one);
    on('2026-12-24');
    let desk = await open(t,first,data);
    assert.equal((await desk.view()).now,'2026-12-24T09:00:00');
    await desk.choose('Add a friend',{name:'Ana'});
    const lend = item => desk.choose('Lend something',
      {item,kind:'Tool',friend:1,since:'2026-12-01',due:'2026-12-24',note:null,value:8900});
    for (const item of ['Saw','Drill']) assert.equal((await lend(item)).status,200);
    await desk.choose('Delete Saw');
    const failed = await desk.choose('More time for Drill',{days:7});
    assert.equal(failed.body.code,'app_fault',JSON.stringify(failed.body));
    assert.equal((await desk.view()).metrics.Overdue,0);
    await desk.close();

    on('2026-12-25');
    const report = join(dir,'report.json');
    assert.equal(frag('report',session,'1','--out',report).status,0);
    assert.match(frag('reproduce',report,'--text').stdout,/It happened on 24 December 2026 at 09:00/);
    assert.equal(frag('--app',two,'reproduce',report,'--json').status,0);

    // Nobody has to say that a new date is none.
    const second = pack(join(dir,'second'),two,'--after',first);
    desk = await open(t,second,data);
    assert.equal(desk.log(),'');
    let view = await desk.view();
    assert.equal(view.now,'2026-12-25T09:00:00');
    assert.equal(view.history.at(-1).kind,'upgraded');
    assert.deepEqual(view.metrics,{'Out now':1,Overdue:1,'Worth out there':8900});
    const [offer] = view.unfinished;
    assert.deepEqual([offer.label,offer.fields],['More time for Drill',{days:7}]);
    const choice = view.choices[offer.choice - 1];
    const done = await desk.ask({op:'change',id:'again',room:'main',at:view.at,offer:choice.offer,
      action:{kind:'choose',choice:offer.choice,fields:offer.fields}});
    assert.equal(done.status,200,JSON.stringify(done.body));
    // A row that went away keeps its ID to itself.
    await lend('Ladder');
    view = await desk.view();
    assert.deepEqual([view.metrics.Overdue,view.unfinished],[1,undefined]);
    await desk.close();

    on('2026-12-26');
    const back = ['revert',session,'--drop','loans.reminded'];
    const preview = JSON.parse(frag(...back,'--json').stdout);
    const reverted = frag(...back,'--approve',preview.approve,'--json');
    assert.equal(reverted.status,0,reverted.stderr + reverted.stdout);
    desk = await open(t,first,data);
    assert.equal(desk.log(),'');
    view = await desk.view();
    assert.equal(view.now,'2026-12-26T09:00:00');
    assert.deepEqual(view.metrics,{'Out now':2,Overdue:1,'Worth out there':17800});
    assert.equal((await desk.choose('Delete Drill')).status,200);
    await desk.close();
    const rows = JSON.parse(frag('versions',session,'--json').stdout);
    assert.equal(rows.versions.length,3,JSON.stringify(rows));
    assert.equal(frag('--app',session,'verify-session').status,0);
  });

test('a date that used to be optional gets a value where somebody had none, also for who skips a release',
  {timeout:60000},async t => {
    const dir = await folder(t);
    const write = async (name,kind,shown) => {
      const file = join(dir,name + '.shr');
      await writeFile(file,`app Bills

table bills { id: Int, what: Text, due: ${kind} }

pub(web) spark add(what: Text, due: ${kind}):
    needs bills.write
    bills.insert(what: what, due: due)

page "Bills":
    needs bills.read
    for bill in bills:
        text "${shown}"
    form "Add a bill" -> add:
        field what "What"
        field due "Due"
`);
      return file;
    };
    const first = pack(join(dir,'first'),await write('one','Date?','{bill.what}'));
    const two = await write('two','Date','{bill.due}');
    const unsaid = frag('--app',two,'desktop','--out',join(dir,'no'),'--after',first);
    assert.notEqual(unsaid.status,0);
    assert.match(unsaid.stderr,/Somebody can have none in bills.due.*--fill 'bills.due=2026-01-31'/);
    const second = pack(join(dir,'second'),two,'--after',first,'--fill','bills.due=2026-05-05');
    const third = pack(join(dir,'third'),await write('three','Date','Due {bill.due}'),'--after',second);
    for (const [name,path] of [['one by one',[first,second,third]],['skipped',[first,third]]]) {
      const data = join(dir,name);
      for (const program of path) {
        const bills = await open(t,program,data);
        if (program === first) {
          await bills.choose('Add a bill',{what:'Rent',due:'2026-03-01'});
          await bills.choose('Add a bill',{what:'Gas',due:null});
        }
        assert.equal(bills.log(),'',name);
        if (program === third) {
          const texts = (await bills.view()).elements.slice(0,2).map(it => it.text);
          assert.deepEqual(texts,['Due 2026-03-01','Due 2026-05-05'],name);
        }
        await bills.close();
      }
      assert.equal(frag('--app',join(data,'app.sqlite'),'verify-session').status,0);
    }
  });

test('the first app in the docs goes from an empty folder to its second version',
  {timeout:60000},async t => {
    const dir = await folder(t), program = join(dir,'app.shr');
    const name = process.platform === 'darwin' ? 'Plants.app/Contents/MacOS/Plants' : 'Plants';
    const page = (await readFile(join(root,'docs/first-app.md'),'utf8')).split('Plants.app/Contents/MacOS/Plants').join(name);
    const guide = process.platform === 'darwin' ? page : page.replaceAll('.app','');
    const blocks = kind => [...guide.matchAll(new RegExp('```' + kind + '\\n([^]*?)```','g'))].map(found => found[1].trimEnd());
    // The commands as they are written, with the frag of this build.
    const run = line => {
      const done = spawnSync('sh',['-c','frag() { "$FRAG" "$@"; }\n' + line],{cwd:dir,encoding:'utf8',env:{...process.env,FRAG:bin}});
      assert.equal(done.status,0,line + '\n' + done.stderr);
      return done.stdout;
    };
    const [first] = blocks('shrapnel'), [changes] = blocks('text');
    const [make,,renew] = blocks('sh').map(block => block.split('\n'));
    await writeFile(program,first);
    run('frag test');
    run(make[0]);
    assert.equal(make[1],name + ' --data try');
    let plants = await open(t,join(dir,name),join(dir,'try'));
    assert.equal((await plants.choose('Add a plant',{name:'Fern',every:7})).status,200);
    await plants.close();

    run(renew[0]);
    const added = changes.split('\n').at(-1);
    const second = changes.split('\n').slice(0,-1).reduce((text,line) => {
      const begins = line.slice(0,line.search(/[({]/) + 1);
      assert.equal(text.split('\n' + begins).length,2,begins);
      return text.split('\n').map(old => old.startsWith(begins) ? line : old).join('\n');
    },first).replace(/\n( +text .*)/,(_,text) => '\n' + text + '\n' + added);
    await writeFile(program,second);
    run('frag test');
    assert.deepEqual(JSON.parse(run(renew[1])).differences,[]);
    run(renew[2]);
    plants = await open(t,join(dir,name),join(dir,'try'));
    assert.equal((await plants.choose('Watered')).status,200);
    assert.match(JSON.stringify((await plants.view()).elements),/Fern.*Watered so far: 1/);
    await plants.close();
  });

// An app with a page that is a command as well.
const TODO = `// Things to do.
app Todo

table things { id: Int, what: Text, done: Bool = false }

// Add something to do
pub(web, cli) spark add(what: Text) -> Int:
    needs things.write
    let id = things.insert(what: what)
    return id

pub(cli) spark tick(id: Int):
    needs things.write
    things.update(id, done: true)

// What is still open
pub(cli) fn todo() -> Vec<Text>:
    needs things.read
    var all: Vec<Text> = []
    for one in things where not one.done:
        all += [one.what]
    return all

pub(cli) fn share(by: Int) -> Int:
    needs things.read
    return things.count() / by

pub(cli) spark split(by: Int):
    needs things.write
    things.insert(what: "{things.count() / by}")

page "Todo":
    needs things.read
    metric "Things" things.count()
    form "Add" -> add:
        field what "What"

drill "It adds":
    call add("milk") expect gives 1
    expect "Things" == 1
`;
const COUNT = `app Count

pub(cli) fn words(text: Text) -> Int:
    var words = 0
    for word in split(replace(text, "\\n", " "), " "):
        if word != "":
            words += 1
    return words
`;

test('a packaged app is a command on the same rows as its window',{timeout:60000},async t => {
  const dir = await folder(t), maker = await sentry(t), data = join(dir,'data');
  const write = async (name,text) => { await writeFile(join(dir,name),text); return join(dir,name); };
  const one = pack(join(dir,'one'),await write('one.shr',TODO),'--sentry',maker.dsn);
  const run = (program,words,options = {}) => {
    const {status,stdout,stderr} = spawnSync(program,words,{encoding:'utf8',stdio:['ignore','pipe','pipe'],...options});
    return [status,stdout,stderr];
  };
  const todo = (...words) => run(one,[...words,'--data',data]);

  // The first start makes the rows, without a window that waits for somebody.
  assert.deepEqual(todo('add','buy','milk'),[0,'1\n','']);
  const app = await open(t,one,data);
  assert.equal((await app.view()).metrics.Things,1);
  // It goes on while the app is open, and several at the same time all count.
  const all = Array.from({length:8},(_,at) => spawn(one,['add','nr ' + at,'--data',data],{stdio:'ignore'}));
  const codes = await Promise.all(all.map(child => once(child,'exit')));
  assert.ok(codes.every(([code]) => code === 0),String(codes));
  assert.equal((await app.view()).metrics.Things,9);
  // They are one person, but a command leaves the page alone unless it's told to.
  await app.choose('Add',{what:'eggs'});
  assert.equal(todo('todo')[1].split('\n').at(-2),'eggs');
  assert.deepEqual(todo('undo'),[1,'','The last one was done on the page: Add · What: eggs. one undo --page does it anyway.\n']);
  assert.equal(todo('todo')[1].split('\n').at(-2),'eggs');
  assert.deepEqual(todo('undo','--page'),[0,'Took back: Add · What: eggs\n','']);
  todo('tick','1');
  const {at,undo} = await app.view();
  assert.equal(undo.label,'tick');
  assert.equal((await app.ask({op:'change',room:'main',at,id:'back',action:{kind:'undo',to:undo.to}})).status,200);
  assert.equal(todo('todo')[1].split('\n')[0],'buy milk');

  // Its person reads what anybody can act on, and its maker gets a report.
  const [status,out,error] = todo('split','0');
  assert.deepEqual([status,out],[1,'']);
  assert.match(error,/^This didn't work because of a mistake in the app\. Nothing was changed\. .*maker gets a report.*\(Division by zero\)\n$/);
  await until(() => maker.events.length === 1);
  assert.deepEqual(todo('share','0'),[1,'',"This didn't work because of a mistake in the app. (Division by zero)\n"]);
  await app.close();

  const help = todo('--help')[1];
  assert.match(help,/^Things to do\.\n\n {2}add WHAT… +Add something to do\n/);
  assert.match(help,/--no-window/);
  assert.match(todo('--version')[1],/^todo@/);
  assert.equal(todo('nothing')[0],2);
  assert.equal(run(one,['--data',data,'todo'])[0],0);

  // An update takes the rows along, also when a command is what opens it.
  const two = pack(join(dir,'two'),await write('two.shr',TODO.replace('-> Int:\n    needs things.write','-> Text:\n    needs things.write')
    .replace('return id','return "{id} is new"').replace('expect gives 1','expect gives "1 is new"')),'--after',one);
  assert.deepEqual(run(two,['add','bread','--data',data])[1],'11 is new\n');
  assert.match(run(two,['history','--data',data])[1],/The app was updated to version 2/);
  assert.equal(frag('--app',join(data,'app.sqlite'),'verify-session').status,0);
});

test('an app without a page only is a command, and one that keeps nothing leaves nothing behind',
  {timeout:30000},async t => {
    const dir = await folder(t), program = join(dir,'count.shr'), home = join(dir,'home');
    await writeFile(program,COUNT);
    const made = frag('--app',program,'desktop','--out',join(dir,'count'));
    assert.equal(made.status,0,made.stderr);
    assert.deepEqual(JSON.parse(made.stdout).commands,['words']);
    const env = {...process.env,HOME:home,APPDATA:home,XDG_DATA_HOME:home};
    const count = (input,...words) => spawnSync(join(dir,'count'),words,{input,encoding:'utf8',env,maxBuffer:1 << 26});
    const long = 'one two\nthree '.repeat(500000);
    assert.equal(count(long).stdout,'1500000\n');
    assert.equal(count('','a b c').stdout,'3\n');
    assert.equal(count(long,'--json').stdout,'{"gives":1500000,"ok":true,"said":[]}\n');
    await assert.rejects(readdir(home));
    const none = spawnSync(join(dir,'count'),[],{encoding:'utf8',env,stdio:['ignore','pipe','pipe']});
    assert.equal(none.status,2);
    assert.match(none.stderr,/^text is missing\.\nWrite it as count TEXT…\n$/);
    if (process.platform !== 'darwin') return;
    const window = frag('--app',program,'desktop','--out',join(dir,'Count.app'));
    assert.notEqual(window.status,0);
    assert.match(window.stderr,/page/);
  });
