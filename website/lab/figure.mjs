function makeTransport(sound) {
  const listeners=[];
  let value=3, frame=0, playing=false,destination=null;
  function publish(v) {
    const next=clamp(v,0,3);
    if(Math.round(value)!==Math.round(next)) sound.tick(Math.round(next)*2);
    value=next;
    for(const listener of listeners) listener(value,Math.round(value),playing);
  }
  function cancel() {cancelAnimationFrame(frame);frame=0;playing=false}
  function move(to,ms=0,play=false) {
    cancel();
    destination=null;
    const from=value;
    if (!ms || motion.matches || from===to) return publish(to);
    const start=performance.now();
    playing=play;
    if(play) destination=to;
    function update(now) {
      const t=clamp((now-start)/ms,0,1);
      const f=play?t:1-(1-t)**3;
      if(t<1) frame=requestAnimationFrame(update);
      else {cancel();destination=null}
      publish(from+(to-from)*f);
    }
    update(start);
  }
  // Keep the precise frame and original direction when pausing a rewind.
  function pause() {cancel();publish(value)}
  function toggle() {
    if (playing) return pause();
    const to=destination??(value>=2.999 ? 0 : 3);
    move(to,Math.abs(to-value)*720,true);
  }
  document.addEventListener('visibilitychange',()=>{ if (document.hidden && frame) pause() });
  motion.addEventListener('change',()=>{ if(motion.matches && frame)move(Math.round(value)) });
  return {
    get step(){return Math.round(value)},
    subscribe(listener){ listeners.push(listener); listener(value,Math.round(value),playing) },
    move,toggle,
    play(){ if(motion.matches) return move(3); move(0);move(3,2450,true) },
    key(event) {
      const step=Math.round(value);
      const to={ArrowLeft:step-1,ArrowDown:step-1,ArrowRight:step+1,ArrowUp:step+1,
        Home:0,End:3,PageDown:0,PageUp:3}[event.key];
      if(typeof to==='number'){
        event.preventDefault();
        move(clamp(to,0,3));
      }
    }
  };
}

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

function mountFigure(transport,sound) {
  const poster=$('#intro .image');
  const stack=poster.parentElement;
  const canvas=el('canvas');
  const label=el('span','fig-label','Drag to rewind');
  const operation=el('span','visually-hidden');
  const sculpture=button('', 'sculpture', e=>{
    if (e.detail>0 && didDrag) return;
    if (secret) showSymbol(false);
    else transport.toggle();
  },canvas,label,operation);
  const play=button('', 'icon-button play',()=>transport.toggle());
  const ruler=el('label','ruler');
  const needle=el('span','needle');
  const scale=el('span','scale',...Array.from({length:61},()=>el('i')),needle);
  const scrub=el('input');
  scrub.type='range';scrub.min='0';scrub.max='3';scrub.step='0.01';
  scrub.setAttribute('aria-label','Recording checkpoint');
  scrub.addEventListener('input',()=>transport.move(Number(scrub.value)));
  const number=el('b');
  const status=el('span','position',number,' / 03');
  ruler.append(scale,scrub);
  const controls=el('div','transport',play,ruler,status);
  const ctx=canvas.getContext('2d');
  if (!ctx) return ()=>{};
  const cells=makeVoxels();
  const fixed=corners(0,0);
  const names=['Incident opened','Trace read','Release found','Draft ready'];
  let position=3,reverse=0,secret=false,over=null,drawId=0,anim=0;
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
    for (const cell of scene(cells,position,reverse,over)) {
      ctx.setTransform(scaleX*cell.size,0,0,scaleY*cell.size,scaleX*cell.x,scaleY*cell.y);
      drawVoxel(ctx,cell.split===0 && !reverse ? fixed : corners(cell.yaw,cell.pitch),shades[cell.shade]);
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
  function showSymbol(enabled) {
    const from=reverse, start=performance.now();
    secret=enabled;
    over=null;
    cancelAnimationFrame(anim);
    label.textContent=enabled?'Reverse mode':'Drag to rewind';
    operation.textContent=enabled?'Restore the cube':'Scrub the run or click to play it back';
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
  function leave() { if(over){over=null;requestDraw()} }
  sculpture.addEventListener('pointerleave',leave);
  sculpture.addEventListener('pointerdown',e=>{
    if (!e.isPrimary || e.button!==0) return;
    didDrag=false;leave();
    gesture={id:e.pointerId,x:e.clientX,y:e.clientY,value:position,bounds:sculpture.getBoundingClientRect()};
    sculpture.setPointerCapture(e.pointerId);
  });
  sculpture.addEventListener('pointermove',e=>{
    if (!e.isPrimary) return;
    if(!gesture) {
      if(!motion.matches && !secret && e.pointerType==='mouse' && !e.buttons) {
        const r=canvas.getBoundingClientRect();
        over={x:frameSize[0]*(e.clientX-r.x)/r.width,y:frameSize[1]*(e.clientY-r.y)/r.height};
        requestDraw();
      }
      return;
    }
    if(e.pointerId!==gesture.id) return;
    const dx=e.clientX-gesture.x, dy=e.clientY-gesture.y;
    if (!didDrag && (Math.abs(dx)<(e.pointerType==='touch'?10:3) || Math.abs(dx)<Math.abs(dy))) return;
    didDrag=true;
    if(secret) showSymbol(false);
    transport.move(gesture.value+dx*4.65/gesture.bounds.width);
  });
  function release(e) {
    if(gesture?.id!==e.pointerId) return;
    if (didDrag) transport.move(e.type==='pointercancel'?Math.round(gesture.value):transport.step,160);
    gesture=null;
  }
  for(const type of ['pointerup','pointercancel','lostpointercapture']) sculpture.addEventListener(type,release);
  scrub.addEventListener('change',()=>transport.move(transport.step,145));
  for (const target of [sculpture,scrub,play]) target.addEventListener('keydown',transport.key);
  sculpture.prepend(poster);
  poster.alt='';
  stack.append(sculpture,controls);
  const observer=new ResizeObserver(resize);
  observer.observe(sculpture);
  resize();
  transport.subscribe((time,step,playing)=>{
    if(secret && time!==position) showSymbol(false);
    position=time;
    scrub.value=String(time);
    needle.style.left=(time/3*100)+'%';
    if(lastStep!==step) {
      number.textContent=pad(step);
      scrub.setAttribute('aria-valuetext',step+' of 3, '+names[step]);
      lastStep=step;
    }
    const mode=playing?'pause':time>=2.999?'back':'play';
    if(lastMode!==mode){
      lastMode=mode;
      play.dataset.mode=mode;
      play.replaceChildren(icon(mode));
      const action={back:'Rewind recording',play:'Play recording',pause:'Pause recording'}[mode];
      describe(play,action);
      operation.textContent=action+' or drag to scrub';
    }
    requestDraw();
  });
  return ()=>showSymbol(!secret);
}
