// The host owns byte exchange and the clock. The import-free interpreter
// owns request equality, reply types, approvals, effects and diagnostics.
async function compileInterpreter() {
  if(LAB.wasm) {
    const bytes=Uint8Array.fromBase64?Uint8Array.fromBase64(LAB.wasm)
      :Uint8Array.from(atob(LAB.wasm),c=>c.charCodeAt(0));
    const inflated=new Blob([bytes]).stream().pipeThrough(new DecompressionStream('deflate'));
    return WebAssembly.compile(await new Response(inflated).arrayBuffer());
  }
  if(typeof WebAssembly==='undefined') throw new Error('WebAssembly is unavailable.');
  // WebKit reuses this preload with no-cors/include. Verify the bytes before
  // compilation, including when an old cache serves a valid but incompatible
  // interpreter. On plain HTTP hosts without Web Crypto use fetch integrity.
  async function download(retry) {
    const url=PLAYBACK_URL+(retry?'&retry=1':'');
    const controller=new AbortController();
    const timeout=setTimeout(()=>controller.abort(),12000);
    try {
      const options={mode:'no-cors',credentials:'include',signal:controller.signal};
      if(!crypto.subtle)options.integrity=PLAYBACK_INTEGRITY;
      if(retry)options.cache='reload';
      const response=await fetch(url,options);
      if(!response.ok) throw new Error('The local interpreter could not be loaded.');
      const bytes=await response.arrayBuffer();
      if(crypto.subtle) {
        const digest=new Uint8Array(await crypto.subtle.digest('SHA-256',bytes));
        if('sha256-'+btoa(String.fromCharCode(...digest))!==PLAYBACK_INTEGRITY)
          throw new Error('Unexpected interpreter digest.');
      }
      return bytes;
    } finally {
      clearTimeout(timeout);
    }
  }
  // A failed preload can itself be cached. Bypass it once. Never retry a
  // rejected checkpoint or fall back to a different runtime version.
  const bytes=await download(false).catch(()=>download(true));
  return WebAssembly.compile(bytes);
}
async function loadInterpreter() {
  const module=await compileInterpreter();
  if(WebAssembly.Module.imports(module).length) throw new Error('Expected a self-contained runtime.');
  const encoder=new TextEncoder(),decoder=new TextDecoder();
  function instance() {
    const api=new WebAssembly.Instance(module).exports;
    if(api.shrapnel_playback_v1()!==1) throw new Error('Unexpected runtime version.');
    return (op,arg)=>{
      const request=encoder.encode(JSON.stringify(arg));
      const ptr=api.input(request.length);
      if(!ptr) throw new Error('Request is too large.');
      new Uint8Array(api.memory.buffer,ptr,request.length).set(request);
      const size=api.invoke(op);
      const result=JSON.parse(decoder.decode(new Uint8Array(api.memory.buffer,api.output(),size)));
      if(result?.error) throw Object.assign(new Error(result.error), {location:result.location});
      return result;
    };
  }
  // Untrusted edits get a fresh instance, no playback state and no host.
  const check=source=>instance()(2,source);
  // Program text and any seed come only from the public site manifest.
  // Each widget has its own memory, independent of the editor and replay.
  const player=file=>{
    const app=instance();
    const seed=LAB.files[file.slice(0,-4)+'.seed.json']??'{}';
    app(3,{source:LAB.files[file],seed});
    return (request={},agent=false)=>app(agent?5:4,request);
  };
  if(LAB.recovery) {
    // Only the compiled module survives a simulated crash. Each session
    // starts with an empty Wasm memory and takes an explicit checkpoint.
    const newSession=()=>{
      const restore=instance();
      return {recover:(checkpoint,through)=>restore(7,{checkpoint,digest:LAB.recovery.digest,through})};
    };
    return LAB.recovery.simulate ? {newSession} : newSession();
  }
  const spec=LAB.replay;
  if(!spec) return {check,player};
  const recording=JSON.parse(LAB.files[spec.recording]);
  const input={source:LAB.files[spec.file],seed:LAB.files[spec.seed],recording};
  const invoke=instance();
  const original=invoke(0,input);
  const total=recording.answers.length;
  const expected=JSON.stringify(original.wait);
  const compare=result=>{
    if(result.reused!==total || result.replaced || result.effects.length ||
      result.wait?.provider!=='approval' || JSON.stringify(result.wait)!==expected)
      throw new Error('Replay differs from the recording.');
    return result;
  };
  compare(original);
  const branch=spec.fork && {through:total-1,answer:spec.fork.answer};
  function run(step,fork=false,approval=null) {
    const replace=fork && step===total;
    if (replace && !branch) throw new Error('This run has no fork.');
    const args=replace ? branch : {through:step};
    const result=invoke(1,approval ? {...args,approval} : args);
    if (replace && !approval && JSON.stringify(result.wait)!==JSON.stringify(spec.fork.wait))
      throw new Error('The fork no longer matches its review.');
    return result;
  }
  if (branch) run(total,true);
  return {total,check,player,run,checkSeed:seed=>instance()(0,{...input,seed}),
    compareReview:source=>invoke(6,source),repeat:()=>compare(invoke(1,{}))};
}
