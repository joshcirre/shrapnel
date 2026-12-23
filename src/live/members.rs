//! Who can use this, and the file that says so. Somebody joins or leaves while
//! the others go on, so the file is read again whenever it is another one.
use crate::keys;
use anyhow::Result;
use shrapnel::room::Access;
use std::{
    fs,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::SystemTime,
};

/// What tells one file from the next. A new one can have the same time.
type Mark = Option<(SystemTime, u64, u64)>;

pub(super) struct Members {
    file: Option<PathBuf>,
    now: Mutex<(Mark, Arc<Access>)>,
}

fn mark(file: &PathBuf) -> Mark {
    let data = fs::metadata(file).ok()?;
    #[cfg(unix)]
    let number = std::os::unix::fs::MetadataExt::ino(&data);
    #[cfg(not(unix))]
    let number = 0;
    Some((data.modified().ok()?, data.len(), number))
}

impl Members {
    pub(super) fn fixed(access: Access) -> Self {
        Self {
            file: None,
            now: Mutex::new((None, Arc::new(access))),
        }
    }

    pub(super) fn from(file: PathBuf) -> Result<Self> {
        let seen = mark(&file);
        let (_, access) = keys::read(&file)?;
        Ok(Self {
            file: Some(file),
            now: Mutex::new((seen, Arc::new(access))),
        })
    }

    /// Who can use this now, and whether that is something else than a moment
    /// ago. With a file that can't be used, everybody stays who they were.
    pub(super) fn look(&self) -> (Arc<Access>, bool) {
        let mut now = self.now.lock().unwrap();
        let Some(file) = &self.file else {
            return (now.1.clone(), false);
        };
        let seen = mark(file);
        if seen == now.0 {
            return (now.1.clone(), false);
        }
        now.0 = seen;
        let changed = match keys::read(file) {
            Ok((_, access)) => {
                now.1 = Arc::new(access);
                eprintln!("{} changed, and counts from now on.", file.display());
                true
            }
            Err(error) => {
                eprintln!("{error:#} Until that is right, the members stay as they were.");
                false
            }
        };
        (now.1.clone(), changed)
    }
}
