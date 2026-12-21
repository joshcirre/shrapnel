//! One file that is the app: this executable with a program inside. It keeps
//! one person's rows and history on their own computer. A newer copy opens the
//! same rows, and reports go to the app's maker.
use crate::{change, live, sentry, transfer, window};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use clap::Args;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use shrapnel::{
    language::{Names, compile},
    room::{
        Access, Image,
        storage::{Database, Moved},
        upgrade::{Fills, Plan, Release},
    },
};
use std::{
    fs,
    io::{ErrorKind, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime},
};

const FORMAT: &str = "shrapnel.desktop/1";
/// Ends an executable that has an app inside. The size of the app precedes it.
const MARK: &[u8; 16] = b"shrapnel.desktop";
const MAX_PACKAGE: u64 = 256 * 1024 * 1024;
/// How long a browser can take to start.
const OPENING: Duration = Duration::from_secs(120);

#[derive(Args)]
pub struct Options {
    /// The app to create. A name ending in .app makes a macOS app
    #[arg(long)]
    out: PathBuf,
    /// Send mistakes in the app to this Sentry project, without people's text
    #[arg(long, value_name = "DSN")]
    sentry: Option<String>,
    /// An .icns file for a macOS app
    #[arg(long)]
    icon: Option<PathBuf>,
    /// Take the rows and history of the --app session along. Anyone with the app can read them
    #[arg(long)]
    with_data: bool,
    /// The release before this one. Whoever has any release up to it keeps their data
    #[arg(long, value_name = "APP")]
    after: Option<PathBuf>,
    /// Names the folder with people's data. Defaults to the one of --after, or the app's own name
    #[arg(long, value_name = "NAME")]
    id: Option<String>,
    #[command(flatten)]
    rows: change::Rows,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Package {
    format: String,
    name: String,
    /// Names the folder with people's data.
    id: String,
    /// What its maker calls the program.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file: Option<String>,
    /// When it was made. An older copy never replaces a newer one.
    released: u64,
    image: Image,
    /// What somebody who never had the app starts with. A compressed session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    data: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sentry: Option<String>,
    /// What the rows of an earlier release need.
    #[serde(default, skip_serializing_if = "Fills::is_empty")]
    fills: Fills,
    #[serde(default, skip_serializing_if = "Names::is_empty")]
    drops: Names,
    /// The releases that people can still have, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    earlier: Vec<Release>,
}

impl Package {
    fn read(data: &[u8]) -> Result<Self> {
        let package: Self = serde_json::from_slice(data).context("This app is damaged.")?;
        ensure!(package.format == FORMAT, "This app is damaged.");
        Ok(package)
    }

    /// The one in a finished app, whatever kind of computer it runs on.
    fn open(app: &Path) -> Result<Self> {
        let bundled = app.join("Contents/Resources/app.json");
        let data = if bundled.is_file() {
            transfer::read(&bundled, MAX_PACKAGE as usize)
        } else {
            let file = fs::File::open(app).with_context(|| app.display().to_string())?;
            attached(file)
                .with_context(|| format!("{} was not made by frag desktop.", app.display()))?
        };
        Self::read(&data?)
    }

    fn plan(&self) -> Plan {
        Plan {
            fills: self.fills.clone(),
            drops: self.drops.clone(),
            earlier: self.earlier.clone(),
            ..Plan::default()
        }
    }

    /// Everything that came before the release after this one.
    fn history(&self) -> Result<Vec<Release>> {
        let mut releases = self.earlier.clone();
        releases.push(Release::new(&self.image.compile()?, &self.plan())?);
        Ok(releases)
    }
}

/// What people on any release up to this one can have.
pub fn releases(app: Option<&Path>) -> Result<Vec<Release>> {
    app.map_or(Ok(vec![]), |app| Package::open(app)?.history())
}

/// What Sentry calls this version of the app.
fn release(image: &Image) -> Result<String> {
    let app = compile(&image.source)?.workspace;
    Ok(sentry::release(&app, &image.compile()?.fingerprint))
}

/// Whether a name can be one file or folder anywhere.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && !name.starts_with('.')
        && !name.contains(['/', '\\', ':'])
        && !name.chars().any(char::is_control)
}

