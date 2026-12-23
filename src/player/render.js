// Render only semantic nodes supplied by the interpreter. Text, including
// interpolated table data, is always placed in text nodes.
const byId = id => document.getElementById(id);
function el(tag, className, ...children) {
  const element = document.createElement(tag);
  if (className) element.className = className;
  element.append(...children.filter(child => child !== undefined && child !== null));
  return element;
}

// Whatever a page says by itself has one place, which is a part of the page: a
// line at its end, or in the bar of a packaged app. So nothing lies under it.
function announce(text) {
  byId('announce').textContent = text;
}
const barOfApp = () => document.querySelector('.personal #workspace:not([hidden]) footer');
function settle() {
  const box = byId('notices');
  const home = dialog.open ? dialog : barOfApp() ?? byId('content');
  if (box.parentNode === home) return;
  if (home.matches('footer')) home.prepend(box);
  else home.append(box);
}
// One message, and what somebody can do about it. A screen reader doesn't hear
// the same one again.
function fill(box, texts, ...buttons) {
  settle();
  const words = el('div','words',...texts.map(text => el('p','',text)));
  if (box.getAttribute('role') === 'status' && box.firstChild?.textContent === words.textContent) return;
  if (box.contains(document.activeElement)) byId('content').focus({preventScroll:true});
  const changes = box.firstChild || texts.length;
  box.replaceChildren(...texts.length ? [words,...buttons.filter(Boolean)] : []);
  // Not before that. At its end, the page slides along when it gets shorter.
  if (changes) stir();
  // Each can be cut short by what stands below it.
  for (const node of byId('notices').querySelectorAll('.words')) node.tabIndex = node.scrollHeight > node.clientHeight ? 0 : -1;
  makeRoom();
}
// Half of an amount or a day would say something else. Not every language has
// spaces, so a letter ends a number too.
const asWhole = /\d{1,2} (?:Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)\p{L}*(?: \d{4}(?!\S?\d))?|[^\s\p{L}]*\d[^\s\p{L}]*/gu;
function cutTo(most, text) {
  if (text.length <= most) return text;
  const end = most - 1;
  // No day is longer than this, and to look through all of a long text takes long.
  const half = [...text.slice(0,most + 20).matchAll(asWhole)].find(({0:part,index}) => index < end && index + part.length > end);
  const before = half && text.slice(0,half.index).replace(/[\s,·:\p{Sc}]+$/u,'');
  return (before || text.slice(0,end)) + '…';
}
function closeButton(close) {
  const node = plainButton('flat square',() => {
    close();
    byId('content').focus({preventScroll:true});
  },icon('close'));
  node.setAttribute('aria-label','Close message');
  return node;
}
// What somebody only has to notice goes away after a while, and when they go on.
// `until` is for what they would miss then: 'press' stays until their next
// decision, and 'close' until they close it. One can lead to a part of the page
// with `show`, until `seen` says that they are there.
let told = [];
let ticking, appeared;
function tell(said = [], {until, first} = {}) {
  const more = said.map(one => ({...(typeof one === 'string' ? {text:one} : one),until}));
  const heard = [first,...more.map(({text}) => text)].filter(Boolean);
  if (heard.length) announce(heard.join(' '));
  showTold(told.filter(one => one.until && !more.some(({text}) => text === one.text)).concat(more));
}
// Says something small next to that. It also goes away by itself, but not because
// the page has more to say.
function mention(text) {
  announce(text);
  showTold([...told.filter(one => one.text !== text),{text,until:'soon'}]);
}
const isBrief = ({until}) => !until || until === 'soon';
// They go on with something else. `all` takes what they haven't closed as well.
function hush(all = false) {
  showTold(told.filter(({until}) => !all && until === 'close'));
}
function showTold(next) {
  clearInterval(ticking);
  if (!told.length) appeared = performance.now();
  told = next;
  const box = byId('said');
  const leads = told.find(one => one.show);
  const others = () => told.filter(one => one !== leads);
  fill(box,told.map(({text}) => text).filter(Boolean),leads && plainButton('line',() => {
    showTold(others());
    leads.show();
  },leads.label ?? 'Show'),closeButton(() => hush(true)));
  // Long enough to read it, and it waits while they do. It can also come up under
  // a mouse that rests.
  const letters = told.reduce((sum, one) => sum + (isBrief(one) ? one.text.length : 0),0);
  let left = Math.max(leads ? 15000 : 4000,4000 + 60 * letters);
  if (letters) ticking = setInterval(() => {
    if (leads?.seen?.()) return showTold(others());
    const over = matchMedia('(hover:hover)').matches && box.matches(':hover') && place?.came > appeared;
    if (document.hidden || dialog.open && !dialog.contains(box) || over || box.matches(':focus-within')) return;
    left -= 500;
    if (left <= 0) showTold(told.filter(one => !isBrief(one)));
  },500);
}
// That place takes room where the page was. Nothing that somebody can press or
// type in ends up below it: the page moves up by as much as that takes, and back
// when it is drawn again, or it would creep. Not after a press with a mouse or a
// finger, or when the mouse is on its way. The next press would land on something
// else. Then only a question and the field with the cursor are kept clear.
let ground, raised;
const isPointing = () => pressed || strides > 2;
// How much of the window the keyboard of a phone covers.
function keyboard() {
  const view = window.visualViewport;
  const covered = view && view.scale < 1.1 ? document.documentElement.clientHeight - view.height - view.offsetTop : 0;
  return covered > 80 ? covered : 0;
}
function floor() {
  const {top, height} = (barOfApp() ?? byId('notices')).getBoundingClientRect();
  return Math.min(height ? top : Infinity,document.documentElement.clientHeight - keyboard());
}
function makeRoom() {
  if (dialog.open) return;
  const root = document.documentElement;
  root.style.setProperty('--keyboard',keyboard() + 'px');
  const now = floor();
  const size = [root.clientWidth,root.clientHeight,keyboard()].join();
  const before = ground?.size === size ? ground.floor : now;
  ground = {floor:now,size};
  root.style.setProperty('--bar',(root.clientHeight - now) + 'px');
  if (now > before - 1) return;
  const cursor = document.activeElement;
  const kept = isPointing() ? '.ask,:is(input,select,textarea):focus' : 'button,a,input,select,textarea,summary,.ask';
  const under = [...document.querySelectorAll('#content :is(' + kept + ')')].map(node => {
    const {top, bottom} = node.getBoundingClientRect();
    return bottom > now && (bottom < before + 1 || node === cursor && top < before) && !node.closest('#notices,.personal footer') ? bottom : 0;
  });
  const by = Math.ceil(Math.max(...under) - now + 6);
  if (by < 7) return;
  const from = window.scrollY;
  keepPlaces(true,before);
  window.scrollBy(0,by);
  stir();
  raised = {by:window.scrollY - from,at:window.scrollY,floor:before};
}
function moveBack() {
  if (raised && !isPointing() && window.scrollY === raised.at) {
    keepPlaces();
    window.scrollTo(window.scrollX,raised.at - raised.by);
    stir();
    ground.floor = raised.floor;
  }
  raised = undefined;
}
// Whatever else changes the size of that place, such as a name that gets longer.
function keepRoom() {
  const watch = new ResizeObserver(makeRoom);
  for (const node of document.querySelectorAll('#notices,footer')) watch.observe(node);
  for (const kind of ['resize','scroll']) window.visualViewport?.addEventListener(kind,makeRoom);
  window.addEventListener('resize',makeRoom);
  dialog.addEventListener('close',settle);
  dialog.addEventListener('close',stir);
}

