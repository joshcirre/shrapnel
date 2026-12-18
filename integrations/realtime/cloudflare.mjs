import {DurableObject} from 'cloudflare:workers';
import {
  canCreate,
  channel,
  hash,
  headers,
  keyPattern,
  openRoom,
  protocol,
  roomPath,
  seatHash,
  secret,
} from './room.mjs';

const reply = (status, body = '', type = 'application/json') =>
  new Response(body, {
    status,
    headers: {...headers, 'Content-Type': type + '; charset=utf-8'},
  });

// Validate the invitation at the edge before touching a Durable Object.
// A guessed room name alone cannot wake or allocate that room.
async function seats(key, id, players) {
  const utf8 = new TextEncoder();
  const hmac = await crypto.subtle.importKey('raw', utf8.encode(key), {name: 'HMAC', hash: 'SHA-256'}, false, [
    'sign',
  ]);
  return Promise.all(
    Array.from({length: players}, async (_, i) => {
      const bytes = await crypto.subtle.sign('HMAC', hmac, utf8.encode('shrapnel.v1/' + id + '/' + (i + 1)));
      return Array.from(new Uint8Array(bytes, 0, 24), (b) => b.toString(16).padStart(2, '0')).join('');
    })
  );
}

export function worker({page, app}) {
  return {
    async fetch(request, env) {
      const {origin, pathname, search} = new URL(request.url);
      if (request.method === 'GET' && pathname === '/' && !search) return reply(200, page, 'text/html');
      const key = env.ROOM_KEY;
      if (!keyPattern.test(key || '')) return reply(503);
      if (search || request.headers.get('Origin') !== origin) return reply(403);
      if (request.method === 'POST' && pathname === '/rooms') {
        if (
          Number(request.headers.get('Content-Length') || 0) !== 0 ||
          !(await canCreate(key, request.headers.get('Authorization')))
        )
          return reply(403);
        const id = secret(16),
          tokens = await seats(key, id, app.settings.players);
        const hashes = await Promise.all(tokens.map(hash));
        const init = await env.ROOMS.getByName(id).fetch('https://room/create', {
          method: 'POST',
          body: JSON.stringify(hashes),
        });
        if (!init.ok) return reply(503);
        return reply(201, JSON.stringify({id, seats: tokens}));
      }
      const match = roomPath.exec(pathname);
      if (!match || request.method !== 'GET' || request.headers.get('Upgrade')?.toLowerCase() !== 'websocket')
        return reply(404);
      const digest = await seatHash(request.headers.get('Sec-WebSocket-Protocol'));
      if (!digest) return reply(403);
      const hashes = await Promise.all((await seats(key, match[1], app.settings.players)).map(hash));
      if (!hashes.includes(digest)) return reply(403);
      return env.ROOMS.getByName(match[1]).fetch(request);
    },
  };
}

const peer = (socket) => ({
  player: socket.deserializeAttachment().player,
  send: (data) => socket.send(data),
  close: (...args) => socket.close(...args),
});

// Bind the trusted program at build time; nothing in a socket message can
// select another program. acceptWebSocket lets an idle match hibernate.
export function durableRoom(program) {
  return class extends DurableObject {
    load(initial) {
      if (this.room && !initial) return;
      const store = this.ctx.storage;
      const sql = store.sql;
      if (initial)
        sql.exec('CREATE TABLE IF NOT EXISTS room (id INTEGER PRIMARY KEY CHECK(id=1), body TEXT NOT NULL)');
      const repo = {
        read: () => JSON.parse(sql.exec('SELECT body FROM room WHERE id=1').toArray()[0]?.body || 'null'),
        write: (state) =>
          store.transactionSync(() => {
            sql.exec('INSERT OR REPLACE INTO room VALUES (1,?)', JSON.stringify(state));
          }),
      };
      this.room = openRoom(program, repo, initial);
      this.bus = channel(this.room, () =>
        this.ctx
          .getWebSockets()
          .filter((ws) => ws.readyState === 1)
          .map(peer)
      );
    }
    async fetch(req) {
      try {
        if (req.method === 'POST' && new URL(req.url).pathname === '/create') {
          this.load(await req.json());
          await this.ctx.storage.setAlarm(this.room.expires);
          return reply(201);
        }
        const digest = await seatHash(req.headers.get('Sec-WebSocket-Protocol'));
        this.load();
        const player = this.room.identify(digest);
        if (!player) return reply(403);
        for (const s of this.ctx.getWebSockets(String(player))) s.close(4001, 'Seat moved');
        const [client, server] = Object.values(new WebSocketPair());
        this.ctx.acceptWebSocket(server, [String(player)]);
        server.serializeAttachment({player});
        server.send(JSON.stringify({t: 'seat', player}));
        this.bus.changed();
        return new Response(null, {
          status: 101,
          webSocket: client,
          headers: {'Sec-WebSocket-Protocol': protocol},
        });
      } catch {
        return reply(403);
      }
    }
    webSocketMessage(socket, data) {
      if (socket.readyState !== 1) return;
      if (typeof data !== 'string' || data.length > 768) return socket.close(1008, 'Bad input');
      try {
        this.load();
        this.bus.receive(peer(socket), data);
      } catch {
        this.room = undefined;
        for (const s of this.ctx.getWebSockets()) s.close(1011, 'Reconnect');
      }
    }
    webSocketClose(socket, code) {
      if (code !== 1006 && socket.readyState !== 3) socket.close(1000, 'Closed');
      if (!this.ctx.getWebSockets().some((s) => s.readyState === 1)) return;
      try {
        this.load();
        this.bus.changed();
      } catch {
        /* expires via alarm */
      }
    }
    webSocketError(socket) {
      socket.close(1011, 'Reconnect');
    }
    async alarm() {
      for (const s of this.ctx.getWebSockets()) s.close(1008, 'expired');
      this.room = undefined;
      await this.ctx.storage.deleteAll();
    }
  };
}
