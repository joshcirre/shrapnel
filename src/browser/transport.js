function makeTransport(sound,total) {
  const listeners=[];
  let value=total, frame=0, playing=false,destination=null;
  function publish(v) {
    const next=clamp(v,0,total);
    if(Math.round(value)!==Math.round(next)) sound.tick(Math.min(9,Math.round(next)*2));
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
    const to=destination??(value>=total-.001 ? 0 : total);
    move(to,Math.abs(to-value)*720,true);
  }
  document.addEventListener('visibilitychange',()=>{ if (document.hidden && frame) pause() });
  motion.addEventListener('change',()=>{ if(motion.matches && frame)move(Math.round(value)) });
  return {
    total,
    get step(){return Math.round(value)},
    subscribe(listener){ listeners.push(listener); listener(value,Math.round(value),playing) },
    move,toggle,
    play(){ if(motion.matches) return move(total); move(0);move(total,Math.min(6000,Math.max(850,total*820)),true) },
    key(event) {
      const step=Math.round(value);
      const to={ArrowLeft:step-1,ArrowDown:step-1,ArrowRight:step+1,ArrowUp:step+1,
        Home:0,End:total,PageDown:0,PageUp:total}[event.key];
      if(typeof to==='number'){
        event.preventDefault();
        move(clamp(to,0,total));
      }
    }
  };
}
