// Tabs, details and search. What somebody opened or looked for belongs to this
// window. The page is drawn again after each change, so it moves along.
const onPage = selector => document.querySelectorAll(':is(#intro,#screen) ' + selector);
let blocks = [];
let drawing = false;

const isControl = part => part.kind === 'button' || part.kind === 'form';
// Gives somebody a text to take along, so it isn't a decision.
const isHandout = part => part.kind === 'copy' || part.kind === 'save';
function choicesIn(part) {
  return isControl(part) ? [part.index] : (part.children || []).flatMap(choicesIn);
}
// What a block says. Buttons and forms are not content, and neither is the name
// of something that holds nothing else.
function words(part) {
  if (isControl(part) || isHandout(part)) return '';
  if (part.children || part.cells) {
    const inside = [...part.cells || [],...(part.children || []).map(words)].filter(Boolean).join(' ');
    return inside && part.text && part.kind !== 'print' ? part.text + ' ' + inside : inside;
  }
  return phrase(part);
}
function phrase({text,value,unit,decimals}) {
  const money = value !== undefined && isMoney(unit) ? measured(value,decimals,unit) : undefined;
  return [text,decimals && value !== undefined ? decimal(value,decimals) : value,unit,money].filter(text => text !== undefined).join(' ');
}
// José is found with jose, 1,250.00 with 1250 and € 12.50 with €12.50.
const letters = {ø:'o',ł:'l',đ:'d',ß:'ss',æ:'ae',œ:'oe',ı:'i'};
const plain = text => text.normalize('NFD').replace(/\p{M}/gu,'').toLowerCase()
  .replace(/[øłđßæœı]/g,letter => letters[letter]).replace(/(\d),(?=\d)/g,'$1')
  .replace(/([$£¥฿\u20a0-\u20cf]) (?=\d)/g,'$1').replace(/[‘’ʼ´`]/g,"'");
// 06-12345678, (06) 12345678 and 0612345678 are the same number to look for. An
// amount and a day next to it are not a part of it. From eight digits on, 32.49 in
// the middle is no amount.
const numbers = /\(?\d+(?:[ \u00a0./()\u2010-\u2013-]+\d+)*\)?/g;
const digitsOf = text => text.replace(/\D/g,'');
const isLong = text => digitsOf(text).length > 4;
const isDay = text => /^[12]\d{3}-(0\d|1[0-2])-([0-2]\d|3[01])$/.test(text);
const isAmount = text => /^\d+\.\d{1,3}$/.test(text);
const joined = (text, whole) => text.replace(numbers,run => run.split(/[ \u00a0()]+/)
  .map(part => isDay(part) || !whole && isAmount(part) ? ' ' + part + ' ' : digitsOf(part)).join(''));
const holds = (text, word) => {
  const whole = digitsOf(word).length > 7;
  return text.includes(word) || isLong(word) && joined(text,whole).includes(joined(word,whole));
};
// What somebody looks for: words that all have to be there. The parts of a long
// number are such words, or they are one number, as in 06-32 49 99 19.
function wordsOf(typed) {
  const parts = typed.replace(numbers,run => isLong(run) ?
    run.replace(/[^\d ]*[()][^\d ]*/g,' ').replace(/(\d)\s+(?=\d)/g,'$1\n') : run).split(/[^\S\n]+/).filter(Boolean);
  // 49,95 is 49.95 on the page, and 1.234,50 is 1,234.50.
  return parts.map(part => ({number:part.includes('\n') && digitsOf(part),words:part.split('\n').map(word => plain(withPoint(word)))}));
}

// What a search compares with. Captions, buttons and the names of folded parts
// are the same for a whole list, so they would find all of it.
function findable(part, folded = true) {
  if (isControl(part) || ['caption','badge'].includes(part.kind) || !folded && part.kind === 'details') return '';
  const inside = (part.children || []).map(child => findable(child,folded));
  if (part.cells) return [...part.cells,...inside].join('\n');
  return part.children ? inside.join('\n') : phrase(part);
}
const foldsIn = part => part.kind === 'details' ? [part] : (part.children || []).flatMap(foldsIn);
// A badge is found by a whole word. "day" isn't looking for "2 days".
const badgeWords = part => part.kind === 'badge' ? plain(part.text).split(/[^\p{L}\p{N}]+/u).filter(word => word.length > 2) :
  (part.children || []).flatMap(badgeWords);
const isGroup = ({kind,children}) => ['tab','table'].includes(kind) || ['stack','split','grid','tabs','details'].includes(kind) && children.some(isThing);
const isThing = part => ['panel','row','notice'].includes(part.kind) || isGroup(part);
const isTitle = ({kind,children}) => ['title','heading','label','text','caption','rule'].includes(kind) ||
  kind === 'row' && children?.[0]?.kind === 'heading' && !children.some(isControl);
// Sorts what is in a search into things, each with what stands above it. Without
// panels or rows, a heading and what comes after it are one thing.
function sections(parts) {
  const list = [];
  const boxes = parts.some(isThing) && !parts.every(isTitle);
  for (const part of parts) {
    const last = list.at(-1);
    if (boxes && !isTitle(part)) last ? last.things.push(part) : list.push({above:[],things:[part]});
    else if (last && (boxes ? !last.things.length : last.above[0].kind === 'heading' && part.kind !== 'heading')) last.above.push(part);
    else list.push({above:[part],things:[]});
  }
  return list.map(({above,things}) => things.length ? {above,things:things.map(part => [part])} : {above:[],things:[above]});
}
// What a search tells `tabs` and `details` that it looked through.
const searched = new WeakMap();
// Hides what doesn't match, and says how many things are left of how many. What
// is folded may not be drawn yet. `open` does that where something in it matches.
function sift(parts, nodes, matches, open) {
  let left = 0, all = 0;
  const show = (parts, yes) => { for (const part of parts) if (nodes.has(part)) nodes.get(part).hidden = Boolean(matches && !yes); };
  const inside = part => {
    const each = part.kind === 'tabs' ? part.children.map(tab => sift(tab.children,nodes,matches,open)) : [sift(part.children,nodes,matches,open)];
    if (part.kind === 'tabs') searched.get(nodes.get(part))?.(matches && each.map(({left}) => left));
    return each.reduce((sum, {left,all}) => ({left:sum.left + left,all:sum.all + all}));
  };
  for (const {above,things} of sections(parts)) {
    let some = 0;
    for (const thing of things) {
      const [part] = thing;
      const fold = part.kind === 'details' && thing.length === 1;
      const one = fold || isGroup(part) ? inside(part) :
        isControl(part) ? {left:0,all:0} : {left:matches?.(thing) ? 1 : 0,all:1};
      if (fold && one.left && open(part)) inside(part);
      show(thing,one.left);
      some += one.left;
      all += one.all;
    }
    show(above,some);
    left += some;
  }
  return {left,all};
}

// The first words in a block tell one row of a list from the next.
function firstWords(parts) {
  for (const part of parts) {
    if (isControl(part) || isHandout(part) || ['tabs','details','search'].includes(part.kind)) continue;
    const text = part.cells?.find(Boolean) ?? (part.children ? firstWords(part.children) : part.text);
    if (text) return text;
  }
}
// Names for a block, the best one first. "Paid (3)" is the same block once it
// says "Paid (4)", unless another one fits better. `has` is what it decides, and
// `told` says that there are words around it.
const loose = text => text.replace(/\d+/g,'#');
// A fold around another one can begin with the same decision.
function foldsAround({children = []}) {
  const first = children.find(child => choicesIn(child).length);
  return first ? foldsAround(first) + (first.kind === 'details') : 0;
}
function namesOf(part, page, trail) {
  const {kind,children} = part;
  const text = kind === 'tabs' ? children.map(tab => tab.text).join('|') : part.text;
  const keys = kind === 'details' ? choicesIn(part).map(index => page.keys[index]) : [], [id] = keys;
  const name = (...parts) => JSON.stringify([kind,...parts]);
  const place = name(text,trail);
  const names = [place,loose(place),id && name(text,id),id && name(foldsAround(part),id),place,loose(place),kind === 'tabs' && name(trail)];
  return {names,has:keys.map(decides),told:trail.every(words => /\p{L}/u.test(words))};
}
// The first two names say where it stands. If that fits one block before and one
// after, it is the same one, whichever row came or went in it. But another row can
// stand there by now. Then it begins with another decision, and what they have in
// common can be in every row.
const isStill = ({has:some,told}, {has:others}) =>
  some.length && others.length ? others.includes(some[0]) || some.includes(others[0]) : told;
// Two blocks are the same one if a name fits as many of them as before. When a
// row came or went and nothing else tells them apart, nobody can say.
function pairUp(before, after) {
  const pairs = new Map();
  const used = new Set();
  const byName = (list, level) => {
    const groups = new Map();
    for (const block of list) {
      const name = block.names[level];
      groups.has(name) ? groups.get(name).push(block) : groups.set(name,[block]);
    }
    return groups;
  };
  for (const level of before[0]?.names.keys() || []) {
    const old = byName(before.filter(block => !used.has(block)),level);
    for (const [name,found] of byName(after.filter(block => !pairs.has(block)),level)) {
      const same = name ? old.get(name) || [] : [];
      if (same.length !== found.length || level < 2 && (same.length !== 1 || !isStill(same[0],found[0]))) continue;
      found.forEach((block,i) => {
        pairs.set(block,same[i]);
        used.add(same[i]);
      });
    }
  }
  return pairs;
}
function restoreBlocks(before) {
  // Opening one can draw more of them inside.
  for (let done = 0; done < blocks.length;) {
    const fresh = blocks.slice(done);
    done = blocks.length;
    for (const [block,old] of pairUp(before,fresh)) {
      before = before.filter(other => other !== old);
      block.restore(old.state);
    }
    // What was drawn after a search looked is for it too, and can draw more.
    if (done === blocks.length) for (const {settle} of [...blocks]) settle?.();
  }
}
const take = (node, yes) => { if (yes) node.focus({preventScroll:true}); };

let blockCount = 0;
function renderTabs(part, page, trail) {
  const id = 'tabs-' + ++blockCount;
  const list = el('div','tab-list');
  list.setAttribute('role','tablist');
  const box = el('div','tabs',list);
  const tabs = part.children.map((tab, index) => {
    const head = plainButton('tab-name',() => choose(index),tab.text);
    const elsewhere = el('div','elsewhere');
    elsewhere.hidden = true;
    const panel = el('div','tab',elsewhere,...tab.children.length ? gather(tab.children,page,[...trail,tab.text]) :
      [el('p','caption','Nothing here yet.')]);
    page.nodes.set(tab,panel);
    head.id = id + '-' + index;
    panel.id = head.id + '-panel';
    head.setAttribute('role','tab');
    head.setAttribute('aria-controls',panel.id);
    panel.setAttribute('role','tabpanel');
    panel.setAttribute('aria-labelledby',head.id);
    if (!panel.querySelector('button,input,summary')) panel.tabIndex = 0;
    list.append(head);
    box.append(panel);
    return {head,panel,elsewhere,name:tab.text};
  });
  let open = 0;
  // A tab without a match leads to the ones that have it, also in `tabs` of their own.
  searched.set(box,counts => tabs.forEach(({elsewhere}, i) => {
    elsewhere.hidden = !counts || counts[i] > 0;
    elsewhere.replaceChildren(...elsewhere.hidden ? [] : ['Nothing here.',...counts.flatMap((count, at) => count ? [plainButton('compact',() => {
      choose(at);
      tabs[at].head.focus();
      [...tabs[at].panel.querySelectorAll('.elsewhere button')].find(isShown)?.click();
    },el('span','compact-label',count + ' in ' + tabs[at].name))] : [])]);
  }));
  function choose(index) {
    open = index;
    tabs.forEach(({head,panel}, i) => {
      head.setAttribute('aria-selected',String(i === index));
      head.tabIndex = i === index ? 0 : -1;
      panel.hidden = i !== index;
    });
    renumber();
  }
  list.addEventListener('keydown',event => {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    const last = tabs.length - 1;
    const next = {ArrowRight:open === last ? 0 : open + 1,ArrowLeft:open ? open - 1 : last,Home:0,End:last}[event.key];
    if (next === undefined) return;
    event.preventDefault();
    choose(next);
    tabs[next].head.focus();
  });
  choose(0);
  blocks.push({
    ...namesOf(part,page,trail),
    state:() => ({open,count:tabs.length,name:tabs[open].name,focused:list.contains(document.activeElement)}),
    restore(old) {
      // Several can be called alike. The one that was open is where it was then.
      const named = same => tabs.flatMap(({name}, i) => same(name) === same(old.name) ? [i] : []);
      const here = old.count === tabs.length ? old.open : -1;
      const found = [named(name => name),named(loose)].find(list => list.length);
      choose(!found ? Math.max(here,0) : found.includes(here) ? here : found[0]);
      take(tabs[open].head,old.focused);
    }
  });
  return box;
}

// They want to see what is in it, as much as fits below its name. If that is a
// form, they want to fill it in, unless they are in another field by now.
function lookInto(name, inside, part) {
  const below = inside.getBoundingClientRect().bottom + 8 - floor();
  // In whole pixels, or WebKit moves the page once more a moment later.
  const by = Math.ceil(Math.min(below,name.getBoundingClientRect().top - 8));
  if (by > 0) {
    window.scrollBy(0,by);
    stir();
  }
  let [first] = part.children;
  while (first?.children && first.kind !== 'details') [first] = first.children;
  const form = first?.kind === 'form' && !document.activeElement.matches('input,textarea,select') && inside.querySelector('.entry');
  if (form && isShown(form) && fieldsIn(form).some(input => !input.disabled)) enter(form,!pressed);
}
function renderDetails(part, page, trail) {
  const name = el('summary','',icon('right'),el('span','',part.text));
  const inside = el('div','inside');
  const box = el('details','details',name,inside);
  // A long list can have a form in every row. Draw those once they are opened.
  function fill() {
    if (inside.childElementCount) return;
    inside.append(...gather(part.children,page,[...trail,part.text]));
  }
  // A search opens it for a match, and folds it again afterwards. What somebody
  // opened or folded by hand, or works in, stays like that.
  let match = false, by, opening = false;
  searched.set(box,yes => {
    match = yes;
    const fresh = yes && !inside.childElementCount;
    if (fresh) fill();
    if (yes && !box.open && by !== 'hand') {
      unfold(box,true);
      by = 'search';
    } else if (!yes) {
      if (by === 'search') unfold(box,false);
      by = undefined;
    }
    return fresh;
  });
  const keep = () => { if (by === 'search') by = undefined; };
  for (const work of ['pointerdown','focusin']) inside.addEventListener(work,keep);
  box.addEventListener('fold',() => { by = match ? 'hand' : undefined; });
  name.addEventListener('click',() => {
    fill();
    by = match && box.open ? 'hand' : undefined;
    opening = !box.open;
    if (folds.has(box)) folds.get(box).hidden = box.open;
  });
  box.addEventListener('fill',fill);
  box.addEventListener('toggle',() => {
    fill();
    unfold(box,box.open);
    renumber();
    if (opening) lookInto(name,inside,part);
    opening = false;
  });
  if (choicesIn(part).some(index => page.needed.has(page.keys[index]))) fill();
  blocks.push({
    ...namesOf(part,page,trail),
    state:() => ({open:box.open,by,focused:document.activeElement === name}),
    restore(old) {
      // Whether a search still finds something in it shows on the new page.
      if (old.open && old.by !== 'search') {
        fill();
        unfold(box,true);
        by = undefined;
      } else if (old.by === 'hand') {
        unfold(box,false);
        by = 'hand';
      }
      take(name,old.focused);
    }
  });
  return box;
}

function renderSearch(part, page, trail) {
  const input = el('input');
  input.type = 'search';
  input.id = 'search-' + ++blockCount;
  input.autocomplete = 'off';
  input.spellcheck = false;
  input.enterKeyHint = 'search';
  const label = el('label','',part.text);
  label.htmlFor = input.id;
  const clear = plainButton('flat square',() => {
    input.value = '';
    filter();
    input.focus();
  },icon('close'));
  clear.setAttribute('aria-label','Clear search');
  const result = el('p','caption');
  result.setAttribute('role','status');
  const inside = part.children.map(child => render(child,page,[...trail,part.text]));
  const box = el('div','search',el('div','search-bar',label,el('div','search-field',icon('search'),input,clear)),...inside,result);
  const known = new Map();
  const says = part => known.get(part) ?? known.set(part,{text:plain(findable(part)),badges:badgeWords(part)}).get(part);
  const has = (part, word) => holds(says(part).text,word) || says(part).badges.includes(word);
  let opened = new Set();
  function filter() {
    const typed = input.value.trim();
    const looked = wordsOf(typed);
    const before = opened;
    opened = new Set();
    const open = part => {
      const tell = searched.get(page.nodes.get(part));
      if (!tell) return false;
      opened.add(tell);
      return tell(true);
    };
    const found = new Map();
    const matches = thing => {
      const inIt = word => thing.some(part => has(part,word));
      const words = looked.flatMap(({number,words}) => number && inIt(number) ? [number] : words);
      return words.every(inIt) && found.set(thing[0],{thing,words});
    };
    const {left,all} = sift(part.children,page.nodes,typed ? matches : undefined,open);
    // Where only a folded part of a thing has a word, it opens too. In a long
    // list that would be in the way.
    const look = (parts, words) => {
      const missing = words.filter(word => !parts.some(part => holds(plain(findable(part,false)),word)));
      for (const fold of parts.flatMap(foldsIn)) {
        const here = missing.filter(word => has(fold,word));
        if (!here.length) continue;
        open(fold);
        look(fold.children,here);
      }
    };
    if (left < 4) for (const {thing,words} of found.values()) look(thing,words);
    for (const tell of before) if (!opened.has(tell)) tell(false);
    clear.hidden = !input.value;
    // What a screen reader says is also about the tab that is open.
    const elsewhere = [...box.querySelectorAll('.elsewhere:not([hidden])')].find(node => !node.closest('.tab[hidden]'));
    result.textContent = !typed ? '' : !left ? 'Nothing matches “' + typed + '”.' :
      left + ' of ' + all + ' shown' + (elsewhere ? '. ' + Array.from(elsewhere.childNodes,node => node.textContent).join(' ') : '');
    result.className = left ? 'sr-only' : 'caption';
    renumber();
  }
  input.addEventListener('input',filter);
  input.addEventListener('keydown',event => {
    if (event.key !== 'Escape' || !input.value || event.isComposing) return;
    event.preventDefault();
    input.value = '';
    filter();
  });
  filter();
  // Without anything to look through it would only be a gap.
  box.hidden = !part.children.length;
  blocks.push({
    ...namesOf(part,page,trail),
    settle:() => input.value && filter(),
    state:() => ({text:input.value,focused:document.activeElement === input,range:[input.selectionStart,input.selectionEnd]}),
    restore({text,focused,range}) {
      input.value = text;
      if (text) box.hidden = false;
      filter();
      take(input,focused);
      if (focused) input.setSelectionRange(...range);
    }
  });
  return box;
}

// The number on a button is the key that presses it. Only what somebody can see
// has one, so it changes with the open tab.
function renumber() {
  if (drawing) return;
  let count = 0;
  for (const key of onPage('.choice kbd')) {
    const node = key.closest('.choice');
    if (!isShown(node)) continue;
    count += 1;
    key.textContent = count < 10 ? count : '';
    if (count < 10) node.setAttribute('aria-keyshortcuts',count);
    else node.removeAttribute('aria-keyshortcuts');
  }
}
const numbered = key => [...onPage('.choice')].find(node =>
  node.getAttribute('aria-keyshortcuts') === key && isShown(node));
