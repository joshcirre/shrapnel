function patchDiff({before,after}) {
  if(typeof before==='string' && typeof after==='string')
    return el('pre','diff',el('code','before','− '+before),el('code','after','+ '+after));
}

async function testCopy(checks,run) {
  const modules=await checks;
  if(!modules||!run.preview)throw new Error('Missing checks');
  const results=compare(modules[0].check(),modules[1].check());
  if(!results.fixed)throw new Error('The proposed change failed its checks');
  return results;
}

function loadProblem(error) {
  return typeof WebAssembly==='undefined'||error?.name==='CompileError'
    ? 'This browser can’t run WebAssembly. Try opening the demo in another browser.'
    : 'The browser couldn’t download the right version of Shrapnel. Try reloading the demo.';
}

// Inspect the recording independently. Looking at a step never advances
// the demo, restores its crashed VM or grants an approval.
function inspectSteps(runtime,checks) {
  const panel=$('#steps .panel');
  if(!panel || !$('#steps h2') || !$('.notice',panel))return;
  const moments=$$(':scope > .stack',panel).map(card=>({
    name:$('.label',card)?.textContent,
    detail:$('.text',card)?.textContent,
    action:$('.caption',card)?.textContent
  }));
  if(moments.some(({name,detail,action})=>!name||!detail||!action))return;
  const outcome=$('.notice',panel);
  const choices=el('div','choices',...moments.map(({name},i)=>
    button(name,'choice',()=>select(i))));
  choices.setAttribute('role','group');
  choices.setAttribute('aria-label','Saved steps');
  const detail=el('p','text'),evidence=el('div','evidence'),note=el('span','note');
  const body=el('div','reading',detail,evidence,note);
  body.setAttribute('aria-live','polite');
  body.setAttribute('aria-atomic','true');
  let destination=0,revision=0;
  const next=button(null,'proceed',()=>{
    if(!next.hasAttribute('aria-disabled'))select(destination);
  },'Loading…');
  panel.replaceChildren(choices,body,next);
  const dialog=disclosure('steps',()=>select(0));
  dialog.addEventListener('close',()=>{
    if(dialog.open)return;
    revision++;
    evidence.replaceChildren();
  });

  async function select(index) {
    const last=config.steps;
    const testing=index===last+1;
    const request=++revision;
    next.setAttribute('aria-disabled','true');
    let engine;
    try {
      engine=await runtime;
      if(request!==revision || !dialog.open)return;
      if(moments.length!==last+1)throw new Error('Unexpected steps');
      const step=Math.min(index,last);
      const run=verifyRecovery(engine.newSession(),step);
      const results=testing?await testCopy(checks,run):null;
      if(request!==revision || !dialog.open)return;
      Array.from(choices.children).forEach((item,i)=>item.setAttribute('aria-pressed',String(i===step)));
      const moment=moments[step];
      detail.textContent=testing?$('.text',outcome).textContent:moment.detail;
      evidence.replaceChildren();
      if(testing) {
        evidence.append(results.table);
      } else if(!step) {
        const failure=run.call.args.failure;
        if(typeof failure==='string')evidence.append(el('pre','',el('code','',failure)));
      } else if(step===last) {
        const diff=patchDiff(run.wait.args);
        if(diff)evidence.append(diff);
      } else {
        const answer=run.answers[step-1].value;
        evidence.append(el('blockquote','',answer?.cause??JSON.stringify(answer)));
      }
      note.textContent=testing?results.total+' of '+results.total+' checks passed':
        !step?'Before the first AI call':run.reused+(step===1?' saved answer':' saved answers')+' reused · 0 new AI calls';
      const back=testing || (step===last&&!checks);
      destination=back?0:index+1;
      next.replaceChildren(back?$('.label',outcome).textContent:moment.action,icon(back?'reset':'arrow'));
    } catch(error) {
      if(request!==revision)return;
      detail.textContent=engine?'Couldn’t verify this run. Nothing was changed.':loadProblem(error);
      evidence.replaceChildren();
      note.textContent='';
      next.replaceChildren('Try again',icon('reset'));
      destination=0;
    } finally {
      if(request===revision)next.removeAttribute('aria-disabled');
    }
  }
}

