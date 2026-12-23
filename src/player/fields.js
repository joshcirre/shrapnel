// What a field holds, as a value and as the text somebody reads and types.
const inputTypes = {Date:'date',Time:'time',DateTime:'datetime-local'};
const samples = {Date:'2026-07-31',Time:'14:05',DateTime:'2026-07-31 14:05'};
const wanted = {Date:'a date',Time:'a time',DateTime:'a date and a time'};

// The wall clock where this person is, and dice for what they do next.
function moment() {
  const now = new Date();
  const local = new Date(now - now.getTimezoneOffset() * 60000);
  return {now:local.toISOString().slice(0,19),seed:crypto.getRandomValues(new Uint32Array(1))[0]};
}

// 1250 reads as 12.50. These are whole cents, so no float ever touches them.
function decimal(value, digits, separator = ',') {
  const cents = String(Math.abs(value)).padStart(digits + 1,'0');
  const whole = cents.slice(0,-digits).replace(/\B(?=(\d{3})+$)/g,separator);
  return (value < 0 ? '-' : '') + whole + '.' + cents.slice(-digits);
}
// With what it counts: 1,250 kg, 12.50 EUR, -€ 12.50 or $12.50. The sign of money
// goes first, as `measured` has it in Rust.
const isMoney = unit => /^[A-Z]{0,3}[$£¥฿\u20a0-\u20cf]$/.test(unit);
function measured(value, digits, unit = '') {
  const size = Math.abs(value);
  const number = digits ? decimal(size,digits) : size.toLocaleString('en-US');
  const minus = value < 0 ? '-' : '';
  if (!isMoney(unit)) return (minus + number + ' ' + unit).trimEnd();
  return minus + unit + (/[$£¥]$/.test(unit) ? '' : ' ') + number;
}
function amountSample(digits, whole = '12') {
  return whole + '.' + '50'.padEnd(digits,'0').slice(0,digits);
}
// Half of the world writes 1.234,50 for 1,234.50. A comma is the point where
// nothing else can be meant: it is the only one, without three digits after it.
const withPoint = typed => /^[+-]?(\d*|\d{1,3}(\.\d{3})+),(\d\d?|\d{4,})$/.test(typed)
  ? typed.replaceAll('.','').replace(',','.') : typed;
// A Japanese keyboard writes １２.
const narrow = text => text.trim().replace(/[\uff01-\uff5e]/g,wide => String.fromCharCode(wide.charCodeAt() - 0xfee0)).replace('−','-');
// Never guess at somebody's money. 1.234 could be a thousand or a slip.
function readAmount(text, digits) {
  // A spreadsheet can have 1 234,50, with spaces of any width.
  const typed = narrow(text).replace(/^[+-]?\d{1,3}(?:\s\d{3})+(?=[.,]\d|$)/,whole => whole.replace(/\s/g,''));
  const [,sign,whole,point,rest = ''] = /^([+-]?)(\d{1,3}(?:,\d{3})+|\d*)(?:(\.)(\d*))?$/.exec(withPoint(typed)) || [];
  // Nobody writes a thousand as 0,005.
  const unclear = /^0\d*,/.test(whole)
    || (digits > 2 ? !point && whole?.split(',').length === 2 : /^[1-9]\d{0,2}$/.test(whole) && rest.length === 3);
  if (whole === undefined || !(whole || rest) || point && !rest || unclear) {
    throw new Error(unclear || /\d.*,\d/.test(typed)
      ? 'It isn’t clear which amount this is. Write it as ' + amountSample(digits,'1234') + ' or ' + amountSample(digits,'1,234') + '.'
      : 'Write only an amount, such as ' + amountSample(digits) + '.');
  }
  if (rest.length > digits) {
    throw new Error('Use at most ' + digits + (digits === 1 ? ' digit' : ' digits') + ' after the point.');
  }
  const value = Number(sign + whole.replaceAll(',','') + rest.padEnd(digits,'0'));
  if (!Number.isSafeInteger(value)) throw new Error('This amount is too large.');
  return value || 0;
}

