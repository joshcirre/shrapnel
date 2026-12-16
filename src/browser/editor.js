function mountCompiler(engine,sound,history) {
  const {file,section,choices,success}=LAB.editor;
  const root=currentSection(section);
  const panel=$('.panel',root);
  const source=LAB.files[file];
  let current=source;
  const link=$$('.stack a',root).find(a=>!panel.contains(a) &&
    (a.dataset.source===file || a.getAttribute('href')==='/'+file+'.txt'));
  const invite=link?.textContent??'Edit the example';
  const trigger=button(invite,'text-button edit-example',()=>openSource(file,current),
    invite,icon('arrow'));
  trigger.setAttribute('aria-haspopup','dialog');
  const code=el('code');
  const editor=el('pre','editor',code);
  editor.tabIndex=0;
  editor.setAttribute('aria-label','Checked Shrapnel source');
  const label=button('Open '+file,'file-link',()=>openSource(file),icon('file'),file);
  const status=el('div','compiler-result');
  status.setAttribute('role','status');
  const buttons=choices.map(({label},index)=>button(label,'choice',()=>select(index),label));
  const bar=el('div','panel-bar',label,buttons.length>1?el('div','choices',...buttons):null);
  panel.classList.add('enhanced','compiler');
  panel.replaceChildren(bar,editor,status);
  if(link) link.replaceWith(trigger);
  else if(buttons.length===1)bar.append(trigger);
  else panel.after(trigger);
  function select(index,remember=true) {
    const choice=choices[index];
    current=choice.source??source;
    let error=null;
    try {engine.check(current)} catch(e){error=e}
    const row=error?.location?.line;
    buttons.forEach((b,i)=>b.setAttribute('aria-pressed',String(i===index)));
    panel.dataset.compile=error?'error':'ok';
    code.replaceChildren(...highlight(current,row));
    if(error) {
      const detail=error.message.split(/In action [\w.]+: /).at(-1);
      const where=row?'Line '+row+' · ':'';
      status.replaceChildren(icon('close'),el('span','',el('strong','',where),detail),
        button('Fix code','fix',()=>{select(0);buttons[0].focus({preventScroll:true})},'Fix code',icon('reset')));
    } else status.replaceChildren(icon('check'),el('span','',el('strong','','Compiled'),
      index===0 && success?' · '+success:''));
    if(remember){
      sound.tick(error?-5:3);
      history.add(choice.history,section,()=>select(index,false));
    }
  }
  select(0,false);
  return {restore:()=>select(0,false)};
}
