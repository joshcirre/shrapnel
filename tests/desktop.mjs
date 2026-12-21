// An app on somebody's computer, its mistakes in Sentry, and the release that
// finishes what they were doing. Sentry is a local stand-in.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {spawn,spawnSync} from 'node:child_process';
import {once} from 'node:events';
import {mkdtemp,readFile,readdir,rm,stat,writeFile} from 'node:fs/promises';
import {createServer} from 'node:http';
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

async function open(t,program,data) {
  const child = spawn(program,['--data',data,'--no-window'],{stdio:['ignore','pipe','pipe']});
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
  return {ask,view,choose,config,close,log:() => log};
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
    const version = spawnSync(third,['--version'],{encoding:'utf8'});
    assert.equal(version.stdout.trim(),made.release);

    const seen = {};
    for (const [name,path] of Object.entries({skipped:[first,third],all:[first,second,third],late:[second,third]})) {
      for (const [index,program] of path.entries()) {
        const tab = await open(t,program,file(name));
        if (!index) await failing(tab);
        assert.equal(tab.log(),'');
        const view = await tab.view();
        if (program === third) {
          seen[name] = JSON.stringify(view.elements).match(/Ana \d/)[0];
          assert.equal(view.unfinished[0].label,'Split Rent');
        }
        await tab.close();
      }
      assert.equal(frag('--app',join(file(name),'app.sqlite'),'verify-session').status,0);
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
    assert.equal((await tab.config()).held,true);
    assert(!maker.events[0].event.includes('Priya'));
    await tab.close();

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

test('a macOS app carries its program as a signed resource',
  {timeout:30000,skip:process.platform !== 'darwin'},async t => {
    const dir = await folder(t);
    const made = pack(join(dir,'Tab.app'),app);
    const check = spawnSync('codesign',['--verify','--strict',made],{encoding:'utf8'});
    assert.equal(check.status,0,check.stderr);
    const tab = await open(t,join(made,'Contents/MacOS/Tab'),join(dir,'data'));
    assert.equal((await tab.choose('Add a person',{name:'Ana'})).status,200);
    await tab.close();
    assert.equal(frag('--app',app,'desktop','--out',made).status === 0,false);
  });
