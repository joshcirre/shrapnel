//! One file that is the app: this executable with a program inside. It keeps
//! one person's rows and history on their own computer. A newer copy opens the
//! same rows, and reports go to the app's maker.
use crate::{change, command, live, reading, sentry, transfer, window};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD, write::EncoderStringWriter};
use clap::Args;
use miniz_oxide::deflate::{
    compress_to_vec,
    core::{CompressorOxide, TDEFLFlush, TDEFLStatus, compress, create_comp_flags_from_zip_params},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use shrapnel::{
    language::{Names, compile, compile_file},
    room::{
        Access, App, Image, Through,
        storage::{Database, Moved},
        upgrade::{Fill, Fills, Plan, Release},
    },
    runtime::YOU,
};
use std::{
    collections::BTreeMap,
    env::consts::EXE_SUFFIX,
    ffi::OsString,
    fs,
    io::{ErrorKind, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, channel},
    },
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime},
};

const FORMAT: &str = "shrapnel.desktop/1";
/// Ends an executable that has an app inside. The size of the app precedes it.
const MARK: &[u8; 16] = b"shrapnel.desktop";
const MAX_PACKAGE: u64 = 256 * 1024 * 1024;
const TOO_BIG: &str = "This session is too big to package. Copy its .sqlite file instead.";
/// How long a browser can take to start.
const OPENING: Duration = Duration::from_secs(120);

#[derive(Args)]
pub struct Options {
    /// The program, if it isn't in --app
    pub file: Option<PathBuf>,
    /// The app to create. A name ending in .app makes a macOS app
    #[arg(long)]
    out: PathBuf,
    /// Write over an app at --out that is an earlier try of this one
    #[arg(long)]
    replace: bool,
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
    /// First see that this release opens on a copy of these rows. A data folder of the app, or its
    /// .sqlite. Can be given more than once. Nothing of it goes into the app
    #[arg(long = "try", value_name = "DATA", requires = "after")]
    tries: Vec<PathBuf>,
    /// Names the folder with people's data. Defaults to the one of --after or --replace, or the
    /// app's own name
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
    /// Tells one copy of somebody's rows from another, and from the app itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    copy: Option<String>,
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

    /// Where this person's rows live. A copy that came with rows of its own
    /// never opens the ones that were here already.
    fn folder(&self) -> Result<PathBuf> {
        let own = home(&self.id)?;
        let Some(copy) = &self.copy else {
            return Ok(own);
        };
        let beside = home(&format!("{} {copy}", self.id))?;
        // It stays where it began, also when the rows it stood beside are gone.
        if beside.join("app.sqlite").exists() {
            return Ok(beside);
        }
        let file = own.join("app.sqlite");
        let taken = file.exists() && Database::copied(&file)?.as_ref() != Some(copy);
        Ok(if taken { beside } else { own })
    }

    fn plan(&self) -> Plan {
        Plan {
            fills: self.fills.clone(),
            drops: self.drops.clone(),
            earlier: self.earlier.clone(),
            ..Plan::default()
        }
    }

    /// Try what this release does to somebody's rows, on a copy.
    fn opens(&self, data: &Path) -> Result<()> {
        let file = reading::inside(data.to_owned());
        reading::found(&file)?;
        ensure!(
            file.is_file(),
            "{} has no data of an app. Name the folder that an app was opened with, as in `./Tab --data try`, or a .sqlite file.",
            data.display()
        );
        let folder = tempfile::tempdir()?;
        let copy = folder.path().join("app.sqlite");
        let whose = || format!("With the rows in {}", data.display());
        Database::copy(&file, &copy).with_context(whose)?;
        // It may have been open in a release that is newer than this one.
        let newest = i64::MAX as u64;
        let maker = self.sentry.as_deref();
        let moved = Database::bring_up(&copy, &self.image, &self.plan(), newest, maker);
        if let Moved::Kept { why, .. } = moved.with_context(whose)? {
            anyhow::bail!(
                "{} would stay on the earlier version. {why}",
                data.display()
            );
        }
        Ok(())
    }

