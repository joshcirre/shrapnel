//! Shared sessions. This is the same deterministic state machine in the
//! native server, the Worker, and the language's executable scenarios.
//! Transport supplies identity and durable storage, never application rules.
mod access;
#[cfg(feature = "native")]
mod compare;
mod decisions;
mod journal;
#[cfg(feature = "cloud")]
pub mod postgres;
mod recording;
mod scenarios;
#[cfg(feature = "native")]
pub mod storage;
#[cfg(feature = "native")]
pub mod trial;
mod views;

use crate::{
    digest,
    language::{Names, Program},
    play::FieldError,
    runtime::{Choice, Decision, Entry, Execution, Projection, Row, State},
};
pub use access::Access;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc};

pub const MAX_REQUEST: usize = 16 * 1024;
pub const MAX_IMAGE: usize = 2 * 1024 * 1024;
const MAX_LOG_BYTES: usize = 8 * 1024 * 1024;
// Leave space for the compact envelope, delimiters and trailing newline.
pub(crate) const MAX_RECORDING_BYTES: usize = MAX_LOG_BYTES + 64 * 1024;
const MAX_EVENTS: usize = 4096;
const MAX_ROOMS: usize = 32;
const MAX_REVIEWS: usize = 16;
const FORMAT: &str = "shrapnel.session/1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Reviewer,
    Agent,
    Observer,
}

