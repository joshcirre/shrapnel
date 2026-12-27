//! `frag look` shows the page of an app after some steps: as text, and as a
//! picture. It works on a copy in memory, through the same requests that a
//! browser sends, so an app says and refuses here what it does for a person.
use crate::{live, reading, terminal};
use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use serde_json::{Value, json};
use shrapnel::{
    language::{Program, compile_file, is_person},
    room::{Actor, Image, Request, Role, clock, storage::Database},
    runtime::{Clock, YOU},
};
use std::path::{Path, PathBuf};
mod browser;
mod enter;
mod find;
mod page;
mod steps;
use browser::{Browser, Shot};
use find::quoted;
use page::{Change, Hands, Kind, Lines, Page, one_line};
use steps::Step;

/// How wide a sheet of A4 is.
const PAPER: u32 = 794;

#[derive(Args)]
#[command(
    after_help = "Steps, each in quotes, done in this order. A name is what the page says, or its start:\n  'open TAB'              A tab, or something that is folded\n  'fill FIELD: VALUE'     As a person types it. @list.csv is the text of a file\n  'press BUTTON'          Or 'press BUTTON: DETAIL'. A form goes with what is filled in\n  'find TEXT'             In the search of the page\n  undo, redo              The last decision\n  'me Maya'               Somebody else, for `me()` and for approving a draft\n  'now 2026-07-04T14:05'  Another moment\n  look                    Print the page here as well\n  'picture NAME.png'      Take a picture here\n\nExamples\n  frag look app.shr\n  frag look app.shr 'fill Which tool: Drill' 'fill Who gets it: Ana' 'press Lend it'\n  frag look app.shr --after \"A tool comes back late\" --picture late.png --width phone"
)]
pub struct Options {
    /// A program, a saved session or an app's data folder, and then the steps.
    /// Without a file it is app.shr
    #[arg(value_name = "FILE | STEP")]
    steps: Vec<String>,
    /// Begin with everything that a drill did, or with its first 7 steps as in "DRILL:7"
    #[arg(long, value_name = "DRILL", conflicts_with = "seed")]
    after: Option<String>,
    /// Begin with these rows: a seed, a session .sqlite or an app's data folder
    #[arg(long, value_name = "ROWS")]
    seed: Option<PathBuf>,
    /// The moment on the page, as 2026-07-04T09:00
    #[arg(long, value_name = "MOMENT")]
    now: Option<String>,
    /// Who looks, by the name on their key
    #[arg(long, value_name = "NAME", value_parser = named)]
    me: Option<String>,
    /// The page of an agent, who sends drafts: --as agent
    #[arg(long = "as", value_name = "WHO", value_parser = named, conflicts_with = "me")]
    who: Option<String>,
    /// Save the session that the steps made, to go on with it
    #[arg(long, value_name = "NEW.sqlite")]
    keep: Option<PathBuf>,
    /// Take a picture of the whole page at the end
    #[arg(long, value_name = "FILE.png")]
    picture: Option<PathBuf>,
    /// How wide pictures are: a number, or phone for 390
    #[arg(long, value_name = "WIDTH", value_parser = width)]
    width: Option<u32>,
    /// Take pictures of what `print` puts on paper
    #[arg(long)]
    print: bool,
    /// Show all of a long table or list
    #[arg(long)]
    all: bool,
    /// Print the same as data
    #[arg(long)]
    json: bool,
}

fn width(text: &str) -> Result<u32, String> {
    if text == "phone" {
        return Ok(390);
    }
    let number = text.parse().ok();
    let number = number.filter(|number| (200..=2000).contains(number));
    number.ok_or_else(|| "Write phone, or a number from 200 to 2000.".into())
}

fn named(text: &str) -> Result<String, String> {
    let name = is_person(text).then(|| text.to_owned());
    name.ok_or_else(|| "Write agent, or a name of 1 to 60 characters.".into())
}

/// The program or the session in a folder.
fn within(path: PathBuf) -> Result<PathBuf> {
    let path = reading::inside(path);
    reading::found(&path)?;
    if !path.is_dir() {
        return Ok(path);
    }
    let own = path.join("app.shr");
    if own.is_file() {
        return Ok(own);
    }
    let files = std::fs::read_dir(&path)?.filter_map(|entry| Some(entry.ok()?.path()));
    let files = files.filter(|file| file.extension().is_some_and(|ending| ending == "shr"));
    let mut files: Vec<_> = files.collect();
    let named = path.display();
    ensure!(
        !files.is_empty(),
        "{named} has no app.sqlite and no .shr program. Name the file to look at."
    );
    ensure!(
        files.len() == 1,
        "{named} has {} .shr programs. Name the one to look at.",
        files.len()
    );
    Ok(files.remove(0))
}

