const verbs = {
  proposed:'Draft submitted', revised:'Draft revised', applied:'Change applied',
  approved:'Draft approved', rejected:'Draft returned', forked:'Room forked',
  undone:'Change undone', redone:'Change redone'
};
function verb(event) { return verbs[event.kind]; }
// Where a page is for one person, the steps of others have no name and no words.
const whose = item => item.actor?.id ?? 'Somebody else';
const asked = {proposed:'Asked: ', revised:'Asked again: ', approved:'Approved: ', rejected:'Sent back: '};
function actionText(stamp) {
  if (!stamp.actor) return personal && asked[stamp.kind]?.slice(0,-2) || verb(stamp);
  if (personal && asked[stamp.kind]) return asked[stamp.kind] + stamp.label;
  if (['applied','forked','upgraded'].includes(stamp.kind)) return stamp.label;
  if (stamp.kind === 'undone') return 'Undid: ' + stamp.label;
  if (stamp.kind === 'redone') return 'Redid: ' + stamp.label;
  return verb(stamp) + (stamp.proposal ? ' · #' + stamp.proposal : '');
}
// `text` is how people read it, for an amount or a row of a list.
function shown(value, text) {
  if (text !== undefined) return text;
  if (value === null || value === '') return 'Left empty';
  return typeof value === 'boolean' ? (value ? 'Yes' : 'No') : String(value).replace(/^(\d{4}-\d\d-\d\d)T(\d\d:\d\d):00$/,'$1 $2');
}
function modal(title, ...content) {
  byId('dialog-title').textContent = title;
  byId('dialog-body').replaceChildren(...content.filter(Boolean));
  dialog.showModal();
  stir();
  dialog.querySelector('input,textarea,select')?.focus();
}
function promptFor({title,description,label,value,submit,perform,options}) {
  const field = el(value === undefined ? 'textarea' : 'input');
  field.id = 'answer';
  field.required = true;
  field.maxLength = value === undefined ? 500 : 48;
  if (value === undefined) field.rows = 3;
  else field.value = value;
  const text = el('label','',label);
  text.htmlFor = field.id;
  const error = el('div','entry-error');
  error.setAttribute('role','alert');
  const send = el('button','solid',submit);
  const form = el('form','entry',options,el('div','entry-field',text,field),error,send);
  form.addEventListener('submit', async event => {
    event.preventDefault();
    if (busy) return;
    send.disabled = true;
    try { await perform(field.value.trim()); }
    catch (e) {
      if (!dialog.open) return showError(e);
      error.textContent = e.message;
      send.disabled = false;
      field.focus();
    }
  });
  modal(title,el('p','text',description),form);
  if (value !== undefined) { field.focus(); field.select(); }
}
function reject(review) {
  if (personal) return promptFor({
    title:'Send it back to ' + review.author.id,
    description:'Nothing changes. What you write here is in the history, so that they can ask again.',
    label:'What should be different?', submit:'Send back',
    perform:reason => change({kind:'reject',proposal:review.id,reason})
  });
  promptFor({
    title:'Return draft #' + review.id,
    description:'Your feedback goes into the room history. The proposed changes will be discarded.',
    label:'What should ' + review.author.id + ' change?', submit:'Return draft',
    perform:reason => change({kind:'reject',proposal:review.id,reason})
  });
}
async function fork(start = frame.at) {
  if (!await mayLeave()) return;
  let id = 1;
  while (frame.rooms.some(r => r.name === 'take-' + id)) id++;
  const select = el('select');
  select.id = 'fork-at';
  const label = el('label','','Start from');
  label.htmlFor = select.id;
  if (frame.at) select.add(new Option('Step ' + frame.at,frame.at));
  select.add(new Option('Beginning · Step 0','0'));
  select.value = start;
  promptFor({
    title:'Fork a room',description:'Keep this room intact. The new room inherits its history, with no pending approvals.',
    label:'New room name',value:'take-' + id,submit:'Create room',
    options:el('div','entry-field',label,select),
    perform:name => change({kind:'fork',name},credential,Number(select.value))
  });
}

