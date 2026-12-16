function mountReplay(engine,transport,sound,history) {
  const {section,file:program,recording,model,steps,fork:branchSpec,restore}=LAB.replay;
  const panel=$('.panel',currentSection(section));
  const total=engine.total;
  const names=steps.map(s=>s.name);
  const hero=LAB.timeline && currentSection(LAB.timeline.section);
  const hint=el('span','readout');
  hint.setAttribute('aria-hidden','true');
  hero?.querySelector('.sculpture')?.append(hint);
  const proof=button('','proof',()=>openCheckpoint(),icon('terminal'),el('span'),icon('arrow'));
  proof.title='See the exact replay command';
  proof.setAttribute('aria-haspopup','dialog');
  if (LAB.timeline?.instrument) currentSection(section).querySelector('.stack')?.append(proof);
  else hero?.querySelector('.row')?.after(proof);
  const file=button('Open '+program,'file-link',()=>openSource(program),icon('file'),program);
  const meta=el('span','meta',el('i','signal'),model?model+' · Recorded':'Recorded');
  const inspect=button('Share or inspect this checkpoint','icon-button inspect',()=>openCheckpoint(),icon(LAB.wasm?'terminal':'share'));
  describe(inspect,LAB.wasm?'Inspect this checkpoint':'Share or inspect this checkpoint');
  const bar=el('div','panel-bar',file,meta,inspect);
  const line=el('div','steps');
  line.setAttribute('role','group');
  line.setAttribute('aria-label','Recording checkpoints');
  line.style.setProperty('--steps',String(names.length));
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
  const parentHeading=$$('.heading',currentSection(section)).some(h=>!panel.contains(h));
  const title=el(parentHeading?'h3':'h2','stage-heading');
  const message=el('p','stage-message');
  const iconBox=el('div','stage-indicator');
  const outcome=el('div','stage-outcome',iconBox,el('div','',title,message));
  const explanation=el('p','stage-note');
  const output=el('span','visually-hidden');
  output.setAttribute('role','status');
  let fork=false,approved=false,result=null,approval=null,lastStep=-1;
  const branch=button('', 'action primary',()=>{
    if (transport.step!==total) return transport.move(transport.step+1);
    setFork(!fork);
  });
  const approve=button('', 'action',()=>{
    if (transport.step!==total) return transport.move(total);
    transport.move(total);
    if(approved) {
      approval=null;
      render(total);
      return;
    }
    const pending=result.wait;
    const reviewed=engine.run(total,fork,pending);
    if (reviewed.wait || reviewed.effects.some(e=>!e.preview)) return;
    approval=pending;
    sound.tick(4);
    render(total);
  });
  const actions=el('div','stage-actions',branch,approve);
  content.append(outcome,explanation,actions,output);
  const reused=el('strong');
  const count=el('span');
  const audit=button('','audit',()=>openSource(recording),
    el('span','',icon('reset'),reused,count),
    el('span','',el('strong','','0'),' new model calls'),icon('arrow'));
  audit.title='Inspect saved replies';
  audit.setAttribute('aria-haspopup','dialog');
  const shell=el('div','run-shell',line,content);
  panel.replaceChildren(bar,shell,audit);
  panel.classList.add('enhanced','run-panel');

  function render(step,stale=false) {
    result=engine.run(step,fork,step===total ? approval:null);
    approved=result.wait==null;
    const isFork=fork && step===total;
    checkpoints.forEach((btn,i)=>{
      btn.dataset.state=i<step?'done':i===step?'active':'future';
      if(i===step)btn.setAttribute('aria-current','step');
      else btn.removeAttribute('aria-current');
      const point=btn.firstElementChild;
      point.replaceChildren(i<step?icon('check'):i===0?icon('play'):isFork && i===total?icon('fork'):String(i));
    });
    const frame=isFork?branchSpec.frame:steps[step];
    const view=approved?frame.approved:stale?frame.stale:frame.view;
    const symbol=isFork?'fork':frame.icon;
    const {heading,text:detail='',caption:note='',label:mini=heading}=view;
    iconBox.replaceChildren(icon(symbol));
    title.textContent=heading;
    message.textContent=detail;
    explanation.textContent=note;
    explanation.dataset.alert=String(['warning','danger'].includes(view.tone));
    hint.textContent=mini;
    hint.dataset.step=String(step);
    const answers=result.reused===1?'reply':'replies';
    proof.querySelector('span').textContent=result.reused+' '+answers+' reused · 0 new model calls';
    reused.textContent=String(result.reused);
    count.textContent=result.reused===1?' answer reused':' answers reused';
    branch.hidden=step===total && !branchSpec;
    const label=step<total?'Next step':isFork?'Show original':branchSpec?.label;
    branch.replaceChildren(icon(step<total?'arrow':isFork?'reset':'fork'),label??'');
    const action=step<total?'Skip to '+names[total].toLowerCase():approved?'Reset review':'Approve preview';
    approve.replaceChildren(icon(step<total?'play':approved?'reset':'check'),action);
    output.textContent=heading+'. '+note;
    panel.dataset.step=String(step);
    panel.dataset.fork=String(isFork);
    panel.dataset.approved=String(approved);
    lastStep=step;
  }
  function setFork(value,remember=true) {
    transport.move(total);
    const previous=approval;
    approval=null;
    fork=value;
    let stale=false;
    if(previous) {
      try { engine.run(total,fork,previous) }
      catch(error){ if(!/Review the current preview/.test(error.message)) throw error; stale=true }
    }
    render(total,stale);
    if(!remember) return;
    sound.tick(fork?4:1);
    history.add(fork?branchSpec.history:restore,section,()=>setFork(value,false));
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
    restore(value=false,step=total){
      approval=null;
      fork=value;
      transport.move(step);
      render(step);
    },
    get fork(){return fork}
  };
}
