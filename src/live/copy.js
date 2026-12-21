// A packaged app can hand out all of itself. That takes some seconds if a lot
// happened in it. They can close this and go on.
let copying = false;
let copyPanel;
async function ofApp(path) {
  let answer, body;
  try {
    answer = await fetch(path,{method:'POST',redirect:'error',credentials:'omit',headers:{Authorization:credential}});
    body = await answer.json();
  } catch {
    throw new Error(noAnswer);
  }
  if (!answer.ok) throw new Error(body.error || 'That didn’t work.');
  return body;
}
// Why the last file didn't come.
let noFile;
// The file of a `save`, for the page that they look at. It gives true if its
// button has nothing to add to what they heard.
async function saveFile({number,file}) {
  let made;
  try {
    made = await api({op:'file',room:frame.room,at:frame.at,number,file,now:frame.now});
  } catch (error) {
    if (error.code === 'unauthorized') {
      signOut('Your key is no longer valid.');
      return true;
    }
    if (error.code === 'stale_checkpoint') {
      if (dirty()) offerUpdate(await read(frame.room));
      else await reload();
    }
    noFile = error.message;
    throw error;
  }
  // What it says about the one before isn't true anymore.
  if (!unconfirmed && byId('error').firstChild?.textContent === noFile) fill(byId('error'),[]);
  if (!personal) return saveText(made.file,made.text,'text/csv;charset=utf-8');
  const shows = made.can_show && {label:'Show in Finder',show:() => attempt(() => ofApp('/show'))};
  tell([{text:'Saved in ' + made.folder + ' as ' + made.file,...shows}]);
  return true;
}
async function makeCopy() {
  copying = true;
  hush(true);
  let made, failure;
  try { made = await ofApp('/copy'); }
  catch (error) { failure = error.message; }
  copying = false;
  if (copyPanel) made ? copyPanel.done(made) : copyPanel.offer('Try again',failure);
  // They closed it in the meantime.
  else tell([made ? 'The copy is saved as ' + made.file : 'There is no copy. ' + failure],{until:'close'});
}
function openCopy() {
  const state = el('div','copy-state');
  state.setAttribute('role','status');
  const actions = el('div','actions');
  const wrong = text => el('p','entry-error',text);
  const wait = () => {
    const saving = plainButton('solid',() => {},icon('save'),'Saving…');
    saving.disabled = true;
    actions.replaceChildren(saving);
    state.replaceChildren(el('p','text','This takes longer if a lot happened in it. You can close this and go on.'));
  };
  const offer = (text, failure) => {
    if (failure) state.replaceChildren(wrong(failure));
    const save = plainButton('solid',() => {
      wait();
      makeCopy();
    },icon('save'),text);
    actions.replaceChildren(save);
    save.focus();
  };
  const done = ({file,can_show}) => {
    state.replaceChildren(el('p','text',el('strong','','The copy is saved.'),' What you do here from now on isn’t in it.'),el('code','code',file));
    const close = plainButton('solid',() => dialog.close(),'Done');
    actions.replaceChildren(close);
    if (can_show) {
      const error = wrong('');
      state.append(error,el('p','caption','Another Mac doesn’t trust it at first. Whoever opens it there chooses Open Anyway in System Settings, under Privacy & Security.'));
      actions.prepend(plainButton('line',() => ofApp('/show').catch(({message}) => { error.textContent = message; }),icon('open'),'Show in Finder'));
    }
    close.focus();
  };
  modal('Save a copy',el('div','handed',
    el('p','text','This makes a second app with everything that is in this one now, as a backup, for a new computer or for somebody else. Whoever gets the file can read all of it, also what you deleted.'),
    state,actions));
  copyPanel = {offer,done};
  dialog.addEventListener('close',() => { copyPanel = undefined; },{once:true});
  if (copying) wait();
  else offer('Save a copy');
}
