function mountReplay(engine,transport,sound,history) {
  const panel=$('#replay .panel');
  const {recording}=engine;
  const [span,change]=recording.answers.map(answer=>answer.value);
  const names=['Incident','Trace','Release','Draft'];
  const hint=el('span','readout');
  hint.setAttribute('aria-hidden','true');
  $('#intro .sculpture')?.append(hint);
  const proof=button('','proof',()=>openCheckpoint(),icon('terminal'),el('span'),icon('arrow'));
  proof.title='See the exact replay command';
  proof.setAttribute('aria-haspopup','dialog');
  $('#intro .row').after(proof);
  const file=button('Open incident.shr','file-link',()=>openSource('incident.shr'),icon('file'),'incident.shr');
  const meta=el('span','meta',el('i','signal'),'Qwen3 4B · Recorded');
  const inspect=button('Share or inspect this checkpoint','icon-button inspect',()=>openCheckpoint(),icon(LAB.wasm?'terminal':'share'));
  describe(inspect,LAB.wasm?'Inspect this checkpoint':'Share or inspect this checkpoint');
  const bar=el('div','panel-bar',file,meta,inspect);
  const line=el('div','steps');
  line.setAttribute('role','group');
  line.setAttribute('aria-label','Recording checkpoints');
  const checkpoints=names.map((name,index)=>{
    const key=button('','checkpoint-button',e=>{
      if (!e.detail) transport.move(index);
      else transport.move(index,240);
    },el('span','point',index===0?icon('play'):String(index)),el('span','',name));
    key.addEventListener('keydown',event=>{
      if (event.key==='ArrowLeft'||event.key==='ArrowRight') {
        transport.key(event);
        checkpoints[transport.step].focus();
      }
    });
    return key;
  });
  line.append(...checkpoints);
  const content=el('div','stage');
  const title=el('h3','stage-heading');
  const message=el('p','stage-message');
  const iconBox=el('div','stage-indicator');
  const outcome=el('div','stage-outcome',iconBox,el('div','',title,message));
  const explanation=el('p','stage-note');
  const output=el('span','visually-hidden');
  output.setAttribute('role','status');
  let fork=false,approved=false,result=null,approval=null,lastStep=-1;
  const branch=button('', 'action primary',()=>{
    if (transport.step!==3) return transport.move(transport.step+1);
    setFork(!fork);
  });
  const approve=button('', 'action',()=>{
    if (transport.step!==3) return transport.move(3);
    transport.move(3);
    if(approved) {
      approval=null;
      render(3);
      return;
    }
    const pending=result.wait;
    const reviewed=engine.run(3,fork,pending);
    if (!reviewed.effects[0]?.preview || reviewed.wait) return;
    approval=pending;
    sound.tick(4);
    render(3);
  });
  const actions=el('div','stage-actions',branch,approve);
  content.append(outcome,explanation,actions,output);
  const reused=el('strong');
  const count=el('span');
  const audit=button('','audit',()=>openSource('incident.run.json'),
    el('span','',icon('reset'),reused,count),
    el('span','',el('strong','','0'),' new model calls'),icon('arrow'));
  audit.title='Inspect saved replies';
  audit.setAttribute('aria-haspopup','dialog');
  const shell=el('div','run-shell',line,content);
  panel.replaceChildren(bar,shell,audit);
  panel.classList.add('enhanced','run-panel');

  function render(step,stale=false) {
    result=engine.run(step,fork,step===3 ? approval:null);
    approved=result.wait==null;
    const isFork=fork && step===3;
    checkpoints.forEach((btn,i)=>{
      btn.dataset.state=i<step?'done':i===step?'active':'future';
      if(i===step)btn.setAttribute('aria-current','step');
      else btn.removeAttribute('aria-current');
      const point=btn.firstElementChild;
      point.replaceChildren(i<step?icon('check'):i===0?icon('play'):isFork && i===3?icon('fork'):String(i));
    });
    const draft=step===3 ? (approved ? result.effects[0].args:result.wait.args) : null;
    const specifics=[
      ['clock','Checkout timed out','A customer reached checkout at 14:06 UTC. The agent is about to inspect the trace.','No replies used yet. This is the starting state.','Start'],
      ['trace',span.name+' took '+span.ms.toLocaleString('en-US')+' ms',recording.answers[0].request.args.trace,
        'The interpreter matched the first request and reused its answer.','Trace · '+span.ms.toLocaleString('en-US')+' ms'],
      ['release','Identity '+change.version+' shipped four minutes earlier',recording.answers[1].request.args.releases,
        'Two replies are saved. The next decision is who should see the draft.','Release · '+change.version],
      [isFork?'fork':'route',isFork?'Fork · '+draft?.channel:'Draft for '+draft?.channel,draft?.body,
        approved?'Approved in this preview. No message was sent.':
        stale?'The old approval was rejected. This destination needs a fresh review.':
        isFork?'You replaced reply 3. The original draft for '+recording.wait.args.channel+' is unchanged.':
        'A person must approve this draft. This demo cannot send messages.',draft?.channel]
    ];
    const [symbol,heading,detail,note,mini]=specifics[step];
    iconBox.replaceChildren(icon(symbol));
    title.textContent=heading;
    message.textContent=detail;
    explanation.textContent=note;
    explanation.dataset.alert=stale?'true':'false';
    hint.textContent=mini;
    hint.dataset.step=String(step);
    const answers=result.reused===1?'reply':'replies';
    proof.querySelector('span').textContent=result.reused+' '+answers+' reused · 0 new model calls';
    reused.textContent=String(result.reused);
    count.textContent=result.reused===1?' answer reused':' answers reused';
    const label=step<3?'Next step':isFork?'Show original':'Fork to #checkout';
    branch.replaceChildren(icon(step<3?'arrow':isFork?'reset':'fork'),label);
    const action=step<3?'Skip to draft':approved?'Reset review':'Approve preview';
    approve.replaceChildren(icon(step<3?'play':approved?'reset':'check'),action);
    output.textContent=heading+'. '+note;
    panel.dataset.step=String(step);
    panel.dataset.fork=String(isFork);
    panel.dataset.approved=String(approved);
    lastStep=step;
  }
  function setFork(value,remember=true) {
    transport.move(3);
    const previous=approval;
    approval=null;
    fork=value;
    let stale=false;
    if(previous) {
      try { engine.run(3,fork,previous) }
      catch(error){ if(!/Review the current preview/.test(error.message)) throw error; stale=true }
    }
    render(3,stale);
    if(!remember) return;
    sound.tick(fork?4:1);
    history.add(fork?'Forked to #checkout':'Restored #identity','replay',()=>setFork(value,false));
    if(!motion.matches) outcome.animate([{opacity:.45,transform:'translateY(4px)'},{opacity:1,transform:'translateY(0)'}],
      {duration:215,easing:'ease-out'});
  }
  transport.subscribe((value,step)=>{
    if(lastStep!==step) {
      approval=null;
      render(step);
    }
  });
  return {
    restore(value=false,step=3){
      approval=null;
      fork=value;
      transport.move(step);
      render(step);
    },
    get fork(){return fork}
  };
}

