async (moves, print) => {
  // Ask every frame. A page that hides never draws one.
  const until = async (ready, what) => {
    for (const start = Date.now(); !ready();) {
      if (Date.now() - start > 15000) throw new Error(what + ' ' + (document.querySelector('#error')?.textContent ?? ''));
      await new Promise(done => setTimeout(done,4));
    }
  };
  await until(() => document.querySelector('#workspace:not([hidden])'),'It did not open.');
  const all = selector => [...document.querySelectorAll(':is(#intro,#screen) ' + selector)];
  const type = (input, text) => {
    input.value = text;
    input.dispatchEvent(new Event('input',{bubbles:true}));
    input.dispatchEvent(new Event('change',{bubbles:true}));
  };
  for (const {kind,name,at,open,text,key} of moves) {
    if (kind === 'tabs') {
      const tabs = all('.tabs').map(box => [...box.querySelectorAll(':scope > .tab-list > .tab-name')]);
      tabs.filter(heads => heads.map(head => head.textContent).join('|') === name)[at]?.[open]?.click();
    } else if (kind === 'details') {
      const box = all('details.details').filter(box => box.querySelector('summary').textContent === name)[at];
      if (box && !box.open) box.querySelector('summary').click();
    } else if (kind === 'search') {
      const box = all('.search').filter(box => box.querySelector('label').textContent === name)[at];
      if (box) type(box.querySelector('input'),text);
    } else {
      const input = all('[data-key]').find(input => input.dataset.key === key);
      if (input) type(input,text);
    }
  }
  if (print !== null) {
    window.print = () => {};
    const shown = all('.print').filter(box => !box.closest('[hidden],details:not([open]) > :not(summary)'));
    shown[print].querySelector(':scope > button').click();
    // What a printer leaves free around it, 16 millimetres.
    document.body.style.margin = '60px';
  }
  // Nobody types here, so no line blinks where they would.
  document.documentElement.style.caretColor = 'transparent';
  await document.fonts.ready;
  window.scrollTo(0,0);
}
