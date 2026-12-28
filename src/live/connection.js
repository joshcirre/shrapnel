// Transport never evaluates a decision. Even the scripted demo goes
// through the independent agent interface and the normal review process.
const query = new URL(location.href).searchParams;
const dialog = byId('dialog');
const roles = {lead:'Lead · Reviewer',teammate:'Maya · Reviewer',agent:'Demo agent',observer:'Observer'};
let demo = false;
// The page as somebody uses the app, without what is for its maker. A packaged
// app has it, and a host where everybody has a key. There is one person in a
// packaged app, and it can do what a page can't, such as save a file.
let personal = false;
let packaged = false;
let credential = '';
let frame;
let busy = false;
let version = 0;
let polling = false;
let pauseUntil = 0;
let subscription;
let offeredCursor;
let behind = false;
let put = false;
let expires = Infinity;
let opened, zone;
let touched = 0;
let composing = false;
let unconfirmed;
const unsure = 'It isn’t clear yet whether your last change was saved. Try that one again first. It won’t be done twice.';

function status(text) {
  byId('connection').textContent = localSession && text === 'Live' ? 'In this tab' : text;
  byId('connection').className = text === 'Live' ? 'connected' : '';
  document.body.classList.toggle('saving',text === 'Saving');
  if (frame) showSaved(text === 'Reconnecting' || text === 'Disconnected');
}
function showSaved(away) {
  byId('storage').replaceChildren(icon(away ? 'close' : 'save'),localSession ? 'Practice room · Refresh to reset' :
    demo ? 'Local demo · Saved on this computer' : packaged ? 'Saved on this computer' :
    !personal ? 'Shared room · Saved on the host' : away ? 'No connection' : 'Saved');
}
const toast = text => tell([text]);
function showError({message,code,transient}) {
  const node = byId('error');
  node.replaceChildren();
  if (unconfirmed) {
    return fill(node,[message],button('line', () => commit(unconfirmed.request, unconfirmed.auth, unconfirmed.sent, unconfirmed.held), 'Try again'));
  }
  const stale = code?.startsWith('stale');
  // This hides the offer to see what is new.
  const again = credential && code !== 'app_fault' && (!packaged || transient || stale && behind);
  fill(node,[message],again && button('line',lookAgain,stale ? 'Review changes' : 'Refresh'),
    frame && !(packaged && code === 'session_upgraded') && closeButton(() => node.replaceChildren()));
}
// `key` is the choice of a button on the page, or the way that they go through
// what they did. Those can wait for their turn.
async function attempt(operation, key) {
  if (busy) {
    if (key) wait(key);
    else if (saving && operation !== doing?.operation) tooSoon();
    return;
  }
  const now = doing = {operation,key,on:signs.get(key)};
  try { await operation(); } catch (error) { showError(error); }
  if (doing === now) doing = undefined;
}
const notYet = 'The one before is still being saved. ';
const tooSoon = () => toast(notYet + 'Try this again in a moment.');
// Somebody goes down a list quicker than it can be saved. What they press waits
// for its turn, and then goes if it is still there and asks the same. The same
// button again is for the page that the one before it leaves.
let saving = false;
let doing;
let presses = [], turns = 0;
const isWay = key => key === 'undo' || key === 'redo';
const choiceOf = key => frame.choices[choiceKeys(frame.choices).indexOf(key)];
// The same button on this page, in the same words. Its key is another one if a
// button that does the same came or went.
const keyNow = item => choiceKeys(frame.choices)[frame.choices.findIndex(one => one.form_id === item.form_id && textOf(one) === textOf(item))];
// Exactly that, as whoever runs the app sees it: what it does and says, and what
// its fields begin with.
const stillOn = item => choiceKeys(frame.choices)[frame.choices.findIndex(one => one.offer === item.offer)];
const textOf = ({label,detail}) => '“' + [label,detail].filter(Boolean).join(' · ') + '”';
// The last press is the second of two quick ones.
const isTwice = () => !!last?.twice && performance.now() - last.at < 100;
const named = list => [...new Set(list.map(textOf))].join(', ');
function wait(key) {
  if (!saving) return;
  const way = isWay(key);
  // These are about what was there before, so they only follow each other.
  if (way && (waiting.length && !halted || ![doing,...presses].every(one => isWay(one?.key)))) return tooSoon();
  const on = signs.get(key), item = way ? {label:key === 'undo' ? 'Undo' : 'Redo'} : choiceOf(key);
  presses.push({key,on,item,seen:frame,again:way || isSame(on,(presses.at(-1) ?? doing)?.on),twice:isTwice(),turn:++turns});
}
// What they did first goes first. `at` is their own last step. A page with
// somebody else's next one on it is new to them, and so is another day. Then
// only what is still exactly the same goes.
function goOn(at) {
  pressNext(at,halted ? undefined : waiting[0]?.turn);
  sendNext(at);
  pressNext(at);
}
function pressNext(at, before = Infinity) {
  const gone = [];
  while (presses[0]?.turn < before && !busy && frame?.current) {
    const {key,on,item,seen,again,twice} = presses.shift();
    const own = frame.at === at && sameDay(seen,frame), exact = !own && !isWay(key);
    const next = isWay(key) ? own && frame[key] && key : exact ? stillOn(item) : again ? signAgain(on)?.key : keyNow(item);
    const now = isWay(key) ? item : choiceOf(next);
    resending = true;
    if (!own && (isWay(key) || !next) || !again && (!now || now.confirm !== item.confirm)) gone.push(item);
    // Of two quick presses, the first was all that they wanted.
    else if (!next) isWay(key) || twice || mention(moved);
    else if (isWay(key)) attempt(() => goBack(key),key);
    // It can ask something now that it didn't before.
    else if (now.confirm !== item.confirm) nodeOf(on)?.click();
    else attempt(() => choose(now),next);
    resending = false;
  }
  if (gone.length) tell(['The page changed, so this wasn’t done: ' + named(gone) + '. Look at it again.'],{until:'press'});
}
// It can depend on what wasn't saved.
function letGo() {
  if (presses.length) tell(['This wasn’t done: ' + named(presses.map(({item}) => item)) + '. Press it again if you still want that.'],{until:'press'});
  presses = [];
}
// Nobody can act on "Division by zero". Say whose mistake it is, and that
// nothing was lost.
function broken({error,reported,attempt}, {op,action}) {
  if (op === 'file') return 'There is no file, because of a mistake in the app. (' + error + ')';
  const report = reported ? ' The app’s maker gets a report with ' + inReport(action) + '.' : '';
  if (op !== 'view' && tooFull(error)) return 'There is no room for that on the page, so nothing was changed. Delete something that you don’t need any more, or add less.' + report;
  if (op !== 'view' && tooMuch(error)) return 'That was too much to do at once, so nothing was changed. Try it in smaller parts.' + report;
  // Whoever makes the app finds it by this number, with `frag report`.
  const number = attempt ? ', attempt ' + attempt : '';
  return 'This didn’t work because of a mistake in the app. Nothing was changed.' + report + ' (' + error + number + ')';
}
// A list keeps its days and amounts there, from a file or pasted.
const isList = text => typeof text === 'string' && text.split('\n').filter(line => /[\t;,]/.test(line)).length > 1;
function inReport(action) {
  const fields = action?.kind === 'choose' && frame.choices[action.choice - 1]?.fields || [];
  const list = fields.find(({name}) => isList(action.fields?.[name]));
  if (!list) return 'the numbers and dates involved, but nothing you wrote as text';
  return 'the days and amounts in your ' + (list.file ? 'file' : 'list') + ', but no names, account numbers or notes';
}
// As in halt.rs. The page can be what it is too much for, with all that is there
// already. Then smaller parts don't help.
const tooMuch = error => /(Instruction budget exhausted|or do less at once\.)$/.test(error);
const tooFull = error => tooMuch(error) && error.startsWith('Rendering ');
function reason(body, data) {
  const {op} = data;
  if (body.code === 'app_fault') return broken(body,data);
  if (personal && body.code === 'session_upgraded') return packaged ? 'This app was updated. Close this window and open the app again.' :
    'This app was updated, and has to be started again. Tell whoever runs it.';
  if (body.code === 'stale_checkpoint' && op !== 'file') return 'This page changed in the meantime, so this wasn’t saved. Look at what is new, then try again.';
  if (body.code === 'too_large') return 'This text is too long to save at once. Save it in parts.';
  return body.error || 'This didn’t work. Try again in a moment.';
}
// The same limit as MAX_REQUEST in room.rs. An é counts for two and a Chinese
// letter for three, so say how many letters of their own text fit. A page for
// files has more room, and says how much.
const usual = 60 * 1024;
const maxRequest = () => frame?.max_request ?? usual;
const roomForFile = () => maxRequest() - 1024;
const replaced = (label, text) => setDown([{label,text:fileWords(text),whole:text}],'You typed ',', and a file took its place.',true,'close');
const sizeOf = data => new TextEncoder().encode(JSON.stringify(data)).length;
function tooLong(request) {
  const [text = ''] = Object.values(request.action?.fields ?? {}).filter(value => typeof value === 'string').sort((a, b) => b.length - a.length);
  const size = sizeOf(text);
  if (maxRequest() > usual) {
    const all = sizeOf(request);
    // Splitting one of them helps nobody if there are more.
    if (all - size > usual) return 'This has ' + Math.ceil(all / 1000) + ' KB in all, and about 500 KB fits. Send less at once.';
    return tooLarge('This text',size,size + maxRequest() - all);
  }
  const letters = [...text.normalize('NFC')].length;
  const fit = Math.floor(letters * (size + maxRequest() - sizeOf(request)) / size / 100) * 100;
  const count = number => number.toLocaleString('en-US');
  return 'This text is too long to save at once. ' + (fit > 0 ? 'It has ' + count(letters) + ' letters, and about ' + count(fit) + ' fit. ' : '') + 'Save it in parts.';
}
const noAnswer = 'This app doesn’t answer. Close this window and open the app again.';
async function api(data, auth = credential) {
  const size = sizeOf(data);
  if (size > maxRequest()) throw Object.assign(new Error(tooLong(data)), {code:'too_large'});
  if (localSession) return localSession.request(data,auth);
  let res, body;
  try {
    // A packaged app writes a file itself, because its window has no downloads.
    res = await fetch(packaged && data.op === 'file' ? '/save' : '/api', {
      method:'POST', redirect:'error', credentials:'omit', signal:AbortSignal.timeout(data.op === 'verify' ? 300000 : size > usual || data.op === 'entered' ? 60000 : 10000),
      headers:{'Content-Type':'application/json', Authorization:auth, 'X-Shrapnel-Offset':String(ahead())},
      body:JSON.stringify(data)
    });
    body = await res.json();
  } catch {
    throw Object.assign(new Error(packaged ? noAnswer : 'There is no answer. Check your connection.'), {transient:true});
  }
  if (!res.ok) {
    throw Object.assign(new Error(reason(body,data)), {
      code:body.code, field:body.field, current:body.revision, transient:res.status >= 500
    });
  }
  return body;
}

