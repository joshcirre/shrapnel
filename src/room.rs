//! Shared sessions. This is the same deterministic state machine in the
//! native server, the Worker, and the language's executable scenarios.
//! Transport supplies identity and durable storage, never application rules.
mod access;
#[cfg(feature = "native")]
mod archive;
#[cfg(feature = "native")]
mod compare;
mod decisions;
#[cfg(feature = "native")]
pub mod hunt;
mod journal;
#[cfg(feature = "cloud")]
pub mod postgres;
mod recording;
mod refusals;
#[cfg(feature = "native")]
mod rehearse;
#[cfg(feature = "native")]
pub mod report;
#[cfg(feature = "native")]
mod rules;
mod scenarios;
#[cfg(feature = "native")]
pub mod storage;
#[cfg(feature = "native")]
pub mod trial;
pub mod upgrade;
mod views;

use crate::{
    digest,
    language::{Names, Program, Tenant},
    play::FieldError,
    runtime::{Call, Choice, Decision, Entry, Execution, Projection, Row, State, Trace},
};
pub use access::Access;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{borrow::Cow, collections::BTreeMap, sync::Arc};

pub const MAX_REQUEST: usize = 16 * 1024;
pub const MAX_IMAGE: usize = 2 * 1024 * 1024;
const MAX_LOG_BYTES: usize = 8 * 1024 * 1024;
// Leave space for the compact envelope, delimiters and trailing newline.
pub(crate) const MAX_RECORDING_BYTES: usize = MAX_LOG_BYTES + 64 * 1024;
const MAX_EVENTS: usize = 4096;
const MAX_ROOMS: usize = 256;
const MAX_REVIEWS: usize = 16;
const MAX_REFUSALS: usize = 10_000;
/// How many earlier decisions a view lists.
const RECENT: usize = 20;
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