function mountCompiler(engine,sound,history) {
  const panel=$('#language .panel');
  const source=LAB.files['notify.shr'];
  let current=source;
  const trigger=button('Edit the example','text-button edit-example',()=>openSource('notify.shr',current),
    'Edit the example',icon('arrow'));
  trigger.setAttribute('aria-haspopup','dialog');
  $('#language .stack a').replaceWith(trigger);
  const code=el('code');
  const editor=el('pre','editor',code);
  editor.tabIndex=0;
  editor.setAttribute('aria-label','Checked Shrapnel source');
  const label=button('Open notify.shr','file-link',()=>openSource('notify.shr'),icon('file'),'notify.shr');
  const status=el('div','compiler-result');
  status.setAttribute('role','status');
  const buttons=[['good','Original'],['permission','Remove permission'],['type','Change type']].map(([key,name])=>{
    const b=button(name,'choice',()=>select(key),name);
    b.dataset.test=key;
    return b;
  });
  const bar=el('div','panel-bar',label,el('div','choices',...buttons));
  panel.classList.add('enhanced','compiler');
  panel.replaceChildren(bar,editor,status);
  function select(key,remember=true) {
    const program=key==='permission'?source.replace(' needs Chat.post',''):
      key==='type'?source.replace('notify(body: Text)','notify(body: Int)'):source;
    current=program;
    let error=null;
    try {engine.check(program)} catch(e){error=e}
    const row=error?.location?.line;
    buttons.forEach(b=>b.setAttribute('aria-pressed',String(b.dataset.test===key)));
    panel.dataset.compile=error?'error':'ok';
    code.replaceChildren(...highlight(program,row));
    if(error) {
      const detail=error.message.split('In action notify: ').at(-1);
      const where=row?'Line '+row+' · ':'';
      status.replaceChildren(icon('close'),el('span','',el('strong','',where),detail),
        button('Fix code','fix',()=>{select('good');buttons[0].focus({preventScroll:true})},'Fix code',icon('reset')));
    } else status.replaceChildren(icon('check'),el('span','',el('strong','','Compiled'),' · Chat.post can run in preview.'));
    if(remember){
      sound.tick(error?-5:3);
      const item=key==='type'?'Changed the argument type':key==='permission'?'Removed Chat.post permission':'Restored compiler example';
      history.add(item,'language',()=>select(key,false));
    }
  }
  select('good',false);
  return {restore:()=>select('good',false)};
}

