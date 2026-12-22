const pack = JSON.parse(byId('manifest').textContent);
const dialog = byId('dialog');
const encoder = new TextEncoder();
const decoder = new TextDecoder();
let wasm, original, app, initial, book, frame, storageKey, savedData;
const maxRunBytes = 256 * 1024;
const maxRuns = 32;
const lastAppKey = 'shrapnel.recent.' + pack.apps.map(a => a.workspace).join('.');

const feedback = message => tell([message]);
function attempt(fn) {
  try {
    const result = fn();
    if (result instanceof Promise) result.catch(e => feedback(e.message));
  } catch (e) {
    feedback(e.message);
  }
}
function show(title, children, style = '') {
  byId('dialog-title').textContent = title;
  byId('dialog-body').replaceChildren(...children);
  dialog.className = style;
  if (!dialog.open) dialog.showModal();
  byId('dialog-body').scrollTop = 0;
  byId('dismiss').focus({preventScroll:true});
}
function menuItem(symbol, title, detail, handler, active = false) {
  const item = button('menu-item', handler, icon(symbol),
    el('span', '', el('strong', '', title), el('span', 'detail', detail)),
    icon(active ? 'check' : 'right'));
  if (active) item.setAttribute('aria-current', 'true');
  return item;
}

function call(op, data) {
  const input = encoder.encode(JSON.stringify(data));
  const ptr = wasm.input(input.length);
  if (!ptr) throw new Error('Input is too large for the player.');
  new Uint8Array(wasm.memory.buffer, ptr, input.length).set(input);
  const size = wasm.invoke(op);
  const output = new Uint8Array(wasm.memory.buffer, wasm.output(), size);
  const result = JSON.parse(decoder.decode(output));
  if (result.error) throw Object.assign(new Error(result.error), {field:result.field});
  return result;
}
// A run has room for one large file at most.
const roomForFile = () => maxRunBytes - 4096;
// There is no place here to keep what somebody typed before.
const replaced = () => {};
const replay = (run, at, choose = []) => call(1, {run, at, choose});
const currentRun = () => book.runs[book.selected];
const runTitle = n => 'Run ' + padded(n + 1);
// A program that asks for the date starts each run at the moment it begins. It
// is saved with the run, so that ends the same way on any other day.
const begin = () => initial.run.clock ? call(1, {clock:moment()}).run : initial.run;
const began = run => run.clock.now.replace('T', ' ').slice(0, 16);
const identical = (a, b) => JSON.stringify(a) === JSON.stringify(b);

function persist() {
  let message = 'Saved in this browser';
  try {
    if (localStorage.getItem(storageKey) !== savedData) {
      message = 'Another tab changed this run. Export to keep your copy.';
    } else {
      const data = JSON.stringify(book);
      localStorage.setItem(storageKey, data);
      savedData = data;
      localStorage.setItem(lastAppKey, app.workspace);
    }
  } catch {
    message = 'In memory only. Export before closing.';
  }
  byId('storage').replaceChildren(icon('save'), message);
}

function setup(target, incoming) {
  const first = call(0, {source:target.source, seed:target.seed});
  let imported;
  // Validate before replacing the active app or touching local data.
  try {
    if (incoming) imported = replay(incoming);
  } catch (e) {
    if (app) call(0, {source:app.source, seed:app.seed});
    throw e;
  }
  const key = 'shrapnel.player.1.' + first.run.fingerprint;
  let prior = null, restored;
  try {
    prior = localStorage.getItem(key);
    const data = JSON.parse(prior);
    if (data && Array.isArray(data.runs) && data.runs.length > 0 && data.runs.length <= maxRuns &&
        Number.isInteger(data.selected) && data.selected >= 0 && data.selected < data.runs.length &&
        Number.isInteger(data.at) && data.at >= 0 && data.at <= data.runs[data.selected].steps.length) {
      // Only replayed decisions are retained, including when restoring offline.
      restored = {runs:data.runs.map(run => replay(run).run), selected:data.selected, at:data.at};
      // One where nothing happened yet can start today.
      restored.runs = restored.runs.map(run => run.clock && !run.steps.length ? call(1, {clock:moment()}).run : run);
    }
  } catch {
    if (prior) tell(['Saved progress could not be read. Starting a fresh run.'], {until:'close'});
  }
  if (app !== target) blocks = [];
  app = target;
  initial = first;
  storageKey = key;
  savedData = prior;
  book = restored || {runs:[begin()], selected:0, at:0};
  if (imported) {
    const match = book.runs.findIndex(run => identical(run, imported.run));
    if (match >= 0) book.selected = match;
    else if (!currentRun().steps.length) book.runs[book.selected] = imported.run;
    else if (book.runs.length < maxRuns) book.selected = book.runs.push(imported.run) - 1;
    else {
      refresh();
      throw new Error('All run slots are full. Export and remove a run before opening another.');
    }
    book.at = imported.run.steps.length;
  }
  dialog.close();
  refresh();
}