// A page about today is wrong tomorrow. Compare with the clock on the wall,
// because a timer stands still while a computer sleeps.
const ahead = () => -new Date().getTimezoneOffset();
function startClock(view) {
  opened = Date.now();
  zone = ahead();
  expires = view.current && view.lasts ? opened + view.lasts * 1000 : Infinity;
}
function outdated() {
  const now = Date.now();
  return expires < Infinity && (now >= expires || now < opened - 60000 || ahead() !== zone);
}

// Preserve manual edits when pulling in new evidence. Untouched suggested
// values follow the new checkpoint. A server-side guard still decides.
// A field that shows what was sent is edited as soon as they type in it, also if
// it says the same again.
const isTyped = input => input.value !== input.dataset.initial || 'again' in input.dataset;
const isEdited = input => isTyped(input) || input.validity.badInput;
const dirty = () => [...onPage('[data-initial]')].some(isEdited);
function edits() {
  const changed = new Map();
  for (const input of onPage('[data-initial]')) {
    if (isTyped(input)) changed.set(input.dataset.key, input.value);
  }
  return changed;
}
// A new page would disturb them now. A cursor that waits for the next entry, or
// that has been there since yesterday, is nobody at work.
const editing = () => dirty() || composing || !!document.querySelector('.ask') ||
  Date.now() - touched < 60000 && !!document.activeElement?.closest(':is(#screen,#intro) .entry:not([data-saved])');
