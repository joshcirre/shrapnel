// How somebody comes in on a host where everybody has a key, and how they leave.
// A link has the key behind its `#`, which a browser keeps to itself. The address
// loses it before anything else happens, so it isn't in what they copy, bookmark
// or show to somebody. The device remembers it until they sign out, or until it
// doesn't work any more.
const noKey = 'This key doesn’t work any more. Ask for a new link.';
const noPage = 'This key is for a device, which has no page. Ask for a link of your own.';
const isWhole = key => /^[!-~]{32,256}$/.test(key);
let remembering = false;
const inAddress = new URLSearchParams(localSession ? '' : location.hash.slice(1));
if (inAddress.has('key') || inAddress.has('once')) history.replaceState(null,'',location.pathname + location.search);

// A browser can be told to keep nothing. Then they sign in for this page only.
function keptKey() {
  try { return localStorage.getItem('key') ?? undefined; }
  catch { return undefined; }
}
function remember(key) {
  try {
    localStorage.setItem('key',key);
    remembering = true;
  } catch { remembering = false; }
}
function forgetKey() {
  const mine = 'Bearer ' + keptKey() === credential;
  if (remembering && mine) localStorage.removeItem('key');
}
// Somebody can paste the whole link, or type the letters from paper. There is no
// o, i or l in them, so that is a 0 or a 1. Without a digit it isn't one of ours.
function keyIn(text) {
  const typed = text.trim(), link = typed.indexOf('#key=');
  if (link >= 0) return new URLSearchParams(typed.slice(link + 1)).get('key');
  if (!/^(?=.*\d)(?:[a-z\d]{4}[\s-]*){7}$/i.test(typed)) return typed;
  const letters = typed.toLowerCase().replace(/[\s-]/g,'').replaceAll('o','0').replace(/[il]/g,'1');
  return letters.match(/.{4}/g).join('-');
}
async function enterWith(key) {
  if (!isWhole(key)) return signOut('That isn’t a whole key. Copy all of it, or open the link that you got.');
  // Before the host answers, or a reload without a connection would lose it.
  const before = keptKey();
  remember(key);
  try {
    await join('Bearer ' + key);
    // They would rather finish what they were typing.
    if (credential !== 'Bearer ' + key && before) remember(before);
  }
  catch (error) {
    const reason = {unauthorized:noKey,only_calls:noPage}[error.code];
    if (reason) {
      credential = 'Bearer ' + key;
      return signOut(reason);
    }
    if (frame) throw error;
    status('Disconnected');
    fill(byId('error'),[error.message],button('line',() => enterWith(key),'Try again'));
  }
}
const until = async done => { while (!done()) await new Promise(next => setTimeout(next,50)); };
// Whoever opens the link of somebody else would go on under that name, and maybe
// not notice. So it never happens without a question.
async function followLink(key) {
  if ('Bearer ' + key === credential) return;
  if (!frame) return enterWith(key);
  const me = frame.actor.id;
  if (!isWhole(key)) return tell(['That isn’t a whole link. You are still signed in as ' + me + '.'],{until:'press'});
  let other;
  try { other = (await api({op:'view',room:'main',brief:true},'Bearer ' + key)).actor.id; }
  catch (error) {
    if (error.code === 'only_calls') return tell(['That key is for a device, which has no page. You are still signed in as ' + me + '.'],{until:'press'});
    if (error.code !== 'unauthorized') throw error;
    return tell(['That link doesn’t work any more. You are still signed in as ' + me + '.'],{until:'press'});
  }
  if (other !== me) {
    const stay = button('line',() => dialog.close(),'Stay ' + me);
    dialog.returnValue = '';
    modal('This link is for ' + other,el('p','text','You are signed in as ' + me + ' on this device. What you do after this has the name ' + other + ' on it.'),
      el('div','actions',stay,button('solid',() => dialog.close('go'),'Go on as ' + other)));
    stay.focus();
    await new Promise(done => dialog.addEventListener('close',done,{once:true}));
    if (dialog.returnValue !== 'go') return;
  }
  await enterWith(key);
}
// They signed out in another tab, or somebody else signed in there. A page that
// comes back with the back button hears nothing of that in the meantime.
async function followDevice() {
  await until(() => !saving);
  const key = keptKey();
  if (!remembering && !key || 'Bearer ' + key === credential || !credential && !key) return;
  if (credential) signOut();
  if (key) await enterWith(key);
}
async function openDoor() {
  const known = keptKey(), given = inAddress.get('key');
  window.addEventListener('storage',event => { if ([null,'key'].includes(event.key)) followDevice(); });
  window.addEventListener('pageshow',event => { if (event.persisted) followDevice(); });
  // A link that they paste in the address of this page doesn't load it again.
  window.addEventListener('hashchange',async () => {
    const key = new URLSearchParams(location.hash.slice(1)).get('key');
    if (!key) return;
    history.replaceState(null,'',location.pathname + location.search);
    await until(() => !busy);
    attempt(() => followLink(key));
  });
  if (known) await enterWith(known);
  if (given) await followLink(given);
  else if (!known) signOut();
}
