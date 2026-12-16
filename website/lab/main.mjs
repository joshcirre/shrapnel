const sound=createAudio();
const transport=makeTransport(sound);
const toggleSymbol=mountFigure(transport,sound);
const nav=$('.nav');
const help=button('Things to try','icon-button',()=>openHelp(),el('kbd','', '?'));
const tools=el('div','tools',sound.toggle,help);
nav.append(tools);
const logo=$('.nav a:first-child');
logo.addEventListener('click',e=>{
  if (e.metaKey||e.ctrlKey||e.shiftKey||e.altKey) return;
  e.preventDefault();
  toggleSymbol();
});
logo.title='Look inside the cube';
const heading=$('#intro .title');
const word='rewind.';
if(heading.textContent.endsWith(word)) {
  const reverseWord=button(word,'',()=>transport.move(0,740,true),word);
  heading.replaceChildren(heading.textContent.slice(0,-word.length),reverseWord);
  reverseWord.title='Rewind the recording';
}
$('#intro .row a').addEventListener('click',()=>transport.play());
const take=$('#portable > a');
if(!LAB.wasm) {
  take.append(icon('down'));
  take.download='shrapnel.html';
  take.addEventListener('click',e=>{
    if(!workbench || e.altKey || e.metaKey || e.shiftKey || e.ctrlKey) return;
    const id=checkpointId();
    e.preventDefault();
    saveCheckpoint(id==='identity/3'?null:id,take);
  });
} else take.append(icon('back'));

let runtime=null,workbench=null;
for (const a of $$('a[href^="/"],a[data-source]')) {
  const name=a.dataset.source || a.getAttribute('href').slice(1).replace(/\.txt$/,'');
  if(!Object.hasOwn(LAB.files,name)) continue;
  a.setAttribute('aria-haspopup','dialog');
  a.addEventListener('click',event=>{
    if(event.metaKey||event.ctrlKey||event.shiftKey||event.altKey)return;
    event.preventDefault();
    openSource(name);
  });
}
help.title='Things to try';
help.setAttribute('aria-keyshortcuts','?');
document.addEventListener('keydown',event=>{
  if($('dialog[open]') || event.altKey || event.ctrlKey || event.metaKey || event.repeat || event.isComposing) return;
  if(event.key==='`' && workbench) {
    event.preventDefault();
    openCheckpoint();
  } else if(event.key==='?') {
    event.preventDefault();
    openHelp();
  }
});
const more=button('Explore','mobile-menu',()=>{
  const menu=el('div','menu-list');
  const sheet=showSheet('menu','Explore Shrapnel',menu);
  for(const a of $$('.nav > a').filter(a=>a!==logo).concat([take])) {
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
const html=document.documentElement;
html.dataset.lab='loading';
try {
  runtime=await loadInterpreter();
  const visit=createVisit();
  workbench={
    run:mountReplay(runtime,transport,sound,visit),
    code:mountCompiler(runtime,sound,visit),
    bench:mountBenchmark(runtime,sound,visit)
  };
  function fromHash() {
    if(location.hash.startsWith('#replay/')) restoreCheckpoint(location.hash.slice(8),visit);
  }
  window.addEventListener('hashchange',fromHash);
  if(LAB.wasm && html.dataset.checkpoint && !location.hash) restoreCheckpoint(html.dataset.checkpoint,visit);
  else fromHash();
  html.dataset.lab='ready';
} catch(error) {
  html.dataset.lab='unavailable';
  const info=el('p','unavailable','The interpreter couldn’t start. The saved answers and checkout example are still available.');
  $('#replay .panel').prepend(info);
  console.warn('Shrapnel:',error.message);
}
