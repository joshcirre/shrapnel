function createAudio() {
  let context=null, on=false;
  const toggle=button('', 'icon-button',async()=>{
    try {
      context ??= new AudioContext();
      await context.resume();
      on=!on;
      update();
      if(on) tick(2);
      else await context.suspend();
    } catch {
      on=false; update();
      describe(toggle,'Audio is unavailable'); toggle.disabled=true;
    }
  });
  function update() {
    describe(toggle,on?'Mute sound effects':'Enable sound effects');
    toggle.replaceChildren(icon(on?'sound':'mute'));
  }
  function tick(note=1,delay=0) {
    if (!on || document.hidden) return;
    const time=context.currentTime+delay;
    const tone=context.createOscillator(),gain=context.createGain();
    tone.type='sine';
    tone.frequency.setValueAtTime(400*2**(note/6),time);
    tone.frequency.exponentialRampToValueAtTime(160,time+.07);
    gain.gain.setValueAtTime(.001,time);
    gain.gain.exponentialRampToValueAtTime(.07,time+.003);
    gain.gain.exponentialRampToValueAtTime(.0001,time+.082);
    tone.connect(gain).connect(context.destination);
    tone.start(time);tone.stop(time+.09);
  }
  update();
  return {toggle,tick};
}
