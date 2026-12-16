// Give a coding agent an auditable task with all the files it needs.
// The author selects public, immutable inputs. Editor drafts stay private.
function mountPrompt({section,tasks}) {
  const panel=$('.panel',currentSection(section));
  const example=$('code',panel);
  const text=example.textContent;
  const label=$('.label',panel);
  const filesLabel=$('.caption',panel)??el('p','caption');
  const choices=el('div','choices');
  choices.setAttribute('role','group');
  choices.setAttribute('aria-label',label?.textContent??'Agent task');
  const buttons=tasks.map(({label},i)=>button('','choice',()=>choose(i),label));
  choices.append(...buttons);
  // Size the task and file list to their longest alternatives at this width.
  // The selected prompt alone is exposed to readers and the clipboard.
  const alternatives=(container,describe)=>{
    const items=tasks.map(task=>el('span','',describe(task)));
    container.classList.add('prompt-options');
    container.replaceChildren(...items);
    return items;
  };
  const descriptions=alternatives(example,task=>task.text??text);
  const filenames=alternatives(filesLabel,task=>task.files.length?'Includes '+task.files.join(', '):'');
  let body,selected;
  function choose(index) {
    const task=tasks[index];
    selected=index;
    for(const [i,b] of buttons.entries()) {
      b.setAttribute('aria-pressed',String(index===i));
      descriptions[i].hidden=filenames[i].hidden=index!==i;
    }
    const description=descriptions[index].textContent;
    body=[description,...task.files.map(name=>'--- '+name+' ---\n'+LAB.files[name].trimEnd())].join('\n\n')+'\n';
    restore();
  }
  const see=button('View full prompt','text-button',()=>view(false),'View full prompt',icon('arrow'));
  see.setAttribute('aria-haspopup','dialog');
  function view(select) {
    const area=el('textarea','edit-source prompt-text');
    area.readOnly=true;
    area.setAttribute('aria-label','Full agent prompt');
    area.value=body;
    const save=button('Save prompt','action',()=>saveFile(LAB.filename+'-prompt.txt',body),icon('down'),'Save prompt');
    const selectAll=()=>{area.focus();area.select()};
    const choose=button('Select all','action primary',selectAll,'Select all');
    const toolbar=el('div','prompt-actions',choose,save);
    const message=select?'The clipboard is unavailable. Copy the selected text or save the file.':
      'This is the exact task and source that will be copied.';
    showSheet('prompt-view','Agent prompt',el('p','sheet-description',message),area,toolbar);
    if(select)selectAll();
  }
  let reset;
  function restore() {
    clearTimeout(reset);
    send.replaceChildren(icon('copy'),'Copy agent prompt');
    status.textContent='';
  }
  const send=button('Copy agent prompt','action primary',async()=>{
    const request=selected;
    try {
      await navigator.clipboard.writeText(body);
      if(request!==selected)return;
      send.replaceChildren(icon('check'),'Copied');
      status.textContent='Agent prompt copied.';
      clearTimeout(reset);
      reset=setTimeout(restore,1500);
    } catch { if(request===selected)view(true) }
  },icon('copy'),'Copy agent prompt');
  const status=el('span','visually-hidden');
  status.setAttribute('role','status');
  panel.classList.add('prompt-panel');
  if(tasks.length>1) {
    if(label)label.replaceWith(choices);
    else panel.prepend(choices);
  }
  panel.append(filesLabel,el('div','prompt-actions',send,see,status));
  choose(0);
  return {restore:()=>choose(0)};
}