function showImpact(card, review, expanded = false) {
  if (review.changes.length) {
    const box = el('div','changes',el('span','label',personal ? 'What changes then' : 'If approved'));
    for (const {metric,from,to,decimals,unit} of review.changes) {
      const number = value => value === null || value === undefined ? '—' : measured(value,decimals,unit);
      box.append(el('div','delta',el('span','',metric),el('span','before',number(from)),
        icon('arrow'),el('span','sr-only',' changes to '),el('strong','',number(to))));
    }
    card.append(box);
  }
  if (review.previews.length) {
    const details = el('details','preview',el('summary','',personal ? 'What it would send' : 'Preview only · No external delivery'));
    details.open = expanded;
    for (const event of review.previews) {
      details.append(el('pre','code',event.effect + '\n' + JSON.stringify(event.args,null,2)));
    }
    card.append(details);
  }
}

function impactDialog(result) {
  const body = el('div','impact');
  showImpact(body, result, true);
  if (!body.childElementCount) body.append(el('p','text',personal ? 'It changes none of the numbers on this page.' :
    'No visible metrics change and no effects are marked for preview.'));
  if (personal) return modal('What it changes',el('p','text','Nothing was sent. Somebody else has to approve it' +
    (result.replaces ? ', and it takes the place of what you sent before.' : '.')),body);
  const note = result.replaces ? 'Submitting this version would replace draft #' + result.replaces + '.' :
    'A reviewer will need to approve your draft.';
  modal('Preview impact · Step ' + result.at, el('p','text','Nothing was submitted. ' + note), body);
}

function reviewPanel(review) {
  const stale = review.status === 'stale';
  const status = stale ? (localSession || personal ? 'Out of date' : 'Stale') :
    !personal ? 'Ready for review' : review.can_reject ? 'Waits for you' : 'Waits';
  const card = el('section','panel review' + (stale ? ' stale' : ''),
    el('div','row',el('span','label',personal ? review.author.id + ' asks' : 'Draft #' + review.id + ' · ' + review.author.id),
      el('span','badge ' + (stale ? 'danger' : 'good'),status)),
    el('h2','',localSession || personal ? review.label : review.previews.map(e => e.effect).join(' · ') || review.label));
  card.dataset.about = review.id;
  const comparison = stale && localSession?.comparison(review,frame.sample);
  if (comparison) card.append(...comparison);
  else {
    if (review.detail) card.append(el('p','text',review.detail));
    // The reason is about rows and tables.
    const then = review.can_reject ? 'Send it back, and ' + review.author.id + ' can ask again.' : 'Look at the page of now, and ask again.';
    if (stale) card.append(el('div','notice danger',
      el('strong','',personal ? 'Something changed, so this can’t be approved any more' : 'Approval blocked'),el('p','text',personal ? then : review.reason)));
  }
  const fields = el('dl','fields');
  for (const field of review.fields) {
    const value = shown(field.value,field.text);
    fields.append(el('div',value.length > 22 ? 'long' : '',el('dt','',field.label),el('dd','',value)));
  }
  if (fields.childElementCount) card.append(fields);
  showImpact(card, review);
  if (review.can_reject) {
    const approve = button('solid', () => change({kind:'approve',proposal:review.id}), icon('check'), 'Approve');
    approve.disabled = !review.can_approve;
    card.append(el('div','actions',button('line', () => reject(review),personal ? 'Send back' : 'Return draft'),approve));
    if (stale && frame.sample && review.author.id === 'Demo-agent') {
      card.append(button('solid fresh',runSample,icon('back'),'Request fresh draft'));
    }
  } else if (frame.current && review.author.id === frame.actor.id) {
    if (!personal || !stale) card.append(el('p','caption',personal ? 'It isn’t done until somebody else approves it.' :
      stale ? 'Revise your draft using the latest evidence.' : 'Waiting for another participant to review.'));
  }
  return card;
}

