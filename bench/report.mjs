// Produce one interactive HTML file with no dependencies.
import {readFileSync} from 'node:fs';
import {join} from 'node:path';
import assert from 'node:assert/strict';
const directory = process.argv[2] || 'bench';
const get = name => JSON.parse(readFileSync(join(directory,name+'.json'),'utf8'));
const interpreter = get('interpreter');
const history = get('history');
const room = get('room');
for (const input of [history,room]) {
  for (const key of ['revision','cpu','arch','os','compiler']) assert.equal(input[key],interpreter[key]);
}
const names = {
  compile_checkout:'Compile checkout', screen_one_of_1000:'Read one row in 1,000',
  write_one_of_1000:'Plan one edit in 1,000', checkout_three_choices_brief:'Checkout · 3 choices',
  rollout_100_choices:'Rollout · 100 choices', list_1000_buttons:'Render 1,000 buttons',
  wide_scope_3000:'Read 3,000 local names',
  player_count_then_edit_1000:'Count and edit · 1,000 rows', agent_observe:'Observe the incident',
  agent_preview:'Preview a draft',proposal_commit:'Save a draft',review_with_forecast:'Review with forecast',
  unchanged_poll:'Poll for changes',unchanged_poll_8_clients:'Poll · 8 clients'
};
const safe = text => String(text).replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;');
const duration = n => n>=1e6 ? (n/1e6).toFixed(2)+' ms' : n>=1000 ? (n/1e3).toFixed(n<1e4?2:1)+' µs' : n+' ns';
const render = (label,time,score,width,marker=0) => `
  <div class="line">
    <span>${safe(label)}</span>
    <span class="values">${time}</span>
    <div class="track" aria-hidden="true"><div style="width:${width}%"></div><i style="left:${marker}%"></i></div>
    <strong>${safe(score)}</strong>
  </div>`;
