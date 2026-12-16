// All source and responses are rendered as text nodes. Nothing in a
// recording is interpreted as markup or executed as a script.
function highlight(text,badLine=null) {
  const keywords=new Set('action workspace screen section view provide needs effect emit expose let workflow fn if enum struct table await return model true false preview approval cli web'.split(' '));
  return text.replace(/\n$/,'').split('\n').map((line,i)=>{
    const item=el('span',badLine===i+1?'line invalid':'line');
    item.dataset.line=i+1;
    const tokens=line.match(/"([^"\\]|\\.)*"|\/\/.*|[A-Za-z_]\w*|\d+|\s+|./g) || [];
    for(const word of tokens) {
      const kind=word.startsWith('//')?'comment':word.startsWith('"')?'string':
        /^[A-Z]/.test(word)?'type':/^\d/.test(word)?'number':keywords.has(word)?'keyword':'';
      item.append(kind?el('span',kind,word):word);
    }
    if(!tokens.length) item.append(' ');
    return item;
  });
}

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

function openSource(initial,startEditing=null) {
  const drafts=new Map();
  if(startEditing!==null)drafts.set(initial,startEditing);
  const selector=el('select','file-select');
  selector.setAttribute('aria-label','Source file');
  for(const key of Object.keys(LAB.files)) selector.add(new Option(key==='method'?'method.txt':key,key));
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
  const download=button('Save file','icon-button',()=>saveFile(file==='method'?'method.txt':file,content),icon('down'));
  describe(download,'Save file');
  const edit=button('', 'action',()=>mode(editor.hidden),'Edit');
  tab.append(edit,copy,download);
  const editor=el('textarea','edit-source');
  editor.maxLength=16384;
  editor.setAttribute('aria-label','Shrapnel source');
  editor.setAttribute('autocorrect','off');
  editor.setAttribute('autocapitalize','off');
  editor.setAttribute('autocomplete','off');
  editor.spellcheck=false;
  const status=el('div','check-status');
  status.setAttribute('role','status');
  const reset=button('Reset','text-button',()=>{
    content=editor.value=LAB.files[file];
    drafts.delete(file);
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
    editor.hidden=controls.hidden=!editing;
    edit.textContent=editing?'View':'Edit';
    if(editing) {
      editor.value=content;
      editor.scrollTop=0;
      check();
      editor.focus({preventScroll:true});
    } else code.replaceChildren(...highlight(content));
  }
  editor.addEventListener('input',()=>{
    content=editor.value;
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
  const mutate=button('Change a timing by 1 ms','text-button',()=>{
    if(!runtime) return;
    if(altered) return select('incident.seed.json');
    select('incident.seed.json');
    const seed=JSON.parse(content);
    const original=seed.incidents[0].trace;
    seed.incidents[0].trace=original.replace('4810 ms','4811 ms');
    content=JSON.stringify(seed,null,2)+'\n';
    altered=true;
    code.replaceChildren(...highlight(content,content.split('\n').findIndex(s=>s.includes('4811 ms'))+1));
    let outcome='The altered request was unexpectedly accepted.';
    try {runtime.checkSeed(content)}
    catch(e) { outcome=e.message+' · The saved answer no longer matches the trace.' }
    error.textContent=outcome;
    error.hidden=false;
    mutate.replaceChildren(icon('reset'),'Restore input');
    mutate.setAttribute('aria-label','Restore input');
    sound.tick(-4);
  },'Change a timing by 1 ms',icon('arrow'));
  const note=el('div','tamper',el('span','','Would the recording still match?'),mutate);
  function select(key) {
    file=key;
    selector.value=key;
    altered=false;
    content=drafts.get(file)??LAB.files[file];
    mode(false);
    paper.setAttribute('aria-label',file+' source');
    paper.scrollTop=paper.scrollLeft=0;
    note.hidden=!runtime || !['incident.run.json','incident.seed.json'].includes(file);
    mutate.replaceChildren('Change a timing by 1 ms',icon('arrow'));
    mutate.setAttribute('aria-label','Change a timing by 1 ms');
    error.hidden=true;
  }
  selector.addEventListener('change',()=>select(selector.value));
  select(initial);
  showSheet('source','Source files',tab,paper,editor,controls,error,note);
  if(startEditing!==null)mode(true);
}

function openHelp() {
  const keys=el('dl','shortcuts');
  for(const [binding,detail] of [
    ['←  →','Move one step with the cube or timeline in focus'],
    ['Space','Play or pause a focused transport button'],
    ['⌘ / Ctrl ↵','Check edited Shrapnel code in the source panel'],
    ['`','See the native command and the interpreter’s reply'],
    ['Escape','Close the open panel'],
    ['?','Show this guide'],
    ['Logo','Find the rewind symbol inside the cube'],
    ['Rewind','Click the word in the headline to rewind'],
    ['+1 ms','Open the recording and change one timing'],
    ['History','Revisit a fork, code change or measurement from the footer']
  ]) keys.append(el('dt','',binding),el('dd','',detail));
  showSheet('help','Things to try',keys);
}

function createVisit() {
  // This short, in-memory UI history is local to this tab. Older branches
  // stay reachable when a different interaction follows a restored step.
  const entries=[{name:'Original page',section:'intro',parent:null}];
  let current=0;
  const counter=el('span','visit-count','0');
  const history=button('','text-button history',show,icon('clock'),'History',counter);
  history.setAttribute('aria-haspopup','dialog');
  history.title='Visit history';
  $('.footer').append(history);
  function update() {counter.textContent=String(entries.length-1)}
  function visit(index) {
    if (workbench.bench.busy) return;
    current=index;
    const chain=[];
    for(let i=index;i>0;i=entries[i].parent) chain.push(entries[i]);
    workbench.run.restore();workbench.code.restore();workbench.bench.restore();
    // The latest setting for each independent example completely describes its state.
    const seen=new Set();
    for(const event of chain) if(!seen.has(event.section)) {
      seen.add(event.section);
      event.restore();
    }
    const section=currentSection(entries[index].section);
    section.focus({preventScroll:true});
    section.scrollIntoView({block:'start'});
  }
  function show() {
    const explanation=el('p','sheet-description',
      'This tab keeps forks, compiler checks and benchmarks in memory. Revisit a step to try another path. Approvals reset.');
    const log=el('ol','history-log');
    const dialog=showSheet('visit','Visit history',explanation,log);
    entries.forEach((entry,i)=>{
      const fork=entry.parent!=null && entry.parent!==i-1;
      const b=button('', 'history-row',()=>{
        if(workbench.bench.busy)return;
        dialog.close('restore');
        visit(i);
      },el('span','index',pad(i)),el('span','',entry.name,fork?el('small','','From step '+pad(entry.parent)):null),
      i===current?el('span','current','Current'):icon('arrow'));
      log.append(el('li','',b));
    });
    log.lastElementChild?.scrollIntoView({block:'nearest'});
  }
  return {add(name,section,restore){
    entries.push({name,section,restore,parent:current});
    current=entries.length-1;
    update();
  }};
}