// What they asked for came back, and they did nothing since. Only who may read it
// gets what was filled in.
function sentBack({history,actor}) {
  const own = history.findLastIndex(stamp => stamp.actor?.id === actor.id);
  const isFor = (back, {kind,label,detail,filled}) => ['proposed','revised'].includes(kind) &&
    label === back.label && detail === back.detail && (!filled || !back.filled || filled === back.filled);
  return history.find((back, i) => i > own && back.kind === 'rejected' &&
    history.slice(0,i).findLast(stamp => isFor(back,stamp))?.actor?.id === actor.id);
}
// For whoever can approve something, or waits for that. Nobody else has to know.
function asking() {
  const {current,actor,reviews} = frame;
  const back = current && sentBack(frame);
  byId('reviews').replaceChildren(...reviews.filter(review => review.can_reject || review.author.id === actor.id).map(reviewPanel),
    ...back ? [el('section','panel review back',el('span','label',back.actor.id + ' sent this back'),el('h2','',back.label),el('p','text',back.reason))] : []);
}
// Somebody asks for something, or answered, and it can be out of sight. What is
// approved has no card anymore.
function newlyAsked(before) {
  const own = before.reviews.filter(({author}) => author.id === frame.actor.id).map(({id}) => id);
  const done = frame.history.find(({kind,at,proposal}) => kind === 'approved' && at > before.at && own.includes(proposal));
  if (done) return tell([done.actor.id + ' approved this: ' + cutTo(60,done.label)]);
  const known = new Set(before.reviews.map(({id}) => id));
  const [first,...more] = frame.reviews.filter(({id,can_reject}) => can_reject && !known.has(id));
  const back = sentBack(frame), isNew = back && back.at > before.at;
  const card = () => byId('reviews').querySelector(first ? '[data-about="' + first.id + '"]' : '.back');
  const text = first ? first.author.id + ' asks: ' + cutTo(60,first.label) + (more.length ? ' and ' + more.length + ' more' : '') :
    isNew && back.actor.id + ' sent this back: ' + cutTo(60,back.label);
  if (text && card() && !inView(card())) tell([{text,seen:() => !card() || inView(card()),show:() => card() && reveal(card())}]);
}
function inbox() {
  if (personal) return asking();
  const {current,actor,reviews,history,sample} = frame;
  const target = byId('reviews');
  target.replaceChildren(...reviews.map(reviewPanel));
  if (reviews.length) return;
  if (!current) {
    target.append(el('section','panel',el('h2','','Checkpoint ' + frame.at),el('p','text','No draft was pending here.')));
    return;
  }
  const last = history.at(-1);
  const final = last?.actor && last.kind === 'approved' && !frame.choices.length && !sample;
  const returned = last?.actor && last.kind === 'rejected';
  const lead = actor.role === 'reviewer';
  const card = el('section','panel inbox');
  if (final) {
    card.append(el('span','label good','Committed · Step ' + frame.at),el('h2','','Draft approved'),
      el('p','text',last.actor.id + ' approved draft #' + last.proposal + '. The room history records the decision.'));
    if (lead) card.append(button('line',() => fork(0),icon('fork'),'Try another path'));
  } else {
    if (returned) {
      card.append(el('div','notice warning',el('span','label',last.actor.id + ' returned the draft'),el('p','text',last.reason)));
    }
    card.append(el('span','label','Review queue'));
    if (sample) {
      card.append(el('h2','','Review an agent draft'),
        el('p','text','Run the demo agent, then change the evidence before you approve. Shrapnel checks whether the draft still holds.'),
        button('solid demo',runSample,icon('code'),'Run demo agent',icon('arrow')),
        el('p','caption','Scripted with the form defaults. No model or API key needed.'));
    } else if (actor.role === 'agent') {
      card.append(el('h2','','Your changes start as drafts'),
        el('p','text','A reviewer can approve the draft or send it back. A new draft replaces your previous one.'));
    } else {
      card.append(el('h2','','No pending drafts'),el('p','text',
        demo && lead ? 'Switch to the demo agent to try an available action.' :
          'Drafts appear here as soon as a participant submits one.'));
    }
  }
  target.append(card);
}