#[derive(Clone, Debug, Deserialize)]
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
    /// Stop offering something that failed before an update.
    Dismiss {
        number: usize,
    },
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

    /// A step that may be too old to be in memory.
    fn earlier(&self) -> Option<(&str, usize)> {
        match self {
            Self::View {
                room, at: Some(at), ..
            } => Some((room, *at)),
            Self::Change(input) if matches!(input.action, Operation::Fork { .. }) => {
                Some((&input.room, input.at))
            }
            _ => None,
        }
    }

    /// Whether the room has not come to the step that this would make.
    fn unmade(&self, journal: &Journal) -> bool {
        let (name, at) = match self {
            Self::Change(input) => (input.target(), input.at),
            Self::Propose { room, at, .. } => (room.as_str(), *at),
            _ => return false,
        };
        let room = journal.rooms.get(name);
        room.is_none_or(|room| room.revision() <= at)
    }

    /// The ID that a repeated request would have again.
    fn receipt(&self) -> Result<Option<String>> {
        Ok(match self {
            Self::Change(input) => Some(input.id.clone()),
            Self::Propose {
                room,
                at,
                choice,
                fields,
            } => {
                let input = Mutation::agent(room.clone(), *at, choice.clone(), fields.clone())?;
                Some(input.id)
            }
            _ => None,
        })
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
        let code = if refusals::fault(&error) {
            refusals::FAULT
        } else {
            "invalid_choice"
        };
        let mut reply = Self::error(422, code, &format!("{error:#}"));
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

#[derive(Debug, Serialize, Deserialize)]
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

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Stamp {
    at: usize,
    actor: Actor,
    kind: Cow<'static, str>,
    label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    proposal: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Snapshot {
    state: State,
    pending: Vec<Arc<Proposal>>,
    stamp: Option<Stamp>,
    // Which program produced this checkpoint. Zero is the original.
    era: usize,
}

/// Where a fork began. Its earlier steps belong to the other room.
#[derive(Clone, Serialize, Deserialize)]
struct Origin {
    room: String,
    at: usize,
}

struct Room {
    // Step 0 is the seed. Forks share their prefix, including table nodes.
    // A long room keeps only its latest steps here. Storage has the others.
    frames: Vec<Arc<Snapshot>>,
    /// The step of the first frame.
    start: usize,
    /// What happened just before that, to list in a view.
    trail: Vec<Stamp>,
    from: Option<Origin>,
}

impl Room {
    fn new(first: Snapshot) -> Self {
        Self {
            frames: vec![Arc::new(first)],
            start: 0,
            trail: vec![],
            from: None,
        }
    }
    fn revision(&self) -> usize {
        self.start + self.frames.len() - 1
    }
    fn holds(&self, at: usize) -> bool {
        (self.start..=self.revision()).contains(&at)
    }
    fn snapshot(&self, at: usize) -> Result<&Snapshot> {
        at.checked_sub(self.start)
            .and_then(|index| self.frames.get(index))
            .map(AsRef::as_ref)
            .ok_or_else(|| {
                problem(
                    404,
                    "unknown_checkpoint",
                    format!("No checkpoint {at} in this room."),
                )
            })
    }
    /// What happened in the steps up to `at`, oldest first.
    fn stamps(&self, after: usize, at: usize) -> Vec<&Stamp> {
        let held = self.frames.iter().filter_map(|frame| frame.stamp.as_ref());
        self.trail
            .iter()
            .chain(held)
            .filter(|stamp| stamp.at > after && stamp.at <= at)
            .collect()
    }
    /// Everything up to one of its steps, as the start of another room.
    fn prefix(&self, at: usize) -> Result<Self> {
        self.snapshot(at)?;
        Ok(Self {
            frames: self.frames[..=at - self.start].to_vec(),
            start: self.start,
            trail: self.trail.clone(),
            from: self.from.clone(),
        })
    }
}

pub struct App {
    program: Program,
    grants: Names,
    seed: State,
    pub fingerprint: String,
    // Set while rehearsing a change, to learn which rules the history reached.
    trace: Option<Trace>,
}

/// Trusted deployment data. Participant credentials are always separate.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Image {
    pub source: String,
    pub seed: String,
    pub grants: Names,
    /// Present when this is a customer's version of another app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant: Option<Tenant>,
    /// Present when a session starts with its own rows. Drills are written
    /// for the app's rows, so they keep using those.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drill_seed: Option<String>,
}

impl Image {
    pub fn compile(&self) -> Result<App> {
        ensure!(
            serde_json::to_vec(self)?.len() <= MAX_IMAGE,
            "Session source and seed exceed 2 MiB"
        );
        let program = match &self.tenant {
            Some(tenant) => {
                let bundle = tenant.expand()?;
                ensure!(
                    bundle.source() == self.source,
                    "{}'s file does not produce the program stored with it.",
                    tenant.name
                );
                bundle.compile()?
            }
            None => crate::language::compile(&self.source)?,
        };
        ensure!(
            self.grants.is_subset(&program.grants()),
            "Unknown session capability"
        );
        let own = self.drill_seed.as_deref();
        let who = self.tenant.as_ref();
        Ok(App::checked(program, self.grants.clone(), &self.seed, own, who)?.0)
    }
}

/// A short-lived code for a person to repeat. It covers everything in `value`.
#[cfg(feature = "native")]
pub fn code(value: &impl Serialize) -> Result<String> {
    digest(value)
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
            trace: None,
        };
        for role in [Role::Reviewer, Role::Agent, Role::Observer] {
            app.screen(&app.seed, role, false)?;
        }
        Ok(app)
    }

    /// Run every drill, on `drill_seed` if the session starts with other rows.
    /// Returns the app with its own rows in place, and the names of the drills.
    pub fn checked(
        program: Program,
        grants: Names,
        seed: &str,
        drill_seed: Option<&str>,
        customer: Option<&Tenant>,
    ) -> Result<(Self, Vec<String>)> {
        let rows = program.seed(drill_seed.unwrap_or(seed))?;
        let app = Self::new(program, rows, grants)?;
        let drills = match customer {
            None => app.scenarios()?,
            Some(tenant) => {
                let titles: Vec<_> = app.program.scenarios.keys().cloned().collect();
                for title in &titles {
                    tenant
                        .explain(title, app.scenario(title))
                        .with_context(|| format!("{}'s version fails a drill", tenant.name))?;
                }
                titles
            }
        };
        if drill_seed.is_none() {
            return Ok((app, drills));
        }
        let rows = app
            .program
            .seed(seed)
            .context("The session's own starting rows do not fit the app")?;
        Ok((Self::new(app.program, rows, app.grants)?, drills))
    }

    /// Whether these rows fit the tables and the page opens on them.
    pub fn fits(&self, seed: &str) -> Result<()> {
        let rows = self.program.seed(seed)?;
        for role in [Role::Reviewer, Role::Agent, Role::Observer] {
            self.screen(&rows, role, false)?;
        }
        Ok(())
    }

    fn screen(&self, state: &State, role: Role, paint: bool) -> Result<Projection> {
        self.program.project_target(
            state,
            &self.grants,
            role.channel(),
            paint,
            false,
            self.trace.as_ref(),
        )
    }

    fn simulate(&self, state: &State, version: i64, call: Call) -> Result<Execution> {
        self.program
            .simulate(state, version, call, &self.grants, &[], self.trace.as_ref())
    }
}