fn has_a_page(program: &Program, file: &Path) -> Result<()> {
    let instead = match program.calls("cli").next() {
        Some(_) => format!("Use it with `frag run {}`, or add", file.display()),
        None => "Add".into(),
    };
    ensure!(
        program.screen.is_some(),
        "This program has no page to show. {instead} one, as in `page \"Plants\":`."
    );
    Ok(())
}

/// Somebody who looks at a page and presses its buttons.
struct Visit {
    db: Database,
    /// Where the session is, for a browser that looks as well.
    place: PathBuf,
    who: Actor,
    /// Whether to say whose page it is.
    named: bool,
    /// Somebody to look as, if nobody said who looks.
    nobody: Option<String>,
    now: String,
    turns: u64,
    view: Value,
    hands: Hands,
    all: bool,
    /// What to print, in order.
    told: Vec<Value>,
}

/// A step that nobody can do. The steps after it don't make sense then.
struct Stuck(String);

pub fn run(
    options: Options,
    app: Option<PathBuf>,
    db: Option<PathBuf>,
    allow: Option<Vec<String>>,
) -> Result<bool> {
    let json = options.json;
    match visit(options, app, db, allow) {
        // What this prints is for reading, also when a program reads it.
        Err(error) if !json => {
            let said = crate::diagnostic(&error);
            let said = said["error"].as_str().unwrap_or_default();
            eprintln!("{}{said}", terminal::mark("💣"));
            Ok(false)
        }
        done => done,
    }
}

fn visit(
    mut options: Options,
    app: Option<PathBuf>,
    db: Option<PathBuf>,
    allow: Option<Vec<String>>,
) -> Result<bool> {
    ensure!(
        db.is_none(),
        "`frag look` works on a copy in memory. Omit --db, and name a session as in `frag look SESSION.sqlite`."
    );
    let first = options.steps.first().filter(|first| !steps::is_step(first));
    let named = first.map(PathBuf::from).filter(|_| app.is_none());
    if named.is_some() {
        options.steps.remove(0);
    }
    let file = named.or(app).or_else(crate::project::local_app);
    let file = within(file.context(
        "Name a program, a session or an app's data folder, as in `frag look app.shr`.",
    )?)?;
    // Say what is wrong with a step before any of them is done.
    let steps = options.steps.iter();
    let steps = steps.map(|step| Ok((step.trim(), Step::read(step)?)));
    let steps: Vec<_> = steps.collect::<Result<_>>()?;
    let picture = options.picture.take().map(steps::png).transpose()?;
    let pictures = steps
        .iter()
        .any(|(_, step)| matches!(step, Step::Picture(_)));
    let pictured = picture.is_some() || pictures;
    ensure!(
        pictured || (!options.print && options.width.is_none()),
        "--print and --width are for a picture. Add --picture FILE.png."
    );
    if let Some(keep) = &options.keep {
        ensure!(
            keep.extension().is_some_and(|ending| ending == "sqlite") && !keep.exists(),
            "--keep writes a new file. Name one that isn't there yet, as in --keep after.sqlite."
        );
    }
    let mut camera = pictured.then(|| Camera {
        width: options.width.unwrap_or(match options.print {
            true => PAPER,
            false => crate::window::WIDTH,
        }),
        print: options.print,
        browser: Browser::start(),
    });

    let (mut visit, mut stopped) = Visit::begin(&file, allow, &options)?;
    if stopped.is_none() {
        for (text, step) in steps {
            if let Err(Stuck(why)) = visit.step(text, step, camera.as_mut())? {
                stopped = Some(json!({"step":text,"stuck":why}));
                break;
            }
        }
    }
    let mut fine = stopped.is_none();
    visit.show();
    // After the page, because it is what to do something about.
    visit.told.extend(stopped);
    let nobody = visit.nobody.take();
    visit.told.extend(nobody.map(|who| json!({"nobody":who})));
    if let (Some(path), Some(camera)) = (&picture, &mut camera) {
        let shot = visit.shoot(path, camera);
        visit.told.push(shot);
    }
    if let Some(keep) = &options.keep {
        // The page is worth reading all the same.
        visit.told.push(match Database::keep(&visit.place, keep) {
            Ok(()) => json!({"kept":keep}),
            Err(error) => json!({"not_kept":format!("{error:#}")}),
        });
    }
    drop(camera);
    let failed = |item: &Value| item["no_picture"].is_string() || item["not_kept"].is_string();
    fine &= !visit.told.iter().any(failed);
    match options.json {
        true => terminal::Output::Json.print(&visit.report())?,
        false => terminal::write(visit.text().as_bytes())?,
    }
    Ok(fine)
}

