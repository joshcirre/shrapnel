// Transport never evaluates a decision. Even the scripted demo goes
// through the independent agent interface and the normal review process.
const query = new URL(location.href).searchParams;
const dialog = byId('dialog');
const roles = {lead:'Lead · Reviewer',teammate:'Maya · Reviewer',agent:'Demo agent',observer:'Observer'};
let demo = false;
let personal = false;
let credential = '';
let frame;
let busy = false;
let dirty = false;
let version = 0;
let polling = false;
let pauseUntil = 0;
let subscription;
let offeredCursor;
let feedback;
let unconfirmed;

function status(text) {
  byId('connection').textContent = localSession && text === 'Live' ? 'In this tab' : text;
  byId('connection').className = text === 'Live' ? 'connected' : '';
}
function announce(text) {
  byId('announce').textContent = text;
}
function toast(text) {
  clearTimeout(feedback);
  byId('feedback').textContent = text;
  feedback = setTimeout(() => byId('feedback').replaceChildren(), 3600);
}
function showError(error) {
  const node = byId('error');
  node.replaceChildren(el('span','',error.message));
  if (unconfirmed) {
    node.append(button('line', () => commit(unconfirmed.request, unconfirmed.auth, unconfirmed.sent), 'Recover receipt'));
  } else if (credential && error.code !== 'app_fault' && !(personal && error.code === 'session_upgraded')) {
    node.append(button('flat', () => reload(), icon('back'), 'Refresh'));
  }
  node.scrollIntoView({block:'nearest'});
}
async function attempt(operation) {
  if (busy) return;
  try { await operation(); } catch (error) { showError(error); }
}
// Nobody can act on "Division by zero". Say whose mistake it is, and that
// nothing was lost.
function broken({error,reported}) {
  return 'This didn’t work because of a mistake in the app. Nothing was changed. ' +
    (reported ? 'The app’s maker gets a report. It has the numbers involved, but nothing you wrote as text. ' : '') + '(' + error + ')';
}
function reason(body) {
  if (body.code === 'app_fault') return broken(body);
  if (personal && body.code === 'session_upgraded') return 'This app was updated. Close this window and open the app again.';
  return body.error || 'This request failed.';
}
async function api(data, auth = credential) {
  if (localSession) return localSession.request(data,auth);
  let res, body;
  try {
    res = await fetch('/api', {
      method:'POST', redirect:'error', credentials:'omit', signal:AbortSignal.timeout(data.op === 'verify' ? 300000 : 10000),
      headers:{'Content-Type':'application/json', Authorization:auth}, body:JSON.stringify(data)
    });
    body = await res.json();
  } catch {
    throw Object.assign(new Error('The room did not respond. Check your connection.'), {transient:true});
  }
  if (!res.ok) {
    throw Object.assign(new Error(reason(body)), {
      code:body.code, field:body.field, transient:res.status >= 500
    });
  }
  return body;
}

// Preserve manual edits when pulling in new evidence. Untouched suggested
// values follow the new checkpoint. A server-side guard still decides.
function edits() {
  const changed = new Map();
  for (const input of byId('workspace').querySelectorAll('[data-initial]')) {
    if (input.value !== input.dataset.initial) changed.set(input.dataset.key, input.value);
  }
  return changed;
}
const formOf = input => JSON.parse(input.dataset.key)[0];
function fieldsOf(form) {
  return [...byId('workspace').querySelectorAll('[data-key]')].filter(input => formOf(input) === form);
}
// What it held is saved. Every other form keeps its text.
function startOver(form) {
  for (const input of fieldsOf(form)) input.value = input.dataset.initial;
  dirty = edits().size > 0;
}
function offerUpdate(view) {
  byId('refresh').replaceChildren(
    el('div','rewind', el('span','', 'New evidence at step ' + view.at + '. Your edits will be kept.'),
      button('flat', () => reload(), icon('back'), 'Review changes')));
}
async function read(room, at, since) {
  const view = await api({op:'view',room,at,since});
  if (!view.unchanged && demo && view.current && view.actor.role === 'reviewer') {
    const agent = await api({op:'view',room,at:view.at,brief:true}, 'Demo agent');
    if (agent.choices.length === 1 && (agent.choices[0].fields || []).every(f => f.default !== undefined)) {
      view.sample = agent.choices[0];
    }
  }
  return view;
}
// `sent` is the form that your own change came from.
async function reload(room = frame?.room || 'main', at, discard = false, sent) {
  const ticket = ++version;
  const data = await read(room, at);
  if (ticket !== version) return;
  const keep = !discard && data.room === frame?.room && data.current && dirty;
  paint(data, keep ? edits() : new Map(), sent);
}

