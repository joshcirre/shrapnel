//! Why an action or a page stopped, and at which statement. A rule that says
//! no is the app working. Anything else is a mistake in the app.
#[cfg(feature = "native")]
use super::Entry;
use super::{Failure, Row, Trace};
use crate::language::Step;
use std::collections::{BTreeMap, BTreeSet};

/// The rows somebody read, by table. None is the whole table.
type Seen = BTreeMap<String, Option<BTreeSet<i64>>>;

pub(crate) const EXHAUSTED: &str = "Instruction budget exhausted";
pub(crate) const HEAVY: &str =
    "Too much text, or too many items in lists. Keep them shorter, or do less at once.";

/// Whether it had too much to do. Another version of Frag can get further.
#[cfg(feature = "sessions")]
pub(crate) fn too_much(reason: &str) -> bool {
    reason.ends_with(EXHAUSTED) || reason.ends_with(HEAVY)
}

/// Whether this stopped an earlier version of Frag, and doesn't stop this one:
/// two buttons that do the same, also where somebody names their action, and a
/// `bar` outside of its ends.
#[cfg(feature = "sessions")]
pub(crate) fn lifted(reason: &str) -> bool {
    [
        "Two choices offer the same decision for ",
        "More than one choice calls ",
        "A bar must satisfy 0 <= from <= to <= of",
    ]
    .iter()
    .any(|known| reason.contains(known))
}

#[derive(Clone, Debug, Default)]
pub struct Halt {
    pub message: String,
    /// The message without anything that came from a row. Only this may leave
    /// the computer it happened on. A rule's own words can quote a row.
    #[cfg_attr(not(feature = "native"), allow(dead_code))]
    pub(crate) plain: String,
    /// The components it happened in, outside first.
    within: String,
    /// A `require` that was not met, or a declared failure.
    pub rule: bool,
    /// The statement, then the ones around it and the calls that led there.
    /// Addresses in the compiled program, so they mean nothing without it.
    pub(crate) steps: Vec<usize>,
    /// How far each loop around it had come, except those that take rows.
    #[cfg_attr(not(feature = "native"), allow(dead_code))]
    pub(crate) rounds: Vec<i64>,
    /// What each name held at that statement.
    pub(crate) values: Row,
    /// What an action or the page had read by then.
    pub(crate) reads: Seen,
}

impl std::fmt::Display for Halt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}{}", self.within, self.message)
    }
}
impl std::error::Error for Halt {}

/// A mistake whose message names something from a row.
#[derive(Debug)]
pub(super) struct Quoting(pub &'static str, pub String);

impl std::fmt::Display for Quoting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.0, self.1)
    }
}
impl std::error::Error for Quoting {}

impl Failure {
    pub(super) fn new(name: &str) -> Self {
        let halt = Halt {
            plain: name.into(),
            ..Halt::rule(name)
        };
        Self(name.into(), halt.into())
    }
}

impl Halt {
    pub(super) fn rule(message: &str) -> Self {
        Self {
            message: message.into(),
            plain: "A rule said no.".into(),
            rule: true,
            ..Self::default()
        }
    }

    pub(crate) fn invariant(title: &str, detail: Option<&str>) -> Self {
        let plain = format!("Invariant {title:?} broken");
        let message = match detail {
            Some(detail) => format!("{plain}: {detail}"),
            None => plain.clone(),
        };
        Self {
            message,
            plain,
            rule: false,
            ..Self::default()
        }
    }

    /// A mistake whose message names something from a row.
    pub(super) fn quoting(plain: String, message: String) -> Self {
        Self {
            message,
            plain,
            ..Self::default()
        }
    }

    /// It had too much to do. Where it stopped depends on how much there was.
    #[cfg(feature = "native")]
    pub(crate) fn exhausted(&self) -> bool {
        too_much(&self.plain)
    }

    /// Where the program stopped, if that is what went wrong.
    #[cfg(feature = "native")]
    pub(crate) fn of(error: anyhow::Error) -> Option<Self> {
        match error.downcast::<Failure>() {
            Ok(failure) => Some(*failure.1),
            Err(error) => error.downcast().ok(),
        }
    }

    pub(super) fn inside(error: &mut anyhow::Error) -> Option<&mut Self> {
        if error.is::<Failure>() {
            return error
                .downcast_mut::<Failure>()
                .map(|failure| &mut *failure.1);
        }
        error.downcast_mut()
    }

    /// A page that stops on what an action left behind. Both read rows.
    #[cfg(feature = "native")]
    pub(crate) fn after(mut error: anyhow::Error, entry: &Entry) -> anyhow::Error {
        if let Some(halt) = Self::inside(&mut error) {
            for table in entry.table_sizes.keys() {
                halt.reads.insert(table.clone(), None);
            }
            for row in &entry.records {
                let reads = halt.reads.entry(row.table.clone());
                if let Some(ids) = reads.or_insert_with(|| Some(BTreeSet::new())) {
                    ids.insert(row.id);
                }
            }
        }
        error
    }

    /// Any other error the program ran into.
    pub(super) fn from(error: anyhow::Error) -> Self {
        let shown = format!("{error:#}");
        let quoted = error.downcast_ref::<Quoting>().map(|quote| quote.0);
        match error.downcast::<Self>() {
            // Keep the names of the components it passed through.
            Ok(mut halt) => {
                if let Some(within) = shown.strip_suffix(halt.message.as_str()) {
                    halt.within = within.into();
                }
                halt
            }
            Err(_) => Self {
                plain: quoted.map_or_else(|| shown.clone(), str::to_owned),
                message: shown,
                ..Self::default()
            },
        }
    }

    /// Note the round of a loop that an error is passing through.
    pub(super) fn round(mut error: anyhow::Error, round: i64) -> anyhow::Error {
        if let Some(halt) = Self::inside(&mut error) {
            halt.rounds.push(round);
        }
        error
    }

    /// Note the statement that an error is passing through.
    pub(super) fn at(
        error: anyhow::Error,
        step: &Step,
        vars: &super::machine::Locals<'_, '_>,
    ) -> anyhow::Error {
        let mut error = if error.is::<Failure>() {
            error
        } else {
            Self::from(error).into()
        };
        if let Some(halt) = Self::inside(&mut error) {
            if halt.steps.is_empty() {
                halt.values = vars.all();
            }
            halt.steps.push(Trace::key(step));
        }
        error
    }
}