/// What takes the pictures.
struct Camera {
    width: u32,
    print: bool,
    browser: Result<Browser>,
}

impl Visit {
    /// The page before any step, and why the drill that comes first stopped.
    fn begin(
        file: &Path,
        allow: Option<Vec<String>>,
        options: &Options,
    ) -> Result<(Self, Option<Value>)> {
        let saved = file.extension().is_none_or(|ending| ending != "shr");
        let chosen = match &options.now {
            Some(now) => {
                let now = steps::moment(now);
                Some(now.context("Write a moment as --now 2026-07-04T09:00")?)
            }
            None => clock::chosen()?,
        };
        let mut failed = None;
        let (mut then, mut me) = (None, None);
        let (db, place) = if saved && file != Path::new("@embedded") {
            ensure!(allow.is_none(), "A session pins its grants. Omit --allow.");
            ensure!(
                options.after.is_none() && options.seed.is_none(),
                "{} has its own rows. --after and --seed are for a .shr program.",
                file.display()
            );
            let aside = Database::aside_of(file).with_context(|| file.display().to_string())?;
            has_a_page(aside.0.program(), file)?;
            aside
        } else {
            let mut image = live::image(file, allow)?;
            has_a_page(&image.program()?, file)?;
            let example = live::examples(file).filter(|_| options.after.is_none());
            if let Some(rows) = options.seed.as_ref().or(example.as_ref()) {
                let program = compile_file(file).with_context(|| file.display().to_string())?;
                let rows = reading::rows(rows, file, &program, &image.seed)?;
                image.seed = rows;
            }
            let log = match &options.after {
                Some(after) => {
                    let (title, most) = drill(&image, after)?;
                    // It begins with the rows that it was written for.
                    image = image.begun(&title)?;
                    let played = image.rehearse(&title, most)?;
                    failed = played.failed.map(|error| format!("{error:#}"));
                    then = Some(played.now);
                    me = Some(played.me);
                    Some(played.journal)
                }
                None => None,
            };
            Database::aside(image, log.as_ref())?
        };
        // What a drill leaves belongs to the moment where it ended.
        let now = match chosen.or(then) {
            Some(now) => now,
            None => Clock::local(None)?.now,
        };
        let given = options.me.as_ref().or(options.who.as_ref());
        // Only whoever made a decision can undo it.
        let last = me.or(db.regular()?);
        let mut nobody = None;
        let who = match (options.who.as_deref(), given.or(last.as_ref())) {
            (Some("agent"), _) => Actor {
                id: "Agent".into(),
                role: Role::Agent,
            },
            (_, Some(name)) => person(name),
            (_, None) => {
                nobody = db.personal().then(|| db.known()).transpose()?;
                person(YOU)
            }
        };
        let mut visit = Self {
            named: given.is_some() || db.personal(),
            nobody: nobody.map(|mut known| match known.is_empty() {
                true => "Maya".into(),
                false => known.remove(0),
            }),
            db,
            place,
            who,
            now,
            turns: 0,
            view: Value::Null,
            hands: Hands::default(),
            all: options.all,
            told: vec![],
        };
        visit.look()?;
        // One that is kept and opened again goes on with other numbers.
        visit.turns += visit.view["at"].as_u64().unwrap_or_default();
        Ok((visit, failed.map(|why| json!({"drill":why}))))
    }

    fn ask(&mut self, request: Value) -> Result<(u16, Value)> {
        self.turns += 1;
        // The same steps give the same page, also where an app rolls dice.
        let clock = Clock {
            now: self.now.clone(),
            seed: self.turns,
        };
        let request: Request = serde_json::from_value(request)?;
        let reply = self.db.at(clock).dispatch(&self.who, request)?;
        Ok((reply.status, reply.body))
    }

    fn look(&mut self) -> Result<()> {
        let (status, view) = self.ask(json!({"op":"view","room":"main"}))?;
        ensure!(
            status == 200,
            "The page does not open: {}",
            view["error"].as_str().unwrap_or("Something went wrong.")
        );
        self.view = view;
        Ok(())
    }

