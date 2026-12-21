// In a public practice room the user's tab is the host. Use the same session
// module as the Worker and an empty journal per page load. No network or disk.
const localSession = (() => {
  const {image,scenarios,recordings} = JSON.parse(document.getElementById('room-data').textContent);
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
    // Show only the user-facing summary of the same available action.
    // The source of truth for approval is still the session interpreter.
    comparison(review,choice) {
      if (review.author.id!=='Demo-agent' || !review.detail || !choice?.detail ||
          review.action!==choice.action || review.fields.length || choice.fields?.length) return;
      const same = review.detail===choice.detail;
      const details = el('dl','draft-details',
        el('div','draft-data',el('dt','','Original draft'),el('dd','',review.detail)));
      if (!same) details.append(el('div','current-data',el('dt','','Current details'),el('dd','',choice.detail)));
      const notice = el('div','notice danger',el('strong','','Approval blocked'));
      if (same) notice.append(el('p','text','The details still match, but something the draft relied on changed.'));
      notice.append(el('details','reason',el('summary','','Why was it blocked?'),el('p','text',review.reason)));
      return [details,notice];
    },
    async start() {
      if (location.protocol==='file:') document.getElementById('back').hidden = true;
      const buffer = Uint8Array.from(atob(document.getElementById('room-wasm').textContent),c=>c.charCodeAt(0));
      module = await WebAssembly.compile(buffer);
      run = open();
      // A link selects a checked, embedded example. Never read a file, URL
      // or untrusted history from the fragment, or replace a visitor's work.
      const sample = location.hash;
      const note = document.getElementById('practice-note');
      window.addEventListener('hashchange', () => {
        if (location.hash.startsWith('#run-') && location.hash !== sample) {
          note.textContent = 'Your work is still here. Refresh to open the other recording.';
        }
      });
      if (!sample.startsWith('#run-')) return;
      const name = sample.slice(5);
      if (!Object.hasOwn(recordings,name)) {
        note.textContent = 'Recording unavailable. This run starts at the beginning.';
        return;
      }
      const report = run(4,encoder.encode(recordings[name]));
      note.textContent = 'Replayed ' + report.events + (report.events === 1 ? ' step.' : ' steps.') +
        ' Refresh to return here.';
      return report;
    },
    async restore(file) {
      if (file.size > 8*1024*1024 + 64*1024) throw new Error('This recording exceeds the session size limit.');
      return run(4,new Uint8Array(await file.arrayBuffer()));
    },
    request(data,role) {
      const response = run(2,{body:JSON.stringify(data),authorization:'Bearer '+keys.get(role),json:true,clock:moment()});
      if (response.verify) return run(5,{});
      const {status,body} = response.reply;
      if (status >= 400) throw Object.assign(new Error(body.error),{code:body.code,field:body.field,current:body.revision});
      return body;
    }
  };
})();