// What somebody typed at a step is there again when they come back to it.
const drafts = new WeakMap();
let shown;

// `saved` is the form that was just sent, and `note` says what else happened.
// Returns whether the cursor is back in that form.
function refresh(next, saved, edited = new Map(), note) {
  moveBack();
  const seen = textInSight();
  shown = {run:currentRun(), at:book.at};
  frame = next || replay(currentRun(), book.at);
  const end = frame.choices.length === 0;
  const earlier = book.at < currentRun().steps.length;
  document.title = frame.title + ' · ' + pack.title;
  byId('library').replaceChildren(el('span', '', frame.title));
  if (pack.apps.length > 1) byId('library').append(icon('down'));
  else byId('library').disabled = true;

  const previous = currentRun().steps[book.at];
  const stays = draw(frame, {pick, trace:jump, previous, saved, save,
    needed:[...edited.keys()].map(key => JSON.parse(key)[0])});
  for (const {input,key} of entries()) {
    if (!edited.has(key)) continue;
    input.value = edited.get(key);
    if (input.matches('textarea')) grow(input);
  }
  renderRail(earlier);

  if (earlier) {
    const help = el('div', 'rewind', icon('fork'),
      el('span', '', 'Previously selected “' + replay(currentRun()).history[book.at] +
        '”. Choose an action to fork here and keep the original.'),
      button('flat', () => jump(currentRun().steps.length), 'Back to latest', icon('arrow')));
    byId('screen').prepend(help);
  }
  if (end) {
    const buttons = el('div', 'finish-controls');
    if (comparisons().length) buttons.append(button('solid accent-fill', compare, icon('compare'), 'Compare runs'));
    if (book.at) buttons.append(button('line', () => jump(book.at - 1), icon('back'), 'Try another choice'));
    const other = pack.apps.length > 1 && pack.apps[(pack.apps.indexOf(app) + 1) % pack.apps.length];
    if (other) buttons.append(button('flat next-app', () => { setup(other); window.scrollTo(0,0); }, other.title, icon('arrow')));
    const finish = el('section', 'panel finish', el('h2','heading','Explore another path'));
    if (Object.keys(frame.origins).length) {
      finish.append(el('p','text','Pick a result marked ↶ to rewind to the decision that changed it.'));
    }
    finish.append(buttons);
    const split = byId('screen').querySelector(':scope > .split:last-child');
    if (buttons.childElementCount && split?.children.length === 2) {
      split.append(el('div', 'stack', split.lastElementChild, finish));
    } else if (buttons.childElementCount) byId('screen').append(finish);
  }
  persist();
  hush();
  tell([...next?.said ?? [], note, next && stillThere(seen)].filter(Boolean), {first:[frame.title, runTitle(book.selected), 'Checkpoint ' + book.at,
    frame.history.at(-1), frame.choices.length ? frame.choices.length + ' choices' : 'Complete'].filter(Boolean).join('. ') + '.'});
  return stays;
}