    fn step(
        &mut self,
        text: &str,
        step: Step,
        camera: Option<&mut Camera>,
    ) -> Result<Result<(), Stuck>> {
        let page = Page::new(&self.view, &self.hands);
        let done = match step {
            Step::Open(name) => match steps::to_open(&page, &name) {
                Ok(at) => {
                    let hands = page.after(Change::Reach(at));
                    self.hands = hands;
                    Ok(())
                }
                Err(why) => Err(why),
            },
            Step::Fill(rest) => {
                let room = self.view["max_request"].as_u64().unwrap_or(60 * 1024);
                let room = room.saturating_sub(1024) as usize;
                match steps::to_fill(&page, &rest) {
                    Ok((spot, text)) => {
                        let at = &page.spots[spot];
                        let entered = page.fields[at.choice][at.field].fill(text, room);
                        // Whoever can't fill it in sees what it takes.
                        let (change, done) = match entered {
                            Ok(text) => (Change::Type { spot, text }, Ok(())),
                            Err(why) => (Change::Reach(spot), Err(why)),
                        };
                        self.hands = page.after(change);
                        done
                    }
                    Err(why) => Err(why),
                }
            }
            Step::Find(rest) => {
                let looked = steps::to_find(&page, &rest).map(|(spot, text)| {
                    let text = text.to_owned();
                    page.after(Change::Look { spot, text })
                });
                looked.map(|hands| self.hands = hands)
            }
            Step::Press(name) => match steps::to_press(&page, &name) {
                Ok(at) => {
                    self.press(text, at)?;
                    Ok(())
                }
                Err(why) => Err(why),
            },
            Step::Undo => return self.back(text, "undo"),
            Step::Redo => return self.back(text, "redo"),
            Step::Now(moment) => {
                let before = std::mem::take(&mut self.view);
                self.now = moment;
                self.look()?;
                self.lose(&before, false);
                Ok(())
            }
            Step::Me(name) => {
                let before = std::mem::take(&mut self.view);
                (self.who, self.named, self.nobody) = (person(&name), true, None);
                self.look()?;
                self.lose(&before, true);
                Ok(())
            }
            Step::Look => {
                self.show();
                Ok(())
            }
            Step::Picture(path) => {
                let camera = camera.context("There is nothing to take a picture with.")?;
                let shot = self.shoot(&path, camera);
                self.told.push(shot);
                Ok(())
            }
        };
        Ok(done.map_err(Stuck))
    }

    fn press(&mut self, text: &str, at: usize) -> Result<()> {
        let page = Page::new(&self.view, &self.hands);
        let spot = &page.spots[at];
        let part = |page: &Page| found(&page.parts, spot.part).cloned();
        match spot.kind {
            Kind::Tab | Kind::Details => {
                self.hands = page.after(Change::Reach(at));
                return Ok(());
            }
            Kind::Print => {
                let name = page.called(at);
                self.hands = page.after(Change::Print(at));
                self.told.push(json!({"step":text,"print":name}));
                return Ok(());
            }
            Kind::Copy => {
                let copied = part(&page).map(|node| node["value"].clone());
                let hands = page.after(Change::Reach(at));
                self.hands = hands;
                self.told.push(json!({"step":text,"copied":copied}));
                return Ok(());
            }
            Kind::Save => {
                let node = part(&page).unwrap_or_default();
                self.hands = page.after(Change::Reach(at));
                return self.save(text, &node);
            }
            Kind::Approve => {
                let action = json!({"kind":"approve","proposal":spot.choice});
                let report = json!({"step":text,"pressed":spot.whole()});
                return self.decide(action, report);
            }
            Kind::Button | Kind::Form | Kind::Field | Kind::Search => {}
        }
        let index = spot.choice;
        let choice = page.choice(index);
        let mut report = json!({"step":text,"pressed":page.called(at)});
        let hands = page.after(Change::Reach(at));
        let (mut fields, mut wrong) = (json!({}), vec![]);
        let mut texts = vec![];
        for (at, field) in page.fields[index].iter().enumerate() {
            let (typed, _) = page.typed(index, at);
            match field.read(&typed) {
                Ok(value) => fields[&field.name] = value,
                Err(why) => wrong.push(json!({"field":field.label,"error":why})),
            }
            texts.push(typed);
        }
        if !wrong.is_empty() {
            report["missing"] = json!(wrong);
            self.hands = hands;
            self.told.push(report);
            return Ok(());
        }
        if let Some(asks) = choice["confirm"].as_str() {
            report["asked"] = json!(asks);
        }
        let mut action = json!({"kind":"choose","choice":index + 1});
        if spot.kind == Kind::Form {
            action["fields"] = fields;
        }
        let mut change = json!({"op":"change","room":"main","at":self.view["at"],
            "id":unheard()?,"action":action});
        if !choice["offer"].is_null() {
            change["offer"] = choice["offer"].clone();
        }
        let labels: Vec<_> = page.fields[index]
            .iter()
            .map(|field| (field.name.clone(), field.label.clone()))
            .collect();
        let before = std::mem::take(&mut self.view);
        let (status, reply) = self.ask(change)?;
        if status != 200 {
            self.hands = hands;
            self.view = before;
            report["refused"] = reply["error"].clone();
            if reply["code"] == "app_fault" {
                report["fault"] = json!(true);
            }
            let field = labels.iter().find(|(name, _)| reply["field"] == **name);
            if let Some((_, label)) = field {
                report["field"] = json!(label);
            }
            self.told.push(report);
            return Ok(());
        }
        self.look()?;
        let page = Page::new(&before, &hands);
        self.hands = page.sent(index, &texts, &self.view);
        if let Some(said) = reply["said"].as_array().filter(|said| !said.is_empty()) {
            report["said"] = json!(said);
        }
        self.note(&mut report);
        self.told.push(report);
        self.lose(&before, false);
        Ok(())
    }

