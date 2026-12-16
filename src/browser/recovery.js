// One checkpoint, no model host. The interpreter is the same verifier as
// 'recover --preview'. Only separately reviewed, static test modules can run.
const config=LAB.recovery;
const incident=currentSection(config.section);
const html=document.documentElement;
const isFile=!!LAB.wasm;
const sections=['local','language'];
const fragment=location.hash.slice(1);
if(!isFile && LAB.lab && /^(checkout|build|replay|benchmark|music|portable|intro)(\/|$)/.test(fragment))
  location.replace('/lab/'+location.hash);

function disclosure(id) {
  const content=currentSection(id);
  if(!content)return;
  const heading=$('h2',content);
  const dialog=el('dialog','details');
  const close=button('Close','dismiss',()=>dialog.close(),icon('close'));
  heading.id=id+'-title';
  dialog.setAttribute('aria-labelledby',heading.id);
  document.body.append(dialog);
  dialog.append(close,content);
  for(const link of $$('a[href="#'+id+'"]')) {
    link.setAttribute('aria-haspopup','dialog');
    link.addEventListener('click',event=>{
      if(event.ctrlKey||event.shiftKey||event.altKey||event.metaKey)return;
      event.preventDefault();
      dialog.showModal();
    });
  }
  for(const block of $$('pre',content)) {
    const source=block.textContent;
    const copy=button('Copy command','copy',async()=>{
      try {
        await navigator.clipboard.writeText(source);
        copy.replaceChildren(icon('check'));
        setTimeout(()=>copy.replaceChildren(icon('copy')),1400);
      } catch {
        const selection=window.getSelection();
        const range=document.createRange();
        range.selectNodeContents($('code',block));
        selection.removeAllRanges();selection.addRange(range);
      }
    },icon('copy'));
    if (id==='local')block.append(copy);
  }
  dialog.addEventListener('click',event=>{
    if(event.target!==dialog)return;
    const {left,right,top,bottom}=dialog.getBoundingClientRect();
    if(event.clientX<left||event.clientX>right||event.clientY<top||event.clientY>bottom)dialog.close();
  });
  if(fragment===id)dialog.showModal();
}

// Each cut carries the ID of an actual checkpoint block. The paper is a
// visual index, with the supplied code sample on its face. The compiler
// never includes the missing block in this document.
function makePaper(panel,checkpoint) {
  const ns='http://www.w3.org/2000/svg';
  function svg(tag,attrs={},...children) {
    const node=document.createElementNS(ns,tag);
    for(const [key,value] of Object.entries(attrs))node.setAttribute(key,value);
    node.append(...children);return node;
  }
  const ink='#211f1c',muted='#726d63',orange='#fc6026';
  const type=(x,y,size,label,fill=ink,extra={})=>svg('text',{x,y,'font-size':size,fill,...extra},label);
  const line=(y)=>svg('path',{d:'M24 '+y+'H494',stroke:ink,'stroke-width':1});
  const filename=$('.label',panel)?.textContent??config.agent;
  const original=$('code',panel)?.textContent??'';
  const header=type(24,28,16,'',ink,{'font-weight':800});
  const position=type(494,79,15,'',muted,{'text-anchor':'end'});
  const sheet=svg('svg',{viewBox:'0 0 720 457',class:'document','aria-hidden':'true',focusable:'false'});
  const base=svg('g',{id:'receipt'},
    svg('path',{d:'M0 0H520V352H0Z',fill:'#f2ede0'}),
    svg('path',{d:'M0 0H520V43H0Z',fill:orange}),
    header,
    type(494,27,14,checkpoint.digest.slice(0,10).toUpperCase(),ink,{'text-anchor':'end'}),
    type(24,79,15,'FILE',muted),type(105,79,17,filename,ink,{'font-weight':700}),
    position,line(96),
    line(265),type(24,296,14,'CHECKPOINT',muted),
    type(24,326,18,checkpoint.digest.slice(0,16),ink,{'font-weight':700})
  );
  // A small deterministic barcode comes from the actual digest.
  let x=326;
  for(const c of checkpoint.digest.slice(0,40)) {
    const w=Number.parseInt(c,16)%3+1;
    base.append(svg('rect',{x,y:286,width:w,height:42,fill:ink}));
    x+=4.2;
  }
  const code=svg('g',{'xml:space':'preserve'});
  function renderCode(delta,run,step) {
    // The static excerpt is for the torn sheet only. Read the original
    // file out of the verified state as soon as the run is reconstructed.
    const source=run?.state.files?.[run.call.args.source_id]?.fields.content??original;
    const lines=source.trimEnd().split('\n').slice(0,5);
    header.textContent=config.agent.toUpperCase()+'   /   '+(step||'Review').toUpperCase();
    position.textContent=run?'STEP '+pad(run.reused)+' / '+pad(config.steps):'— / '+pad(config.steps);
    code.replaceChildren();
    const before=delta?.before?.trim();
    const change=before?lines.findIndex(line=>line.includes(before)):-1;
    const rows=lines.flatMap((line,i)=>i!==change ? [{line,i}] : [
      {line,i,sign:'−'}, {line:line.replace(before,()=>delta.after),i,sign:'+'}
    ]);
    const h=rows.length>4?26:32;
    rows.forEach(({line,i,sign},index)=>{
      const y=190-(rows.length-1)*h/2+index*h;
      if(sign)code.append(svg('rect',{x:17,y:y-21,width:486,height:28,fill:sign==='+'?'#bee4b4':'#ffcbaf'}));
      code.append(type(28,y,15,sign||pad(i+1),sign?ink:muted),
        type(69,y,Math.min(19,655/Math.max(1,line.length)),line,ink,{'font-weight':sign?800:500}));
    });
  }
  renderCode(null);
  base.append(code);
  const whole=svg('use',{class:'whole',href:'#receipt'});
  const defs=svg('defs',{},base);
  const surface=svg('g',{transform:'translate(100 53)'});
  sheet.append(defs,surface);
  const count=checkpoint.hashes.length;
  const present=new Set(checkpoint.blocks.map(b=>b.index));
  const poses=[
    [-57,-6,-8],[4,24,6],[-12,-32,-5],[22,10,7],[-21,25,-6],
    [7,-21,5],[14,36,-5],[-18,-43,8],[26,25,7],[17,-7,5],[63,6,12]
  ];
  const boundary=i=>{
    const x=520*i/count;
    if(i===0||i===count)return [[x,0],[x,352]];
    const lean=12*Math.sin(i*36);
    return [[x-lean,0],[x+lean*.2,137],[x+lean*.2+2,138],[x+lean,352]];
  };
  const pieces=[];
  // Keep differently tilted shreds from occluding the empty slot entirely.
  for(let i=0;i<count;i++) {
    const a=boundary(i),b=boundary(i+1);
    const points=a.concat(b.reverse()).map(pt=>pt.join(',')).join(' ');
    const id='cut-'+i;
    const absent=!present.has(i);
    defs.append(svg('clipPath',{id},svg('polygon',{points})));
    if(absent)surface.append(svg('polygon',{points,class:'void'}));
    const piece=svg('g',{class:'piece'+(absent?' missing':''),'data-block':i},
      svg('g',{'clip-path':'url(#'+id+')'},svg('use',{href:'#receipt'})),
      svg('polygon',{points,fill:'none',stroke:'#2a221e','stroke-width':.6,'stroke-opacity':.38}));
    const pose=poses[Math.floor(i*poses.length/count)];
    piece.style.setProperty('--toss','translate('+pose[0]+'px,'+pose[1]+'px) rotate('+pose[2]+'deg)');
    piece.style.setProperty('--order',String((i*7)%11));
    pieces.push(piece);
  }
  for(const piece of pieces)surface.append(piece);
  surface.append(whole);
  return {sheet,renderCode};
}