const formOf = input => JSON.parse(input.dataset.key)[0];
const fieldsOf = form => [...onPage('[data-key]')].filter(input => formOf(input) === form);
// The next entry can be typed while this one is on its way. Every other form
// keeps its text, and so does a field that says something else by now.
// A field that may stay empty has no default either way.
function isEntry(key) {
  const fields = choiceOf(key)?.fields || [];
  const empty = fields.filter(field => field.default === undefined);
  return empty.length === fields.length || empty.some(field => !field.optional);
}
// A form that began with what there is already, such as a name and address, shows
// what they sent until the new page is there. Otherwise it would seem lost. If
// there was nothing yet, the cursor can be back at its start by now, so the
// fields are empty and only show it behind what they type next.
function startOver(held) {
  const same = held.filter(([input,text]) => input.value === text);
  const key = same.length ? formOf(same[0][0]) : undefined;
  const entry = isEntry(key);
  const empty = fieldsOf(key).some(({required,dataset}) => required && !dataset.initial.trim());
  for (const [input,text] of same) {
    if (entry || empty || input.endings) {
      input.value = input.dataset.initial;
      if (entry || input.endings || input.placeholder && !('behind' in input.dataset)) continue;
      input.placeholder = text;
      input.dataset.behind = '';
    } else {
      input.dataset.first ??= input.dataset.initial;
      input.dataset.initial = text;
      delete input.dataset.again;
    }
  }
  return same;
}
// It wasn't saved, so the field compares with what it began with again.
function unsend(input) {
  const {dataset} = input;
  if (dataset.first !== undefined) dataset.initial = dataset.first;
  if ('behind' in dataset) input.placeholder = '';
  for (const name of ['first','again','behind']) delete dataset[name];
}
// After a lost reply the form that was sent starts over, whatever it says now.
// Returns what they typed there since.
function startAfresh(sent, held) {
  const fields = fieldsOf(sent);
  const texts = new Map(held.map(([{dataset},text]) => [dataset.key,text]));
  const since = fields.filter(input => isTyped(input) && input.value !== texts.get(input.dataset.key));
  const typed = typedIntoNothing(since.map(({dataset}) => dataset.key),edits(),frame);
  startOver(fields.map(input => [input,input.value]));
  return typed;
}
// It didn't go through. What they typed since is the next entry, and never a
// part of this one.
function putBack(held, sent) {
  if (held.some(([input,text]) => isEdited(input) && input.value !== text)) setAside(sent);
  for (const [input,text] of held) {
    unsend(input);
    input.value = text;
    delete input.form.dataset.saved;
    if (input.matches('textarea')) grow(input);
  }
}
const sameDay = (a, b) => a.now?.slice(0,10) === b.now?.slice(0,10);
function offerUpdate(view) {
  hear(view);
  behind = true;
  offeredCursor = view.cursor;
  startClock(view);
  const moved = view.at !== frame.at;
  // A minute that went by can wait until they are done.
  if (!moved && sameDay(view,frame)) return;
  const why = !moved ? 'It’s a new day.' : 'This page has changed.';
  fill(byId('refresh'),[why + ' Your edits will be kept.'],button('line',lookAgain,moved ? 'Review changes' : 'Show today'));
}
// The host calls a choice by its name, so that one more row doesn't change every
// button below it. To draw them, they go by their place in this page. The page
// that came stays as it was, because the next one can be a change to it.
function placeChoices(view) {
  const places = new Map(choiceKeys(view.choices).map((key, index) => [key,index]));
  const visit = ({choice,...part}) => {
    if (choice !== undefined) part.index = places.get(choice);
    if (part.children) part.children = part.children.map(visit);
    return part;
  };
  return {...view,elements:view.elements.map(visit),choices:view.choices.map((item, index) => ({...item,number:index + 1}))};
}
// Make the page of now out of the one before, as sent.rs describes it. The names
// stay in the order of the host, or `looks` would find a difference.
function applyChange(old, change) {
  if (change.list) return change.list.flatMap(step => Array.isArray(step) ? old.slice(step[0],step[0] + step[1]) :
    ['new' in step ? step.new : applyChange(old[step.at],step.in)]);
  const all = new Map(Object.entries(old));
  for (const [name,value] of Object.entries(change.set ?? {})) all.set(name,value);
  for (const [name,inner] of Object.entries(change.in ?? {})) all.set(name,applyChange(old[name],inner));
  for (const name of change.gone ?? []) all.delete(name);
  return Object.fromEntries([...all].sort(([a], [b]) => a < b ? -1 : 1));
}
// The last page that came, as it came. A packaged app talks to itself, so it has
// nothing to save on the way.
let had;
async function readView(room, at, since) {
  if (localSession || packaged) return api({op:'view',room,at,since});
  const before = had;
  const reply = await api({op:'view',room,at,since,have:before?.id ?? ''});
  // Something in between can ask for a plain view, to change what is in it.
  if (!reply.id) return reply;
  // If that goes wrong, the next one is a whole page again.
  had = undefined;
  const view = reply.view ?? applyChange(before.view,reply.change);
  had = {id:reply.id,view};
  return view;
}
async function read(room, at, since) {
  let view = await readView(room,at,since);
  if (!view.unchanged) view = placeChoices(view);
  if (!view.unchanged && demo && view.current && view.actor.role === 'reviewer') {
    const agent = await api({op:'view',room,at:view.at,brief:true}, 'Demo agent');
    if (agent.choices.length === 1 && (agent.choices[0].fields || []).every(f => f.default !== undefined)) {
      view.sample = agent.choices[0];
    }
  }
  return view;
}
// `sent` is the form that your own change came from, if it wasn't a button, and
// `saved` says that it went through. `keyed` says that a key sent it.
async function reload(room = frame?.room || 'main', at, discard = false, sent, saved = false, keyed = false) {
  const ticket = ++version;
  const data = await read(room, at);
  if (ticket !== version) return;
  const keep = !discard && data.room === frame?.room && data.current;
  return paint(data, keep ? edits() : new Map(), sent, saved, keyed);
}
const checkFirst = 'Check what you typed before you send it.';
async function lookAgain() {
  const page = await reload();
  if (page) tell([page.kept && page.news && checkFirst,stillThere(page.seen)].filter(Boolean));
}

