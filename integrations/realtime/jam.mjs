// node jam.mjs — load an installed program once, accept two simultaneous
// notes, then change just the second note without mutating the first take.
import {readFileSync} from 'node:fs';
import {timeline} from './engine.mjs';

const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8');
export const app = {
  source: read('jam.shr'),
  seed: read('jam.seed.json'),
  settings: {action: 'hit', players: 2, duration_ms: 5000, min_gap_ms: 125},
};
export const module = new WebAssembly.Module(
  readFileSync(
    process.env.SHR_REALTIME_WASM ||
      new URL('../../target/realtime/wasm32-unknown-unknown/web/shrapnel.wasm', import.meta.url)
  )
);

export function play() {
  const room = timeline(module, app);
  room.append({player: 1, ms: 250, fields: {note: 4}});
  room.append({player: 2, ms: 250, fields: {note: 3}});
  const branch = room.fork({player: 2, from: 250, until: 251, replacements: [{ms: 250, fields: {note: 7}}]});
  return {original: room.exportRun(), changed: branch.run};
}

if (import.meta.main) console.log(JSON.stringify(play(), null, 2));
