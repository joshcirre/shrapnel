//! Shared sessions. This is the same deterministic state machine in the
//! native server, the Worker, and the language's executable scenarios.
//! Transport supplies identity and durable storage, never application rules.
mod access;
#[cfg(feature = "native")]
mod ahead;
#[cfg(feature = "native")]
mod archive;
mod calls;
#[cfg(feature = "native")]
pub mod clock;
#[cfg(feature = "native")]
mod compare;
mod decisions;
mod files;
#[cfg(feature = "native")]
pub mod hunt;
mod journal;
#[cfg(feature = "native")]
mod opening;
mod pages;
mod people;
#[cfg(feature = "cloud")]
pub mod postgres;
#[cfg(feature = "native")]
mod reading;
mod recording;
mod refusals;
#[cfg(feature = "native")]
mod rehearse;
#[cfg(feature = "native")]
pub mod report;
#[cfg(feature = "native")]
mod rules;
mod scenarios;
mod sent;
#[cfg(feature = "native")]
pub mod storage;
#[cfg(feature = "native")]
mod strangers;
#[cfg(feature = "native")]
pub mod trial;
pub mod upgrade;
mod views;
mod way;
#[cfg(feature = "native")]
pub mod weigh;
mod words;

use crate::{
    digest,
    language::{Names, Program, Tenant, is_person},
    play::FieldError,
    runtime::{
        Call, Choice, Clock, Decision, Entry, Execution, Listed, Projection, Row, State, Table,
        Trace, saying,
    },
};
pub use access::Access;
use anyhow::{Context, Result, bail, ensure};
pub use calls::{Asked, EXTRA, MAX_CALL, Through, instead, named};
#[cfg(feature = "native")]
pub use journal::only_calls;
#[cfg(feature = "native")]
pub use scenarios::{alike, few};
pub use sent::Sent;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
#[cfg(feature = "native")]
pub use views::Notices;
pub use views::names;

/// A stored decision has the text twice, and no version reads one beyond
/// `MAX_EVENT`. How many letters that is depends on the text, so only the page
/// says it, about the text that somebody typed.
const MAX_REQUEST: usize = 60 * 1024;
const MAX_EVENT: usize = 128 * 1024;
/// The same for a program that takes files. A row on Cloudflare can have 2 MB.
const MAX_FILE_REQUEST: usize = 640 * 1024;
const MAX_FILE_EVENT: usize = 1536 * 1024;
/// What a model writes, a line at a time.
#[cfg(feature = "native")]
pub const MAX_ANSWER: usize = 16 * 1024;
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

/// Who acts, as the rows of a program that asks for `me()` have it.
type Me = Arc<str>;
/// Somebody the program can't know, to see whether their page opens too.
const SOMEBODY: &str = "Somebody";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Reviewer,
    Agent,
    Observer,
    /// A sensor, a keypad or a script. It has no page, and can only call what
    /// has `pub(http)`.
    Device,
}

const EVERYONE: [Role; 3] = [Role::Reviewer, Role::Agent, Role::Observer];

