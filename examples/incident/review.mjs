import {join} from 'node:path';
import {check, cli, here, read, write} from './checkout.mjs';

const money = cents => '$' + (cents % 100 ? (cents/100).toFixed(2) : cents/100);
const scenarios = [
  ['captured','Already paid'],
  ['unpaid','Still unpaid'],
  ['unknown','No definite receipt'],
  ['later','Paid, timed out twice'],
];
const labels = {Reconcile:'Mark paid', Charge:'Request payment', Hold:'Wait for confirmation'};

export function reviewPage(dir, result) {
  const {original,candidate,rounds} = result;
  const first = rounds.find(round => round.failure);
  const final = rounds.at(-1);
  check(result.status === 'awaiting_review' && result.committed === false &&
    final.failure === null && final.checks.candidateDigest === result.candidateDigest,
    'Only a verified proposal can be reviewed.');
  const reports = [{
    id:1, order:original.id, paid:money(original.cents), retry:money(original.chargeCents),
    proposed:money(candidate.chargeCents), before:result.before, after:result.after,
    rejected:first?.condition ?? '', reason:first?.failure ?? '',
    calls:result.modelCalls, reused:result.reusedModelReplies, eventId:result.eventId,
    runId:result.runId, checkout:result.digest, agent:result.agentDigest, patch:result.candidateDigest,
  }];
  const checks = scenarios.map(([key,scenario],index) => {
    const {decision,chargeCents} = final.checks[key];
    return {id:index+1, scenario, decision:labels[decision], amount:money(chargeCents)};
  });
  const app = join(dir,'review.shr');
  const html = join(dir,'review.html');
  write(app,read(join(here,'review.shr')));
  write(join(dir,'review.seed.json'),JSON.stringify({reports,checks}));
  cli('--app',app,'page','--out',html);
  // Shrapnel escapes all the fields above. Only the local theme goes into
  // the head. The resulting file needs no scripts, fonts or network access.
  const css = read(join(here,'review.css')).toString('utf8');
  const policy = "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'";
  return read(html).toString('utf8')
    .replace('<head>', () => '<head><meta http-equiv="Content-Security-Policy" content="'+policy+'">')
    .replace('</head>', () => '<style>'+css+'</style></head>');
}