    /// Text in a form that isn't there any more is gone, and the page says so.
    /// `other` is somebody else, who has a page that nobody did anything on.
    fn lose(&mut self, before: &Value, other: bool) {
        let hands = std::mem::take(&mut self.hands);
        let old = Page::new(before, &hands);
        let seen = old.kept();
        let new = Page::new(&self.view, &seen);
        let gone = |form: &String| other || !new.keys.contains(form);
        let mut lost = vec![];
        for (at, _) in old.keys.iter().enumerate().filter(|(_, key)| gone(key)) {
            for (field, known) in old.fields[at].iter().enumerate() {
                let (text, filled) = old.typed(at, field);
                if filled && !text.trim().is_empty() {
                    lost.push(format!("{}: {}", known.label, known.reads(&text)));
                }
            }
        }
        self.hands = match other {
            true => Hands::default(),
            false => new.kept(),
        };
        if !lost.is_empty() {
            self.told.push(json!({"lost":lost}));
        }
    }

    /// What the history says about the last decision.
    fn note(&self, report: &mut Value) {
        let last = self.view["history"].as_array().and_then(|list| list.last());
        let Some(last) = last else { return };
        if last["filled"].is_string() {
            report["with"] = last["filled"].clone();
        }
        if ["proposed", "revised"]
            .iter()
            .any(|kind| last["kind"] == **kind)
        {
            report["draft"] = json!(true);
        }
    }

    fn back(&mut self, text: &str, word: &str) -> Result<Result<(), Stuck>> {
        let found = self.view[word].clone();
        if found.is_null() {
            let mut actions = self.db.program().actions.values();
            let stays = match actions.any(|action| action.last) {
                true => " What is `final` stays, and so does what came before it.",
                false => "",
            };
            return Ok(Err(Stuck(format!(
                "There is nothing to {word} now. A person can {word} their own latest decisions, if they changed a row.{stays}"
            ))));
        }
        let mut report = json!({"step":text});
        report[format!("{word}ne")] = json!(decision(&found));
        self.decide(json!({"kind":"undo","to":found["to"]}), report)?;
        Ok(Ok(()))
    }

    /// Something that isn't on the page of the program itself.
    fn decide(&mut self, action: Value, mut report: Value) -> Result<()> {
        let change = json!({"op":"change","room":"main","at":self.view["at"],
            "id":unheard()?,"action":action});
        let (status, reply) = self.ask(change)?;
        if let Some(said) = reply["said"].as_array().filter(|said| !said.is_empty()) {
            report["said"] = json!(said);
        }
        if status != 200 {
            report["refused"] = reply["error"].clone();
            self.told.push(report);
            return Ok(());
        }
        self.told.push(report);
        let before = std::mem::take(&mut self.view);
        self.look()?;
        self.lose(&before, false);
        Ok(())
    }

    fn save(&mut self, text: &str, node: &Value) -> Result<()> {
        let request = json!({"op":"file","room":"main","at":self.view["at"],
            "number":node["number"],"file":node["file"],"now":self.view["now"]});
        let (status, reply) = self.ask(request)?;
        self.told.push(match status {
            200 => json!({"step":text,"file":reply["file"],"text":reply["text"]}),
            _ => json!({"step":text,"pressed":node["text"],"refused":reply["error"]}),
        });
        Ok(())
    }

