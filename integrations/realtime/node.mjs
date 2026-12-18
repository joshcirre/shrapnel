// Local adapter. Listen on loopback unless the launcher explicitly opts in
// to LAN play. The static page is the only file the HTTP host can serve.
import {createServer} from 'node:http';
import {DatabaseSync} from 'node:sqlite';
import {WebSocketServer} from 'ws';
import {
  canCreate,
  channel,
  headers,
  invite,
  keyPattern,
  openRoom,
  protocol,
  roomPath,
  seatHash,
  secret,
} from './room.mjs';

export async function listen({
  module,
  app,
  page,
  database = ':memory:',
  host = '127.0.0.1',
  port = 0,
  key = secret(),
  roomLimit = 32,
}) {
  if (!keyPattern.test(key)) throw Error('A random 24-byte host key is required');
  const db = new DatabaseSync(database);
  db.exec('CREATE TABLE IF NOT EXISTS rooms (id TEXT PRIMARY KEY, expires INTEGER, body TEXT)');
  const sweep = db.prepare('DELETE FROM rooms WHERE expires<=?');
  const read = db.prepare('SELECT body FROM rooms WHERE id=?');
  const count = db.prepare('SELECT count(*) AS n FROM rooms');
  const write = db.prepare('INSERT INTO rooms VALUES(?,?,?) ON CONFLICT(id) DO UPDATE SET body=excluded.body');
  const live = new Map();
  function open(id, seats) {
    let entry = live.get(id);
    if (entry) return entry;
    const store = {
      read: () => JSON.parse(read.get(id)?.body || 'null'),
      write: (s) => write.run(id, s.expires, JSON.stringify(s)),
    };
    const room = openRoom({module, app}, store, seats);
    const peers = new Set();
    const bus = channel(room, () => [...peers].filter((c) => c.socket.readyState === 1));
    entry = {room, peers, bus};
    live.set(id, entry);
    return entry;
  }
  function prune() {
    const now = Date.now();
    for (const [id, entry] of live) {
      if (entry.room.expires <= now) {
        for (const c of entry.peers) c.close(1008, 'expired');
        live.delete(id);
      }
    }
    sweep.run(now);
  }
  prune();
  let origin;
  const server = createServer(async (req, res) => {
    const reply = (status, body = '', type = 'application/json') => {
      res.writeHead(status, {...headers, 'Content-Type': type + '; charset=utf-8'});
      res.end(body);
    };
    if (req.headers.host !== origin.slice(7)) return reply(403);
    if (req.method === 'GET' && req.url === '/') return reply(200, page, 'text/html');
    if (req.method !== 'POST' || req.url !== '/rooms') return reply(404);
    if (
      req.headers.origin !== origin ||
      req.headers['transfer-encoding'] ||
      Number(req.headers['content-length'] || 0) !== 0 ||
      !(await canCreate(key, req.headers.authorization))
    )
      return reply(403);
    try {
      const {id, seats, hashes} = await invite(app.settings.players);
      prune();
      if (count.get().n >= roomLimit) return reply(429);
      open(id, hashes);
      live.delete(id); // Free idle Wasm memory. Opening a socket restores the journal.
      return reply(201, JSON.stringify({id, seats}));
    } catch {
      return reply(503);
    }
  });
  const sockets = new WebSocketServer({
    noServer: true,
    perMessageDeflate: false,
    maxPayload: 1024,
    handleProtocols: (set) => (set.has(protocol) ? protocol : false),
  });
  server.on('upgrade', async (req, socket, head) => {
    socket.on('error', () => socket.destroy());
    const deny = () => socket.end('HTTP/1.1 403 Forbidden\r\nConnection: close\r\nContent-Length: 0\r\n\r\n');
    const match = roomPath.exec(req.url);
    if (!match || req.headers.host !== origin.slice(7) || req.headers.origin !== origin) return deny();
    const id = match[1];
    try {
      const digest = await seatHash(req.headers['sec-websocket-protocol']);
      if (!digest || !read.get(id)) return deny();
      const {room, bus, peers} = open(id);
      const player = room.identify(digest);
      if (!player) {
        if (!peers.size) live.delete(id);
        return deny();
      }
      sockets.handleUpgrade(req, socket, head, (ws) => {
        for (const c of peers) if (c.player === player) c.close(4001, 'Seat moved');
        const self = {
          player,
          socket: ws,
          send: (text) => {
            if (ws.bufferedAmount > 65536) throw Error('Slow connection');
            ws.send(text);
          },
          close: (...args) => ws.close(...args),
        };
        peers.add(self);
        ws.on('error', () => ws.terminate());
        ws.on('message', (data, binary) => {
          if (ws.readyState !== 1) return;
          if (binary) return ws.close(1003, 'Text only');
          try {
            bus.receive(self, data.toString());
          } catch {
            for (const c of peers) c.close(1011, 'Reconnect');
            live.delete(id);
          }
        });
        ws.on('close', () => {
          peers.delete(self);
          if (!peers.size) {
            if (live.get(id)?.room === room) live.delete(id);
          } else bus.changed();
        });
        self.send(JSON.stringify({t: 'seat', player}));
        bus.changed();
      });
    } catch {
      deny();
    }
  });
  await new Promise((ok, fail) => server.once('error', fail).listen(port, host, ok));
  origin = 'http://' + host + ':' + server.address().port;
  const timer = setInterval(prune, 60000);
  timer.unref();
  return {
    origin,
    url: origin + '/#host=' + key,
    async close() {
      clearInterval(timer);
      for (const c of sockets.clients) c.terminate();
      sockets.close();
      await new Promise((resolve) => {
        server.close(resolve);
        server.closeAllConnections();
      });
      db.close();
    },
  };
}
