// The test overlay loads trusted build artifacts once. No prompts, tool
// arguments, credentials or result bodies are sent to the policy.
import type { Message, ToolCall } from '@earendil-works/pi-ai';
import { readFileSync } from 'node:fs';
import { z } from 'zod';
import { shrapnelHost } from './host.mjs';

const host = shrapnelHost(readFileSync(new URL('./shrapnel.wasm', import.meta.url)));
const source = readFileSync(new URL('./junior-turn.shr', import.meta.url), 'utf8');

function ask(action: 'next' | 'afterModel', args: object) {
  const result = host.start(source, action, args);
  if (result.workspace !== 'JuniorTurn' || !Array.isArray(result.effects)) {
    throw new Error('No Shrapnel turn decision');
  }
  return result.effects;
}

const plan = z.union([
  z.tuple([z.object({ effect: z.literal('Next.prepareRequest') })]),
  z
    .array(
      z.object({
        effect: z.literal('Next.checkTool'),
        args: z.object({ slot: z.int().nonnegative() }),
      })
    )
    .min(1),
]);
const response = z.tuple([
  z.object({
    effect: z.literal('Next.handle'),
    args: z.object({
      route: z.enum(['Tools', 'Text', 'Empty', 'CutOff', 'Invalid']),
    }),
  }),
]);

export function afterModel(hasTools: boolean, stop: string, visible: boolean) {
  const [decision] = response.parse(ask('afterModel', { hasTools, stop, visible }));
  return decision.args.route;
}

// Index receipts once and pass a count for every slot of the latest batch.
// The policy sees no IDs and chooses which slots must go through Junior's checks.
export function pendingFromHistory(history: Message[]) {
  const results = new Map<string, number>();
  let batch: ToolCall[] = [];
  let truncated = false;
  for (let i = history.length - 1; i >= 0; i--) {
    const event = history[i];
    if (event?.role === 'toolResult') {
      const key = event.toolCallId;
      results.set(key, (results.get(key) ?? 0) + 1);
      continue;
    }
    if (event?.role === 'assistant') {
      batch = event.content.filter((item): item is ToolCall => item.type === 'toolCall');
      truncated = event.stopReason === 'length';
    }
    break;
  }
  const projection = batch.map((call, slot) => ({
    slot,
    results: results.get(call.id) ?? 0,
  }));
  const actions = plan.parse(ask('next', { calls: projection }));
  const calls: ToolCall[] = [];
  let previous = -1;
  for (const action of actions) {
    if (action.effect === 'Next.prepareRequest') break;
    const slot = action.args.slot;
    const original = batch[slot];
    if (!original || slot <= previous) throw Error('Invalid tool slot');
    calls.push(original);
    previous = slot;
  }
  return { calls, truncated };
}