// 12, 1,234 and 1 234. Anything else, such as 12,5 or 1.234, is undefined.
function readWhole(text) {
  const [,sign,digits] = /^([+-]?)(\d+|\d{1,3}(?:,\d{3})+|\d{1,3}(?:\s\d{3})+)$/.exec(narrow(text)) || [];
  const value = Number(sign + digits?.replace(/\D/g,''));
  return Number.isSafeInteger(value) ? value || 0 : undefined;
}

// WebKitGTK has no date picker and shows a text box, so typed text has to do.
// Returns undefined for a day or an hour that does not exist.
function readDay(text) {
  const [,year,month,day] = /^(\d{1,4})-(\d{1,2})-(\d{1,2})$/.exec(text) || [];
  if (!day) return;
  if (Number(year) < 1000) throw new Error('Write the year in full, such as 2026.');
  const date = new Date(Date.UTC(year,month - 1,day));
  if (date.getUTCMonth() === month - 1 && date.getUTCDate() === Number(day)) return date.toISOString().slice(0,10);
}
function readHour(text) {
  const [,hour,minute,second = '00'] = /^(\d{1,2}):(\d{2})(?::(\d{2})(?:\.0*)?)?$/.exec(text) || [];
  if (minute && hour < 24 && minute < 60 && second < 60) return hour.padStart(2,'0') + ':' + minute + ':' + second;
}
function readMoment(kind, text) {
  if (kind === 'Date') return readDay(text);
  if (kind === 'Time') return readHour(text)?.match(/^(.*):00$/)?.[1];
  const [,date,time] = /^(\S+?)(?:[ T]+)(\S+)$/.exec(text) || [];
  const [day,hour] = [date && readDay(date),time && readHour(time)];
  return day && hour && day + 'T' + hour;
}

// What people read for a value of an enum, if the app has another word for it.
const nameOf = (field, value) => Object.entries(field.names || {}).find(([word]) => word === value)?.[1];
const rowsOf = (field, lists) => typeof field.choices === 'number' ? lists[field.choices] : field.choices;
// How long a text is, for one that is too long to show. As `length` in Rust.
function lineCount(text) {
  const count = text.split('\n').length - text.endsWith('\n');
  return count + (count === 1 ? ' line' : ' lines');
}
// The same value in the words of the page.
function reading(field, value, lists) {
  if (value === null || value === undefined || value === '') return 'Left empty';
  if (field.file) return lineCount(value);
  const rows = rowsOf(field,lists);
  if (rows) return rows.find(row => row.value === value)?.label ?? '#' + value;
  if (field.decimals) return decimal(value,field.decimals);
  if (field.kind === 'DateTime') return typedText(field,value,false);
  return nameOf(field,value) ?? String(value);
}
// What a control shows for a value. It reads back as exactly that value.
function typedText(field, value, native = true) {
  if (value === null || value === undefined) return '';
  if (field.decimals) return decimal(value,field.decimals,'');
  if (field.kind === 'DateTime') return value.replace(/:00$/,'').replace('T',native ? 'T' : ' ');
  return String(value);
}

// The value of a control. An error says what to write instead.
function readField(field, input) {
  const {kind,label,optional,decimals,choices,file,lines} = field;
  const text = input.value;
  const about = ' for “' + label + '”';
  const sample = ', such as ' + (decimals ? amountSample(decimals) : samples[kind]) + '.';
  if (input.validity.badInput) {
    throw new Error('Enter ' + wanted[kind] + sample);
  }
  if (!text.trim()) {
    if (optional) return kind === 'Text' ? '' : null;
    throw new Error(choices !== undefined ? (input.options.length > 1 ? 'Choose one of the list' + about + '.' : 'There is nothing to choose' + about + ' yet.')
      : kind === 'Enum' ? 'Choose a listed option' + about + '.'
      : kind === 'Bool' ? 'Choose yes or no' + about + '.'
      : decimals ? 'Enter an amount' + about + sample
      : kind === 'Int' ? 'Enter a whole number' + about + '.'
      : wanted[kind] ? 'Enter ' + wanted[kind] + about + sample
      : file && !lines ? 'Choose a file' + about + '.'
      : 'Enter text' + about + '.');
  }
  if (decimals) return readAmount(text,decimals);
  if (kind === 'Bool') return text === 'true';
  if (kind === 'Int') {
    const value = readWhole(text);
    if (value === undefined) throw new Error('Enter a whole number' + about + '.');
    return value;
  }
  if (!wanted[kind]) return text;
  const value = readMoment(kind,text.trim());
  if (!value) throw new Error('Enter ' + wanted[kind] + sample);
  return value;
}