// Somebody else did something while they are in the middle of a form. The rest of
// the page can show that, if every form that they began is still the same. A list
// to pick from that hangs open, or half a date, can't go to another page. They get
// it when they are done.
let picking = false;
const picks = 'select,input[type^=date],input[type=time]';
function markPicking({type,target,key}) {
  touched = Date.now();
  if (type !== 'input') picking = !!target.matches?.(picks) && !['Escape','Tab'].includes(key);
}
const isPicking = () => composing || !!document.querySelector('.ask') ||
  picking && document.activeElement.matches(picks) && Date.now() - touched < 30000 || [...onPage('[data-key]')].some(input => input.validity.badInput);
const begunForms = () => [...new Set([...onPage('[data-initial]')].filter(isEdited).map(formOf))];
function isStillHere(view) {
  const {key} = document.activeElement.dataset, active = key ? [formOf(document.activeElement)] : [];
  const asked = document.querySelector('.ask')?.dataset.about;
  const keys = choiceKeys(view.choices);
  return [...begunForms(),...active,...asked ? [asked] : []].every(key => view.choices[keys.indexOf(key)]?.offer === choiceOf(key).offer);
}
function putOff(view) {
  hear(view);
  put = true;
  offeredCursor = view.cursor;
  startClock(view);
}

