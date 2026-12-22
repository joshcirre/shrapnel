// A field that takes the text of a file. The page reads the file once, when
// somebody chooses it. From then on it is text like any other, in the element that
// holds the value of the field. Its name never leaves the page.

// Which file a text came from.
const fileNames = new Map();
const fileWords = text => [fileNames.get(text),lineCount(text)].filter(Boolean).join(', ');
// What somebody sees of a field, and can go to.
const handleOf = input => input.handle ?? input;

// A mark at its start says how a file is written. Without one, plain letters in
// UTF-16 have a NUL each, always on the same side. An older program can write
// Windows-1252, and that is hardly ever good UTF-8 as well.
function decode(bytes) {
  const as = (name, fatal = false) => new TextDecoder(name,{fatal}).decode(bytes);
  if (bytes[0] === 0xff && bytes[1] === 0xfe) return as('utf-16le');
  if (bytes[0] === 0xfe && bytes[1] === 0xff) return as('utf-16be');
  if (bytes[0] === 0xef && bytes[1] === 0xbb && bytes[2] === 0xbf) return as('utf-8');
  const nuls = [0,0];
  bytes.forEach((byte, i) => { if (!byte) nuls[i % 2]++; });
  const [first,second] = nuls, most = Math.max(first,second);
  if (most > bytes.length / 4 && Math.min(first,second) < most / 10) return as(first < second ? 'utf-16le' : 'utf-16be');
  try { return as('utf-8',true); }
  catch { return as('windows-1252'); }
}

const either = list => [list.slice(0,-1).join(', '),list.at(-1)].filter(Boolean).join(' or ');
const spreadsheets = ['xls','xlsx','xlsm','xlsb','ods','numbers'];
// A workbook of Excel, new or old, whatever it is called.
const isPacked = bytes => [[0x50,0x4b,3,4],[0xd0,0xcf,0x11,0xe0]].some(start => start.every((byte, i) => bytes[i] === byte));
const tooLarge = (what, size, room) => what + ' has ' + Math.ceil(size / 1000) + ' KB, and about ' +
  Math.min(500,Math.floor(room / 10000) * 10) + ' KB fits. Split it, for example by month, and send one part at a time.';
// The text of a file, or an error that says what to do instead. `room` is how many
// bytes a request has for it.
async function readFile(file, endings, room, folder) {
  const name = '“' + file.name + '”', ending = file.name.split('.').at(-1).toLowerCase();
  const kinds = either(endings.map(one => '.' + one));
  const instead = name + ' is a spreadsheet. Open it, save it as ' + (endings.includes('csv') ? 'CSV' : kinds) + ', and choose that file.';
  if (spreadsheets.includes(ending)) throw new Error(instead);
  if (folder) throw new Error(name + ' is a folder. Open it, and choose a file in it.');
  if (!endings.includes(ending)) throw new Error('Choose a file that ends in ' + kinds + '. ' + name + ' doesn’t.');
  // The beginning of a file that can't fit says how much of it does.
  const whole = file.size <= 2 * room;
  let bytes;
  try { bytes = new Uint8Array(await (whole ? file : file.slice(0,2 * room)).arrayBuffer()); }
  catch { throw new Error(name + ' can’t be read. See if it is still there, and choose it again.'); }
  if (isPacked(bytes)) throw new Error(instead);
  const text = decode(bytes).replace(/\r\n?/g,'\n');
  if (text.includes('\0')) throw new Error('There is no text in ' + name + '. Choose another file.');
  if (!text.trim()) throw new Error(name + ' is empty. Choose another file.');
  // In the size that their computer shows. An é in it can be one byte, and is sent as two.
  const sent = new Blob([JSON.stringify(text)]).size;
  if (!whole || sent > room) throw new Error(tooLarge(name,file.size,bytes.length * room / sent));
  return text;
}

const fileFields = () => dialog.open ? [] : [...onPage('[data-field]')].filter(input => input.endings && !input.disabled);
const fieldBox = input => input.closest('.entry-field');
const fieldLabel = input => fieldBox(input).querySelector('label').textContent;
// Brings them to a field with something new in it, or something wrong with it.
// They can be typing in another one by now, and that keeps the cursor.
function comeToFile(input) {
  if (!inView(input)) handleOf(input).scrollIntoView({block:'center'});
  if (!document.activeElement.matches('input,textarea,select')) handleOf(input).focus({preventScroll:true});
}
function blame(input, message) {
  byId(input.id + '-error').textContent = message;
  handleOf(input).setAttribute('aria-invalid','true');
}
// What is wrong with each field for a file now. The page can be drawn again before
// anybody has read that.
const blamed = () => new Map(fileFields().filter(input => handleOf(input).hasAttribute('aria-invalid'))
  .map(input => [input.dataset.key,byId(input.id + '-error').textContent]));