const speed = [...interpreter.results].sort((a,b)=>a.before_ns/a.after_ns-b.before_ns/b.after_ns);
const scale = Math.max(...speed.map(r=>Math.abs(Math.log2(r.before_ns/r.after_ns))),1);
const rows = speed.map(r=>{
  const factor = r.before_ns/r.after_ns;
  const time = duration(r.before_ns)+' → <b>'+duration(r.after_ns)+'</b>';
  return render(names[r.case],time,factor.toFixed(factor<10?2:1)+'×',Math.max(0,Math.log2(factor)/scale*100));
}).join('');
const latency = room.results.filter(r=>r.case!=='restart_to_first_view');
const peak = Math.max(...latency.map(r=>r.p95_us));
const ms = n=>(n/1000).toFixed(3)+' ms';
const http = latency.map(r=>render(names[r.case],ms(r.p50_us),ms(r.p95_us),100*r.p95_us/peak,100*r.p50_us/peak)).join('');
const restart = room.results.find(r=>r.case==='restart_to_first_view');
const [before,after]=history.results;
const mem = x=>(x.peak_rss_bytes/1048576).toFixed(1)+' MiB';
const historyRow = (label,row) => render(label,ms(row.elapsed_us),mem(row),100*row.peak_rss_bytes/before.peak_rss_bytes);
const page = `<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Shrapnel measurements</title>
<style>
:root {color-scheme:light dark;--text:var(--foreground,light-dark(#242823,#e8eae4));--dim:color-mix(in srgb,var(--text) 20%,var(--muted-foreground,light-dark(#616760,#adb5ad)));--rule:var(--border,light-dark(#dadfd8,#424844));--fill:var(--chart-2,light-dark(#147451,#60c6a4))}
* {box-sizing:border-box}
body {margin:0;color:var(--text);font:14px/1.45 var(--font-sans,system-ui,sans-serif);font-variant-numeric:tabular-nums}
main {max-width:870px;margin:0 auto}
nav {display:flex;gap:16px;border-bottom:1px solid var(--rule)}
button {appearance:none;background:none;padding:10px 2px;color:var(--dim);border:0;border-bottom:2px solid transparent;cursor:pointer;font:inherit;font-weight:540;white-space:nowrap}
button[aria-pressed=true] {border-color:var(--fill);color:var(--text)}
button:focus-visible {outline:2px solid var(--ring,currentColor);outline-offset:1px}
.line {display:grid;grid-template-columns:1.55fr 1.3fr 1fr .6fr;gap:10px;align-items:center;min-height:37px;font-size:13px}
.line + .line {border-top:1px solid color-mix(in srgb,var(--rule) 55%,transparent)}
.values,.legend,p {color:var(--dim)}
.values {font-size:12px;white-space:nowrap}
b {font-weight:550;color:var(--text)}
strong {font-weight:630;text-align:right}
.legend {font-size:11px;font-weight:500;min-height:34px}
.legend span:last-child {text-align:right}
.legend span:nth-child(3) {white-space:nowrap}
.track {height:7px;border-radius:3px;background:color-mix(in srgb,var(--rule) 54%,transparent);position:relative}
.track div {height:7px;background:var(--fill);border-radius:3px}
i {display:none;position:absolute;top:-3px;height:13px;width:2px;background:var(--text)}
#room i {display:block}
#history .line:nth-child(2) .track div {background:var(--dim)}
#room .line,#history .line {grid-template-columns:1.65fr 1fr 1.55fr .85fr}
p {font-size:12px;margin:9px 0 0;text-wrap:pretty}
code {font:11px var(--font-mono,monospace)}
@media (max-width:640px) {
  nav {gap:14px} button {font-size:13px;min-height:42px}
  .legend {display:none}
  .line,#room .line,#history .line {grid-template-columns:1fr auto;gap:3px 11px;padding-block:7px}
  strong {grid-area:1/2}
  .values {grid-area:2/1}
  .track {grid-area:2/2;width:90px}
  #room .values::before {content:'Median  '} #room strong::before {content:'p95  ';font-size:11px;font-weight:400}
  #history .values::before {content:'Loop  '}
}
</style></head>
<body><main>
<nav aria-label="Workload">
<button aria-pressed="true" aria-controls="code">Interpreter</button>
<button aria-pressed="false" aria-controls="room">Local HTTP</button>
<button aria-pressed="false" aria-controls="history">Memory</button>
</nav>
<section id="code" aria-label="Interpreter work per operation">
<div class="line legend"><span>Operation</span><span>Earlier → current</span><span>Log scale</span><span>Speedup</span></div>
${rows}
<p>Median of ${interpreter.rounds} runs per version on ${safe(interpreter.cpu)}. Bars begin at 1× on a logarithmic scale. In-memory tasks exclude startup and disk. <code>${safe(interpreter.baseline.slice(0,7))} → ${safe(interpreter.revision.slice(0,7))}</code></p>
</section>
<section id="room" aria-label="HTTP latency" hidden>
<div class="line legend"><span>Request</span><span>Median</span><span>0–${ms(peak)}</span><span>p95</span></div>
${http}
<p>The tick marks the median and the bar reaches p95. Authenticated loopback with SQLite on ${safe(room.cpu)}. 500 requests per row, 1,000 with eight clients. Recovery through the first view took ${ms(restart.p50_us)} at the median of 11 restarts. No remote network or model time.</p>
</section>
<section id="history" aria-label="Memory used by draft revisions" hidden>
<div class="line legend"><span>Version</span><span>Loop time</span><span>Peak process RSS</span><span>Memory</span></div>
${historyRow("Earlier · "+history.baseline.slice(0,7),before)}${historyRow("Current · "+history.revision.slice(0,7),after)}
<p>Each run revised a draft ${history.revisions} times over 1,000 rows. The journal digest matched in all ten processes. Median peak resident memory fell by ${((1-after.peak_rss_bytes/before.peak_rss_bytes)*100).toFixed(1)}%. Memory includes startup. Loop time excludes it.</p>
</section>
</main><script>
for (const b of document.querySelectorAll('button')) b.addEventListener('click',()=>{
  for (const other of document.querySelectorAll('button')) other.setAttribute('aria-pressed',String(b===other));
  for (const section of document.querySelectorAll('section')) section.hidden = section.id!==b.getAttribute('aria-controls');
});
</script></body></html>`;
console.log(page);