// An update can make something possible that failed before. The person still
// decides. Their rows may have moved on, and so may they. One line says so until
// they close it, and what they entered is behind that.
const notNow = new Set();
let offered;
const offers = () => (frame.unfinished || []).filter(({number}) => !notNow.has(number));
// The values that go with it, in the words of the page.
function entered(item, values, say) {
  const said = (field, value) => {
    if (field.choices !== undefined || field.decimals) return reading(field,value,frame.lists);
    const [day,time] = value && inputTypes[field.kind]?.startsWith('date') ? value.split('T') : [];
    return day ? dayOf(day) + (time ? ', ' + time.slice(0,5) : '') : shown(value,nameOf(field,value));
  };
  return (frame.choices[item.choice - 1].fields || []).map(field => say(field,said(field,values[field.name]))).filter(Boolean).join(', ');
}
function nameOfOffer(item) {
  const filled = ({name}, text) => (item.fields[name] ?? '') !== '' && text;
  const about = frame.choices[item.choice - 1].detail ?? entered(item,item.fields,filled);
  return '“' + cutTo(60,[item.label,about].filter(Boolean).join(' · ')) + '”';
}
function unfinished() {
  const [item,...more] = offers();
  const words = item && nameOfOffer(item) + (more.length ? ' and ' + more.length + ' more didn’t work earlier. Now they do.' :
    item.fault ? ' didn’t work earlier because of a mistake in the app. Now it does.' : ' was turned away earlier. Now the app allows it.');
  if (words && words !== offered) announce(words);
  offered = words;
  fill(byId('unfinished'),item ? [words] : [],plainButton('line',() =>
    modal(more.length ? 'These can be done now' : 'This can be done now',...offers().map(offerOfAgain)),'Show'),closeButton(() => {
    for (const {number} of offers()) notNow.add(number);
    unfinished();
  }));
}
// A model or a service can fail to answer without a step for anybody, so the page
// looks again now and then, for as long as something tries.
let looked = 0;
const tried = () => (frame.asking || []).some(one => !one.given_up) && Date.now() - looked > 3000;
function hearAnswers(asking) {
  frame.asking = asking;
  unanswered();
}
const seenAnswers = new Set();
const keyOfAsked = ({name,id,reason,given_up}) => JSON.stringify([frame.room,name,id,reason,given_up]);
function unanswered() {
  const [item,...more] = (frame.asking || []).filter(one => one.failed && !seenAnswers.has(keyOfAsked(one)));
  if (!item) return fill(byId('unanswered'),[]);
  const name = item.name.split('.')[0].replaceAll('_',' ');
  const about = '“' + cutTo(60,[name[0].toUpperCase() + name.slice(1),item.about].filter(Boolean).join(' · ')) + '”';
  const why = item.reason ? 'An answer to ' + about + ' didn’t fit: ' + item.reason : 'There is no answer to ' + about + ' yet.';
  const words = why + (/[.!?…]$/.test(why) ? '' : '.') + (item.given_up ? ' Nothing tries it again by itself.' : ' It tries again by itself.') +
    (more.length ? ' There are ' + (more.length + 1) + ' like this.' : '');
  fill(byId('unanswered'),[words],item.given_up && plainButton('line',() => attempt(retryAnswers),'Ask again'),closeButton(() => {
    for (const one of [item,...more]) seenAnswers.add(keyOfAsked(one));
    unanswered();
  }));
}
async function retryAnswers() {
  const {room} = frame;
  const reply = await fetch('/again',{method:'POST',redirect:'error',credentials:'omit',
    headers:{'Content-Type':'application/json',Authorization:credential},body:JSON.stringify({room})}).catch(() => undefined);
  if (!reply?.ok) throw new Error('This didn’t work. Try again in a moment.');
  hearAnswers((frame.asking || []).map(({name,id}) => ({name,id})));
  toast('It asks again now.');
}
function offerOfAgain(item) {
  const fields = frame.choices[item.choice - 1].fields || [];
  const entry = (values, more) => entered(item,values,({name,label}, text) => labelled(label) + text + (more(name) ?? ''));
  // How many lines a file has doesn't say which month it is.
  const line = name => item.line?.[name] && ', such as “' + cutTo(120,item.line[name]) + '”';
  const same = name => name in (item.same ?? {}) ? ', ' + (item.same[name] || 'none') + ' of them the same' : undefined;
  const [day,time] = item.when?.split('T') ?? [];
  const then = day ? 'on ' + dayOf(day) + ', ' + time.slice(0,5) : 'earlier';
  // The form may still hold the same entry. Once it is saved, that is done.
  const finish = async () => {
    // The page only knows how long a file was.
    const {fields:values} = fields.some(({file}) => file) ? await api({op:'entered',number:item.number}) : item;
    if (!dialog.open) return;
    dialog.close();
    const form = choiceKeys(frame.choices)[item.choice - 1];
    const same = fieldsOf(form).every(input => {
      const field = fields.find(({name}) => name === input.dataset.field);
      return input.value === typedText(field,values[field.name],input.type !== 'text');
    });
    return change({kind:'choose',choice:item.choice,fields:values},undefined,undefined,same ? form : undefined);
  };
  const box = el('section','offer',
    el('p','text',el('strong','',nameOfOffer(item)),item.fault ? ' didn’t work ' + then + ' because of a mistake in the app. That is fixed.' :
      ' was turned away ' + then + ': ' + item.reason + ' The app has changed and now allows it.'),
    fields.length ? el('p','text',entry(item.fields,line)) : undefined,
    item.since && el('p','text','You have done this since, with ' + entry(item.since,same) + '. Was that the same one?'),
    el('div','finish',
      button('solid',finish,icon('check'),item.since ? 'Do this one too' : 'Do it now'),
      button('flat',async () => {
        await api({op:'dismiss',number:item.number});
        frame.unfinished = frame.unfinished.filter(other => other !== item);
        unfinished();
        box.remove();
        if (!dialog.querySelector('.offer')) dialog.close();
      },'Don’t offer this again')));
  return box;
}

