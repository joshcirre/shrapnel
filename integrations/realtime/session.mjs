// No app data or decisions travel over this channel. Fetch the authorized
// view with the last cursor you actually applied, even after reconnecting.
// `lan` also takes plain HTTP, on a network where you trust everybody.
export function watchSession({url, authorization, lan = false, onCursor, onUnauthorized}) {
  const origin = new URL(url);
  const loopback = ['127.0.0.1', 'localhost', '[::1]'].includes(origin.hostname);
  if (
    origin.href !== origin.origin + '/' ||
    !(origin.protocol === 'https:' || ((loopback || lan) && origin.protocol === 'http:'))
  ) {
    throw new Error('Use a trusted HTTPS origin or loopback HTTP. `lan: true` takes HTTP on your own network.');
  }
  if (
    typeof authorization !== 'string' ||
    !(
      /^Bearer [!-~]{32,256}$/.test(authorization) ||
      (loopback && /^Demo (lead|teammate|agent|observer)$/.test(authorization))
    )
  ) {
    throw new Error('Provide a session credential.');
  }
  const endpoint = new URL('/watch', origin);
  const websocket = new URL(endpoint);
  websocket.protocol = origin.protocol === 'https:' ? 'wss:' : 'ws:';
  const protocol = 'shrapnel.watch.v1';
  let stopped = false;
  let failures = 0;
  let active, retry;
  const waiters = new Set();

  function wake(cursor) {
    for (const resume of waiters) resume(cursor);
  }

  function disconnect() {
    const connection = active;
    active = undefined;
    if (!connection) return;
    clearTimeout(connection.timeout);
    connection.abort.abort();
    connection.socket?.close(1000);
  }

  function close() {
    stopped = true;
    clearTimeout(retry);
    disconnect();
    wake(null);
  }

  async function connect() {
    const connection = (active = {abort: new AbortController()});
    const lost = () => {
      if (stopped || active !== connection) return;
      disconnect();
      const delay = Math.min(30000, 500 * 2 ** Math.min(failures++, 6));
      retry = setTimeout(connect, delay * (0.8 + Math.random() * 0.4));
    };
    // Includes the ticket exchange, upgrade and first cursor. Missing a
    // heartbeat forces a new exchange even if the TCP connection looks open.
    connection.timeout = setTimeout(lost, 10000);
    try {
      const response = await fetch(endpoint, {
        method: 'POST',
        headers: {authorization},
        cache: 'no-store',
        credentials: 'omit',
        redirect: 'error',
        signal: connection.abort.signal,
      });
      if (active !== connection) return;
      if (response.status === 401) {
        close();
        onUnauthorized?.();
        return;
      }
      if ([403, 404, 405].includes(response.status)) {
        disconnect(); // Older host or proxy blocking sockets. Keep using HTTP.
        return;
      }
      if (!response.ok) return lost();
      const {ticket} = await response.json();
      if (active !== connection) return;
      if (typeof ticket !== 'string' || !/^[0-9a-f]{64}$/.test(ticket)) return lost();
      const socket = (connection.socket = new WebSocket(websocket, [protocol, 'ticket.' + ticket]));
      socket.onclose = socket.onerror = lost;
      socket.onmessage = ({data}) => {
        if (active !== connection) return;
        if (socket.protocol !== protocol || typeof data !== 'string' || data.length > 64) return lost();
        if (data !== 'pong') {
          let frame;
          try {
            frame = JSON.parse(data);
          } catch {
            return lost();
          }
          if (
            !Number.isSafeInteger(frame?.cursor) ||
            frame.cursor < 0 ||
            Object.keys(frame).length !== 1 ||
            frame.cursor < connection.cursor
          )
            return lost();
          connection.cursor = frame.cursor;
          failures = 0;
        } else if (connection.cursor === undefined) return lost();
        clearTimeout(connection.timeout);
        connection.timeout = setTimeout(() => {
          if (active !== connection) return;
          connection.timeout = setTimeout(lost, 10000);
          try {
            socket.send('ping');
          } catch {
            lost();
          }
        }, 25000);
        if (data !== 'pong') {
          wake(connection.cursor);
          onCursor?.(connection.cursor);
        }
      };
    } catch {
      lost();
    }
  }

  // Agent loops can wait on the last *observed* cursor. An advance that
  // raced the HTTP response resolves immediately. While disconnected, wake
  // the loop once per second so it can still read from an HTTP-only host.
  function waitAfter(since) {
    if (!Number.isSafeInteger(since) || since < 0) throw new Error('Use the last observed cursor.');
    if (stopped) return Promise.resolve(null);
    if (active?.cursor > since) return Promise.resolve(active.cursor);
    return new Promise((resolve) => {
      const resume = (cursor) => {
        if (cursor !== null && cursor <= since) return;
        waiters.delete(resume);
        clearInterval(timer);
        resolve(cursor);
      };
      const timer = setInterval(() => {
        if (active?.cursor === undefined) resume(null);
      }, 1000);
      waiters.add(resume);
    });
  }

  if (typeof WebSocket === 'function') void connect();
  return {
    close,
    waitAfter,
    get cursor() {
      return active?.cursor;
    },
  };
}
