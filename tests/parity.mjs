// Continue a real agent's pending draft on another host. Every assertion
// compares a complete wire response, including receipts and replay digests.
import assert from 'node:assert/strict';
import {send} from './host.mjs';

export function transcript(keys) {
  const [human,agent,observer] = ['reviewer','agent','observer'].map(role =>
    'Bearer '+keys.find(k => k.role === role).key);
  const view = {op:'view'};
  const observe = {op:'observe'};
  const verify = {op:'verify'};
  const draft = (at,customers) => ({op:'propose',at,choice:1,
    fields:{customers,minutes:10,message:'Export outage · checking '+customers+' accounts. ☕'}});
  const change = (at,id,action,room='main') => ({op:'change',room,id,at,action});
  const accept = (at,proposal) => change(at,'approve-'+at,{kind:'approve',proposal});
  return {
    async seed(url) {
      const first = await send(url,agent,draft(0,2));
      assert.equal(first.status,200);
      assert.equal(first.body.event.kind,'proposed');
    },
    // Only a SQLite session keeps what people tried and couldn't do.
    async run(local,other,{attempts = false} = {}) {
      async function same(token,data,status = 200,headers) {
        const [a,b] = await Promise.all([local,other].map(url=>send(url,token,data,headers)));
        assert.equal(a.status,status,JSON.stringify(a));
        if (!attempts) {
          delete a.body.refused;
          delete a.body.attempt;
        }
        assert.deepEqual(b,a);
        return a.body;
      }
      const linked = [...(await (await fetch(local)).text()).matchAll(/"(\/(?:app\.js|style\.css)\?\w+)"/g)].map(([,path]) => path);
      assert.equal(linked.length,2);
      for (const path of ['/','/app.js','/style.css',...linked,'/config','/health']) {
        const [one,two] = await Promise.all([local,other].map(url=>fetch(url+path)));
        assert.equal(two.status,200);
        assert.equal(await two.text(),await one.text());
        for (const name of ['content-security-policy','cache-control','referrer-policy','x-content-type-options']) {
          assert.equal(one.headers.get(name),two.headers.get(name));
        }
      }
      for (const path of ['/program.json','/web.json','/watch.mjs','/shrapnel.wasm','/source','/.dev.vars']) {
        assert.equal((await fetch(other+path)).status,404);
      }
      await same('Demo lead',view,401);
      // A server on somebody's own computer also says which option lets it in.
      for (const url of [local,other]) {
        const refused = await send(url,human,view,{origin:'https://other.invalid'});
        assert.equal(refused.status,403);
        assert.match(refused.body,/^Invalid origin/);
      }
      await same(human,view,415,{'content-type':'text/plain'});
      await same(agent,'x'.repeat(60 * 1024 + 1),413);
      await same(human,{op:'verify',role:'agent'},400);
      await same(agent,{op:'observe',actor:'Lead'},400);
      await same(agent,verify,403);
      await same(human,observe,403);
      await same(human,draft(0,2),403);
      assert.equal((await same(observer,view)).choices.length,0);
      const {id} = await same(observer,{...view,have:''});
      assert.equal((await same(agent,observe)).reviews[0].status,'ready');
      assert.equal((await same(agent,draft(0,2))).reused,true);
      await same(agent,accept(1,1),403);
      await same(human,change(1,'late',{kind:'choose',choice:'late_batch'}));
      assert.ok((await same(observer,{...view,have:id})).change);
      assert.equal((await same(human,view)).reviews[0].status,'stale');
      await same(human,accept(1,1),409);
      await same(human,accept(2,1),409);
      await same(agent,draft(2,2),422);
      const preview = {...draft(2,3),op:'preview'};
      await same(human,preview,403);
      await same(agent,{...preview,at:1},409);
      await same(agent,{...draft(2,2),op:'preview'},422);
      const impact = await same(agent,preview);
      assert.equal(impact.committed,false);
      assert.equal(impact.replaces,1);
      assert.equal(impact.changes[0].to,3);
      const unchanged = await same(agent,observe);
      assert.equal(unchanged.at,2);
      assert.equal(unchanged.reviews[0].status,'stale');
      // Independent identical HTTP requests must produce one new event.
      for (const url of [local,other]) {
        const receipts = await Promise.all(Array.from({length:8},() => send(url,agent,draft(2,3))));
        assert.ok(receipts.every(r=>r.status===200 && r.body.revision===3),JSON.stringify(receipts));
        assert.equal(receipts.filter(r=>!r.body.reused).length,1);
      }
      const updated = await same(human,view);
      assert.deepEqual(updated.reviews[0].changes,impact.changes);
      assert.deepEqual(updated.reviews[0].previews,impact.previews);
      assert.equal(updated.reviews[0].changes[0].to,3);
      await same(human,accept(3,3));
      assert.equal((await same(human,view)).metrics['Updates sent'],1);
      const fork = await same(human,change(1,'fork',{kind:'fork',name:'other'}));
      assert.equal(fork.room,'other');
      assert.equal((await same(human,{...view,room:'other'})).reviews.length,0);
      await same(agent,{...draft(2,2),room:'other'});
      await same(human,change(3,'owner',{kind:'choose',choice:'handoff'},'other'));
      // There and back again, for whoever did it.
      const undo = (at,id,to) => change(at,id,{kind:'undo',to},'other');
      await same(agent,undo(4,'not-mine',3),403);
      for (const [at,id,way,kind] of [[4,'back','undo','undone'],[5,'forth','redo','redone']]) {
        const {to} = (await same(human,{...view,room:'other'}))[way];
        await same(human,undo(at,id + '-too-far',1),409);
        assert.equal((await same(human,undo(at,id,to))).event.kind,kind);
      }
      await same(human,change(6,'return',{kind:'reject',proposal:3,reason:'Mention recovery.'},'other'));
      await same(agent,{...draft(7,2),room:'other'});
      await same(human,change(8,'other-approval',{kind:'approve',proposal:8},'other'));
      await same(human,undo(9,'no-way',8),409);
      assert.equal((await same(human,{...view,room:'other'})).metrics['Accounts reported'],2);
      const result = await same(human,verify);
      assert.equal(result.events,12);
      assert.equal(result.rooms,2);
      const recording = {op:'recording',after:0,through:result.events,digest:result.digest};
      for (const participant of keys.slice(1)) {
        await same('Bearer '+participant.key,recording,403);
      }
      await same(agent,{...recording,authorized:true},400);
      await same(human,{...recording,digest:'0'.repeat(64)},409);
      const saved = await same(human,recording);
      assert.equal(saved.steps.length,12);
      assert.equal(saved.steps.at(-1).digest,result.digest);
      assert.equal(saved.fingerprint,result.fingerprint);
      assert.equal(saved.steps[4].request.action.name,'other');
      assert.ok(saved.steps.every(s => !('decision' in s)));
      assert.ok(!JSON.stringify(saved).includes('Canyon Bikes'));
      for (const {key} of keys) assert.ok(!JSON.stringify(saved).includes(key));
      return result;
    },
    async resumed(url,expected) {
      assert.deepEqual((await send(url,human,verify)).body,expected);
      assert.equal((await send(url,agent,draft(0,2))).body.reused,true);
      const current = (await send(url,human,view)).body;
      assert.equal(current.metrics['Accounts reported'],3);
      assert.equal(current.revision,4);
    }
  };
}