pub fn build(app: &Path, allow: Option<Vec<String>>, options: Options) -> Result<Value> {
    if let Some(dsn) = &options.sentry {
        dsn.parse::<sentry::Dsn>()?;
    }
    let before = options.after.as_deref().map(Package::open).transpose()?;
    let mut plan = change::plan(options.rows, None, false)?;
    let image = live::image(app, allow)?;
    let saved = app.extension().is_some_and(|ext| ext == "sqlite");
    ensure!(
        saved || !options.with_data,
        "Only a .sqlite session has data to take along."
    );
    ensure!(
        !saved || options.with_data,
        "A session holds everything people entered. Add --with-data to give all of it to whoever gets the app, or package the .shr program."
    );
    plan.fits(&image)?;
    let program = compile(&image.source)?;
    let mut actions = program.actions.iter();
    if let Some((name, _)) =
        actions.find(|(_, action)| action.proposal && action.channels.contains("web"))
    {
        anyhow::bail!(
            "{name} is a draft, and a packaged app has one person, so nobody could approve it. Make it a spark, or host the app with serve."
        );
    }
    let name = options
        .out
        .file_stem()
        .and_then(|name| name.to_str())
        .filter(|name| plain(name))
        .context("Give the app a name, such as --out Tab.app")?
        .to_owned();
    // A copy of somebody's session doesn't open what they have themselves.
    let own = if saved { &name } else { &program.workspace };
    let own = before.as_ref().map_or(own, |before| &before.id);
    let id = options.id.unwrap_or_else(|| own.clone());
    ensure!(plain(&id), "Use a plain name for --id, such as Tab.");
    let mut released = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)?
        .as_millis() as u64;
    if let Some(before) = &before {
        let was = compile(&before.image.source)?.workspace;
        ensure!(
            was == program.workspace,
            "The release before this one is {was}, another app."
        );
        ensure!(
            id == before.id,
            "People have their data in {}, so {id} would start with nothing. Leave out --id.",
            before.id
        );
        plan.earlier = before.history()?;
        plan.covers(&image.compile()?)?;
        // Clocks differ, and an older release never replaces a newer one.
        released = released.max(before.released + 1);
    }
    let package = Package {
        format: FORMAT.into(),
        name: name.clone(),
        id,
        file: live::program(app),
        released,
        image,
        data: saved.then(|| carried(app)).transpose()?,
        sentry: options.sentry,
        fills: plan.fills,
        drops: plan.drops,
        earlier: plan.earlier,
    };
    let data = serde_json::to_vec(&package)?;
    ensure!(
        data.len() as u64 <= MAX_PACKAGE,
        "This session is too big to package. Copy its .sqlite file instead."
    );
    ensure!(
        !options.out.exists(),
        "{} already exists. Move it away first.",
        options.out.display()
    );
    ensure!(packaged().is_none(), "Use frag itself to package an app.");
    let runtime = std::env::current_exe()?;
    let parent = options
        .out
        .parent()
        .filter(|path| !path.as_os_str().is_empty());
    let parent = parent.unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    // Whatever goes wrong here leaves no half of an app behind.
    let workshop = tempfile::Builder::new()
        .prefix(".frag-desktop-")
        .tempdir_in(parent)?;
    let made = workshop
        .path()
        .join(options.out.file_name().unwrap_or_default());
    if options.out.extension().is_some_and(|ext| ext == "app") {
        bundle(&made, &runtime, &package, &data, options.icon.as_deref())?;
    } else {
        ensure!(options.icon.is_none(), "Only a macOS .app takes an --icon.");
        fs::copy(&runtime, &made)?;
        let mut file = fs::OpenOptions::new().append(true).open(&made)?;
        file.write_all(&data)?;
        file.write_all(&(data.len() as u64).to_le_bytes())?;
        file.write_all(MARK)?;
        file.sync_all()?;
    }
    fs::rename(&made, &options.out)?;
    Ok(
        json!({"app":options.out,"name":name,"workspace":program.workspace,
        "release":release(&package.image)?,"data_folder":shown(&home(&package.id)?),
        "program_bytes":data.len(),"data":saved,"reports":package.sentry.is_some()}),
    )
}

fn carried(session: &Path) -> Result<String> {
    let folder = tempfile::tempdir()?;
    let copy = folder.path().join("copy.sqlite");
    Database::copy(session, &copy)?;
    Database::verify(&copy).context("This session doesn't check out, so it stays here.")?;
    Database::hand_over(&copy)?;
    let data = miniz_oxide::deflate::compress_to_vec(&fs::read(copy)?, 6);
    Ok(STANDARD.encode(data))
}

fn unpack(data: &str) -> Result<Vec<u8>> {
    let data = STANDARD.decode(data).context("This app is damaged.")?;
    miniz_oxide::inflate::decompress_to_vec(&data)
        .map_err(|_| anyhow::anyhow!("This app is damaged."))
}

