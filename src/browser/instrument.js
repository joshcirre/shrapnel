// A score is a regular Shrapnel run. The device handles pointer input,
// placement and sound. Only Note evidence from the program can play a key.
function mountInstrument({spec,engine,sound,history,stack,sculpture,canvas,requestDraw,activate}) {
  const {file,beats,phrase}=spec;
  const play=engine.player(file);
  const notes=frame=>frame.facts?.Note??[];
  const keyName=pitch=>['C','C♯','D','D♯','E','F','F♯','G','G♯','A','A♯','B'][pitch%12]+(Math.floor(pitch/12)-1);
  function run(request={}) {
    const frame=play(request,true);
    const chosen=notes(frame);
    if(chosen.length!==frame.run.steps.length || chosen.length>beats ||
        chosen.some(({block,pitch},i)=>block!==frame.run.steps[i].args.block ||
          !Number.isInteger(pitch) || pitch<21 || pitch>108))
      throw new Error('The score must return each block with its pitch.');
    return frame;
  }
  const initial=run();
  const demo=phrase && run({choose:phrase});
  const empty={frame:initial,other:null,side:'A',rewinding:false};
  let take=empty,sequence=null,selected=0,sceneFrame=[];
  const positions=new Map();
  const live=el('span','visually-hidden');
  live.setAttribute('role','status');
  const slots=Array.from({length:beats},(_,i)=>{
    const miniature=el('canvas');
    miniature.width=miniature.height=104;
    miniature.setAttribute('aria-hidden','true');
    const slot=button('','music-slot',e=>{
      if(i<notes(take.frame).length) remove(i,!!e.detail);
      else press(i,!!e.detail);
    },miniature,el('span'));
    return slot;
  });
  const row=el('div','score',...slots);
  row.setAttribute('role','group');
  row.setAttribute('aria-label','Your melody');
  row.style.setProperty('--beats',beats);
  const listen=button('','music-play',()=>sequence?stop():perform());
  const rewind=button('Rewind one note','music-rewind',e=>remove(notes(take.frame).length-1,!!e.detail),
    icon('undo'),'Rewind');
  const swap=button('','music-switch',e=>{
    if(!take.other) return;
    stop();
    const next={frame:take.other,other:take.frame,side:take.side==='A'?'B':'A',rewinding:false};
    change(next,!!e.detail);
    remember('Switched to take '+next.side);
    if(notes(next.frame).length)perform();
  });
  const clear=button('Put all blocks back','music-clear',e=>reset(!!e.detail),icon('reset'));
  const details=button('How the cube works','music-info',inspect,icon('code'));
  details.setAttribute('aria-haspopup','dialog');
  for(const b of [rewind,clear,details])b.title=b.getAttribute('aria-label');
  const actions=el('div','music-controls',listen,rewind,swap,clear,details);
  const guide=el('div','music-guide');
  const share=button('','music-share',inspect,icon(LAB.wasm?'down':'share'),LAB.wasm?'Save tune':'Share tune');
  share.setAttribute('aria-haspopup','dialog');
  sculpture.parentElement.append(share);
  const tray=el('div','instrument',row,actions,guide,live);
  stack.append(tray);
  const flights=makeFlights(stack,canvas,slots,requestDraw);
  function highlightKey(index=-1) {
    for(const [i,slot] of slots.entries())slot.classList.toggle('selected-key',i===index);
  }
  sculpture.addEventListener('blur',()=>highlightKey());

  function controls() {
    const n=notes(take.frame).length;
    listen.disabled=!n&&!demo;
    const name=sequence?'Stop':n?'Play':'Play tune';
    const tip=sequence?'Stop playback':n?'Play your melody':'Play tune';
    describe(listen,tip);
    listen.replaceChildren(icon(sequence?'stop':'play'),name);
    if(!n && (document.activeElement===rewind || document.activeElement===clear)) {
      sculpture.focus({preventScroll:true});
    }
    clear.disabled=rewind.disabled=!n;
    share.hidden=!n;
    swap.hidden=!take.other;
    const other=take.side==='A'?'B':'A';
    describe(swap,'Switch to take '+other);
    swap.replaceChildren(icon('switch'),'Take '+other);
    tray.dataset.take=take.side;
    tray.dataset.length=n;
    guide.textContent=take.rewinding?'Take '+other+' is saved. Pick a new note.':
      take.other?'Take '+take.side+' · Switch to take '+other+' to compare.':
      n===0?'The cube runs on Shrapnel. Try a note.':
      n===1?'Tap the note to put its block back.':
      'Rewind a note and try a different ending.';
  }
  function render(frame) {
    const chosen=notes(frame);
    for(const [i,slot] of slots.entries()) {
      const note=chosen[i];
      const miniature=$('canvas',slot);
      const title=note?keyName(note.pitch):String(i+1);
      const context=miniature.getContext('2d');
      context.resetTransform();
      context.clearRect(0,0,104,104);
      if(note) {
        slot.dataset.block=note.block;
        slot.dataset.pitch=note.pitch;
        context.setTransform(2,0,0,2,52,52);
        context.lineJoin='round';
        drawVoxel(context,corners(0,0),shades[positions.get(note.block)?.shade??0]);
      } else {
        delete slot.dataset.block;
        delete slot.dataset.pitch;
      }
      $('span',slot).textContent=title;
      describe(slot,note?'Put '+title+' back, note '+(i+1):'Play key '+(i+1));
    }
    controls();
    requestDraw();
  }
  function change(next,animate=true,velocity) {
    const moves=[];
    if(animate && !motion.matches) {
      const old=notes(take.frame).map(n=>n.block),fresh=notes(next.frame).map(n=>n.block);
      for(const id of new Set([...old,...fresh])) {
        const was=old.indexOf(id),now=fresh.indexOf(id);
        if(was===now)continue;
        const cell=positions.get(id);
        moves.push({cell,from:flights.departure(cell,was),now});
      }
    }
    take=next;
    render(take.frame);
    if(!animate || motion.matches) return flights.finish();
    for(const {cell,from,now} of moves)flights.fly(cell,from,now,velocity);
  }
  function restore(saved=empty) {
    stop(false);
    activate();
    change(saved,false);
    live.textContent=notes(saved.frame).length+' notes in your melody.';
  }
  function remember(message) {
    const saved=take;
    live.textContent=message+'. '+notes(saved.frame).length+' of '+beats+' notes.';
    history.add(message,LAB.timeline.section,()=>restore(saved));
  }
  function branch(frame) {
    if(take.rewinding) return {...take,frame};
    return {frame,other:take.frame,side:take.side==='A'?'B':'A',rewinding:true};
  }
  function strike(note,options={}) {
    const x=positions.get(note.block)?.x??300;
    return sound.note(note.pitch,{pan:(x-300)/300,...options});
  }
  function pluck(cell,animate=true,velocity) {
    if(!cell) return;
    stop();
    // The demo or keyboard can move a block between press and release.
    if(notes(take.frame).some(note=>note.block===cell.id))return flights.finish();
    highlightKey();
    const length=notes(take.frame).length;
    const at=Math.min(length,beats-1);
    const frame=run({run:take.frame.run,at,picks:[1],fields:{block:cell.id}});
    const last=notes(frame).at(-1);
    strike(last);
    const next=length===beats && !take.other?branch(frame):{...take,frame};
    change({...next,rewinding:false},animate,velocity);
    remember('Played '+keyName(last.pitch)+' on block '+cell.id);
  }
  function remove(i,animate) {
    stop();
    const current=take.frame;
    const removed=notes(current)[i];
    if(!removed)return;
    // For an interior beat replay the later decisions on the shortened run.
    const frame=run({run:current.run,at:i,choose:current.run.steps.slice(i+1)});
    strike(removed,{returning:true});
    change(branch(frame),animate);
    remember('Put '+keyName(removed.pitch)+' back');
  }
  function reset(animate=true) {
    stop();
    const chosen=notes(take.frame);
    if(!chosen.length)return false;
    chosen.slice().reverse().forEach((note,i)=>strike(note,{returning:true,delay:i*.047}));
    change(branch(initial),animate);
    remember('Put all blocks back');
    return true;
  }

  // Schedule the audio together on the audio clock. The visual playhead may
  // skip a frame without changing the rhythm, even on a slow device.
  function stop(save=true,cut=true) {
    if(!sequence)return;
    const {raf,cancel,demoing}=sequence;
    sequence=null;
    cancelAnimationFrame(raf);
    if(cut)for(const silence of cancel)silence();
    for(const slot of slots)slot.classList.remove('sounding');
    if(save && demoing && notes(take.frame).length)remember('Played the example tune');
    controls();
  }
  function perform() {
    const demoing=!notes(take.frame).length;
    const score=demoing?demo:take.frame;
    if(!score)return;
    const chosen=notes(score);
    const interval=340;
    const start=performance.now();
    const cancel=chosen.map((note,i)=>strike(note,{delay:i*interval/1000}));
    sequence={raf:0,demoing,cancel};
    controls();
    let last=-1;
    function advance(time) {
      if(!sequence)return;
      const beat=Math.min(chosen.length-1,Math.floor((time-start)/interval));
      if(beat>last) {
        if(demoing) {
          const frame=run({run:score.run,at:beat+1});
          change({...take,frame,rewinding:false});
        }
        slots[last]?.classList.remove('sounding');
        slots[beat].classList.add('sounding');
        last=beat;
      }
      if(time-start>=chosen.length*interval)stop(true,false);
      else sequence.raf=requestAnimationFrame(advance);
    }
    advance(start);
  }
  function inspect() {
    stop();
    const chosen=notes(take.frame);
    const help=el('p','sheet-description',
      'Pick blocks to make a tune. Tap a note to put it back. Rewind and play a new ending, then switch between takes to hear what changed.');
    const source=button('Read '+file,'action',()=>readFromSheet(sheet,file),icon('code'),'Read '+file);
    const toolbar=el('div','prompt-actions',source);
    const body=el('div','checkpoint-body',help,el('p','sheet-description',
      'Each block is a choice in a Shrapnel app. An agent can play the same notes from your saved run.'),toolbar);
    if(chosen.length) {
      const filename='melody.json';
      toolbar.prepend(button('Save melody','action primary',()=>{
        saveFile(filename,JSON.stringify(take.frame.run,null,2)+'\n','application/json');
      },icon('down'),'Save melody'));
      if(!LAB.wasm) {
        const link=new URL(location.pathname,location.origin);
        link.hash='music/'+chosen.map(n=>n.block).join('.');
        body.append(el('h3','','Share this melody'),copyField('melody link',link.href));
      }
      body.append(el('h3','','Replay with an agent'),
        copyField('melody command','shrapnel --app '+file+' play --agent --brief --from '+filename,true));
    }
    const sheet=showSheet('machine music-sheet','How the cube works',body);
  }
  function fromLink() {
    const hash=location.hash;
    if(!hash.startsWith('#music/') || hash.length>7+4*beats)return;
    const keys=hash.slice(7).split('.');
    if(keys.length>beats || keys.some(k=>!/^[1-9]\d{0,2}$/.test(k) || Number(k)>729) ||
        new Set(keys).size!==keys.length)return;
    let frame;
    try {
      frame=run({picks:keys.map(()=>1),submissions:keys.map(k=>({block:Number(k)}))});
    } catch {return}
    restore({...empty,frame});
    remember('Opened a shared melody');
  }
  function hidden() {
    return new Set([...notes(take.frame).map(n=>n.block),...flights.ids]);
  }
  function press(i,animate=false) {
    const preferred=phrase?.[i]?.args.block??Math.round(729*(i+1)/(beats+1));
    const skip=hidden();
    const order=sceneFrame.filter(c=>c.size>.5&&!skip.has(c.id))
      .sort((a,b)=>Math.abs(a.id-preferred)-Math.abs(b.id-preferred));
    // Prefer a surface block that the pointer could actually hit.
    const cell=order.find(c=>[-1,1].some(dx=>pickVoxel(sceneFrame,
      {x:c.x+dx*8,y:c.y+6},skip)?.id===c.id))??order[0];
    if(cell) {
      selected=(i+1)%beats;
      pluck(cell,animate);
    }
  }
  function key(e) {
    if(e.ctrlKey || e.metaKey || e.altKey)return;
    if(/^[1-9]$/.test(e.key) && Number(e.key)<=beats) {
      e.preventDefault();
      if(!e.repeat)press(Number(e.key)-1);
    } else if(e.key==='Backspace') {
      e.preventDefault();
      remove(notes(take.frame).length-1,false);
    } else if(e.key==='ArrowLeft' || e.key==='ArrowRight') {
      e.preventDefault();
      selected=(selected+(e.key==='ArrowLeft'?-1:1)+beats)%beats;
      highlightKey(selected);
      live.textContent='Key '+(selected+1)+'. Press Enter to play.';
    }
  }
  document.addEventListener('visibilitychange',()=>{if(document.hidden)stop()});
  render(initial);
  window.addEventListener('hashchange',fromLink);
  if(location.hash.startsWith('#music/'))queueMicrotask(fromLink);
  return {tray,hidden,key,restore,reset,
    setFrame(frame){
      sceneFrame=frame;
      for(const c of frame)positions.set(c.id,c);
    },
    pick(point,slop){return pickVoxel(sceneFrame,point,hidden(),slop)},
    hold(cell,dx,dy){if(!motion.matches)flights.hold(cell,dx,dy)},
    cancel(cell){flights.fly(cell,null,-1)},
    pluck,enter(){press(selected)},
    begin(){stop();highlightKey()},
    pause(){stop();flights.finish()}
  };
}
