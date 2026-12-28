//! Private host ABI. Only op 2 receives HTTP input. Program installation,
//! journal restoration and verification are driven by the host. The Worker
//! uses ops 0–3. A public practice room also opens local recordings (4–5).
use crate::{
    room::{Access, App, Event, Image, Journal, Reply, Request, Role, Sent},
    runtime::Clock,
};
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::{Value, json};
use std::cell::RefCell;

struct Session {
    app: App,
    journal: Journal,
    access: Access,
    sent: Sent,
}

#[derive(Deserialize)]
struct Setup {
    image: Image,
    members: String,
}

#[derive(Deserialize)]
struct Http {
    authorization: String,
    body: String,
    json: bool,
    /// Wasm has no clock of its own.
    #[serde(default)]
    clock: Option<Clock>,
}

thread_local! {
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
}

#[unsafe(no_mangle)]
pub extern "C" fn shrapnel_room_v1() -> u32 {
    1
}

impl Session {
    fn request(&mut self, http: Http) -> Value {
        let Some(actor) = self.access.authenticate(&http.authorization) else {
            return json!({"reply":Reply::error(401,"unauthorized","A valid session credential is required.")});
        };
        if !http.json {
            return json!({"reply":Reply::error(415,"content_type","Send JSON.")});
        }
        let most = self.app.max_request();
        let mut request = match self.access.request(&actor, http.body.as_bytes(), most) {
            Ok(r) => r,
            Err(reply) => return json!({"reply":reply}),
        };
        if matches!(request, Request::Verify {}) && actor.role == Role::Reviewer {
            // Require a fresh read of durable storage, including on a warm host.
            return json!({"verify":true});
        }
        let have = match &mut request {
            Request::View { have, .. } => have.take(),
            _ => None,
        };
        let mut append = None;
        let journal = self.journal.at(http.clock);
        let reply = journal.dispatch(&self.app, &actor, request, |event| {
            append = Some(json!({"seq":event.seq,"digest":event.digest,
                "record":serde_json::to_string(event)?}));
            Ok(())
        });
        // This instance is private to a single, synchronous host operation.
        // Discard it if the subsequent durable transaction does not commit.
        let mut reply = self.access.present(&actor, reply);
        if let Some(have) = have {
            reply = self.sent.since(&actor, &have, reply);
        }
        json!({"reply":reply, "append":append})
    }
}

pub(super) fn call(op: u32, bytes: &[u8]) -> Result<Value> {
    SESSION.with_borrow_mut(|slot| {
        if op == 0 {
            *slot = None;
            let setup: Setup = serde_json::from_slice(bytes)?;
            let access = Access::keyed(&setup.members)?;
            let app = setup.image.compile()?;
            let journal = Journal::new(&app);
            let result = json!({"fingerprint":app.fingerprint});
            *slot = Some(Session {app,journal,access,sent:Sent::default()});
            return Ok(result);
        }
        let session = slot.as_mut().context("Configure a session first")?;
        match op {
            1 => {
                let batch: Vec<Event> = serde_json::from_slice(bytes)?;
                for event in batch {
                    session.journal.restore(&session.app, &event)?;
                }
                Ok(json!({"head":session.journal.len(),"digest":session.journal.last_hash(&session.app)}))
            }
            2 => Ok(session.request(serde_json::from_slice(bytes)?)),
            3 => Ok(session.journal.report(&session.app)),
            4 => {
                if !session.journal.is_empty() {
                    bail!("Open a new tab to load a recording without losing your work.");
                }
                session.journal = Journal::from_recording(&session.app, bytes, None)?;
                Ok(session.journal.report(&session.app))
            }
            5 => session.journal.verify(&session.app),
            _ => bail!("Unknown session operation"),
        }
    })
}
