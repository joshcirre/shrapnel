import {parseArgs} from 'node:util';
import {existsSync, mkdirSync, mkdtempSync, rmSync} from 'node:fs';
import {join, resolve} from 'node:path';
import {tmpdir} from 'node:os';

const usage = [
  './junior incident [--out NEW_DIR] [--live] [--json]',
  './junior incident --capture --out NEW_DIR',
  './junior incident --open DIR --expect-digest SHA256 [--out NEW_DIR]',
  '',
  'A simulated checkout and the real Sentry SDK with an in-memory transport.',
  'Default runs reuse verified local model replies and execute the tests again.',
  '--live uses the local Qwen model. Select another GGUF with --model FILE.',
  '--capture stops after saving the checkout and the local event.',
  '--open requires a separate trusted digest of case.json.',
  'No approval, network payment, production event or hosted inference.',
].join('\n');

const money = cents => '$' + (cents/100).toFixed(2);

function print(result) {
  console.log('Local Sentry event  ' + result.eventId);
  if (result.status === 'awaiting_review') {
    const {original,candidate,rounds} = result;
    console.log('Order #' + original.id + '  ' + money(original.cents) + ' already paid. The reply never reached checkout.\n');
    console.log('Original retry      ' + money(original.chargeCents) + ' extra');
    console.log('With Junior’s edit  ' + money(candidate.chargeCents) + ' extra\n');
    for (const round of rounds) {
      if (round.failure) console.log('Rejected  ' + round.condition + '\n          ' + round.failure + '\n');
    }
    console.log('- ' + result.before + '\n+ ' + result.after + '\n');
    console.log('4/4 passed  Paid, unpaid, unknown and a second timeout.');
    console.log('Native and Junior/Wasm agreed. ' + (result.modelCalls
      ? result.modelCalls + ' local model calls.'
      : result.reusedModelReplies + ' saved model replies reused.'));
    console.log('Waiting for review. No charge or edit applied.');
  } else {
    console.log('Duplicate payment blocked. Checkout saved before review.');
  }
  if (result.directory) {
    console.log('\nSaved in ' + JSON.stringify(result.directory));
    console.log('Trusted case digest  ' + result.caseDigest);
  }
}

async function run(options,scratch) {
  const {capture,check,loadCase,publishCase,read,sha,write} = await import('./checkout.mjs');
  const directory = options.out && resolve(options.out);
  check(!directory || !existsSync(directory), 'Choose a new output directory.');
  const source = options.open
    ? loadCase(options.open,options['expect-digest'],scratch)
    : await capture(scratch);
  const {manifest} = source;
  check(!(options.live && manifest.review), 'Use --live with a fresh capture. Saved reviews reopen with their own replies.');
  let result = {status:'captured',eventId:manifest.eventId,runId:manifest.runId,digest:manifest.digest,committed:false};
  let proposal;
  if (!options.capture) {
    const {investigate} = await import('./agent.mjs');
    proposal = await investigate(scratch,source,{live:options.live, model:options.model && resolve(options.model)});
    result = proposal.report;
  }
  if (directory) {
    const files = {'checkout.shrun':read(join(scratch,'checkout.shrun'))};
    if (proposal) {
      const {reviewPage} = await import('./review.mjs');
      source.manifest.review = proposal.review;
      files['junior.shrun'] = read(proposal.agent.file);
      files['candidate.shr'] = proposal.candidate;
      files['review.html'] = reviewPage(scratch,result);
      files['report.json'] = JSON.stringify(result,null,2)+'\n';
      manifest.artifacts = {'review.html':sha(files['review.html']),'report.json':sha(files['report.json'])};
    }
    mkdirSync(directory,{mode:0o700});
    for (const [file,data] of Object.entries(files)) write(join(directory,file),data);
    // The manifest is the completion marker. A partial output cannot be opened.
    result = {...result,directory,caseDigest:publishCase(directory,source)};
  }
  return result;
}

export async function incident(args) {
  const {values:v} = parseArgs({args,options:{
    open:{type:'string'},'expect-digest':{type:'string'},out:{type:'string'},
    live:{type:'boolean'},model:{type:'string'},capture:{type:'boolean'},
    json:{type:'boolean'},help:{type:'boolean',short:'h'},
  }});
  if (v.help) return console.log(usage);
  if (v.out === '' || v.model === '' || v.open === '' ||
      (v.capture && (!v.out || v.open || v.live || v.model)) ||
      (v.model && !v.live) || Boolean(v.open) !== (v['expect-digest'] !== undefined) ||
      (v.open && !/^[a-f0-9]{64}$/.test(v['expect-digest']))) {
    throw new Error(usage);
  }
  process.umask(0o077);
  const scratch = mkdtempSync(join(tmpdir(),'shrapnel-incident-'));
  try {
    const result = await run(v,scratch);
    if (v.json) console.log(JSON.stringify(result));
    else print(result);
  } catch (error) {
    if (error.code === 'ERR_MODULE_NOT_FOUND') {
      throw new Error('Install local adapters with npm ci --ignore-scripts --prefix integrations/sentry and npm ci --ignore-scripts --prefix integrations/junior.');
    }
    if (error.status !== undefined && error.stderr !== undefined) {
      throw new Error('Shrapnel could not verify this case. Check the runtime build, input files and trusted digest.');
    }
    throw error;
  } finally {
    rmSync(scratch,{recursive:true,force:true});
  }
}