    /// How many releases there were with this one, as far as `--after` told.
    fn number(&self) -> usize {
        self.earlier.len() + 1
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
pub fn release(image: &Image) -> Result<String> {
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

/// What people have that the new program doesn't show, and where it goes.
/// Whoever leaves a column out should notice before anybody misses it. `next`
/// is what it comes to for rows of the release before, and `partial` has the
/// columns where only rows with nothing there get something.
fn left_behind<'a>(plan: &'a Plan, next: &Plan, partial: &Names) -> BTreeMap<&'a str, String> {
    let fate = |key: &str| {
        let Some((table, name)) = key.split_once('.') else {
            return "The new version doesn't show these rows.".into();
        };
        if plan.drops.contains(&format!("{table}.*")) {
            return "The table starts again with the rows of the seed file.".into();
        }
        if plan.fills.contains_key(key) && !next.keys().contains(key) {
            return "Everybody keeps their own value. This answer is only for rows from before the last release.".into();
        }
        let copies = plan.fills.iter().filter(|(to, fill)| {
            to.split_once('.').is_some_and(|(own, _)| own == table)
                && matches!(fill, Fill::Copy(from) if from == name)
                && next.fills.contains_key(*to)
        });
        let copies: Vec<_> = copies.map(|(to, _)| to.as_str()).collect();
        let part = copies.iter().all(|to| partial.contains(*to));
        match (copies.is_empty(), plan.fills.get(key)) {
            (false, _) if part => format!(
                "Copied to {} where that was empty. Where it wasn't, nobody sees this value anymore.",
                copies.join(" and ")
            ),
            (false, _) => format!("Copied to {}.", copies.join(" and ")),
            (true, Some(Fill::Value(value))) => {
                format!(
                    "Everybody gets {} instead of their own value.",
                    change::show(value)
                )
            }
            (true, _) => {
                "Not copied. The new version doesn't show what people entered here.".into()
            }
        }
    };
    plan.drops
        .iter()
        .map(|key| (key.as_str(), fate(key)))
        .collect()
}

/// Whether the page opens for a new person, and when they have nothing left.
/// This reads the program as its maker wrote it, so a mistake names their file.
fn starts(app: &Path, image: &Image) -> Result<()> {
    let program = compile_file(app)?;
    let (grants, tenant) = (image.grants.clone(), image.tenant.as_ref());
    let own = image.drill_seed.as_deref();
    let (app, _) = App::checked(program, grants, &image.seed, own, tenant)?;
    app.opens_empty().map(|_| ())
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
    if !saved {
        starts(app, &image)?;
    }
    plan.fits(&image)?;
    let program = compile(&image.source)?;
    ensure!(
        program.screen.is_some() || !bundled(&options.out),
        "This app has no page, so a window has nothing to show. Make a command of it, as in --out tt."
    );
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
    let own = if saved { &name } else { &program.workspace };
    let there = yields(
        &options.out,
        options.replace,
        before.is_some(),
        (&program.workspace, saved),
    )?;
    let earlier = before.as_ref().or(there.as_ref());
    let own = earlier.map_or(own, |earlier| &earlier.id);
    // Whoever has an earlier release keeps their own rows.
    let copy = (saved && before.is_none()).then(mark).transpose()?;
    let id = options.id.unwrap_or_else(|| own.clone());
    ensure!(plain(&id), "Use a plain name for --id, such as Tab.");
    let mut released = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)?
        .as_millis() as u64;
    let mut left = None;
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
        let to = image.compile()?;
        plan.covers(&to)?;
        let (next, partial) = plan.next(&before.image.compile()?, &to)?;
        left = Some(json!(left_behind(&plan, &next, &partial)));
        // Clocks differ, and an older release never replaces a newer one.
        released = released.max(before.released + 1);
    }
    let package = Package {
        format: FORMAT.into(),
        name: name.clone(),
        id,
        data: if saved {
            let data = carried(app, copy.as_deref(), |copy| {
                Database::verify(copy).map(drop)
            });
            let data = data.context("This session doesn't check out, so it stays here.")?;
            Some(data.context(TOO_BIG)?)
        } else {
            None
        },
        copy,
        file: live::program(app),
        released,
        image,
        sentry: options.sentry,
        fills: plan.fills,
        drops: plan.drops,
        earlier: plan.earlier,
    };
    ensure!(packaged().is_none(), "Use frag itself to package an app.");
    for data in &options.tries {
        package.opens(data)?;
    }
    let size = write(&package, &options.out, options.icon.as_deref())?;
    let mut made = json!({"app":options.out,"name":name,"workspace":program.workspace,
        "version":package.number(),"release":release(&package.image)?,"build":package.released,
        "data_folder":shown(&home(&package.id)?),
        "program_bytes":size,"data":saved,"reports":package.sentry.is_some()});
    let commands = program.commands(Through::Cli);
    if !commands.is_empty() {
        made["commands"] = json!(commands);
    }
    if let Some(left) = left {
        made["left_behind"] = left;
    }
    if !options.tries.is_empty() {
        made["opens"] = json!(options.tries);
    }
    if there.is_some() {
        made["replaced"] = json!(true);
    }
    Ok(made)
}