function refuseFile(input, message) {
  blame(input,message);
  announce(message);
  comeToFile(input);
}
// The page can be drawn again while somebody looks for a file, or while a slow one
// is read. So this finds the field again. Of two files, the last one counts. This
// has the ones that are still being read.
const chosen = new Map();
async function takeFile({endings,dataset:{key}}, file, folder) {
  chosen.set(key,file);
  let text, problem;
  try { text = await readFile(file,endings,roomForFile(),folder); }
  catch ({message}) { problem = message; }
  if (chosen.get(key) !== file) return;
  chosen.delete(key);
  const input = [...onPage('[data-field]')].find(({dataset,disabled}) => dataset.key === key && !disabled);
  if (!input) return tell(['The place for “' + file.name + '” is gone. Look at the page again.']);
  if (problem) return refuseFile(input,problem);
  // With `lines` somebody can have typed there. Undo doesn't bring that back.
  if (!input.hidden && input.value.trim() && !fileNames.has(input.value)) replaced(fieldLabel(input),input.value);
  fileNames.set(text,file.name);
  if (fileNames.size > 20) fileNames.delete(fileNames.keys().next().value);
  putText(input,text);
  announce(fileWords(text));
}
function putText(input, text) {
  input.value = text;
  input.dispatchEvent(new Event('input',{bubbles:true}));
  comeToFile(input);
}

// It stands outside of the page, because that can be drawn again behind the panel
// where they look for a file.
let picker;
function pickFile(input) {
  if (!picker) {
    picker = el('input');
    picker.type = 'file';
    picker.hidden = true;
    document.body.append(picker);
  }
  picker.accept = input.endings.map(ending => '.' + ending).join();
  picker.onchange = () => {
    const [file] = picker.files;
    picker.value = '';
    if (file) takeFile(input,file);
  };
  picker.click();
}

// The button for a field, and what was chosen with it. With `lines` the text itself
// is in sight, and somebody can write there as well. Whoever changes the text, this
// says what it is now.
function fileBox({file,lines}, input, label) {
  const name = el('span','compact-label'), info = el('span','chosen');
  const choose = plainButton('compact choose',() => pickFile(input),name);
  const clear = plainButton('flat square',() => {
    chosen.delete(input.dataset.key);
    putText(input,'');
  },icon('close'));
  const box = el('div','file',choose,info,clear);
  label.id = input.id + '-label';
  choose.id = input.id + '-choose';
  info.id = input.id + '-chosen';
  box.dataset.about = input.dataset.key;
  choose.disabled = input.disabled;
  choose.setAttribute('aria-labelledby',label.id + ' ' + choose.id);
  choose.setAttribute('aria-describedby',info.id + ' ' + input.getAttribute('aria-describedby'));
  const show = () => {
    const text = input.value, from = fileNames.get(text), known = !!text && (!lines || !!from);
    name.textContent = known ? 'Choose another file' : 'Choose a file';
    info.replaceChildren(known ? el('strong','',fileWords(text)) : input.disabled ? '' : 'or drop it here');
    if (known && !lines) info.append(el('span','first-line',cutTo(200,text.trimStart().split('\n',1)[0])));
    clear.hidden = !known;
    clear.setAttribute('aria-label','Remove ' + (from ?? 'the file'));
  };
  const {get,set} = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype,'value');
  Object.defineProperty(input,'value',{get,set(text) {
    set.call(this,text);
    show();
  }});
  input.addEventListener('input',show);
  input.endings = file;
  if (!lines) {
    input.hidden = true;
    input.handle = choose;
    label.htmlFor = choose.id;
  }
  show();
  return box;
}

// A file can be dropped on its field, or anywhere if there is one field for it. A
// file that goes by would otherwise open in the place of the page.
const bringsFile = event => event.dataTransfer?.types.includes('Files');
function fieldUnder(target) {
  const all = fileFields().filter(input => isShown(handleOf(input)));
  return all.find(input => fieldBox(input).contains(target)) ?? (all.length === 1 ? all[0] : undefined);
}
let over, passing;
function light(box) {
  clearTimeout(passing);
  over?.classList.remove('over');
  over = box;
  if (!box) return;
  box.classList.add('over');
  // A browser says this again and again, until the file is somewhere else.
  passing = setTimeout(light,700);
}
document.addEventListener('dragover',event => {
  if (!bringsFile(event)) return;
  event.preventDefault();
  event.dataTransfer.dropEffect = fileFields().length ? 'copy' : 'none';
  const input = fieldUnder(event.target);
  light(input && fieldBox(input).querySelector('.file'));
});
document.addEventListener('drop',event => {
  if (!bringsFile(event)) return;
  event.preventDefault();
  light();
  const {files:[file,...more],items:[item]} = event.dataTransfer;
  const all = fileFields(), input = fieldUnder(event.target);
  if (!file || !all.length) return;
  if (input && more.length) refuseFile(input,'Drop one file at a time.');
  else if (input) takeFile(input,file,item?.webkitGetAsEntry?.()?.isDirectory);
  else {
    const names = all.map(input => '“' + fieldLabel(input) + '”');
    const [{dataset:{key}}] = all;
    tell([leadTo('Drop the file on ' + either([...new Set(names)]) + '.',() => fileFields().find(input => input.dataset.key === key))],{until:'press'});
  }
});
