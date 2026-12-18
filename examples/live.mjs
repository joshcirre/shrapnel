// Apply the same responder to a room with a real reviewer. This example
// can only join a loopback demo and will not replace another draft.
import {isDeepStrictEqual} from 'node:util';
import {roomClient} from '../integrations/junior/room.mjs';
import {watchSession} from '../integrations/realtime/session.mjs';

export async function participate(decide) {
  const url = process.env.SHRAPNEL_DEMO_URL || 'http://127.0.0.1:7316';
  const client = roomClient({demo:true,url,room:process.env.SHRAPNEL_ROOM || 'main'});
  const updates = watchSession({url,authorization:'Demo agent'});
  try { return await respond(client,updates,decide); }
  finally { updates.close(); }
}

async function respond(client,updates,decide) {
  const log = (kind,at,detail={}) => console.log(JSON.stringify({kind,at,...detail}));
  let mine = null;
  let seen;
  for (;;) {
    const view = await client.observe();
    if (view.actor.role !== 'agent' || view.workspace !== 'Response') {
      throw new Error('Open the Fire Drill demo as a reviewer.');
    }
    if (seen === view.at) { await updates.waitAfter(view.cursor); continue; }
    seen = view.at;
    if (view.metrics['Updates sent'] === 1) return log('approved',view.at);
    const pending = view.reviews[0];
    if (mine === null && pending) return log('draft_already_pending',view.at);
    if (mine !== null) {
      const returned = view.history.some(e=>e.kind === 'rejected' && e.proposal === mine);
      if (returned) return log('returned',view.at);
      if (pending?.id !== mine || pending.author.id !== view.actor.id) return log('handed_off',view.at);
      if (pending.status === 'ready') {
        log('awaiting_review',view.at,{draft:mine});
        await updates.waitAfter(view.cursor);
        continue;
      }
    }
    if (!view.choices.some(c=>c.action === 'notify')) return log('no_action',view.at);
    // Do not give the responder the form's suggested answers.
    for (const choice of view.choices) for (const field of choice.fields || []) delete field.default;
    const input = await decide({observation:view});
    if (input.at !== view.at) throw new Error('Use the current checkpoint.');
    try {
      const result = await client.preview(input);
      const expected = [{preview:true,effect:'Support.post',args:input.fields}];
      if (result.committed !== false || result.review_required !== true || result.replaces !== mine ||
          !isDeepStrictEqual(result.previews,expected)) {
        throw new Error('Unexpected preview. Inspect the decision before continuing.');
      }
      log('preview',view.at,{customers:input.fields.customers,replaces:mine});
      let receipt;
      try { receipt = await client.propose(input); }
      catch (error) {
        if (!['unavailable','storage_unavailable'].includes(error.code)) throw error;
        receipt = await client.propose(input); // Same intent recovers the receipt.
      }
      mine = receipt.revision;
      log(receipt.event.kind,mine,{customers:input.fields.customers});
    } catch (error) {
      if (error.code !== 'stale_checkpoint') throw error;
      log('checkpoint_changed',view.at);
      seen = undefined;
    }
  }
}
