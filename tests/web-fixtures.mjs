// Build from the programs under test. Each Node process owns its output so
// parallel test suites and local development builds never overwrite each other.
import {execFileSync} from 'node:child_process';
import {mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {root} from './host.mjs';

let directory;
function build(name,...args) {
  if (!directory) {
    directory=mkdtempSync(join(tmpdir(),'shrapnel-web-'));
    process.once('exit',()=>rmSync(directory,{recursive:true,force:true}));
  }
  const out=join(directory,name);
  execFileSync(join(root,'frag'),[...args,'--out',out],{cwd:root});
  return out;
}

let player;
export function playerFile() {
  return player ??= process.env.PLAYER || build('player.html',
    '--app','tests/fixtures/fire-drill/checkout.shr','pack','--title','Fire Drill',
    '--with','tests/fixtures/fire-drill/handoff.shr','--with','tests/fixtures/fire-drill/impact.shr');
}

let recovery;
export function recoverySite() {
  return recovery ??= build('recovery',
    '--app','tests/fixtures/recovery.shr','site',
    '--checkpoint','examples/on-call/review.shrun','--checks','examples/on-call');
}
