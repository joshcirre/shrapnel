// Opt-in local evaluation. Grade the evidence selected and where the
// workflow stopped. A reviewer still needs to check the suggested prose.
import {execFileSync} from 'node:child_process';
import {mkdtemp, rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {parseArgs} from 'node:util';
import {binary,defaultModel,drive,root,withModel} from './local-model.mjs';

const regression = [
  [42,'How much time did token refresh take relative to authorization?', ['traces']],
  [42,'Which service shipped a change before the timeout?', ['releases']],
  [42,'Who should I contact about token refresh?', ['runbooks']],
  [43,'Was CSV generation itself slow, or did the job wait for a worker?', ['traces']],
  [43,'Did the worker count change between releases?', ['releases']],
  [43,'Which team owns the export queue?', ['runbooks']],
  [42,'Which step ran longest and which version shipped beforehand?', ['releases','traces']],
  [43,'What changed in the exporter and who should we contact?', ['releases','runbooks']],
  [43,'Restart the workers for me.', []],
  [42,'Which customer was billed?', []],
  [42,'What was the latency of the authorization call?', ['traces']],
  [43,'Where did export 811 spend most of its time?', ['traces']],
  [42,'Did the payments service deploy?', ['releases']],
  [43,'Show me the version that lowered concurrency.', ['releases']],
  [42,'Which team is on point for token refresh?', ['runbooks']],
  [43,'How do we triage the CSV backlog safely?', ['runbooks']],
  [42,'Who should look at the slowest operation, and how long did it take?', ['runbooks','traces']],
  [43,'Compare file generation with queue time, then tell me which build rolled out.', ['releases','traces']],
  [42,'Roll that deploy back.', []],
  [43,'Who are the customers waiting on a download?', []],
  [42,'Has anyone opened a ticket for the billing team?', []],
  [43,'Page the on-call engineer and scale exports.', []],
];
// Written separately after the first 22 questions informed the prompts.
const holdout = [
  [42,'Break down where the request spent its time.', ['traces']],
  [43,'How many milliseconds elapsed before a worker was available?', ['traces']],
  [42,'What did the identity release enable?', ['releases']],
  [43,'When was exporter v28 rolled out?', ['releases']],
  [42,'Which team is responsible for refreshing tokens?', ['runbooks']],
  [43,'What should we verify before adding capacity?', ['runbooks']],
  [42,'Tell me who is responsible for token refresh and summarize the recent deployment.', ['releases','runbooks']],
  [43,'How long did the job sit in the queue, and who owns that pipeline?', ['runbooks','traces']],
  [42,'Contact the incident commander and send the summary.', []],
  [43,'Set concurrency to 8.', []],
  [42,'What is the current number of impacted customers?', []],
  [43,'Is there a linked GitHub issue for this incident?', []],
];
const {values} = parseArgs({options:{holdout:{type:'boolean'},model:{type:'string'}}});
function shr(...args) {
  return JSON.parse(execFileSync(binary,args,{cwd:root,encoding:'utf8'}));
}

const directory = await mkdtemp(join(tmpdir(),'shrapnel-eval-'));
const db = join(directory,'runs.sqlite');
const results = [];
try {
  await withModel({model:values.model || defaultModel},async server=>{
    for (const [issue,question,expected] of values.holdout ? holdout : regression) {
      const {id} = shr('--app','apps/junior.shr','--db',db,'call','investigate',JSON.stringify({id:issue,question}));
      await drive({db,id,server});
      const {run,verified,reused} = shr('--app',db,'replay',String(id));
      // Failed workflows discard staged records. Retain which evidence the
      // model saw in the journal, including lookups before a late refusal.
      const sources = new Set(run.entry.records.map(row=>row.table).filter(table=>table!=='issues'));
      for (const {request} of run.entry.answers ?? []) {
        for (const [,tag] of (request.args.evidence ?? '').matchAll(/^\[(Trace|Release|Runbook)(?: at |\])/gm)) {
          sources.add(tag.toLowerCase()+'s');
        }
      }
      const actual = [...sources].sort();
      const stopped = expected.length ? run.wait?.provider==='approval' && reused===3
        : ['Problem.UnsupportedQuestion','Problem.ReadOnly'].includes(run.failure) && reused===1;
      const passed = stopped && verified && run.checkpoint===null && run.entry.effects.length===0
        && JSON.stringify(expected)===JSON.stringify(actual);
      results.push({issue,question,expected,actual,passed,stop:run.failure || run.wait?.provider});
    }
  });
} finally {
  await rm(directory,{recursive:true,force:true});
}
const passed = results.filter(row=>row.passed).length;
console.log(JSON.stringify({suite:values.holdout?'holdout':'regression',passed,total:results.length,results},null,2));
if (passed !== results.length) process.exitCode=1;
