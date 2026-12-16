// Run every case on the actual session API and a small Node/SQLite program.
// All addresses are fixtures. A label is a local preview, never an external job.
import assert from 'node:assert/strict';
import {execFileSync,spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {isDeepStrictEqual as equal} from 'node:util';
import {root, start, send} from '../tests/host.mjs';
import {run} from '../website/shipping.ts';

const website=join(root,'website');
const app=join(website,'shipping.shr');
const read=name=>readFileSync(join(website,name),'utf8');
const seed=JSON.parse(read('shipping.seed.json'));
const override=process.env.SHRAPNEL_BIN || process.env.SHR_BIN;
const binary=override ? resolve(override) : join(root,'target/debug/shrapnel');
execFileSync(override ? binary : join(root,'shr'),['test',app],{cwd:root});
const original={order:42,name:'Ada Lee',street:'14 Maple St'};
const correction={kind:'move',id:9,street:'41 Maple St'};
const increase={kind:'reprice',dollars:29};
// The expected printed fields are independent of both implementations.
const cases=[
  ['address','Delivery address',[correction],{street:'41 Maple St'},true],
  ['recipient','Recipient',[{kind:'rename',name:'Ada Chen'}],{name:'Ada Chen'},true],
  ['office','Another address',[{kind:'move',id:10,street:'25 Birch Rd'}],{},false],
  ['nickname','Nickname only',[{kind:'nickname',value:'House'}],{},true],
  ['changed-back','Change it back',[correction,{kind:'move',id:9,street:'14 Maple St'}],{},true],
  ['unchanged','No edits',[],{},false],
  ['label','Price · label only',[increase],{},false],
  ['courier','Price · with delivery',[increase],{dollars:29},true],
];

function typescript(file,edits,policy,delivery) {
  const step=command=>run(file,seed,policy,command);
  if(delivery)assert.ok(step({kind:'include_delivery'}).accepted);
  const draft=step({kind:'prepare'}).draft;
  assert.deepEqual(draft.request,{label:original,dollars:delivery?9:null});
  for(const edit of edits)assert.ok(step(edit).accepted);
  assert.deepEqual(step().draft,draft);
  const approve=id=>step({kind:'approve',draft:id});
  const first=approve(draft.id);
  assert.equal(first.events,draft.id+edits.length+Number(first.accepted));
  let last=first;
  if (!first.accepted) {
    assert.equal(first.approved,null);
    const fresh=step({kind:'prepare'}).draft;
    assert.equal(approve(draft.id).accepted,false);
    last=approve(fresh.id);
  }
  assert.ok(last.accepted);
  assert.equal(step().events,last.events);
  assert.deepEqual(step().approved,last.approved);
  return {first:first.approved,final:last.approved,events:last.events};
}

async function shrapnel(db,edits,delivery) {
  const cleanup=[];
  const open=restart=>start({after:fn=>cleanup.push(fn)},{binary,app,db,restart});
  let host=await open(false);
  async function request(actor,body,expected=200) {
    const result=await send(host.url,'Demo '+actor,body);
    assert.equal(result.status,expected,JSON.stringify(result));
    return result.body;
  }
  const view=()=>request('lead',{op:'view',brief:true});
  const draft=at=>request('agent',{op:'propose',at,choice:'prepare'});
  const change=(actor,at,id,action,status)=>request(actor,{op:'change',room:'main',at,id,action},status);
  const approve=(at,proposal,id,status)=>change('lead',at,id,{kind:'approve',proposal},status);
  const preview=review=>{
    assert.equal(review.previews.length,delivery?2:1);
    assert.equal(review.previews[0].effect,'Printer.label');
    assert.equal(review.previews[0].preview,true);
    const label=review.previews[0].args;
    if(!delivery)return label;
    const courier=review.previews[1];
    assert.equal(courier.effect,'Courier.book');
    assert.equal(courier.preview,true);
    assert.equal(courier.args.order,label.order);
    return {...label,dollars:courier.args.dollars};
  };
  try {
    if(delivery) {
      const option=(await view()).choices.find(c=>c.action==='include_delivery');
      await change('teammate',0,'include',{kind:'choose',choice:option.number});
    }
    await draft((await view()).at);
    const saved=await view();
    const initial=delivery?{...original,dollars:9}:original;
    assert.deepEqual(preview(saved.reviews[0]),initial);
    assert.equal(saved.metrics['Labels approved'],0);
    await host.close();
    host=await open(true); // Reopen the SQLite file without passing the source.
    assert.deepEqual(await view(),saved);

    for(const edit of edits) {
      const {kind,id,...fields}=edit;
      const before=await view();
      const option=before.choices.find(c=>c.action===kind && (kind!=='move' ||
        c.label===(id===9?'Correct delivery address':'Edit a different address')));
      await change('teammate',before.at,'edit-'+before.at,{kind:'choose',choice:option.number,fields});
    }
    const before=await view();
    const review=before.reviews[0];
    assert.deepEqual(preview(review),initial);
    const held=review.status==='stale';
    // A visitor can take over this very run before the first approval.
    // Export only the short, synthetic input history, with its replay hash.
    const prefix=await request('lead',{op:'verify'});
    assert.ok(prefix.verified);
    const recording=await request('lead',{op:'recording',after:0,through:prefix.events,digest:prefix.digest});
    assert.equal(recording.steps.length,before.at);
    assert.equal(recording.steps.at(-1).digest,prefix.digest);
    // Submit even a disabled approval, at the current head. This tests
    // the server's read check, independent of button state or old cursors.
    const decision=await approve(before.at,review.id,'first',held?409:200);
    if(held) {
      assert.equal(decision.code,'stale_proposal');
      assert.deepEqual(await view(),before);
      await draft(before.at);
      const fresh=await view();
      assert.equal(fresh.reviews.length,1);
      assert.notEqual(fresh.reviews[0].id,review.id);
      if(delivery)assert.equal(preview(fresh.reviews[0]).dollars,29);
      await approve(fresh.at,fresh.reviews[0].id,'second',200);
    }
    const end=await view();
    assert.equal(end.metrics['Labels approved'],1);
    assert.equal(end.reviews.length,0);
    // Read committed label fields separately from the draft.
    const fact=key=>end.evidence.find(v=>v.startsWith(key+' · ')).slice(key.length+3);
    const final={order:42,name:fact('Label name'),street:fact('Label street')};
    if(delivery)final.dollars=end.metrics['Delivery approved ($)'];
    else assert.equal(end.metrics['Delivery approved ($)'],undefined);
    const journal=await request('lead',{op:'verify'});
    assert.ok(journal.verified);
    assert.equal(journal.events,Number(delivery)+edits.length+(held?3:2));
    await host.close();
    const compare=JSON.parse(execFileSync(binary,['--app',app,'compare','--from',db],{cwd:root}));
    assert.equal(compare.matches,true);
    return {recording,outcome:{first:held?null:final,final,events:journal.events,reason:review.reason,digest:journal.digest}};
  } finally {
    for(const close of cleanup.reverse())await close();
  }
}

// This separate order came from the offline browser app. It is held out of
// the eight approval tests and reused as input when checking a new release.
function replayOrder(tmp,receipt) {
  const file=join(tmp,'receipt.sqlite');
  const source=read('shipping.shr');
  const call='emit Courier.book(id, quote.dollars)';
  const capped='if quote.dollars > 29 {\n  emit Courier.book(id, 29)\n} else {\n  '+call+'\n}';
  assert.equal(source.split(call).length,2);
  const candidate=join(tmp,'capped.shr');
  writeFileSync(candidate,source.replace(call,capped.replaceAll('\n','\n      ')));
  writeFileSync(join(tmp,'capped.seed.json'),read('shipping.seed.json'));
  const passed=execFileSync(binary,['test',candidate],{encoding:'utf8'});
  const tests=passed.match(/pass\s+scenario\s/g)?.length;
  assert.equal(tests,8);
  const restore=JSON.parse(execFileSync(binary,['--app',app,'restore',
    '--from',join(root,'examples','shipping-order.json'),'--out',file]));
  assert.equal(restore.journal.digest,receipt.digest);
  const compare=(path,code)=>{
    const result=spawnSync(binary,['--app',path,'compare','--from',file,'--values'],{encoding:'utf8'});
    assert.equal(result.status,code,result.stderr);
    return JSON.parse(result.stdout);
  };
  const changed=compare(candidate,1);
  assert.equal(changed.matches,false);
  assert.equal(changed.recording.digest,receipt.digest);
  assert.equal(changed.matched_events,4);
  assert.deepEqual(changed.first_difference,{seq:5,room:'main',at:4,action:'prepare',
    kind:'effect',effect:'Courier.book',path:[1,'args','dollars'],recorded:31,candidate:29});
  const restored=compare(app,0);
  assert.equal(restored.matches,true);
  assert.equal(restored.matched_events,receipt.events);
  assert.equal(restored.matched_events,6);
  return {tests,call,capped,changed,restored};
}

const tmp=mkdtempSync(join(tmpdir(),'shipping-check-'));
const results=[];
const recordings={};
let release;
try {
  for (const [i,[key,name,edits,expected,changedRow]] of cases.entries()) {
    const delivery=Object.hasOwn(expected,'dollars');
    const correct={...original,...expected};
    const initial=delivery?{...original,dollars:9}:original;
    const db=tag=>join(tmp,i+'-'+tag+'.sqlite');
    const outputs={};
    for (const policy of ['order','text','versions','request']) outputs[policy]=typescript(db(policy),edits,policy,delivery);
    const {recording,outcome}=await shrapnel(db('shrapnel'),edits,delivery);
    recordings[key]=recording;
    outputs.shrapnel=outcome;
    assert.deepEqual(outputs.order.first,initial);
    const sameLabel=original.street===correct.street && original.name===correct.name;
    assert.deepEqual(outputs.text.first,sameLabel?initial:null);
    assert.deepEqual(outputs.request.first,equal(initial,correct)?correct:null);
    for (const key of ['versions','shrapnel']) {
      assert.deepEqual(outputs[key].first,changedRow?null:correct);
      assert.equal(outputs[key].events,outputs.versions.events);
    }
    for (const key of ['request','versions','shrapnel']) assert.deepEqual(outputs[key].final,correct);
    if(!delivery)assert.deepEqual(outputs.text.final,correct);
    results.push({name,delivery,edits,initial,correct,outputs});
  }
  const receipt=JSON.parse(readFileSync(join(root,'examples','shipping-order.json'),'utf8'));
  assert.deepEqual(receipt.steps.slice(0,recordings.courier.events),recordings.courier.steps);
  release=replayOrder(tmp,receipt);
  recordings.receipt=receipt;
}finally{rmSync(tmp,{recursive:true,force:true})}

function outcome({first},initial,correct) {
  if(!first)return equal(initial,correct)?'Extra review':'Held';
  if(equal(first,correct))return 'Approved';
  return first.dollars!==correct.dollars?'Old price':'Wrong label';
}
const rows=results.map(({name,edits,delivery,initial,correct,outputs},i)=>({
  id:i+1,title:name,name:correct.name,street:correct.street,
  repriced:edits.some(edit=>edit.kind==='reprice'),delivery,cost:outputs.shrapnel.final.dollars??0,
  ...Object.fromEntries(Object.entries(outputs).map(([key,data])=>[key,outcome(data,initial,correct)])),
  reason:outputs.shrapnel.reason??'',events:outputs.shrapnel.events
}));
const counts=['order','text','request','versions','shrapnel'].map((key,i)=>{
  const count=value=>rows.filter(row=>row[key]===value).length;
  return {id:i+1,policy:key,wrong:count('Wrong label')+count('Old price'),
    held:count('Held'),extra:count('Extra review'),approved:count('Approved')};
});
console.table(rows.map(({title,order,text,request,versions,shrapnel})=>({title,order,text,request,versions,shrapnel})));
console.table(counts);
const inputs=Object.fromEntries(['shipping.shr','shipping.ts','shipping.seed.json'].map(name=>
  [name,createHash('sha256').update(read(name)).digest('hex')]));
const diff=release.changed.first_difference;
const releases=[{id:1,tests:release.tests,steps:release.restored.matched_events,
  matched:release.changed.matched_events,step:diff.seq,was:diff.recorded,now:diff.candidate,
  capped:release.capped,original:release.call}];
const artifacts={
  'compare.seed.json':{cases:rows,counts,releases,session:[{id:1,selected:1,stage:0}]},
  'shipping.recordings.json':recordings,
  'shipping.run.json':{format:'shipping-comparison/1',inputs,original,results,counts,release}
};
for (const [file,body] of Object.entries(artifacts)) {
  const json=JSON.stringify(body,null,2)+'\n';
  if(process.argv.includes('--write'))writeFileSync(join(website,file),json);
  else assert.ok(json===read(file),file+' differs. Inspect the change before running node examples/shipping.mjs --write.');
}
console.log('Verified six label cases and two quote cases with five checks, review and replay.');
console.log('All eight scenarios passed with the deliberate price cap. Replay caught $31 changing to $29 at step 5. Removing the cap matched all six steps.');
