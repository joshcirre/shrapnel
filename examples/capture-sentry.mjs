// Optional local workload for ./junior import-trace. See docs/junior.md.
// The SDK has a loopback placeholder DSN and a transport with no network I/O.
import * as Sentry from '@sentry/node';
import {createHash} from 'node:crypto';
import {DatabaseSync} from 'node:sqlite';
import {promisify} from 'node:util';
import {brotliCompress} from 'node:zlib';

const stream = !process.argv.includes('--transaction');
const spans = [];
function capture(row) {
  const {trace_id,span_id,start_timestamp} = row;
  const shape = stream
    ? {end_timestamp:row.end_timestamp,is_segment:row.is_segment,
      attributes:{'sentry.op':row.attributes['sentry.op']}}
    : {timestamp:row.timestamp,op:row.op};
  spans.push({trace_id,span_id,start_timestamp,...shape});
}

Sentry.init({
  dsn:'http://example@127.0.0.1:1/1',
  transport:()=>({send:async()=>({statusCode:200}),flush:async()=>true}),
  defaultIntegrations:false,
  sendDefaultPii:false,
  tracesSampleRate:1,
  ...(stream ? {
    traceLifecycle:'stream',
    beforeSendSpan(span) { capture(span); return span }
  } : {
    traceLifecycle:'static',
    beforeSendTransaction(event) {
      event.spans.forEach(capture);
      return null;
    }
  })
});

try {
  await Sentry.startSpan({name:'Prepare export',op:'task'},async ()=>{
    const rows = Sentry.startSpan({name:'Read numeric rows',op:'db.query'},()=>{
      const db = new DatabaseSync(':memory:');
      try {
        return db.prepare('WITH RECURSIVE t(x) AS (VALUES(1) UNION ALL SELECT x + 1 FROM t WHERE x < 12000) SELECT x FROM t').all();
      } finally { db.close() }
    });
    const bytes = JSON.stringify(rows);
    const result = await Sentry.startSpan({name:'Compress export',op:'encode.compress'},
      ()=>promisify(brotliCompress)(bytes));
    Sentry.startSpan({name:'Compute digest',op:'function.hash'},
      ()=>createHash('sha256').update(result).digest());
  });
} finally {
  await Sentry.close(5000);
}
if (spans.length < 3) throw new Error('Expected a local capture with three child spans.');
console.log(JSON.stringify(stream ? spans : {type:'transaction',spans},null,2));