function renderRail(earlier) {
  const rail = byId('rail');
  const all = earlier ? replay(currentRun()) : frame;
  const checkpoints = el('div', 'checkpoints');
  const at = book.at;
  ['Start', ...all.history].forEach((title, index) => {
    const point = button('point', () => jump(index), el('span', 'dot'), el('span', '', title));
    if (index === at) point.setAttribute('aria-current', 'step');
    if (index > at) point.classList.add('future');
    point.setAttribute('aria-label', 'Checkpoint ' + index + ' · ' + title);
    point.title = 'Checkpoint ' + index + ' · ' + title;
    checkpoints.append(point);
  });
  const selector = button('flat run-selector', runs, icon('fork'), runTitle(book.selected), icon('down'));
  selector.setAttribute('aria-haspopup', 'dialog');
  rail.replaceChildren(selector, el('span','separator'), checkpoints);
  const checkpointLabel = all.history.length ? 'Step ' + at + '/' + all.history.length : 'Start';
  const jumpTo = button('flat mobile-trail', () => show('Checkpoints', ['Start', ...all.history].map((title,index) =>
    menuItem('clock', title, 'Checkpoint ' + index, () => jump(index), index === at))),
    el('span','dot'), checkpointLabel, icon('down'));
  jumpTo.setAttribute('aria-label', checkpointLabel + ' · Checkpoints');
  jumpTo.setAttribute('aria-haspopup', 'dialog');
  rail.append(jumpTo);
  if (!all.history.length) {
    checkpoints.append(el('span', 'hint', 'Every decision saves a checkpoint. Go back to try a different path.'));
  } else {
    const rewind = button('flat rewind-control', () => jump(at - 1), icon('back'), el('span','','Rewind'));
    rewind.disabled = !at;
    rewind.setAttribute('aria-label','Rewind one checkpoint');
    rail.append(rewind);
    const here = checkpoints.querySelector('[aria-current]');
    checkpoints.scrollLeft = Math.max(0, here.offsetLeft + here.offsetWidth - checkpoints.clientWidth + 12);
  }
  if (frame.choices.length) {
    const skip = button('line jump-choices', () => {
      const first = [...onPage(':is(.choice,.compact,.entry [data-field],.details>summary,[role=tab])')]
        .find(node => node.checkVisibility?.() ?? node.offsetParent);
      if (!first) return;
      const group = first.closest('.interactive') || first;
      group.scrollIntoView({block:'start'});
      first.focus({preventScroll:true});
    }, 'Choices', icon('down'));
    rail.append(skip);
  }
}

function changePosition() {
  dialog.close();
  const rail = byId('rail');
  if (rail.getBoundingClientRect().top < -4) rail.scrollIntoView({block:'start'});
  stir();
  const focus = document.querySelector('#screen h2, #intro h1');
  if (focus) {
    focus.tabIndex = -1;
    focus.focus({preventScroll:true});
  }
}

function jump(at) {
  drafts.set(shown.run, (drafts.get(shown.run) ?? new Map()).set(shown.at, edits()));
  book.at = at;
  refresh(undefined, undefined, drafts.get(currentRun())?.get(at));
  changePosition();
}

function addRun(run) {
  if (book.runs.length >= maxRuns) throw new Error('Export and remove a run before creating another.');
  book.selected = book.runs.push(run) - 1;
  book.at = run.steps.length;
}

// Every field on the page, with a name that stays the same when the page is
// drawn again. A form about another row has other names.
function entries() {
  return Array.from(onPage('[data-field]'), input => {
    const {fields} = frame.choices[Number(input.id.split('-')[1])];
    const field = fields.find(field => field.name === input.dataset.field);
    const {key} = input.dataset;
    return {input,key,form:JSON.parse(key)[0],suggested:typedText(field, field.default, input.type !== 'text')};
  });
}

// What they typed in every form but the one they send, with the earlier answers
// around it. Suggestions follow the new page.
function edits(saved) {
  const all = entries();
  const touched = new Set(all.filter(({input}) => input.value !== beganWith(input)).map(({form}) => form));
  touched.delete(saved);
  return new Map(all
    .filter(({input,form,suggested}) => touched.has(form) &&
      (input.value !== suggested || input.value !== beganWith(input)))
    .map(({input,key}) => [key,input.value]));
}

// Its number, because two buttons can do the same.
function pick(choice, request = {picks:[frame.choices.indexOf(choice) + 1]}) {
  const {form:saved, ...decided} = request;
  const edited = edits(saved);
  const steps = currentRun().steps.slice(0,book.at);
  if (encoder.encode(JSON.stringify([steps,decided])).length > maxRunBytes - 1024) {
    throw Object.assign(new Error('A run holds up to 256 KB, and this would be more. Start a new run, or send less at once.'), {code:'too_large'});
  }
  const next = call(1, {run:currentRun(), at:book.at, ...decided});
  const fork = book.at < currentRun().steps.length;
  const elsewhere = drafts.get(currentRun());
  elsewhere?.delete(book.at);
  let note;
  if (fork) {
    addRun(next.run);
    note = 'Forked at checkpoint ' + (next.run.steps.length - 1) + ' · ' + runTitle(book.selected);
  } else {
    if (elsewhere) drafts.set(next.run, elsewhere);
    book.runs[book.selected] = next.run;
    book.at = next.run.steps.length;
  }
  const stays = refresh(next, saved, edited, note);
  if (!stays) changePosition();
}

