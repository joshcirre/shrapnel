// A shared run describes one of the public checkpoints, never a saved
// approval or arbitrary code. The recipient executes it again on their device.
function checkpointId() {
  return workbench.run.fork && transport.step===3 ? 'checkout/3' : 'identity/'+transport.step;
}

function restoreCheckpoint(id,history) {
  if(!/^(?:identity\/[0-3]|checkout\/3)$/.test(id)) return;
  const [team,step]=id.split('/');
  const restore=()=>workbench.run.restore(team==='checkout',Number(step));
  restore();
  history.add('Opened '+(team==='checkout'?'the Checkout fork':'checkpoint '+pad(step)),'replay',restore);
  currentSection('replay').scrollIntoView({block:'start'});
}

function command(id) {
  const base='./shr --app website/incident.shr playback website/incident.run.json';
  if(id==='checkout/3') return base+` --through 2 --answer '{"team":"Checkout"}'`;
  return base+' --through '+id.at(-1);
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
    // Only this fixed-format identifier changes. The CSP hashes still
    // cover the entire script, stylesheet, interpreter and recording.
    const html=id ? offlineTemplate.replace('<html lang="en">','<html lang="en" data-checkpoint="'+id+'">') : offlineTemplate;
    if((id && html===offlineTemplate) || !html.includes('Content-Security-Policy'))
      throw new Error('The offline file is out of date. Reload the page and try again.');
    saveFile(id?'shrapnel-'+id.replace('/','-')+'.html':'shrapnel.html',html,'text/html');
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
  if(!workbench || $('dialog[open]')) return;
  transport.move(transport.step);
  const id=checkpointId();
  const fork=id==='checkout/3';
  const result=runtime.run(transport.step,fork);
  const target=transport.step===3 ? 'Draft for '+result.wait.args.channel : result.wait.effect+' pending';
  const heading='Checkpoint '+pad(transport.step)+' · '+target;
  const note=el('p','sheet-description',LAB.wasm?
    'This copy runs offline. Reproduce the same step in a Shrapnel checkout with the command below.':
    'Anyone with the link can replay this example on their device. It contains only the public sample and your choice. Approval always resets.');
  const body=el('div','checkpoint-body',note);
  if(!LAB.wasm) {
    const address=new URL('/',location.origin);
    address.hash='replay/'+id;
    const download=button('Download this checkpoint','action',()=>saveCheckpoint(id,download),icon('down'),'Download this checkpoint');
    body.append(copyField('checkpoint link',address.href),download);
  }
  const code=el('code','',...highlight(JSON.stringify(result,null,2)));
  const data=el('pre','editor inspector',code);
  data.tabIndex=0;
  data.setAttribute('aria-label','Interpreter result');
  const detail=el('details','checkpoint-details',
    el('summary','','Interpreter result · JSON'),data);
  body.append(el('h3','',LAB.wasm?'Native command':'From a Shrapnel checkout'),copyField('command',command(id),true),detail);
  showSheet('machine',heading,body);
}
