// A link opens in the person's own browser, or where they write mail or call.
// Never here, because this window has no way back.
document.addEventListener('click',event => {
  const link = event.target.closest?.('a[href]');
  if (!link || !event.isTrusted || !['https:','mailto:','tel:'].includes(link.protocol)) return;
  event.preventDefault();
  window.ipc.postMessage('open ' + link.href);
},true);