function stopWatching() {
  subscription?.close();
  subscription = undefined;
}
function watchRoom() {
  if (!credential || localSession || subscription) return;
  try {
    subscription = watchSession({
      url:location.origin,authorization:credential,lan:true,
      onCursor:() => poll(),
      onUnauthorized:() => signOut(noKey)
    });
  } catch {
    // An HTTP-only development host can keep using conditional views.
  }
}
// Everything on the page, except for when it was made. An offer has its day.
const looks = ({cursor,rooms,now,lasts,asking,choices,...view}, named = true) => JSON.stringify(
  [view,choices.map(({offer,form_id,...item}) => named ? [form_id,item] : item)]);
async function poll() {
  if (document.hidden) return listenBehind();
  if (!credential || !frame?.current || busy || unconfirmed || polling ||
      dialog.open || Date.now() < pauseUntil) return;
  // The timer retries a deferred update and covers HTTP-only connections.
  // A healthy, idle subscription makes no periodic view requests.
  const known = offeredCursor ?? frame.cursor;
  const late = outdated() || tried() || behind && !editing() || put && !isPicking();
  if (!late && (localSession || subscription?.cursor !== undefined && subscription.cursor <= known)) return;
  const ticket = version;
  polling = true;
  try {
    const view = await read(frame.room, undefined, late ? undefined : known);
    if (ticket !== version || busy || dialog.open) return;
    status('Live');
    if (view.unchanged) return;
    looked = Date.now();
    if (view.at === frame.at) hearAnswers(view.asking);
    if (looks(view) === looks(frame)) {
      // A different room changed, or only the time did. Do not disturb anybody.
      const {cursor,rooms,now,lasts} = view;
      Object.assign(frame,{cursor,rooms,now,lasts});
      offeredCursor = undefined;
      behind = put = false;
      byId('refresh').replaceChildren();
      startClock(view);
      showRooms(view);
    } else if (editing() && isStillHere(view)) {
      if (isPicking()) return putOff(view);
      const before = frame;
      goAlong(view);
      if (personal) newlyAsked(before);
    } else if (editing()) {
      put = false;
      offerUpdate(view);
      if (subscription?.cursor === undefined) pauseUntil = Date.now() + 4000;
    } else {
      const before = frame, moved = view.at !== before.at;
      paint(view,new Map(),undefined,false,false,true);
      if (personal) newlyAsked(before);
      if (moved) announce(personal ? 'This page has changed.' : 'Room updated to step ' + view.at);
    }
  } catch (error) {
    if (ticket !== version) return;
    if (error.code === 'unauthorized') return signOut(noKey);
    pauseUntil = Date.now() + 3000;
    status('Reconnecting');
  } finally {
    polling = false;
  }
}