    /// Put the page as it is now with what to print.
    fn show(&mut self) {
        let page = Page::new(&self.view, &self.hands);
        let mut seen = json!({"title":self.view["title"],"page":page.seen(self.all)});
        if self.who.role == Role::Agent {
            seen["as"] = json!("agent");
        } else if self.named {
            seen["as"] = json!(self.who.id);
        }
        if !self.view["now"].is_null() {
            seen["now"] = self.view["now"].clone();
        }
        for word in ["undo", "redo"] {
            if !self.view[word].is_null() {
                seen[word] = json!(decision(&self.view[word]));
            }
        }
        if !self.view["notices"].is_null() {
            seen["notifies"] = self.view["notices"].clone();
        }
        let drafts = self.view["reviews"].as_array().into_iter().flatten();
        let drafts: Vec<_> = drafts.map(draft).collect();
        if !drafts.is_empty() {
            seen["waiting"] = json!(drafts);
        }
        // Nothing happened since a `look`.
        if self.told.last() != Some(&seen) {
            self.told.push(seen);
        }
    }

    fn shoot(&self, path: &Path, camera: &mut Camera) -> Value {
        let taken = self.shot(path, camera);
        match taken {
            Ok(shot) => {
                let mut said = json!({"picture":path,"width":shot.width,"height":shot.height});
                if shot.whole > shot.height {
                    said["whole"] = json!(shot.whole);
                }
                said
            }
            Err(error) => json!({"no_picture":format!("{error:#}"),"file":path}),
        }
    }

    fn shot(&self, path: &Path, camera: &mut Camera) -> Result<Shot> {
        let page = Page::new(&self.view, &self.hands);
        let print = match camera.print {
            true => Some(page.paper().map_err(anyhow::Error::msg)?),
            false => None,
        };
        let browser = match &mut camera.browser {
            Ok(browser) => browser,
            Err(error) => bail!("{error:#}"),
        };
        let role = match self.who.role {
            Role::Agent => "agent",
            _ => "reviewer",
        };
        let key = crate::desktop::random()?;
        let access = json!([{"id":self.who.id,"role":role,"key":key}]).to_string();
        let access = shrapnel::room::Access::keyed(&access)?;
        let session = Database::beside(&self.place)?;
        let now = self.now.clone();
        let (ready, port) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = live::still(session, access, now, ready);
        });
        let port = port.recv().context("The page could not be served.")?;
        let address = format!("http://127.0.0.1:{port}/#key={key}");
        browser.take(&address, camera.width, &page.moves(), print, path)
    }

    /// All of it as data. The page at the end stands on its own.
    fn report(&mut self) -> Value {
        let last = self.told.iter().rposition(|item| item["page"].is_array());
        let mut report = last.map_or(json!({}), |at| self.told.remove(at));
        report["steps"] = json!(self.told);
        report
    }

    fn text(&self) -> String {
        let mut text: Vec<String> = vec![];
        for item in &self.told {
            if item["page"].is_array() {
                if text.last().is_some_and(|line| !line.is_empty()) {
                    text.push(String::new());
                }
                text.extend(page_text(item));
                text.push(String::new());
            } else {
                text.extend(step_text(item, self.all));
            }
        }
        while text.last().is_some_and(String::is_empty) {
            text.pop();
        }
        let text = text.join("\n");
        let text = text.lines().map(crate::change::clean);
        text.collect::<Vec<_>>().join("\n") + "\n"
    }
}

fn person(name: &str) -> Actor {
    Actor {
        id: name.into(),
        role: Role::Reviewer,
    }
}

/// `Lend it · Drill · Ana`
fn decision(mark: &Value) -> String {
    let words = ["label", "detail", "filled"].map(|key| mark[key].as_str());
    let words = words.into_iter().flatten().filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join(" · ")
}

fn draft(review: &Value) -> Value {
    let mut said = json!({"draft":decision(review),"by":review["author"]["id"]});
    let fields = review["fields"].as_array().into_iter().flatten();
    let fields = fields.filter_map(|field| {
        let value = match (field["text"].as_str(), field["value"].as_str()) {
            (Some(text), _) | (_, Some(text)) => text.to_owned(),
            _ if field["value"].is_null() => String::new(),
            _ => field["value"].to_string(),
        };
        let label = field["label"].as_str().unwrap_or_default();
        (!value.is_empty()).then(|| format!("{label}: {value}"))
    });
    let fields: Vec<_> = fields.collect();
    if !fields.is_empty() {
        said["with"] = json!(fields.join(" · "));
    }
    if review["reason"].is_string() {
        said["blocked"] = review["reason"].clone();
    }
    if review["can_approve"] == true {
        said["press"] = json!(format!("Approve: draft {}", review["id"]));
    }
    said
}

