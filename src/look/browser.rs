//! Pictures of a page, from a browser that is on this computer already. It has
//! no window, a profile of its own and a port that it picks itself.
use anyhow::{Context, Result, anyhow, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    fs,
    net::TcpStream,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket};

/// Somebody can name one that isn't in a usual place.
const CHOSEN: &str = "SHRAPNEL_BROWSER";
/// Longer than a slow computer needs for one answer.
const PATIENCE: Duration = Duration::from_secs(20);
/// What reads a picture often makes one that is longer than this smaller, and
/// then nobody can read the words in it.
const LONGEST: u32 = 2400;
/// Puts the page in the same state as the steps left it in.
const SCRIPT: &str = include_str!("restore.js");

pub struct Browser {
    running: Running,
    socket: WebSocket<TcpStream>,
    asked: u64,
    session: String,
}

pub struct Shot {
    pub width: u32,
    pub height: u32,
    /// How long the page is.
    pub whole: u32,
}

/// Every browser that can do this and that people have, the quickest first.
fn installed() -> Vec<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    let home = home.map(PathBuf::from).unwrap_or_default();
    let mut found = vec![];
    // What Playwright installed, the newest first.
    let caches = if cfg!(target_os = "macos") {
        home.join("Library/Caches/ms-playwright")
    } else if cfg!(windows) {
        home.join("AppData/Local/ms-playwright")
    } else {
        home.join(".cache/ms-playwright")
    };
    let caches = match std::env::var_os("PLAYWRIGHT_BROWSERS_PATH") {
        Some(path) => PathBuf::from(path),
        None => caches,
    };
    let folders = fs::read_dir(caches).into_iter().flatten().flatten();
    let mut folders: Vec<_> = folders
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let (kind, number) = name.rsplit_once('-')?;
            let small = kind == "chromium_headless_shell";
            let number = number.parse::<u32>().ok()?;
            (small || kind == "chromium").then_some((small, number, entry.path()))
        })
        .collect();
    folders.sort();
    for (_, _, folder) in folders.into_iter().rev() {
        let inside = fs::read_dir(folder).into_iter().flatten().flatten();
        for folder in inside.map(|entry| entry.path()) {
            found.extend(
                [
                    "chrome-headless-shell",
                    "headless_shell",
                    "chrome",
                    "chrome-headless-shell.exe",
                    "headless_shell.exe",
                    "chrome.exe",
                    "Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing",
                    "Chromium.app/Contents/MacOS/Chromium",
                ]
                .map(|name| folder.join(name)),
            );
        }
    }
    for name in [
        "Google Chrome",
        "Chromium",
        "Microsoft Edge",
        "Brave Browser",
    ] {
        let inside = format!("Applications/{name}.app/Contents/MacOS/{name}");
        found.push(Path::new("/").join(&inside));
        found.push(home.join(inside));
    }
    for place in ["PROGRAMFILES", "PROGRAMFILES(X86)", "LOCALAPPDATA"] {
        let Some(place) = std::env::var_os(place).map(PathBuf::from) else {
            continue;
        };
        found.extend(
            [
                "Google/Chrome/Application/chrome.exe",
                "Chromium/Application/chrome.exe",
                "Microsoft/Edge/Application/msedge.exe",
                "BraveSoftware/Brave-Browser/Application/brave.exe",
            ]
            .map(|name| place.join(name)),
        );
    }
    let folders = std::env::var_os("PATH").unwrap_or_default();
    let folders: Vec<_> = std::env::split_paths(&folders).collect();
    for name in [
        "chrome-headless-shell",
        "google-chrome",
        "google-chrome-stable",
        "chromium",
        "chromium-browser",
        "microsoft-edge",
        "microsoft-edge-stable",
        "brave-browser",
    ] {
        found.extend(folders.iter().map(|folder| folder.join(name)));
    }
    found.retain(|file| file.is_file());
    found
}

fn chosen() -> Result<PathBuf> {
    if let Some(chosen) = std::env::var_os(CHOSEN) {
        let chosen = PathBuf::from(chosen);
        ensure!(
            chosen.is_file(),
            "{CHOSEN} names {}, which isn't a program.",
            chosen.display()
        );
        return Ok(chosen);
    }
    let mut found = installed().into_iter();
    found.next().with_context(|| {
        format!(
            "It takes Chrome, Chromium, Edge or Brave on this computer, and there is none in the usual places. Name one in {CHOSEN}, or install one with `npx playwright install chromium-headless-shell`."
        )
    })
}