// The running demo owns a Wasm instance. A crash drops it. Resume must work
// with a blank instance and only the public, intentionally damaged recording.
function simulate() {
  const scenes=$$(':scope > .stack',incident);
  const copy=scenes.map(scene=>Object.fromEntries(
    Array.from(scene.children,node=>[node.className,node.textContent])
  ));
  const screen=scenes[0];
  const [running,stopped,finished]=copy;
  const plate=$(':scope > .panel',incident);
  const progress=$(':scope > .row',incident);
  const labels=$$(':scope > .label',progress).map(node=>node.textContent);
  const badge=$('.badge',screen),title=$('h1',screen),body=$('.text',screen);
  const caption=$('.caption',screen);
  const primary=button(null,'primary',advance);
  const result=$('#result .panel') ? disclosure('result') : null;
  const reset=button(finished.caption,'again',restart,icon('reset'),finished.caption);
  reset.hidden=true;
  const live=el('span','sr-only');
  live.setAttribute('role','status');
  live.setAttribute('aria-atomic','true');
  const markers=labels.map(label=>{
    const dot=el('span','dot');
    const task=el('span','task',label);
    const note=el('span','state');
    const item=el('span','step',dot,el('span','entry',task,note));
    item.setAttribute('role','listitem');
    return {dot,task,note,item};
  });
  progress.replaceChildren(...markers.map(m=>m.item));
  progress.setAttribute('role','list');
  progress.setAttribute('aria-label',config.agent+'’s progress');
  primary.id=config.section+'-action';
  $('.label',screen).replaceWith(el('div','controls',primary,reset));
  $('h2',screen).remove();
  scenes.slice(1).forEach(scene=>scene.remove());
  screen.append(live);
  // The illustration is a second pointer target for the same action.
  // Keyboard and assistive tech have a single, stable button.
  const touch=el('label','operate');
  touch.htmlFor=primary.id;
  touch.setAttribute('aria-hidden','true');
  plate.append(touch);
  plate.setAttribute('aria-hidden','true');
  const code=bindCode($('.controls',screen),()=>remember(state==='crashed'||(state==='error'&&interrupted)));

  let state,engine,session,waiting=false;
  const recoveryLink=!isFile && LAB.lab && /^\/recover\/?$/.test(location.pathname);
  // The fragment records only the position. Every visit uses the same
  // pinned checkpoint. A URL can never supply answers or claim success.
  function remember(crashed) {
    if(isFile)return;
    const url=new URL(location.href);
    if(recoveryLink)url.pathname='/';
    url.hash=code?.active ? (crashed?'code/crashed':'code') : (crashed?'crashed':'');
    try { history.replaceState(history.state,'',url); } catch { /* embedded preview */ }
  }
  function paint(next,scene,run,results) {
    state=next;
    code?.paint(next);
    incident.dataset.step=next;
    const failed=state==='error',done=state==='resumed',lost=state==='crashed';
    badge.textContent=scene.badge;
    title.replaceChildren(el('span','line',scene.title),' ',el('span','line',scene.heading));
    body.textContent=scene.text;
    const proof=done && results && result;
    primary.replaceChildren(icon(proof?'code':done||failed?'reset':lost?'play':'crash'),
      done&&!proof?finished.caption:scene.label);
    primary.setAttribute('aria-label',primary.textContent);
    reset.hidden=!proof;
    if(proof) {
      primary.setAttribute('aria-haspopup','dialog');
      const contents=$('.panel',result);
      contents.replaceChildren(...[patchDiff(run.wait.args),results.table].filter(Boolean));
    } else {
      primary.removeAttribute('aria-haspopup');
      if(result)$('.panel',result).replaceChildren();
    }
    caption.textContent=done ? run.reused+' saved answers reused · 0 new AI calls' : scene.caption;
    if(failed)touch.removeAttribute('for');
    else touch.htmlFor=primary.id;
    for(const [i,{item,dot,note,task}] of markers.entries()) {
      const last=i===config.steps;
      item.dataset.state=failed?'unknown':last&&!done?(lost?'paused':'next'):'saved';
      task.textContent=labels[i];
      dot.replaceChildren(failed?'!':last&&!done?icon(lost?'pause':'play'):icon('check'));
      if(failed)note.textContent=engine?'Unverified':'Not started';
      else if(!last)note.textContent=done?'Restored':'Saved';
      else if(!done)note.textContent=lost?'Paused':'Up next';
      else {
        task.textContent=results?'Tested the fix':'Ready for review';
        note.textContent=results?results.total+' of '+results.total+' passed':'Restored';
      }
    }
    live.textContent=[scene.badge,title.textContent,body.textContent,caption.textContent,
      markers.at(-1).note.textContent].join('. ');
  }

  function fail(error) {
    session=null;
    paint('error',engine?{
      badge:'Recovery stopped',title:'Couldn’t verify',heading:'this run.',
      text:'The recording or its checks could not be verified. Nothing was applied.',
      label:'Reload demo',caption:'Reload to start with a fresh copy.'
    }:{
      badge:'Demo unavailable',title:'Couldn’t load',heading:'the demo.',
      text:loadProblem(error),label:'Reload demo',
      caption:code?'You can still view the code.':'The recording hasn’t been opened.'
    });
  }

  function openSession() {
    session=engine.newSession();
    return verifyRecovery(session,config.steps);
  }

  function restart() {
    try {
      openSession();
      paint('running',running);
    } catch { fail(); }
    primary.focus({preventScroll:true});
  }

  async function advance() {
    if(waiting)return;
    if(state==='error')return location.reload();
    if(state==='running') {
      // Drop the only live VM reference. No model answers, file contents
      // or approval state from this instance are carried into the next.
      session=null;
      remember(true);
      paint('crashed',stopped);
      return;
    }
    if(state==='resumed')return reset.hidden ? restart() : showDialog(result,primary);
    waiting=true;
    primary.setAttribute('aria-disabled','true');
    const slow=setTimeout(()=>{primary.textContent='Checking the fix…';},400);
    try {
      const restored=openSession();
      const results=checks?await testCopy(checks,restored):null;
      remember(false);
      paint('resumed',results?finished:{
        badge:'Restored',title:'Back at review.',heading:'The draft is ready.',
        text:'The recording was verified. Testing the draft requires the hosted demo.'
      },restored,results);
    } catch { fail(); }
    finally {
      clearTimeout(slow);
      waiting=false;
      primary.removeAttribute('aria-disabled');
    }
  }

  const interrupted=recoveryLink || (!isFile && (fragment==='crashed'||fragment==='code/crashed'));
  const initial=()=>interrupted?paint('crashed',stopped):paint('running',running);
  initial();
  primary.disabled=true;
  primary.setAttribute('aria-busy','true');
  const loading=setTimeout(()=>{primary.textContent='Loading demo…';},400);
  const checks=reviewedModules();
  const runtime=loadInterpreter();
  inspectSteps(runtime,checks);
  runtime.then(loaded=>{
    engine=loaded;
    if(config.steps+1!==markers.length)throw new Error('Unexpected steps');
    if(!interrupted)openSession();
    initial();
    html.dataset.lab='ready';
  }).catch(error=>{
    fail(error);
    html.dataset.lab='unavailable';
  }).finally(()=>{
    clearTimeout(loading);
    primary.disabled=false;
    primary.removeAttribute('aria-busy');
  });
}

html.dataset.lab='loading';
sections.forEach(id=>disclosure(id));
simulate();
