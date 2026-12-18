function showSheet(name,title,...nodes) {
  const dialog=el('dialog','sheet '+name);
  const close=button('Close','icon-button',()=>dialog.close(),icon('close'));
  const h=el('h2','',title);
  h.id='sheet-title';
  dialog.setAttribute('aria-labelledby',h.id);
  const head=el('div','sheet-top',h,close);
  dialog.append(head,...nodes);
  const origin=document.activeElement;
  document.body.append(dialog);
  let external=false;
  const outside=event=>{
    const r=dialog.getBoundingClientRect();
    return event.clientX<r.left || event.clientX>r.right || event.clientY<r.top || event.clientY>r.bottom;
  };
  dialog.addEventListener('pointerdown',e=>external=outside(e));
  dialog.addEventListener('click',e=>{if(external && e.target===dialog && outside(e))dialog.close()});
  dialog.addEventListener('close',()=>{
    dialog.remove();
    if (origin?.isConnected && !dialog.returnValue)origin.focus({preventScroll:true});
  },{once:true});
  dialog.showModal();
  close.focus({preventScroll:true});
  return dialog;
}

// A deep link selects an already published file. It cannot supply program
// text, grant capabilities, or load a new URL.
function openLinkedSource() {
  const file=LAB.sources.find(name=>name.endsWith('.shr') &&
    location.hash==='#edit/'+encodeURIComponent(name));
  if(file)openSource(file,LAB.files[file]);
}

// Wait until the old dialog has released focus and its labelled heading.
function readFromSheet(sheet,file) {
  sheet.addEventListener('close',()=>openSource(file),{once:true});
  sheet.close('source');
}

