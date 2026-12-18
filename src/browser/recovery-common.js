// One checkpoint, no model host. The interpreter is the same verifier as
// 'recover --preview'. Only separately reviewed, static test modules can run.
const config=LAB.recovery;
const incident=currentSection(config.section);
const html=document.documentElement;
const isFile=!!LAB.wasm;
const sections=['local','language'];
const fragment=location.hash.slice(1);
if(!isFile && (LAB.lab || $('a[href="/lab/"]')) && /^(checkout|build|replay|benchmark|music|portable|intro)(\/|$)/.test(fragment))
  location.replace('/lab/'+location.hash);

// Save the very recording this tab loaded, even after a disconnect or
// redeploy. Keep the ordinary URL for copying and opening in another tab.
const downloadName=config.download??'example.shrun';
for(const link of $$('a[href="/'+downloadName+'"]')) {
  link.addEventListener('click',event=>{
    if(event.defaultPrevented || event.button || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey)return;
    event.preventDefault();
    saveFile(downloadName,JSON.stringify(LAB.checkpoint),'application/octet-stream');
  });
}

// A tap in WebKit can leave focus on the enclosing checkpoint. Give the
// native dialog a control to restore. When one panel replaces another, the
// first close restores the original opener before the second panel opens.
function showDialog(dialog,opener) {
  const previous=opener?.closest('dialog');
  if(previous)previous.close();
  else opener?.focus({preventScroll:true});
  dialog.showModal();
}

// WebKit can mark restored focus as keyboard-visible even after a tap.
// Limit the styling hint to dialog interactions and clear it on any key.
document.addEventListener('pointerdown',event=>{
  html.toggleAttribute('data-pointer-dialog',!!event.target.closest('dialog,[aria-haspopup="dialog"]'));
},true);
document.addEventListener('keydown',()=>html.removeAttribute('data-pointer-dialog'),true);

function disclosure(id,onOpen) {
  const content=currentSection(id);
  if(!content)return;
  const heading=$('h2',content);
  if(!heading)return;
  const dialog=el('dialog','details');
  const close=button('Close','dismiss',()=>dialog.close(),icon('close'));
  heading.id=id+'-title';
  dialog.setAttribute('aria-labelledby',heading.id);
  document.body.append(dialog);
  dialog.append(close,content);
  function open(opener) {
    showDialog(dialog,opener);
    dialog.scrollTop=0;
    onOpen?.();
  }
  for(const link of $$('a[href="#'+id+'"]')) {
    // The CSS arrow is decoration, not part of the command's spoken name.
    link.setAttribute('aria-label',link.textContent);
    link.setAttribute('aria-haspopup','dialog');
    link.addEventListener('click',event=>{
      if(event.ctrlKey||event.shiftKey||event.altKey||event.metaKey)return;
      event.preventDefault();
      open(link);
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
  if(fragment===id&&id!=='result')open();
  return dialog;
}

function reviewedModules() {
  // The compiler verifies both static modules against the saved program
  // and the proposed edit. Recorded text never becomes executable code.
  return LAB.checks && !isFile ? Promise.all(['before','after'].map(version=>
    import('/checks/'+version+'/'+LAB.checks.test))).catch(()=>null) : null;
}

function verifyRecovery(session,index) {
  const run=session.recover(LAB.checkpoint,index);
  if(run.verified!==true||run.committed!==false||run.repaired_block!==config.omit||run.reused!==index)
    throw new Error('Incomplete recovery');
  if(index===config.steps&&run.wait?.provider!=='approval')throw new Error('Missing review');
  return run;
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
    el('td','',row.expected?'Alert':'Quiet'),cell(row.before),cell(row.after)));
  table.append(body);
  return {table,fixed:rows.every(row=>row.after) && rows.some(row=>!row.before),total:rows.length};
}
