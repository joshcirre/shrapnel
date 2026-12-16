// All material for both builds is public. No database or environment
// variable participates in the bundle, including the offline HTML file.
import {readFileSync, writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {createHash} from 'node:crypto';
import assert from 'node:assert/strict';

const root = process.argv[2];
const read = path => readFileSync(join(root,path),'utf8');
const load = name => readFileSync(new URL(name, import.meta.url),'utf8');
const write = (name,data) => writeFileSync(join(root,name),data);
const digest = s => "'sha256-" + createHash('sha256').update(s).digest('base64') + "'";
const dataURI = path => {
  const type = path.endsWith('.woff2') ? 'font/woff2' : 'image/svg+xml';
  return 'data:'+type+';base64,'+readFileSync(join(root,path)).toString('base64');
};
const css = load('assets/site.css') + '\n' + load('lab/style.css');
write('assets/site.css',css);
const files = Object.fromEntries([
  'home.shr.txt','incident.shr.txt','notify.shr.txt','incident.seed.json',
  'incident.run.json','method.txt','example.shr.txt','example.seed.json'
].map(name=>[name.replace(/\.txt$/,''),read(name)]));
const wasm = readFileSync(join(root,'assets/playback.wasm'));
const module = new WebAssembly.Module(wasm);
assert.deepEqual(WebAssembly.Module.imports(module),[]);
assert.ok(WebAssembly.Module.exports(module).some(e=>e.name==='shrapnel_playback_v1'));
assert.ok(!wasm.includes('/Users/') && !wasm.includes('/home/'), 'Remap build paths for publication');

// Concatenate the small ES module from named source files, without a
// package manager. The offline copy uses the very same code and data.
const scripts = ['geometry','ui','figure','runtime','workbench','source','checkpoint','main']
  .map(name=>load('lab/'+name+'.mjs')).join('\n');
const lab = bytes => 'const LAB = '+JSON.stringify({files,wasm:bytes}).replaceAll('<','\\u003c')+';\n'+scripts;
write('assets/lab.js',lab(null));

const html = read('index.html');
// The preview lives only on the public page. The portable file carries
// no external assets and can be passed between machines without a host.
const title = html.match(/<title>(.*?)<\/title>/)[1];
const summary = html.match(/<meta name="description" content="([^"]+)">/)[1];
const metadata = [
  '<meta property="og:type" content="website">',
  '<meta property="og:site_name" content="Shrapnel">',
  '<meta property="og:title" content="'+title+'">',
  '<meta property="og:description" content="'+summary+'">',
  '<meta property="og:image" content="https://shrapnel-lang.pages.dev/assets/preview.png">',
  '<meta property="og:image:width" content="1200">',
  '<meta property="og:image:height" content="630">',
  '<meta property="og:image:alt" content="Shrapnel. Build agents you can rewind. Three replies reused, zero new model calls.">',
  '<meta name="twitter:card" content="summary_large_image">'
].join('');
write('index.html',html.replace('</head>',()=>metadata+'</head>'));
const base = html.match(/<style>(.*?)<\/style>/s)[1];
const offlineStyle = base + '\n' + css.replaceAll(/url\("(\/assets\/[^"]+)"\)/g,(_,url)=>'url("'+dataURI(url)+'")');
const offlineScript = lab(wasm.toString('base64'));
assert.doesNotMatch(offlineScript, /<\/script/i);
const policy = [
  "default-src 'none'", "base-uri 'none'", "form-action 'none'", 'img-src data:',
  'font-src data:', 'style-src '+digest(offlineStyle), "script-src 'wasm-unsafe-eval' "+digest(offlineScript)
].join('; ');
const offline = html
  .replace(/<style>.*?<\/style><link rel="stylesheet"[^>]*>/s,
    ()=>'<meta http-equiv="Content-Security-Policy" content="'+policy+'"><style>'+offlineStyle+'</style>')
  .replace('src="/assets/shrapnel.svg"','src="'+dataURI('assets/shrapnel.svg')+'"')
  .replace('href="/assets/mark.svg"','href="'+dataURI('assets/mark.svg')+'"')
  .replaceAll('href="/"','href="#intro"')
  .replace('href="/portable/"','href="#replay"')
  .replaceAll('href="/example/"','href="/example.shr.txt"')
  // Make source links useful even if local scripts are disabled.
  .replaceAll(/href="\/([^"]+)"/g,(_,path)=>{
    const name=path.replace(/\.txt$/,'');
    assert.ok(Object.hasOwn(files,name),'Unbundled offline link '+path);
    const data=Buffer.from(files[name]).toString('base64');
    const filename=name==='method'?path:name;
    return 'data-source="'+name+'" download="'+filename+'" href="data:text/plain;base64,'+data+'"';
  })
  .replace('Checkout demo','Checkout source')
  .replace('Try a replay','Read the checkout example')
  .replace('Take the run offline.','This run is offline.')
  .replace('One HTML file holds the interpreter, the code, and the recording. Open it on another machine with the network off.',
    'The interpreter, code and recording are in this file. You can replay it without a network connection.')
  .replace('Download the lab','Back to the replay')
  .replace('<script type="module" src="/assets/lab.js"></script>',
    ()=>'<script type="module">'+offlineScript+'</script>');
assert.ok(offline.includes(offlineScript) && offline.includes(offlineStyle));
assert.doesNotMatch(offline, /<(?:script|link|img|a) [^>]*(?:src|href)="\//);
write('portable/index.html',offline);

const headers = [
  '/*',
  "  Content-Security-Policy: default-src 'none'; connect-src 'self'; script-src 'self' 'wasm-unsafe-eval'; img-src 'self'; font-src 'self'; style-src 'self' "+digest(base)+"; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
  '  X-Content-Type-Options: nosniff',
  '  Referrer-Policy: no-referrer',
  '  Permissions-Policy: camera=(), microphone=(), geolocation=()',
  '  X-Frame-Options: DENY',
  '  Cache-Control: public, max-age=0, must-revalidate',
  '',
  '/portable/*',
  '  Content-Disposition: attachment; filename="shrapnel.html"',
  ''
].join('\n');
write('_headers',headers);
