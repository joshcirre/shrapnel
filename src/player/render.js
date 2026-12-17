// Render only semantic nodes supplied by the interpreter. Text, including
// interpolated table data, is always placed in text nodes.
const byId = id => document.getElementById(id);
function el(tag, className, ...children) {
  const element = document.createElement(tag);
  if (className) element.className = className;
  element.append(...children.filter(child => child !== undefined && child !== null));
  return element;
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
  check: 'M4 12l5 5L20 6',
  code: 'm7 7-5 5 5 5M17 7l5 5-5 5M14 4l-4 16',
  plus: 'M12 5v14M5 12h14',
  trash: 'M4 6h16M9 6V3h6v3M6 6l1 15h10l1-15M10 10v7m4-7v7',
  save: 'M3 4h15l3 3v14H3ZM7 4v6h9V4M8 21v-7h8v7'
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

function button(className, handler, ...children) {
  const node = el('button', className, ...children);
  node.type = 'button';
  node.addEventListener('click', () => attempt(handler));
  return node;
}

const padded = n => String(n).padStart(2, '0');
const tags = { title:'h1', heading:'h2', text:'p', caption:'p', label:'span', badge:'span', code:'code' };

// A form exposes only the named inputs. The interpreter supplies any fixed
// arguments and checks the submission just as it does for a text agent.
function renderForm(item, index, onPick, previous, canPreview) {
  const form = el('form', 'entry');
  form.noValidate = true;
  form.setAttribute('aria-label', item.label);
  if (item.detail) form.append(el('p', 'detail', item.detail));
  const inputs = new Map();
  const error = el('div', 'entry-error');
  error.setAttribute('role', 'alert');
  const fixed = Object.entries(item.decision?.args || {});
  const editing = previous && previous.action === item.decision?.action &&
    fixed.every(([name, value]) => identical(previous.args?.[name], value));
  for (const field of item.fields) {
    const id = 'field-' + index + '-' + field.name;
    const label = el('label', '', field.label);
    label.htmlFor = id;
    const select = field.kind === 'Enum' || field.kind === 'Bool';
    const input = el(select ? 'select' : field.kind === 'Int' ? 'input' : 'textarea');
    input.id = id;
    input.dataset.field = field.name;
    input.autocomplete = 'off';
    input.required = true;
    if (select) {
      input.add(new Option('Choose…', ''));
      if (field.kind === 'Bool') {
        input.add(new Option('Yes', 'true'));
        input.add(new Option('No', 'false'));
      } else {
        for (const option of field.options) {
          input.add(new Option(option.replace(/([a-z])([A-Z])/g,'$1 $2').replaceAll('_',' '),option));
        }
      }
    } else if (field.kind === 'Int') {
      input.type = 'number';
      input.step = '1';
    } else {
      input.rows = 3;
      input.addEventListener('keydown', event => {
        if ((event.metaKey || event.ctrlKey) && event.key === 'Enter' && !event.isComposing) {
          event.preventDefault();
          form.requestSubmit();
        }
      });
    }
    if (editing) input.value = previous.args[field.name];
    else if (field.default !== undefined) input.value = field.default;
    const problem = el('span', 'entry-error');
    problem.id = id + '-error';
    input.setAttribute('aria-describedby', problem.id);
    input.addEventListener('input', () => {
      input.removeAttribute('aria-invalid');
      problem.textContent = '';
      error.textContent = '';
    });
    inputs.set(field.name, {input, problem, kind:field.kind});
    form.append(el('div', 'entry-field', label, input, problem));
  }
  const submit = el('button', 'solid', item.label, icon('arrow'));
  submit.type = 'submit';
  const preview = canPreview ? el('button', 'line', 'Preview impact') : null;
  if (preview) preview.type = 'submit';
  form.append(error, preview ? el('div', 'entry-actions', submit, preview) : submit);
  form.addEventListener('submit', async event => {
    event.preventDefault();
    if (submit.disabled) return;
    const previewOnly = !!preview && event.submitter === preview;
    submit.disabled = true;
    if (preview) preview.disabled = true;
    const fields = Object.create(null);
    for (const [name, {input, problem, kind}] of inputs) {
      problem.textContent = '';
      input.removeAttribute('aria-invalid');
      if (kind === 'Bool') fields[name] = input.value === '' ? null : input.value === 'true';
      else fields[name] = kind === 'Int' ? input.valueAsNumber : input.value;
    }
    try {
      const input = {picks:[index + 1], fields};
      if (previewOnly) input.previewOnly = true;
      await onPick(item, input);
    } catch (e) {
      const target = inputs.get(e.field);
      if (target) {
        target.problem.textContent = e.message;
        target.input.setAttribute('aria-invalid', 'true');
        target.input.focus();
      } else {
        error.textContent = e.message;
        error.scrollIntoView({block:'nearest'});
      }
    } finally {
      submit.disabled = false;
      if (preview) preview.disabled = false;
    }
  });
  return form;
}

function render(part, frame, onPick, onTrace, previous) {
  const {kind, tone, text, value, children} = part;
  const css = kind + (tone && tone !== 'normal' ? ' ' + tone : '');
  if (children) {
    const section = el('div', css);
    if (children.some(n => n.kind === 'button' || n.kind === 'form')) section.classList.add('interactive');
    section.append(...children.map(child => render(child, frame, onPick, onTrace, previous)));
    return section;
  }
  if (Object.hasOwn(tags, kind)) return el(tags[kind], css, text);
  // Portable players have no site asset directory. Preserve readable
  // text without requesting URLs from a local or authenticated host.
  if (kind === 'image' || kind === 'link') return el('span','caption',text);
  if (kind === 'rule') return el('hr', css);
  if (kind === 'fact' || kind === 'metric') {
    const name = el('span', 'name', text);
    const score = el('strong', 'value', String(value));
    if (kind === 'metric' && frame.origins && Object.hasOwn(frame.origins, text)) {
      const index = frame.origins[text];
      const link = button(css + ' linked', () => onTrace(index), name, score, icon('back'));
      link.title = 'Review the decision · ' + frame.history[index];
      link.append(el('span','sr-only', ' · ' + link.title));
      return link;
    }
    return el('div', css, name, score);
  }
  if (kind === 'bar') {
    const width = (part.to - part.from) / part.of * 100;
    const fill = el('div', 'fill');
    fill.hidden = width === 0;
    fill.style.setProperty('--offset', (part.from / part.of * 100) + '%');
    fill.style.setProperty('--width', width + '%');
    const length = (part.to - part.from).toLocaleString('en-US') + ' ' + part.unit;
    const result = el('div', css, el('span', 'name', text), el('div', 'track', fill), el('span', 'duration', length));
    result.title = part.from + '–' + part.to + ' ' + part.unit + ' / ' + part.of + ' ' + part.unit;
    return result;
  }
  if (kind === 'form') return renderForm(frame.choices[part.index], part.index, onPick, previous,
    frame.current && frame.actor?.role === 'agent');
  if (kind === 'button') {
    const item = frame.choices[part.index];
    const key = String(part.index + 1);
    const number = el('kbd', '', key);
    number.setAttribute('aria-hidden', 'true');
    const words = el('span', 'choice-copy', el('strong', '', item.label));
    if (item.detail) words.append(el('span', 'detail', item.detail));
    const option = button('choice', () => onPick(item), number, words, icon('arrow'));
    if (part.index < 9) option.setAttribute('aria-keyshortcuts', key);
    return option;
  }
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
        const pieces = line.split(/(\/\/.*$|"(?:[^"\\]|\\.)*"|<-|->|\b(?:app|pub|spark|draft|fuse|signal|wire|page|drill|workflow|await|fails|fail|layer|model|read|approval|import|if|else|return|let|component|action|screen|workspace|fn|needs|expose|table|require|for|button|form|field|bind|enum|struct|evidence|module|example|expect|scenario|agent|human|approve|reject|proposal|audience|default|effect|emit|provide|preview|blocked|pending|stale|clear)\b)/g);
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
