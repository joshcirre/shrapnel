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

function mountBenchmark(engine,sound,history) {
  const {section,runs:counts}=LAB.benchmark;
  const target=LAB.replay.steps.at(-1).name.toLowerCase();
  const panel=$('.panel',currentSection(section));
  let runs=counts[0],busy=false,last=null;
  const format=(n,d=2)=>n.toLocaleString('en-US',{minimumFractionDigits:d,maximumFractionDigits:d});
  const display=ms=>ms===0?'0 ms (rounded)':ms<.01?'<0.01 ms':format(ms)+' ms';
  const duration=ms=>ms>=1?display(ms):ms<.0001?'<0.1 µs':format(ms*1000,1)+' µs';
  const output=el('div','results');
  output.setAttribute('role','status');
  const options=counts.map(n=>button(null,'choice',()=>select(n),format(n,0)+' runs'));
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
  const caption=el('span');
  const sub=el('span','detail');
  const stats=el('div','timing',el('span','',metric,caption),sub);
  const btn=button('', 'action primary',run);
  const download=button('Save results','text-button',()=>{
    if (last) saveFile(LAB.filename+'-timings.json',JSON.stringify({
      program:LAB.replay.file, units:'milliseconds', modelCalls:0, ...last
    },null,2)+'\n','application/json');
  },'Save results',icon('down'));
  const buttons=el('div','stage-actions',btn,download);
  // Results expand below the controls, keeping the next run under the pointer.
  const view=el('div','bench-body',stats,output,buttons,chart);
  let trial=null,details=null;
  if (LAB.replay.trial) {
    trial=mountReviewTrial(engine,sound,remember);
    const title=el('summary','',icon('clock'),'Measure replay speed',icon('plus'));
    details=el('details','timing-details',title,bar,view);
    panel.replaceChildren(trial.header,trial.body,details);
  } else panel.replaceChildren(bar,view);
  panel.classList.add('enhanced','performance');
  function remember(name) {
    const fixed=trial?.fixed,open=details?.open,count=runs,result=last;
    history.add(name,section,()=>{
      trial?.restore(fixed);
      if(details)details.open=open;
      select(count);
      if(result)show(result,false);
    });
  }
  function select(count) {
    if(busy) return;
    runs=count;
    options.forEach((b,i)=>b.setAttribute('aria-pressed',String(count===counts[i])));
    last=null;
    metric.textContent=format(count,0);
    caption.textContent='checks';
    sub.textContent=engine.total+' saved '+(engine.total===1?'answer':'answers');
    columns.replaceChildren();
    chart.hidden=true;
    btn.replaceChildren(icon('play'),'Run benchmark');
    download.hidden=true;
    output.textContent='Each run must reproduce the original '+target+' from the saved answers.';
  }
  function show(result,save=true) {
    last=result;
    metric.textContent=result.elapsed===0?'0 ms':display(result.elapsed);
    caption.textContent='for '+format(runs,0)+' checks';
    sub.textContent=result.elapsed===0?'below timer resolution':duration(result.mean)+' each';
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
    output.replaceChildren(el('strong','','All '+format(runs,0)+' checks passed.'),' Shrapnel made no new AI calls.');
    download.hidden=false;
    btn.replaceChildren(icon('reset'),'Run again');
    if(save) remember('Verified '+format(runs,0)+' replays');
  }
  async function run() {
    if(busy)return;
    busy=true;
    btn.disabled=true;
    if(trial)trial.action.disabled=true;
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
      if(trial)trial.action.disabled=false;
      options.forEach(b=>b.disabled=false);
    }
  }
  select(counts[0]);
  return {restore(){
    select(counts[0]);
    trial?.restore(false);
    if(details)details.open=false;
  },get busy(){return busy}};
}