/// A name for a request that no session has yet.
fn unheard() -> Result<String> {
    Ok(format!("look-{}", &crate::desktop::random()?[..16]))
}

fn found<'a>(parts: &[page::Part<'a>], number: usize) -> Option<&'a Value> {
    parts.iter().find_map(|part| match part.number == number {
        true => Some(part.node),
        false => found(&part.parts, number),
    })
}

/// The drill that somebody means, and how many of its steps.
fn drill(image: &Image, wanted: &str) -> Result<(String, usize)> {
    let drills = image.drills()?;
    ensure!(!drills.is_empty(), "This app has no drills. Omit --after.");
    let names: Vec<_> = drills.iter().map(|(name, _)| name.as_str()).collect();
    let numbered = wanted.rsplit_once(':').and_then(|(name, number)| {
        let number = number.trim().parse::<usize>().ok()?;
        Some((name, number))
    });
    let whole = (find::named(&names, wanted), usize::MAX, wanted);
    let (some, most, name) = match (whole, numbered) {
        ((some, ..), Some((name, number))) if some.is_empty() => {
            (find::named(&names, name), number, name)
        }
        (whole, _) => whole,
    };
    match some[..] {
        [at] => {
            let (title, steps) = &drills[at];
            ensure!(
                most == usize::MAX || most <= *steps,
                "The drill {} has {steps} steps, so there is no step {most}.",
                quoted(title)
            );
            Ok((title.clone(), most))
        }
        [] => bail!(
            "There is no drill {}. {}",
            quoted(name),
            find::closest(name, names.into_iter())
        ),
        _ => {
            let some = some.iter().map(|at| quoted(names[*at]));
            let some = shrapnel::room::few(some.collect(), 6);
            let name = quoted(name);
            bail!("Several drills begin with {name}: {some}. Write more of the one you mean.")
        }
    }
}

/// `Saturday 2026-07-04 09:00`
fn when(moment: &str) -> Option<String> {
    let number = |from: usize, to: usize| moment.get(from..to)?.parse::<usize>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    const DAYS: [&str; 7] = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    // Sakamoto's way to tell the day of the week.
    let shift = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4].get(month.checked_sub(1)?)?;
    let year = if month < 3 {
        year.checked_sub(1)?
    } else {
        year
    };
    let name = DAYS[(year + year / 4 - year / 100 + year / 400 + shift + day) % 7];
    Some(format!("{name} {}", moment.get(..16)?.replace('T', " ")))
}

fn page_text(seen: &Value) -> Vec<String> {
    let title = seen["title"].as_str().unwrap_or_default();
    let mut first = format!("Page {}", quoted(title));
    match seen["as"].as_str() {
        Some("agent") => first += " for an agent",
        Some(name) => first += &format!(" for {name}"),
        None => {}
    }
    if let Some(when) = seen["now"].as_str().and_then(when) {
        first += &format!(", {when}");
    }
    let mut lines = vec![first];
    let parts = seen["page"].as_array().map_or(&[][..], Vec::as_slice);
    let page = Lines::new(parts).text;
    if page.is_empty() {
        lines.push("Nothing is on this page.".into());
    }
    lines.extend(page);
    let mut end = vec![];
    let notices = seen["notifies"].as_array().into_iter().flatten();
    end.extend(notices.filter_map(|text| Some(format!("Notifies: {}", text.as_str()?))));
    for draft in seen["waiting"].as_array().into_iter().flatten() {
        let word = |key: &str| draft[key].as_str().unwrap_or_default();
        let mut line = format!(
            "Draft of {}, waits for approval: {}",
            word("by"),
            word("draft")
        );
        if !word("with").is_empty() {
            line += &format!(" · {}", word("with"));
        }
        if !word("blocked").is_empty() {
            line += &format!(". It can't be approved: {}", word("blocked"));
        }
        if !word("press").is_empty() {
            line += &format!("  [{}]", word("press"));
        }
        end.push(line);
    }
    let ways = [("undo", "Undo"), ("redo", "Redo")];
    end.extend(ways.iter().filter_map(|(key, name)| {
        let what = seen[*key].as_str()?;
        Some(format!("{name}: {what}"))
    }));
    if !end.is_empty() {
        lines.push(String::new());
        lines.extend(end);
    }
    lines
}

