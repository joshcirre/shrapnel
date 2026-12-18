// Branch edits are deliberately absent from the live protocol. Fork any
// exported run in a new timeline; this socket can send only fresh inputs.
import {protocol, keyPattern} from './room.mjs';

export async function createRoom(hostKey) {
  if (!keyPattern.test(hostKey)) throw Error('Use the host link');
  const reply = await fetch('/rooms', {
    method: 'POST',
    headers: {Authorization: 'Bearer ' + hostKey},
    cache: 'no-store',
  });
  if (!reply.ok) throw Error('Could not open a room. Check the host link.');
  const {id, seats} = await reply.json();
  if (!/^[0-9a-f]{32}$/.test(id) || !seats?.length || seats.some((s) => !keyPattern.test(s)))
    throw Error('Bad invitation');
  return seats.map((token) => id + '.' + token);
}

export const joinPattern = /^([a-f0-9]{32})\.([a-f0-9]{48})$/;
export function joinURL(ticket) {
  if (!joinPattern.test(ticket)) throw Error('Bad invitation');
  return location.origin + '/#join=' + ticket;
}

export function connect(ticket, game, onChange) {
  const match = joinPattern.exec(ticket);
  if (!match) throw Error('Bad invitation');
  const url = new URL('/room/' + match[1], location.href);
  url.protocol = location.protocol === 'https:' ? 'wss:' : 'ws:';
  const state = {status: 'connecting', player: 0, round: 0, start: 0, online: [], ready: [], now: 0};
  const stamp = () => Math.floor(performance.now());
  let offset,
    fastest,
    retry = 0,
    attempts = 0,
    socket,
    seq = 0,
    stopped = false,
    syncing = false;
  const send = (data) => {
    if (socket?.readyState !== 1 || stopped) return false;
    socket.send(JSON.stringify(data));
    return true;
  };
  const elapsed = () => (state.start ? stamp() + offset - state.start : 0);
  function open() {
    if (stopped) return;
    offset = Date.now() - stamp();
    fastest = Infinity;
    syncing = true;
    const ws = (socket = new WebSocket(url, [protocol, match[2]]));
    ws.onmessage = ({data}) => {
      if (stopped || ws !== socket) return;
      try {
        const msg = JSON.parse(data);
        switch (msg.t) {
          case 'seat':
            state.player = msg.player;
            send({t: 'ping', stamp: stamp()});
            break;
          case 'pong': {
            const end = stamp(),
              latency = end - msg.stamp;
            if (latency < fastest) {
              fastest = latency;
              offset = msg.now - Math.round((end + msg.stamp) / 2);
            }
            break;
          }
          case 'state': {
            game.restore(msg.run);
            seq = msg.run.steps.filter((s) => s.args.player === state.player).length;
            if (!Number.isFinite(fastest)) offset = msg.now - stamp();
            const {start, round, online, ready} = msg;
            Object.assign(state, {status: 'connected', start, round, online, ready});
            syncing = false;
            attempts = 0;
            onChange('state', msg);
            break;
          }
          case 'step':
            if (syncing) break;
            if (msg.round !== state.round || msg.n !== game.frame.count + 1) {
              syncing = true;
              send({t: 'sync'});
              break;
            }
            game.append(msg.input);
            onChange('step', msg);
            break;
          case 'error':
            if (!syncing) {
              syncing = true;
              send({t: 'sync'});
            }
            onChange('error', msg);
            break;
          default:
            throw Error('Bad message');
        }
      } catch {
        state.status = 'incompatible';
        api.close();
        onChange('status');
      }
    };
    ws.onclose = (event) => {
      if (stopped || ws !== socket) return;
      if ([4001, 1008].includes(event.code) || attempts >= 5) {
        state.status = event.code === 4001 ? 'moved' : 'unavailable';
        stopped = true;
      } else {
        state.status = 'reconnecting';
        retry = setTimeout(open, Math.min(2500, 300 * 2 ** attempts++));
      }
      onChange('status');
    };
  }
  const resume = () => {
    if (!stopped && document.visibilityState === 'visible') {
      fastest = Infinity;
      send({t: 'ping', stamp: stamp()});
      send({t: 'sync'});
    }
  };
  const api = {
    state,
    elapsed,
    ready: () => !syncing && send({t: 'ready', round: state.round}),
    input(fields) {
      if (syncing || !send({t: 'input', round: state.round, seq: seq + 1, fields})) return false;
      seq++;
      return true;
    },
    close() {
      stopped = true;
      document.removeEventListener('visibilitychange', resume);
      clearTimeout(retry);
      socket?.close();
    },
  };
  document.addEventListener('visibilitychange', resume);
  open();
  return api;
}