function openSource(initial,startEditing=null) {
  const drafts=new Map();
  if(startEditing!==null)drafts.set(initial,startEditing);
  const selector=el('select','file-select');
  selector.setAttribute('aria-label','Source file');
  for(const key of LAB.sources) selector.add(new Option(key,key));
  const code=el('code');
  const paper=el('pre','editor inspector',code);
  paper.tabIndex=0;
  const tab=el('div','sheet-files',icon('file'),selector);
  const error=el('p','tamper-note');
  error.setAttribute('role','status');
  let file=initial,content='',altered=false;
  const copy=button('', 'action',async()=>{
    try {
      await navigator.clipboard.writeText(content);
      copy.replaceChildren(icon('check'),'Copied');
    } catch {
      if(!editor.hidden) {
        editor.focus();
        editor.select();
      } else {
        const range=document.createRange();
        range.selectNodeContents(code);
        const selection=getSelection();
        selection.removeAllRanges();selection.addRange(range);
      }
      copy.replaceChildren('Selected');
    }
    setTimeout(()=>copy.replaceChildren(icon('copy'),'Copy'),1500);
  },icon('copy'),'Copy');
  const download=button('Save file','icon-button',()=>saveFile(file,content),icon('down'));
  describe(download,'Save file');
  const edit=button('', 'action',()=>mode(editor.hidden),'Edit');
  tab.append(edit,copy,download);
  const editor=el('textarea','edit-source');
  editor.maxLength=Math.max(16384,...LAB.sources.map(name=>LAB.files[name].length));
  editor.setAttribute('aria-label','Shrapnel source');
  editor.setAttribute('autocorrect','off');
  editor.setAttribute('autocapitalize','off');
  editor.setAttribute('autocomplete','off');
  editor.spellcheck=false;
  // Keep selection, IME, undo and accessibility in the native textarea. A
  // site can opt into the matching highlighted layer with its stylesheet.
  const mirror=el('pre','syntax-mirror');
  mirror.setAttribute('aria-hidden','true');
  mirror.hidden=true;
  const surface=el('div','edit-surface',mirror,editor);
  const sync=()=>{
    mirror.scrollTop=editor.scrollTop;
    mirror.scrollLeft=editor.scrollLeft;
  };
  function repaint() {
    if(mirror.hidden)return;
    const lines=editor.value.split('\n');
    const nodes=document.createDocumentFragment();
    for(const [index,line] of lines.entries()){
      if(index)nodes.append('\n');
      nodes.append(...syntaxLine(line));
    }
    mirror.replaceChildren(nodes);
    sync();
  }
  function styleEditor() {
    const color=getComputedStyle(surface).getPropertyValue('--shrapnel-highlight').trim()==='1';
    mirror.hidden=!color;
    if(color)editor.wrap='off';
    repaint();
  }
  // On a direct editor link WebKit can run the module before the stylesheet
  // applies. Recheck only the presentation, preserving the draft and selection.
  if(document.readyState!=='complete')window.addEventListener('load',()=>{
    if(surface.isConnected&&!editor.hidden&&mirror.hidden)styleEditor();
  },{once:true});
  editor.addEventListener('scroll',sync,{passive:true});
  editor.addEventListener('compositionstart',()=>surface.classList.add('composing'));
  editor.addEventListener('compositionend',()=>{
    surface.classList.remove('composing');
    repaint();
  });
  const status=el('div','check-status');
  status.setAttribute('role','status');
  const reset=button('Reset','text-button',()=>{
    content=editor.value=LAB.files[file];
    drafts.delete(file);
    repaint();
    check();
    editor.focus();
  },icon('reset'),'Reset');
  const submit=button('Check code','action primary',()=>check(true),icon('check'),'Check code');
  submit.title='Check code with Ctrl or Command + Enter';
  const control=el('div','check-actions',reset,submit);
  const controls=el('div','edit-actions',status,control);
  function check(manual=false) {
    try {
      const {workspace,grants}=runtime.check(editor.value);
      status.dataset.state='ok';
      status.replaceChildren(el('strong','',workspace+' compiled. '),
        grants.length?'Needs '+grants.join(', ')+'.':'No capabilities required.');
      if(manual)sound.tick(3);
    } catch(e) {
      status.dataset.state='error';
      status.textContent=e instanceof WebAssembly.RuntimeError?'This source exceeded the local compiler’s limits.':e.message;
      if(manual) {
        sound.tick(-4);
        if(e.location) {
          const lines=editor.value.split('\n');
          const index=e.location.line-1;
          const offset=lines.slice(0,index).reduce((n,line)=>n+line.length+1,0);
          const column=[...lines[index]].slice(0,e.location.column-1).join('').length;
          editor.focus({preventScroll:true});
          editor.setSelectionRange(offset+column,offset+lines[index].length);
        }
      }
    }
    reset.disabled=content===LAB.files[file];
  }
  function mode(editing) {
    edit.hidden=!runtime || !file.endsWith('.shr');
    paper.hidden=editing;
    surface.hidden=editor.hidden=controls.hidden=!editing;
    edit.textContent=editing?'View':'Edit';
    if(editing) {
      editor.value=content;
      editor.scrollTop=editor.scrollLeft=0;
      styleEditor();
      check();
      editor.focus({preventScroll:true});
    } else code.replaceChildren(...highlight(content));
  }
  editor.addEventListener('input',()=>{
    content=editor.value;
    repaint();
    drafts.set(file,content);
    reset.disabled=content===LAB.files[file];
    if(status.dataset.state==='modified') return;
    status.dataset.state='modified';
    status.textContent='Edits stay here until you close this panel. Save a copy to keep them.';
  });
  editor.addEventListener('keydown',e=>{
    if(e.key==='Enter' && (e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      check(true);
    }
  });
  const spec=LAB.replay;
  const change=spec?.change;
  const mutate=button(change?.label,'text-button',()=>{
    if(!runtime || !change) return;
    if(altered) return select(spec.seed);
    select(spec.seed);
    content=change.seed;
    altered=true;
    code.replaceChildren(...highlight(content,change.line));
    let outcome='The altered request was unexpectedly accepted.';
    try {runtime.checkSeed(content)}
    catch(e) { outcome=e.message+' · '+change.note }
    error.textContent=outcome;
    error.hidden=false;
    mutate.replaceChildren(icon('reset'),'Restore input');
    mutate.setAttribute('aria-label','Restore input');
    sound.tick(-4);
  },change?.label,icon('arrow'));
  const note=el('div','tamper',el('span','','Would the recording still match?'),mutate);
  function select(key) {
    file=key;
    selector.value=key;
    altered=false;
    content=drafts.get(file)??LAB.files[file];
    mode(false);
    paper.setAttribute('aria-label',file+' source');
    paper.scrollTop=paper.scrollLeft=0;
    note.hidden=!runtime || !change || ![spec.recording,spec.seed].includes(file);
    mutate.replaceChildren(change?.label,icon('arrow'));
    if(change)mutate.setAttribute('aria-label',change.label);
    error.hidden=true;
  }
  selector.addEventListener('change',()=>select(selector.value));
  select(initial);
  showSheet('source','Source files',tab,paper,surface,controls,error,note);
  if(startEditing!==null)mode(true);
}

function openHelp() {
  const keys=el('dl','shortcuts');
  const rows=[];
  if(LAB.replay) rows.push(['←  →','Move one step on the timeline']);
  if(LAB.timeline) rows.push(['Space','Play or pause a focused transport button']);
  rows.push(['⌘ / Ctrl ↵','Check edited Shrapnel code in the source panel']);
  if(LAB.replay)rows.push(['`','See the native command and the interpreter’s reply']);
  rows.push(['Escape','Close the open panel'],['?','Show this guide'],...LAB.shortcuts);
  if(LAB.history) rows.push(['History','Revisit a previous step from the footer']);
  for(const [binding,detail] of rows) keys.append(el('dt','',binding),el('dd','',detail));
  showSheet('help','Things to try',keys);
}
