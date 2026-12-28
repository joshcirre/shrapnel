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
  if (personal) return;
  const rooms = byId('rooms');
  rooms.hidden = false;
  rooms.replaceChildren(icon('fork'),
    selector('Room',view.rooms.map(r => [r.name,r.name]),view.room,name => navigate(name)),icon('down'));
}
function showIdentity() {
  if (packaged) return;
  const node = byId(personal ? 'who' : 'identity');
  if (demo) {
    node.replaceChildren(el('div','select-wrap participant',
      selector('Demo participant',Object.entries(roles),credential.slice(5),role => join('Demo ' + role)),icon('down')));
  } else {
    const {id,role} = frame.actor;
    // The keyboard can be on Sign out while others go on.
    if (node.querySelector('.user')?.title === id) return;
    const name = el('span','user',personal ? id : id + ' · ' + role);
    name.title = id;
    node.replaceChildren(name,plainButton('flat',leave,'Sign out'));
  }
}
// The way back through the latest decisions, for whoever made them, and forward
// again. These stay the same two buttons in the same place, so somebody can press
// one several times and never finds the other one under the pointer. Signing out
// takes them off the page, and whoever comes next needs them again.
const bothWays = byId('ways');
const ways = [['undo','back','Undo'],['redo','again','Redo']].map(([name,look,word]) => {
  const what = el('span','undo-what');
  const node = plainButton('flat undo',() => {
    if (frame[name]) attempt(() => goBack(name),name);
  },icon(look),el('span','undo-word',word + ' '),what);
  node.dataset.way = name;
  // The cursor stays in the field where they are typing.
  node.addEventListener('mousedown',event => event.preventDefault());
  return {name,node,what};
});
function showWays() {
  for (const {name,node,what} of ways) {
    const {label,detail,filled} = frame[name] ?? {};
    what.textContent = [label,detail,filled].filter(Boolean).join(' · ');
    // A screen reader says this as well, unless it is the same as the name.
    node.title = label ? node.textContent : '';
    node.setAttribute('aria-disabled',!label);
  }
  bothWays.hidden = !frame.undo && !frame.redo;
}
function showRail() {
  const {at,revision,current,actor,room} = frame;
  const rail = byId('rail');
  if (!personal && !rail.contains(bothWays)) rail.append(bothWays);
  for (const node of [...rail.children]) if (node !== bothWays) node.remove();
  const before = [el('div','step',icon('clock'),personal ? 'This is how it was' : 'Step ' + padded(at))];
  if (current) {
    const last = frame.history.at(-1);
    before.push(el('span','latest',last ? actionText(last) + ' · ' + whose(last) : 'The start'));
  } else {
    before.push(el('span','badge warning','Read only'),
      button('flat',() => navigate(room),icon('back'),personal ? 'Back to now' : 'Latest · ' + revision));
  }
  rail.prepend(...before);
  if (personal) return;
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
// A row they picked is gone. It stays in the list until they choose again, so
// nobody sends the form without it.
function stillPicked(input, text, label) {
  input.add(new Option(label,text,false,true));
  byId(input.id + '-error').textContent = '“' + label + '” is no longer in the list. Choose again.';
  input.setAttribute('aria-invalid','true');
}
// What they typed goes back into its fields. Returns whether the cursor is in a
// field for what they do next.
function showScreen(edited, saved, own) {
  const picked = new Map([...onPage('select[data-key]')].map(input => [input.dataset.key,input.selectedOptions[0]?.text]));
  const stays = draw(frame,{
    pick:choose, save:saveFile, later, readOnly:!frame.current,
    preview:frame.current && frame.actor.role === 'agent' && (personal ? 'See what it changes' : 'Preview impact'),
    needed:[...edited.keys()].map(key => JSON.parse(key)[0]).concat(waiting.map(({key}) => key)), saved, own
  });
  for (const input of onPage('[data-key]')) {
    if (!edited.has(input.dataset.key)) continue;
    const text = edited.get(input.dataset.key);
    input.value = text;
    if (input.selectedIndex === -1) stillPicked(input,text,picked.get(input.dataset.key) ?? text);
    // They are typing again already, so the next Enter is no slip.
    delete input.form.dataset.saved;
    if (input.matches('textarea')) grow(input);
  }
  return stays;
}
// At midnight the form for today becomes the form for another day. Text moves
// to it only if there is one form like that, with the same words around it. It
// must never end up with another row.
function movedForms(before, after) {
  if (!before?.now || before.at !== after.at || before.room !== after.room) return new Map();
  const forms = ({choices,elements}) => {
    const around = [];
    const visit = part => {
      for (const child of part.children || []) child.kind === 'form' ? around[child.index] = words(part) : visit(child);
    };
    elements.forEach(visit);
    const keys = choiceKeys(choices);
    const look = ({about,label,detail,fields}, index) =>
      about + undated(JSON.stringify([label,detail,fields.map(field => field.name),around[index]]));
    return choices.flatMap((choice, index) => choice.fields ? [{key:keys[index],look:look(choice,index)}] : []);
  };
  const [old,now] = [forms(before),forms(after)];
  const alone = (list, look) => list.filter(form => form.look === look).length === 1;
  return new Map(old
    .filter(({key,look}) => !now.some(form => form.key === key) && alone(old,look) && alone(now,look))
    .map(({key,look}) => [key,now.find(form => form.look === look).key]));
}
// A list keeps the ID of a row, and people know its name.
function pickedText(field, text, lists) {
  if (field.file) return fileWords(text);
  const rows = rowsOf(field,lists);
  if (!rows && !['Enum','Bool'].includes(field.kind)) return text;
  return [...selectOf(field,rows).options].find(option => option.value === text)?.text ?? text;
}
// The labels and the text of fields that are not on the page any more.
function typedIntoNothing(keys, edited, view) {
  if (!keys.length) return [];
  const forms = choiceKeys(view.choices);
  return keys.filter(key => edited.get(key).trim()).map(key => {
    const [form,name] = JSON.parse(key);
    const field = view.choices[forms.indexOf(form)].fields.find(field => field.name === name);
    const text = edited.get(key);
    return {label:field.label,text:pickedText(field,text,view.lists),...field.file && {whole:text}};
  });
}
// Who sends a form with a key and types on, has begun with what comes next. If the
// page put the cursor in the same empty field of a form for the same action, those
// letters go there. Returns the key of that form.
function typeOn(from, sent, before, edited) {
  const to = document.activeElement, {key,initial} = from.dataset;
  if (!key || initial || !to.dataset.key || to.value !== '' || formOf(from) !== sent || formOf(to) === sent) return;
  const same = plainField(before,from);
  if (!same || same !== plainField(frame,to)) return;
  const typed = [...edited.keys()].filter(key => JSON.parse(key)[0] === sent);
  if (typed.some(one => one !== key)) return;
  if (typed.length) {
    write(to,{text:edited.get(key)});
    edited.delete(key);
    to.setSelectionRange(to.value.length,to.value.length);
    delete to.form.dataset.saved;
    typing = to;
  }
  return formOf(to);
}
// What makes a field for text or a number the same one in another form.
function plainField({choices}, {dataset}) {
  const [form,name] = JSON.parse(dataset.key);
  const {action,fields} = choices[choiceKeys(choices).indexOf(form)];
  const {kind,decimals,choices:rows} = fields.find(field => field.name === name);
  return ['Text','Int'].includes(kind) && rows === undefined && JSON.stringify([action,name,kind,decimals]);
}
// The line that is now where another one was.
const lines = '#screen :is(.panel,.row,.notice,tr)';
function lineAt(top) {
  const far = node => Math.abs(node.getBoundingClientRect().top - top);
  return [...document.querySelectorAll(lines)].filter(isShown)
    .reduce((best, node) => best && far(best) <= far(node) ? best : node, undefined);
}
// They can be asked about one thing while the one before is being saved. The
// question comes back in the same place, if it still asks the same. It takes the
// cursor along only if it had it, and a form where they went on stays in its place.
function askedNow() {
  const box = document.querySelector('.ask');
  if (!box) return;
  const on = signs.get(box.dataset.about), item = choiceOf(on.key);
  const {top} = box.getBoundingClientRect();
  const there = box.contains(document.activeElement);
  return () => {
    const cursor = document.activeElement;
    const inField = !there && cursor.matches('input,textarea,select');
    const place = inField ? cursor.getBoundingClientRect().top : top;
    const node = nodeOf(on), same = node && choiceOf(signAgain(on).key);
    if (same?.form_id !== item.form_id || same.confirm !== item.confirm) return;
    if (node.form) node.form.requestSubmit();
    else {
      node.focus({preventScroll:true});
      node.click();
    }
    const again = document.querySelector('.ask');
    if (!again) return;
    // With scrollBy, Safari goes past the end of a page that got shorter.
    const {scrollHeight,clientHeight} = document.documentElement;
    const now = (inField ? cursor : again).getBoundingClientRect().top;
    window.scrollTo(window.scrollX,Math.min(window.scrollY + now - place,scrollHeight - clientHeight));
    if (!there) cursor.focus({preventScroll:true});
  };
}
const pageTitle = () => loose(byId('intro').querySelector('.title')?.textContent ?? '');
// What the forms say is wrong stays until somebody does something about it.
function complaints() {
  const said = form => form.querySelector('.entry-error[role=alert]');
  const forms = new Map([...onPage('.entry')].map(form => [form.dataset.form,said(form).textContent]));
  const fields = new Map([...onPage('[data-key]')].filter(input => handleOf(input).hasAttribute('aria-invalid'))
    .map(input => [input.dataset.key,byId(input.id + '-error').textContent]));
  return () => {
    for (const form of onPage('.entry')) said(form).textContent = forms.get(form.dataset.form) ?? '';
    for (const input of onPage('[data-key]')) if (fields.has(input.dataset.key)) blame(input,fields.get(input.dataset.key));
  };
}
// Somebody else did something. The page shows it around the form where they are
// typing, and that stays in its place.
function goAlong(view) {
  const cursor = document.activeElement, {key} = cursor.dataset;
  const {scrollTop,scrollLeft,selectionDirection} = cursor;
  const sees = !!key && inView(cursor), {top} = cursor.getBoundingClientRect();
  const complain = complaints();
  paint(view,edits(),undefined,false,false,true);
  complain();
  const now = document.activeElement;
  if (!key || now.dataset.key !== key) return;
  if (typeof now.selectionStart === 'number') now.setSelectionRange(now.selectionStart,now.selectionEnd,selectionDirection);
  Object.assign(now,{scrollTop,scrollLeft});
  if (sees) window.scrollBy(0,now.getBoundingClientRect().top - top);
}
// `others` says that it didn't change because of them.
function paint(view, edited = new Map(), sent, saved = false, keyed = false, others = false) {
  moveBack();
  const focus = document.activeElement;
  const focusId = focus.getAttribute('aria-label');
  const {selectionStart,selectionEnd} = focus;
  const place = focus.closest(lines)?.getBoundingClientRect().top;
  const titled = pageTitle();
  const on = focus.matches('[data-choice],.choose') && pressedOn(focus);
  const askAgain = saved && askedNow();
  const previous = frame;
  const moves = movedForms(previous,view);
  const moved = key => {
    const [form,name] = JSON.parse(key);
    return JSON.stringify([moves.get(form) ?? form,name]);
  };
  edited = new Map([...edited].map(([key,text]) => [moved(key),text]));
  const seen = textInSight().map(moved);
  const wrong = previous?.room === view.room && previous.actor.id === view.actor.id ? blamed() : new Map();
  frame = view;
  offeredCursor = undefined;
  behind = put = false;
  pauseUntil = 0;
  startClock(view);
  if (!localSession) {
    const url = new URL(location.pathname,location.origin);
    if (frame.room !== 'main') url.searchParams.set('room',frame.room);
    if (!frame.current) url.searchParams.set('at',frame.at);
    if (demo && credential !== 'Demo lead') url.searchParams.set('as',credential.slice(5));
    history.replaceState(null,'',url);
  }
  // The page can come while they still read why something didn't go. After an update
  // of the app that isn't so anymore.
  if (!others || view.fingerprint !== previous?.fingerprint) byId('error').replaceChildren();
  byId('refresh').replaceChildren();
  byId('workspace').hidden = false;
  byId('sign-in').hidden = true;
  byId('brand').textContent = frame.title;
  showTitle();
  showBell();
  showRooms(view);
  showIdentity();
  showRail();
  showWays();
  const stays = showScreen(edited,saved ? sent : undefined,saved && !sent);
  for (const input of fileFields()) if (wrong.has(input.dataset.key)) blame(input,wrong.get(input.dataset.key));
  const next = saved && keyed && stays ? typeOn(focus,sent,previous,edited) : undefined;
  looked = Date.now();
  unanswered();
  unfinished();
  inbox();
  historyPanel();
  status(view.current ? 'Live' : 'History');
  byId('verify').hidden = personal || frame.actor.role !== 'reviewer';
  if (localSession) byId('open-run').hidden = frame.revision !== 0 || frame.rooms.length > 1 || credential !== 'Demo lead';
  const fields = [...onPage('[data-key]')];
  const gone = [...edited.keys()].filter(key => !fields.some(input => input.dataset.key === key));
  const kept = fields.some(input => edited.has(input.dataset.key) && written(input));
  setDown(typedIntoNothing(gone,edited,previous),'You typed ',' in a form that is gone.',false);
  if (halted) halt(because);
  // They moved on to another form, or began the next entry in the one that was
  // sent. Anything else they did last, such as selecting a number to replace it,
  // can't be redone here. Then the cursor goes.
  const ours = 'key' in focus.dataset && formOf(focus) === sent;
  const begun = ours && fields.some(input => formOf(input) === sent && isEdited(input));
  // Undo is in the bar, and they never left the field. Or the cursor waits there.
  const waits = focus.form?.dataset?.saved;
  const calm = (focus.value === '' || pressed?.closest?.('.undo') || waits !== undefined) && 'key' in focus.dataset;
  const held = (others && 'key' in focus.dataset || typing === focus || tabbed === focus || calm) && !focus.isConnected && (!ours || begun) && !focus.validity.badInput &&
    fields.find(input => input.dataset.key === moved(focus.dataset.key));
  // Who steps through the page with Tab stays there, and can press it once more.
  const stop = on && !focus.isConnected && nodeOf(on);
  if (stays && !begun) {
    // It is where they go on.
  } else if (held) {
    held.focus({preventScroll:true});
    if (waits !== undefined) held.form.dataset.saved = waits;
    // The page can be drawn once more before the next character.
    if (typing === focus) typing = held;
    if (tabbed === focus) comeTo(held);
    else if (typeof held.selectionStart === 'number') {
      const same = held.value === focus.value;
      held.setSelectionRange(same ? selectionStart : held.value.length,same ? selectionEnd : held.value.length);
    }
  } else if (begun) {
    // Never in another field than the one they were in.
    document.activeElement.blur();
  } else if (stop) {
    stop.focus({preventScroll:true});
  } else if (focusId && !focus.isConnected) {
    const next = Array.from(document.querySelectorAll('select')).find(s => s.getAttribute('aria-label') === focusId);
    next?.focus({preventScroll:true});
  } else if (place !== undefined && document.activeElement === document.body && titled === pageTitle()) {
    // What they pressed is gone with its line. Tab goes on from there, and not
    // from the top. On the next button itself, a second Enter would press it.
    const next = lineAt(place);
    if (next) next.tabIndex = -1;
    next?.focus({preventScroll:true});
  }
  // The button that they pressed is gone, and nothing is near it.
  if (focus !== document.body && document.activeElement === document.body) byId('content').focus({preventScroll:true});
  if (askAgain) askAgain();
  if (previous?.room !== frame.room || previous.current !== frame.current) {
    hush(true);
    byId('content').focus({preventScroll:true});
    window.scrollTo(0,0);
  }
  settle();
  makeRoom();
  stir();
  hear(view,!others);
  return {stays,kept,seen,next,news:previous?.at !== view.at};
}
// What somebody made can end up far below, or in another tab. Without a word they
// would press again. The page says which of its parts are about a row that their
// decision put in. If that is one row and they see nothing of it, this leads there.
// Where the app said something itself, there is no `word`, and it does only that.
// A day or a country alone says little, so a row has the first three cells, from
// the one that it is about.
const nameIn = node => {
  if (!node.matches('.table-row')) return (node.matches('.heading,.title,.text') ? node : node.querySelector('.heading,.title,.text'))?.textContent;
  const cells = [...node.querySelectorAll('.table-row > tr:first-child > td:not(.end)')];
  const about = Math.max(cells.findIndex(cell => cell.matches('.about')),0);
  const from = cells[about]?.matches('.blank') ? 0 : about;
  return cells.slice(from).filter(cell => !cell.matches('.blank')).slice(0,3).map(cell => cell.textContent).join(' · ') || undefined;
};
const keysIn = node => Array.from(node.querySelectorAll('[data-choice],[data-form]'),({dataset}) => decides(dataset.choice ?? dataset.form)).join();
function arrival(word) {
  const all = [...onPage('[data-added]')];
  // What belongs to it can have rows of its own, inside.
  const own = all.filter(node => !node.parentElement.closest('[data-added]'));
  if (new Set(own.map(({dataset}) => dataset.added)).size !== 1 || own.some(inView)) return;
  const first = own.find(node => nameIn(node) && !node.closest('.notice,.inside'));
  if (!first) return;
  const name = nameIn(first), keys = keysIn(first);
  // The page can be drawn again in the meantime.
  const here = () => first.isConnected ? first :
    [...onPage('.panel,.row,.table-row')].find(node => nameIn(node) === name && keysIn(node) === keys);
  return {
    text:word && word + ': ' + cutTo(60,name),
    seen() {
      const node = here();
      return !node || inView(node);
    },
    show() {
      const node = here();
      if (node) reveal(node);
    }
  };
}
function reveal(node) {
  if (!uncover(node)) return;
  node.tabIndex = -1;
  node.classList.add('shown');
  const field = [...node.querySelectorAll('[data-field]')].find(isShown);
  (field ?? node).focus({preventScroll:true});
  node.scrollIntoView({block:'center',behavior:matchMedia('(prefers-reduced-motion:reduce)').matches ? 'auto' : 'smooth'});
}
async function source() {
  const {room,at,workspace} = frame;
  const agent = await api({op:'view',room,at,brief:true},'Demo agent');
  let text = localSession?.source;
  if (!localSession) {
    const response = await fetch('/source',{redirect:'error'});
    if (!response.ok) throw new Error('The program can’t be shown right now. Try again in a moment.');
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
const unsent = () => !!frame && (dirty() || waiting.length > 0);
async function mayLeave() {
  if (unconfirmed) throw new Error(unsure);
  return !unsent() || askToLeave();
}
const unsaved = 'What you typed on this page will be gone.';
// A packaged app on a Mac has no confirm(). It would say no to everything.
async function askToLeave(why = unsaved) {
  const stay = button('line',() => dialog.close(),'Keep editing');
  const leave = button('solid danger',() => dialog.close('leave'),'Leave');
  dialog.returnValue = '';
  modal('Leave without saving?',el('p','text',why),el('div','actions',stay,leave));
  stay.focus();
  await new Promise(resolve => dialog.addEventListener('close',resolve,{once:true}));
  if (dialog.returnValue !== 'leave') return false;
  forget();
  return true;
}
async function navigate(room,at) {
  if (await mayLeave()) await reload(room,at,true);
}
// They can walk away after this. So it isn't dropped while something is being
// saved, but waits for that.
async function leave() {
  const unclear = unconfirmed;
  while (saving) await new Promise(done => setTimeout(done,50));
  if (dialog.open) return;
  // Whoever could read that it isn't clear is still here, and can answer.
  if (unclear ? !unsent() || await askToLeave() : unconfirmed || await mayLeave()) signOut();
}
// The window of a packaged app is about to close, and waits for an answer. It
// doesn't wait for long, so first say that somebody is here.
let closing = false;
window.mayClose = async answer => {
  const open = () => [unsent() && unsaved,copying && 'The copy isn’t saved yet.'].filter(Boolean).join(' ');
  if (!saving && !open()) return answer('close');
  answer('wait');
  if (closing) return;
  closing = true;
  for (const start = Date.now(); (saving || copying) && Date.now() - start < 5000;) await new Promise(done => setTimeout(done,50));
  if (open() && dialog.open) {
    const closed = new Promise(done => dialog.addEventListener('close',done,{once:true}));
    dialog.close();
    await closed;
  }
  const leaves = !open() || await askToLeave(open());
  closing = false;
  if (leaves) answer('close');
};
function signOut(message = '') {
  forgetKey();
  stopWatching();
  ++version;
  credential = '';
  unconfirmed = undefined;
  forget();
  frame = had = undefined;
  blocks = [];
  if (dialog.open) dialog.close();
  byId('dialog-body').replaceChildren();
  for (const id of ['identity','who','rooms','rail','intro','unanswered','unfinished','reviews','history','screen','refresh','error','announce']) {
    byId(id).replaceChildren();
  }
  hush(true);
  byId('rooms').hidden = true;
  byId('workspace').hidden = true;
  byId('brand').textContent = 'Shrapnel';
  document.title = 'Sign in';
  forgetNotices();
  // The next one begins at the page of now.
  if (personal) history.replaceState(null,'',location.pathname);
  byId('key').value = '';
  byId('key-error').textContent = message;
  byId('sign-in').hidden = false;
  status('Signed out');
  byId('key').focus();
}
async function join(auth) {
  if (frame && !await mayLeave()) return;
  forget();
  hush(true);
  announce('');
  stopWatching();
  const previous = credential;
  const location = new URL(window.location.href).searchParams;
  credential = auth;
  busy = true;
  try {
    const at = localSession ? frame?.at : location.has('at') ? Number(location.get('at')) : undefined;
    const room = localSession ? frame?.room : personal ? 'main' : location.get('room');
    try { await reload(room || 'main',at,true); }
    catch (error) {
      if (!['unknown_room','unknown_checkpoint','invalid_choice','bad_request'].includes(error.code)) throw error;
      await reload('main',undefined,true);
      toast(personal ? 'That isn’t here any more. This is the page of now.' : 'That room or step isn’t here any more. This is the main room.');
    }
    byId('key').value = '';
    firstField();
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
// The field they came to with Tab, which selects what is in it.
let tabbed;
let tabbing = false;
function comeTo(input) {
  if (input.matches('input')) input.select();
  tabbed = input;
}
// A digit belongs to the text that somebody is writing, even if its field was
// replaced under the cursor. They leave a field by going somewhere else.
let writing = false;
const isField = node => Boolean(node.closest?.('[data-field]'));
function shortcut(event) {
  typing = tabbed = undefined;
  tabbing = event.key === 'Tab';
  if (['Tab','Escape'].includes(event.key)) writing = false;
  if (writing) return;
  if (!frame?.current || busy && !saving || dialog.open || event.repeat || event.isComposing || event.defaultPrevented ||
    event.altKey || event.metaKey || event.ctrlKey || !/^[1-9]$/.test(event.key) ||
    event.target.closest('input,textarea,select,button,[contenteditable]')) return;
  numbered(event.key)?.click();
}
// Follows the room, and the clock on the wall.
function follow() {
  for (const back of [poll,backAgain]) {
    window.addEventListener('focus',back);
    document.addEventListener('visibilitychange',back);
  }
  dialog.addEventListener('close',poll);
  setInterval(poll,1000);
}
async function start() {
  keepRoom();
  byId('dismiss').append(icon('close'));
  bothWays.append(...ways.map(({node}) => node));
  byId('dismiss').onclick = () => dialog.close();
  byId('verify').onclick = () => attempt(verify);
  byId('source').prepend(icon('code'));
  byId('source').onclick = () => attempt(source);
  dialog.addEventListener('close',() => dialog.classList.remove('wide'));
  byId('workspace').addEventListener('input',event => {
    if (!isField(event.target)) return;
    writing = true;
    typing = event.target;
    tabbed = undefined;
    if ('first' in typing.dataset) typing.dataset.again = '';
  });
  for (const kind of ['input','keydown','pointerdown']) document.addEventListener(kind,markPicking);
  document.addEventListener('change',event => { if (event.target.matches?.('select')) picking = false; });
  document.addEventListener('compositionstart',() => { composing = true; });
  document.addEventListener('compositionend',() => { composing = false; });
  byId('join').addEventListener('submit', async event => {
    event.preventDefault();
    if (busy) return;
    byId('key-error').textContent = '';
    await enterWith(keyIn(byId('key').value));
  });
  document.addEventListener('keydown',shortcut);
  document.addEventListener('pointerdown',event => {
    // Undo leaves the cursor where it was.
    if (event.target.closest?.('.undo')) return;
    typing = tabbed = undefined;
    tabbing = false;
    writing = isField(event.target);
  });
  document.addEventListener('focusin',event => {
    writing ||= isField(event.target);
    if (tabbing && isField(event.target)) tabbed = event.target;
    tabbing = false;
  });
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
      if (!file || !await mayLeave()) return;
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
    follow();
    if (resumed && frame.reviews.length && matchMedia('(max-width: 800px)').matches) {
      byId('reviews').focus({preventScroll:true});
      byId('reviews').scrollIntoView({block:'start'});
    }
    return;
  }
  const response = await fetch('/config',{cache:'no-store',redirect:'error'});
  if (!response.ok) throw new Error('This page can’t be opened. Reload it to try again.');
  const config = await response.json();
  demo = config.demo === true;
  packaged = config.personal === true;
  informed = config.notifies === true;
  personal = packaged || !demo && config.rooms !== true;
  document.body.classList.toggle('personal',personal);
  byId('past').hidden = !personal;
  byId('hand-out').hidden = !packaged;
  byId('notify-me').onclick = () => attempt(askToNotify);
  byId('hand-out').onclick = () => attempt(openCopy);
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
  } else if (packaged) {
    let key = inAddress.get('key') || sessionStorage.getItem('key');
    if (inAddress.has('once')) {
      const answer = await fetch('/open',{method:'POST',body:inAddress.get('once'),cache:'no-store',redirect:'error'});
      // Going back in the browser opens the same address again.
      if (answer.ok) key = (await answer.json()).key;
    }
    if (!key) throw new Error('Open this app again to continue.');
    sessionStorage.setItem('key',key);
    await join('Bearer ' + key);
  } else await openDoor();
  // Back, and closing the tab. The browser asks in its own words. A link to mail
  // or a phone stays here, and some browsers ask for that as well.
  let followed = 0;
  document.addEventListener('click',event => { if (event.target.closest?.('a')) followed = Date.now(); });
  window.addEventListener('beforeunload',event => {
    if ((unsent() || unconfirmed || saving) && Date.now() - followed > 1000) event.preventDefault();
  });
  window.addEventListener('pagehide',stopWatching);
  window.addEventListener('pageshow',watchRoom);
  follow();
}
attempt(start);
