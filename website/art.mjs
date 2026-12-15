// Regenerate the illustration with `node website/art.mjs`. Nothing runs in the browser.
import {writeFileSync} from 'node:fs';

let seed = 9809;
function random() {
  seed = (Math.imul(1664525, seed) + 1013904223) >>> 0;
  return seed / 2**32;
}
const svg = ['<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 560 520">','<defs>'];
const colors = [
  ['#ff9447','#ff6317','#cd380a'],
  ['#ff9a52','#ff681c','#d13c0c'],
  ['#ff9f57','#ff6b20','#da400f'],
  ['#ff9345','#ff5c13','#c9370a'],
  ['#ff8d40','#ff6419','#d03909'],
  ['#ffa05b','#ff7027','#da4010'],
];
for (const [i, [top, left, right]] of colors.entries()) {
  svg.push(`<g id="v${i}" stroke-width=".6" stroke-linejoin="round"><path fill="${top}" stroke="${top}" d="M0-24 21-12 0 0-21-12Z"/><path fill="${left}" stroke="${left}" d="M0 0-21-12v24L0 24Z"/><path fill="${right}" stroke="${right}" d="M0 0 21-12v24L0 24Z"/><path fill="none" stroke="#fff" stroke-opacity=".27" d="M-21-12 0 0l21-12M0 0v24"/></g>`);
}
svg.push('</defs>');
const voxels = new Map();
const last = 8;
for (let x = 0; x <= last; x++) for (let y = 0; y <= last; y++) for (let z = 0; z <= last; z++) {
  // The camera looks straight towards the front corner. Scatter only
  // the far upper-right corner, with smaller fragments further out.
  const d = last - x + y + last - z;
  const split = d + (random() - .5) * 3 < 6;
  if (split && random() < .30) continue;
  let u = 230 + (x - y) * 21;
  let v = 266 + (x + y - 2 * z) * 12;
  let size = 1;
  if (split) {
    const distance = (7 - d) * (.55 + .65 * random());
    u += distance * (12 + random() * 20);
    v -= distance * (5 + random() * 23);
    size = Math.max(.16, 1 - distance * .12) * (.6 + random() * .48);
  }
  if (v < 26 * size || u > 556 - 24 * size) continue;
  voxels.set(`${x},${y},${z}`, {x,y,z,u,v,size,split,shade:Math.floor(random() * colors.length)});
}
const solid = (x,y,z) => voxels.get(`${x},${y},${z}`)?.split === false;
const depth = p => p.x + p.y + p.z;
for (const p of Array.from(voxels.values()).sort((a,b) => depth(a) - depth(b))) {
  const {x,y,z,u,v,size,shade} = p;
  if (solid(x+1,y,z) && solid(x,y+1,z) && solid(x,y,z+1)) continue;
  const pos = `translate(${Math.round(u)} ${Math.round(v)})`;
  const scale = size === 1 ? '' : ` scale(${size.toFixed(2)})`;
  svg.push(`<use href="#v${shade}" transform="${pos}${scale}"/>`);
}
svg.push('</svg>');
writeFileSync(new URL('assets/shrapnel.svg', import.meta.url), svg.join('\n')+'\n');
