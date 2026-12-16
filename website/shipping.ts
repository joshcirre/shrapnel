// Reference implementation for one order. Calls are serialized. Printing
// and delivery are previews. The only effect is a local SQLite commit.
import { DatabaseSync } from 'node:sqlite';

type Order = {
  id: number; customer: number; address: number; delivery: boolean;
  ready: boolean; name: string; street: string; cost: number
};
type Address = { id: number; street: string; nickname: string };
type Customer = { id: number; name: string };
type Quote = { id: number; dollars: number };
export type Seed = { orders: Order[]; addresses: Address[]; customers: Customer[]; quotes: Quote[] };
export type Label = { order: number; name: string; street: string };
export type Check = 'order' | 'text' | 'versions' | 'request';
export type Edit =
  | { kind: 'include_delivery' }
  | { kind: 'reprice'; dollars: number }
  | { kind: 'move'; id: number; street: string }
  | { kind: 'rename'; name: string }
  | { kind: 'nickname'; value: string };
type Step = Edit | { kind: 'prepare' } | { kind: 'approve'; draft: number };
type Draft = {
  id: number;
  request: { label: Label; dollars: number | null };
  address: number; customer: number; quote: number | null;
};

function initial(seed: Seed) {
  const order = seed.orders.find(row => row.id === 42)!;
  return {
    order: { ...order },
    addresses: new Map(seed.addresses.map(row => [row.id, { ...row, revision: 0 }])),
    customers: new Map(seed.customers.map(row => [row.id, { ...row, revision: 0 }])),
    quotes: new Map(seed.quotes.map(row => [row.id, { ...row, revision: 0 }])),
    draft: null as Draft | null
  };
}

type State = ReturnType<typeof initial>;

function prepare(state: State, id: number): Draft {
  const { order } = state;
  const address = state.addresses.get(order.address)!;
  const customer = state.customers.get(order.customer)!;
  const label = { order: order.id, name: customer.name, street: address.street };
  const quote = order.delivery ? state.quotes.get(order.id)! : null;
  return {
    id, request: { label, dollars: quote?.dollars ?? null },
    address: address.revision, customer: customer.revision, quote: quote?.revision ?? null
  };
}

// All policies refuse a closed or changed order and an obsolete draft ID.
// JSON comparison here is only for fixed-shape objects from prepare().
function current(state: State, draft: Draft, check: Check) {
  if (check === 'order') return true;
  const next = prepare(state, draft.id);
  if (check === 'text') return JSON.stringify(next.request.label) === JSON.stringify(draft.request.label);
  if (check === 'request') return JSON.stringify(next.request) === JSON.stringify(draft.request);
  return next.address === draft.address
    && next.customer === draft.customer
    && next.quote === draft.quote;
}

function apply(state: State, step: Step, id: number, check: Check): boolean {
  if (state.order.ready) return false;
  switch (step.kind) {
    case 'include_delivery':
      if (state.order.delivery) return false;
      state.order.delivery = true;
      state.draft = null;
      break;
    case 'reprice': {
      const quote = state.quotes.get(state.order.id);
      if (!quote || !Number.isSafeInteger(step.dollars) || step.dollars <= 0) return false;
      quote.dollars = step.dollars;
      quote.revision++;
      break;
    }
    case 'prepare':
      state.draft = prepare(state, id);
      break;
    case 'move': {
      const address = state.addresses.get(step.id);
      if (!address || !step.street) return false;
      address.street = step.street;
      address.revision++;
      break;
    }
    case 'nickname': {
      const address = state.addresses.get(state.order.address)!;
      address.nickname = step.value;
      address.revision++;
      break;
    }
    case 'rename': {
      const customer = state.customers.get(state.order.customer)!;
      if (!step.name) return false;
      customer.name = step.name;
      customer.revision++;
      break;
    }
    case 'approve': {
      const draft = state.draft;
      if (!draft || draft.id !== step.draft || !current(state, draft, check)) return false;
      const { name, street } = draft.request.label;
      Object.assign(state.order, { name, street, ready: true, cost: draft.request.dollars ?? 0 });
      state.draft = null;
      break;
    }
  }
  return true;
}

// Each call opens a new connection. Replay the small committed log and
// do the check and append in one transaction, including after a restart.
export function run(file: string, seed: Seed, check: Check, step?: Step) {
  const db = new DatabaseSync(file);
  try {
    db.exec('CREATE TABLE IF NOT EXISTS events (id INTEGER PRIMARY KEY, step TEXT NOT NULL)');
    db.exec('BEGIN IMMEDIATE');
    const state = initial(seed);
    const log = db.prepare('SELECT id, step FROM events ORDER BY id').all();
    for (const event of log) {
      if (!apply(state, JSON.parse(String(event.step)), Number(event.id), check)) {
        throw new Error('Recorded step no longer applies');
      }
    }
    const accepted = step && apply(state, step, log.length + 1, check);
    if (accepted) db.prepare('INSERT INTO events(step) VALUES (?)').run(JSON.stringify(step));
    db.exec('COMMIT');
    const { ready, name, street, delivery, cost } = state.order;
    return {
      accepted,
      events: log.length + (accepted ? 1 : 0),
      draft: state.draft,
      approved: ready ? { order: state.order.id, name, street, ...(delivery ? {dollars:cost} : {}) } : null
    };
  } finally {
    db.close();
  }
}