// A box that starts at one line and gets taller with what somebody writes.
const growsItself = CSS.supports('field-sizing','content');
const widths = growsItself || !window.ResizeObserver ? undefined : new ResizeObserver(entries => {
  requestAnimationFrame(() => { for (const {target} of entries) grow(target); });
});
function grow(input) {
  if (growsItself || !input.offsetParent) return;
  input.style.height = 'auto';
  input.style.height = input.scrollHeight + input.offsetHeight - input.clientHeight + 'px';
}

function selectOf(field, rows) {
  const select = el('select');
  select.add(new Option(rows?.length === 0 ? 'Nothing to choose from yet' : 'Choose…',''));
  if (rows) for (const row of rows) select.add(new Option(row.label,String(row.value)));
  else if (field.kind === 'Bool') {
    select.add(new Option('Yes','true'));
    select.add(new Option('No','false'));
  } else {
    for (const option of field.options) {
      const apart = option.replace(/([a-z])([A-Z])/g,'$1 $2').replaceAll('_',' ');
      select.add(new Option(nameOf(field,option) ?? apart,option));
    }
  }
  return select;
}
// The texts that a field suggests. Those of a long list are on the page once.
function textsOf({suggest}, {lists,texts}) {
  if (texts.has(suggest)) return texts.get(suggest);
  const list = el('datalist','',...(typeof suggest === 'number' ? lists[suggest] : suggest).map(text => new Option(text,text)));
  list.id = 'texts-' + texts.size;
  texts.set(suggest,list);
  return list;
}
function control(field, value, lists) {
  const {kind,decimals,lines} = field;
  const rows = rowsOf(field,lists);
  let input;
  if (rows || kind === 'Enum' || kind === 'Bool') input = selectOf(field,rows);
  else if (decimals) {
    input = el('input');
    input.type = 'text';
    input.inputMode = 'decimal';
    input.addEventListener('change',() => {
      try { if (input.value.trim()) input.value = typedText(field,readAmount(input.value,decimals)); }
      catch { /* It says so once the form is sent. */ }
    });
  } else if (kind === 'Int') {
    // A field of type `number` drops what it doesn't know, and makes 125 of 12,5.
    input = el('input');
    input.type = 'text';
    input.inputMode = 'numeric';
    input.addEventListener('keydown',event => {
      const step = {ArrowUp:1,ArrowDown:-1}[event.key];
      const value = input.value.trim() ? readWhole(input.value) : 0;
      if (!step || value === undefined || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
      event.preventDefault();
      input.value = value + step;
      input.dispatchEvent(new Event('input',{bubbles:true}));
    });
    input.addEventListener('change',() => {
      const value = readWhole(input.value);
      if (value !== undefined) input.value = value;
    });
  } else if (inputTypes[kind]) {
    input = el('input');
    input.type = inputTypes[kind];
    if (input.type === 'text') input.placeholder = samples[kind];
    // Without this a browser lets people type a year of six digits.
    else if (kind !== 'Time') input.max = '9999-12-31' + (kind === 'DateTime' ? 'T23:59' : '');
    if (kind === 'DateTime' && value && !value.endsWith(':00')) input.step = '1';
  } else if (field.suggest !== undefined && !/[\r\n]/.test(value)) {
    // One line is all it holds. A text with more of them would lose the rest.
    input = el('input');
    input.type = 'text';
  } else {
    input = el('textarea',lines ? '' : 'line-field');
    input.rows = lines || 1;
    input.addEventListener('input',() => grow(input));
    widths?.observe(input);
  }
  input.value = typedText(field,value,input.type !== 'text');
  if (input.selectedIndex === -1) input.value = '';
  return input;
}