/// Whether this becomes a macOS app. Finder doesn't care about capitals.
fn bundled(out: &Path) -> bool {
    out.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
}

fn free(out: &Path) -> Result<()> {
    ensure!(
        !out.exists(),
        "{} already exists. Move it away first.",
        out.display()
    );
    Ok(())
}

/// The app that the new one goes in the place of, if there is one. Only an
/// earlier try of it makes way, and nothing that can't be made again from the
/// program. That has this name, and can bring rows of its own.
fn yields(
    out: &Path,
    replace: bool,
    after: bool,
    (workspace, rows): (&str, bool),
) -> Result<Option<Package>> {
    if !out.exists() {
        return Ok(None);
    }
    let name = out.display();
    let Ok(there) = Package::open(out) else {
        anyhow::bail!("{name} already exists, and frag didn't make it. Move it away first.");
    };
    ensure!(
        replace,
        "{name} already exists. Add `--replace` to write over it, or move it away first."
    );
    let was = compile(&there.image.source)?.workspace;
    ensure!(
        was == workspace,
        "{name} is {was}, another app, so it stays. Choose another --out."
    );
    ensure!(
        there.data.is_none() || rows,
        "{name} has rows of its own, so it stays. Choose another --out."
    );
    ensure!(
        there.number() == 1 || after,
        "{name} is version {} of this app. Add `--after {name}`, so that people keep what they have in it.",
        there.number()
    );
    Ok(Some(there))
}

/// Make the app itself, and say how many bytes the package inside takes.
fn write(package: &Package, out: &Path, icon: Option<&Path>) -> Result<usize> {
    let data = serde_json::to_vec(package)?;
    ensure!(data.len() as u64 <= MAX_PACKAGE, TOO_BIG);
    let parent = out.parent().filter(|path| !path.as_os_str().is_empty());
    let parent = parent.unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    // Whatever goes wrong here leaves no half of an app behind.
    let workshop = tempfile::Builder::new()
        .prefix(".frag-desktop-")
        .tempdir_in(parent)?;
    let made = workshop.path().join(out.file_name().unwrap_or_default());
    if bundled(out) {
        bundle(&made, package, &data, icon)?;
    } else {
        ensure!(icon.is_none(), "Only a macOS .app takes an --icon.");
        runtime(&made)?;
        let mut file = fs::OpenOptions::new().append(true).open(&made)?;
        file.write_all(&data)?;
        file.write_all(&(data.len() as u64).to_le_bytes())?;
        file.write_all(MARK)?;
        file.sync_all()?;
    }
    // The earlier one leaves with the workshop, once the new one is there.
    let earlier = workshop.path().join("earlier");
    if out.exists() {
        fs::rename(out, &earlier)?;
    }
    if let Err(error) = fs::rename(&made, out) {
        if earlier.exists() {
            fs::rename(&earlier, out)?;
        }
        return Err(error.into());
    }
    Ok(data.len())
}

/// A session as a package takes it along, or nothing if it is too big. `check`
/// says whether it may.
fn carried(
    session: &Path,
    mark: Option<&str>,
    check: fn(&Path) -> Result<()>,
) -> Result<Option<String>> {
    // Nobody should wait minutes for that answer. Twice the size is far enough
    // from the limit for an estimate.
    let pack = |part: &[u8]| compress_to_vec(part, 6).len();
    if fs::metadata(session)?.len() > MAX_PACKAGE
        && Database::packed(session, pack)? as u64 / 3 * 4 > MAX_PACKAGE * 2
    {
        return Ok(None);
    }
    let folder = tempfile::tempdir()?;
    let mut copy = folder.path().join("copy.sqlite");
    if Database::copy(session, &copy)
        .and_then(|()| check(&copy))
        .is_err()
    {
        copy = folder.path().join("rescued.sqlite");
        Database::rescue(session, &copy)?;
        check(&copy)?;
    }
    Database::hand_over(&copy, mark)?;
    pack_up(fs::File::open(copy)?, MAX_PACKAGE as usize)
}