function stopWatching() {
  subscription?.close();
  subscription = undefined;
}
function watchRoom() {
  if (!credential || localSession || subscription) return;
  try {
    subscription = watchSession({
      url:location.origin,authorization:credential,
      onCursor:() => poll(),
      onUnauthorized:() => signOut('Your key is no longer valid.')
    });
  } catch {
    // An HTTP-only development host can keep using conditional views.
  }
}
async function poll() {
  if (!credential || !frame?.current || busy || unconfirmed || polling || document.hidden ||
      dialog.open || Date.now() < pauseUntil) return;
  // The timer retries a deferred update and covers HTTP-only connections.
  // A healthy, idle subscription makes no periodic view requests.
  if (subscription?.cursor !== undefined && subscription.cursor <= (offeredCursor ?? frame.cursor)) return;
  const ticket = version;
  polling = true;
  try {
    const view = await read(frame.room, undefined, frame.cursor);
    if (ticket !== version || busy || dialog.open) return;
    status('Live');
    if (view.unchanged) return;
    if (view.at === frame.at) {
      // A different room changed. Do not disturb an editor or keyboard focus.
      frame.cursor = view.cursor;
      frame.rooms = view.rooms;
      showRooms(view);
    } else if (dirty || document.activeElement?.closest(':is(#screen,#intro) form')) {
      offerUpdate(view);
      offeredCursor = view.cursor;
      if (subscription?.cursor === undefined) pauseUntil = Date.now() + 4000;
    } else {
      paint(view);
      announce('Room updated to step ' + view.at);
    }
  } catch (error) {
    if (ticket !== version) return;
    if (error.code === 'unauthorized') return signOut('Your key is no longer valid.');
    pauseUntil = Date.now() + 3000;
    status('Reconnecting');
  } finally {
    polling = false;
  }
}

// Keep the entire original envelope for a lost response. Never move an
// approval to another checkpoint, even if the action looks identical there.
async function commit(request, auth, sent) {
  if (busy) throw new Error('Please wait for the current change.');
  if (unconfirmed && request !== unconfirmed.request) {
    throw new Error('Recover the previous receipt before making another change.');
  }
  busy = true;
  ++version;
  status('Saving');
  let receipt;
  try {
    try { receipt = await api(request, auth); }
    catch (e) {
      if (!e.transient) throw e;
      receipt = await api(request, auth);
    }
    unconfirmed = undefined;
    if (sent) startOver(sent);
    if (dialog.open) dialog.close();
    await reload(receipt.room, undefined, false, sent);
    announce(receipt.event.actor.id + ' · ' + verb(receipt.event) + ' · Step ' + receipt.revision);
    if (localSession && frame.reviews.some(review => review.status === 'stale')) {
      byId('reviews').focus({preventScroll:true});
      byId('reviews').scrollIntoView({block:'nearest'});
    } else if (matchMedia('(max-width: 800px)').matches) {
      const destination = ['proposed','revised'].includes(receipt.event.kind) ? 'reviews' : 'intro';
      byId(destination).scrollIntoView({block:'start'});
    }
  } catch (error) {
    if (error.transient) {
      unconfirmed = {request, auth, sent};
      if (dialog.open) dialog.close();
      status('Disconnected');
      showError(new Error('The result is uncertain. Retry safely using the same request ID.'));
    } else {
      unconfirmed = undefined;
      status('Live');
      if (error.code === 'stale_checkpoint' || error.code === 'stale_proposal') {
        if (dialog.open) dialog.close();
        if (dirty) offerUpdate(await read(request.room));
        else await reload(undefined,undefined,false,sent);
      }
      if (error.code === 'unauthorized') signOut('Your key is no longer valid.');
      throw error;
    }
  } finally {
    busy = false;
  }
}
function change(action, auth = credential, at = frame.at, sent) {
  const id = crypto.randomUUID ? crypto.randomUUID() :
    Array.from(crypto.getRandomValues(new Uint8Array(16)), n => n.toString(16).padStart(2,'0')).join('');
  return commit({op:'change',id,room:frame.room,at,action},auth,sent);
}
function choose(item, input) {
  const fields = input?.fields;
  for (const field of item.fields || []) {
    const value = fields?.[field.name];
    if (field.kind === 'Int' && !Number.isSafeInteger(value)) {
      throw Object.assign(new Error('Enter a whole number.'), {field:field.name});
    }
  }
  if (input?.previewOnly) return previewImpact(item, fields);
  return change({kind:'choose',choice:item.number,fields},undefined,undefined,item.form_id);
}
async function previewImpact(item, fields) {
  if (busy) throw new Error('Please wait for the current change.');
  const ticket = ++version;
  const inputs = JSON.stringify([...edits()]);
  busy = true;
  try {
    const result = await api({op:'preview',room:frame.room,at:frame.at,choice:item.number,fields});
    if (version !== ticket || dialog.open) return;
    if (JSON.stringify([...edits()]) !== inputs) throw new Error('Your edits changed. Preview them again.');
    impactDialog(result);
  } catch (error) {
    if (ticket !== version) return;
    if (error.code === 'unauthorized') return signOut('Your key is no longer valid.');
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
