function createAudio() {
  // Only a deliberate play or unmute gesture opens the audio device.
  // Muting disconnects the bus immediately, including all scheduled notes.
  let context=null,bus=null,on=!!LAB.timeline?.instrument;
  const voices=new Set();
  function update() {
    describe(toggle,on?'Mute sound effects':'Enable sound effects');
    toggle.replaceChildren(icon(on?'sound':'mute'));
  }
  function close() {
    bus?.disconnect();
    context?.close().catch(()=>{});
    bus=context=null;
    voices.clear();
  }
  function unavailable() {
    close();
    on=false;
    update();
    describe(toggle,'Audio is unavailable');
    toggle.disabled=true;
  }
  function wake() {
    if(!on || document.hidden) return false;
    try {
      if(!context) {
        context=new AudioContext({latencyHint:'interactive'});
        bus=context.createGain();
        bus.gain.value=.75;
        bus.connect(context.destination);
      }
      if(context.state!=='running') {
        const device=context;
        context.resume().catch(()=>{if(context===device)unavailable()});
      }
      return true;
    } catch {
      unavailable();
      return false;
    }
  }
  const toggle=button('','icon-button',()=>{
    on=!on;
    update();
    if(!on) close();
    else if(wake()) tick(2);
  });
  function tick(note=1,delay=0) {
    if(!context || !on || document.hidden) return;
    const time=context.currentTime+delay;
    const tone=context.createOscillator(),gain=context.createGain();
    tone.type='sine';
    tone.frequency.setValueAtTime(400*2**(note/6),time);
    tone.frequency.exponentialRampToValueAtTime(160,time+.07);
    gain.gain.setValueAtTime(.001,time);
    gain.gain.exponentialRampToValueAtTime(.07,time+.003);
    gain.gain.exponentialRampToValueAtTime(.0001,time+.082);
    tone.connect(gain).connect(bus);
    tone.start(time);tone.stop(time+.09);
  }
  // The application chooses pitches. Three decaying partials give a rounded
  // mallet attack, a warm body and a short, slightly inharmonic chime.
  function note(pitch,{pan=0,delay=0,returning=false}={}) {
    if(!wake()) return ()=>{};
    const device=context;
    const start=device.currentTime+delay;
    const frequency=440*2**((pitch-69)/12);
    const output=device.createGain();
    const placement=device.createStereoPanner?.();
    if(placement) {
      placement.pan.value=clamp(pan,-1,1)*.46;
      output.connect(placement).connect(bus);
    } else output.connect(bus);
    const volume=returning ? .55 : 1;
    const life=returning ? .55 : 1.05;
    const tones=[];
    const stop=()=>{
      if(!voices.delete(stop) || device.state==='closed') return;
      const now=device.currentTime;
      output.gain.setTargetAtTime(0,now,.006);
      for(const tone of tones)tone.stop(now+.04);
    };
    if(voices.size>=16) voices.values().next().value();
    voices.add(stop);
    for(const [multiple,level,duration] of [[1,.205,life],[2.005,.061,.31],[3.96,.028,.136]]) {
      const tone=device.createOscillator(),envelope=device.createGain();
      tone.frequency.value=frequency*multiple;
      envelope.gain.setValueAtTime(0,start);
      envelope.gain.linearRampToValueAtTime(level*volume,start+.006);
      envelope.gain.exponentialRampToValueAtTime(.00005,start+duration);
      tone.connect(envelope).connect(output);
      tones.push(tone);
      tone.start(start);
      tone.stop(start+duration+.01);
    }
    tones[0].onended=()=>{voices.delete(stop);output.disconnect();placement?.disconnect()};
    return stop;
  }
  document.addEventListener('visibilitychange',()=>{
    if(document.hidden) for(const stop of voices)stop();
  });
  update();
  return {toggle,tick,note};
}
