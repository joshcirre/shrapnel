// Optional host integration check. Build with cargo build before running Node.
import { strict as assert } from "node:assert"
import { spawn, execFileSync } from "node:child_process"
import { once } from "node:events"
import { mkdtempSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { test } from "node:test"

async function host(t, app){
  const dir=mkdtempSync(join(tmpdir(),"shrapnel-"))
  const binary="target/debug/frag"
  const db=["--app",app,"--db",join(dir,"desk.sqlite")]
  const child=spawn(binary,[...db,"dev","--port","0"])
  t.after(async()=>{
    if(child.exitCode===null) {
      const exit=once(child,"exit")
      child.kill()
      await exit
    }
    rmSync(dir,{recursive:true,force:true})
  })
  // The address can come in a later piece than the first line.
  let log="", origin
  for await (const piece of child.stderr.iterator({destroyOnReturn:false})) {
    log+=piece
    origin=log.match(/http:\/\/127\.0\.0\.1:\d+(?=\s)/)?.[0]
    if(origin) break
  }
  assert(origin,log)
  child.stderr.resume()
  const index=await (await fetch(origin)).text()
  assert.match(index,/id="content"/)
  const api=async (body,status=200,headers={"X-Shrapnel":"local"})=>{
    const response=await fetch(origin+"/api",{method:"POST",headers,body:JSON.stringify(body)})
    const result=await response.json()
    assert.equal(response.status,status, JSON.stringify(result))
    return result
  }
  return {api,db,binary}
}

test("browser actions preview first, reject stale input and interoperate with the CLI", {timeout:15000}, async t=>{
  const {api,db,binary}=await host(t,"apps/desk.shr")
  const main={op:"state",branch:"main"}
  await api(main,400,{})
  const start=await api(main)
  const request={branch:"main",action:"handoff",args:{id:42,next:"Maya"},at:start.checkpoint}
  const preview=await api({op:"preview",...request})
  assert.equal(preview.effects[0].args.to,"mira@example.test")
  assert.deepEqual(await api(main),start)
  await api({op:"call",...request,channel:"agent"},400)
  await api({op:"call",...request,args:{id:42,next:"Leo"}})
  const stale=await api({op:"call",...request},400)
  assert.match(stale.error,/out of date/)
  await api({op:"fork",name:"today",at:2})
  const proposal=JSON.parse(execFileSync(binary,[...db,"agent","today","handoff",'{"id":42,"next":"Maya"}']))
  const fork=await api({...main,branch:"today"})
  assert.equal(fork.diff.proposals[0].status,"ready")
  const approve={op:"apply",branch:"today",proposals:[proposal.checkpoint]}
  await api(approve)
  await api(approve,400)
  const final=await api(main)
  assert.equal(final.state.tickets["42"].fields.owner,"Maya")
  assert.equal(final.history.at(-1).entry.effects[0].args.body,"Maya is taking over your case from Leo.")
})

test("web API reconstructs a waiting run, verifies it and forks with a new approval", {timeout:15000}, async t=>{
  const {api}=await host(t,"apps/dispatch.shr")
  const input={branch:"main",at:1,action:"route",args:{id:42}}
  const state=()=>api({op:"state",branch:"main"})
  const preview=await api({op:"preview",...input})
  assert.equal(preview.wait.effect,"Triage.suggest")
  assert.deepEqual((await state()).runs,[])
  const r=await api({op:"call",...input})
  const reply={team:"Platform",evidence:["Queue backlog"]}
  const pending=await api({op:"resume",id:r.id,step:1,reply})
  assert.equal(pending.wait.args.channel,"#platform")
  assert.equal((await state()).checkpoint,1)
  const fork=await api({op:"branch",id:r.id,after:1,name:"trial"})
  assert.equal(fork.wait.step,2)
  const approve={op:"resume",id:fork.id,step:2,reply:true}
  const done=await api(approve)
  assert.equal(done.status,"completed")
  await api(approve,400)
  const replay=await api({op:"replay",id:fork.id})
  assert.equal(replay.verified,true)
  assert.equal(replay.reused,2)
  const branch=await api({op:"state",branch:"trial"})
  assert.equal(branch.diff.proposals[0].status,"ready")
  await api({op:"apply",branch:"trial",proposals:[done.checkpoint]})
  await api({op:"resume",id:r.id,step:2,reply:true},400)
  assert.equal((await state()).state.issues["42"].fields.owner,"#platform")
})
