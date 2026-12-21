function selector(label, options, value, handler) {
  const select = el('select');
  select.setAttribute('aria-label',label);
  for (const [id,title] of options) select.add(new Option(title,id));
  select.value = value;
  select.addEventListener('change', () => {
    const next = select.value;
    select.value = value;
    attempt(() => handler(next));
  });
  return select;
}
function showRooms(view) {
  const rooms = byId('rooms');
  rooms.hidden = false;
  rooms.replaceChildren(icon('fork'),
    selector('Room',view.rooms.map(r => [r.name,r.name]),view.room,name => navigate(name)),icon('down'));
}
function showIdentity() {
  const node = byId('identity');
  if (demo) {
    node.replaceChildren(el('div','select-wrap participant',
      selector('Demo participant',Object.entries(roles),credential.slice(5),role => join('Demo ' + role)),icon('down')));
  } else {
    node.replaceChildren(el('span','user',frame.actor.id + ' · ' + frame.actor.role),
      button('flat',() => signOut(),'Sign out'));
  }
}
function showRail() {
  const {at,revision,current,actor,room} = frame;
  const rail = byId('rail');
  rail.replaceChildren(el('div','step',icon('clock'),'Step ' + padded(at)));
  if (current) {
    const last = frame.history.at(-1);
    rail.append(el('span','latest',last ? actionText(last) + ' · ' + last.actor.id : 'Initial state'));
  } else {
    rail.append(el('span','badge warning','Read only'),
      button('flat',() => navigate(room),icon('back'),'Latest · ' + revision));
  }
  const jump = button('flat jump', () => {
    byId('reviews').focus({preventScroll:true});
    byId('reviews').scrollIntoView({block:'start'});
  },'Review',icon('down'));
  if (current && frame.sample && !frame.reviews.length) {
    rail.append(button('flat jump start-demo',runSample,'Run demo agent',icon('arrow')));
  } else if (current) rail.append(jump);
  if (actor.role === 'reviewer') {
    rail.append(button('flat fork', () => fork(),icon('fork'),current ? 'Fork room' : 'Fork here'));
  }
}
function showScreen(edited) {
  const [first,...rest] = frame.elements;
  const header = first?.kind === 'header';
  const node = part => render(part,frame,choose);
  byId('intro').replaceChildren(...(header ? [node(first)] : []));
  byId('screen').replaceChildren(...(header ? rest : frame.elements).map(node));
  dirty = false;
  for (const input of byId('workspace').querySelectorAll('[data-field]')) {
    const index = Number(input.id.split('-')[1]);
    const choice = frame.choices[index];
    input.dataset.initial = input.value;
    input.dataset.key = JSON.stringify([choice.form_id,input.dataset.field]);
    if (edited.has(input.dataset.key)) {
      input.value = edited.get(input.dataset.key);
      dirty = true;
    }
  }
  if (!frame.current) {
    for (const control of byId('workspace').querySelectorAll(':is(#screen,#intro) :is(button,input,textarea,select)')) {
      control.disabled = true;
    }
  }
}
function paint(view, edited = new Map(), sent) {
  const focus = document.activeElement;
  const focusId = focus.getAttribute('aria-label');
  const {selectionStart,selectionEnd} = focus;
  const previous = frame;
  frame = view;
  offeredCursor = undefined;
  pauseUntil = 0;
  if (!localSession) {
    const url = new URL(location.pathname,location.origin);
    if (frame.room !== 'main') url.searchParams.set('room',frame.room);
    if (!frame.current) url.searchParams.set('at',frame.at);
    if (demo && credential !== 'Demo lead') url.searchParams.set('as',credential.slice(5));
    history.replaceState(null,'',url);
  }
  byId('error').replaceChildren();
  byId('refresh').replaceChildren();
  byId('workspace').hidden = false;
  byId('sign-in').hidden = true;
  byId('brand').textContent = frame.title;
  document.title = personal ? frame.title : frame.title + ' · ' + frame.room;
  showRooms(view);
  showIdentity();
  showRail();
  showScreen(edited);
  unfinished();
  inbox();
  historyPanel();
  status(view.current ? 'Live' : 'History');
  byId('storage').replaceChildren(icon('save'),localSession ? 'Practice room · Refresh to reset' :
    demo ? 'Local demo · Saved on this computer' : personal ? 'Saved on this computer' : 'Shared room · Saved on the host');
  byId('verify').hidden = personal || frame.actor.role !== 'reviewer';
  if (localSession) byId('open-run').hidden = frame.revision !== 0 || frame.rooms.length > 1 || credential !== 'Demo lead';
  const fields = [...byId('workspace').querySelectorAll('[data-key]')];
  const gone = [...edited.keys()].some(key => !fields.some(input => input.dataset.key === key));
  const review = 'Review the new evidence before submitting your edits.';
  if (gone) toast('The original form is no longer available.' + (dirty ? ' ' + review : ''));
  else if (edited.size) toast(review);
  // They moved on to another form and are in the middle of a word. Anything else
  // they did last, such as selecting the number to replace it, can't be redone
  // here. Then the cursor goes, as it does in the form that was sent.
  const held = typing === focus && !focus.isConnected && formOf(focus) !== sent && !focus.validity.badInput &&
    fields.find(input => input.dataset.key === focus.dataset.key);
  if (held) {
    held.focus({preventScroll:true});
    if (held.matches('textarea')) {
      const same = held.value === focus.value;
      held.setSelectionRange(same ? selectionStart : held.value.length,same ? selectionEnd : held.value.length);
    }
  } else if (focusId && !focus.isConnected) {
    const next = Array.from(document.querySelectorAll('select')).find(s => s.getAttribute('aria-label') === focusId);
    next?.focus({preventScroll:true});
  }
  if (previous?.room !== frame.room || previous.current !== frame.current) {
    byId('content').focus({preventScroll:true});
    window.scrollTo(0,0);
  }
}
async function source() {
  const {room,at,workspace} = frame;
  const agent = await api({op:'view',room,at,brief:true},'Demo agent');
  let text = localSession?.source;
  if (!localSession) {
    const response = await fetch('/source',{redirect:'error'});
    if (!response.ok) throw new Error('Program source is unavailable.');
    text = await response.text();
  }
  const tabs = ['Program','Screen','Agent'];
  const cases = /^\s*(drill|scenario)\s+"/m.exec(text);
  if (cases) tabs.splice(1,0,'Scenarios');
  const note = cases ? (cases[1] === 'drill' ? ' Drills' : ' Scenarios') + ' run when this program loads.' : '';
  const help = el('p','caption','The agent sees the evidence at step ' + at + '.' + note);
  dialog.classList.add('wide');
  modal('Shrapnel · ' + workspace,help,...sourcePanel(text,tabs,'Program',() => agent));
}
function mayLeave() {
  if (unconfirmed) throw new Error('Recover the previous receipt first.');
  return !dirty || confirm('Leave without submitting your edits?');
}
async function navigate(room,at) {
  if (mayLeave()) await reload(room,at,true);
}
function signOut(message = '') {
  stopWatching();
  ++version;
  credential = '';
  unconfirmed = undefined;
  dirty = false;
  frame = undefined;
  if (dialog.open) dialog.close();
  byId('dialog-body').replaceChildren();
  for (const id of ['identity','rooms','rail','intro','unfinished','reviews','history','screen','refresh','error','feedback','announce']) {
    byId(id).replaceChildren();
  }
  byId('rooms').hidden = true;
  byId('workspace').hidden = true;
  byId('brand').textContent = 'Shrapnel';
  document.title = 'Shrapnel · Shared room';
  byId('key').value = '';
  byId('key-error').textContent = message;
  byId('sign-in').hidden = false;
  status('Signed out');
  byId('key').focus();
}
async function join(auth) {
  if (frame && !mayLeave()) return;
  stopWatching();
  const previous = credential;
  const location = new URL(window.location.href).searchParams;
  credential = auth;
  busy = true;
  try {
    const at = localSession ? frame?.at : location.has('at') ? Number(location.get('at')) : undefined;
    const room = localSession ? frame?.room : location.get('room');
    try { await reload(room || 'main',at,true); }
    catch (error) {
      if (!['unknown_room','unknown_checkpoint','invalid_choice','bad_request'].includes(error.code)) throw error;
      await reload('main',undefined,true);
      toast('That checkpoint is unavailable. Opened the main room.');
    }
    byId('key').value = '';
  } catch (e) {
    credential = previous;
    throw e;
  } finally {
    busy = false;
    watchRoom();
  }
}
// The field that got a character last, if nothing else happened since.
let typing;
// A digit belongs to the text that somebody is writing, even if its field was
// replaced under the cursor. They leave a field by going somewhere else.
let writing = false;
const isField = node => Boolean(node.closest?.('[data-field]'));
function shortcut(event) {
  typing = undefined;
  if (['Tab','Escape'].includes(event.key)) writing = false;
  if (writing) return;
  if (!frame?.current || busy || dialog.open || event.repeat || event.isComposing || event.defaultPrevented ||
    event.altKey || event.metaKey || event.ctrlKey || !/^[1-9]$/.test(event.key) ||
    event.target.closest('input,textarea,select,button,[contenteditable]')) return;
  const item = frame.choices[Number(event.key) - 1];
  if (item && !item.fields?.length) attempt(() => choose(item));
}
async function start() {
  byId('dismiss').append(icon('close'));
  byId('dismiss').onclick = () => dialog.close();
  byId('verify').onclick = () => attempt(verify);
  byId('source').prepend(icon('code'));
  byId('source').onclick = () => attempt(source);
  dialog.addEventListener('close',() => dialog.classList.remove('wide'));
  byId('workspace').addEventListener('input',event => {
    if (!isField(event.target)) return;
    dirty = writing = true;
    typing = event.target;
  });
  byId('join').addEventListener('submit', async event => {
    event.preventDefault();
    if (busy) return;
    try { await join('Bearer ' + byId('key').value.trim()); }
    catch (error) { signOut(error.message); }
  });
  document.addEventListener('keydown',shortcut);
  document.addEventListener('pointerdown',event => {
    typing = undefined;
    writing = isField(event.target);
  });
  document.addEventListener('focusin',event => { writing ||= isField(event.target); });
  if (localSession) {
    demo = true;
    byId('source').hidden = false;
    status('Checking examples');
    const resumed = await localSession.start();
    const count = localSession.scenarios.length;
    if (count) byId('checks').textContent = count + (count === 1 ? ' test passed' : ' tests passed');
    const picker = byId('recording-file');
    byId('open-run').addEventListener('click',() => picker.click());
    picker.addEventListener('change',() => attempt(async () => {
      const file = picker.files[0];
      picker.value = '';
      if (!file || !mayLeave()) return;
      busy = true;
      try {
        const report = await localSession.restore(file);
        await reload('main',undefined,true);
        toast('Recording opened · ' + report.events + (report.events === 1 ? ' event' : ' events'));
      } finally {
        busy = false;
      }
    }));
    await join('Demo lead');
    if (resumed && frame.reviews.length && matchMedia('(max-width: 800px)').matches) {
      byId('reviews').focus({preventScroll:true});
      byId('reviews').scrollIntoView({block:'start'});
    }
    return;
  }
  const response = await fetch('/config',{cache:'no-store',redirect:'error'});
  if (!response.ok) throw new Error('Cannot open this room. Reload to reconnect.');
  const config = await response.json();
  demo = config.demo === true;
  personal = config.personal === true;
  document.body.classList.toggle('personal',personal);
  byId('past').hidden = !personal;
  if (config.held) {
    byId('held').replaceChildren(el('section','notice warning',el('strong','','This update can’t open your data'),
      el('p','text','You still have the version you had before. Nothing was lost, and you can keep using it.')));
  }
  byId('past').onclick = () => {
    const open = document.body.classList.toggle('past');
    byId('past').setAttribute('aria-expanded',open);
    if (open) byId('history').scrollIntoView({block:'nearest'});
  };
  if (demo) {
    byId('source').hidden = false;
    const role = query.get('as');
    await join('Demo ' + (Object.hasOwn(roles,role) ? role : 'lead'));
  } else if (personal) {
    // The key came with the address. Keep it out of history and bookmarks.
    const opened = new URLSearchParams(location.hash.slice(1));
    let key = opened.get('key') || sessionStorage.getItem('key');
    if (opened.has('once')) {
      const answer = await fetch('/open',{method:'POST',body:opened.get('once'),cache:'no-store',redirect:'error'});
      // Going back in the browser opens the same address again.
      if (answer.ok) key = (await answer.json()).key;
    }
    if (!key) throw new Error('Open this app again to continue.');
    sessionStorage.setItem('key',key);
    history.replaceState(null,'',location.pathname);
    await join('Bearer ' + key);
  } else signOut();
  window.addEventListener('focus',poll);
  document.addEventListener('visibilitychange',poll);
  window.addEventListener('pagehide',stopWatching);
  window.addEventListener('pageshow',watchRoom);
  dialog.addEventListener('close',poll);
  setInterval(poll,1000);
}
attempt(start);