// Keep the entire original envelope for a lost response. Never move an
// approval to another checkpoint, even if the action looks identical there.
async function commit(request, auth, sent, held = sent ? fieldsOf(sent).map(input => [input,input.value]) : []) {
  if (busy) throw new Error(notYet + 'Try this again in a moment.');
  if (unconfirmed && request !== unconfirmed.request) {
    throw new Error(unsure);
  }
  busy = saving = true;
  ++version;
  status('Saving');
  let receipt;
  const keyed = !!sent && !pressed;
  const there = sent && formNamed(sent)?.contains(document.activeElement);
  const cleared = startOver(held);
  // The next entry starts at the top, unless they are in the middle of it.
  if (there && !resending) nextEntry(formNamed(sent));
  try {
    try { receipt = await api(request, auth); }
    catch (e) {
      if (!e.transient) throw e;
      receipt = await api(request, auth);
    }
    const since = unconfirmed ? startAfresh(sent,held) : [];
    unconfirmed = undefined;
    if (dialog.open) dialog.close();
    const titled = pageTitle();
    const back = request.action.kind === 'undo';
    // Whoever goes back with the keyboard presses the same button again.
    const own = back ? !document.activeElement.matches('.undo') : request.action.kind === 'choose' && auth === credential;
    const begun = begunForms().map(key => [key,choiceOf(key).offer]);
    const page = await reload(receipt.room, undefined, false, sent, own, keyed);
    // Somebody else changed what they were typing in, just before this.
    const other = receipt.revision > request.at + 1 && begun.some(([key,offer]) => ![undefined,offer].includes(choiceOf(key)?.offer));
    if (page?.next && frame.at === receipt.revision) passOn(sent,page.next);
    const words = [...receipt.said ?? []];
    const drafted = ['proposed','revised'].includes(receipt.event.kind);
    if (other) words.push(checkFirst);
    if (drafted && personal) words.push('Sent. It ' + (receipt.event.kind === 'revised' ? 'takes the place of what you asked before, and ' : '') +
      'isn’t done until somebody else approves it.');
    if (back) {
      const last = frame.history.at(-1);
      words.push([actionText(last),last.detail,last.filled].filter(Boolean).join(' · '));
    }
    setDown(since,'What you sent first is saved now. What you typed after that isn’t: ','.',true,'close');
    if ((own || back) && titled === pageTitle()) words.push(arrival(back ? 'Back' : receipt.said?.length ? '' : 'New'));
    tell([...words,page && stillThere(page.seen)].filter(Boolean),
      {first:personal ? drafted ? '' : 'Saved.' : receipt.event.actor.id + ' · ' + verb(receipt.event) + ' · Step ' + receipt.revision});
    if (localSession && frame.reviews.some(review => review.status === 'stale')) {
      byId('reviews').focus({preventScroll:true});
      byId('reviews').scrollIntoView({block:'nearest'});
    } else if (matchMedia('(max-width: 800px)').matches && !page?.stays) {
      const away = drafted && !personal;
      if (away || titled !== pageTitle()) byId(away ? 'reviews' : 'intro').scrollIntoView({block:'start'});
    }
    stir();
  } catch (error) {
    if (!receipt) putBack(cleared,sent);
    if (error.transient) {
      unconfirmed = {request, auth, sent, held};
      if (dialog.open) dialog.close();
      status('Disconnected');
    } else {
      unconfirmed = undefined;
      status('Live');
      if (timeMoved(error,request)) throw error;
      try {
        if (['stale_checkpoint','stale_proposal'].includes(error.code)) {
          if (dialog.open) dialog.close();
          if (dirty()) offerUpdate(await read(request.room));
          else await reload(undefined,undefined,false,sent);
        }
      } finally {
        // They can have pressed more until the page was here.
        letGo();
      }
      if (error.code === 'unauthorized') signOut(noKey);
      halt();
      throw error;
    }
  } finally {
    busy = saving = false;
  }
  if (unconfirmed) {
    letGo();
    showWaiting();
    return showError({message:'It isn’t clear whether this was saved. Try again. It won’t be done twice.' +
      (waiting.length ? ' ' + inShort(waiting) + (halted ? ' isn’t saved yet either.' : ' comes after that.') : '')});
  }
  goOn(receipt.revision);
}
// Somebody else can have done something since they looked, or a day went by. This
// says what they saw. If the page of now has the same, it counts.
const offerOf = (view, {kind,choice}) => kind === 'choose' ? view.choices[choice - 1]?.offer : undefined;
const timeMoved = (error, request) => error.code === 'stale_checkpoint' && error.current === request.at;
async function change(action, auth = credential, at = frame.at, sent) {
  let offer = auth === credential ? offerOf(frame,action) : undefined;
  if (resending) tell();
  else {
    hush();
    // Nobody has seen what is below it yet.
    if (lost[0]?.until === 'press') lost.shift();
    showLost();
  }
  for (let tries = 0;; tries++) {
    const id = crypto.randomUUID ? crypto.randomUUID() :
      Array.from(crypto.getRandomValues(new Uint8Array(16)), n => n.toString(16).padStart(2,'0')).join('');
    const request = {op:'change',id,room:frame.room,at,offer,action};
    try { return await commit(request,auth,sent); }
    catch (error) {
      if (!timeMoved(error,request)) throw error;
      const ticket = version;
      let view;
      // This is still the same press. The next one waits for it.
      busy = saving = true;
      try { view = await read(request.room); }
      catch (error) {
        letGo();
        throw error;
      }
      finally { busy = saving = false; }
      if (ticket !== version) return;
      // It reads the same at this moment, so this is still what they mean.
      const same = view.at === at && sameDay(view,frame) && looks(view,false) === looks(frame,false);
      if (!same || tries > 3) return showLater(view);
      offer = offerOf(view,action);
    }
  }
}
const labelled = label => label + (label.endsWith('?') ? ' ' : ': ');
const asText = fields => fields.map(({label,text}) => labelled(label) + text).join(' · ');
// What they typed has no form any more. It stays until they close it, so that
// they have the time to read and copy it. Then comes the one before. A few words
// go with their next decision, as in `tell`.
let lost = [];
function setDown(fields, before, after = '.', sent = true, until = 'press') {
  if (!fields.length) return;
  const words = before + '“' + asText(fields) + '”' + after;
  // A letter or two that they didn't send are quicker to type again than to copy.
  if (!sent && fields.reduce((sum, {text}) => sum + text.trim().length,0) < 4) return mention(words);
  const all = fields.length > 1 ? asText(fields) : fields[0].text;
  lost.unshift({fields,words,until:all.length > 40 ? 'close' : until});
  showLost();
}
function showLost() {
  const box = byId('lost');
  if (!lost.length) return fill(box,[]);
  const [{fields,words}] = lost;
  const value = fields.map(({label,text,whole = text}) => (fields.length > 1 ? labelled(label) : '') + whole).join('\n');
  const copy = renderCopy({text:'Copy',value});
  copy.dataset.about = words;
  fill(box,[words],copy,closeButton(() => {
    lost.shift();
    showLost();
  }));
}
// Nothing was saved. Show what there is today, with what they typed.
function showLater(view) {
  const day = !sameDay(view,frame);
  const {kept} = paint(view,edits());
  letGo();
  tell([(day ? 'It’s a new day, so this page changed.' : 'This page changed with the time.') + ' Nothing was saved yet. ' +
    (kept ? 'What you typed is still here. ' : '') + 'Take another look first.'],{until:'press'});
  halt();
}
// Takes their latest decision back, or brings back the one that they took back.
const goBack = way => change({kind:'undo',to:frame[way].to});
function choose(item, input) {
  const action = {kind:'choose',choice:item.number,fields:input?.fields};
  if (input?.previewOnly) return previewImpact(item, input.fields);
  return change(action,undefined,undefined,input?.form);
}
async function previewImpact(item, fields) {
  if (busy) throw new Error(notYet + 'Try this again in a moment.');
  const ticket = ++version;
  const inputs = JSON.stringify([...edits()]);
  busy = true;
  try {
    const result = await api({op:'preview',room:frame.room,at:frame.at,choice:item.number,offer:item.offer,fields});
    if (version !== ticket || dialog.open) return;
    if (JSON.stringify([...edits()]) !== inputs) throw new Error('What you typed has changed. Preview it again.');
    impactDialog(result);
  } catch (error) {
    if (ticket !== version) return;
    if (error.code === 'unauthorized') return signOut(noKey);
    if (error.code === 'stale_checkpoint') offerUpdate(await read(frame.room));
    throw error;
  } finally {
    busy = false;
  }
}
function runSample() {
  const item = frame.sample;
  const fields = Object.fromEntries((item.fields || []).map(f => [f.name, f.default]));
  return change({kind:'choose',choice:item.number,fields}, 'Demo agent');
}