function library() {
  show('Choose a screen', pack.apps.map((item, index) =>
    menuItem('file', item.title, '0' + (index + 1) + '  /  ' + item.workspace, () => {
      setup(item);
      window.scrollTo(0, 0);
    }, item === app)));
}

function runs() {
  const items = book.runs.map((run, n) => {
    const state = replay(run);
    const title = runTitle(n) + (state.choices.length ? '' : '  ·  Complete');
    const done = state.history.length ? state.history.length + ' decisions  ·  ' + state.history.at(-1) : 'Start';
    const detail = run.clock ? done + '  ·  Set on ' + began(run) : done;
    return menuItem('fork', title, detail, () => {
      book.selected = n;
      jump(run.steps.length);
    }, n === book.selected);
  });
  items.push(menuItem('plus', 'New run', 'Start again and keep the runs above.', () => {
    addRun(begin());
    jump(0);
  }));
  if (book.runs.length > 1) {
    items.push(button('flat remove', () => {
      const current = runTitle(book.selected);
      show('Remove ' + current + '?', [
        el('p', '', 'This removes the selected run from this browser. The other runs will stay saved.'),
        button('solid', () => {
          book.runs.splice(book.selected, 1);
          book.selected = Math.min(book.selected, book.runs.length - 1);
          jump(currentRun().steps.length);
        }, 'Remove ' + current),
        button('line', runs, 'Cancel')
      ]);
    }, icon('trash'), 'Remove current run'));
  }
  show('Your runs', items);
}

function comparisons() {
  const saved = book.runs.map((run, i) => ({run, title:runTitle(i), index:i}))
    .filter(item => item.index !== book.selected && !replay(item.run).choices.length);
  const examples = Object.entries(app.runs).map(([name, run]) => ({title:name, run, scripted:true}));
  // Prefer the player's own completed forks, then a contrasting example.
  return [...saved, ...examples.filter(x => !identical(x.run, frame.run))];
}

// Which metrics people read as 12.50 or as 5 kg.
const amounts = parts => parts.flatMap(part => part.children ? amounts(part.children) :
  part.kind === 'metric' && (part.decimals || part.unit) ? [[part.text, part]] : []);
function compare() {
  const options = comparisons();
  const select = el('select', 'line');
  select.setAttribute('aria-label','Compare with');
  options.forEach((item, index) => select.add(new Option(item.title + (item.scripted ? ' · scripted' : ''), index)));
  const content = el('div','comparison');
  function update() {
    const other = options[Number(select.value)];
    const right = replay(other.run);
    let split = 0;
    while (split < frame.history.length && split < right.history.length &&
      identical(frame.run.steps[split], right.run.steps[split])) split++;
    const leftName = runTitle(book.selected);
    const table = el('table', 'results');
    const tr = (...cols) => el('tr','', ...cols);
    const th = s => el('th','',s);
    const units = new Map([frame, right].flatMap(({elements}) => amounts(elements)));
    function result(state, key, own) {
      const number = state.metrics[key];
      const value = number === undefined ? '—' : units.has(key) ? measured(number, units.get(key).decimals, units.get(key).unit) : String(number);
      if (!Object.hasOwn(state.origins, key)) return el('td','',value);
      const index = state.origins[key];
      const go = button('result-link', () => visit(state,own,index),value,icon('back'));
      go.append(el('span','sr-only',' · ' + key + ' · Review ' + state.history[index]));
      go.title = 'Review ' + state.history[index];
      return el('td','',go);
    }
    const rows = el('tbody','');
    table.append(el('thead','',tr(th('Outcome'),th(leftName),th(other.title))), rows);
    for (const key of new Set([...Object.keys(frame.metrics),...Object.keys(right.metrics)])) {
      const a = frame.metrics[key], b = right.metrics[key];
      const row = tr(th(key),result(frame,key,true),result(right,key,false));
      if (a !== b) row.classList.add('different');
      rows.append(row);
    }
    const apart = frame.run.clock?.now !== right.run.clock?.now;
    const summary = el('p', '', (other.scripted ? 'The other run follows a script. ' : '') + (apart
      ? leftName + ' is set on ' + began(frame.run) + ' and ' + other.title + ' on ' + began(right.run) + ', so the same decisions can end differently.'
      : other.scripted ? 'Both runs start with the same evidence.' : 'These runs started from the same evidence.'));
    const left = el('div', 'path', el('strong', '', leftName));
    const rightPath = el('div', 'path', el('strong', '', other.title));
    function visit(state, own, index) {
      if (!own) {
        const existing = book.runs.findIndex(run => identical(run,state.run));
        if (existing === -1) addRun(state.run);
        else book.selected = existing;
      }
      jump(index);
    }
    function steps(parent, state, own) {
      state.history.forEach((title,i) => {
        const action = button('step-link', () => visit(state,own,i), el('small', '', padded(i+1)), title);
        action.title = 'Inspect the evidence before this decision';
        if (i === split) action.classList.add('divergent');
        parent.append(action);
        const fields = state.inputs?.[i];
        if (fields) {
          const list = el('dl', 'submitted');
          const step = state.run.steps[i];
          const peer = (own ? right : frame).run.steps[i];
          for (const field of fields) {
            const {label, name} = field;
            const value = step.args[name];
            const changed = peer?.action === step.action && value !== peer.args?.[name];
            list.append(el('dt','',label),el('dd',changed ? 'changed-answer' : '',reading(field, value)));
          }
          parent.append(list);
        }
      });
    }
    steps(left,frame,true);
    steps(rightPath,right,false);
    const note = el('p', 'caption', 'Pick a decision to see the evidence just before it. Choosing a new response saves a fork.');
    const action = button('solid', () => jump(split), icon('fork'), 'Go to checkpoint ' + split);
    const heading = identical(frame.run, right.run) ? 'Same decisions' : 'First difference at checkpoint ' + split;
    content.replaceChildren(summary, table, el('h3','',heading),
      el('div','paths',left,rightPath), note, action);
  }
  select.addEventListener('change', () => attempt(update));
  update();
  show('Compare runs', [select,content], 'wide');
}