/// Compress a file as text, up to a limit.
fn pack_up(mut file: fs::File, limit: usize) -> Result<Option<String>> {
    let mut packer = CompressorOxide::new(create_comp_flags_from_zip_params(6, 0, 0));
    let mut text = EncoderStringWriter::new(&STANDARD);
    let (mut part, mut packed) = (vec![0; 1 << 20], vec![0; 1 << 20]);
    let mut size = 0;
    loop {
        let read = file.read(&mut part)?;
        let (mut rest, end) = (&part[..read], read == 0);
        let flush = if end {
            TDEFLFlush::Finish
        } else {
            TDEFLFlush::None
        };
        loop {
            let (status, taken, made) = compress(&mut packer, rest, &mut packed, flush);
            text.write_all(&packed[..made])?;
            size += made;
            if size.div_ceil(3) * 4 > limit {
                return Ok(None);
            }
            rest = &rest[taken..];
            match status {
                TDEFLStatus::Done => return Ok(Some(text.into_inner())),
                TDEFLStatus::Okay if end || !rest.is_empty() => {}
                TDEFLStatus::Okay => break,
                _ => anyhow::bail!("This session can't be packed."),
            }
        }
    }
}

fn unpack(data: &str) -> Result<Vec<u8>> {
    let data = STANDARD.decode(data).context("This app is damaged.")?;
    miniz_oxide::inflate::decompress_to_vec(&data)
        .map_err(|_| anyhow::anyhow!("This app is damaged."))
}

/// This executable without an app inside.
fn runtime(to: &Path) -> Result<()> {
    let own = fs::File::open(std::env::current_exe()?)
        .ok()
        .context("This app was moved while it was open. Close it and open it again.")?;
    let size = own.metadata()?.len() - inside(&own).map_or(0, |size| size + 24);
    let mut copy = fs::File::create(to)?;
    std::io::copy(&mut (&own).take(size), &mut copy)?;
    runnable(to)
}

fn runnable(program: &Path) -> Result<()> {
    let mut mode = fs::metadata(program)?.permissions();
    #[cfg(unix)]
    std::os::unix::fs::PermissionsExt::set_mode(&mut mode, 0o755);
    #[cfg(not(unix))]
    mode.set_readonly(false);
    Ok(fs::set_permissions(program, mode)?)
}

