// Import a single Sentry SDK capture locally. Never put raw events, operation
// names, absolute times, span IDs or user-provided descriptions in the seed.
import {
  closeSync,constants,copyFileSync,fstatSync,linkSync,mkdirSync,mkdtempSync,
  openSync,readSync,rmSync,writeFileSync
} from 'node:fs';
import {dirname,join} from 'node:path';
import {root} from './local-model.mjs';

const maxBytes = 4 * 1024 * 1024;
const operations = new Map([
  ['db','Database'], ['http','HTTP'], ['rpc','RPC'], ['cache','Cache'],
  ['queue','Queue'], ['file','File'], ['resource','Resource'], ['ui','UI'],
  ['function','Function'], ['browser','Browser'], ['navigation','Navigation'],
  ['serialize','Serialization'], ['encode.compress','Compression']
]);

function readCapture(path) {
  const fd = openSync(path,constants.O_RDONLY | constants.O_NONBLOCK);
  try {
    const stat = fstatSync(fd);
    if (!stat.isFile() || stat.size > maxBytes) throw new Error('Use a JSON file up to 4 MiB.');
    const bytes = Buffer.alloc(stat.size);
    let offset = 0;
    while (offset < bytes.length) {
      const n = readSync(fd,bytes,offset,bytes.length-offset,null);
      if (!n) throw new Error('Incomplete trace file.');
      offset += n;
    }
    try {
      return JSON.parse(new TextDecoder('utf-8',{fatal:true}).decode(bytes));
    } catch {
      // Parser messages can include raw fragments of the event.
      throw new Error('Expected one UTF-8 JSON capture.');
    }
  } finally {
    closeSync(fd);
  }
}

function label(op,index) {
  const family = typeof op === 'string' ? op.split('.',1)[0] : '';
  const name = operations.get(op) ?? operations.get(family) ?? 'Other';
  return name + ' (span ' + (index+1) + ')';
}

export function projectTrace(capture) {
  const stream = Array.isArray(capture);
  const rows = stream ? capture : capture?.type === 'transaction' ? capture.spans : null;
  if (!Array.isArray(rows) || rows.length < 2 || rows.length > 10000) {
    throw new Error('Use a single SDK transaction or a list of 2–10,000 SDK spans.');
  }
  const trace = capture?.contexts?.trace?.trace_id ?? rows[0]?.trace_id;
  if (typeof trace !== 'string' || !/^[a-f\d]{32}$/i.test(trace)) throw new Error('Missing trace ID.');
  const seen = new Set();
  const spans = [];
  for (const [i,row] of rows.entries()) {
    if (row?.trace_id !== trace || typeof row.span_id !== 'string' ||
        !/^[a-f\d]{16}$/i.test(row.span_id) || seen.has(row.span_id)) {
      throw new Error('Use unique spans from a single trace.');
    }
    seen.add(row.span_id);
    if ((stream || row.is_segment !== undefined) && typeof row.is_segment !== 'boolean') {
      throw new Error('Expected SDK spans with a valid segment flag.');
    }
    if (row.is_segment === true) continue;
    const start = row.start_timestamp;
    const end = stream ? row.end_timestamp : row.timestamp;
    if (!Number.isFinite(start) || !Number.isFinite(end) || start < 0 || end < start || end >= 1e11) {
      throw new Error('Expected complete span timings in Unix seconds.');
    }
    const op = stream ? row.attributes?.['sentry.op'] : row.op;
    spans.push({name:label(op,i),seconds:end-start});
  }
  if (spans.length < 2) throw new Error('A comparison requires two recorded child spans.');
  // Inclusive times can overlap. Never add them or infer a critical path.
  const [first,second] = spans.sort((a,b)=>b.seconds-a.seconds);
  const issue = {
    id:1, title:'Two longest of '+spans.length+' recorded child spans (inclusive time)',
    channel:'Local review', suggestion:'Which recorded span was slowest, and how long did it take?',
    reviewed:false,last_reply:''
  };
  const seed = {
    issues:[issue],
    traces:[{id:1,time:'',unit:'µs',
      first:first.name,first_duration:Math.round(first.seconds*1e6),
      second:second.name,second_duration:Math.round(second.seconds*1e6)}],
    // Empty evidence causes a typed refusal before the draft stage.
    releases:[{id:1,details:''}],runbooks:[{id:1,details:''}]
  };
  return {seed,count:spans.length};
}

export function importTrace(path,db,shr) {
  const {seed,count} = projectTrace(readCapture(path));
  mkdirSync(dirname(db),{recursive:true});
  const dir = mkdtempSync(join(dirname(db),'.junior-import-'));
  try {
    const app = join(dir,'junior.shr');
    const journal = join(dir,'capture.sqlite');
    copyFileSync(join(root,'apps/junior.shr'),app);
    writeFileSync(join(dir,'junior.seed.json'),JSON.stringify(seed),{mode:0o600});
    shr('--app',app,'--db',journal,'state');
    // Publish the complete journal without replacing an existing file.
    try { linkSync(journal,db) }
    catch (error) {
      if (error.code === 'EEXIST') throw new Error('Choose a new .sqlite journal. Existing file left intact.');
      throw error;
    }
    return {db,issue:1,spans:count,retained:2};
  } finally {
    rmSync(dir,{recursive:true,force:true});
  }
}
