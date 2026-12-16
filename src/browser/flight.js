// A block can be in the scene, under the pointer, in flight or in a score
// slot. Draw it exactly once, including when a new gesture reverses a flight.
function makeFlights(stack,canvas,slots,requestDraw) {
  const layer=el('canvas','flight-layer');
  layer.setAttribute('aria-hidden','true');
  stack.append(layer);
  const ctx=layer.getContext('2d');
  const moving=new Map();
  let raf=0, ratio=1;
  function point(cell) {
    const outer=stack.getBoundingClientRect(),rect=canvas.getBoundingClientRect();
    return {x:rect.left-outer.left+cell.x*rect.width/frameSize[0],
      y:rect.top-outer.top+cell.y*rect.height/frameSize[1],
      size:cell.size*rect.width/frameSize[0],yaw:cell.yaw,pitch:cell.pitch};
  }
  function target(i) {
    const r=$('canvas',slots[i]).getBoundingClientRect(),outer=stack.getBoundingClientRect();
    return {x:r.left-outer.left+r.width/2,y:r.top-outer.top+r.height/2,
      size:r.width/52,yaw:0,pitch:0};
  }
  function queue() {if(!raf)raf=requestAnimationFrame(draw)}
  function flags() {
    for(const slot of slots) slot.classList.toggle('flying',moving.has(Number(slot.dataset.block)));
    requestDraw();
  }
  function draw(now) {
    raf=0;
    ctx.resetTransform();
    ctx.clearRect(0,0,layer.width,layer.height);
    ctx.lineJoin='round';
    for(const [id,flight] of moving) {
      const {from,to,start,shade,velocity}=flight;
      if(to) {
        const t=clamp((now-start)/340,0,1);
        if(t===1) {
          moving.delete(id);
          flags();
          continue;
        }
        // Damped approach with the drag's release velocity as its initial
        // tangent. Start a reversal at the last painted position.
        const w=t*7,decay=Math.exp(-w);
        const f=1-(1+w)*decay;
        const arc=4*f*(1-f);
        const lerp=k=>from[k]+(to[k]-from[k])*f;
        const carry=t*340*decay;
        flight.last={x:lerp('x')+carry*velocity.x,
          y:lerp('y')+carry*velocity.y-arc*Math.min(58,Math.abs(to.y-from.y)*.26),
          size:lerp('size')+arc*.105,yaw:lerp('yaw')+Math.sign(to.x-from.x)*arc*.49,
          pitch:lerp('pitch')+arc*.24};
        queue();
      }
      const {x,y,size,yaw,pitch}=flight.last;
      ctx.setTransform(size*ratio,0,0,size*ratio,x*ratio,y*ratio);
      drawVoxel(ctx,corners(yaw,pitch),shades[shade]);
    }
  }
  function hold(cell,dx,dy) {
    const previous=moving.get(cell.id);
    const origin=previous?.origin??point(cell);
    const {x,y,size,yaw,pitch}=origin;
    const last={x:x+dx,y:y+dy,size:size*1.08,yaw,pitch};
    moving.set(cell.id,{origin,last,shade:cell.shade});
    // Only the first lift changes which blocks the static cube contains.
    if(!previous)flags();
    queue();
  }
  // Read the old slot while it still contains a visible miniature. An empty
  // slot hides its canvas and would report a rectangle at the page origin.
  function departure(cell,index) {
    if(!cell)return;
    return moving.get(cell.id)?.last??(index<0?point(cell):target(index));
  }
  function fly(cell,from,newIndex,velocity={x:0,y:0}) {
    if(!cell || !ctx || motion.matches) return;
    from??=departure(cell,-1);
    const to=newIndex<0?point(cell):target(newIndex);
    moving.set(cell.id,{from,to,last:from,velocity,start:performance.now(),shade:cell.shade});
    flags();queue();
  }
  function finish() {
    if(!moving.size) return;
    moving.clear();
    cancelAnimationFrame(raf);
    raf=0;
    ctx?.resetTransform();
    ctx?.clearRect(0,0,layer.width,layer.height);
    flags();
  }
  function resize() {
    finish();
    const {width,height}=stack.getBoundingClientRect();
    ratio=clamp(devicePixelRatio,1,3);
    layer.width=Math.round(width*ratio);
    layer.height=Math.round(height*ratio);
  }
  new ResizeObserver(resize).observe(stack);
  motion.addEventListener('change',finish);
  document.addEventListener('visibilitychange',finish);
  resize();
  return {fly,hold,departure,finish,get ids(){return moving.keys()}};
}
