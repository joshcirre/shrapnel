function drawVoxel(ctx,points,colors) {
  for (let i=0;i<3;i++) {
    const face=faces[i];
    ctx.beginPath();
    for (const n of face) ctx.lineTo(...points[n]);
    ctx.closePath();
    ctx.strokeStyle=ctx.fillStyle=colors[i];
    ctx.lineWidth=.78;ctx.stroke();ctx.fill();
  }
  ctx.beginPath();
  for (const n of [1,0,3,0,5]) ctx.lineTo(...points[n]);
  ctx.strokeStyle='rgba(255,255,255,.36)';
  ctx.lineWidth=.73;ctx.stroke();
}

function mountFigure(transport,sound,section,spec,engine,history) {
  const {total}=transport;
  const poster=$('.image',section);
  const stack=poster.parentElement;
  const canvas=el('canvas');
  const label=el('span','fig-label','Drag to rewind');
  const operation=el('span','visually-hidden');
  const sculpture=button('', 'sculpture', e=>{
    if(e.detail>0 && didDrag)return;
    if(secret)showSymbol(false);
    else if(music) {
      if(e.detail===0)instrument.enter();
      else if(tapped)instrument.pluck(tapped);
      tapped=null;
    } else transport.toggle();
  },canvas,label,operation);
  const play=button('', 'icon-button play',()=>transport.toggle());
  const ruler=el('label','ruler');
  const needle=el('span','needle');
  const scale=el('span','scale',...Array.from({length:61},()=>el('i')),needle);
  const scrub=el('input');
  scrub.type='range';scrub.min='0';scrub.max=String(total);scrub.step='0.01';
  scrub.setAttribute('aria-label','Recording checkpoint');
  scrub.addEventListener('input',()=>transport.move(Number(scrub.value)));
  const number=el('b');
  const status=el('span','position',number,' / '+pad(total));
  ruler.append(scale,scrub);
  const controls=el('div','transport',play,ruler,status);
  const ctx=canvas.getContext('2d');
  if (!ctx) return {toggle(){},rewind(){}};
  const cells=makeVoxels();
  const fixed=corners(0,0);
  const names=LAB.replay?.steps.map(step=>step.name)??[];
  const modeSwitch=button('','music-mode',()=>mode(!music));
  let music=!!spec,instrument=null,lit=null,tapped=null;
  let position=total,reverse=0,secret=false,over=null,drawId=0,anim=0;
  let gesture=null,didDrag=false,lastStep=-1,lastMode='';
  function requestDraw() {
    if(!drawId) drawId=requestAnimationFrame(paint);
  }
  function paint() {
    drawId=0;
    if(!canvas.width) return;
    const [w,h]=frameSize;
    ctx.resetTransform();
    ctx.clearRect(0,0,canvas.width,canvas.height);
    const scaleX=canvas.width/w,scaleY=canvas.height/h;
    ctx.lineJoin='round';
    const active=music && !secret && !reverse;
    const hidden=active?instrument.hidden():null;
    const frame=scene(cells,music?1:position/total,reverse,over,hidden);
    if(active)instrument.setFrame(frame);
    for (const cell of frame) {
      if(hidden?.has(cell.id))continue;
      ctx.setTransform(scaleX*cell.size,0,0,scaleY*cell.size,scaleX*cell.x,scaleY*cell.y);
      const palette=active && cell.id===lit?['#ffdfa1','#ffac4f','#f3691f']:
        cell.inside?['#e9682c','#bc3906','#902800']:shades[cell.shade];
      drawVoxel(ctx,cell.split===0 && !reverse ? fixed : corners(cell.yaw,cell.pitch),palette);
    }
    sculpture.classList.add('has-frame');
  }
  function resize() {
    const rect=canvas.getBoundingClientRect();
    if(!rect.width) return;
    const ratio=clamp(window.devicePixelRatio,1.5,3);
    const width=Math.round(rect.width*ratio);
    if(canvas.width!==width) {
      canvas.width=width;canvas.height=Math.round(rect.height*ratio);
    }
    requestDraw();
  }
  function caption() {
    label.textContent=secret?'Reverse mode':music?'Pick a block':'Drag to rewind';
    if(secret)operation.textContent='Restore the cube';
    else if(music)operation.textContent='to play a note. Use arrow keys to choose a key, Enter to play, or Backspace to rewind.';
    else operation.textContent=play.title+' or drag to scrub';
  }
  function mode(enabled) {
    if(secret)showSymbol(false);
    music=enabled;
    leave();
    stack.classList.toggle('music-mode-on',music);
    controls.hidden=music;
    if(instrument) {
      instrument.tray.hidden=!music;
      if(!music)instrument.pause();
      const name=music?'Agent replay':'Play music';
      modeSwitch.replaceChildren(icon(music?'back':'note'),name);
      describe(modeSwitch,name);
    }
    caption();
    requestDraw();
  }
  function showSymbol(enabled) {
    const from=reverse, start=performance.now();
    secret=enabled;
    if(enabled)instrument?.pause();
    leave();
    cancelAnimationFrame(anim);
    caption();
    sound.tick(enabled?5:0);
    sound.tick(enabled?0:5,.082);
    function morph(now) {
      const t=motion.matches?1:clamp((now-start)/580,0,1);
      reverse=from+((enabled?1:0)-from)*t;
      if(t<1) anim=requestAnimationFrame(morph);
      requestDraw();
    }
    morph(start);
  }
  function leave() {
    if(over || lit!=null){over=null;lit=null;requestDraw()}
  }
  function point(e) {
    const r=canvas.getBoundingClientRect();
    return {x:frameSize[0]*(e.clientX-r.x)/r.width,y:frameSize[1]*(e.clientY-r.y)/r.height};
  }
  sculpture.addEventListener('pointerleave',leave);
  sculpture.addEventListener('pointerdown',e=>{
    if (!e.isPrimary || e.button!==0) return;
    didDrag=false;leave();
    const bounds=sculpture.getBoundingClientRect();
    const slop=(e.pointerType==='touch'?11:3)*frameSize[0]/bounds.width;
    tapped=music && !secret && !reverse?instrument.pick(point(e),slop):null;
    if(tapped)instrument.begin();
    gesture={id:e.pointerId,x:e.clientX,y:e.clientY,value:position,bounds,cell:tapped,
      lastX:e.clientX,lastY:e.clientY,lastTime:e.timeStamp};
    sculpture.setPointerCapture(e.pointerId);
  });
  sculpture.addEventListener('pointermove',e=>{
    if (!e.isPrimary) return;
    if(!gesture) {
      if(!secret && e.pointerType==='mouse' && !e.buttons) {
        if(music) {
          const id=instrument.pick(point(e),3)?.id;
          if(id!==lit){lit=id;requestDraw()}
        } else if(!motion.matches){over=point(e);requestDraw()}
      }
      return;
    }
    if(e.pointerId!==gesture.id) return;
    const dx=e.clientX-gesture.x, dy=e.clientY-gesture.y;
    if(music) {
      if(!gesture.cell || (!didDrag && Math.hypot(dx,dy)<(e.pointerType==='touch'?10:3)))return;
      if(!didDrag)instrument.pause();
      didDrag=true;
      const elapsed=Math.max(1,e.timeStamp-gesture.lastTime);
      gesture.velocity={x:clamp((e.clientX-gesture.lastX)/elapsed,-2,2),y:clamp((e.clientY-gesture.lastY)/elapsed,-2,2)};
      gesture.lastTime=e.timeStamp;
      gesture.lastX=e.clientX;
      gesture.lastY=e.clientY;
      instrument.hold(gesture.cell,dx,dy);
      return;
    }
    if (!didDrag && (Math.abs(dx)<(e.pointerType==='touch'?10:3) || Math.abs(dx)<Math.abs(dy))) return;
    didDrag=true;
    if(secret) showSymbol(false);
    transport.move(gesture.value+dx*1.55*total/gesture.bounds.width);
  });
  function release(e) {
    if(gesture?.id!==e.pointerId) return;
    if (didDrag && music && gesture.cell) {
      const {left,right,top,bottom}=stack.getBoundingClientRect();
      if(e.type==='pointerup' && e.clientX>=left && e.clientX<=right && e.clientY>=top && e.clientY<=bottom)
        instrument.pluck(gesture.cell,true,e.timeStamp-gesture.lastTime<60?gesture.velocity:undefined);
      else instrument.cancel(gesture.cell);
    } else if(didDrag && !music) transport.move(e.type==='pointercancel'?Math.round(gesture.value):transport.step,160);
    if(e.type!=='pointerup')tapped=null;
    gesture=null;
  }
  for(const type of ['pointerup','pointercancel','lostpointercapture']) sculpture.addEventListener(type,release);
  scrub.addEventListener('change',()=>transport.move(transport.step,145));
  for (const target of [scrub,play]) target.addEventListener('keydown',transport.key);
  sculpture.addEventListener('keydown',e=>{
    if(!secret)music?instrument.key(e):transport.key(e);
  });
  sculpture.prepend(poster);
  poster.alt='';
  if(spec) {
    stack.classList.add('cube-stage');
    const stage=el('div','music-figure',sculpture);
    if(LAB.replay)stage.append(modeSwitch);
    stack.append(stage,controls);
    instrument=mountInstrument({spec,engine,sound,history,stack,sculpture,canvas,requestDraw,
      activate:()=>mode(true)});
    workbench.music={restore:instrument.restore};
    mode(true);
  } else stack.append(sculpture,controls);
  const observer=new ResizeObserver(resize);
  observer.observe(sculpture);
  resize();
  transport.subscribe((time,step,playing)=>{
    if(!music && secret && time!==position) showSymbol(false);
    position=time;
    scrub.value=String(time);
    needle.style.left=(time/total*100)+'%';
    if(lastStep!==step) {
      number.textContent=pad(step);
      scrub.setAttribute('aria-valuetext',step+' of '+total+', '+names[step]);
      lastStep=step;
    }
    const mode=playing?'pause':time>=total-.001?'back':'play';
    if(lastMode!==mode){
      lastMode=mode;
      play.dataset.mode=mode;
      play.replaceChildren(icon(mode));
      const action={back:'Rewind recording',play:'Play recording',pause:'Pause recording'}[mode];
      describe(play,action);
      caption();
    }
    requestDraw();
  });
  return {
    toggle:()=>showSymbol(!secret),
    rewind(animate) {
      if(music && instrument.reset(animate))return;
      if(LAB.replay) {
        mode(false);
        transport.move(0,animate?740:0,true);
      }
    }
  };
}

function mountTimeline(transport,sound,{section,rewind,instrument},engine,history) {
  const container=currentSection(section);
  const figure=mountFigure(transport,sound,container,instrument,engine,history);
  const logo=$('.nav a:first-child:is([href="/"],[href="#step-0"])');
  if(logo) {
    logo.addEventListener('click',e=>{
      if (e.metaKey||e.ctrlKey||e.shiftKey||e.altKey) return;
      e.preventDefault();
      figure.toggle();
    });
    logo.title='Look inside the cube';
  }
  const heading=$('.title',container);
  if(rewind && heading?.textContent.endsWith(rewind)) {
    const reverseWord=button(rewind,'',e=>figure.rewind(!!e.detail),rewind);
    heading.replaceChildren(heading.textContent.slice(0,-rewind.length),reverseWord);
    reverseWord.title=instrument?'Rewind the cube':'Rewind the recording';
  }
  if(!LAB.replay)return;
  const link=$('a[href="#'+LAB.replay.section+'"]',container);
  link?.addEventListener('click',()=>transport.play());
}
