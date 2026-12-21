//! How much text and how many items one page or one action can have. Its steps
//! don't say that, because one of them can copy a long list.
use super::{Result, Value, ensure, halt};

/// In bytes, for one value, and for all that stays in rows or on the page.
pub(super) const LARGEST: u64 = 8 << 20;
const KEPT: u64 = 16 << 20;
/// For all that is read or made on the way. That is about a second.
const HANDLED: u64 = 1 << 30;

/// A new row takes room without any text in it, and so does an effect.
pub(super) const ROW: u64 = 100;
/// The same for a part of the page, for a button or a form, and for one of its
/// fields or a row to pick there.
pub(super) const PART: u64 = 32;
pub(super) const CHOICE: u64 = 256;
pub(super) const FIELD: u64 = 64;

/// What is left of them.
#[derive(Clone, Debug)]
pub(super) struct Limits {
    kept: u64,
    handled: u64,
    remembered: u64,
}

impl Limits {
    pub(super) fn new() -> Self {
        Self {
            kept: KEPT,
            handled: HANDLED,
            remembered: 0,
        }
    }

    /// Every value passes here once it is there.
    pub(super) fn made(&mut self, value: &Value) -> Result<()> {
        let size = weight(value);
        ensure!(size <= LARGEST, halt::HEAVY);
        self.handle(size)
    }

    pub(super) fn handle(&mut self, size: u64) -> Result<()> {
        spend(&mut self.handled, size)
    }

    pub(super) fn keep(&mut self, size: u64) -> Result<()> {
        spend(&mut self.kept, size)
    }

    /// Whether the values that somebody asked a total for take too much room
    /// together, with these. Nobody has to wait for that, only forget them.
    pub(super) fn crowds(&mut self, values: &[Value]) -> bool {
        let size: u64 = values.iter().map(weight).sum();
        self.remembered += size;
        let crowded = self.remembered > LARGEST;
        if crowded {
            self.remembered = size;
        }
        crowded
    }
}

fn spend(left: &mut u64, size: u64) -> Result<()> {
    ensure!(size <= *left, halt::HEAVY);
    *left -= size;
    Ok(())
}

/// Every host has to count the same, so this is not the size in memory.
pub(crate) fn weight(value: &Value) -> u64 {
    match value {
        Value::String(text) => text.len() as u64,
        Value::Array(items) => items.iter().map(|item| 32 + weight(item)).sum(),
        Value::Object(fields) => {
            let sizes = fields
                .iter()
                .map(|(name, value)| name.len() as u64 + weight(value));
            sizes.map(|size| 64 + size).sum()
        }
        _ => 0,
    }
}
