function createVisit() {
  // This short, in-memory UI history is local to this tab. Older branches
  // stay reachable when a different interaction follows a restored step.
  const entries=[{name:'Original page',section:LAB.timeline?.section??LAB.comparison?.section??LAB.replay?.section??LAB.editor.section,parent:null}];
  let current=0;
  const counter=el('span','visit-count','0');
  const history=button('','text-button history',show,icon('clock'),'History',counter);
  history.setAttribute('aria-haspopup','dialog');
  history.title='Visit history';
  ($('.footer')??$('main')).append(history);
  function update() {counter.textContent=String(entries.length-1)}
  function visit(index) {
    if (workbench.bench?.busy) return;
    current=index;
    const chain=[];
    for(let i=index;i>0;i=entries[i].parent) chain.push(entries[i]);
    for(const widget of Object.values(workbench))widget.restore();
    // The latest setting for each independent example completely describes its state.
    const seen=new Set();
    for(const event of chain) if(!seen.has(event.section)) {
      seen.add(event.section);
      event.restore();
    }
    const section=currentSection(entries[index].section);
    section.focus({preventScroll:true});
    section.scrollIntoView({block:'start'});
  }
  function show() {
    const explanation=el('p','sheet-description',
      'Revisit a step to try another path. History stays in this tab. Restoring a step resets any approval.');
    const log=el('ol','history-log');
    const dialog=showSheet('visit','Visit history',explanation,log);
    entries.forEach((entry,i)=>{
      const fork=entry.parent!=null && entry.parent!==i-1;
      const b=button('', 'history-row',()=>{
        if(workbench.bench?.busy)return;
        dialog.close('restore');
        visit(i);
      },el('span','index',pad(i)),el('span','',entry.name,fork?el('small','','From step '+pad(entry.parent)):null),
      i===current?el('span','current','Current'):icon('arrow'));
      log.append(el('li','',b));
    });
    log.lastElementChild?.scrollIntoView({block:'nearest'});
  }
  return {add(name,section,restore){
    entries.push({name,section,restore,parent:current});
    current=entries.length-1;
    update();
  }};
}
