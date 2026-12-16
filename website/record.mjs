// Optional provenance check. Re-run the public incident with a local model,
// and keep the result out of the application and Pages build directories.
import {execFileSync} from 'node:child_process';
import {mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {join} from 'node:path';
import assert from 'node:assert/strict';
import {binary, defaultModel, drive, root} from '../examples/local-model.mjs';

const run = (...args) => JSON.parse(execFileSync(binary,args,{cwd:root}));
const target = join(root,'target');
mkdirSync(target,{recursive:true});
const folder = mkdtempSync(join(target,'incident-'));
const db = join(folder,'local.sqlite');
const app = 'website/incident.shr';
const output = join(target,'incident.run.json');
try {
  const {id} = run('--app',app,'--db',db,'call','investigate','{"id":42}');
  await drive({db,id,model:defaultModel});
  const {verified,reused,run:trial} = run('--app',db,'replay',String(id));
  assert.ok(verified && reused===3);
  assert.equal(trial.wait.provider,'approval');
  assert.deepEqual(trial.entry.effects,[]);
  const {call,answers}=trial.entry;
  const result=JSON.stringify({call,answers,wait:trial.wait},null,2)+'\n';
  writeFileSync(output,result);
  run('--app',app,'playback',output);
  console.log('Verified three replies and stopped before approval. Saved target/incident.run.json');
  const matches = result===readFileSync(join(root,'website','incident.run.json'),'utf8');
  console.log(matches ? 'The new recording matches the published sample.' :
    'The new recording differs. Review it before replacing the published sample.');
} finally {
  rmSync(folder,{recursive:true,force:true});
}
