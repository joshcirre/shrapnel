// Optional local-model adapter for any single-file replay example.
// Keep captures out of the public source tree until a human reviews them.
import {execFileSync} from 'node:child_process';
import {mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {join, resolve, basename} from 'node:path';
import assert from 'node:assert/strict';
import {binary, defaultModel, drive, root} from './local-model.mjs';

const [appArg,action,params]=process.argv.slice(2);
if(!appArg?.endsWith('.shr') || !action || !params) {
  throw new Error('Usage: node examples/record-workflow.mjs FILE.shr WORKFLOW JSON_ARGUMENTS');
}
const app=resolve(appArg);
const run=(...args)=>JSON.parse(execFileSync(binary,args,{cwd:root}));
const target=join(root,'target');
mkdirSync(target,{recursive:true});
const folder=mkdtempSync(join(target,'capture-'));
const db=join(folder,'local.sqlite');
const output=join(target,basename(app,'.shr')+'.run.json');
try {
  const {id}=run('--app',app,'--db',db,'call',action,params);
  await drive({db,id,model:defaultModel});
  const {verified,reused,run:trial}=run('--app',db,'replay',String(id));
  const {call,answers}=trial.entry;
  assert.ok(verified && reused===answers.length && reused>0);
  assert.equal(trial.wait.provider,'approval');
  assert.deepEqual(trial.entry.effects,[]);
  const result=JSON.stringify({call,answers,wait:trial.wait},null,2)+'\n';
  const scratch=join(folder,'recording.json');
  writeFileSync(scratch,result);
  run('--app',app,'playback',scratch);
  writeFileSync(output,result);
  console.log('Verified '+reused+' replies and stopped before approval. Saved '+output);
  const published=app.slice(0,-4)+'.run.json';
  try {
    assert.deepEqual(JSON.parse(result),JSON.parse(readFileSync(published,'utf8')));
    console.log('Matches the existing recording.');
  } catch(error) {
    if(error.code!=='ENOENT' && error.code!=='ERR_ASSERTION') throw error;
    console.log('Review the new recording before publishing it.');
  }
} finally {
  rmSync(folder,{recursive:true,force:true});
}
