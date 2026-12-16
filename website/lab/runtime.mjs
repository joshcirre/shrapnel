// The browser is the host. Only a locally recorded, fictional workflow gets
// loaded. The same module runs on Pages and in the portable file.
async function loadInterpreter() {
  const data = LAB.wasm
    ? Uint8Array.from(atob(LAB.wasm),c=>c.charCodeAt(0))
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
  const recording=JSON.parse(LAB.files['incident.run.json']);
  const input={source:LAB.files['incident.shr'],seed:LAB.files['incident.seed.json'],recording};
  const invoke=instance();
  const original=invoke(0,input);
  const total=recording.answers.length;
  const compare=result=>{
    if(result.reused!==total || result.replaced || result.effects.length ||
      result.wait.provider!=='approval' || result.wait.args.body!==recording.wait.args.body ||
      result.wait.args.channel!==recording.wait.args.channel) throw new Error('Replay differs from the recording.');
    return result;
  };
  compare(original);
  const branch={through:total-1,answer:{team:'Checkout'}};
  return {
    recording, original, total,
    // Compile user edits in a fresh instance. Their program never gets the
    // playback state or a host, and a compiler trap cannot poison the run.
    check:source=>instance()(2,source),
    checkSeed:seed=>instance()(0,{...input,seed}),
    repeat:()=>compare(invoke(1,{})),
    run(step,fork=false,approval=null) {
      const args=fork && step===total ? branch : {through:step};
      return invoke(1,approval ? {...args,approval} : args);
    }
  };
}

async function measure(engine,runs,onProgress) {
  for (let i=0;i<10;i++) engine.repeat();
  const batchSize=10;
  const batches=[];
  let elapsed=0, reused=0;
  let lastPaint=performance.now();
  for (let i=0;i<runs;i+=batchSize) {
    const start=performance.now();
    for(let n=0;n<batchSize;n++) reused+=engine.repeat().reused;
    const finish=performance.now();
    const took=finish-start;
    elapsed+=took;
    batches.push(took/batchSize);
    if (i+batchSize<runs && finish-lastPaint>12) {
      onProgress(i+batchSize);
      await new Promise(resolve=>setTimeout(resolve,0));
      lastPaint=performance.now();
    }
  }
  return {runs,reused,elapsed,mean:elapsed/runs,batchSize,batches};
}