/// Everything in its usual place, so that signing the app covers the program.
fn bundle(
    out: &Path,
    runtime: &Path,
    package: &Package,
    data: &[u8],
    icon: Option<&Path>,
) -> Result<()> {
    let inside = out.join("Contents");
    fs::create_dir_all(inside.join("MacOS"))?;
    fs::create_dir_all(inside.join("Resources"))?;
    fs::copy(runtime, inside.join("MacOS").join(&package.name))?;
    fs::write(inside.join("Resources/app.json"), data)?;
    if let Some(icon) = icon {
        fs::copy(icon, inside.join("Resources/app.icns"))?;
    }
    let text = |value: &str| value.replace('&', "&amp;").replace('<', "&lt;");
    let release = release(&package.image)?;
    let version = release.rsplit('@').next().unwrap_or_default().into();
    let slug: String = package
        .id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let entries = [
        ("CFBundleName", text(&package.name)),
        ("CFBundleExecutable", text(&package.name)),
        ("CFBundleIdentifier", format!("app.shrapnel.{slug}")),
        ("CFBundlePackageType", "APPL".into()),
        ("CFBundleShortVersionString", version),
        ("CFBundleVersion", package.released.to_string()),
        ("CFBundleIconFile", "app".into()),
        ("LSMinimumSystemVersion", "11.0".into()),
    ];
    let mut plist = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n",
    );
    for (key, value) in entries {
        plist.push_str(&format!("<key>{key}</key><string>{value}</string>\n"));
    }
    plist.push_str("<key>NSHighResolutionCapable</key><true/>\n</dict></plist>\n");
    fs::write(inside.join("Info.plist"), plist)?;
    // Enough to run here. Sign with your own identity to give it to others.
    let _ = std::process::Command::new("codesign")
        .args(["--force", "--sign", "-"])
        .arg(out)
        .output();
    Ok(())
}

/// The app inside this executable, if there is one.
pub fn packaged() -> Option<Result<Vec<u8>>> {
    let own = std::env::current_exe().ok()?.canonicalize().ok()?;
    let beside = own.parent()?.parent()?.join("Resources/app.json");
    if own.parent()?.ends_with("Contents/MacOS") && beside.is_file() {
        return Some(transfer::read(&beside, MAX_PACKAGE as usize));
    }
    attached(fs::File::open(own).ok()?)
}

/// The app at the end of an executable.
fn attached(mut file: fs::File) -> Option<Result<Vec<u8>>> {
    let mut end = [0; 24];
    file.seek(SeekFrom::End(-24)).ok()?;
    file.read_exact(&mut end).ok()?;
    if end[8..] != MARK[..] {
        return None;
    }
    let size = u64::from_le_bytes(end[..8].try_into().ok()?);
    Some((|| {
        ensure!(size <= MAX_PACKAGE, "This app is damaged.");
        file.seek(SeekFrom::End(-24 - size as i64))?;
        let mut data = vec![0; size as usize];
        file.read_exact(&mut data)?;
        Ok(data)
    })())
}

/// Where this person's rows live.
fn home(name: &str) -> Result<PathBuf> {
    let var = |key: &str| {
        std::env::var_os(key)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let base = if cfg!(target_os = "macos") {
        var("HOME").map(|home| home.join("Library/Application Support"))
    } else if cfg!(windows) {
        var("APPDATA")
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|home| home.join(".local/share")))
    };
    Ok(base
        .context("Cannot find a folder for this app's data.")?
        .join(name))
}

/// The same with `~`, as its maker can pass it on.
fn shown(folder: &Path) -> String {
    let own = std::env::var_os("HOME").filter(|home| !home.is_empty());
    match own.and_then(|own| folder.strip_prefix(own).ok().map(Path::to_owned)) {
        Some(rest) => format!("~/{}", rest.display()),
        None => folder.display().to_string(),
    }
}

/// Put the first session in its place, all of it or nothing.
fn begin(package: &Package, file: &Path) -> Result<()> {
    let folder = file
        .parent()
        .context("Cannot find a folder for this app's data.")?;
    let mut first = tempfile::NamedTempFile::new_in(folder)?;
    match &package.data {
        Some(data) => first.write_all(&unpack(data)?)?,
        None => drop(Database::open(first.path(), package.image.clone())?),
    }
    first.as_file().sync_all()?;
    match first.persist_noclobber(file) {
        // Somebody opened the app twice, and the other one was faster.
        Err(error) if error.error.kind() == ErrorKind::AlreadyExists => Ok(()),
        // Some disks, such as exFAT, can't promise that.
        Err(error) if error.error.kind() == ErrorKind::Unsupported && !file.exists() => {
            Ok(error.file.persist(file).map(drop)?)
        }
        done => Ok(done.map(drop)?),
    }
}

