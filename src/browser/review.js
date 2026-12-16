// Both snippets come from a checked, public source edit in the browser
// declaration. The visitor's source editor never feeds this interpreter.
function mountReviewTrial(engine,sound,onChange) {
  const {file,trial}=LAB.replay;
  const badge=el('span','review-badge');
  const title=el('span','file-link',icon(trial.icon),trial.label);
  const header=el('div','panel-bar',title,badge);
  const result=el('div','review-result');
  result.setAttribute('role','status');
  result.setAttribute('aria-atomic','true');
  const code=el('div','review-code');
  code.hidden=true;
  code.id=LAB.benchmark.section+'-code';
  for (const [tag,label,text] of [['del','Before the fix',trial.changedCode],['ins','After the fix',trial.originalCode]]) {
    const mark=el('span','',tag==='del'?'−':'+');
    mark.setAttribute('aria-hidden','true');
    code.append(el(tag,'',mark,el('span','visually-hidden',label),el('code','',text)));
  }
  const reveal=button('','text-button',()=>expand(code.hidden));
  reveal.setAttribute('aria-controls',code.id);
  function expand(open) {
    code.hidden=!open;
    reveal.setAttribute('aria-expanded',String(open));
    reveal.replaceChildren(icon('code'),open?'Hide code':'Show code');
  }
  let fixed=false;
  const action=button('','action primary',()=>{
    show(!fixed);
    sound.tick(fixed?4:2);
    onChange(fixed?trial.restore:trial.change);
  });
  const buttons=el('div','stage-actions',action,reveal);
  const body=el('div','review-body',result,buttons,code);
  function show(original) {
    const frame=original?trial.original:trial.changed;
    const check=engine.compareReview(original?LAB.files[file]:trial.source);
    if(check.matches!==original || check.reused!==engine.total ||
       JSON.stringify(check.wait)!==JSON.stringify(frame.wait))
      throw new Error('The draft differs from the checked example.');
    fixed=original;
    const facts=el('dl','review-facts');
    const notes=[];
    for(const item of frame.view) {
      if(item.kind==='badge') {
        badge.dataset.tone=item.tone;
        badge.replaceChildren(icon(fixed?'check':'close'),item.text);
      } else if(item.kind==='fact') {
        const row=el('div','',el('dt','',item.text),el('dd','',item.value));
        row.dataset.tone=item.tone;
        facts.append(row);
      } else notes.push(el('p','review-note',item.text));
    }
    result.replaceChildren(facts,...notes);
    action.replaceChildren(icon(fixed?'reset':'play'),fixed?trial.change:trial.restore);
    code.dataset.original=String(fixed);
  }
  show(false);
  expand(false);
  return {header,body,action,get fixed(){return fixed},restore(original){show(original);expand(false)}};
}