impl Role {
    fn channel(self) -> &'static str {
        match self {
            Self::Reviewer => "web",
            Self::Agent => "agent",
            Self::Observer => "observer",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Actor {
    pub id: String,
    pub role: Role,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum Pick {
    Number(usize),
    Name(String),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    Choose {
        choice: Pick,
        #[serde(default, skip_serializing_if = "Row::is_empty")]
        fields: Row,
    },
    Approve {
        proposal: usize,
    },
    Reject {
        proposal: usize,
        reason: String,
    },
    Fork {
        name: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Mutation {
    pub room: String,
    pub at: usize,
    pub id: String,
    pub action: Operation,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    View {
        #[serde(default = "main_room")]
        room: String,
        at: Option<usize>,
        since: Option<usize>,
        #[serde(default)]
        brief: bool,
    },
    Change(Mutation),
    /// Operations exposed to model harnesses require an agent
    /// credential. A misconfigured reviewer key can never turn their calls
    /// into direct mutations.
    Observe {
        #[serde(default = "main_room")]
        room: String,
    },
    Preview {
        #[serde(default = "main_room")]
        room: String,
        at: usize,
        choice: Pick,
        #[serde(default)]
        fields: Row,
    },
    Propose {
        #[serde(default = "main_room")]
        room: String,
        at: usize,
        choice: Pick,
        #[serde(default)]
        fields: Row,
    },
    Verify {},
    /// Read a bounded page from a specific verified prefix. Permission
    /// comes only from the host's authenticated membership configuration.
    Recording {
        after: usize,
        through: usize,
        digest: String,
        #[serde(skip)]
        authorized: bool,
    },
}

#[cfg(feature = "native")]
impl Request {
    fn writes(&self) -> bool {
        matches!(self, Self::Change(_) | Self::Propose { .. })
    }
}

fn main_room() -> String {
    "main".to_owned()
}

fn valid_name(s: &str) -> bool {
    (1..=48).contains(&s.len())
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
}

/// An internal journal record. Clients may submit requests, never events.
/// The digest pins the resolved decision, observations, effects and lineage.
/// It detects replay drift. It is not a signature.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub seq: usize,
    pub actor: Actor,
    pub request: Mutation,
    pub decision: Option<Decision>,
    pub digest: String,
}

#[derive(Debug, Serialize)]
pub struct Reply {
    pub status: u16,
    pub body: Value,
}

impl Reply {
    fn ok(body: Value) -> Self {
        Self { status: 200, body }
    }

    pub fn error(status: u16, code: &str, message: &str) -> Self {
        Self {
            status,
            body: json!({"error":message,"code":code}),
        }
    }

    fn problem(error: anyhow::Error) -> Self {
        if let Some(reason) = error.downcast_ref::<Problem>() {
            let mut reply = Self::error(reason.status, reason.code, &reason.message);
            if let Some(at) = reason.current {
                reply.body["revision"] = json!(at);
            }
            return reply;
        }
        let mut reply = Self::error(422, "invalid_choice", &format!("{error:#}"));
        if let Some(invalid) = error.downcast_ref::<FieldError>() {
            reply.body["field"] = json!(invalid.field);
        }
        reply
    }
}

#[derive(Debug)]
struct Problem {
    status: u16,
    code: &'static str,
    message: String,
    current: Option<usize>,
}
impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for Problem {}

fn problem(status: u16, code: &'static str, message: impl Into<String>) -> anyhow::Error {
    Problem {
        status,
        code,
        message: message.into(),
        current: None,
    }
    .into()
}

#[derive(Debug)]
struct Proposal {
    id: usize,
    author: Actor,
    label: String,
    detail: Option<String>,
    fields: Vec<Value>,
    choice_hash: String,
    // Point reads and writes live here. Unchanged rows read during scans
    // share their original immutable table with the corresponding snapshot.
    entry: Entry,
    scans: State,
}

#[derive(Clone, Debug, Serialize)]
struct Stamp {
    at: usize,
    actor: Actor,
    kind: &'static str,
    label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    proposal: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

#[derive(Clone)]
struct Snapshot {
    state: State,
    pending: Vec<Arc<Proposal>>,
    stamp: Option<Stamp>,
}

struct Room {
    // Index 0 is the seed. Forks share their prefix, including table nodes.
    frames: Vec<Arc<Snapshot>>,
}

impl Room {
    fn revision(&self) -> usize {
        self.frames.len() - 1
    }
    fn snapshot(&self, at: usize) -> Result<&Snapshot> {
        self.frames.get(at).map(AsRef::as_ref).ok_or_else(|| {
            problem(
                404,
                "unknown_checkpoint",
                format!("No checkpoint {at} in this room."),
            )
        })
    }
}

pub struct App {
    program: Program,
    grants: Names,
    seed: State,
    pub fingerprint: String,
}

/// Trusted deployment data. Participant credentials are always separate.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Image {
    pub source: String,
    pub seed: String,
    pub grants: Names,
}

impl Image {
    pub fn compile(&self) -> Result<App> {
        ensure!(
            serde_json::to_vec(self)?.len() <= MAX_IMAGE,
            "Session source and seed exceed 2 MiB"
        );
        let program = crate::language::compile(&self.source)?;
        ensure!(
            self.grants.is_subset(&program.grants()),
            "Unknown session capability"
        );
        let seed = program.seed(&self.seed)?;
        let app = App::new(program, seed, self.grants.clone())?;
        app.scenarios()?;
        Ok(app)
    }
}

pub fn parse_request(body: &[u8]) -> std::result::Result<Request, Reply> {
    if body.len() > MAX_REQUEST {
        return Err(Reply::error(
            413,
            "too_large",
            "A session request can use at most 16 KiB.",
        ));
    }
    serde_json::from_slice(body).map_err(|error| {
        Reply::error(
            400,
            "bad_request",
            &format!("Invalid session request. {error}"),
        )
    })
}

impl App {
    pub fn into_player(self) -> Result<crate::play::Player> {
        crate::play::Player::new(self.program, self.seed, self.grants)
    }
    pub fn new(program: Program, seed: State, grants: Names) -> Result<Self> {
        ensure!(
            program.screen.is_some(),
            "Add a screen to serve this workspace"
        );
        let fingerprint = digest(&(FORMAT, &program, &seed, &grants))?;
        let app = Self {
            program,
            seed,
            grants,
            fingerprint,
        };
        for role in [Role::Reviewer, Role::Agent, Role::Observer] {
            app.screen(&app.seed, role, false)?;
        }
        Ok(app)
    }

    fn screen(&self, state: &State, role: Role, paint: bool) -> Result<Projection> {
        self.program
            .project_frame(state, &self.grants, role.channel(), paint)
    }
}

pub struct Journal {
    rooms: BTreeMap<String, Room>,
    events: Vec<Event>,
    ids: BTreeMap<(String, String), usize>,
    bytes: usize,
}

impl Journal {
    pub fn last_hash<'a>(&'a self, app: &'a App) -> &'a String {
        self.events.last().map_or(&app.fingerprint, |e| &e.digest)
    }
    pub fn new(app: &App) -> Self {
        let initial = Snapshot {
            state: app.seed.clone(),
            pending: vec![],
            stamp: None,
        };
        Self {
            rooms: BTreeMap::from([(
                main_room(),
                Room {
                    frames: vec![Arc::new(initial)],
                },
            )]),
            events: Vec::new(),
            ids: BTreeMap::new(),
            bytes: 0,
        }
    }
    pub fn len(&self) -> usize {
        self.events.len()
    }
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
    fn room(&self, name: &str) -> Result<&Room> {
        self.rooms
            .get(name)
            .ok_or_else(|| problem(404, "unknown_room", "This room does not exist."))
    }
}