function download(name, mime, value) {
  const url = URL.createObjectURL(new Blob([value], {type:mime}));
  const link = el('a');
  link.download = name;
  link.href = url;
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 30000);
}
// What is in a file is worked out now, for the page that they look at.
function save({number}) {
  const {file, text} = call(3, {page:{run:currentRun(), at:book.at}, number});
  download(file, 'text/csv;charset=utf-8', text);
}

function share() {
  const name = app.workspace + '-run-' + padded(book.selected+1) + '-step-' + book.at;
  const data = JSON.stringify(frame.run);
  const items = [
    el('p','',runTitle(book.selected) + '  /  Checkpoint ' + book.at + '. Only decisions up to this point are included.'),
    menuItem('download', 'Save a playable copy', 'One HTML file with the player and your checkpoint. Works offline.', () => {
      const copy = original.cloneNode(true);
      copy.querySelector('#start').textContent = data.replaceAll('<', '\\u003c');
      download(name + '.html','text/html', '<!doctype html>\n' + copy.outerHTML);
      dialog.close();
    }),
    menuItem('file','Export run data','A small JSON file for another player or a command-line agent.', () => {
      download(name + '.json','application/json',data);
      dialog.close();
    })
  ];
  if (location.protocol === 'https:' || location.protocol === 'http:') {
    const here = new URL(location.href);
    const bytes = encoder.encode(data);
    if (bytes.length < 4500) {
      here.hash = 'run=' + btoa(Array.from(bytes, n => String.fromCharCode(n)).join(''));
      const local = ['localhost','127.0.0.1','[::1]'].includes(location.hostname);
      items.push(menuItem('link', local ? 'Copy local link' : 'Copy checkpoint link',
        local ? 'Only works on this computer while the server is running.' : 'Anyone with this URL can replay these decisions.', async () => {
          try {
            await navigator.clipboard.writeText(here.href);
            dialog.close();
            feedback('Copied checkpoint link');
          } catch {
            const field = el('input','line');
            field.value = here.href;
            field.readOnly = true;
            field.setAttribute('aria-label','Checkpoint link');
            show('Copy this link',[field]);
            field.select();
          }
        }));
    }
  }
  show('Share this checkpoint', items);
}

function importRun(run) {
  const target = pack.apps.find(a => a.workspace === run?.workspace);
  if (!target) throw new Error('Choose a run JSON file for a screen in this player.');
  setup(target, run);
  feedback('Opened ' + target.title + ' at checkpoint ' + book.at);
}

