//! Keep a session going for as long as people use it. A host holds only the
//! latest steps in memory. Now and then storage saves where every room stands,
//! so opening the file replays only what came after that. The decisions stay
//! the record. A saved standing can be thrown away and worked out again, and
//! verifying a session ignores all of them.
use super::*;
use sha2::{Digest, Sha256};

/// How many decisions, and how many steps of each room, stay in memory.
pub(super) const KEEP: usize = 1_000;

#[derive(Serialize, Deserialize)]
struct Standing {
    at: usize,
    last: Snapshot,
    trail: Vec<Stamp>,
    /// What to read with each of these, and then with the last one.
    #[serde(default)]
    notes: Vec<Note>,
    /// Whether those say what was filled in too. An earlier version didn't.
    #[serde(default)]
    filled: bool,
    #[serde(default)]
    untold: usize,
    from: Option<Origin>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Saved {
    pub after: usize,
    pub digest: String,
    pub upgrades: usize,
    pub bytes: usize,
    rooms: BTreeMap<String, Standing>,
}

impl Saved {
    /// Compressed, with a hash to notice a damaged copy. None if that takes
    /// more than `space`, and without finding out by how much.
    pub fn pack(&self, space: usize) -> Result<Option<(Vec<u8>, String)>> {
        let mut text = Limited(vec![], space.saturating_mul(16));
        match serde_json::to_writer(&mut text, self) {
            Err(error) if error.is_io() => return Ok(None),
            done => done?,
        }
        let data = miniz_oxide::deflate::compress_to_vec(&text.0, 6);
        let hash = seal(&data);
        Ok((data.len() <= space).then_some((data, hash)))
    }

    pub fn unpack(data: &[u8], hash: &str) -> Result<Self> {
        ensure!(seal(data) == hash, "A saved standing is damaged.");
        let text = miniz_oxide::inflate::decompress_to_vec(data)
            .map_err(|_| anyhow::anyhow!("A saved standing is damaged."))?;
        Ok(serde_json::from_slice(&text)?)
    }

    /// The step each room had reached.
    pub fn steps(&self) -> BTreeMap<&str, usize> {
        let rooms = self.rooms.iter();
        rooms.map(|(name, room)| (name.as_str(), room.at)).collect()
    }
}

/// Takes text up to a size.
struct Limited(Vec<u8>, usize);

impl std::io::Write for Limited {
    fn write(&mut self, part: &[u8]) -> std::io::Result<usize> {
        if self.0.len() + part.len() > self.1 {
            return Err(std::io::ErrorKind::FileTooLarge.into());
        }
        self.0.extend_from_slice(part);
        Ok(part.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn seal(data: &[u8]) -> String {
    let mut text = String::new();
    for byte in Sha256::digest(data) {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

impl Room {
    fn standing(&self) -> Option<Standing> {
        let at = self.revision();
        let last = self.frames.last()?.as_ref().clone();
        let trail = self.before(at);
        let notes = trail.iter().chain(&last.stamp);
        Some(Standing {
            at,
            notes: notes.map(|stamp| stamp.note.clone()).collect(),
            filled: true,
            last,
            trail,
            untold: self.untold,
            from: self.from.clone(),
        })
    }

    /// What a view at step `at` or later may still list.
    fn before(&self, at: usize) -> Vec<Stamp> {
        let stamps = self.stamps(at.saturating_sub(RECENT), at.saturating_sub(1));
        stamps.into_iter().cloned().collect()
    }

    /// One step by itself, to copy the room from later.
    pub(super) fn alone(&self, at: usize) -> Result<Self> {
        let mut step = self.prefix(at)?;
        step.trail = self.before(at);
        step.start = at;
        step.frames.drain(..step.frames.len() - 1);
        Ok(step)
    }

    /// Which steps to make again for a view of step `at`, to say what stood with
    /// their buttons.
    pub(super) fn untold(&self, at: usize) -> Option<std::ops::RangeInclusive<usize>> {
        let first = self.untold.saturating_sub(RECENT);
        (at.saturating_sub(RECENT) < self.untold).then_some(first..=self.untold)
    }

    /// Take that from the same steps.
    pub(super) fn learn(&mut self, same: Option<&Self>) {
        let until = std::mem::take(&mut self.untold);
        let Some(same) = same else { return };
        let frames = self.frames.iter_mut();
        let frames =
            frames.take_while(|frame| frame.stamp.as_ref().is_none_or(|it| it.at <= until));
        let held = frames.filter_map(|frame| Arc::make_mut(frame).stamp.as_mut());
        for stamp in self.trail.iter_mut().chain(held) {
            if let Some(told) = same.stamps(stamp.at - 1, stamp.at).first() {
                stamp.label.clone_from(&told.label);
                stamp.note = told.note.clone();
            }
        }
    }

    fn trim(&mut self) {
        let extra = self.frames.len().saturating_sub(KEEP);
        if extra > 0 {
            self.trail = self.before(self.start + extra);
            self.start += extra;
            self.frames.drain(..extra);
        }
    }
}

impl Journal {
    pub(super) fn standing(&self, app: &App) -> Saved {
        let rooms = self.rooms.iter();
        Saved {
            after: self.len(),
            digest: self.last_hash(app).clone(),
            upgrades: self.upgrades.len(),
            bytes: self.bytes,
            rooms: rooms
                .filter_map(|(name, room)| Some((name.clone(), room.standing()?)))
                .collect(),
        }
    }

    /// Go on from a saved standing, with the programs that ran before it.
    pub(super) fn resume(saved: Saved, past: &[Arc<App>], links: &[upgrade::Upgrade]) -> Self {
        let rooms = saved.rooms.into_iter();
        Self {
            rooms: rooms
                .map(|(name, mut room)| {
                    let old = room.notes.is_empty() || !room.filled;
                    let untold = if old { room.at } else { room.untold };
                    let stamps = room.trail.iter_mut().chain(&mut room.last.stamp);
                    for (stamp, note) in stamps.zip(room.notes) {
                        stamp.note = note;
                    }
                    let held = Room {
                        frames: vec![Arc::new(room.last)],
                        start: room.at,
                        trail: room.trail,
                        untold,
                        from: room.from,
                    };
                    (name, held)
                })
                .collect(),
            dropped: saved.after,
            bytes: saved.bytes,
            past: past[..saved.upgrades].to_vec(),
            upgrades: links[..saved.upgrades].to_vec(),
            tip: Some(saved.digest),
            ..Self::empty()
        }
    }

    /// Let go of what storage can bring back.
    pub(super) fn trim(&mut self) {
        if self.events.len() < KEEP * 2 {
            return;
        }
        let extra = self.events.len() - KEEP;
        for event in self.events.drain(..extra) {
            self.ids.remove(&(event.actor.id, event.request.id));
        }
        self.dropped += extra;
        for room in self.rooms.values_mut() {
            room.trim();
        }
    }
}