// The same words as an app uses, without another time zone in between.
function dayOf(day) {
  const year = frame.current && frame.now?.slice(0,4) || String(new Date().getFullYear());
  return new Date(day).toLocaleDateString('en-GB',{timeZone:'UTC',day:'numeric',month:'long',year:day.startsWith(year) ? undefined : 'numeric'});
}
// `frag upgrade`, and older versions of an app, say noon for an update at any
// time of the day.
function dated({kind,when}) {
  const [day,time] = when.split('T');
  const known = kind !== 'upgraded' || time !== '12:00:00';
  return Object.assign(el('time','',dayOf(day) + (known ? ', ' + time.slice(0,5) : '')),{dateTime:known ? when : day});
}
// Ten lines that all say “Paid” are told apart by what stood with the button.
function aside(item, label) {
  const who = item.kind === 'upgraded' && personal || packaged && whose(item) === frame.actor.id ? '' :
    whose(item) + (personal || !item.actor ? '' : ' · ' + item.actor.role);
  // The same person can press it here, or an agent can do it at their terminal.
  const place = item.from === 'cli' && 'In a terminal';
  const words = [label,item.detail,item.filled,who,place].filter(Boolean).join(' · ');
  return el('span','caption',words && item.when ? words + ' · ' : words,item.when && dated(item));
}
function historyPanel() {
  const section = byId('history');
  const heading = el('div','row',el('h2','',personal ? 'History' : 'Room history'),personal ? undefined : el('span','label','Step ' + frame.at));
  const list = el('ol','history');
  const step = (at, title, detail, note) => {
    const current = at === frame.at;
    const copy = el('span','log-copy',el('strong','',title),detail);
    if (note) copy.append(el('span','note',note));
    const item = button('log',() => navigate(frame.room,at), el('span','num',padded(at)),copy,icon('right'));
    if (current) { item.setAttribute('aria-current','step'); item.disabled = true; }
    list.append(el('li','',item));
  };
  // An attempt that a rule stopped took no step of its own. It sits after the
  // step people saw when they tried, and opens nothing.
  const refusals = [...frame.refused || []].reverse();
  const tried = at => {
    while (refusals.length && refusals[0].at >= at) {
      const item = refusals.shift(), {kind,label,reason,fault} = item;
      const word = fault ? 'Didn’t work · ' : kind === 'approve' ? 'Approval refused · ' : 'Refused · ';
      const copy = el('span','log-copy',el('strong','',word + label),
        aside(item),el('span','note',!fault || !tooMuch(reason) ? reason :
          tooFull(reason) ? 'There was no room for that on the page.' : 'That was too much to do at once.'));
      list.append(el('li','',el('div','log refused',el('span','num','––'),copy)));
    }
  };
  for (const stamp of [...frame.history].reverse()) {
    tried(stamp.at);
    const title = actionText(stamp);
    step(stamp.at,title,aside(stamp,!personal && stamp.proposal && stamp.label),stamp.reason ?? stamp.said);
  }
  const previous = (frame.history[0]?.at || 1) - 1;
  tried(previous);
  if (previous) step(previous,'Show earlier ' + (personal ? 'changes' : 'steps'));
  step(0,'The start',el('span','caption','Before the first change'));
  section.replaceChildren(heading,list);
}