fn step_text(item: &Value, all: bool) -> Vec<String> {
    /// Lines of a file.
    const LINES: usize = 20;
    let word = |key: &str| item[key].as_str().unwrap_or_default();
    let mut lines = vec![];
    if let Some(why) = item["drill"].as_str() {
        lines.push("Stopped. This is the page before the step that fails:".into());
        lines.extend(why.lines().map(str::to_owned));
    }
    if let Some(why) = item["stuck"].as_str() {
        let step = word("step");
        lines.push(format!("Stopped at `{step}`. {why}"));
    }
    if let Some(name) = item["pressed"].as_str() {
        if let Some(asked) = item["asked"].as_str() {
            let asked = quoted(&one_line(asked));
            lines.push(format!("[{name}] asks {asked} Answered yes."));
        }
        let missing = item["missing"].as_array();
        if let Some(missing) = missing {
            lines.push(format!("Not sent [{name}]:"));
            lines.extend(missing.iter().map(|one| {
                let [field, error] = ["field", "error"].map(|key| one[key].as_str());
                format!(
                    "  {}: {}",
                    field.unwrap_or_default(),
                    error.unwrap_or_default()
                )
            }));
        } else if item["refused"].is_string() {
            let field = item["field"].as_str();
            let field = field.map(|field| format!(" ({field})")).unwrap_or_default();
            lines.push(match item["fault"] == true {
                true => format!(
                    "[{name}] didn't work because of a mistake in the app. Nothing was changed. {}",
                    word("refused")
                ),
                false => format!("Refused [{name}]{field}: {}", word("refused")),
            });
        } else {
            let with = item["with"].as_str().map(|with| format!(" with {with}"));
            let done = if item["draft"] == true {
                "Sent a draft of"
            } else {
                "Pressed"
            };
            lines.push(format!("{done} [{name}]{}", with.unwrap_or_default()));
        }
    } else if item["refused"].is_string() {
        lines.push(format!("Refused `{}`: {}", word("step"), word("refused")));
    }
    let said = item["said"].as_array().into_iter().flatten();
    for said in said.filter_map(Value::as_str) {
        lines.push(format!("  It says {}", quoted(&one_line(said))));
    }
    for lost in item["lost"].as_array().into_iter().flatten() {
        let lost = lost.as_str().unwrap_or_default();
        lines.push(format!("Gone with its form, and not sent: {lost}"));
    }
    if let Some(name) = item["nobody"].as_str() {
        lines.push(format!(
            "Nobody said who looks, so `me()` is \"{YOU}\". See the page of somebody else with `--me {}`, or from a step on with `{}`.",
            crate::keys::typed(name),
            format_args!("'me {name}'")
        ));
    }
    for (key, name) in [("undone", "Undid"), ("redone", "Redid")] {
        if let Some(what) = item[key].as_str().filter(|_| !item["refused"].is_string()) {
            lines.push(format!("{name}: {what}"));
        }
    }
    if item["print"].is_string() {
        lines.push(format!(
            "[{}] puts its part of the page on paper. `--picture FILE.png --print` shows that.",
            word("print")
        ));
    }
    if let Some(text) = item["copied"].as_str() {
        lines.push("Copied:".into());
        lines.extend(text.lines().map(|line| format!("  {line}")));
    }
    if item["file"].is_string() && item["text"].is_string() {
        // A spreadsheet reads the mark at its start, and nobody else.
        let text = word("text").trim_start_matches('\u{feff}').lines();
        let text: Vec<_> = text.collect();
        let most = if all {
            text.len()
        } else {
            text.len().min(LINES)
        };
        lines.push(format!(
            "Saved {}, {}:",
            word("file"),
            enter::length(word("text"))
        ));
        lines.extend(text[..most].iter().map(|line| format!("  {line}")));
        if text.len() > most {
            let more = text.len() - most;
            lines.push(format!("  … and {more} more. Use --all for all."));
        }
    }
    if item["picture"].is_string() {
        let mut line = format!(
            "Picture {}, {} by {} pixels",
            word("picture"),
            item["width"],
            item["height"]
        );
        if let Some(whole) = item["whole"].as_u64() {
            line += &format!(
                ". That is the top of the page, which is {whole} long. Another tab, or `find`, makes it shorter"
            );
        }
        lines.push(line);
    }
    if item["no_picture"].is_string() {
        lines.push(format!(
            "No picture {}. {}",
            word("file"),
            word("no_picture")
        ));
    }
    if item["kept"].is_string() {
        lines.push(format!("Kept the session in {}", word("kept")));
    }
    if item["not_kept"].is_string() {
        lines.push(format!("Kept nothing. {}", word("not_kept")));
    }
    lines
}
