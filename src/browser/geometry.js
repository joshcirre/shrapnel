// Orthographic camera looking down the (1,1,1) diagonal. The poster and
// the scrubber share their geometry, palette and seeded trajectories.
export const frameSize = [600, 488];
export const shades = [
  ['#ff9954','#ff6517','#cf3b07'], ['#ffa158','#ff6d1a','#d9410b'],
  ['#ff9145','#ff6010','#cb3605'], ['#ff9b51','#ff6614','#d73d06'],
  ['#ff964d','#ff6317','#d53a05'], ['#ff9e55','#ff691a','#d23a05']
];
const bounded = n => Math.min(1,Math.max(0,n));
const smoothStep = n => n*n*(3-2*n);

export function makeVoxels() {
  let seed = 8275;
  function random() {
    seed = (Math.imul(seed,1664525)+1013904223) >>> 0;
    return seed / 4294967296;
  }
  const cells = [];
  for (let x=0; x<9; x++) for (let y=0; y<9; y++) for (let z=0; z<9; z++) {
    const u = (x-y)*21.6;
    const v = (x+y-2*z)*12.47;
    const distance = 8-x + y + 8-z;
    const cut = distance + (random()-.5)*3.4;
    const edge = x===8 || y===8 || z===8;
    const rx = random();
    const rise = (random()*.93-.12)*(v+215);
    const reach = .08+.9*random()**1.25;
    cells.push({
      x,y,z,u,v,cut,edge,
      depth:x+y+z, shade:Math.floor(random()*shades.length),
      vx:reach*(331-u), vy:-rise,
      vz:(random()-.45)*5,
      spin:(random()-.5)*.73, tumble:(random()-.5)*.7,
      size:.15+rx*.70*(1-reach*.8), delay:random()*.27, order:random(),
      drift:(random()-.5)*47
    });
  }
  // Two solid pixel arrows hide inside the cube. Use exterior blocks
  // so the silhouette remains continuous when the rest comes apart.
  const skin = cells.filter(c=>c.edge).sort((a,b)=>a.order-b.order);
  let i = 0;
  for (const origin of [92,310]) for (let x=0; x<8; x++) for(let y=-x; y<=x; y++) {
    skin[i++].target = [origin+x*28.5,245+y*21.5];
  }
  // Fixed keys, independent of the camera, the depth sort and the playhead.
  // Higher blocks sound higher, with a slight rise from left to right.
  const rank=c=>c.u*.24-c.v;
  cells.slice().sort((a,b)=>rank(a)-rank(b)||a.depth-b.depth)
    .forEach((cell,index)=>{cell.id=index+1});
  return cells;
}

// t runs from zero at the seed to one at the last checkpoint.
// Coordinates depend only on the playhead. Rewinding retraces every path.
export function scene(cells,t,reverse=0,pointer=null,removed=null) {
  const visible = [];
  const amount = bounded(t);
  // When you lift a block, reveal the three faces just behind it.
  // Preserve the original geometry and depth order of every other block.
  const exposed=new Set();
  if(removed?.size) cells.forEach((c,i)=>{
    if(!removed.has(c.id)) return;
    if(c.x) exposed.add(cells[i-81]);
    if(c.y) exposed.add(cells[i-9]);
    if(c.z) exposed.add(cells[i-1]);
  });
  for (const c of cells) {
    const inside=exposed.has(c) && !c.edge;
    if (!inside && !c.edge && c.cut>9) continue;
    const split = amount === 0 ? 0 :
      smoothStep(bounded((amount*7.0-c.cut)/4.25))*smoothStep(bounded(amount*4));
    if (!inside && !c.edge && split===0 && c.cut>amount*7+2.3) continue;
    let x=300-46*amount+c.u+split*(c.vx-46*(1-amount));
    let y=245+c.v+split*c.vy-45*split*(1-split);
    let size=1-(1-c.size)*split;
    let yaw=c.spin*split, pitch=c.tumble*split;
    if (pointer && split>0) {
      const dx=x-pointer.x, dy=y-pointer.y;
      const d=Math.hypot(dx,dy);
      const force=split*bounded(1-d/95)**2;
      x+=force*dx*1.35;
      y+=force*dy*1.35;
      yaw+=.25*force;
    }
    if (reverse>0) {
      const f=smoothStep(bounded((reverse-c.delay)/.73));
      const arc=4*f*(1-f);
      x+=arc*c.drift;
      y-=arc*(8+c.delay*220);
      if (c.target) {
        x+=(c.target[0]-x)*f;
        y+=(c.target[1]-y)*f;
        size+=(.67-size)*f;
        yaw=yaw*(1-f)+c.spin*arc;
        pitch=pitch*(1-f)+c.tumble*arc;
      } else {
        x+=f*(x-300)*.85;
        y+=f*(y-245)*.75;
        size*=1-f;
      }
    }
    if (size>.014) visible.push({id:c.id,inside,x,y,size,yaw,pitch,shade:c.shade,
      depth:(c.depth+split*c.vz)*(1-reverse)+(y/18)*reverse,split});
  }
  return visible.sort((a,b)=>a.depth-b.depth);
}

export const faces = [[0,1,2,3],[0,1,6,5],[0,3,4,5]];
export function corners(yaw,pitch) {
  const cos=Math.cos(yaw),sin=Math.sin(yaw),cp=Math.cos(pitch),sp=Math.sin(pitch);
  // Project each rotated axis onto the image plane.
  const X=[21.6*(cos-sin),12.47*(cos+sin)];
  const Y=[-21.6*(sin+cos)*cp,12.47*((cos-sin)*cp-2*sp)];
  const Z=[21.6*(sin+cos)*sp,-12.47*((cos-sin)*sp+2*cp)];
  return [[1,1,1],[-1,1,1],[-1,-1,1],[1,-1,1],[1,-1,-1],[1,1,-1],[-1,1,-1]]
    .map(([a,b,c]) => [0,1].map(i=>(a*X[i]+b*Y[i]+c*Z[i])/2));
}

// Use the same painter order and projected faces as the canvas. Near misses
// only count when no solid face was hit, useful for tiny, detached blocks.
export function pickVoxel(frame,{x,y},hidden,slop=0) {
  let nearest=null, gap=slop;
  for(let i=frame.length-1;i>=0;i--) {
    const c=frame[i];
    if(hidden.has(c.id)) continue;
    const dx=x-c.x,dy=y-c.y;
    const radius=29*c.size;
    if(Math.abs(dx)>radius+gap || Math.abs(dy)>radius+gap) continue;
    const u=dx/c.size,v=dy/c.size;
    const points=corners(c.yaw,c.pitch);
    for(const face of faces) {
      let pos=false,neg=false;
      for(let j=0;j<4;j++) {
        const [a,b]=points[face[j]], [p,q]=points[face[(j+1)%4]];
        const d=(p-a)*(v-b)-(q-b)*(u-a);
        if(d<-.001) neg=true;
        if(d>.001) pos=true;
      }
      if(!pos || !neg) return c;
    }
    const distance=Math.hypot(dx,dy)-18*c.size;
    if(distance<gap) {nearest=c;gap=distance}
  }
  return nearest;
}
