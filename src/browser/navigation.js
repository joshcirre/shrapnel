// All event wiring targets the sections named in the compiled declaration.
// A missing Wasm runtime still leaves the static HTML and source viewer usable.
function navigation() {
  const nav=$('.nav');
  const help=button('Things to try','icon-button',()=>openHelp(),el('kbd','', '?'));
  const tools=el('div','tools',sound.toggle,help);
  help.title='Things to try';
  help.setAttribute('aria-keyshortcuts','?');
  if(nav) nav.append(tools);
  else $('main').prepend(tools);

  const downloads=$$('a[href="/portable/"]');
  for(const take of downloads) {
    take.append(icon('down'));
    take.download=LAB.filename+'.html';
  }
  if(LAB.wasm) {
    const section=LAB.replay?.section??LAB.comparison?.section??LAB.timeline?.section??LAB.editor.section;
    const back=$$('.section > a').find(a=>a.getAttribute('href')==='#'+section);
    back?.append(icon('back'));
  }

  const paths=new Map(LAB.sources.map(name=>['/'+name+(/\.(shr|ts)$/.test(name)?'.txt':''),name]));
  for(const a of $$('a[href^="/"],a[data-source]')) {
    const name=a.dataset.source || paths.get(a.getAttribute('href'));
    if(!name || !Object.hasOwn(LAB.files,name)) continue;
    a.setAttribute('aria-haspopup','dialog');
    a.addEventListener('click',event=>{
      if(event.metaKey||event.ctrlKey||event.shiftKey||event.altKey)return;
      event.preventDefault();
      openSource(name);
    });
  }
  document.addEventListener('keydown',event=>{
    if($('dialog[open]') || event.altKey || event.ctrlKey || event.metaKey || event.repeat || event.isComposing) return;
    if(event.key==='?') {
      event.preventDefault();
      openHelp();
    }
  });
  if(!nav)return;
  const links=$$('.nav > a').slice(1);
  if(!links.some(a=>a.getAttribute('href')==='/portable/') && downloads.length)links.push(downloads[0]);
  if(!links.length)return;
  const more=button('Explore','mobile-menu',()=>{
    const menu=el('div','menu-list');
    const sheet=showSheet('menu','Explore '+LAB.name,menu);
    for(const a of links) {
      const item=a.cloneNode(true);
      if(!item.querySelector('svg')) item.append(icon('arrow'));
      item.addEventListener('click',e=>{
        e.preventDefault();
        sheet.close('navigate');
        a.click();
      });
      menu.append(item);
    }
  },'Explore',icon('plus'));
  nav.insertBefore(more,tools);
}

function unavailable(error) {
  document.documentElement.dataset.lab='unavailable';
  const info=el('p','unavailable','The interpreter couldn’t start. The static example and source files are still available.');
  const section=LAB.replay?.section??LAB.comparison?.section??LAB.editor?.section??LAB.timeline.section;
  const host=currentSection(section);
  ($('.panel',host)??host).prepend(info);
  console.warn('Shrapnel:',error.message);
}
