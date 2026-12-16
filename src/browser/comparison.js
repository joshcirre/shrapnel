// Fork from the last shared decision. Only the typed choices come from the
// manifest. Recompute both results locally and verify the agent sees them too.
function mountComparison(engine,sound,history) {
  const spec=LAB.comparison;
  const {file,section,before,after,metric,prefix,expected,retest}=spec;
  const play=engine.player(file);
  const at=before.length-1;
  const original=play({choose:before});
  const checkpoint=play({run:original.run,at},true);
  const last=original.history.at(-1);
  const next=spec.next;
  const panel=$('.panel',currentSection(section));
  const title=$('.heading',panel)??el('h2','heading',file);
  const badge=$('.badge',panel);
  const common=$('.label',panel)??el('span','label','Same starting point');
  const disclaimer=$('.caption',panel);
  const amount=value=>(prefix??'')+value.toLocaleString('en-US');
  let copy=null;

  function verify(frame,target,player=play) {
    const agent=player({run:frame.run},true);
    if(frame.metrics[metric]!==target || agent.metrics[metric]!==target)
      throw new Error('The comparison no longer matches the checked example.');
    return frame;
  }
  verify(original,expected[0]);

  function testChange() {
    // A saved run belongs to the exact program that produced it. Try its
    // typed decisions on the revised program instead of importing that run.
    const revised=engine.player(retest.file);
    const results=el('tbody');
    for(const run of [original,copy]) {
      const patched=verify(revised({choose:run.run.steps}),retest.target,revised);
      const label=el('th','',run.history.at(-1));
      label.scope='row';
      results.append(el('tr','',label,el('td','',amount(run.metrics[metric])),
        el('td','',icon('check'),amount(patched.metrics[metric]))));
    }
    const header=el('thead','',el('tr','',...['Choice','Before','After'].map(text=>el('th','',text))));
    const table=el('table','patch-results',el('caption','',metric),header,results);
    const read=button('','action',()=>readFromSheet(sheet,retest.file),icon('code'),'Read '+retest.file);
    const bar=el('div','prompt-actions',read);
    if(LAB.prompt) {
      const link=el('a','action primary','Build with AI',icon('arrow'));
      link.href='#'+LAB.prompt.section;
      link.addEventListener('click',()=>{
        workbench.prompt.restore();
        sheet.close('navigate');
      });
      bar.prepend(link);
    }
    const content=el('div','patch-body',el('p','sheet-description',retest.explanation),
      table,el('p','sheet-description','The original runs are unchanged. A person and an agent get the same totals.'),bar);
    const sheet=showSheet('patch-view','Testing the fix',content);
    sound.tick(4);
    history.add('Tested '+retest.file,section,()=>update(true));
  }

  function inspect() {
    const actions=el('div','choices');
    const data=el('pre','editor inspector');
    data.tabIndex=0;
    data.setAttribute('aria-label','Agent observation');
    const description=el('p','sheet-description',
      'Your agent gets the choices and their results as data. It can run either path from the same saved step.');
    const bar=el('div','comparison-switch',actions);
    const instructions=el('div','comparison-command');
    const content=el('div','agent-content',description,bar,data,instructions);
    const frames=[['Before',checkpoint],['Original',original]];
    if(copy)frames.push(['Your copy',copy]);
    const buttons=frames.map(([name],index)=>button(name,'choice',()=>select(index),name));
    actions.append(...buttons);
    function select(index) {
      const agent=play({run:frames[index][1].run},true);
      for(const [i,b] of buttons.entries())b.setAttribute('aria-pressed',String(i===index));
      data.replaceChildren(el('code','',...highlight(JSON.stringify(agent,null,2))));
      data.scrollTop=0;
      const filename=file.split('/').at(-1).slice(0,-4)+'-'+index+'.json';
      const save=button('Save run','action',()=>saveFile(filename,JSON.stringify(agent.run,null,2)+'\n','application/json'),
        icon('down'),'Save run');
      const command='shrapnel --app '+file+' play --agent --brief'+(agent.run.steps.length?' --from '+filename:'');
      const snippet=copyField('agent command',command,true);
      instructions.replaceChildren(snippet,save);
    }
    select(0);
    showSheet('agent-view','What the agent sees',content);
  }

  const heading=el('div','comparison-top',title,badge);
  const branch=(label,action,value)=>{
    const name=el('span','comparison-label',label);
    const total=el('strong','comparison-total',value);
    return el('div','comparison-path',name,el('span','comparison-action',action),
      total,el('span','comparison-metric',metric));
  };
  const first=branch('Original',last,amount(original.metrics[metric]));
  const second=branch('Your copy',next,'—');
  const outcome=$('.comparison-total',second);
  const root=el('div','comparison-root',icon('clock'),common);
  const paths=el('div','comparison-paths',first,second);
  const explain=el('p','comparison-explain');
  explain.setAttribute('role','status');
  const change=button('','action primary',event=>{
    if(copy && retest)return testChange();
    update(!copy,true,!!event.detail);
  });
  const reset=button('Start over','text-button comparison-reset',()=>{
    update(false,true);
    change.focus({preventScroll:true});
  },icon('reset'),'Start over');
  const agent=button('See agent view','text-button agent-data',inspect,icon('terminal'),'See agent view');
  agent.setAttribute('aria-haspopup','dialog');
  const actions=el('div','comparison-actions',change,reset,agent);
  function update(show,remember=false,animate=false) {
    // Fork by replaying the prefix of the original run. Neither branch can
    // supply its own saved rows, totals, labels or HTML.
    copy=show?verify(play({run:original.run,at,choose:[after]}),expected[1]):null;
    panel.dataset.compared=String(show);
    outcome.textContent=show?amount(copy.metrics[metric]):'—';
    change.replaceChildren(icon(show?(retest?'play':'reset'):'back'),show?(retest?.action??'Start over'):spec.action);
    change.classList.toggle('primary',!show || !!retest);
    reset.hidden=!show || !retest;
    if(show && retest)change.setAttribute('aria-haspopup','dialog');
    else change.removeAttribute('aria-haspopup');
    explain.textContent=show?spec.explanation:disclaimer?.textContent??'The original stays unchanged.';
    second.setAttribute('aria-label',show?'Your copy':'Your copy, not yet run');
    if(show)explain.setAttribute('aria-label',metric+' '+outcome.textContent+'. '+spec.explanation);
    else explain.removeAttribute('aria-label');
    if(remember) {
      sound.tick(show?3:-3);
      history.add(show?'Compared '+last+' and '+next:'Restored '+last,section,()=>update(show));
    }
    for(const a of outcome.getAnimations())a.cancel();
    if(animate && !motion.matches && show)
      outcome.animate([{opacity:.2,transform:'translateY(5px)'},{opacity:1,transform:'none'}],
        {duration:230,easing:'cubic-bezier(.2,.7,.2,1)'});
  }
  panel.classList.add('enhanced','comparison');
  panel.replaceChildren(heading,root,paths,explain,actions);
  update(false);
  return {restore:()=>update(false)};
}
