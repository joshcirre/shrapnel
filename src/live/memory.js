// In a public practice room the user's tab is the host. Use the same session
// module as the Worker and an empty journal per page load. No network or disk.
const localSession = (() => {
  const {image,scenarios} = JSON.parse(document.getElementById('room-data').textContent);
  const encoder = new TextEncoder();
  const decoder = new TextDecoder('utf-8',{fatal:true});
  // These disposable identities exercise the normal reviewer and agent paths.
  // Every visitor controls every role in their own simulation.
  const actors = {
    'Demo lead':['Lead','reviewer'], 'Demo teammate':['Maya','reviewer'],
    'Demo agent':['Demo-agent','agent'], 'Demo observer':['Observer','observer']
  };
  const keys = new Map();
  const members = JSON.stringify(Object.entries(actors).map(([name,[id,role]]) => {
    const key = Array.from(crypto.getRandomValues(new Uint8Array(32)),b=>b.toString(16).padStart(2,'0')).join('');
    keys.set(name,key);
    return {id,role,key,can_export:role==='reviewer'};
  }));
  let module, run;
  function open() {
    const wasm = new WebAssembly.Instance(module).exports;
    if (wasm.shrapnel_room_v1() !== 1) throw new Error('Use the matching session runtime.');
    function invoke(op,value) {
      const bytes = value instanceof Uint8Array ? value : encoder.encode(JSON.stringify(value));
      const pointer = wasm.input(bytes.length);
      if (!pointer) throw new Error('This step exceeds the local interpreter’s limit.');
      new Uint8Array(wasm.memory.buffer,pointer,bytes.length).set(bytes);
      const length = wasm.invoke(op);
      const result = JSON.parse(decoder.decode(new Uint8Array(wasm.memory.buffer,wasm.output(),length)));
      if (result.error) throw new Error(result.error);
      return result;
    }
    // Image compilation runs the declared scenarios before opening a room.
    invoke(0,{image,members});
    return invoke;
  }
  return {
    source:image.source,
    seed:image.seed,
    scenarios,
    async start() {
      if (location.protocol==='file:') document.getElementById('back').hidden = true;
      const buffer = Uint8Array.from(atob(document.getElementById('room-wasm').textContent),c=>c.charCodeAt(0));
      module = await WebAssembly.compile(buffer);
      run = open();
    },
    async restore(file) {
      if (file.size > 8*1024*1024 + 64*1024) throw new Error('This recording exceeds the session size limit.');
      return run(4,new Uint8Array(await file.arrayBuffer()));
    },
    request(data,role) {
      const response = run(2,{body:JSON.stringify(data),authorization:'Bearer '+keys.get(role),json:true});
      if (response.verify) return run(5,{});
      const {status,body} = response.reply;
      if (status >= 400) throw Object.assign(new Error(body.error),{code:body.code,field:body.field});
      return body;
    }
  };
})();
