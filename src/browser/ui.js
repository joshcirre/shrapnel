const $ = (query,scope=document)=>scope.querySelector(query);
const $$ = (query,scope=document)=>Array.from(scope.querySelectorAll(query));
const motion = matchMedia('(prefers-reduced-motion: reduce)');
const pad=n=>String(n).padStart(2,'0');
const clamp=(n,low,high)=>Math.min(high,Math.max(low,n));
const currentSection = id=>document.getElementById(id);
function el(tag,cls,...children) {
  const node = document.createElement(tag);
  if(cls) node.className = cls;
  node.append(...children.filter(v=>v!=null));
  return node;
}

const paths = {
  crash:'M13.6 2 4 13h7L9.9 22 20 10.5h-7.3Z',
  note:'M9 17V5L21 3v12M9 9L21 7M9 17a3.5 2.8 0 1 1-7 0 3.5 2.8 0 1 1 7 0M21 15a3.5 2.8 0 1 1-7 0 3.5 2.8 0 1 1 7 0',
  undo:'M8 5l-5 5 5 5M3 10h11a6 6 0 0 1 0 12h-1',
  switch:'M4 8h16l-4-4M20 16H4l4 4',
  code:'m7 7-5 5 5 5m10-10 5 5-5 5M14 3l-4 18',
  stop:'M6 6h12v12H6z',
  play:'M7 4v16L20 12Z',
  back:'M12 5v14L2 12zM22 5v14l-10-7z',
  agent:'M12 4v3m0-3H9M6 7h12a3 3 0 0 1 3 3v7a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3v-7a3 3 0 0 1 3-3Zm3 5v3m6-3v3',
  pause:'M6 5h4v14H6zM14 5h4v14h-4z',
  reset:'M4 10a8 8 0 1 1 1 7M4 4v6h6',
  fork:'M6 8v8m0 0c0-6 12-1 12-8M3 5a3 3 0 1 0 6 0 3 3 0 1 0-6 0m12 0a3 3 0 1 0 6 0 3 3 0 1 0-6 0M3 19a3 3 0 1 0 6 0 3 3 0 1 0-6 0',
  trace:'M2 12h5l3-8 4 16 3-8h5',
  release:'m3 4 9-1 10 10-9 9L3 12zM8 8h.1',
  route:'M5 20V8c0-2 1-3 3-3h11m-4-3 4 3-4 3M5 9c0 5 12-1 12 6v5m-3-3 3 3 3-3',
  file:'M14 2H5v20h14V7zM14 2v6h5M9 12h6M9 16h4',
  sound:'M3 9h4l5-4v14l-5-4H3zm13-1a6 6 0 0 1 0 8m3-11a10 10 0 0 1 0 14',
  mute:'M3 9h4l5-4v14l-5-4H3zm13 0 6 6m0-6-6 6',
  arrow:'M4 12h16m-6-6 6 6-6 6',
  down:'M12 4v12m-5-5 5 5 5-5M4 16v4h16v-4',
  close:'m6 6 12 12M6 18 18 6',
  plus:'M12 5v14M5 12h14',
  check:'m4 12 5 5 11-11',
  lock:'M5 10h14v11H5zm3 0V7a4 4 0 0 1 8 0v3m-4 5v2',
  copy:'M9 9h12v12H9zM5 15H3V3h12v2',
  share:'M12 15V3M7 8l5-5 5 5M5 11H3v10h18V11h-2',
  terminal:'M4 5l6 6-6 6m8 1h8',
  clock:'M3 12a9 9 0 1 0 18 0 9 9 0 1 0-18 0M12 7v5l3 2',
  branch:'M6 8v8m0-3 4 2h6M3 5a3 3 0 1 0 6 0 3 3 0 1 0-6 0m0 14a3 3 0 1 0 6 0 3 3 0 1 0-6 0m12-4a3 3 0 1 0 6 0 3 3 0 1 0-6 0'
};
function icon(name) {
  const ns='http://www.w3.org/2000/svg';
  const svg=document.createElementNS(ns,'svg');
  svg.setAttribute('viewBox','0 0 24 24');
  svg.classList.add('icon');
  svg.setAttribute('aria-hidden','true');
  const path=document.createElementNS(ns,'path');
  const solid=['play','back','pause'].includes(name);
  for (const [key,value] of Object.entries({d:paths[name],fill:solid?'currentColor':'none',
    stroke:'currentColor','stroke-linecap':'round','stroke-linejoin':'round','stroke-width':solid?'1':'1.7'
  })) path.setAttribute(key,value);
  svg.append(path);
  return svg;
}

function button(name,cls,click,...children){
  const b=el('button',cls,...(children.length ? children : [name]));
  b.type='button';
  if (name) b.setAttribute('aria-label',name);
  b.addEventListener('click',click);
  return b;
}
function describe(b,name) {
  b.setAttribute('aria-label',name);
  b.title=name;
}
function saveFile(name,text,type='text/plain') {
  const url=URL.createObjectURL(new Blob([text],{type}));
  const a=el('a');
  a.href=url;a.download=name;
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(()=>URL.revokeObjectURL(url),30000);
}

function copyField(label,value,multiline=false) {
  const input=el(multiline?'textarea':'input','copy-value');
  input.value=value;
  input.readOnly=true;
  if(multiline) input.rows=value.length>90?3:2;
  input.setAttribute('aria-label',label);
  input.addEventListener('click',()=>input.select());
  const copy=button('Copy '+label,'icon-button',async()=>{
    try {
      await navigator.clipboard.writeText(value);
      copy.replaceChildren(icon('check'));
    } catch {
      input.focus();
      input.select();
      copy.replaceChildren(icon('copy'));
      copy.title='Selected for copying';
    }
    setTimeout(()=>{
      copy.replaceChildren(icon('copy'));
      copy.title='Copy '+label;
    },1500);
  },icon('copy'));
  copy.title='Copy '+label;
  return el('div','copy-field',input,copy);
}