const strokes = {
  down: 'M6 9l6 6 6-6',
  right: 'M9 5l7 7-7 7',
  arrow: 'M4 12h16m-7-7 7 7-7 7',
  close: 'm6 6 12 12M18 6 6 18',
  open: 'M3 7V5a1 1 0 0 1 1-1h5l3 3h8a1 1 0 0 1 1 1v1M3 7v11a2 2 0 0 0 2 2h14l3-10H7L4 20',
  file: 'M14 2H5v20h14V7l-5-5Zm0 0v5h5M9 12h6M9 16h4',
  share: 'M12 15V3m-5 5 5-5 5 5M4 13v7h16v-7',
  download: 'M12 3v12m-5-5 5 5 5-5M4 17v4h16v-4',
  link: 'M10 13a5 5 0 0 0 7 .5l4-4a5 5 0 0 0-7-7L11 5M14 11a5 5 0 0 0-7-.5l-4 4a5 5 0 0 0 7 7L13 19',
  fork: 'M6 8v8m0 0c0-6 12-1 12-8M3 5a3 3 0 1 0 6 0 3 3 0 1 0-6 0m12 0a3 3 0 1 0 6 0 3 3 0 1 0-6 0M3 19a3 3 0 1 0 6 0 3 3 0 1 0-6 0',
  compare: 'M3 8h17l-4-4M21 16H4l4 4',
  clock: 'M21 12a9 9 0 1 1-9-9 9 9 0 0 1 9 9ZM12 7v5l3 2',
  back: 'M4 10a8 8 0 1 1 1 7M4 4v6h6',
  again: 'M20 10a8 8 0 1 0-1 7M20 4v6h-6',
  check: 'M4 12l5 5L20 6',
  code: 'm7 7-5 5 5 5M17 7l5 5-5 5M14 4l-4 16',
  plus: 'M12 5v14M5 12h14',
  search: 'M18 11a7 7 0 1 1-14 0 7 7 0 0 1 14 0Zm-2 5 4.5 4.5',
  trash: 'M4 6h16M9 6V3h6v3M6 6l1 15h10l1-15M10 10v7m4-7v7',
  save: 'M3 4h15l3 3v14H3ZM7 4v6h9V4M8 21v-7h8v7',
  copy: 'M9 9h11v11H9ZM5 15H4V4h11v1',
  print: 'M7 8V3h10v5M7 17H3V8h18v9h-4M7 14h10v7H7Z'
};