/// Everything in its usual place, so that signing the app covers the program.
fn bundle(out: &Path, package: &Package, data: &[u8], icon: Option<&Path>) -> Result<()> {
    let inside = out.join("Contents");
    fs::create_dir_all(inside.join("MacOS"))?;
    fs::create_dir_all(inside.join("Resources"))?;
    let program = inside.join("MacOS").join(&package.name);
    runtime(&program)?;
    fs::write(inside.join("Resources/app.json"), data)?;
    if let Some(icon) = icon {
        fs::copy(icon, inside.join("Resources/app.icns"))
            .with_context(|| icon.display().to_string())?;
    }
    let text = |value: &str| value.replace('&', "&amp;").replace('<', "&lt;");
    let release = release(&package.image)?;
    let code = release.rsplit('@').next().unwrap_or_default();
    let version = format!("{} ({code})", package.number());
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

/// The size of the app at the end of an executable.
fn inside(mut file: &fs::File) -> Option<u64> {
    let mut end = [0; 24];
    file.seek(SeekFrom::End(-24)).ok()?;
    file.read_exact(&mut end).ok()?;
    file.rewind().ok()?;
    (end[8..] == MARK[..]).then(|| u64::from_le_bytes(end[..8].try_into().unwrap_or_default()))
}

/// The app at the end of an executable.
fn attached(mut file: fs::File) -> Option<Result<Vec<u8>>> {
    let size = inside(&file)?;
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
pub fn begin(
    file: &Path,
    fill: impl FnOnce(&mut tempfile::NamedTempFile) -> Result<()>,
) -> Result<()> {
    let folder = file
        .parent()
        .context("Cannot find a folder for this app's data.")?;
    let mut first = tempfile::NamedTempFile::new_in(folder)?;
    fill(&mut first)?;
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

/// Enough to tell the copies on one computer apart.
fn mark() -> Result<String> {
    Ok(random()?[..8].to_owned())
}

/// Write a new app with everything that happened in this one. Both go their
/// own way from there.
fn copy(package: &Package, file: &Path, out: &Path) -> Result<()> {
    ensure!(
        file.exists(),
        "There is nothing to copy yet. Open {} once first.",
        package.name
    );
    let stem = if bundled(out) {
        out.file_stem()
    } else {
        out.file_name()
    };
    let name = stem.and_then(|name| name.to_str());
    let name = name.map(|name| name.strip_suffix(EXE_SUFFIX).unwrap_or(name));
    let name = name.filter(|name| plain(name));
    let name = name.context("Give the copy a name, such as --copy Copy.app")?;
    // Reading a long history takes a while, so look at this first.
    free(out)?;
    let mark = mark()?;
    let own = std::env::current_exe()?;
    let icon = own.parent().map(|own| own.join("../Resources/app.icns"));
    let icon = icon.filter(|icon| icon.is_file());
    // Somebody waits for this one, and goes on with what they see.
    let data = carried(file, Some(&mark), Database::whole).map_err(|error| {
        // It can also be the copy that has no room.
        if Database::whole(file).is_ok() {
            return error;
        }
        anyhow::anyhow!(
            "Some of what this app saved can't be read anymore, so there is no copy. Keep {}, because everything else is in there.",
            shown(file)
        )
    })?;
    let data = data.with_context(|| {
        format!(
            "There is more in this app than a copy can hold. Everything is in {}, so back up that file.",
            shown(file)
        )
    })?;
    let copy = Package {
        format: FORMAT.into(),
        name: name.into(),
        id: package.id.clone(),
        data: Some(data),
        copy: Some(mark),
        file: package.file.clone(),
        released: package.released,
        image: package.image.clone(),
        sentry: package.sentry.clone(),
        fills: package.fills.clone(),
        drops: package.drops.clone(),
        earlier: package.earlier.clone(),
    };
    write(&copy, out, icon.as_deref().filter(|_| bundled(out))).map(drop)
}

/// Why the copy can't be there, without an error number.
fn unable(error: anyhow::Error, out: &Path) -> anyhow::Error {
    let full = matches!(
        error.downcast_ref(),
        Some(rusqlite::Error::SqliteFailure(error, _)) if error.code == rusqlite::ErrorCode::DiskFull
    );
    let kind = error.downcast_ref().map(std::io::Error::kind);
    let folder = out.parent().filter(|path| !path.as_os_str().is_empty());
    let folder = folder.map_or("this folder".into(), shown);
    match kind {
        Some(ErrorKind::StorageFull | ErrorKind::QuotaExceeded) => {
            anyhow::anyhow!("There is not enough room for a copy in {folder}.")
        }
        Some(ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem) => {
            anyhow::anyhow!("Nothing can be saved in {folder}. Choose another folder.")
        }
        _ if full => anyhow::anyhow!("There is not enough room on this computer for a copy."),
        _ => error,
    }
}

/// A copy of `Tab copy` is `Tab copy 2`, as in Finder.
fn numbered(name: &str, count: usize) -> String {
    let digits = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let own = digits.strip_suffix(" copy ").filter(|_| digits != name);
    let own = own.or(name.strip_suffix(" copy")).unwrap_or(name);
    // A long name leaves room for the number.
    let own = &own[..own.floor_char_boundary(90)];
    match count {
        1 => format!("{own} copy"),
        _ => format!("{own} copy {count}"),
    }
}

/// Where somebody finds what an app saves for them.
fn downloads() -> Result<PathBuf> {
    let own = std::env::home_dir().context("Cannot find your own folder.")?;
    // Not everybody has that folder, and macOS lets a person keep apps out of it.
    let folder = Some(own.join("Downloads"));
    let folder = folder.filter(|folder| tempfile::tempfile_in(folder).is_ok());
    Ok(folder.unwrap_or(own))
}

/// Write a file from the page there. It never takes the place of another.
fn save(name: &str, text: &str) -> Result<PathBuf> {
    let folder = downloads()?;
    let (stem, ending) = name.rsplit_once('.').context("Expected an ending.")?;
    for count in 1..100 {
        let out = folder.join(match count {
            1 => name.to_owned(),
            _ => format!("{stem} {count}.{ending}"),
        });
        let written = fs::File::create_new(&out).and_then(|mut file| {
            let done = file
                .write_all(text.as_bytes())
                .and_then(|()| file.sync_all());
            done.inspect_err(|_| drop(fs::remove_file(&out)))
        });
        match written {
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(unsaved(&error, &folder)),
            Ok(()) => return Ok(out),
        }
    }
    anyhow::bail!(
        "There are too many files with this name in {} already.",
        shown(&folder)
    )
}

/// Why there is no file, in words that somebody can act on.
fn unsaved(error: &std::io::Error, folder: &Path) -> anyhow::Error {
    let folder = shown(folder);
    match error.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => {
            anyhow::anyhow!("There is not enough room for this file in {folder}.")
        }
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => {
            anyhow::anyhow!("This app can't save anything in {folder}.")
        }
        _ => anyhow::anyhow!("This file could not be saved in {folder}. ({error})"),
    }
}

/// Put a copy where somebody finds it.
fn hand_out(package: &Package, file: &Path) -> Result<PathBuf> {
    let folder = downloads()?;
    let bundled = std::env::current_exe()?
        .parent()
        .is_some_and(|own| own.ends_with("Contents/MacOS"));
    let ending = if bundled { ".app" } else { EXE_SUFFIX };
    let out = (1..100)
        .map(|count| folder.join(numbered(&package.name, count) + ending))
        .find(|out| !out.exists())
        .context("There are too many copies in that folder already.")?;
    copy(package, file, &out).map_err(|error| unable(error, &out))?;
    Ok(out)
}

/// Open the folder with a file in Finder, and select it.
fn show(file: &Path) -> Result<()> {
    let mut open = std::process::Command::new("/usr/bin/open");
    ensure!(open.arg("-R").arg(file).status()?.success(), "Not shown.");
    Ok(())
}

/// A key that nobody can guess.
pub fn random() -> Result<String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("OS randomness unavailable."))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub struct Running {
    server: JoinHandle<Result<()>>,
    pub address: String,
    key: String,
    token: String,
    /// What the window has to notify its person of.
    #[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
    notices: Mutex<Option<Receiver<String>>>,
}

impl Running {
    /// For the one window that there is.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    pub fn notices(&self) -> Option<Receiver<String>> {
        self.notices.lock().ok()?.take()
    }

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

/// An old copy of the app runs the program that came with the rows, unless
/// that one needs a newer Frag. Then say so, and not which word it can't read.
fn newer(file: &Path, error: anyhow::Error) -> anyhow::Error {
    let unknown = error.chain().any(|cause| {
        let cause = cause.downcast_ref::<serde_json::Error>();
        cause.is_some_and(|cause| cause.to_string().starts_with("unknown "))
    });
    let program = Database::read_image(file).map(|image| image.compile());
    if !unknown && !matches!(program, Ok(Err(_))) {
        return error;
    }
    anyhow::anyhow!(
        "A newer version of this app was open here before, and this one can't read what it saved. Open the newer one again. ({error:#})"
    )
}

/// Somebody's rows, open in the version that fits them.
struct Opened {
    session: Database,
    file: PathBuf,
    /// This release doesn't fit, so it runs the one before.
    held: bool,
    news: Option<sentry::News>,
}

/// Bring the rows up to this release.
fn ready(package: &Package, folder: &Path) -> Result<Opened> {
    let mut private = fs::DirBuilder::new();
    private.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut private, 0o700);
    let made = private.create(folder);
    made.with_context(|| format!("Cannot keep rows in {}", folder.display()))?;
    let file = folder.join("app.sqlite");
    if !file.exists() {
        begin(&file, |first| {
            match &package.data {
                Some(data) => first.write_all(&unpack(data)?)?,
                None => {
                    let image = package.image.clone();
                    drop(Database::begin(first.path(), image, package.released)?);
                }
            }
            Ok(())
        })?;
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
    let session = Database::reopen_in(&file, package.released)?;
    session.wait_for_disk()?;
    Ok(Opened {
        session,
        file,
        held,
        news,
    })
}

/// Serve somebody's rows to their own window.
fn start(package: Package, folder: &Path, windowed: bool) -> Result<Running> {
    let package = &Arc::new(package);
    let Opened {
        session,
        file,
        held,
        news,
    } = ready(package, folder)?;
    let (key, token) = (random()?, random()?);
    let access = Access::keyed(&json!([{"id":YOU,"role":"reviewer","key":key}]).to_string())?;
    let opening = live::Opening {
        token: token.clone(),
        key: key.clone(),
        until: Instant::now() + OPENING,
    };
    // It writes to the same file, so it never comes between a person and
    // their app opening.
    let reporter = match &package.sentry {
        Some(dsn) => Some(sentry::Reporter::start(
            file.clone(),
            dsn.parse()?,
            package.file.clone(),
            (!held).then_some(package.released),
            news,
        )),
        None => None,
    };
    // Where the page is in a browser, that notifies its person.
    let (heard, notices) = channel();
    let own_window = windowed && cfg!(any(target_os = "macos", target_os = "windows"));
    let notifier = own_window.then(|| (live::Notifier::Window(heard), live::told(&file)));
    let (ready, port) = channel();
    let own = package.clone();
    let copy = live::Copy {
        make: Box::new(move || hand_out(&own, &file)),
        save,
        show: cfg!(target_os = "macos").then_some(show),
        named: shown,
    };
    let server = std::thread::spawn(move || {
        live::personal(
            (session, access),
            reporter,
            opening,
            held,
            copy,
            notifier,
            ready,
        )
    });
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
        notices: Mutex::new(Some(notices)),
    })
}

