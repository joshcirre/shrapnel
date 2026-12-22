// A `table`: the names of its columns, and rows with a value for each. Which
// columns stand at the right comes with the page. The style makes a small block
// of each row where the table has less room than it needs.
// How many letters a text is as wide as. Chinese and a picture count for two, and
// words in capitals are wider as well. `exactly` is for each letter as it is in the
// fonts of a computer. A static page counts the same way.
const isCapital = letter => /\p{Uppercase}/u.test(letter);
const widthOf = letter => /\d/.test(letter) ? 112 : /[.,: il]/.test(letter) ? 50 : /[\u2500-\u259f]/.test(letter) ? 180 :
  /[%MWmw\u2014\u2190-\u2e7f]/.test(letter) ? 160 : 100;
const lettersIn = (text, exactly) => [...text].reduce((sum, letter, at, all) => sum + (letter >= '\u2e80' ? 200 :
  Math.max(at && isCapital(letter) && isCapital(all[at - 1]) ? 130 : 0,exactly ? widthOf(letter) : 100)),0) / 100;
const longest = (texts, exactly) => Math.max(...texts.map(text => lettersIn(text,exactly)));
function renderTable(part, page, trail) {
  const {columns, right = [], children:rows} = part;
  const sizeOf = (i, exactly) => longest(rows.flatMap(({cells}) => cells[i].split('\n')),exactly);
  const sizes = columns.map((_, i) => sizeOf(i));
  // A value of so many letters stays on one line. A longer one can wrap at about
  // this width, and sooner where only buttons stand next to it.
  const short = columns.length > 1 ? 16 : 8;
  // What the rows are about. It can come after a place or a number.
  const about = columns.findIndex((_, i) => !right.includes(i));
  // Not for the days of a week or the months of a year.
  const sum = right.length < 5 && right.at(-1) > about && right.at(-1);
  const shapes = sizes.map((size, i) => (i === about ? 'about ' : right.includes(i) ? 'number ' : '') + (i === sum ? 'sum ' : '') + (size <= short ? 'whole' : ''));
  const ends = Math.max(...rows.map(({children = []}) => children.reduce((sum, child) => sum + toolSize(child,page),0)));
  // The months of a year next to each other, for one.
  const dense = columns.length > 8;
  const [gap,letter] = dense ? [13,7.2] : [21,7.8];
  const widest = (name, i) => Math.max(right.includes(i) ? sizes[i] : Math.min(sizes[i],short),longest(name.split(/\s+/)));
  // This counts on an average letter, and has a little to spare.
  const usual = columns.reduce((sum, name, i) => sum + gap + letter * widest(name,i),ends);
  // Without a pixel to spare. What can wrap does so, and a name of a column if it has to.
  const exact = sizes.map((size, i) => size <= short && sizeOf(i,true));
  const least = oneLine => columns.reduce((sum, name, i) =>
    sum + gap - 1 + letter * Math.max(exact[i],longest(oneLine && exact[i] !== false ? [name] : name.split(/\s+/),true)),ends - gap - 4);
  const needs = Math.max(usual,least(false)), likes = Math.max(needs,least(true));
  const heads = columns.map((name, i) => cell('th','columnheader',shapes[i],name));
  // A table without a value for what is at its end would confuse a screen reader.
  if (ends) heads.push(cell('th','columnheader','end',el('span','sr-only','Actions')));
  for (const head of heads) head.scope = 'col';
  const head = el('thead','',line('',...heads));
  head.setAttribute('role','rowgroup');
  const table = el('table','',head,...rows.map(row => {
    const body = renderLine(row,columns,shapes,ends,page,trail);
    page.nodes.set(row,body);
    return body;
  }));
  // The style can take away that this is a table, and a screen reader needs it.
  table.setAttribute('role','table');
  // The style can only compare with widths that it knows. Two columns always fit,
  // and buttons don't.
  const [step,names] = [needs,likes].map(width => Math.max(280,Math.ceil((width - 40) / 80) * 80 + 40));
  const room = columns.length < 3 && !ends ? [] : step > 1000 ? ['too-wide'] :
    ['upto-' + step,names > step && (names > 1000 ? 'names' : 'names-' + names)];
  // On paper there is nothing to press.
  const paper = needs - ends > 700 ? 'over-page' : likes - ends > 700 && 'names-over-page';
  return el('div',['table',dense && 'dense',...room,paper].filter(Boolean).join(' '),table);
}
const toolSize = ({kind,index,text}, {frame}) => lettersIn(kind === 'button' ? frame.choices[index].label : text) * 7.4 + 38;
function cell(tag, role, shape, ...content) {
  const node = el(tag,shape.trim(),...content);
  node.setAttribute('role',role);
  return node;
}
function line(tone, ...cells) {
  const node = el('tr',tone && tone !== 'normal' ? tone : '',...cells);
  node.setAttribute('role','row');
  return node;
}
function renderLine({cells,tone,children = []}, columns, shapes, ends, page, trail) {
  const values = cells.map((text, i) => {
    const node = cell('td','cell',shapes[i] + (text.trim() ? '' : ' blank') + (text.includes('\n') ? ' lines' : ''),text);
    node.dataset.name = columns[i];
    return node;
  });
  const about = values.find(node => node.matches('.about:not(.blank)'))?.textContent ?? cells.find(Boolean) ?? '';
  const tools = children.map(child => render(child,page,[...trail,about]));
  if (ends) values.push(cell('td','cell','end' + (tools.length ? '' : ' blank'),tools.length ? el('div','tools',...tools) : ''));
  const body = el('tbody','table-row',line(tone,...values));
  body.setAttribute('role','rowgroup');
  for (const box of tools) if (box.matches('details')) {
    const below = lineBelow(box.querySelector('.inside'),values.length);
    below.firstChild.dataset.name = box.textContent;
    folds.set(box,below).set(below,box);
    unfold(box,box.open);
    body.append(below);
  }
  return body;
}
// What somebody opens at the end of a row gets the whole width, in a line below.
function lineBelow(content, columns) {
  const node = cell('td','cell','',content);
  node.colSpan = columns;
  const below = line('',node);
  below.classList.add('more');
  return below;
}
// Goes from a `details` to the line below it, and back.
const folds = new WeakMap();
const foldOf = node => {
  const fold = node?.closest('details,.more');
  return folds.get(fold?.matches('.more') ? fold : undefined) ?? fold;
};
function unfold(box, open) {
  box.open = open;
  if (folds.has(box)) folds.get(box).hidden = !open;
}
// Puts a question after its button. In a table it would not fit there.
function putAfter(node, box) {
  const row = node.closest('.end')?.parentElement;
  const added = row ? lineBelow(box,row.children.length) : box;
  (row ?? node).after(added);
  return added;
}
