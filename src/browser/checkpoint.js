// A shared run describes one of the public checkpoints, never a saved
// approval or arbitrary code. The recipient executes it again on their device.
function checkpointId() {
  const {original,fork}=LAB.replay;
  const name=workbench.run.fork && transport.step===transport.total ? fork.id : original;
  return name+'/'+transport.step;
}

function restoreCheckpoint(id,history) {
  const {original,fork,section}=LAB.replay;
  const [name,raw]=id.split('/');
  const index=Number(raw);
  if(!Number.isInteger(index)||index<0||index>transport.total||id!==name+'/'+index)return;
  const branch=name===fork?.id;
  if(branch?index!==transport.total:name!==original) return;
  const restore=()=>workbench.run.restore(branch,index);
  restore();
  history.add('Opened '+(branch?name+' fork':'checkpoint '+pad(index)),section,restore);
  currentSection(section).scrollIntoView({block:'start'});
}

function bindCheckpoints(visit) {
  for(const take of $$('a[href="/portable/"]')) {
    take.addEventListener('click',event=>{
      if(event.altKey || event.metaKey || event.shiftKey || event.ctrlKey) return;
      event.preventDefault();
      const id=checkpointId();
      saveCheckpoint(id===LAB.replay.original+'/'+transport.total?null:id,take);
    });
  }
  document.addEventListener('keydown',event=>{
    if(event.key!=='`' || $('dialog[open]') || event.altKey || event.ctrlKey || event.metaKey || event.repeat || event.isComposing)return;
    event.preventDefault();
    openCheckpoint();
  });
  const prefix='#'+LAB.replay.section+'/';
  function fromHash() {
    if(location.hash.startsWith(prefix))restoreCheckpoint(location.hash.slice(prefix.length),visit);
  }
  window.addEventListener('hashchange',fromHash);
  if(LAB.wasm && html.dataset.checkpoint && !location.hash) restoreCheckpoint(html.dataset.checkpoint,visit);
  else fromHash();
}

function command(id) {
  const {file,recording,fork}=LAB.replay;
  const [name,step]=id.split('/');
  const base='shrapnel --app '+file+' playback '+recording;
  if(name!==fork?.id)return base+' --through '+step;
  const answer=JSON.stringify(fork.answer).replaceAll("'", "'\\''");
  return base+' --through '+(transport.total-1)+" --answer '"+answer+"'";
}

let offlineTemplate=null;
async function saveCheckpoint(id,control) {
  if(control.getAttribute('aria-busy')==='true')return;
  control.setAttribute('aria-busy','true');
  try {
    if(!offlineTemplate) {
      const response=await fetch('/portable/',{credentials:'omit'});
      if(!response.ok) throw new Error('Couldn’t load the offline file.');
      offlineTemplate=await response.text();
    }
    // Only this fixed-format identifier changes. The script and stylesheet
    // keep their CSP hashes, and the embedded data stays untouched.
    const html=id ? offlineTemplate.replace('<html lang="en">','<html lang="en" data-checkpoint="'+id+'">') : offlineTemplate;
    if((id && html===offlineTemplate) || !html.includes('Content-Security-Policy'))
      throw new Error('The offline file is out of date. Reload the page and try again.');
    saveFile(LAB.filename+(id?'-'+id.replace('/','-'):'')+'.html',html,'text/html');
  } catch(error) {
    const status=el('p','download-error',error.message);
    status.setAttribute('role','alert');
    control.after(status);
    setTimeout(()=>status.remove(),6000);
  } finally {control.removeAttribute('aria-busy')}
}

function copyField(label,value,multiline=false) {
  const input=el(multiline?'textarea':'input','copy-value');
  input.value=value;
  input.readOnly=true;
  if(multiline) input.rows=value.length>90?3:2;
  input.setAttribute('aria-label',label);
  input.addEventListener('click',()=>input.select());
  const copy=button('Copy '+label,'icon-button',async()=>{
    try {
      await navigator.clipboard.writeText(value);
      copy.replaceChildren(icon('check'));
    } catch {
      input.focus();
      input.select();
      copy.replaceChildren(icon('copy'));
      copy.title='Selected for copying';
    }
    setTimeout(()=>{
      copy.replaceChildren(icon('copy'));
      copy.title='Copy '+label;
    },1500);
  },icon('copy'));
  copy.title='Copy '+label;
  return el('div','copy-field',input,copy);
}

function openCheckpoint() {
  if(!workbench.run || $('dialog[open]')) return;
  transport.move(transport.step);
  const id=checkpointId();
  const fork=id.split('/')[0]===LAB.replay.fork?.id;
  const result=runtime.run(transport.step,fork);
  const frame=fork?LAB.replay.fork.frame:LAB.replay.steps[transport.step];
  const target=frame.view.heading;
  const heading='Checkpoint '+pad(transport.step)+' · '+target;
  const note=el('p','sheet-description',LAB.wasm?
    'This copy runs offline. Save the program, seed and recording together to reproduce this step.':
    'Anyone with the link can replay this example on their device. It contains only the public sample and your choice. Approval always resets.');
  const body=el('div','checkpoint-body',note);
  if(!LAB.wasm) {
    const address=new URL('/',location.origin);
    address.hash=LAB.replay.section+'/'+id;
    const download=button('Download this checkpoint','action',()=>saveCheckpoint(id,download),icon('down'),'Download this checkpoint');
    body.append(copyField('checkpoint link',address.href),download);
  }
  const code=el('code','',...highlight(JSON.stringify(result,null,2)));
  const data=el('pre','editor inspector',code);
  data.tabIndex=0;
  data.setAttribute('aria-label','Interpreter result');
  const detail=el('details','checkpoint-details',
    el('summary','','Interpreter result · JSON'),data);
  body.append(el('h3','','Run beside the saved files'),copyField('command',command(id),true),detail);
  showSheet('machine',heading,body);
}
