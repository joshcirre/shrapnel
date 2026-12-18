// The host owns the clock and credentials. No browser can submit an action,
// time, identity, branch, code, score or imported recording to the live room.
import {timeline} from './engine.mjs';

export const protocol = 'shrapnel.v1';
export const roomPath = /^\/room\/([0-9a-f]{32})$/;
export const keyPattern = /^[0-9a-f]{48}$/;
export const headers = {
  'Cache-Control': 'no-store',
  'X-Content-Type-Options': 'nosniff',
  'Referrer-Policy': 'no-referrer',
  'X-Frame-Options': 'DENY',
};

const hex = (bytes) => Array.from(bytes, (n) => n.toString(16).padStart(2, '0')).join('');
export const secret = (n = 24) => hex(crypto.getRandomValues(new Uint8Array(n)));
export const hash = async (text) =>
  hex(new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(text))));
export async function canCreate(key, authorization) {
  return (
    keyPattern.test(key || '') &&
    authorization?.length === 55 &&
    (await hash(authorization)) === (await hash('Bearer ' + key))
  );
}

export async function seatHash(protocols) {
  const parts = protocols?.split(',').map((s) => s.trim());
  if (parts?.length !== 2 || parts[0] !== protocol || !keyPattern.test(parts[1])) return '';
  return hash(parts[1]);
}

export async function invite(players) {
  const seats = Array.from({length: players}, () => secret());
  const hashes = await Promise.all(seats.map(hash));
  return {id: secret(16), seats, hashes};
}

const exact = (v, keys) =>
  v &&
  Object.getPrototypeOf(v) === Object.prototype &&
  Object.keys(v).length === keys.length &&
  keys.every((k) => Object.hasOwn(v, k));
const bad = (reason) => ({to: 'self', packet: {t: 'error', reason}});
const send = (packet) => ({to: 'all', packet});
const reject = () => {
  throw Error('Invalid room journal');
};
const ttl = 60 * 60 * 1000;
const countdown = 2700;

export function openRoom({module, app}, store, seats, now = Date.now()) {
  const game = timeline(module, app);
  const config = app.settings,
    policy = JSON.stringify(config);
  const fresh = game.exportRun();
  let state = store.read();
  if (!state) {
    if (
      seats?.length !== config.players ||
      new Set(seats).size !== config.players ||
      !seats.every((s) => /^[a-f0-9]{64}$/.test(s))
    )
      reject();
    state = {seats, policy, expires: now + ttl, round: 1, ready: [], start: 0, run: fresh};
    store.write(state);
  } else {
    if (
      seats ||
      state.policy !== policy ||
      state.expires <= now ||
      !Number.isSafeInteger(state.expires) ||
      !Number.isSafeInteger(state.round) ||
      state.round < 1 ||
      !Number.isSafeInteger(state.start) ||
      state.start < 0 ||
      state.seats?.length !== config.players ||
      !Array.isArray(state.ready) ||
      (!state.start && state.run?.steps?.length)
    )
      reject();
    game.restore(state.run);
  }

  // Writes are synchronous transactions on both hosts. If storage fails
  // after the interpreter advanced, roll it back before accepting input.
  function commit(next) {
    try {
      store.write(next);
    } catch (err) {
      game.restore(state.run);
      throw err;
    }
    state = next;
  }
  function snapshot(online, now) {
    const {start, run, ready, round} = state;
    return {t: 'state', online, now, start, run, ready, round};
  }
  const limits = new Map();
  function handle(player, raw, online, now = Date.now()) {
    if (!Number.isInteger(player) || player < 1 || player > config.players || !online.includes(player))
      return bad('seat');
    if (now >= state.expires) return bad('expired');
    const rate = limits.get(player);
    if (!rate || now - rate.since >= 1000) limits.set(player, {since: now, n: 1});
    else if (++rate.n > 20) return bad('limit');
    if (typeof raw !== 'string' || raw.length > 768) return bad('malformed');
    let msg;
    try {
      msg = JSON.parse(raw);
    } catch {
      return bad('malformed');
    }
    if (msg?.t === 'ping' && exact(msg, ['t', 'stamp']) && Number.isSafeInteger(msg.stamp))
      return {to: 'self', packet: {t: 'pong', stamp: msg.stamp, now}};
    if (msg?.t === 'sync' && exact(msg, ['t'])) return {to: 'self', packet: snapshot(online, now)};
    const {round, start, run} = state;
    if (msg?.round !== round) return bad('stale');
    const ms = now - start;
    const ended = !!start && ms >= config.duration_ms;
    if (msg.t === 'ready' && exact(msg, ['t', 'round'])) {
      if (start && !ended) return bad('started');
      const ready = [...new Set([...state.ready.filter((n) => online.includes(n)), player])];
      if (ready.length === config.players) {
        if (ended) game.restore(fresh);
        commit({...state, round: ended ? round + 1 : round, ready: [], start: now + countdown, run: fresh});
      } else if (JSON.stringify(ready) !== JSON.stringify(state.ready)) {
        commit({...state, ready});
      }
      return send(snapshot(online, now));
    }
    if (
      msg.t !== 'input' ||
      !exact(msg, ['t', 'fields', 'round', 'seq']) ||
      !Number.isSafeInteger(msg.seq) ||
      !msg.fields ||
      Object.getPrototypeOf(msg.fields) !== Object.prototype ||
      !Object.values(msg.fields).every(Number.isSafeInteger)
    )
      return bad('malformed');
    if (ended || !start || ms < 0) return bad('closed');
    const next = 1 + run.steps.filter((s) => s.args.player === player).length;
    if (msg.seq !== next) return bad('stale');
    const input = {player, ms, fields: msg.fields};
    try {
      game.append(input);
    } catch (e) {
      if (e instanceof WebAssembly.RuntimeError) throw e;
      return bad('invalid');
    }
    const updated = game.exportRun();
    commit({...state, run: updated});
    return send({t: 'step', round, n: updated.steps.length, input});
  }
  return {
    get expires() {
      return state.expires;
    },
    identify(digest, now = Date.now()) {
      return now < state.expires ? state.seats.indexOf(digest) + 1 : 0;
    },
    handle,
    snapshot,
  };
}

// Both transports use the same bounded message protocol.
export function channel(room, connections) {
  const online = () => Array.from(new Set(connections().map((c) => c.player))).sort();
  const transmit = (clients, packet) => {
    const json = JSON.stringify(packet);
    for (const c of clients) {
      try {
        c.send(json);
      } catch {
        c.close(1011, 'Reconnect');
      }
    }
  };
  return {
    changed(now = Date.now()) {
      transmit(connections(), room.snapshot(online(), now));
    },
    receive(sender, data, now = Date.now()) {
      const {to, packet} = room.handle(sender.player, data, online(), now);
      if (packet.reason === 'limit' || packet.reason === 'expired') return sender.close(1008, packet.reason);
      transmit(to === 'all' ? connections() : [sender], packet);
    },
  };
}
