// What somebody has to hear about is on their page as `notices`. The first time
// that something is there, it is news. A system notification comes only while they
// look at something else, and only after they asked for that. Until then the name
// of the tab says how many there are. Where a packaged app has its own window, the
// app does that itself, also while this page sleeps.
let informed = false;
let known;
let missed = 0;
let background;
const away = () => document.hidden || !document.hasFocus();
const canNotify = () => !informed && !localSession && window.isSecureContext && 'Notification' in window;
const noticesOf = ({workspace,room,actor}) => ['notices',workspace,room,actor.id].join(' ');

// Another tab with the same page can have told them.
function knownTexts(name) {
  try { return JSON.parse(localStorage.getItem(name)) ?? undefined; }
  catch { return undefined; }
}
function writeTexts(name, texts) {
  if (localSession) return;
  try { texts.length ? localStorage.setItem(name,JSON.stringify(texts)) : localStorage.removeItem(name); }
  catch { /* This browser keeps nothing. */ }
}
function showTitle() {
  if (!frame) return;
  document.title = (missed ? '(' + missed + ') ' : '') + (personal ? frame.title : frame.title + ' · ' + frame.room);
}
function showBell() {
  byId('notify-me').hidden = !(frame?.notifies && canNotify() && Notification.permission === 'default');
}
async function askToNotify() {
  await Notification.requestPermission();
  showBell();
  toast(Notification.permission === 'granted' ? 'You’ll get a notification while this page is open, also in a tab behind others.' :
    'This browser doesn’t show notifications from this page. You can change that in its settings.');
}
// `own` says that they did something themselves, and see what came of it.
function hear(view, own = false) {
  if (!view.current) return;
  const name = noticesOf(view), texts = view.notices ?? [];
  const first = known?.name !== name;
  const before = knownTexts(name) ?? (first ? [] : known.texts);
  known = {name,texts};
  const fresh = texts.filter(text => !before.includes(text));
  if (fresh.length || before.length !== texts.length) writeTexts(name,texts);
  if (!fresh.length) return;
  if (!away()) {
    // The page that just opened says it already.
    if (!first && !own) tell(fresh.slice(0,3));
    return;
  }
  if (informed) return;
  missed += fresh.length;
  showTitle();
  if (!canNotify() || Notification.permission !== 'granted') return;
  const list = fresh.length > 3 ? [fresh[0] + ' And ' + (fresh.length - 1) + ' more.'] : fresh;
  for (const body of list) {
    // Phones only take these from an installed site.
    try {
      const one = new Notification(view.title,{body,tag:name + ' ' + body});
      one.onclick = () => {
        window.focus();
        one.close();
      };
    } catch { return; }
  }
}
function backAgain() {
  if (away() || !missed) return;
  missed = 0;
  showTitle();
}
// While nobody can see the page, it isn't drawn again. This only asks what there is
// to hear, after somebody did something or once the time makes a difference.
async function listenBehind() {
  if (!credential || !frame?.current || !frame.notifies || informed || localSession || polling || busy) return;
  if (background?.from !== frame) background = {from:frame,cursor:frame.cursor,until:expires,next:0};
  const now = Date.now(), late = now >= background.until;
  if (!late && (now < background.next || subscription?.cursor !== undefined && subscription.cursor <= background.cursor)) return;
  // Without a subscription this is the only way to know, so not every second.
  if (subscription?.cursor === undefined) background.next = now + 15000;
  const ticket = version, about = background;
  polling = true;
  try {
    const view = await api({op:'view',room:frame.room,since:late ? undefined : about.cursor,brief:true});
    if (ticket !== version) return;
    about.cursor = view.cursor;
    if (view.unchanged) return;
    about.until = view.lasts ? Date.now() + view.lasts * 1000 : Infinity;
    hear(view);
  } catch (error) {
    if (ticket !== version) return;
    if (error.code === 'unauthorized') return signOut(noKey);
    about.next = Date.now() + 15000;
    if (late) about.until = about.next;
  } finally {
    polling = false;
  }
}
function forgetNotices() {
  if (known) writeTexts(known.name,[]);
  [known,background,missed] = [undefined,undefined,0];
  byId('notify-me').hidden = true;
}
