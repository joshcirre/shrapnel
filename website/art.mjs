// Node generates the static fallback, including for readers without scripts.
import {writeFileSync} from 'node:fs';
import {corners,faces,frameSize,makeVoxels,scene,shades} from './lab/geometry.mjs';

const number=n=>Number(n.toFixed(2));
const svg=['<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 '+frameSize.join(' ')+'">','<defs>'];
function cube(points,n) {
  const poly=index=>index.map(i=>points[i].map(number).join(',')).join(' ');
  return '<g stroke-width=".75" stroke-linejoin="round">'+
    faces.map((indexes,i)=>'<polygon points="'+poly(indexes)+'" fill="'+shades[n][i]+'" stroke="'+shades[n][i]+'"/>').join('')+
    '<polyline fill="none" stroke="white" stroke-opacity=".36" points="'+poly([1,0,3,0,5])+'"/></g>';
}
shades.forEach((_,i)=>svg.push('<g id="shade'+i+'">'+cube(corners(0,0),i)+'</g>'));
svg.push('</defs>');
for (const v of scene(makeVoxels(),3)) {
  const dx=number(v.x), dy=number(v.y);
  if (v.split===0) svg.push('<use href="#shade'+v.shade+'" x="'+dx+'" y="'+dy+'"/>');
  else svg.push('<g transform="translate('+dx+' '+dy+') scale('+number(v.size)+')">'+
    cube(corners(v.yaw,v.pitch),v.shade)+'</g>');
}
svg.push('</svg>');
writeFileSync(new URL('assets/shrapnel.svg',import.meta.url),svg.join('\n')+'\n');
