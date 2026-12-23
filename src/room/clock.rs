//! What the clock on the wall says where the person is.
use crate::runtime::{Clock, calendar};
use anyhow::{Context, Result};
use rusqlite::Connection;

/// Tests, and people who show an app to somebody, can choose another moment.
const CHOSEN: &str = "SHRAPNEL_NOW";
/// No place on earth is further from UTC than this, in minutes.
const FURTHEST: i64 = 14 * 60;

impl Clock {
    /// This computer's, or of somebody whose browser is `offset` minutes ahead
    /// of UTC. A server can be anywhere.
    pub fn local(offset: Option<i64>) -> Result<Self> {
        let mut seed = [0; 4];
        getrandom::fill(&mut seed).map_err(|_| anyhow::anyhow!("OS randomness unavailable."))?;
        Ok(Self {
            now: now(offset)?,
            seed: u32::from_be_bytes(seed).into(),
        })
    }

    /// Today at noon. Whoever looks at something in the morning and agrees to
    /// it in the afternoon agrees to the same thing.
    pub fn noon() -> Result<Self> {
        let now = now(None)?;
        let (day, _) = now.split_once('T').context("Expected a moment")?;
        Ok(Self {
            now: format!("{day}T12:00:00"),
            seed: 0,
        })
    }
}

/// The moment that somebody chose instead of now, if they did.
pub fn chosen() -> Result<Option<String>> {
    let Ok(chosen) = std::env::var(CHOSEN) else {
        return Ok(None);
    };
    let known = moment(&chosen).map(Some);
    known.with_context(|| format!("Write {CHOSEN} as 2026-12-24T09:00"))
}

/// A moment as people write it. A day alone begins at nine.
pub fn moment(text: &str) -> Option<String> {
    let full = match text.len() {
        10 => format!("{text}T09:00:00"),
        16 => format!("{text}:00"),
        _ => text.to_owned(),
    };
    calendar::read_moment(&full).map(|_| full)
}

fn now(offset: Option<i64>) -> Result<String> {
    if let Some(chosen) = chosen()? {
        return Ok(chosen);
    }
    let shift = match offset.filter(|offset| (-FURTHEST..=FURTHEST).contains(offset)) {
        Some(offset) => format!("{offset} minutes"),
        None => "localtime".into(),
    };
    thread_local! {
        static CALENDAR: rusqlite::Result<Connection> = Connection::open_in_memory();
    }
    CALENDAR.with(|db| {
        let db = db
            .as_ref()
            .map_err(|_| anyhow::anyhow!("There is no clock here."))?;
        let query = "SELECT strftime('%Y-%m-%dT%H:%M:%S','now',?1)";
        let now = db
            .prepare_cached(query)?
            .query_row([shift], |row| row.get(0))?;
        Ok(now)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_offset_moves_the_clock() {
        let read = |offset| calendar::read_moment(&now(Some(offset)).unwrap()).unwrap();
        let apart = read(840) - read(-840);
        assert!((840 * 120 - 2..=840 * 120 + 2).contains(&apart), "{apart}");
        let noon = Clock::noon().unwrap();
        for lost in [841, -841, i64::MAX, i64::MIN] {
            let here = calendar::read_moment(&now(None).unwrap()).unwrap();
            assert!((0..=2).contains(&(read(lost) - here).abs()), "{lost}");
        }
        assert!(noon.now.ends_with("T12:00:00") && noon.seed == 0);
        assert!(Clock::local(None).unwrap().lasts(true).unwrap() <= 60);
    }

    #[test]
    fn a_moment_can_be_a_day_or_have_no_seconds() {
        for (text, full) in [
            ("2026-07-04", "2026-07-04T09:00:00"),
            ("2026-07-04T14:05", "2026-07-04T14:05:00"),
            ("2026-07-04T14:05:06", "2026-07-04T14:05:06"),
        ] {
            assert_eq!(moment(text).as_deref(), Some(full));
        }
        for text in [
            "",
            "today",
            "2026-02-30",
            "2026-07-04 14:05",
            "2026-07-04T25:00",
            "14:05",
        ] {
            assert_eq!(moment(text), None, "{text}");
        }
    }
}