/// A browser, and the folder with its profile. Both are gone after this,
/// however it ends.
struct Running {
    browser: Child,
    /// Waits for the end of this process, and cleans up then. It reads what
    /// nobody ever writes, so it also notices when this one is killed.
    #[cfg(unix)]
    keeper: Child,
    profile: PathBuf,
}

/// The number of the browser comes first. Its group has everything that it
/// started.
#[cfg(unix)]
const KEEPER: &str = r#"read browser; read nothing
kill -9 -"$browser" 2>/dev/null
for try in 1 2 3 4 5 6 7 8 9 10; do
  rm -rf "$1" 2>/dev/null
  [ -e "$1" ] || break
done"#;

impl Running {
    fn start(program: &Path) -> Result<Self> {
        let profile = tempfile::Builder::new().prefix("frag-look-").tempdir()?;
        let mut command = Command::new(program);
        command
            .args([
                "--headless=new",
                "--remote-debugging-port=0",
                "--no-first-run",
                "--no-default-browser-check",
                // Nothing here is anybody's own, so it never asks for a password.
                "--use-mock-keychain",
                "--password-store=basic",
                "--no-service-autorun",
                "--hide-scrollbars",
                "--mute-audio",
                "--force-color-profile=srgb",
                "--disable-gpu",
                "--disable-dev-shm-usage",
                "--disable-extensions",
                "--disable-sync",
                "--disable-breakpad",
                "--disable-crash-reporter",
                "--disable-background-networking",
                "--disable-component-update",
                "--disable-default-apps",
                "--disable-client-side-phishing-detection",
                "--metrics-recording-only",
                "--no-pings",
                // It only has to reach the page on this computer.
                "--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1",
                "--proxy-server=direct://",
            ])
            .arg(format!("--user-data-dir={}", profile.path().display()))
            .arg("about:blank")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(unix)]
        {
            use std::os::unix::{fs::MetadataExt, process::CommandExt};
            // Ctrl+C is for this process. The keeper stops the browser.
            command.process_group(0);
            // Chrome doesn't start for root with its sandbox.
            if fs::metadata(profile.path())?.uid() == 0 {
                command.arg("--no-sandbox");
            }
        }
        #[cfg(unix)]
        let mut keeper = {
            use std::os::unix::process::CommandExt;
            let mut keeper = Command::new("/bin/sh");
            keeper.args(["-c", KEEPER, "keeper"]).arg(profile.path());
            keeper.process_group(0).stdin(Stdio::piped());
            keeper.stdout(Stdio::null()).stderr(Stdio::null());
            keeper.spawn().context("Cannot start /bin/sh")?
        };
        let browser = command.spawn();
        let browser = browser.with_context(|| format!("Cannot start {}", program.display()));
        #[cfg(unix)]
        if let (Ok(browser), Some(keeper)) = (&browser, &mut keeper.stdin) {
            use std::io::Write;
            writeln!(keeper, "{}", browser.id())?;
        }
        let browser = browser?;
        Ok(Self {
            browser,
            #[cfg(unix)]
            keeper,
            profile: profile.keep(),
        })
    }

    /// The port that the browser picked, and what to ask for there.
    fn address(&mut self) -> Result<(u16, String)> {
        let file = self.profile.join("DevToolsActivePort");
        let until = Instant::now() + PATIENCE;
        loop {
            let text = fs::read_to_string(&file).unwrap_or_default();
            if let Some((port, path)) = text.split_once('\n')
                && let Ok(port) = port.parse()
                && !path.is_empty()
            {
                return Ok((port, path.trim().into()));
            }
            if let Some(status) = self.browser.try_wait()? {
                bail!("The browser stopped at once, with {status}.");
            }
            ensure!(Instant::now() < until, "The browser did not start in time.");
            std::thread::sleep(Duration::from_millis(3));
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            // Now the keeper has nothing more to read.
            drop(self.keeper.stdin.take());
            let _ = self.browser.wait();
            let _ = self.keeper.wait();
        }
        #[cfg(not(unix))]
        {
            let _ = self.browser.kill();
            let _ = self.browser.wait();
            for _ in 0..50 {
                if fs::remove_dir_all(&self.profile).is_ok() || !self.profile.exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

impl Browser {
    pub fn start() -> Result<Self> {
        let program = chosen()?;
        let named = || format!("{} can't take it", program.display());
        Self::open(&program).with_context(named)
    }

    fn open(program: &Path) -> Result<Self> {
        let mut running = Running::start(program)?;
        let (port, path) = running.address()?;
        let stream = TcpStream::connect(("127.0.0.1", port))?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(PATIENCE))?;
        stream.set_write_timeout(Some(PATIENCE))?;
        let address = format!("ws://127.0.0.1:{port}{path}");
        let limits = tungstenite::protocol::WebSocketConfig::default()
            .max_message_size(None)
            .max_frame_size(None);
        let (socket, _) = tungstenite::client::client_with_config(address, stream, Some(limits))
            .map_err(|error| anyhow!("{error}"))?;
        let mut browser = Self {
            running,
            socket,
            asked: 0,
            session: String::new(),
        };
        let target = browser.ask("Target.createTarget", json!({"url":"about:blank"}))?;
        let attach = json!({"targetId":target["targetId"],"flatten":true});
        let attached = browser.ask("Target.attachToTarget", attach)?;
        let session = attached["sessionId"].as_str();
        browser.session = session.context("The browser gave no page.")?.into();
        Ok(browser)
    }

    /// Ask for one thing and wait for the answer to it.
    fn ask(&mut self, method: &str, params: Value) -> Result<Value> {
        self.asked += 1;
        let mut request = json!({"id":self.asked,"method":method,"params":params});
        if !self.session.is_empty() {
            request["sessionId"] = json!(self.session);
        }
        self.socket.send(Message::text(request.to_string()))?;
        loop {
            let message = self.socket.read().map_err(|error| {
                let status = self.running.browser.try_wait().ok().flatten();
                match status {
                    Some(status) => anyhow!("The browser stopped, with {status}."),
                    None => anyhow!("The browser doesn't answer ({method}): {error}"),
                }
            })?;
            let Message::Text(text) = message else {
                continue;
            };
            let mut reply: Value = serde_json::from_str(&text)?;
            if reply["id"] != self.asked {
                continue;
            }
            if let Some(error) = reply["error"]["message"].as_str() {
                bail!("{method}: {error}");
            }
            return Ok(reply["result"].take());
        }
    }

    /// What a script on the page comes to, once it is done.
    fn run(&mut self, script: &str) -> Result<Value> {
        let params = json!({"expression":script,"awaitPromise":true,"returnByValue":true});
        let mut reply = self.ask("Runtime.evaluate", params)?;
        let wrong = &reply["exceptionDetails"];
        if !wrong.is_null() {
            let why = wrong["exception"]["description"].as_str();
            let why = why.or(wrong["text"].as_str()).unwrap_or("unknown");
            bail!("The page didn't get ready. {why}");
        }
        Ok(reply["result"]["value"].take())
    }

    fn sized(&mut self, width: u32, height: u32) -> Result<()> {
        let size = json!({"width":width,"height":height,"deviceScaleFactor":1,"mobile":false});
        self.ask("Emulation.setDeviceMetricsOverride", size)?;
        Ok(())
    }

    /// Take a picture of all of the page at this address.
    pub fn take(
        &mut self,
        address: &str,
        width: u32,
        moves: &Value,
        print: Option<usize>,
        file: &Path,
    ) -> Result<Shot> {
        // A page that fits its window says how long it is itself.
        self.sized(width, 600)?;
        let calm = json!([{"name":"prefers-reduced-motion","value":"reduce"},
            {"name":"prefers-color-scheme","value":"light"}]);
        self.ask("Emulation.setEmulatedMedia", json!({"features":calm}))?;
        self.ask("Page.navigate", json!({"url":address}))?;
        self.run(&format!("({SCRIPT})({moves},{})", json!(print)))?;
        if print.is_some() {
            let paper = json!({"media":"print","features":calm});
            self.ask("Emulation.setEmulatedMedia", paper)?;
        }
        self.sized(width, 100)?;
        let measure = "new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => \
            done(Math.ceil(document.documentElement.scrollHeight)))))";
        let whole = self.run(measure)?.as_u64().unwrap_or(0) as u32;
        let height = whole.clamp(1, LONGEST);
        self.sized(width, height)?;
        self.run(measure)?;
        let shot = self.ask("Page.captureScreenshot", json!({"format":"png"}))?;
        let picture = STANDARD.decode(shot["data"].as_str().unwrap_or_default())?;
        fs::write(file, picture).context("Cannot write it")?;
        // The next one is of another page.
        self.ask("Page.navigate", json!({"url":"about:blank"}))?;
        Ok(Shot {
            width,
            height,
            whole,
        })
    }
}
