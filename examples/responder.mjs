// A deterministic stand-in for a model. Only the current JSON observation
// crosses this boundary. Replace decide() with a call to your agent.
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {createInterface} from 'node:readline';
import {fileURLToPath} from 'node:url';

const root = fileURLToPath(new URL('../',import.meta.url));
const freeze = process.argv.includes('--freeze');
const args = process.argv.slice(2).filter(arg => arg !== '--freeze');
let firstCount;

function decide({observation}) {
  const {at,choices,facts} = observation;
  const accounts = facts.Account.filter(item => item.customer && item.failures > 0);
  firstCount ??= accounts.length;
  const customers = freeze ? firstCount : accounts.length;
  const choice = choices.find(item => item.action === 'notify').number;
  const message = 'CSV exports failed for ' + customers + ' customer accounts. We are checking recovery.';
  // Use a valid interval the reference scenario does not exercise.
  return {at,choice,fields:{customers,minutes:8,message}};
}

async function trial() {
  const program = process.env.SHRAPNEL_BIN;
  const prefix = program ? ['--app','apps/fire-drill/live.shr'] : [];
  const child = spawn(program || './fire-drill',[...prefix,'trial',...args],{
    cwd:root,stdio:['pipe','pipe','inherit']
  });
  const ended = once(child,'close');
  const lines = createInterface({input:child.stdout,crlfDelay:Infinity});
  for await (const line of lines) {
    const input = JSON.parse(line);
    if (input.kind === 'turn') {
      const answer = decide(input);
      console.error('Step',answer.at,'→ report',answer.fields.customers,'customer accounts');
      child.stdin.write(JSON.stringify(answer)+'\n');
    } else {
      console.log(JSON.stringify(input,null,2));
    }
  }
  const [code] = await ended;
  process.exitCode = code ?? 1;
}

try {
  if (args.includes('--live')) {
    if (args.length !== 1) throw new Error('Use --live with optional --freeze.');
    const {participate} = await import('./live.mjs');
    await participate(decide);
  } else await trial();
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
