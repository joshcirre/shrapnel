// What leaves the page: paper, the clipboard and files. Nothing here is a decision.

// A browser prints all of a page. So this puts a copy of one part in front,
// without anything to press, and the style hides the rest from the printer.
// The copy stays what it was when the page is drawn again behind the dialog.
let untitled;
function putAway() {
  byId('paper')?.remove();
  if (untitled !== undefined) document.title = untitled;
  untitled = undefined;
}
// A print dialog can lay the page out again, so wait until somebody is back.
for (const back of ['pointerdown','keydown']) document.addEventListener(back,putAway,true);
function printOut(box) {
  // Folded ones are on paper too, and they can have more of them inside.
  for (const folded of box.getElementsByTagName('details')) folded.dispatchEvent(new Event('fill'));
  const paper = box.cloneNode(true);
  paper.id = 'paper';
  for (const line of paper.querySelectorAll('.more')) line.hidden = false;
  for (const node of paper.querySelectorAll('button:not(.metric),form,.ask,.search-bar,.tab-list,[role=status],[hidden]')) node.remove();
  for (const node of paper.querySelectorAll('[id]')) node.removeAttribute('id');
  for (const node of [...paper.querySelectorAll('details')].reverse()) {
    if (node.querySelector('.inside')?.textContent.trim()) node.open = true;
    else node.remove();
  }
  for (const line of [...paper.querySelectorAll('.more')].reverse()) if (!line.textContent.trim()) line.remove();
  putAway();
  document.body.prepend(paper);
  // Somebody who saves it as a file gets this name for it.
  untitled = document.title;
  document.title = (paper.querySelector('.title') ?? paper.querySelector('.heading'))?.textContent ?? untitled;
  window.print();
}
function renderPrint(part, page, trail) {
  const box = el('div','print',...part.children.map(child => render(child,page,trail)));
  if (part.children.length) box.append(plainButton('compact',() => printOut(box),icon('print'),el('span','compact-label',part.text)));
  return box;
}

// Goes to the browser of this person, or to where they write mail or call.
function renderLink({text, href}, css) {
  if (!/^(https:\/\/|mailto:|tel:)/.test(href)) return el('span',css,text);
  const link = el('a',css,text);
  link.href = href;
  link.title = href.split('?')[0];
  if (href.startsWith('https:')) {
    link.target = '_blank';
    link.rel = 'noopener noreferrer';
  }
  return link;
}

// A browser opens the clipboard only for a press and a safe address. Then there
// is the old way, and the window of a packaged app has its own.
async function toClipboard(text, near) {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch { /* There is more to try. */ }
  const box = el('textarea','to-copy');
  box.readOnly = true;
  box.value = text;
  box.setAttribute('aria-label','Text to copy');
  near.after(box);
  box.select();
  let done = false;
  try { done = document.execCommand('copy'); } catch { /* It isn't there. */ }
  if (!done && window.pbcopy) {
    window.pbcopy(text);
    done = true;
  }
  // Otherwise it stays, selected, so that they can copy it themselves.
  if (!done) return false;
  box.remove();
  near.focus({preventScroll:true});
  return true;
}
// A button that says for a moment what came of it.
function answering(shape, text, press) {
  const name = el('span','compact-label',text);
  const show = (shape, words) => {
    node.firstChild.replaceWith(icon(shape));
    name.textContent = words;
  };
  let back;
  const node = plainButton('compact copy',() => press(node,(now, said) => {
    // A button that changes its width would move the ones beside it.
    node.style.minWidth = node.getBoundingClientRect().width + 'px';
    show(now,said);
    // A screen reader only says what is new.
    byId('announce').textContent = '';
    setTimeout(() => { byId('announce').textContent = said; },50);
    clearTimeout(back);
    back = setTimeout(() => {
      show(shape,text);
      node.style.minWidth = '';
    },2000);
  }),icon(shape),name);
  return node;
}
function renderCopy({text, value}) {
  const node = answering('copy',text,async (node, answer) => {
    const box = node.nextElementSibling;
    if (box?.matches('.to-copy')) box.remove();
    if (await toClipboard(value,node)) answer('check','Copied');
    else answer('copy','Copy it from the box');
  });
  node.disabled = !value;
  node.dataset.about = value;
  return node;
}
// The page only has the name of the file. `save` asks for what is in it, and
// says so by itself if there is more to say than that it worked.
function renderSave(part, {save}) {
  let asked = false;
  const node = answering('download',part.text,(node, answer) => attempt(async () => {
    if (asked) return;
    asked = true;
    try { if (!await save(part)) answer('check','Downloaded'); }
    finally { asked = false; }
  }));
  node.title = part.file;
  return node;
}
