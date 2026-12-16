const verbs = {
  proposed:'Draft submitted', revised:'Draft revised', applied:'Change applied',
  approved:'Draft approved', rejected:'Draft returned', forked:'Room forked'
};
function verb(event) { return verbs[event.kind]; }
function actionText(stamp) {
  if (stamp.kind === 'applied' || stamp.kind === 'forked') return stamp.label;
  return verb(stamp) + (stamp.proposal ? ' · #' + stamp.proposal : '');
}
function modal(title, ...content) {
  byId('dialog-title').textContent = title;
  byId('dialog-body').replaceChildren(...content);
  dialog.showModal();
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
  promptFor({
    title:'Return draft #' + review.id,
    description:'Your feedback goes into the room history. The proposed changes will be discarded.',
    label:'What should ' + review.author.id + ' change?', submit:'Return draft',
    perform:reason => change({kind:'reject',proposal:review.id,reason})
  });
}
function fork(start = frame.at) {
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
    const box = el('div','changes',el('span','label','If approved'));
    for (const {metric,from,to} of review.changes) {
      box.append(el('div','delta',el('span','',metric),el('span','before',String(from ?? '—')),
        icon('arrow'),el('span','sr-only',' changes to '),el('strong','',String(to ?? '—'))));
    }
    card.append(box);
  }
  if (review.previews.length) {
    const details = el('details','preview',el('summary','','Preview only · No external delivery'));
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
  if (!body.childElementCount) body.append(el('p','text','No visible metrics change and no effects are marked for preview.'));
  const note = result.replaces ? 'Submitting this version would replace draft #' + result.replaces + '.' :
    'A reviewer will need to approve your draft.';
  modal('Preview impact · Step ' + result.at, el('p','text','Nothing was submitted. ' + note), body);
}

function reviewPanel(review) {
  const stale = review.status === 'stale';
  const status = stale ? (localSession ? 'Out of date' : 'Stale') : 'Ready for review';
  const card = el('section','panel review' + (stale ? ' stale' : ''),
    el('div','row',el('span','label','Draft #' + review.id + ' · ' + review.author.id),
      el('span','badge ' + (stale ? 'danger' : 'good'),status)),
    el('h2','',localSession ? review.label : review.previews.map(e => e.effect).join(' · ') || review.label));
  const comparison = stale && localSession?.comparison(review,frame.sample);
  if (comparison) card.append(...comparison);
  else {
    if (review.detail) card.append(el('p','text',review.detail));
    if (stale) card.append(el('div','notice danger',el('strong','','Approval blocked'),el('p','text',review.reason)));
  }
  const fields = el('dl','fields');
  for (const field of review.fields) {
    const value = typeof field.value === 'boolean' ? (field.value ? 'Yes' : 'No') : String(field.value);
    fields.append(el('div',value.length > 22 ? 'long' : '',el('dt','',field.label),el('dd','',value)));
  }
  if (fields.childElementCount) card.append(fields);
  showImpact(card, review);
  if (review.can_reject) {
    const approve = button('solid', () => change({kind:'approve',proposal:review.id}), icon('check'), 'Approve');
    approve.disabled = !review.can_approve;
    card.append(el('div','actions',button('line', () => reject(review),'Return draft'),approve));
    if (stale && frame.sample && review.author.id === 'Demo-agent') {
      card.append(button('solid fresh',runSample,icon('back'),'Request fresh draft'));
    }
  } else if (frame.current && review.author.id === frame.actor.id) {
    card.append(el('p','caption',stale ? 'Revise your draft using the latest evidence.' : 'Waiting for another participant to review.'));
  }
  return card;
}

function inbox() {
  const {current,actor,reviews,history,sample} = frame;
  const target = byId('reviews');
  target.replaceChildren(...reviews.map(reviewPanel));
  if (reviews.length) return;
  if (!current) {
    target.append(el('section','panel',el('h2','','Checkpoint ' + frame.at),el('p','text','No draft was pending here.')));
    return;
  }
  const last = history.at(-1);
  const final = last?.kind === 'approved' && !frame.choices.length && !sample;
  const returned = last?.kind === 'rejected';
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

function historyPanel() {
  const section = byId('history');
  const heading = el('div','row',el('h2','','Room history'),el('span','label','Step ' + frame.at));
  const list = el('ol','history');
  const step = (at, title, detail, note) => {
    const current = at === frame.at;
    const copy = el('span','log-copy',el('strong','',title),el('span','caption',detail));
    if (note) copy.append(el('span','note',note));
    const item = button('log',() => navigate(frame.room,at), el('span','num',padded(at)),copy,icon('right'));
    if (current) { item.setAttribute('aria-current','step'); item.disabled = true; }
    list.append(el('li','',item));
  };
  for (const stamp of [...frame.history].reverse()) {
    step(stamp.at,actionText(stamp),stamp.actor.id + ' · ' + stamp.actor.role,stamp.reason);
  }
  const previous = (frame.history[0]?.at || 1) - 1;
  if (previous) step(previous,'Earlier steps','Inspect checkpoint ' + previous);
  step(0,'Initial state','Room opened');
  section.replaceChildren(heading,list);
}