pub struct Journal {
    rooms: BTreeMap<String, Room>,
    /// The latest decisions. Storage has the first `dropped` ones.
    events: Vec<Event>,
    dropped: usize,
    ids: BTreeMap<(String, String), usize>,
    bytes: usize,
    /// Hosts that keep everything in memory stop at a fixed length.
    endless: bool,
    /// Older steps, or an older decision, read from storage for the request
    /// being answered.
    older: Vec<(String, Room)>,
    recalled: Option<Event>,
    /// The same for decisions that somebody downloads.
    #[cfg(feature = "native")]
    page: Vec<Event>,
    /// What became of attempts from before an update, by their index.
    #[cfg(feature = "native")]
    offers: BTreeMap<usize, Option<report::Offer>>,
    // Programs this session has left behind, with the upgrade that ended each.
    past: Vec<Arc<App>>,
    upgrades: Vec<upgrade::Upgrade>,
    tip: Option<String>,
    refusals: Vec<refusals::Refusal>,
    // The last attempt a rule turned away. A host that keeps them takes it.
    refused: Option<refusals::Refusal>,
    /// The session has it already.
    known: bool,
}

impl Journal {
    pub fn last_hash<'a>(&'a self, app: &'a App) -> &'a String {
        self.tip.as_ref().unwrap_or(&app.fingerprint)
    }
    pub fn new(app: &App) -> Self {
        let initial = Snapshot {
            state: app.seed.clone(),
            pending: vec![],
            stamp: None,
            era: 0,
        };
        Self {
            rooms: BTreeMap::from([(main_room(), Room::new(initial))]),
            ..Self::empty()
        }
    }
    fn empty() -> Self {
        Self {
            rooms: BTreeMap::new(),
            events: Vec::new(),
            dropped: 0,
            ids: BTreeMap::new(),
            bytes: 0,
            endless: false,
            older: Vec::new(),
            recalled: None,
            #[cfg(feature = "native")]
            page: Vec::new(),
            #[cfg(feature = "native")]
            offers: BTreeMap::new(),
            past: Vec::new(),
            upgrades: Vec::new(),
            tip: None,
            refusals: Vec::new(),
            refused: None,
            known: false,
        }
    }
    pub fn len(&self) -> usize {
        self.dropped + self.events.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn room(&self, name: &str) -> Result<&Room> {
        self.rooms
            .get(name)
            .ok_or_else(|| problem(404, "unknown_room", "This room does not exist."))
    }
    /// The steps in memory that include this one, wherever they came from.
    fn holding(&self, name: &str, at: usize) -> Result<&Room> {
        let room = self.room(name)?;
        if room.holds(at) {
            return Ok(room);
        }
        let mut older = self.older.iter();
        let found = older.find(|(other, held)| other == name && held.holds(at));
        Ok(found.map_or(room, |(_, held)| held))
    }
}
