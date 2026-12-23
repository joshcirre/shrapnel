//! Sockets carry a journal cursor, never a view, decision or participant key.
//! A browser can authenticate a POST but cannot set an Authorization header
//! on an upgrade. Exchange the credential for a single-use, read-only ticket.
use super::{Host, header, response};
use axum::{
    extract::{
        FromRequestParts,
        ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade},
    },
    http::request::Parts,
    response::Response,
};
use serde_json::json;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    sync::{Semaphore, watch},
    time::{interval, timeout},
};

const LIMIT: usize = 128;
const TTL: Duration = Duration::from_secs(15);
const PROTOCOL: &str = "shrapnel.watch.v1";

pub(super) struct Updates {
    /// Each with the time when it ends, and the members of when it was given.
    tickets: Mutex<HashMap<String, (Instant, usize)>>,
    streams: Arc<Semaphore>,
    head: watch::Sender<Option<usize>>,
    /// How often the members changed.
    members: watch::Sender<usize>,
}

impl Updates {
    pub(super) fn new(cursor: usize) -> Self {
        Self {
            tickets: Mutex::new(HashMap::new()),
            streams: Arc::new(Semaphore::new(LIMIT)),
            head: watch::Sender::new(Some(cursor)),
            members: watch::Sender::new(0),
        }
    }

    /// Somebody can have left. Everybody else comes back with their key.
    pub(super) fn renew(&self) {
        self.members.send_modify(|times| *times += 1);
    }

    /// Hear of each step that somebody makes.
    pub(super) fn listen(&self) -> watch::Receiver<Option<usize>> {
        self.head.subscribe()
    }

    pub(super) fn publish(&self, cursor: usize) {
        // Slow clients need only the newest cursor, not an unbounded event queue.
        self.head.send_if_modified(|previous| {
            if previous.is_some_and(|old| cursor <= old) {
                return false;
            }
            *previous = Some(cursor);
            true
        });
    }

    pub(super) fn issue(&self) -> Response {
        let mut bytes = [0; 32];
        if getrandom::fill(&mut bytes).is_err() {
            return response(503, "text/plain", "Watch unavailable");
        }
        let ticket: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let mut tickets = self.tickets.lock().unwrap();
        let now = Instant::now();
        tickets.retain(|_, (until, _)| now < *until);
        if tickets.len() >= LIMIT || self.streams.available_permits() == 0 {
            return response(429, "text/plain", "Too many subscriptions");
        }
        tickets.insert(ticket.clone(), (now + TTL, *self.members.borrow()));
        response(
            200,
            "application/json",
            json!({"ticket":ticket}).to_string(),
        )
    }
}

impl Host {
    async fn catch_up(self: &Arc<Self>) -> bool {
        let host = self.clone();
        if matches!(
            tokio::task::spawn_blocking(move || host.refresh()).await,
            Ok(Ok(()))
        ) {
            return true;
        }
        // A storage outage must not leave subscribers looking at a
        // permanently stale view on an apparently healthy connection.
        self.updates.head.send_replace(None);
        false
    }

    pub(super) async fn upgrade(self: &Arc<Self>, mut parts: Parts) -> Response {
        let Ok(ws) = WebSocketUpgrade::from_request_parts(&mut parts, &()).await else {
            return response(400, "text/plain", "Expected WebSocket upgrade");
        };
        let ticket = header(&parts.headers, "sec-websocket-protocol")
            .and_then(|value| value.split_once(','))
            .filter(|(protocol, _)| protocol.trim() == PROTOCOL)
            .and_then(|(_, token)| token.trim().strip_prefix("ticket."))
            .filter(|token| token.len() == 64);
        let ticket = ticket.and_then(|token| self.updates.tickets.lock().unwrap().remove(token));
        let mut members = self.updates.members.subscribe();
        let given = *members.borrow_and_update();
        if ticket.is_none_or(|(until, by)| Instant::now() >= until || by != given) {
            return response(401, "text/plain", "Invalid watch ticket");
        }
        let Ok(permit) = self.updates.streams.clone().try_acquire_owned() else {
            return response(429, "text/plain", "Too many subscriptions");
        };
        let head = self.updates.head.subscribe();
        if !self.catch_up().await {
            return response(503, "text/plain", "Watch unavailable");
        }
        ws.protocols([PROTOCOL])
            .max_frame_size(1024)
            .max_message_size(1024)
            .on_upgrade(move |socket| async move {
                let _permit = permit;
                stream(socket, head, members).await;
            })
    }
}

// Commits from this host publish synchronously. Check other processes once
// per host, only while somebody is listening, regardless of socket count.
pub(super) async fn follow(host: Arc<Host>) {
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        if host.updates.head.receiver_count() != 0 {
            host.access();
            host.catch_up().await;
        }
    }
}

async fn stream(
    mut ws: WebSocket,
    mut head: watch::Receiver<Option<usize>>,
    mut members: watch::Receiver<usize>,
) {
    let mut heartbeat = interval(Duration::from_secs(30));
    heartbeat.tick().await;
    let mut waiting = false;
    // Capture the current head *after* subscribing. This also closes the
    // gap between a reader's initial view and a successful reconnect.
    head.mark_changed();
    loop {
        let message = tokio::select! {
            changed = head.changed() => {
                if changed.is_err() { break; }
                let Some(cursor) = *head.borrow_and_update() else { break; };
                Message::Text(json!({"cursor":cursor}).to_string().into())
            }
            _ = members.changed() => break,
            _ = heartbeat.tick() => {
                if waiting { break; }
                waiting = true;
                Message::Ping(Default::default())
            }
            incoming = ws.recv() => match incoming {
                Some(Ok(Message::Pong(_))) => { waiting = false; continue; }
                Some(Ok(Message::Ping(_))) => continue,
                Some(Ok(Message::Text(text))) if text.as_str() == "ping" => Message::Text("pong".into()),
                Some(Ok(Message::Close(_))) => {
                    // Tungstenite queues the reciprocal close on read. Poll
                    // once more to flush it before dropping the transport.
                    let _ = timeout(Duration::from_secs(2), ws.recv()).await;
                    break;
                }
                Some(Ok(Message::Binary(_) | Message::Text(_))) =>
                    Message::Close(Some(CloseFrame { code: 1008, reason: "Read-only subscription".into() })),
                _ => break,
            }
        };
        let closing = matches!(message, Message::Close(_));
        if !matches!(
            timeout(Duration::from_secs(5), ws.send(message)).await,
            Ok(Ok(()))
        ) {
            break;
        }
        if closing {
            let _ = timeout(Duration::from_secs(2), ws.recv()).await;
            break;
        }
    }
}
