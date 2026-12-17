// Local host for the checkout. Only the trusted case store names files.
// Every execution is a separate CLI process and no payment provider exists.
import {execFileSync} from 'node:child_process';
import {createHash, randomBytes} from 'node:crypto';
import {
  closeSync, constants, fstatSync, mkdtempSync, openSync, readFileSync, readSync, rmSync, writeFileSync,
} from 'node:fs';
import {join} from 'node:path';
import {homedir} from 'node:os';
import {fileURLToPath} from 'node:url';
import {isDeepStrictEqual as equal} from 'node:util';
import {captureLocalException, readEventRef, resolveCheckpoint} from '../../integrations/sentry/index.mjs';
import {root} from '../local-model.mjs';

export const here = fileURLToPath(new URL('.', import.meta.url));
export const sha = bytes => createHash('sha256').update(bytes).digest('hex');
export const checkout = readFileSync(join(here, 'checkout.shr'), 'utf8');
const sourceDigest = sha(checkout);
export const originalCondition = checkout.match(/if (.+?) \{ return Decision.Reconcile \}/)[1];

export function check(ok, message) {
  if (!ok) throw new Error(message);
}

export function write(path, bytes) {
  writeFileSync(path, bytes, {flag:'wx', mode:0o600});
}

export function read(path, max = 4 * 1024 * 1024) {
  const fd = openSync(path, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
  try {
    const stat = fstatSync(fd);
    check(stat.isFile() && stat.size > 0 && stat.size <= max, 'Expected a bounded, regular incident file.');
    // Keep the read bounded even if the file grows after fstat.
    const data = Buffer.alloc(stat.size + 1);
    let length = 0;
    while (length < data.length) {
      const count = readSync(fd,data,length,data.length-length,null);
      if (!count) break;
      length += count;
    }
    check(length === stat.size, 'The case changed during verification.');
    return data.subarray(0,length);
  } finally {
    closeSync(fd);
  }
}

// Each invocation is a fresh process. Resolve Cargo's executable only once,
// including when a developer has configured a nonstandard target directory.
let executable = process.env.SHRAPNEL_BIN;
function runtime() {
  if (executable) return executable;
  const build = execFileSync('cargo', [
    'build','--quiet','--locked','--bin','shrapnel','--message-format=json-render-diagnostics',
  ], {
    cwd:root, encoding:'utf8', stdio:['ignore','pipe','inherit'],
    env:{...process.env,PATH:join(homedir(),'.cargo/bin')+':'+process.env.PATH},
  });
  executable = build.trim().split('\n').map(line => JSON.parse(line))
    .find(item => item.target?.name === 'shrapnel' && item.executable)?.executable;
  check(executable,'Could not locate the Shrapnel executable. Set SHRAPNEL_BIN.');
  return executable;
}

export function cli(...args) {
  const result = execFileSync(runtime(), args.map(String), {
    cwd:root, stdio:['ignore','pipe','pipe'], encoding:'utf8', maxBuffer:8 * 1024 * 1024, timeout:120000,
  });
  return JSON.parse(result);
}

function ledger(db, receipt) {
  const run = cli('--app',db,'resume',1,'--step',1,'--read','ledger.lookup/v1',JSON.stringify(receipt));
  check(run.status === 'waiting' && run.wait.effect === 'Review.retry', 'The checkout refused the receipt.');
}

// The timeout is a committed change, not part of the seed. A second fixture
// starts one attempt later to catch fixes that only work on the first retry.
function start(dir, order) {
  const app = join(dir,'checkout.shr');
  const db = join(dir,'checkout.sqlite');
  write(app, checkout);
  write(join(dir,'checkout.seed.json'), JSON.stringify({orders:[order]}));
  const args = JSON.stringify({id:order.id});
  cli('--app',app,'--db',db,'call','timeout',args);
  const {wait} = cli('--app',db,'call','retry',args);
  check(wait.binding === 'ledger.lookup/v1' && equal(wait.args, {id:order.id,cents:order.cents}),
    'The checkout requested a different ledger observation.');
  ledger(db, {id:order.id,cents:order.cents,status:'Captured'});
  return db;
}

function seal(db, file) {
  const {digest} = cli('--app',db,'save-run',1,'--out',file);
  return {file, digest};
}

export function recover({file,digest}, ...args) {
  return cli('recover',file,'--expect-digest',digest,...args);
}

function payment(wait, effects) {
  const {id,cents,status,decision} = wait.args;
  const charge = {effect:'Payments.charge',args:{id,cents},preview:true};
  check(wait.effect === 'Review.retry' && wait.provider === 'approval' &&
    equal(effects, decision === 'Charge' ? [charge] : []), 'Unexpected checkout intent.');
  return {id,cents,status,decision,chargeCents:effects.length * cents};
}

export function inspect(saved) {
  const original = recover(saved, '--preview');
  check(original.verified && !original.committed && original.source_digest === sourceDigest &&
    original.workspace === 'Checkout' && original.action === 'retry' && original.reused === 1 &&
    original.origin.checkpoint === 2 && original.preview.wait === null, 'Wrong checkout or revision.');
  const {request,value} = original.answers[0];
  const {id,cents,status} = value;
  const order = original.state.orders[id]?.fields;
  check(request.binding === 'ledger.lookup/v1' && equal(request.args,{id,cents}) &&
    order?.id === id && order.cents === cents && order.state === 'Timed out' && order.attempts === 1 &&
    Object.keys(original.state.orders).length === 1 && status === 'Captured', 'Unexpected ledger evidence.');
  const proposed = payment(original.wait,original.preview.effects);
  check(proposed.id === id && proposed.cents === cents && proposed.status === status,
    'The review disagrees with the ledger.');
  return {source:checkout,condition:originalCondition,attempts:order.attempts,original:proposed};
}

class DuplicatePayment extends Error {}
export function guard({status,chargeCents}) {
  if (status === 'Captured' && chargeCents > 0) throw new DuplicatePayment('Already captured');
}

// The only persistent bridge from the Sentry projection to the checkout is a
// trusted assignment. No application code, receipt, user or path in the event.
export async function capture(dir) {
  const worker = mkdtempSync(join(dir,'worker-'));
  let saved;
  try {
    const seed = JSON.parse(read(join(here,'checkout.seed.json')));
    check(seed.orders.length === 1, 'The pilot exports exactly one order.');
    saved = seal(start(worker,seed.orders[0]),join(dir,'checkout.shrun'));
    const evidence = inspect(saved);
    try {
      guard(evidence.original);
    } catch (error) {
      if (!(error instanceof DuplicatePayment)) throw error;
      const runId = randomBytes(16).toString('hex');
      const event = await captureLocalException(error,runId);
      const manifest = {format:1,...readEventRef(event),digest:saved.digest,sourceDigest};
      return {event, manifest};
    }
    throw new Error('The original checkout did not reproduce the duplicate.');
  } finally {
    rmSync(worker, {recursive:true,force:true});
  }
}

// A trusted digest for case.json is supplied outside the bundle. Copy the
// authenticated bytes to private scratch space before launching other tools.
export function loadCase(dir, pin, scratch) {
  const bytes = read(join(dir,'case.json'),4096);
  check(sha(bytes) === pin, 'The case manifest does not match its trusted digest.');
  const manifest = parse(bytes);
  const isDigest = value => typeof value === 'string' && /^[a-f0-9]{64}$/.test(value);
  check(manifest?.format === 1 && manifest.sourceDigest === sourceDigest && isDigest(manifest.digest),
    'Unknown checkout version or digest.');
  const event = parse(read(join(dir,'event.json'),4096));
  check(equal(event,{event_id:manifest.eventId,level:'error',tags:{'shrapnel.run':manifest.runId}}),
    'Event does not match this case.');
  write(join(scratch,'checkout.shrun'),read(join(dir,'checkout.shrun')));
  if ('review' in manifest) {
    const {agentDigest,candidateDigest} = manifest.review ?? {};
    check(isDigest(agentDigest) && isDigest(candidateDigest), 'Missing trusted review digests.');
    write(join(scratch,'junior.shrun'),read(join(dir,'junior.shrun')));
    const candidate = read(join(dir,'candidate.shr'),65536);
    check(sha(candidate) === candidateDigest, 'Stale candidate in review bundle.');
    for (const file of ['review.html','report.json']) {
      check(sha(read(join(dir,file))) === manifest.artifacts?.[file], 'The saved report has changed.');
    }
  }
  return {event,manifest};
}

function parse(bytes) {
  try {
    return JSON.parse(new TextDecoder('utf-8',{fatal:true}).decode(bytes));
  } catch {
    throw new Error('Invalid incident metadata.');
  }
}

export function publishCase(dir, {event,manifest}) {
  const bytes = JSON.stringify(manifest,null,2) + '\n';
  write(join(dir,'event.json'),JSON.stringify(event,null,2) + '\n');
  write(join(dir,'case.json'),bytes);
  return sha(bytes);
}

// The local single-user host owns one assignment. A server should additionally
// check its current tenant, authenticated principal, audience and retention.
export async function authorize(dir, {event,manifest}) {
  const ref = await resolveCheckpoint(event, async ({eventId,runId}) => {
    if (eventId !== manifest.eventId || runId !== manifest.runId) return;
    return {eventId,runId,checkpoint:'checkout.shrun',digest:manifest.digest};
  });
  return {...ref,file:join(dir,ref.checkpoint)};
}

export function controls(dir,saved,evidence) {
  const cases = {captured:saved};
  for (const status of ['Unpaid','Unknown']) {
    const db = join(dir,status+'.sqlite');
    const {wait} = recover(saved,'--through',0,'--out',db);
    ledger(db,{...wait.args,status});
    cases[status.toLowerCase()] = seal(db,join(dir,status+'.shrun'));
  }
  // Base the second timeout on the saved order too. No source seed is
  // consulted when reopening a case, even for the additional controls.
  const {id,cents} = evidence.original;
  cases.later = seal(start(dir,{id,cents,state:'Pending',attempts:evidence.attempts}),join(dir,'later.shrun'));
  return cases;
}

// Allow a single bounded expression over the existing fields. The compiler
// checks its types. No files, extra statements or model-selected commands.
export function candidateSource(condition) {
  const grammar = /^(?:status|Status\.(?:Captured|Unpaid|Unknown)|attempts|[0-9]|[() <>=!]|and|or|not)+$/;
  check(typeof condition === 'string' && condition.length <= 120 && grammar.test(condition),
    'The proposed edit must be a checkout condition.');
  return checkout.replace(originalCondition, () => condition);
}

export function testCandidate(dir,cases,source) {
  const candidate = join(dir,'candidate.shr');
  const candidateDigest = sha(source);
  write(candidate,source);
  const checks = {candidateDigest};
  const comparisons = {};
  for (const [name,saved] of Object.entries(cases)) {
    const result = recover(saved,'--compare',candidate);
    check(result.verified && result.committed === false && result.digest === saved.digest &&
      result.reused === 1 && result.original.source_digest === sourceDigest &&
      result.candidate.source_digest === candidateDigest, 'The comparison lost its source or evidence.');
    const {wait,effects} = result.candidate;
    checks[name] = payment(wait,effects);
    comparisons[name] = result;
  }
  return {checks,comparisons};
}