/// The package, with the folder that somebody named for its data.
struct Own<'a>(&'a Package, Option<PathBuf>);

impl command::Rows for Own<'_> {
    fn open(&self, place: Option<PathBuf>) -> Result<(PathBuf, Database)> {
        let Self(package, named) = self;
        let folder = place.or_else(|| named.clone());
        let folder = folder.map_or_else(|| package.folder(), Ok)?;
        let opened = ready(package, &folder);
        let opened = opened.map_err(|error| newer(&folder.join("app.sqlite"), error))?;
        Ok((opened.file, opened.session))
    }

    /// The same as the page says.
    fn mistaken(&self, session: Option<&Path>, reply: &Value) -> String {
        let mut text = "This didn't work because of a mistake in the app.".to_owned();
        if let Some(session) = session {
            text += " Nothing was changed.";
            if let Some(Ok(dsn)) = self.0.sentry.as_ref().map(|dsn| dsn.parse()) {
                sentry::send(session, dsn, self.0.file.clone(), self.0.released);
                text += " The app's maker gets a report with the numbers and dates in it, but no other text.";
            }
        }
        format!("{text} ({})", reply["error"].as_str().unwrap_or_default())
    }
}

/// Run as the packaged app. It opens a window, unless the words after its name
/// say what else to do.
pub fn run(data: Vec<u8>) -> Result<ExitCode> {
    let package = Package::read(&data)?;
    let program = package.image.program()?;
    let commands = program.calls(Through::Cli.channel()).next().is_some();
    let paged = program.screen.is_some();
    let mut args = std::env::args_os();
    let own = args.next().map(PathBuf::from);
    let own = own.as_deref().and_then(Path::file_name);
    let own = own.map_or(package.name.clone(), |name| name.to_string_lossy().into());
    let place = shown(&package.folder().or_else(|_| home(&package.id))?);
    let place = format!("Keep the data in another folder than {place}");
    let mut options = vec![
        ("--data DIR", &*place),
        (
            "--copy FILE",
            "Make a new app with everything that is in this one",
        ),
        ("--version", "Print the release"),
    ];
    if paged {
        let text = "Print the address instead of opening a window";
        options.insert(2, ("--no-window", text));
    }
    let tool = command::Tool {
        name: &own,
        image: &package.image,
        program: &program,
        options: &options,
        shared: false,
    };
    let (mut folder, mut windowed, mut out) = (None, true, None);
    let mut words: Vec<OsString> = vec![];
    while let Some(arg) = args.next() {
        match arg.to_str().unwrap_or_default() {
            "--data" => folder = Some(PathBuf::from(args.next().context("Use --data DIR")?)),
            "--copy" => out = Some(PathBuf::from(args.next().context("Use --copy FILE")?)),
            "--no-window" => windowed = false,
            "--version" => {
                println!("{} ({})", release(&package.image)?, package.released);
                return Ok(ExitCode::SUCCESS);
            }
            "--help" | "-h" => {
                println!("{}", tool.help());
                return Ok(ExitCode::SUCCESS);
            }
            // macOS can add its own.
            psn if psn.starts_with("-psn") => {}
            _ if commands => {
                words.push(arg);
                words.extend(args.by_ref());
            }
            other if other.starts_with("--") => {
                anyhow::bail!(
                    "{} takes --data DIR, --copy FILE, --no-window and --version, not {other}.",
                    package.name
                )
            }
            _ => {}
        }
    }
    if out.is_none() && windowed && (!paged || !words.is_empty()) {
        return tool.run(words, &Own(&package, folder));
    }
    let (folder, file) = match folder.map_or_else(|| package.folder(), Ok) {
        Ok(folder) => (Ok(folder.clone()), folder.join("app.sqlite")),
        Err(error) => (Err(error), home(&package.id)?.join("app.sqlite")),
    };
    if let Some(out) = out {
        folder?;
        copy(&package, &file, &out).map_err(|error| unable(error, &out))?;
        println!(
            "{} has everything that is in {} now. Anyone who gets it can read all of it.",
            out.display(),
            package.name
        );
        return Ok(ExitCode::SUCCESS);
    }
    let name = package.name.clone();
    let started = folder.and_then(|folder| start(package, &folder, windowed));
    let running = match started.map_err(|error| newer(&file, error)) {
        Ok(running) => running,
        Err(error) => {
            if windowed {
                eprintln!("{error:#}");
                window::show(&name, &Page::Stopped(&error, &file))?;
            }
            return Err(error);
        }
    };
    // The key stays out of requests and logs after the number sign.
    if windowed {
        window::show(&name, &Page::Ready(&running))?;
    } else {
        // An app that nobody has the address of shouldn't go on.
        writeln!(std::io::stdout(), "{}#key={}", running.address, running.key)?;
        running.wait()?;
    }
    Ok(ExitCode::SUCCESS)
}

