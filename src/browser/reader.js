// A read-only view of the explicitly public Shrapnel files. A normal click
// stays in the current run. Modified clicks still open the raw source URL.
function bindReader() {
  const files=LAB.sources.filter(name=>name.endsWith('.shr'));
  const links=$$('a[href$=".shr.txt"]').filter(a=>files.includes(a.getAttribute('href').slice(1,-4)));
  if(!links.length)return;
  const dialog=el('dialog','reader');
  const picker=el('select','source-picker');
  picker.setAttribute('aria-label','Source file');
  for(const file of files)picker.add(new Option(file,file));
  const code=el('code');
  const view=el('pre','listing',code);
  view.tabIndex=0;
  const close=button('Close','reader-close',()=>dialog.close(),icon('close'));
  const status=el('span','sr-only');
  status.setAttribute('role','status');
  let timer;
  const copy=button('Copy code','reader-copy',async()=>{
    const file=picker.value;
    try {
      await navigator.clipboard.writeText(LAB.files[file]);
      if(file!==picker.value || !dialog.open)return;
      status.textContent='Code copied';
      copy.replaceChildren(icon('check'),'Copied');
    } catch {
      if(file!==picker.value || !dialog.open)return;
      const range=document.createRange();
      range.selectNodeContents(code);
      const selection=getSelection();
      selection.removeAllRanges();
      selection.addRange(range);
      status.textContent='Source selected. Use the copy command on your device.';
      copy.replaceChildren(icon('copy'),'Selected');
    }
    clearTimeout(timer);
    timer=setTimeout(reset,1600);
  },icon('copy'),'Copy');
  const save=button('Save file','reader-save',()=>saveFile(picker.value,LAB.files[picker.value]),icon('down'));
  save.title='Save file';
  const edit=el('a','reader-edit',icon('code'),'Edit');
  edit.setAttribute('aria-label','Edit in playground');
  edit.title='Edit in playground';
  dialog.setAttribute('aria-label','Shrapnel source');
  dialog.append(el('div','reader-head',icon('file'),picker,edit,copy,save,close),view,status);
  document.body.append(dialog);

  function reset() {
    clearTimeout(timer);
    status.textContent='';
    copy.replaceChildren(icon('copy'),'Copy');
  }
  function read() {
    reset();
    const source=LAB.files[picker.value];
    edit.hidden=!LAB.editable?.includes(picker.value) || isFile;
    if(!edit.hidden)edit.href='/lab/#edit/'+encodeURIComponent(picker.value);
    view.setAttribute('aria-label',picker.value);
    const lines=highlight(source);
    code.replaceChildren(...lines);
    view.scrollTop=view.scrollLeft=0;
    const stops=lines.filter(row=>$('.tok-arrow',row)?.textContent==='<-');
    for(const stop of stops)stop.classList.add('stop');
    if(stops.length && view.scrollHeight>view.clientHeight)
      view.scrollTop=Math.max(0,stops[0].offsetTop-view.clientHeight*.32);
  }
  picker.addEventListener('change',read);
  dialog.addEventListener('click',event=>{
    if(event.target!==dialog)return;
    const r=dialog.getBoundingClientRect();
    if(event.clientX<r.left||event.clientX>r.right||event.clientY<r.top||event.clientY>r.bottom)
      dialog.close();
  });
  dialog.addEventListener('close',()=>{if(!dialog.open){reset();code.replaceChildren();}});
  for(const a of links) {
    a.setAttribute('aria-haspopup','dialog');
    a.setAttribute('aria-label',a.textContent);
    a.addEventListener('click',event=>{
      if(event.defaultPrevented||event.button||event.metaKey||event.ctrlKey||event.altKey||event.shiftKey)return;
      event.preventDefault();
      // Safari may leave focus on the previous button after a pointer
      // click. Give the native dialog a visible focus target to return to.
      const previous=a.closest('dialog');
      if(previous)previous.close();
      else a.focus({preventScroll:true});
      picker.value=a.getAttribute('href').slice(1,-4);
      dialog.showModal();
      read();
    });
  }
}

// The illustration and the source are views of one run. Switching between
// them must not recreate the interpreter, change a result, or fetch a file.
function bindCode(controls,remember) {
  const sample=currentSection('code');
  const link=$(':scope > a[href="#code"]',incident);
  if(!sample||!link)return null;
  const slots=$$(':scope > .stack',sample).map(card=>{
    const state=el('span','reply');
    $('.label',card).append(state);
    return state;
  });
  const title=$('h2',sample);
  const label=link.textContent;
  const toggle=button(null,'view-code',()=>switchView(sample.hidden,true));
  toggle.setAttribute('aria-controls','code');
  const close=button('Show agent','hide-code',()=>{
    switchView(false,true);
    (toggle.hidden?$('.primary',controls):toggle).focus({preventScroll:true});
  },icon('close'));
  sample.setAttribute('aria-label','Shrapnel code');
  title.prepend(icon('file'));
  title.append(close);
  link.remove();
  $(':scope > .panel',incident).after(sample);
  controls.append(toggle);
  function switchView(code,user=false) {
    sample.hidden=!code;
    toggle.setAttribute('aria-expanded',String(code));
    toggle.replaceChildren(icon(code?'agent':'code'),code?'View agent':label);
    incident.dataset.view=code?'code':'agent';
    if(user)remember();
  }
  switchView(fragment==='code' || fragment==='code/crashed');
  return {
    get active(){return !sample.hidden;},
    paint(state) {
      toggle.hidden=state==='resumed'||state==='error';
      for(const reply of slots) {
        reply.textContent=state==='error'?'Unverified':state==='resumed'?'Reused':'Saved';
      }
    }
  };
}

for(const code of $$('#code pre code,#language pre code')) {
  const lines=code.textContent.split('\n');
  code.replaceChildren();
  for(const [index,line] of lines.entries()) {
    if(index)code.append('\n');
    code.append(...syntaxLine(line));
  }
}
bindReader();
