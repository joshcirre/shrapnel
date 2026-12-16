// The host owns byte exchange and the clock. The import-free interpreter
// owns request equality, reply types, approvals, effects and diagnostics.
async function loadInterpreter() {
  const data=LAB.wasm
    ? await new Response(new Blob([Uint8Array.from(atob(LAB.wasm),c=>c.charCodeAt(0))])
        .stream().pipeThrough(new DecompressionStream('deflate'))).arrayBuffer()
    : await fetch('/assets/playback.wasm',{credentials:'omit'}).then(r=>{
      if(!r.ok) throw new Error('The local interpreter could not be loaded.');
      return r.arrayBuffer();
    });
  const module=await WebAssembly.compile(data);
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
      if(result.error) throw Object.assign(new Error(result.error), {location:result.location});
      return result;
    };
  }
  // Untrusted edits get a fresh instance, no playback state and no host.
  const check=source=>instance()(2,source);
  const spec=LAB.replay;
  if(!spec) return {check};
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
  return {total,check,run,checkSeed:seed=>instance()(0,{...input,seed}),repeat:()=>compare(invoke(1,{}))};
}