function icon(name) {
  const ns = 'http://www.w3.org/2000/svg';
  const svg = document.createElementNS(ns, 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('aria-hidden', 'true');
  svg.classList.add('icon');
  const path = document.createElementNS(ns, 'path');
  path.setAttribute('d', strokes[name]);
  svg.append(path);
  return svg;
}

function plainButton(className, handler, ...children) {
  const node = el('button', className, ...children);
  node.type = 'button';
  node.addEventListener('click', handler);
  return node;
}
const button = (className, handler, ...children) => plainButton(className, () => attempt(handler), ...children);

const padded = n => String(n).padStart(2, '0');
const tags = { title:'h1', heading:'h2', text:'p', caption:'p', label:'span', badge:'span', code:'code' };

const solid = tone => tone && tone !== 'normal' ? 'solid ' + tone : 'solid';
// Asks in the place of a button. A packaged app may have no dialog of its own.
// Afterwards the cursor goes `back` to where it was.
function ask(node, item, back, perform) {
  // One question at a time. Asking another one takes this one back.
  document.querySelector('.ask .line')?.click();
  const question = el('p', 'question', item.confirm);
  question.id = 'question';
  const close = () => {
    keepPlaces();
    added.remove();
    node.hidden = false;
    stir();
    back.focus({preventScroll:true});
  };
  // Beside “Cancel this booking”, that word would be the other answer.
  const cancel = plainButton('line', close, /\bcancel/i.test(item.label + ' ' + item.confirm) ? 'Go back' : 'Cancel');
  const go = plainButton(solid(item.tone), () => {
    close();
    perform();
  }, item.label);
  const box = el('div', 'ask', question, el('div', 'ask-actions', cancel, go));
  box.dataset.about = node.dataset.choice ?? node.closest('.entry').dataset.form;
  box.setAttribute('role', 'group');
  box.setAttribute('aria-labelledby', question.id);
  const added = putAfter(node, box);
  node.hidden = true;
  cancel.focus({preventScroll:true});
  box.scrollIntoView({block:'nearest'});
  stir();
}
// Also when they clicked beside it, and the cursor is somewhere else by now.
document.addEventListener('keydown', event => {
  if (event.key !== 'Escape' || event.defaultPrevented || dialog.open || event.target.closest?.('input,textarea,select')) return;
  const cancel = document.querySelector('.ask .line');
  if (cancel) event.preventDefault();
  cancel?.click();
});

// The decision behind a choice. The same form can be on a page twice.
function choiceKeys(choices) {
  const seen = new Map();
  return choices.map(item => {
    const key = item.form_id ?? JSON.stringify(item.decision ?? [item.action, item.label, item.detail]);
    const count = (seen.get(key) || 0) + 1;
    seen.set(key, count);
    return count > 1 ? key + '#' + count : key;
  });
}

// A form exposes only the named inputs. The interpreter supplies any fixed
// arguments and checks the submission just as it does for a text agent.
function renderForm(item, index, page, trail) {
  const {previous} = page;
  const form = el('form', 'entry');
  form.noValidate = true;
  form.setAttribute('aria-label', item.label);
  form.dataset.form = page.keys[index];
  // Right below the name of what it is about, the same name says nothing new.
  if (item.detail && !trail.includes(item.detail)) form.append(el('p', 'detail', item.detail));
  const inputs = new Map();
  const error = el('div', 'entry-error');
  error.setAttribute('role', 'alert');
  const fixed = Object.entries(item.decision?.args || {});
  const editing = previous && previous.action === item.decision?.action &&
    fixed.every(([name, value]) => JSON.stringify(previous.args?.[name]) === JSON.stringify(value));
  for (const field of item.fields) {
    const id = 'field-' + index + '-' + field.name;
    const label = el('label', '', field.label);
    label.htmlFor = id;
    const input = control(field, editing ? previous.args[field.name] : field.default, page.lists);
    input.id = id;
    const texts = field.suggest === undefined ? undefined : textsOf(field, page);
    if (texts) input.setAttribute('list', texts.id);
    input.dataset.field = field.name;
    // A whole file is too much for an attribute.
    if (field.file) input.initial = input.value;
    input.dataset.initial = field.file ? '' : input.value;
    input.dataset.key = JSON.stringify([form.dataset.form, field.name]);
    input.autocomplete = 'off';
    input.required = !field.optional;
    input.disabled = page.readOnly;
    const problem = el('span', 'entry-error');
    problem.id = id + '-error';
    const maybe = field.optional ? el('span', 'optional', 'optional') : null;
    if (maybe) maybe.id = id + '-optional';
    input.setAttribute('aria-describedby', (maybe ? maybe.id + ' ' : '') + problem.id);
    input.addEventListener('input', () => {
      delete form.dataset.saved;
      handleOf(input).removeAttribute('aria-invalid');
      problem.textContent = '';
      error.textContent = '';
    });
    inputs.set(field.name, {field, input, problem});
    form.append(el('div', 'entry-field', maybe ? el('div', 'entry-label', label, maybe) : label, input,
      field.file && fileBox(field, input, label), texts?.parentElement ? null : texts, problem));
  }
  const submit = el('button', solid(item.tone), item.label, icon('arrow'));
  submit.type = 'submit';
  const preview = page.preview ? el('button', 'line', page.preview) : null;
  if (preview) preview.type = 'submit';
  const actions = preview ? el('div', 'entry-actions', submit, preview) : submit;
  submit.disabled = page.readOnly;
  form.append(error, actions);

  function fail(target, message) {
    target.problem.textContent = message;
    handleOf(target.input).setAttribute('aria-invalid', 'true');
  }
  // Going to a field reads out what is wrong with it. Staying there doesn't.
  function lead({input, problem}) {
    if (handleOf(input) === document.activeElement) announce(problem.textContent);
    handleOf(input).focus();
  }
  // Says everything that is missing at once, and starts with the first.
  function read() {
    const values = Object.create(null);
    const wrong = [];
    for (const [name, target] of inputs) {
      target.problem.textContent = '';
      handleOf(target.input).removeAttribute('aria-invalid');
      try {
        values[name] = readField(target.field, target.input);
        // Show how a number was read, also if Enter sent it.
        if (target.field.decimals || target.field.kind === 'Int' && target.input.value.trim()) target.input.value = typedText(target.field, values[name]);
      } catch (e) {
        fail(target, e.message);
        wrong.push(target);
      }
    }
    if (wrong.length) lead(wrong[0]);
    return wrong.length ? undefined : values;
  }
  let sending = false;
  async function send(previewOnly) {
    const fields = read();
    if (!fields) return;
    sending = true;
    if (preview) preview.disabled = true;
    try {
      await page.pick(item, {picks:[index + 1], fields, form:form.dataset.form, ...(previewOnly && {previewOnly})});
    } catch (e) {
      // The page can have been drawn again by now, without this form.
      if (!form.isConnected) return attempt(() => { throw e; });
      const longest = () => [...inputs.values()].sort((a, b) => b.input.value.length - a.input.value.length)[0];
      const target = e.code === 'too_large' ? longest() : inputs.get(e.field);
      if (target) {
        fail(target, e.message);
        lead(target);
      } else {
        error.textContent = e.message;
        error.scrollIntoView({block:'nearest'});
      }
      // They can be in another tab by now.
      if (!isShown(form)) tell([leadTo(e.message,() => fieldsIn(formNamed(form.dataset.form)).find(input =>
        !target || input.dataset.field === target.field.name))],{until:'press'});
    } finally {
      sending = false;
      if (preview) preview.disabled = false;
    }
  }
  form.addEventListener('submit', event => {
    event.preventDefault();
    const previewOnly = !!preview && event.submitter === preview;
    // The field still has what was there before. What waits for its turn can go.
    const slow = !('agreed' in form.dataset) && [...inputs.values()].find(({input}) => chosen.has(input.dataset.key));
    if (slow) {
      fail(slow, '“' + chosen.get(slow.input.dataset.key).name + '” is still being read. Press again in a moment.');
      return lead(slow);
    }
    const asks = item.confirm && item.confirm !== form.dataset.agreed && !previewOnly;
    if (page.readOnly || page.later?.(form.dataset.form, {sending,asks,read})) return;
    const open = form.querySelector('.ask .line');
    if (open) return open.focus();
    error.textContent = '';
    if (!asks) send(previewOnly);
    else if (read()) ask(actions, item, form.contains(document.activeElement) ? document.activeElement : submit, () => agree(form,item.confirm));
  });
  form.addEventListener('pointerdown', () => { delete form.dataset.saved; });
  // Whether they went into the texts that a field suggests, and picked none yet.
  let picking = false;
  form.addEventListener('input', () => { picking = false; });
  form.addEventListener('keydown', event => {
    if (event.key === 'Tab') picking = false;
    else if (event.target.list && ['ArrowDown','ArrowUp'].includes(event.key)) picking = true;
    if (event.key === 'Tab') delete form.dataset.saved;
    // One Enter or space too many, right after they sent it, would open the panel for
    // a file. A space does that when it comes up.
    if (['Enter',' '].includes(event.key) && event.target.matches('.choose')) {
      if (form.dataset.saved === 'slip' && performance.now() - stirred < 1000) {
        event.preventDefault();
        space = undefined;
      }
      delete form.dataset.saved;
    }
    // The Enter that picks a word while composing is not for the form.
    if (event.key !== 'Enter' || event.isComposing || event.keyCode === 229 || !event.target.matches('[data-field]')) return;
    const text = event.target.matches('textarea');
    if (text && !event.metaKey && !event.ctrlKey && (event.shiftKey || !event.target.matches('.line-field'))) return;
    if (event.target.matches('select')) return;
    // It was just saved and nobody has typed. A second Enter is a slip.
    const slip = event.repeat || form.dataset.saved === 'slip';
    delete form.dataset.saved;
    // The browser knows whether this Enter picks a text or sends the form. In
    // Safari any Enter while it shows some would only close them.
    if (picking && event.target.list && !slip) return;
    event.preventDefault();
    if (!slip) form.requestSubmit(submit);
  });
  return form;
}

// Sends a form whose question they answered, if it asks one.
function agree(form, question = '') {
  form.dataset.agreed = question;
  form.requestSubmit(form.querySelector('[type=submit]'));
  delete form.dataset.agreed;
}

function renderButton(part, page) {
  const {index} = part;
  const item = page.frame.choices[index];
  const pick = () => attempt(() => page.pick(item), page.keys[index]);
  let option;
  if (page.small.has(part)) {
    const text = el('span', 'compact-label', item.label);
    option = el('button', 'compact', text);
    if (item.detail) {
      const told = page.small.get(part);
      if (!told) text.title = item.detail;
      (told ? text : option).append(el('span', told ? 'detail' : 'sr-only', ' · ' + item.detail));
    }
  } else {
    const number = page.plain ? el('kbd') : null;
    number?.setAttribute('aria-hidden', 'true');
    const copy = el('span', 'choice-copy', el('strong', '', item.label));
    if (item.detail) copy.append(el('span', 'detail', item.detail));
    option = el('button', 'choice', number, copy, icon('arrow'));
  }
  if (item.tone && item.tone !== 'normal') option.classList.add(item.tone);
  if (item.primary) option.classList.add('primary');
  option.type = 'button';
  option.disabled = page.readOnly;
  option.dataset.choice = page.keys[index];
  // Keys that press a button leave the cursor where it was.
  option.addEventListener('click', event =>
    item.confirm ? ask(option, item, event.isTrusted ? option : document.activeElement, pick) : pick());
  return option;
}

// What makes a button the same one to a person, also on the next page. "Next
// month" is, although it leads somewhere else by then, and so is "Add 1 · 3 so
// far". One for another row isn't, and neither is one that nobody can tell from
// others that came or went. Where only a number tells them apart, as with years to
// pick from, another number is another button.
const undated = text => text.replace(/\b(?:(?:jan|febr)(?:uary)?|feb|mar(?:ch)?|apr(?:il)?|may|june?|july?|aug(?:ust)?|sep(?:tember)?|oct(?:ober)?|(?:nov|dec)(?:ember)?|(?:mon|tues?|wed(?:nes)?|thu(?:rs)?|fri|sat(?:ur)?|sun)(?:day)?)\b/gi,'#')
  .replace(/\d+/g,'#');
let signs = new Map();
function signsOf({choices,rows = []}, keys) {
  const found = new Map();
  for (const [i, {label,detail = '',fields,confirm,tone,row = rows[i]}] of choices.entries()) {
    const name = JSON.stringify([!!fields,row || '',undated(label)]);
    const sign = {key:keys[i],form:!!fields,name,label,row:!!row,detail:undated(detail),each:!fields && !confirm && tone !== 'danger',words:[label,detail].filter(Boolean).join(' · ')};
    found.has(name) ? found.get(name).push(sign) : found.set(name,[sign]);
  }
  for (const alike of found.values()) if (alike.length > 1) alike.forEach((sign, at) => { sign.place = [at,alike.length,sign.label].join(); });
  return new Map([...found.values()].flat().map(sign => [sign.key,sign]));
}
// The number in a key only says how many before it do the same. Those come and go.
const decides = key => key?.replace(/#\d+$/,'');
const isSame = (one, other) => one?.name === other?.name &&
  (decides(one?.key) === decides(other?.key) || one.place === other.place && (one.row || one.detail === other.detail));
// A button or a form of the program, or else what it says, and what it is about
// if others say the same.
function pressedOn(target) {
  const node = target.closest?.('button,a,summary');
  if (!node) return;
  const form = node.matches('.entry [type=submit]:not(.line)') && node.form.dataset.form;
  const words = node.getAttribute('aria-label') ?? node.textContent;
  const about = node.closest('[data-about]')?.dataset.about ?? '';
  const {way} = node.dataset;
  return signs.get(node.dataset.choice ?? form) ?? {asked:!!node.closest('.ask'),words,name:(way ?? node.href ?? words) + about,each:!!way};
}
// The same one on this page. If there are more, it is the one that decides the same.
const signAgain = on => isSame(signs.get(on.key),on) ? signs.get(on.key) : [...signs.values()].find(one => isSame(one,on));
function nodeOf(on) {
  const key = signAgain(on)?.key;
  const nodes = [...document.querySelectorAll('button,a,summary')]
    .filter(node => isShown(node) && (key === undefined ? isSame(pressedOn(node),on) : pressedOn(node) === signs.get(key)));
  const under = place && document.elementFromPoint(place.x,place.y);
  return nodes.find(node => node.contains(under)) ?? nodes[0];
}

// When the page changes, something else can come under a pointer that rests.
// Nobody has seen that yet, so for a moment a press there does nothing, and the
// page says so. Whoever came to that place just before gets what they came for,
// wherever it is now. Keys have rules of their own.
let place, aim, stirred = -Infinity, scrolled, resting;
function stir() {
  stirred = performance.now();
  scrolled = window.scrollY;
  clearTimeout(resting);
  resting = setTimeout(see,600);
}
// By then they can have seen it. But whoever hasn't moved since the bar or a notice
// grew over their hand didn't come for that.
const isAbove = target => !!target.closest?.('#notices,.personal footer');
const timeFor = target => isAbove(target) && !place.above ? 2000 : 600;
function see(waited = 600) {
  const target = place && document.elementFromPoint(place.x,place.y);
  if (!target) return;
  const time = timeFor(target);
  if (time > waited) resting = setTimeout(see,time - waited,time);
  else Object.assign(place,{on:pressedOn(target),field:target.dataset?.key,above:isAbove(target)});
}
// A hand that was on its way when the page changed goes to where something was
// when they looked. So at first a press is for what the page before had in that
// place. A little later nobody can tell which one they saw. That takes longer if
// somebody else changed it. In a quarter of a second nobody sees that a page has
// changed and sets out for another place, or turns a hand that is on its way.
let pages = [], setOut, moves = -Infinity, strides = 0, rests = {};
const recent = () => pages.filter(({until}) => performance.now() - until < 600);
function keepPlaces(own = true, low = floor()) {
  // Nobody came for what stood there for a moment only.
  const last = pages.at(-1);
  if (last && performance.now() - last.until < 50) {
    last.own &&= own;
    return;
  }
  // What is folded away has a size as well.
  const spots = [...document.querySelectorAll('#content :is(button,a,summary,[data-key])')]
    .filter(isShown)
    .map(node => ({on:pressedOn(node),field:node.dataset.key,box:node.getBoundingClientRect()}));
  pages = [...recent(),{until:performance.now(),own,spots,low}];
}
// What was below the bar or a notice, nobody could press.
const wasAt = ({spots,low}, x, y) =>
  spots.find(({box}) => y < low && x >= box.left && x <= box.right && y >= box.top && y <= box.bottom) ?? {};
// What a hand came for that set out at `went`, if that can be something else than
// `on`. `sure` says that they can't have seen another page.
function cameFor({x,y,since}, on, went) {
  const now = performance.now();
  const isFor = page => page?.until < since && went < page.until + 250;
  // Nobody can press for a page yet that came less than a third of a second ago,
  // unless they set out late enough to have seen it.
  const had = pages.filter((page, i) => isFor(page) && !(isFor(pages[i - 1]) && now - pages[i - 1].until < 350));
  const saw = had.find(({until}) => now - until < 200);
  // A hand that set out right after a change can still go for the page before that.
  const could = had.filter(page => saw ? page === saw || went > page.until :
    now - page.until < (page.own ? 400 : 600) || now - went < 250);
  const spots = could.map(page => wasAt(page,x,y));
  const spot = spots.find(one => !isSame(one.on,on)) ?? spots[0];
  return spot && {on:spot.on,field:spot.field,sure:!!saw && spots.every(one => isSame(one.on,spot.on))};
}
// They can also scroll, and bring something else there themselves. A mouse that
// rests then sends no move of its own in every browser.
const isScrolled = () => Math.abs(window.scrollY - scrolled) > 1;
const isFar = ({clientX,clientY,pointerType}, {x,y}) => Math.hypot(clientX - x,clientY - y) > (pointerType === 'touch' ? 24 : 6);
const isAway = event => !place || isScrolled() || isFar(event,place);
function comeBy({clientX,clientY,pointerType,target}, done) {
  const since = performance.now();
  place = {x:clientX,y:clientY,pointerType,since,came:place && done ? place.came : since,done,on:pressedOn(target),field:target.dataset?.key,above:isAbove(target)};
}
document.addEventListener('pointermove', event => {
  if (event.pointerType === 'touch') return;
  const {clientX:x,clientY:y} = event, now = performance.now();
  strides = now - moves > 100 ? 1 : strides + 1;
  if (strides === 1) setOut = undefined;
  // WebKit also sends one when the page changes under a mouse that rests.
  if (x !== rests.x || y !== rests.y) setOut ??= now;
  moves = now;
  rests = {x,y};
  if (isAway(event)) comeBy(event);
}, true);
window.addEventListener('scroll', () => {
  if (!place || !isScrolled()) return;
  const {x,y,pointerType} = place, target = document.elementFromPoint(x,y);
  scrolled = window.scrollY;
  pages = [];
  if (pointerType === 'touch' || !target) place = undefined;
  else comeBy({clientX:x,clientY:y,pointerType,target});
});

// Somebody who orders two steaks presses twice, and quickly. So each press on a
// button of the program counts, as long as it is still the same button, and so it
// does on Undo. Some people press everything twice. On a form, a question, a button
// that takes something away and what only changes the page, two quick presses are
// one, and so they are where something else is by the second one. Whoever goes on
// there means each of them, and then the second one counts as well. The browser
// counts them, but not every one does that for a finger.
let last, count = 1, taps = 1, tap;
// The form that they typed or picked something in after they pressed `last`. It
// always goes.
let lastTyped = {};
document.addEventListener('input', event => {
  const key = event.target.form?.dataset.form;
  if (key) lastTyped = {key,at:performance.now()};
}, true);
const isEntered = on => !!on?.form && lastTyped.key === on.key && lastTyped.at > (last?.at ?? 0);
const goesOn = on => count > 1 && !!last && !isEntered(on);
const isSlip = on => goesOn(on) && count === 2 && !(on?.each && isSame(on,last.on));
// The page had only just told them why their last press there did nothing when this
// one began. A screen reader can press without a pointer.
const isUnread = on => (tap?.at > last?.refused ? tap.at : performance.now()) - last?.refused < 350 && isSame(on,last.on) && !isEntered(on);
// Their own press took a row away, and the next one came there with the same button.
// Whoever ticks off a list knows that, and only has to see it. If somebody else took
// that one meanwhile, it is another one.
const isNext = on => !!on?.row && !!last && place.done && isSame(place.on,last.on) && !signAgain(last.on) &&
  recent().every(({own}) => own) && pages.some(({spots}) => {
    const alike = spots.map(spot => spot.on).filter(one => one?.row && one.label === on.label && one.form === on.form);
    return alike.some((one, i) => isSame(one,last.on) && isSame(alike[i + 1],on));
  });
const moved = 'The page moved just then, so this press did nothing.';
// How many presses this one stands for.
function weigh(on, slid) {
  const again = goesOn(on), half = isSlip(on), more = again && !last.refused, twice = again && count === 2;
  const same = again && isSame(on,last.on), held = last?.held;
  const at = performance.now();
  count = 1;
  // Nobody has read a question yet that came up under their finger. What they
  // typed goes once, and a form that says it all by itself is like a button.
  if (half || more && on.asked || same && last.typed || isUnread(on)) {
    Object.assign(last,{at,held:half && more});
    return 0;
  }
  // However slowly they go on, they began with something else.
  if ((slid || again && on.key !== undefined) && !same) {
    last = {on,at,refused:at};
    if (place) place.on = on;
    mention(moved + ' Press again if you want “' + cutTo(60,on.words.trim()) + '”.');
    return 0;
  }
  last = {on,at,twice,typed:on.form && fieldsIn(formNamed(on.key)).some(written)};
  return same && held ? 2 : 1;
}
document.addEventListener('pointerdown', event => {
  aim = undefined;
  if (event.button) return;
  const now = performance.now(), on = pressedOn(event.target);
  const {clientX:x,clientY:y} = event;
  // On the glass, also if the page scrolled in between.
  taps = event.pointerType !== 'mouse' && tap && now - tap.at < 500 && Math.hypot(x - tap.x,y - tap.y) < 24 ? taps + 1 : 1;
  tap = {x,y,at:now};
  // A finger comes from nowhere. A mouse that jumps isn't moved by a hand.
  const went = event.pointerType === 'touch' ? -Infinity : strides > 2 ? setOut : Infinity;
  moves = -Infinity;
  count = taps;
  if (isAway(event)) comeBy(event);
  const came = !place.done && now - place.since < 1000;
  const floats = isAbove(event.target) || !!event.target.closest?.('dialog');
  const late = came && !floats && cameFor(place,on,went);
  if (late) Object.assign(place,{on:late.on,field:late.field});
  const other = !isSame(on,place.on), soon = now - stirred < 600;
  const meant = other && came && soon && !(late && !late.sure) && place.on?.key !== undefined ? place.on : undefined;
  const unseen = now - stirred < (isNext(on) ? 350 : timeFor(event.target));
  const fresh = other && !isEntered(on) && unseen, slid = fresh && !!(on || meant);
  const field = soon ? place.field : undefined;
  // Nothing is there now, and they may have come for what was.
  const inField = !!event.target.closest?.('input,select,textarea,label');
  const gone = late ? place.on : !inField && (other || recent().some(page => wasAt(page,x,y).on));
  const missed = !on && gone && unseen;
  aim = {node:event.target,on:slid && meant || on,slid:slid && !meant,meant:slid && !!meant,missed,field};
  if (!slid) comeBy(event,true);
  Object.assign(place,{done:true,field:field ?? place.field});
}, true);
// They scrolled with that finger.
document.addEventListener('pointercancel', () => { tap = undefined; }, true);
document.addEventListener('pointerup', event => {
  if (!aim || isFar(event,tap)) return;
  const {on,slid,node,meant} = aim, before = last;
  // The page can also change while the button is down. And a button shrinks a
  // little meanwhile, away from a pointer on its rim.
  const still = !meant && node.isConnected, rim = still && !pressedOn(event.target) && node.closest('button');
  if (still && !rim) return;
  aim = {over:true};
  if (!on) return;
  const times = weigh(on,slid);
  if (times && !nodeOf(on) && !isSame(on,before?.on)) mention('The page changed, so this wasn’t done: “' + cutTo(60,on.words.trim()) + '”.');
  for (let i = 0; i < times; i++) (rim?.isConnected ? rim : nodeOf(on))?.click();
}, true);
document.addEventListener('click', event => {
  // A key has no count, and neither has the page itself.
  if (!event.isTrusted || !event.detail) return;
  const {over,slid,missed} = aim ?? {}, on = pressedOn(event.target);
  aim = undefined;
  count = Math.max(count,event.detail);
  if (count !== 2 && (missed || !over && !on && count > 2 && last?.on.key !== undefined)) mention(moved);
  if (!over && !on && count < 2) last = undefined;
  const times = over ? 0 : on ? weigh(on,slid) : 1;
  if (times === 1) return;
  event.preventDefault();
  event.stopPropagation();
  for (let i = 0; i < times; i++) nodeOf(on)?.click();
}, true);
// What isn't done leaves the cursor where it is. WebKit doesn't move it to a
// button that somebody clicks, but to what is around it. Remember that button, and
// the form where the cursor was.
let pressed, left;
document.addEventListener('mousedown', event => {
  count = Math.max(count,event.detail);
  const on = pressedOn(event.target), more = goesOn(on);
  const half = isSlip(on) || more && !on || isUnread(on);
  // The field that they came for can be somewhere else as well.
  const field = aim?.field && event.target.dataset?.key !== aim.field && [...onPage('[data-key]')].find(({dataset}) => dataset.key === aim.field);
  if (half || field || aim?.slid || aim?.meant) event.preventDefault();
  if (half) return;
  if (field) field.focus();
  pressed = event.target;
  left = pressed.closest?.('button') && document.activeElement.closest('.entry')?.dataset.form;
}, true);
let space;
document.addEventListener('keydown', event => {
  pressed = left = undefined;
  strides = 0;
  const node = ['Enter',' '].includes(event.key) && event.target.closest?.('button,summary');
  // Whoever holds a key down for long means it once.
  if (event.repeat) return node && event.preventDefault();
  space = node && event.key === ' ' ? {node,on:pressedOn(node)} : undefined;
}, true);
// A browser presses with the space bar when it comes up. The page can change
// before that.
document.addEventListener('keyup', event => {
  if (event.key === ' ' && space && !space.node.isConnected) nodeOf(space.on)?.click();
}, true);
const formNamed = key => [...onPage('.entry')].find(form => form.dataset.form === key);
const isShown = node => !node.closest('[hidden],details:not([open]) > :not(summary)');
const inView = node => {
  const {top, bottom} = handleOf(node).getBoundingClientRect();
  return isShown(handleOf(node)) && bottom > 0 && top < floor() - 24;
};
// What they typed in another form stays there. They only have to hear that if the
// new page took it out of their sight.
const beganWith = input => input.initial ?? input.dataset.initial;
const written = input => input.value !== beganWith(input) && input.value.trim() !== '';
const textInSight = () => [...onPage('[data-key]')].filter(input => written(input) && inView(input)).map(({dataset}) => dataset.key);
function stillThere(keys) {
  const here = key => [...onPage('[data-key]')].find(input => input.dataset.key === key && written(input));
  const away = keys.map(here).find(input => input && !inView(input));
  if (!away) return;
  const {key} = away.dataset;
  return leadTo('What you typed in “' + away.form.getAttribute('aria-label') + '” is still there.',() => here(key));
}
// Says something about a field, and brings them there. `find` looks for it again,
// because the page can be another one by then.
function leadTo(text, find) {
  return {
    text,
    seen:() => !find() || inView(find()),
    show() {
      const found = find(), input = found && handleOf(found);
      if (!input || !uncover(input)) return;
      input.scrollIntoView({block:'center'});
      input.focus({preventScroll:true});
    }
  };
}
// Opens the tab and the folds that something is in, and ends a search that hides it.
function uncover(node) {
  for (let hidden; hidden = node.closest('[hidden],details:not([open])');) {
    const input = hidden.closest('.search')?.querySelector('input');
    if (hidden.matches('details,.more')) unfold(foldOf(hidden),true);
    else if (hidden.matches('.tab')) byId(hidden.getAttribute('aria-labelledby')).click();
    else if (input) {
      input.value = '';
      input.dispatchEvent(new Event('input'));
    }
    if (hidden.matches('[hidden],details:not([open])')) return false;
  }
  return true;
}
let formKeys = new Set();
// Puts a page in front of somebody. `needed` are forms that hold text and have
// to be there, also when folded away. `saved` is a form that just went through,
// and `own` says that they pressed a button. Returns whether the cursor is in a
// field for what they do next.
function draw(frame, {needed = [], saved, own, ...host}) {
  const cursor = document.activeElement;
  // It can still be waiting there from an earlier save, if they see it.
  const form = saved ? formNamed(saved) : inView(cursor) ? cursor.closest('[data-saved]') : undefined;
  const top = form?.getBoundingClientRect().top;
  const away = !!form && !inView(form);
  const here = !!form?.contains(cursor.contains(pressed) ? pressed : cursor);
  const keys = choiceKeys(frame.choices);
  keepPlaces(own !== false || !!saved);
  signs = signsOf(frame, keys);
  const leave = (node, done) => {
    const folded = foldOf(node);
    if (folded && done) {
      unfold(folded, false);
      folded.dispatchEvent(new Event('fold'));
    }
    if (!folded || !here) return;
    const name = folded.querySelector('summary');
    name.focus({preventScroll:true});
    if (done && !inView(name)) name.scrollIntoView({block:'nearest'});
  };
  if (saved && !keys.includes(saved)) leave(form, true);
  const known = formKeys;
  formKeys = new Set(keys.filter((key, i) => frame.choices[i].fields));
  const before = blocks.map(({state, ...block}) => ({...block, state:state()}));
  widths?.disconnect();
  blocks = [];
  drawing = true;
  const page = {frame, lists:frame.lists, texts:new Map(), bars:barWords(frame.elements), keys, nodes:new Map(), needed:new Set(needed), ...host};
  page.plain = isPlain(frame);
  page.small = smallParts(frame.elements, page.plain);
  const [first, ...rest] = frame.elements;
  const header = first?.kind === 'header';
  // While the sizes of a new page settle, WebKit would move it along with them,
  // or cut it short at first and lose their place near the end.
  const root = document.documentElement;
  const {scrollX, scrollY} = window;
  root.style.overflowAnchor = 'none';
  byId('intro').replaceChildren(...(header ? [render(first, page, [])] : []));
  byId('screen').replaceChildren(...gather(header ? rest : frame.elements, page, []));
  restoreBlocks(before);
  for (const [part, node] of page.nodes) if ('added' in part) node.dataset.added = part.added;
  drawing = false;
  renumber();
  for (const input of onPage('textarea')) grow(input);
  void root.offsetHeight;
  if (window.scrollY !== scrollY) window.scrollTo(scrollX, scrollY);
  root.style.overflowAnchor = '';
  stir();
  const again = form && formNamed(form.dataset.form);
  // They opened it for this. What they just put in there is worth to look at.
  const done = saved && again && foldOf(again) && !again.closest('.inside')?.querySelector('[data-added]');
  if (!done && here && nextEntry(again, top, away)) return true;
  if (saved && again) leave(again, done);
  // They are somewhere else by now, or this isn't their own doing. Undo leaves
  // the cursor in its form, which can be gone after that.
  const gone = left && left === cursor.closest('.entry')?.dataset.form && !formNamed(left);
  if (cursor.matches('input,textarea,select') && !here && !gone || !own && !(here && saved && !again)) return false;
  return firstEntry(known, own) || nextEntry(formNamed(left));
}
const fieldsIn = form => [...form?.querySelectorAll('[data-field]') || []];
const isMissing = input => input.required && !input.value.trim();
// Puts the cursor in a form, where it waits for them. One Enter that comes right
// after is a slip, unless a click brought them there.
function enter(form, slip = true, stay = false) {
  const [first] = fieldsIn(form), input = handleOf(first);
  form.dataset.saved = slip ? 'slip' : '';
  input.focus({preventScroll:true});
  if (input.matches('input,textarea') && !written(first)) input.select();
  if (!stay && !inView(input)) input.scrollIntoView({block:'center'});
  stir();
  return true;
}
// Somebody opens the app, and it has one thing to fill in.
function firstField() {
  if (!matchMedia('(pointer:fine)').matches || dialog.open || document.activeElement.matches('button,a,input,select,textarea')) return;
  const open = [...onPage('.entry')].filter(form => {
    const [input] = fieldsIn(form);
    return input && !input.disabled && isMissing(input) && inView(input);
  });
  if (open.length === 1) enter(open[0]);
}
// Back in the first field for the next entry. Only where a second Enter has
// nothing to send, because something is still missing.
function nextEntry(form, top, away = false) {
  if (!fieldsIn(form).some(isMissing) || !isShown(form)) return false;
  // They scrolled on to something else. The page stays there.
  if (away) return enter(form,true,true);
  // The list above it can be longer now. Keep the form where it was.
  if (top !== undefined) window.scrollBy(0, form.getBoundingClientRect().top - top);
  else if (!inView(fieldsIn(form)[0])) return false;
  return enter(form);
}
// A form that wasn't there before is what comes next.
function firstEntry(known, own) {
  const form = [...onPage('.entry')].find(form => !known.has(form.dataset.form) && isShown(form) && fieldsIn(form).length);
  return !!form && (own || fieldsIn(form).some(isMissing)) && enter(form, !own || !pressed);
}

// Only buttons, and none that asks first or takes something away: a game, or a
// question with a few answers. There a digit presses a button. Anywhere else it
// can be meant for a field.
const isPlain = frame => frame.choices.every(({fields,confirm,tone}) => !fields && !confirm && tone !== 'danger') &&
  !frame.elements.some(function searches(part) { return part.kind === 'search' || part.children?.some(searches); });
// The panel where a page asks for its one decision stands out. Panels in a list
// are as small as rows, and so are their buttons. Says for each small button
// whether there is room for its detail.
function smallParts(elements, plain) {
  const small = new Map();
  function visit(parts, parent, listed) {
    const asking = parts.filter(part => part.kind === 'form' || part.kind === 'panel' && choicesIn(part).length);
    for (const part of parts) {
      const {kind} = part;
      if (kind === 'panel' && (listed || asking.length > 1)) small.set(part,false);
      if (kind === 'button') {
        if (small.has(parent) || ['row','details'].includes(parent?.kind)) small.set(part,false);
        else if (parent?.kind === 'notice' || !plain && !['grid','panel'].includes(parent?.kind)) small.set(part,true);
      }
      visit(part.children || [],part,listed || small.has(part) || ['tabs','details','search'].includes(kind));
    }
  }
  visit(elements);
  return small;
}
const isTool = (part, page) => part.kind === 'details' || page.small.has(part) && part.kind === 'button' ||
  isHandout(part) || part.kind === 'row' && part.children.length > 0 && part.children.every(one => one.kind === 'button' || isHandout(one));
// A few short facts read well next to each other. Amounts that add up don't.
const isShort = facts => facts.length < 5 && facts.every(({text}) => text.length < 17);
// What follows each other and fits shares a line: what you can do with a thing,
// and what there is to know about it.
function gather(parts, page, trail, listed) {
  const groups = [];
  for (const part of parts) {
    const kind = isTool(part,page) ? 'tools' : part.kind;
    const last = groups.at(-1);
    if (last?.kind === kind && ['tools','fact'].includes(kind)) last.parts.push(part);
    else groups.push({kind,parts:[part]});
  }
  return groups.flatMap(({kind,parts:[part,...more]}, i) => {
    const nodes = [part,...more].map(one => render(one,page,trail));
    const facts = listed && kind === 'fact' && isShort([part,...more]);
    const alone = !more.length && (part.kind !== 'button');
    const line = kind === 'tools' && !alone ? el('div','tools',...nodes) : facts ? el('div','facts',...nodes) : undefined;
    // A `text` stands below a heading, however short. A caption is about it.
    const beside = listed && i === 1 && (facts || kind === 'tools' && alone && part.kind === 'details' ||
      kind === 'caption' && !part.text.includes('\n') && !['text','caption'].includes(groups[2]?.kind));
    if (beside) (line ?? nodes[0]).classList.add('beside');
    return line ?? nodes;
  });
}

// What each bar says at its end. From 0 that is how much of how much. Bars next to
// each other with one whole are a chart, where only their own number says something.
// As `bar_text` in Rust.
function barText({text,from,to,of,unit,decimals}, chart) {
  // A line that is too long ends between two amounts, and not after a €.
  const said = (value, unit) => isMoney(unit) ? measured(value, decimals, unit).replace(' ','\u00a0') : measured(value, decimals, unit);
  // Its unit or its name can say of how much already.
  const bare = text => text.replace(/^[.,]+|[.,]+$/g,'').replaceAll(',','');
  const named = /^(of|\/) /.test(unit) || text.split(/[^\d.,]+/).some(word => bare(word) === bare(measured(of, decimals)));
  const alone = chart || named || from !== 0 || of <= 0 || unit === '%';
  return alone ? said(to - from, unit) : said(to, isMoney(unit) ? unit : '') + ' / ' + said(of, unit);
}
function barWords(elements) {
  const said = new Map();
  function visit(parts) {
    const bars = parts.filter(({kind}) => kind === 'bar');
    const chart = bars.length > 1 && bars.every(({of}) => of === bars[0].of);
    const texts = bars.map(bar => barText(bar, chart));
    const size = Math.max(0, ...texts.map(({length}) => length));
    bars.forEach((bar, i) => said.set(bar, {text:texts[i],size}));
    for (const {children} of parts) if (children) visit(children);
  }
  visit(elements);
  return said;
}

// The unit is smaller than its number.
function amount(value, decimals, unit) {
  const whole = measured(value, decimals, unit);
  const at = isMoney(unit) ? whole.indexOf(unit) : whole.length - unit.length;
  return el('span', 'amount', whole.slice(0, at), el('span', 'unit', unit), whole.slice(at + unit.length));
}

function render(part, page, trail) {
  const node = renderPart(part, page, trail);
  page.nodes.set(part, node);
  return node;
}
function renderPart(part, page, trail) {
  const {kind, tone, text, value, children, decimals, unit} = part;
  const {frame} = page;
  const css = kind + (tone && tone !== 'normal' ? ' ' + tone : '');
  if (kind === 'tabs') return renderTabs(part, page, trail);
  if (kind === 'table') return renderTable(part, page, trail);
  if (kind === 'details') return renderDetails(part, page, trail);
  if (kind === 'search') return renderSearch(part, page, trail);
  if (kind === 'print') return renderPrint(part, page, trail);
  if (kind === 'copy') return renderCopy(part);
  if (kind === 'save') return renderSave(part, page);
  if (children) {
    const section = el('div', css);
    const listed = page.small.has(part), row = kind === 'row';
    if (listed) section.classList.add('listed');
    else if (children.some(child => isControl(child) || row && isHandout(child))) section.classList.add(row ? 'with-buttons' : 'interactive');
    const here = firstWords(children);
    const inner = here ? [...trail, here] : trail;
    section.append(...(['stack','panel','notice'].includes(kind) ? gather(children, page, inner, listed) :
      children.map(child => render(child, page, inner))));
    return section;
  }
  if (Object.hasOwn(tags, kind)) return el(tags[kind], text.includes('\n') ? css + ' lines' : css, text);
  if (kind === 'link' && !/^[/#]/.test(part.href)) return renderLink(part, css);
  // Portable players have no site asset directory. Preserve readable
  // text without requesting URLs from a local or authenticated host.
  if (kind === 'image' || kind === 'link') return el('span','caption',text);
  if (kind === 'rule') return el('hr', css);
  if (kind === 'fact' || kind === 'metric') {
    const name = el('span', 'name', text);
    const score = el('strong', 'value', typeof value === 'string' ? value : unit ? amount(value, decimals, unit) : measured(value, decimals));
    const {length} = score.textContent;
    score.style.setProperty('--length', length);
    // An amount or a date stays in one piece. A sentence gets lines of its own.
    if (length < 17) score.classList.add('whole');
    else if (length > 40 || score.textContent.includes('\n')) score.classList.add('long');
    if (kind === 'metric' && frame.origins && Object.hasOwn(frame.origins, text)) {
      const index = frame.origins[text];
      const link = button(css + ' linked', () => page.trace(index), name, score, icon('back'));
      link.title = 'Review the decision · ' + frame.history[index];
      link.append(el('span','sr-only', ' · ' + link.title));
      return link;
    }
    return el('div', css, name, score);
  }
  if (kind === 'bar') {
    const money = isMoney(unit);
    const number = value => measured(value, decimals, money ? unit : '');
    // More than the whole fills it, and below zero there is nothing to fill.
    // The numbers stay what they are.
    const whole = Math.max(part.of, 1);
    const [from, to] = [part.from, part.to].map(end => Math.min(Math.max(end, 0), whole));
    const width = (to - from) / whole * 100;
    const fill = el('div', 'fill');
    fill.hidden = width <= 0;
    fill.style.setProperty('--offset', (from / whole * 100) + '%');
    fill.style.setProperty('--width', width + '%');
    const {text:end, size} = page.bars.get(part);
    const result = el('div', css, el('span', 'name', text), el('div', 'track', fill), el('span', 'duration', end));
    // Those next to each other end in one line. A long text has its track below it.
    result.style.setProperty('--ends', size + 'ch');
    if (size > 14) result.classList.add('below');
    const after = money ? '' : ' ' + unit;
    result.title = number(part.from) + '–' + number(part.to) + after + ' / ' + number(part.of) + after;
    if (money) result.classList.add('money');
    return result;
  }
  if (kind === 'form') return renderForm(frame.choices[part.index], part.index, page, trail);
  if (kind === 'button') return renderButton(part, page);
  throw new Error('This player cannot render ' + kind);
}

function sourcePanel(source, tabs, initial, agent) {
  const lines = source.split('\n');
  const screenLine = Math.max(0, lines.findIndex(s => /^\s*(?:screen|page)\s+"/.test(s)));
  const labels = /^\s*app\s+\w+/m.test(source) ? {Screen:'Page', Scenarios:'Drills'} : {};
  const label = view => labels[view] || view;
  const code = el('pre','source');
  const actions = el('div','source-tabs');
  code.tabIndex = 0;
  function display(view) {
    for (const tab of actions.children) tab.setAttribute('aria-pressed',String(tab.textContent === label(view)));
    code.replaceChildren();
    if (view === 'Agent') {
      try {
        code.textContent = JSON.stringify(agent(),null,2);
      } catch (error) {
        code.textContent = 'This path is unavailable to an agent. ' + error.message;
      }
    } else {
      const slice = view === 'Screen' ? lines.slice(screenLine) : lines;
      for (const line of slice) {
        const pieces = line.split(/(\/\/.*$|"(?:\{(?:[^"{}]|"(?:[^"\\]|\\.)*")*\}|[^"\\]|\\.)*"|<-|->|\b(?:app|pub|spark|draft|fuse|signal|wire|page|drill|workflow|await|fails|fail|layer|model|read|approval|import|if|else|return|let|component|action|screen|workspace|fn|needs|expose|table|require|for|button|form|field|bind|enum|struct|evidence|module|example|expect|scenario|agent|human|approve|reject|proposal|audience|default|effect|emit|provide|preview|blocked|pending|stale|clear|var|where|by|desc|limit|to|delete|tabs|tab|details|search|print|copy|save|as|with|confirm|primary|optional|decimals|unit|lines|suggest|file|from|show|today|now|undo|redo|random|none|say|break|continue|me|final|web|cli|http|call|gives|says|saves)\b)/g);
        pieces.forEach((part,i) => {
          if (i % 2 === 0) code.append(part);
          else code.append(el('span', part.startsWith('"') ? 'string' : part.startsWith('//') ? 'comment' : 'keyword', part));
        });
        code.append('\n');
      }
    }
    code.scrollTop = 0;
    if (view === 'Examples' || view === 'Scenarios') {
      const first = [...code.querySelectorAll('.keyword')].find(word => view === 'Examples' ? word.textContent === 'example' : ['scenario','drill'].includes(word.textContent));
      if (first) code.scrollTop = first.getBoundingClientRect().top - code.getBoundingClientRect().top - 14;
    }
  }
  for (const tab of tabs) actions.append(button('flat', () => display(tab),label(tab)));
  display(initial);
  return [actions,code];
}