function fromHash() {
  if (!location.hash.startsWith('#run=')) return false;
  if (location.hash.length > 8192) throw new Error('Checkpoint link is too long.');
  const text = decoder.decode(Uint8Array.from(atob(location.hash.slice(5)), c => c.charCodeAt(0)));
  importRun(JSON.parse(text));
  history.replaceState(null, '', location.pathname + location.search);
  return true;
}

function source() {
  const help = el('p','caption','The source includes the full simulation and can reveal the solution.');
  const tabs = Object.keys(app.runs).length ? ['Screen','Program','Examples','Agent'] : ['Screen','Program','Agent'];
  const panel = sourcePanel(app.source,tabs,'Screen',() => call(2,{run:frame.run}));
  // Use the compiled program (including imports) and original public seed.
  // A downloaded project starts fresh, independent of the selected run.
  const name = app.workspace;
  const files = el('div', 'project-files',
    button('line', () => download(name + '.shr', 'text/plain', app.source), icon('download'), name + '.shr'),
    button('line', () => download(name + '.seed.json', 'application/json', app.seed), icon('download'), name + '.seed.json'));
  const local = el('p', 'caption', 'Save both files in one folder, then run ',
    el('code', '', 'frag --app ' + name + '.shr play --agent --brief'), ' to see the first choices.');
  show('Shrapnel · ' + name, [help,...panel,files,local], 'wide');
}

async function start() {
  // Capture the blank document before any run data is rendered. Export never
  // serializes the active page, local storage or branches from other runs.
  original = document.documentElement.cloneNode(true);
  const bytes = Uint8Array.from(atob(byId('runtime').textContent), c => c.charCodeAt(0));
  wasm = (await WebAssembly.instantiate(bytes, {})).instance.exports;
  byId('brand').textContent = pack.title;
  if (pack.gallery && ['https:', 'http:'].includes(location.protocol)) {
    const back = el('a', 'brand gallery', icon('arrow'), el('span', '', pack.gallery === '/' ? 'Home' : 'All demos'));
    back.setAttribute('aria-label', back.textContent);
    back.href = pack.gallery;
    byId('brand').closest('.brand').replaceWith(back);
  }
  byId('open').append(icon('open'), el('span','','Open run'));
  byId('share').append(icon('share'), el('span','','Share run'));
  byId('dismiss').append(icon('close'));
  byId('source').append(icon('code'),'View Shrapnel');
  byId('library').onclick = () => attempt(library);
  byId('share').onclick = () => attempt(share);
  byId('open').onclick = () => byId('file').click();
  byId('source').onclick = () => attempt(source);
  byId('dismiss').onclick = () => dialog.close();
  keepRoom();
  dialog.addEventListener('click', e => {
    if (e.target !== dialog) return;
    const r = dialog.getBoundingClientRect();
    if (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom) dialog.close();
  });
  byId('file').onchange = () => attempt(async () => {
    const file = byId('file').files[0];
    byId('file').value = '';
    if (!file) return;
    if (file.size > maxRunBytes) throw new Error('Choose a run JSON file under 256 KB.');
    let run;
    try { run = JSON.parse(await file.text()); }
    catch { throw new Error('Choose a valid JSON run. Open playable HTML copies directly in your browser.'); }
    importRun(run);
  });
  window.addEventListener('keydown', e => {
    if (dialog.open || e.ctrlKey || e.metaKey || e.altKey || e.repeat || !frame) return;
    if (e.target.matches('input,textarea,select,[contenteditable]')) return;
    const option = /^[1-9]$/.test(e.key) && numbered(e.key);
    if (option) {
      e.preventDefault();
      option.click();
    }
  });
  window.addEventListener('hashchange', () => attempt(fromHash));
  const embedded = JSON.parse(byId('start').textContent);
  try {
    if (fromHash()) return;
    if (embedded) return importRun(embedded);
  } catch (error) { tell([error.message], {until:'close'}); }
  let last;
  try { last = localStorage.getItem(lastAppKey); } catch { /* file storage can be unavailable */ }
  setup(pack.apps.find(item => item.workspace === last) || pack.apps[0]);
}

window.addEventListener('DOMContentLoaded', () => start().then(firstField).catch(error => {
  byId('screen').replaceChildren(el('div','panel',el('h1','heading','The player could not start'),el('p','',error.message)));
}));
