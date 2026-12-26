//! What a page has to `notify` somebody of, for whoever doesn't have it open. The
//! host looks at the page of each member after every step, and once it is another
//! day or minute if that matters. What is there and wasn't before goes to a
//! command of whoever runs this, or to the window of a packaged app.
use super::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    sync::mpsc::Sender,
    time::Instant,
};
use tokio::sync::Semaphore;

const AT_ONCE: usize = 4;
/// How long to wait after each time that it didn't work.
const AGAIN: [u64; 4] = [1, 10, 60, 600];

/// Where it goes.
#[derive(Clone)]
pub enum Notifier {
    /// Runs once for each, and reads it as JSON.
    Command(String),
    /// The window of a packaged app, which has one person.
    Window(Sender<String>),
}

/// Who hears what.
type Notice = (String, String);

#[derive(Default)]
struct Tried {
    times: usize,
    next: Option<Instant>,
    busy: bool,
}

/// What is on the pages now, and which of it people know. That is written down
/// next to the session, so nobody hears it again after a restart.
struct Desk {
    file: PathBuf,
    told: BTreeSet<Notice>,
    open: BTreeMap<Notice, Tried>,
    /// It said once that this can't be written down.
    lost: bool,
}

/// The pages as they were drawn last.
#[derive(Default)]
struct Drawn {
    cursor: Option<usize>,
    /// The members of then.
    access: Option<Arc<Access>>,
    pages: BTreeMap<String, Page>,
}

struct Page {
    texts: Vec<String>,
    /// The part of the time that it depends on.
    until: String,
    daily: bool,
    ticking: bool,
}

/// As much of a moment as a page can depend on.
fn part(now: &str, daily: bool, ticking: bool) -> &str {
    let length = match (ticking, daily) {
        (true, _) => 16,
        (_, true) => 10,
        _ => 0,
    };
    now.get(..length).unwrap_or(now)
}

impl Host {
    /// What is on everybody's page. One that doesn't open stays as it was.
    fn notices(&self, drawn: &mut Drawn) -> Result<Vec<Notice>> {
        let access = self.access();
        let clock = self.clock(None)?;
        let cursor = self.locked()?.cursor();
        let same = drawn.cursor == Some(cursor)
            && drawn
                .access
                .as_ref()
                .is_some_and(|old| Arc::ptr_eq(old, &access));
        let people = access.people();
        drawn
            .pages
            .retain(|name, _| people.iter().any(|who| who.id == *name));
        for who in people {
            let fresh = drawn.pages.get(&who.id).is_some_and(|page| {
                same && part(&clock.now, page.daily, page.ticking) == page.until
            });
            if fresh {
                continue;
            }
            // Others can get in between two of them.
            let session = self.locked()?;
            let page = match &*session {
                Backend::Local(db) => db.notices(&who, &clock),
                #[cfg(feature = "cloud")]
                Backend::Postgres(_) => return Ok(vec![]),
            };
            match page {
                Ok(page) => {
                    let (daily, ticking) = (page.daily, page.ticking);
                    let page = Page {
                        texts: page.texts,
                        until: part(&clock.now, daily, ticking).into(),
                        daily,
                        ticking,
                    };
                    drawn.pages.insert(who.id, page);
                }
                Err(error) => {
                    let first = !drawn.pages.contains_key(&who.id);
                    if first || !same {
                        eprintln!(
                            "The page of {} doesn't open, so it can't notify: {error:#}",
                            who.id
                        );
                    }
                }
            }
        }
        (drawn.cursor, drawn.access) = (Some(cursor), Some(access));
        let all = drawn.pages.iter();
        let all =
            all.flat_map(|(who, page)| page.texts.iter().map(|text| (who.clone(), text.clone())));
        Ok(all.collect())
    }
}

impl Desk {
    fn open(file: PathBuf) -> Self {
        let told = fs::read(&file).ok();
        let told = told.and_then(|text| serde_json::from_slice(&text).ok());
        Self {
            file,
            told: told.unwrap_or_default(),
            open: BTreeMap::new(),
            lost: false,
        }
    }

    /// Those whose turn it is. What went from the page can come back as news.
    fn turns(&mut self, now: Vec<Notice>) -> Vec<Notice> {
        let there: BTreeSet<_> = now.iter().cloned().collect();
        let known = self.told.len();
        self.told.retain(|notice| there.contains(notice));
        if self.told.len() != known {
            self.keep();
        }
        self.open
            .retain(|notice, tried| tried.busy || there.contains(notice));
        let moment = Instant::now();
        let mut turns = vec![];
        for notice in now {
            if self.told.contains(&notice) {
                continue;
            }
            let tried = self.open.entry(notice.clone()).or_default();
            if !tried.busy && tried.next.is_none_or(|next| next <= moment) {
                tried.busy = true;
                turns.push(notice);
            }
        }
        turns
    }

    fn done(&mut self, notice: Notice, result: Result<()>) {
        let tried = self.open.entry(notice.clone()).or_default();
        if let Err(error) = result {
            tried.busy = false;
            let wait = AGAIN.get(tried.times);
            tried.times += 1;
            tried.next = wait.map(|wait| Instant::now() + Duration::from_secs(*wait));
            let then = match wait {
                Some(wait) => format!("It goes again in {wait} s."),
                None => "It doesn't go again.".into(),
            };
            eprintln!("{} wasn't notified: {error:#} {then}", notice.0);
            if wait.is_some() {
                return;
            }
        }
        self.open.remove(&notice);
        self.told.insert(notice);
        self.keep();
    }