/// What a window shows.
pub enum Page<'a> {
    Ready(&'a Running),
    Stopped(&'a anyhow::Error, &'a Path),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_count_on_from_the_first_name() {
        for (name, first, third) in [
            ("Tab", "Tab copy", "Tab copy 3"),
            ("Tab copy", "Tab copy", "Tab copy 3"),
            ("Tab copy 12", "Tab copy", "Tab copy 3"),
            ("Route 66", "Route 66 copy", "Route 66 copy 3"),
            ("Tab copy2", "Tab copy2 copy", "Tab copy2 copy 3"),
        ] {
            assert_eq!(numbered(name, 1), first);
            assert_eq!(numbered(name, 3), third);
        }
        // An app with the longest name there is can be copied too.
        for name in ["x".repeat(100), "é".repeat(50)] {
            assert!(plain(&name) && plain(&numbered(&name, 99)));
        }
    }

    #[test]
    fn a_session_is_packed_in_parts_up_to_a_limit() {
        let mut dice = 7_u64;
        let mut noise = |_| {
            dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(9);
            (dice >> 40) as u8
        };
        let noise: Vec<u8> = (0..3_500_000).map(&mut noise).collect();
        let text = b"Rent, 900 dollars. ".repeat(200_000);
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("some");
        for size in [0, 1, 1 << 20, (1 << 20) + 1, 3_500_000] {
            for all in [&noise, &text] {
                fs::write(&file, &all[..size]).unwrap();
                let open = || fs::File::open(&file).unwrap();
                let packed = pack_up(open(), usize::MAX / 4).unwrap().unwrap();
                assert!(unpack(&packed).unwrap() == all[..size]);
                assert_eq!(pack_up(open(), packed.len()).unwrap(), Some(packed.clone()));
                assert_eq!(pack_up(open(), packed.len() - 4).unwrap(), None);
            }
        }
    }

    #[test]
    fn a_copy_that_has_no_place_says_why() {
        let why = |kind: ErrorKind, out| {
            let error = anyhow::Error::from(std::io::Error::from(kind));
            unable(error, Path::new(out)).to_string()
        };
        assert_eq!(
            why(ErrorKind::StorageFull, "/disk/Tab.app"),
            "There is not enough room for a copy in /disk."
        );
        assert_eq!(
            why(ErrorKind::ReadOnlyFilesystem, "/disk/Tab.app"),
            "Nothing can be saved in /disk. Choose another folder."
        );
        assert_eq!(
            why(ErrorKind::PermissionDenied, "Tab.app"),
            "Nothing can be saved in this folder. Choose another folder."
        );
    }
}