function mountBenchmark(engine,sound,history) {
  const panel=$('#benchmark .panel');
  let runs=100,busy=false,last=null;
  const format=(n,d=2)=>n.toLocaleString('en-US',{minimumFractionDigits:d,maximumFractionDigits:d});
  const display=ms=>ms===0?'0 ms (rounded)':ms<.01?'<0.01 ms':format(ms)+' ms';
  const output=el('div','results');
  output.setAttribute('role','status');
  const options=[100,1000].map(n=>button(null,'choice',()=>select(n),format(n,0)+' runs'));
  const bar=el('div','panel-bar',el('span','file-link',icon('clock'),'On this device'),el('div','choices',...options));
  const columns=el('div','bars');
  columns.setAttribute('aria-hidden','true');
  const batch=el('input');
  batch.type='range';
  batch.min='0';
  batch.setAttribute('aria-label','Inspect benchmark batches');
  const legend=el('span','batch-caption');
  const chart=el('div','plot',columns,batch,legend);
  function point(index) {
    if(!last)return;
    const i=clamp(index,0,last.batches.length-1);
    batch.value=String(i);
    const line=columns.children[i];
    const caption=line.dataset.label;
    batch.setAttribute('aria-valuetext',caption);
    legend.textContent=caption;
    $('.selected',columns)?.classList.remove('selected');
    line.classList.add('selected');
  }
  function summary() {
    if(!last)return;
    legend.textContent='Elapsed time · '+last.batchSize+' replays per bar';
    $('.selected',columns)?.classList.remove('selected');
  }
  for(const event of ['input','focus'])batch.addEventListener(event,()=>point(Number(batch.value)));
  batch.addEventListener('pointermove',e=>{
    if(!last || e.pointerType!=='mouse' || e.buttons) return;
    const bounds=columns.getBoundingClientRect();
    point(Math.floor((e.clientX-bounds.left)/bounds.width*last.batches.length));
  });
  // On touch screens a finger leaving the glass ends a selection. Only
  // restore the default legend when a hovering mouse actually moves away.
  batch.addEventListener('pointerup',e=>{
    if(e.pointerType!=='mouse')point(Number(batch.value));
  });
  batch.addEventListener('pointerleave',e=>{
    if(e.pointerType==='mouse' && document.activeElement!==batch)summary();
  });
  batch.addEventListener('blur',summary);
  const metric=el('strong');
  const caption=el('span','', 'per replay');
  const sub=el('span','detail');
  const stats=el('div','timing',el('span','',metric,caption),sub);
  const btn=button('', 'action primary',run);
  const download=button('Save results','text-button',()=>{
    if (last) saveFile('shrapnel-timings.json',JSON.stringify({
      program:'incident.shr', units:'milliseconds', modelCalls:0, ...last
    },null,2)+'\n','application/json');
  },'Save results',icon('down'));
  const buttons=el('div','stage-actions',btn,download);
  const view=el('div','bench-body',stats,chart,output,buttons);
  panel.classList.add('enhanced','performance');
  panel.replaceChildren(bar,view);
  function select(count) {
    if(busy) return;
    runs=count;
    options.forEach((b,i)=>b.setAttribute('aria-pressed',String(count===[100,1000][i])));
    last=null;
    metric.textContent=format(count*engine.total,0);
    caption.textContent='replies to verify';
    sub.textContent='WebAssembly';
    columns.replaceChildren();
    chart.hidden=true;
    btn.replaceChildren(icon('play'),'Run benchmark');
    download.hidden=true;
    output.textContent='Check '+format(runs,0)+' runs against the saved draft. No network requests during the test.';
  }
  function show(result,remember=true) {
    last=result;
    metric.textContent=result.elapsed===0?'0 ms':display(result.mean);
    caption.textContent=result.elapsed===0?'below timer resolution':'per replay';
    sub.textContent=display(result.elapsed)+' total';
    // Individual batches can be shorter than a browser clock tick.
    // Cumulative time shows the actual measured plateaus without inventing
    // sub-tick samples. The download retains all the raw batch means.
    let elapsed=0;
    chart.hidden=!result.elapsed;
    columns.replaceChildren(...result.batches.map((ms,i)=>{
      const bar=el('i');
      elapsed+=ms*result.batchSize;
      const n=(i+1)*result.batchSize;
      bar.style.height=(result.elapsed?100*elapsed/result.elapsed:0)+'%';
      bar.dataset.label=format(n,0)+' replays · '+display(elapsed)+' total';
      return bar;
    }));
    batch.max=String(result.batches.length-1);
    point(0);
    summary();
    output.replaceChildren(el('strong','',format(runs,0)+' verified'), ' · '+format(result.reused,0)+' replies reused · 0 new model calls');
    download.hidden=false;
    btn.replaceChildren(icon('reset'),'Run again');
    if(remember) history.add('Verified '+format(runs,0)+' replays','benchmark',()=>{select(result.runs);show(result,false)});
  }
  async function run() {
    if(busy)return;
    busy=true;
    btn.disabled=true;
    options.forEach(b=>b.disabled=true);
    download.hidden=true;
    btn.replaceChildren(icon('clock'),'Running…');
    output.textContent='Checking the original recording…';
    try {
      await new Promise(resolve=>setTimeout(resolve,0));
      const result=await measure(engine,runs,i=>{output.textContent=format(i,0)+' of '+format(runs,0)+' verified.'});
      show(result);
      sound.tick(5);
    } catch(error) {
      btn.replaceChildren(icon('reset'),'Try again');
      output.textContent=error.message;
    } finally {
      busy=false;
      btn.disabled=false;
      options.forEach(b=>b.disabled=false);
    }
  }
  select(100);
  return {restore:()=>select(100),get busy(){return busy}};
}