    /// All of it or nothing, and only for whoever runs this.
    fn keep(&mut self) {
        let write = || -> Result<()> {
            let folder = self.file.parent().filter(|folder| *folder != Path::new(""));
            let mut file = tempfile::NamedTempFile::new_in(folder.unwrap_or(Path::new(".")))?;
            file.write_all(&serde_json::to_vec(&self.told)?)?;
            file.persist(&self.file)?;
            Ok(())
        };
        if let Err(error) = write()
            && !std::mem::replace(&mut self.lost, true)
        {
            eprintln!(
                "{} can't be written, so people hear the same again after a restart: {error:#}",
                self.file.display()
            );
        }
    }
}

fn send(to: &Notifier, app: &str, (who, text): &Notice) -> Result<()> {
    match to {
        Notifier::Command(command) => {
            let line = json!({"app":app, "person":who, "text":text});
            answer::run(command, "--notify", &line).map(|_| ())
        }
        // Without a window nobody is there.
        Notifier::Window(window) => {
            let _ = window.send(text.clone());
            Ok(())
        }
    }
}

pub(super) async fn follow(host: Arc<Host>, to: Notifier, file: PathBuf) {
    let app = host.locked().map(|session| {
        let program = session.program();
        let title = program.screen.as_ref().map(|screen| &screen.title);
        (
            title.unwrap_or(&program.workspace).clone(),
            program.notifies,
        )
    });
    let Ok((app, true)) = app else {
        if matches!(to, Notifier::Command(_)) {
            eprintln!(
                "Nothing in this app has a `notify`, so --notify never runs. `frag docs notify` shows how to write one."
            );
        }
        return;
    };
    let mut steps = host.updates.listen();
    let desk = Arc::new(Mutex::new(Desk::open(file)));
    let room = Arc::new(Semaphore::new(AT_ONCE));
    let mut drawn = Drawn::default();
    loop {
        let (look, list) = (host.clone(), desk.clone());
        let looked = tokio::task::spawn_blocking(move || {
            let turns = match look.notices(&mut drawn) {
                Ok(now) => list.lock().unwrap().turns(now),
                Err(_) => vec![],
            };
            (drawn, turns)
        });
        let Ok((pages, turns)) = looked.await else {
            return;
        };
        drawn = pages;
        for notice in turns {
            let (to, app, desk, room) = (to.clone(), app.clone(), desk.clone(), room.clone());
            tokio::spawn(async move {
                let Ok(_place) = room.acquire_owned().await else {
                    return;
                };
                // The pool of the host is for people, and this can take minutes.
                let (sender, sent) = tokio::sync::oneshot::channel();
                std::thread::spawn(move || {
                    let result = send(&to, &app, &notice);
                    desk.lock().unwrap().done(notice, result);
                    let _ = sender.send(());
                });
                let _ = sent.await;
            });
        }
        // It can be another minute without anybody doing something.
        let _ = tokio::time::timeout(Duration::from_secs(1), steps.changed()).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(who: &str, text: &str) -> Notice {
        (who.into(), text.into())
    }

    #[test]
    fn everybody_hears_of_a_thing_once_until_it_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("told.json");
        let mut desk = Desk::open(file.clone());
        let all = [
            notice("Ada", "Water the fern."),
            notice("Bo", "Water the fern."),
        ];
        assert_eq!(desk.turns(all.to_vec()), all);
        // It is on its way.
        assert!(desk.turns(all.to_vec()).is_empty());
        for notice in all.clone() {
            desk.done(notice, Ok(()));
        }
        assert!(desk.turns(all.to_vec()).is_empty());

        // The host starts again, and Ada's is gone in the meantime.
        let mut desk = Desk::open(file.clone());
        assert!(desk.turns(all[1..].to_vec()).is_empty());
        assert_eq!(Desk::open(file).turns(all.to_vec()), all[..1]);
    }

    #[test]
    fn one_that_fails_waits_and_is_given_up_in_the_end() {
        let dir = tempfile::tempdir().unwrap();
        let mut desk = Desk::open(dir.path().join("told.json"));
        let one = notice("Ada", "Water the fern.");
        for _ in AGAIN {
            assert_eq!(
                desk.turns(vec![one.clone()]).as_slice(),
                std::slice::from_ref(&one)
            );
            desk.done(one.clone(), Err(anyhow::anyhow!("No mail.")));
            assert!(desk.turns(vec![one.clone()]).is_empty());
            desk.open.get_mut(&one).unwrap().next = None;
        }
        assert_eq!(desk.turns(vec![one.clone()]).len(), 1);
        desk.done(one.clone(), Err(anyhow::anyhow!("No mail.")));
        assert!(desk.told.contains(&one) && desk.open.is_empty());
    }

    #[test]
    fn a_page_depends_on_as_much_of_the_time_as_it_shows() {
        let now = "2026-12-24T09:30:59";
        assert_eq!(part(now, false, false), "");
        assert_eq!(part(now, true, false), "2026-12-24");
        assert_eq!(part(now, true, true), "2026-12-24T09:30");
    }
}