fn random() -> Result<String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("OS randomness unavailable."))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub struct Running {
    server: JoinHandle<Result<()>>,
    pub address: String,
    key: String,
    token: String,
}

impl Running {
    /// Others on the computer can see the address a browser is started with.
    /// This one has a token that works once, not the key.
    pub fn link(&self) -> String {
        format!("{}#once={}", self.address, self.token)
    }

    fn wait(self) -> Result<()> {
        self.server
            .join()
            .map_err(|_| anyhow::anyhow!("The app stopped."))?
    }
}

/// Bring the rows up to this release and serve them.
fn start(package: &Package, folder: &Path) -> Result<Running> {
    let mut private = fs::DirBuilder::new();
    private.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut private, 0o700);
    private.create(folder)?;
    let file = folder.join("app.sqlite");
    if !file.exists() {
        begin(package, &file)?;
    }
    let mut news = None;
    let moved = Database::bring_up(
        &file,
        &package.image,
        &package.plan(),
        package.released,
        package.sentry.as_deref(),
    )?;
    let held = matches!(moved, Moved::Kept { .. });
    if let Moved::Kept { why, report } = moved {
        eprintln!(
            "This update does not fit the data on this computer, so the app still runs its earlier version. {why}"
        );
        news = Some(sentry::held(
            &file,
            &release(&package.image)?,
            &release(&Database::read_image(&file)?)?,
            package.file.as_deref(),
            package.released,
            &why,
            report,
        )?);
    }
    let (key, token) = (random()?, random()?);
    let access = Access::keyed(&json!([{"id":"You","role":"reviewer","key":key}]).to_string())?;
    let opening = live::Opening {
        token: token.clone(),
        key: key.clone(),
        until: Instant::now() + OPENING,
    };
    let session = Database::reopen(&file)?;
    session.wait_for_disk()?;
    // It writes to the same file, so it never comes between a person and
    // their app opening.
    let reporter = match &package.sentry {
        Some(dsn) => Some(sentry::Reporter::start(
            file.clone(),
            dsn.parse()?,
            package.file.clone(),
            news,
        )),
        None => None,
    };
    let (ready, port) = std::sync::mpsc::channel();
    let server =
        std::thread::spawn(move || live::personal(session, access, reporter, opening, held, ready));
    let Ok(port) = port.recv() else {
        server
            .join()
            .map_err(|_| anyhow::anyhow!("The app stopped."))??;
        anyhow::bail!("The app stopped.");
    };
    Ok(Running {
        server,
        address: format!("http://127.0.0.1:{port}/"),
        key,
        token,
    })
}

/// Run as the packaged app.
pub fn run(data: Vec<u8>) -> Result<()> {
    let package = Package::read(&data)?;
    let mut args = std::env::args().skip(1);
    let (mut folder, mut windowed) = (None, true);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data" => folder = Some(PathBuf::from(args.next().context("Use --data DIR")?)),
            "--no-window" => windowed = false,
            "--version" => {
                println!("{}", release(&package.image)?);
                return Ok(());
            }
            "--help" => {
                println!(
                    "{}\n\n  --data DIR   Keep the data in another folder than {}\n  --no-window  Print the address instead of opening a window\n  --version    Print the release",
                    package.name,
                    shown(&home(&package.id)?)
                );
                return Ok(());
            }
            other if other.starts_with("--") => {
                anyhow::bail!(
                    "{} takes --data DIR, --no-window and --version, not {other}.",
                    package.name
                )
            }
            // macOS can add its own, with one dash.
            _ => {}
        }
    }
    let folder = match folder {
        Some(folder) => folder,
        None => home(&package.id)?,
    };
    let running = match start(&package, &folder) {
        Ok(running) => running,
        Err(error) => {
            if windowed {
                eprintln!("{error:#}");
                let file = folder.join("app.sqlite");
                window::show(&package.name, &Page::Stopped(&error, &file))?;
            }
            return Err(error);
        }
    };
    // The key stays out of requests and logs after the number sign.
    if windowed {
        window::show(&package.name, &Page::Ready(&running))
    } else {
        println!("{}#key={}", running.address, running.key);
        running.wait()
    }
}

/// What a window shows.
pub enum Page<'a> {
    Ready(&'a Running),
    Stopped(&'a anyhow::Error, &'a Path),
}