function compare(checks,patched) {
  if(!Array.isArray(checks)||checks.length===0||checks.length!==patched.length)
    throw new Error('The test cases changed.');
  const rows=checks.map(({errors,actual,expected},i)=>{
    const after=patched[i];
    if(after.errors!==errors||after.expected!==expected||typeof expected!=='boolean'||
      typeof actual!=='boolean'||typeof after.actual!=='boolean') throw new Error('Invalid check.');
    return {errors,expected,before:actual===expected,after:after.actual===expected};
  });
  const table=el('table','cases');
  table.setAttribute('aria-label','Alert checks on the original and repaired copies');
  const heading=el('tr','',...['Errors','Expected','Original','Fix'].map(v=>el('th','',v)));
  table.append(el('thead','',heading));
  const body=el('tbody');
  const cell=pass=>el('td',pass?'pass':'fail',pass?'Pass':'Fail');
  for(const row of rows)body.append(el('tr','',el('th','',String(row.errors)),
    el('td','',row.expected?'Page':'Quiet'),cell(row.before),cell(row.after)));
  table.append(body);
  return {table,fixed:rows.every(row=>row.after) && rows.some(row=>!row.before),total:rows.length};
}

function mountRecovery() {
  const stack=$(':scope > .stack',incident), panel=$(':scope > .panel',incident);
  const badge=$('.badge',stack),heading=$('h2',stack),text=$('.text',stack);
  const action=$('.label',stack),caption=$('.caption',stack);
  const original=[badge,heading,text,action,caption].map(node=>node.textContent);
  const read=(node,selector)=>node && $(selector,node)?.textContent;
  const cards=$$('.stack',panel);
  const outcome=$('.notice',panel);
  const moments=Array.from({length:config.steps+1},(_,i)=>{
    const card=cards[i];
    return card?{
      label:read(card,'.badge'),title:read(card,'h2'),body:read(card,'.text'),action:read(card,'.label')
    }:{label:i===0?'Start':'Step '+i,title:config.agent,body:'',action:'Next step'};
  });
  const paper=makePaper(panel,LAB.checkpoint);
  const runtime=loadInterpreter().then(result=>({result}),error=>({error}));
  // These paths are fixed by the build, never by a reply or a query string.
  const tests=LAB.checks && !isFile ? Promise.all(['before','after'].map(version=>
    import('/checks/'+version+'/'+LAB.checks.test))).catch(()=>null) : null;
  const stage=el('label','paper',paper.sheet);
  const details=el('div','outcome');
  const primary=button(null,'primary',advance);
  primary.id=config.section+'-action';
  const reset=button('Start over','reset',restart,icon('reset'),'Start over');
  const controls=el('div','controls',primary,reset);
  const status=el('span','sr-only');
  status.setAttribute('role','status');
  const notice=el('div','notice stamp');
  const steps=el('div','steps');
  steps.setAttribute('role','group');
  steps.setAttribute('aria-label','Saved steps');
  moments.forEach((moment,index)=>{
    const item=button(moment.label,'step',()=>{
      if(active)return;
      try { select(index); } catch { stopped(); }
    },moment.label);
    steps.append(item);
  });
  badge.after(steps);
  action.replaceWith(details,controls);
  stack.append(status);
  panel.replaceChildren(stage,notice);
  let state='lost',restored,active=false,interpreter;
  function update(next,name,title,body,button,foot) {
    state=next;
    incident.dataset.step=next;
    badge.textContent=name;
    badge.hidden=state==='review';
    steps.hidden=state!=='review';
    heading.textContent=title;
    text.textContent=body;
    text.hidden=!body;
    caption.textContent=foot;
    status.textContent=title+' '+body+' '+foot;
    reset.hidden=state!=='review'||(!tests&&restored.reused===config.steps);
    if(state==='lost')stage.htmlFor=primary.id;
    else stage.removeAttribute('for');
    primary.setAttribute('aria-label',button);
    primary.replaceChildren(button,icon(state==='checked'||state==='broken'?'reset':'arrow'));
  }
  function verified(index) {
    const run=interpreter.recover(LAB.checkpoint,index);
    if(!run.verified||run.repaired_block!==config.omit||run.reused!==index)
      throw new Error('Incomplete recovery');
    if(index===config.steps&&run.wait.provider!=='approval')throw new Error('Missing review');
    return run;
  }
  function select(index,run=verified(index)) {
    const last=index===config.steps;
    restored=run;
    Array.from(steps.children).forEach((el,i)=>el.setAttribute('aria-pressed',String(i===index)));
    const moment=moments[index];
    const draft=last?run.wait.args:null;
    paper.renderCode(draft,run,moment.label);
    details.replaceChildren();
    let body=moment.body;
    if(last && typeof draft.before==='string' && typeof draft.after==='string') {
      // The visual diff has an exact text equivalent for screen readers.
      details.append(el('span','sr-only','Replace '+draft.before+' with '+draft.after));
    } else if(!last && index>0) {
      const answer=run.answers[index-1].value;
      const value=typeof answer.cause==='string'?answer.cause:JSON.stringify(answer);
      body='“'+value+'”';
    }
    const foot=index===0?'Before the first model call.':
      index+(index===1?' saved answer':' saved answers')+' reused. No new model calls.';
    update('review',moment.label,moment.title,body,
      last&&!tests?'Start over':moment.action,foot);
  }
  function restart() {
    if(active)return;
    restored=null;
    details.replaceChildren();
    notice.replaceChildren();
    paper.renderCode(null);
    update('lost',...original);
    primary.focus({preventScroll:true});
  }
  function stopped() {
    details.replaceChildren();
    paper.renderCode(null);
    update('broken','Stopped',state==='lost'?'Couldn’t verify the run.':'Couldn’t verify the fix.',
      'Nothing was changed. Reload to try again, or use the local command.',
      'Start over','');
  }
  async function advance() {
    if(active)return;
    if(state==='checked'||state==='broken'||state==='review'&&!tests&&restored.reused===config.steps)return restart();
    active=true;
    primary.setAttribute('aria-disabled','true');
    try {
      if(state==='lost') {
        const engine=await runtime;
        if(engine.error)throw engine.error;
        interpreter=engine.result;
        const run=verified(config.steps);
        incident.dataset.step='joining';
        primary.firstChild.textContent='Recovering…';
        if(!motion.matches)await new Promise(resolve=>setTimeout(resolve,650));
        select(config.steps,run);
      } else if(restored.reused<config.steps) {
        select(restored.reused+1);
      } else {
        const modules=await tests;
        if(!modules || !restored?.preview)throw new Error('Missing checks');
        const result=compare(modules[0].check(),modules[1].check());
        if(!result.fixed)throw new Error('The change did not fix every check.');
        details.replaceChildren(result.table);
        update('checked','Tested on a copy',read(outcome,'h2')||'All '+result.total+' checks pass.',
          read(outcome,'.text')||'',read(outcome,'.label')||'Replay','The original files are unchanged.');
        notice.append(icon('check'),result.total+' / '+result.total+' passed');
      }
    } catch {
      stopped();
    } finally {
      active=false;
      primary.removeAttribute('aria-disabled');
    }
  }
  update('lost',...original);
  runtime.then(engine=>{html.dataset.lab=engine.error?'unavailable':'ready';});
}

html.dataset.lab='loading';
sections.forEach(disclosure);
mountRecovery();
