// Cursor-only subscriptions for a SQLite-backed Durable Object. The host
// authenticates the ticket request and supplies its verified journal head.
// There is no per-socket app state to restore when the object hibernates.
const protocol = 'shrapnel.watch.v1';
const limit = 128;
const ttl = 15_000;
const hex = (bytes) => Array.from(bytes, (n) => n.toString(16).padStart(2, '0')).join('');
const hash = async (value) =>
  hex(new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(value))));
const fail = (status) => new Response(null, {status, headers: {'Cache-Control': 'no-store'}});

export class SessionUpdates {
  constructor(ctx, members) {
    this.ctx = ctx;
    this.ready = hash(members)
      .then((epoch) => {
        ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair('ping', 'pong'));
        this.epoch = epoch;
        return true;
      })
      .catch(() => false);
  }

  prepareTickets() {
    if (!this.initialized) {
      this.ctx.storage.sql.exec(
        'CREATE TABLE IF NOT EXISTS watch_tickets (digest TEXT PRIMARY KEY, expires INTEGER NOT NULL)'
      );
      this.initialized = true;
    }
  }

  // Persist only a digest bound to this membership configuration. A restart
  // can redeem a pending ticket but rotating the keys revokes it.
  async issue() {
    const ticket = hex(crypto.getRandomValues(new Uint8Array(32)));
    const digest = await hash(this.epoch + ticket);
    const {storage} = this.ctx;
    if (this.ctx.getWebSockets().length >= limit) return fail(429);
    this.prepareTickets();
    const stored = storage.transactionSync(() => {
      const now = Date.now();
      storage.sql.exec('DELETE FROM watch_tickets WHERE expires <= ?', now);
      if (storage.sql.exec('SELECT COUNT(*) AS n FROM watch_tickets').one().n >= limit) return false;
      storage.sql.exec('INSERT INTO watch_tickets VALUES(?,?)', digest, now + ttl);
      return true;
    });
    if (!stored) return fail(429);
    return Response.json({ticket}, {headers: {'Cache-Control': 'no-store', 'Referrer-Policy': 'no-referrer'}});
  }

  async upgrade(request, current) {
    if (request.headers.get('Upgrade')?.toLowerCase() !== 'websocket') return fail(400);
    const offered = request.headers
      .get('Sec-WebSocket-Protocol')
      ?.split(',')
      .map((item) => item.trim());
    if (offered?.length !== 2 || offered[0] !== protocol || !/^ticket\.[0-9a-f]{64}$/.test(offered[1]))
      return fail(401);
    const digest = await hash(this.epoch + offered[1].slice(7));
    this.prepareTickets();
    // No await between consuming the ticket, subscribing and sending the
    // latest head. A concurrent commit is either in that head or broadcast.
    const row = this.ctx.storage.sql
      .exec('DELETE FROM watch_tickets WHERE digest=? RETURNING expires', digest)
      .toArray()[0];
    if (!row || Date.now() >= row.expires) return fail(401);
    if (this.ctx.getWebSockets().length >= limit) return fail(429);
    const cursor = current();
    const [client, server] = Object.values(new WebSocketPair());
    this.ctx.acceptWebSocket(server);
    server.serializeAttachment({epoch: this.epoch});
    server.send(JSON.stringify({cursor}));
    return new Response(null, {status: 101, webSocket: client, headers: {'Sec-WebSocket-Protocol': protocol}});
  }

  publish(cursor) {
    if (!this.epoch) return;
    const data = JSON.stringify({cursor});
    let peers;
    try {
      peers = this.ctx.getWebSockets();
    } catch {
      return;
    }
    for (const ws of peers) {
      try {
        if (ws.deserializeAttachment()?.epoch !== this.epoch) ws.close(1008, 'Renew your subscription');
        else ws.send(data);
      } catch {
        // No peer failure may change the receipt for a committed decision.
        try {
          ws.close(1011, 'Reconnect');
        } catch {}
      }
    }
  }
}