impl Role {
    fn channel(self) -> &'static str {
        match self {
            Self::Reviewer => "web",
            Self::Agent => "agent",
            Self::Observer => "observer",
            Self::Device => "http",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Actor {
    pub id: String,
    pub role: Role,
}

impl Actor {
    /// Who the record names for a reply that the host got from a command.
    pub fn model() -> Self {
        Self {
            id: "Model".into(),
            role: Role::Device,
        }
    }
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
    /// Bring back the rows of an earlier step, to undo or redo one decision. A
    /// version from before this stops at the name and quotes it.
    #[serde(rename = "undo_from_a_newer_version", alias = "undo")]
    Undo {
        to: usize,
    },
    /// Call an action by its name, on the rows of that moment. No page offers
    /// it. The same goes for a version from before this.
    #[serde(rename = "call_from_a_newer_version", alias = "call")]
    Call {
        through: Through,
        action: String,
        #[serde(default, skip_serializing_if = "Row::is_empty")]
        args: Row,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Mutation {
    pub room: String,
    pub at: usize,
    pub id: String,
    pub action: Operation,
    /// The `offer` of what they pressed. A page that shows the date can have
    /// something else under the same number a day later, or under the same
    /// words. Older clients send its `form_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offer: Option<String>,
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
        /// The page that a browser has already, for a host with [`Sent`].
        have: Option<String>,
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
        offer: Option<String>,
    },
    Propose {
        #[serde(default = "main_room")]
        room: String,
        at: usize,
        choice: Pick,
        #[serde(default)]
        fields: Row,
        offer: Option<String>,
    },
    /// What is in a file that the page of this step offers. The name says
    /// which one they meant, if the page looks different by now.
    File {
        #[serde(default = "main_room")]
        room: String,
        at: usize,
        number: usize,
        file: String,
        /// The moment that their page was drawn for, as its view says it.
        now: Option<String>,
    },
    /// Call an action by its name, or ask a function, on the rows of now.
    Call {
        #[serde(default = "main_room")]
        room: String,
        action: String,
        #[serde(default)]
        args: Row,
        /// Whoever sends the same again with the same one gets the same answer.
        id: Option<String>,
        /// Only a host on the same computer can say that it is a terminal.
        #[serde(skip)]
        through: Through,
    },
    Verify {},
    /// Stop offering something that failed before an update.
    Dismiss {
        number: usize,
    },
    /// What somebody filled in then. A view only has the length of a file.
    Entered {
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
    fn writes(&self, app: &App) -> bool {
        match self {
            Self::Change(_) | Self::Propose { .. } => true,
            Self::Call { action, .. } => !app.program.asks(action),
            _ => false,
        }
    }

    /// A step that may be too old to be in memory.
    fn earlier(&self) -> Option<(&str, usize)> {
        match self {
            Self::View {
                room, at: Some(at), ..
            }
            | Self::File { room, at, .. } => Some((room, *at)),
            Self::Change(input) => Some((&input.room, input.earlier()?)),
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
                offer,
            } => {
                let room = room.clone();
                let (choice, fields) = (choice.clone(), fields.clone());
                let input = Mutation::agent(room, *at, choice, fields, offer.clone())?;
                Some(input.id)
            }
            Self::Call { id, .. } => id.clone(),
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
const ODD_ID: &str =
    "Use a unique request ID up to 48 letters, digits, dots, underscores or dashes.";

/// An internal journal record. Clients may submit requests, never events.
/// The digest pins the resolved decision, observations, effects and lineage.
/// It detects replay drift. It is not a signature.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub seq: usize,
    pub actor: Actor,
    pub request: Mutation,
    /// What a choice came to. A call says it itself.
    pub decision: Option<Decision>,
    pub digest: String,
    /// When it was, for a program that asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<Clock>,
}

#[cfg(feature = "native")]
impl Event {
    /// What somebody did with it, unless it was a review or the like.
    fn decided(&self) -> Option<Cow<'_, Decision>> {
        match (&self.decision, &self.request.action) {
            (Some(decision), _) => Some(Cow::Borrowed(decision)),
            (_, Operation::Call { action, args, .. }) => Some(Cow::Owned(Decision {
                action: action.clone(),
                args: args.clone(),
            })),
            _ => None,
        }
    }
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

    pub fn problem(error: anyhow::Error) -> Self {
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    filled: Option<String>,
    fields: Vec<Value>,
    choice_hash: String,
    // Point reads and writes live here. Unchanged rows read during scans
    // share their original immutable table with the corresponding snapshot.
    entry: Entry,
    scans: BTreeMap<String, Table>,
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
    // Only to read, so it stays out of the record and its digest.
    #[serde(skip)]
    note: Note,
}

/// What somebody saw on the button, and when they pressed it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Note {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
    /// What they filled in, in the words of the page. Only a reviewer and
    /// whoever did it can read that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    filled: Option<String>,
    /// The start of what the action said to them. The same people can read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    said: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    when: Option<String>,
    /// Who wrote the draft that this is about, for a program where people see
    /// only their own steps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    author: Option<String>,
    /// Where it was called from, if nobody pressed it on the page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    from: Option<Through>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Snapshot {
    // With the moment of the decision that made it, if the program asks.
    #[serde(with = "crate::runtime::state::dated")]
    state: State,
    pending: Vec<Arc<Proposal>>,
    stamp: Option<Stamp>,
    // Which program produced this checkpoint. Zero is the original.
    era: usize,
    /// A standing that was saved without it offers only what comes later.
    #[serde(default, skip_serializing_if = "way::Way::is_empty")]
    way: way::Way,
}

impl Snapshot {
    /// The same step at another moment and for somebody else, if the program
    /// asks for those.
    fn at(&self, clock: Option<&Clock>, me: Option<Me>) -> Cow<'_, Self> {
        let own = &self.state;
        let same = clock.is_none() || own.clock.as_ref() == clock;
        if same && (me.is_none() || own.me == me) {
            return Cow::Borrowed(self);
        }
        let clock = clock.or(own.clock.as_ref()).cloned();
        Cow::Owned(Self {
            state: own.at(clock).by(me.or(own.me.clone())),
            pending: self.pending.clone(),
            stamp: self.stamp.clone(),
            era: self.era,
            way: self.way.clone(),
        })
    }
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
    /// Steps up to this one come from what an earlier version saved. That left
    /// out what stood with their buttons.
    untold: usize,
    from: Option<Origin>,
}

impl Room {
    fn new(first: Snapshot) -> Self {
        Self {
            frames: vec![Arc::new(first)],
            start: 0,
            trail: vec![],
            untold: 0,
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
    /// Whoever did something here last. If a page is for one person, this is
    /// one that somebody looks at.
    #[cfg(feature = "native")]
    fn regular(&self) -> Option<&str> {
        let mut stamps = self.stamps(0, self.revision()).into_iter().rev();
        let last = stamps.find(|it| it.actor.role == Role::Reviewer && it.kind != "upgraded");
        last.map(|stamp| &*stamp.actor.id)
    }
    /// Everything up to one of its steps, as the start of another room.
    fn prefix(&self, at: usize) -> Result<Self> {
        self.snapshot(at)?;
        Ok(Self {
            frames: self.frames[..=at - self.start].to_vec(),
            start: self.start,
            trail: self.trail.clone(),
            untold: self.untold,
            from: self.from.clone(),
        })
    }
}

pub struct App {
    program: Arc<Program>,
    grants: Names,
    seed: State,
    pub fingerprint: String,
    // Set while rehearsing a change, to learn which rules the history reached.
    trace: Option<Trace>,
    /// What to take for now where nobody is there to ask. People who use an
    /// app always have a moment of their own.
    moment: Option<Clock>,
    /// Two of the same program can have them together.
    pages: Arc<pages::Pages>,
    #[cfg(feature = "native")]
    effort: std::sync::Mutex<weigh::Effort>,
    signed: Arc<people::Signed>,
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
        // It can be one that somebody saved before there were limits.
        self.compiled(false)
    }

    /// As a new program, whose drills have to keep within the limits.
    pub fn checked(&self) -> Result<App> {
        self.compiled(true)
    }

    /// Only the program. A report comes from somebody else, so none of its
    /// drills run, and the page it starts with isn't drawn either.
    fn still(&self) -> Result<App> {
        let program = self.program()?;
        let mut seed = program.seed(&self.seed)?;
        seed.limited = true;
        App::usable(&program)?;
        App::still(program, seed, self.grants.clone())
    }

    fn compiled(&self, limited: bool) -> Result<App> {
        let program = self.program()?;
        App::usable(&program)?;
        let own = self.drill_seed.as_deref();
        let who = self.tenant.as_ref();
        Ok(App::drilled(program, self.grants.clone(), &self.seed, own, who, limited)?.0)
    }

    /// The program alone, without a try of its drills.
    pub fn program(&self) -> Result<Program> {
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
        Ok(program)
    }
}

/// A short-lived code for a person to repeat. It covers everything in `value`.
#[cfg(feature = "native")]
pub fn code(value: &impl Serialize) -> Result<String> {
    digest(value)
}

pub fn too_long(most: usize) -> Reply {
    let most = most / 1024;
    let error =
        format!("This is too long. A request can have at most {most} KiB. Send it in parts.");
    Reply::error(413, "too_large", &error)
}

/// For a program that takes no files.
pub fn parse_request(body: &[u8]) -> std::result::Result<Request, Reply> {
    parse_within(body, MAX_REQUEST)
}

fn parse_within(body: &[u8], most: usize) -> std::result::Result<Request, Reply> {
    if body.len() > most {
        return Err(too_long(most));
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
    /// The most bytes that somebody can send at once.
    pub fn max_request(&self) -> usize {
        match self.program.files.is_empty() {
            true => MAX_REQUEST,
            false => MAX_FILE_REQUEST,
        }
    }

    fn max_event(&self) -> usize {
        match self.program.files.is_empty() {
            true => MAX_EVENT,
            false => MAX_FILE_EVENT,
        }
    }

    pub fn into_player(self) -> Result<crate::play::Player> {
        let program = Arc::into_inner(self.program).context("This app is still in use.")?;
        crate::play::Player::new(program, self.seed, self.grants)
    }
    pub fn new(program: impl Into<Arc<Program>>, seed: State, grants: Names) -> Result<Self> {
        let program = program.into();
        Self::usable(&program)?;
        Self::for_drills(program, seed, grants)
    }

    fn usable(program: &Program) -> Result<()> {
        ensure!(
            program.screen.is_some() || program.callable(),
            program.wording(
                "Add a screen to serve this workspace",
                "Nobody can use this app yet. Add a `page`, or a `spark` or `fn` with `pub(cli)` for a terminal or `pub(http)` for a device"
            )
        );
        Ok(())
    }

    /// Also for an app that only has a `fuse`, which nobody can open.
    pub fn for_drills(
        program: impl Into<Arc<Program>>,
        seed: State,
        grants: Names,
    ) -> Result<Self> {
        let app = Self::still(program, seed, grants)?;
        let when = match app.seed.values().all(|rows| rows.is_empty()) {
            true => "without any rows",
            false => "with the rows it starts with",
        };
        app.welcomes(&app.seed, when)?;
        Ok(app)
    }

    fn still(program: impl Into<Arc<Program>>, mut seed: State, grants: Names) -> Result<Self> {
        let program = program.into();
        // Whoever acts or looks here has a name of their own.
        seed.me = None;
        let fingerprint = digest(&(FORMAT, &*program, &seed, &grants))?;
        let signed = people::Signed::of(&program)?;
        Ok(Self {
            program,
            seed,
            grants,
            fingerprint,
            trace: None,
            moment: None,
            pages: Arc::default(),
            #[cfg(feature = "native")]
            effort: Default::default(),
            signed: signed.into(),
        })
    }

    /// Whether everybody's page opens on these rows, on a day like any other.
    /// The app can't know who will come, but the rows can name some of them.
    fn welcomes(&self, rows: &State, when: &str) -> Result<()> {
        if self.program.screen.is_none() {
            return Ok(());
        }
        let clock = self.program.uses_clock.then(Clock::fixed);
        let rows = rows.at(clock).by(self.who(SOMEBODY));
        let opens = |rows: &State, role, page: &str| {
            self.try_page(rows, role).map_err(|error| {
                let what = format!("{page} fails {when}");
                #[cfg(feature = "native")]
                return self.explained(error, what, rows);
                #[cfg(not(feature = "native"))]
                error.context(what)
            })
        };
        opens(&rows, Role::Reviewer, "The page")?;
        opens(&rows, Role::Agent, "The page of an agent")?;
        opens(&rows, Role::Observer, "The page of an observer")?;
        for rows in self.others(&rows) {
            let who = rows.me.as_deref().unwrap_or_default();
            opens(&rows, Role::Reviewer, &format!("The page of {who}"))?;
        }
        Ok(())
    }

    /// Who is there, if this program asks.
    fn who(&self, name: &str) -> Option<Me> {
        self.program.uses_me.then(|| name.into())
    }

    /// The same rows as somebody has them who acts or looks.
    fn seen_by<'a>(&self, rows: &'a State, name: &str) -> Cow<'a, State> {
        match self.who(name) {
            me if me.is_none() || me == rows.me => Cow::Borrowed(rows),
            me => Cow::Owned(rows.by(me)),
        }
    }

    /// The moment that this program gets to see, out of what its host said.
    fn when(&self, clock: Option<&Clock>) -> Result<Option<Clock>> {
        if !self.program.uses_clock {
            return Ok(None);
        }
        let clock = clock.or(self.moment.as_ref());
        clock.cloned().map(Some).ok_or_else(|| {
            problem(
                500,
                "no_clock",
                "This app asks for the date, and its host did not say what it is.",
            )
        })
    }

    fn dated<'a>(&self, state: &'a State) -> Cow<'a, State> {
        match &self.moment {
            Some(clock) if state.clock.is_none() && self.program.uses_clock => {
                Cow::Owned(state.at(Some(clock.clone())))
            }
            _ => Cow::Borrowed(state),
        }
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
        Self::usable(&program)?;
        Self::tested(program, grants, seed, drill_seed, customer)
    }

    /// The same for an app that maybe only has a `fuse`, which nobody can open.
    pub fn tested(
        program: Program,
        grants: Names,
        seed: &str,
        drill_seed: Option<&str>,
        customer: Option<&Tenant>,
    ) -> Result<(Self, Vec<String>)> {
        Self::drilled(program, grants, seed, drill_seed, customer, true)
    }

    fn drilled(
        program: Program,
        grants: Names,
        seed: &str,
        drill_seed: Option<&str>,
        customer: Option<&Tenant>,
        limited: bool,
    ) -> Result<(Self, Vec<String>)> {
        let mut rows = program.seed(drill_seed.unwrap_or(seed))?;
        rows.limited = limited;
        let app = Self::for_drills(program, rows, grants)?;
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
        let mut rows = app
            .program
            .seed(seed)
            .context("The session's own starting rows do not fit the app")?;
        rows.limited = limited;
        let own = Self::for_drills(app.program.clone(), rows, app.grants.clone())?;
        #[cfg(feature = "native")]
        let own = own.after_drills(&app);
        Ok((own, drills))
    }

    /// Whether these rows fit the tables and the page opens on them.
    pub fn fits(&self, seed: &str) -> Result<()> {
        let mut rows = self.program.seed(seed)?;
        rows.limited = true;
        self.welcomes(&rows, "with these rows")
    }

    fn simulate(&self, state: &State, version: i64, call: Call) -> Result<Execution> {
        let state = self.dated(state);
        let trace = self.trace.as_ref();
        let done = (self.program).simulate(&state, version, call, &self.grants, None, trace)?;
        #[cfg(feature = "native")]
        self.exerts(&state, version, &done);
        Ok(done)
    }
}

pub struct Journal {
    rooms: BTreeMap<String, Room>,
    /// The latest decisions. Storage has the first `dropped` ones.
    events: Vec<Event>,
    dropped: usize,
    ids: BTreeMap<(String, String), usize>,
    bytes: usize,
    /// The size of each of `events`.
    sizes: Vec<usize>,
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
    /// What the latest decision says to whoever made it, for as long as it is
    /// the latest. They can ask again after a lost reply.
    said: Vec<String>,
    /// What it gives back, for whoever called it by its name.
    gives: Option<Value>,
    /// The session has it already.
    known: Option<usize>,
    /// When the next request is. Its host says so each time.
    moment: Option<Clock>,
    /// Whether a new decision may take only so much memory. Not for the drills
    /// of a session that was saved.
    limited: bool,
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
            way: way::Way::default(),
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
            sizes: Vec::new(),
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
            said: vec![],
            gives: None,
            known: None,
            moment: None,
            limited: true,
        }
    }
    pub fn len(&self) -> usize {
        self.dropped + self.events.len()
    }
    /// Say when the next request is. A host that forgets gets an error from a
    /// program that asks, and never the moment of an earlier request.
    pub fn at(&mut self, clock: Option<Clock>) -> &mut Self {
        self.moment = clock;
        self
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
