// Somebody can send the next entry while something is still being saved. It waits
// for the page that has what came before, and then goes, once. After a refusal
// nothing goes by itself, because it can depend on what wasn't saved.
let waiting = [];
let halted = false;
let because = '';
let resending = false;
const wordsIn = input => input.endings && input.value ? fileWords(input.value) : input.selectedOptions?.[0]?.text ?? input.value;

// Whether this can't go now. Then it waits, or it has to be sent again later.
// `sending` says that it is the form that is being saved, and `asks` that it has
// a question first.
function later(key, {sending, asks, read}) {
  if (!busy) return false;
  const form = formNamed(key), fields = fieldsOf(key);
  const typed = fields.some(isEdited);
  const again = !typed && (sending || waiting.some(entry => entry.key === key));
  // Nobody typed since, so a second Enter is a slip. On a form that says it all by
  // itself, each press counts as on a button.
  const whole = (pressed || form.dataset.agreed) && !fields.some(input => isMissing(input) || input.value !== (input.dataset.first ?? input.value));
  if (again && !whole) return true;
  if (asks) return false;
  if (!typed && !again || frame.actor.role !== 'reviewer') toast(notYet + 'Send this in a moment.');
  else if (read()) {
    const there = form.contains(document.activeElement);
    keep(key,form.dataset.agreed);
    if (there) nextEntry(form);
    showWaiting();
  }
  return true;
}
// What they typed. The rest of a form follows the page that it is sent from, or
// it would take back what came before it. Only what they sent just `before` stays
// what they see, as long as nothing else comes in between.
function typedIn(key) {
  const fields = fieldsOf(key), edited = fields.filter(isEdited);
  const textsOf = inputs => new Map(inputs.map(input => [input.dataset.field,{text:input.value,label:wordsIn(input)}]));
  const words = edited.map(wordsIn).join(' · ') || formNamed(key).getAttribute('aria-label');
  return {key,seen:frame,words,texts:textsOf(edited),
    before:textsOf(fields.filter(({value,dataset}) => value !== (dataset.first ?? value)))};
}
// Takes what a form says out of it. `agreed` is the question that they answered.
function keep(key, agreed) {
  waiting.push({...typedIn(key),agreed,turn:++turns});
  startOver(fieldsOf(key).map(input => [input,input.value]));
}
// The one before comes back into the form, and they had begun another. Nobody
// sent that yet, so it doesn't go by itself, and the rest of it isn't for the
// one before.
function setAside(key) {
  if (formNamed(key)?.contains(document.activeElement)) document.activeElement.blur();
  keep(key);
  halt();
}
function write(input, {text,label}) {
  if (input.value === text) return;
  input.value = text;
  if (input.selectedIndex === -1) stillPicked(input,text,label);
  if (input.matches('textarea')) grow(input);
}
// Somebody else did something since, or it is another day. Their form can still be
// the same, with the same words in it from the start.
function isStillFor({key,seen}) {
  const was = seen.choices[choiceKeys(seen.choices).indexOf(key)];
  return !!was && choiceOf(key)?.offer === was.offer;
}
// Goes the same way as when they press Enter. What they are typing meanwhile
// steps aside for it, and is back before anybody can see that. `at` is their own
// last step.
function sendNext(at = frame?.at) {
  if (!waiting.length || busy || unconfirmed) return;
  if (halted) return showWaiting();
  const own = frame?.at === at && sameDay(waiting[0].seen,frame);
  if (!own && !isStillFor(waiting[0])) {
    letGo();
    return halt('This page changed in the meantime. ');
  }
  const form = formNamed(waiting[0].key);
  if (!form) {
    halt();
    return letGo();
  }
  const {key,texts,before,agreed} = waiting.shift();
  const fields = fieldsOf(key);
  const typed = new Map(fields.map(input => [input,{text:input.value,label:wordsIn(input)}]));
  const next = typedIn(key);
  const cursor = document.activeElement;
  const {selectionStart,selectionEnd} = cursor;
  const folded = form.closest('details');
  if (folded) folded.open = true;
  for (const input of fields) {
    unsend(input);
    const name = input.dataset.field;
    write(input,texts.get(name) ?? before.get(name) ?? {text:input.dataset.initial});
  }
  resending = true;
  agree(form,agreed);
  resending = false;
  if (!busy) {
    // It can't go like this, and the form says why.
    letGo();
    if (next.texts.size) waiting.unshift(next);
    return halt();
  }
  for (const [input,was] of typed) {
    const begun = next.texts.has(input.dataset.field);
    // What was sent stays in sight, where they type nothing else.
    if (input.dataset.first === undefined || begun) write(input,was);
    if (input.dataset.first !== undefined && begun) input.dataset.again = '';
  }
  if (tabbed === cursor) comeTo(cursor);
  else if (typed.has(cursor)) {
    const same = cursor.value === typed.get(cursor).text;
    const end = cursor.value.length;
    if (typeof selectionStart === 'number') cursor.setSelectionRange(same ? selectionStart : end,same ? selectionEnd : end);
    else if (!isEdited(cursor)) cursor.select?.();
  }
  showWaiting();
}
// The form of one can be gone by now. It would hold up the others for ever.
function halt(why = '') {
  const gone = waiting.filter(({key}) => !formNamed(key));
  waiting = waiting.filter(entry => !gone.includes(entry));
  for (const {key,texts,seen} of gone) {
    const typed = new Map([...texts].map(([name,{text}]) => [JSON.stringify([key,name]),text]));
    setDown(typedIntoNothing([...typed.keys()],typed,seen),'You typed ',' in a form that is gone.');
  }
  for (const {before} of waiting) before.clear();
  halted = waiting.length > 0;
  because = why;
  showWaiting();
}
function discard() {
  for (const input of waiting.flatMap(({key}) => fieldsOf(key))) {
    const same = !isEdited(input);
    unsend(input);
    if (same) write(input,{text:input.dataset.initial});
  }
  waiting = [];
  halt();
}
// The next entry can be sent before the page has the form for it. Then it goes to
// the form that came instead.
function passOn(key, next) {
  const all = waiting.filter(entry => entry.key === key), [name] = fieldsOf(next).map(input => input.dataset.field);
  const fits = ({texts,before,agreed,seen}) => !agreed && !before.size && [...texts.keys()].join() === name && sameDay(seen,frame);
  if (all.every(fits)) for (const entry of all) Object.assign(entry,{key:next,seen:frame});
}
// They left, or signed out. The next one to use this computer sees none of it.
function forget() {
  discard();
  lost = [];
  showLost();
}
function inShort(entries) {
  const short = ({words}) => '“' + cutTo(40,words) + '”';
  const more = entries.length - 3;
  return entries.slice(0,3).map(short).join(', ') + (more > 0 ? ' and ' + more + ' more' : '');
}
function showWaiting() {
  const box = byId('waiting');
  // First comes whether the one before was saved, and that says this as well.
  if (!waiting.length || unconfirmed) return fill(box,[]);
  if (!halted) return fill(box,['Next: ' + inShort(waiting)]);
  fill(box,[because + 'Not saved yet: ' + inShort(waiting)],plainButton('line',() => attempt(() => {
    halted = false;
    waiting[0].seen = frame;
    sendNext();
  }),'Save now'),plainButton('line',discard,'Discard'));
}
