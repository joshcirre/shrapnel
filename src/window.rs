//! A window for a packaged app. macOS and Windows have a web view of their
//! own. Elsewhere the app opens in the person's browser.
use crate::desktop::Page;
use anyhow::Result;
#[cfg(any(target_os = "macos", target_os = "windows", test))]
use std::time::{Duration, Instant};

/// How wide the window of an app is before somebody changes that.
pub const WIDTH: u32 = 820;

/// What somebody sees when their app cannot open. There is no terminal to
/// read, and the file is all they need to ask for help.
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn stopped(name: &str, error: &anyhow::Error, file: &std::path::Path) -> String {
    let safe = |text: &str| {
        let text = text.replace('&', "&amp;").replace('<', "&lt;");
        text.replace(char::is_control, " ")
    };
    format!(
        r#"<!doctype html><meta charset="utf-8"><meta name="color-scheme" content="light dark">
<style>body{{font:15px/1.5 system-ui;max-width:34em;margin:18vh auto 0;padding:0 24px}}
h1{{font-size:20px;line-height:1.3}}code{{overflow-wrap:anywhere}}</style>
<h1>{} can’t open</h1><p>{}</p><p>Everything you entered is still in this file. Keep a copy of it before you try anything.</p>
<p><code>{}</code></p>"#,
        safe(name),
        safe(&format!("{error:#}")),
        safe(&file.display().to_string())
    )
}

/// What a page can ask of the window around it.
#[cfg(any(target_os = "macos", target_os = "windows", test))]
#[derive(Debug, PartialEq)]
enum Asked {
    Print,
    /// The same from the menu, for all of the page.
    PrintPage,
    /// A text for the clipboard, where the web view keeps its own shut.
    Copy(String),
    /// An address for the person's own browser, mail or phone.
    Open(String),
    /// Something is new on the page that its person has to hear about. The app
    /// says this, never the page.
    Notify(String),
    /// Somebody closes the window, or quits the app.
    Leave,
    /// The page asks them something first.
    Wait,
    Close,
}

#[cfg(any(target_os = "macos", target_os = "windows", test))]
impl Asked {
    fn read(message: &str) -> Option<Self> {
        match message.split_once(' ') {
            None if message == "print" => Some(Self::Print),
            None if message == "wait" => Some(Self::Wait),
            None if message == "close" => Some(Self::Close),
            Some(("copy", text)) => Some(Self::Copy(text.into())),
            // No file, no script, and no other app that has an address.
            Some(("open", to)) if shrapnel::address::opens(to) => Some(Self::Open(to.into())),
            _ => None,
        }
    }
}

/// Puts the question to the page.
#[cfg(any(target_os = "macos", target_os = "windows"))]
const LEAVE: &str = include_str!("close.js");

/// A window that somebody closes first asks its page, which can hold text that
/// isn't saved. A page that says nothing for this long has hung.
#[cfg(any(target_os = "macos", target_os = "windows", test))]
const PATIENCE: Duration = Duration::from_secs(3);

/// A page that just opened says what is new by itself.
#[cfg(any(target_os = "macos", target_os = "windows"))]
const OPENING: Duration = Duration::from_secs(5);

/// Until when the window waits for its page.
#[cfg(any(target_os = "macos", target_os = "windows", test))]
#[derive(Default)]
struct Closing(Option<Instant>);

#[cfg(any(target_os = "macos", target_os = "windows", test))]
impl Closing {
    /// Closing it again doesn't start the wait anew.
    fn begin(&mut self, now: Instant) {
        self.0.get_or_insert(now + PATIENCE);
    }
    /// Whether somebody is being asked, and it was the window that they closed.
    fn answered(&mut self) -> bool {
        self.0.take().is_some()
    }
    fn hung(&self, now: Instant) -> bool {
        self.0.is_some_and(|until| now >= until)
    }
}

// A web view on macOS ignores `window.print()`. Windows has a dialog for it, and
// its clipboard is open.
#[cfg(target_os = "macos")]
const ASKS: &str = concat!(
    include_str!("window.js"),
    "window.print = () => window.ipc.postMessage('print');
window.pbcopy = text => window.ipc.postMessage('copy ' + text);"
);
#[cfg(target_os = "windows")]
const ASKS: &str = include_str!("window.js");

#[cfg(target_os = "macos")]
fn print(view: &wry::WebView) -> wry::Result<()> {
    use wry::{PrintMargin, PrintOptions, WebViewExtDarwin};
    // 16 mm in points. The style asks for the same, but not every version listens.
    let side = 45.0;
    view.print_with_options(&PrintOptions {
        margins: PrintMargin {
            top: side,
            right: side,
            bottom: side,
            left: side,
        },
    })
}

#[cfg(target_os = "windows")]
fn print(view: &wry::WebView) -> wry::Result<()> {
    view.print()
}

#[cfg(target_os = "macos")]
fn copy(text: &str) -> std::io::Result<()> {
    use std::{io::Write, process::Stdio};
    let mut child = std::process::Command::new("/usr/bin/pbcopy")
        // Without this it takes every letter for an old Mac one.
        .env("LC_CTYPE", "UTF-8")
        .stdin(Stdio::piped())
        .spawn()?;
    // Closing its input is what makes it finish.
    let written = child.stdin.take().unwrap().write_all(text.as_bytes());
    child.wait()?;
    written
}

/// The texts go in as arguments, so nothing in them is ever a script.
#[cfg(target_os = "macos")]
fn notification(show: &str) -> [String; 6] {
    let script = format!("{show} (item 2 of argv) with title (item 1 of argv)");
    ["-e", "on run argv", "-e", &script, "-e", "end run"].map(str::to_owned)
}

/// Windows has no such thing for a single file, so there the taskbar lights up.
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn notify(window: &tao::window::Window, name: &str, text: &str) {
    use tao::window::UserAttentionType;
    window.request_user_attention(Some(UserAttentionType::Informational));
    #[cfg(target_os = "macos")]
    if let Ok(mut child) = std::process::Command::new("/usr/bin/osascript")
        .args(notification("display notification"))
        .args([name, text])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        std::thread::spawn(move || child.wait());
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (name, text);
}

/// `to` is one that `Asked::read` let through, so it has no space or quote.
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn open(to: &str) -> std::io::Result<()> {
    use std::process::Command;
    #[cfg(target_os = "macos")]
    let mut command = Command::new("/usr/bin/open");
    #[cfg(target_os = "windows")]
    let mut command = Command::new("rundll32.exe");
    #[cfg(target_os = "windows")]
    command.arg("url.dll,FileProtocolHandler");
    let mut child = command.arg(to).spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub fn show(name: &str, page: &Page) -> Result<()> {
    use muda::{
        Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu,
        accelerator::{Accelerator, Code, Modifiers},
    };
    use tao::{
        dpi::LogicalSize,
        event::{Event, WindowEvent},
        event_loop::{ControlFlow, EventLoopBuilder},
        window::WindowBuilder,
    };
    let events = EventLoopBuilder::<Asked>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title(name)
        .with_inner_size(LogicalSize::new(f64::from(WIDTH), 760.0))
        .with_min_inner_size(LogicalSize::new(360.0, 420.0))
        .build(&events)?;
    // On macOS the menu is what makes copy, paste and quit work.
    let key = |code| Some(Accelerator::new(Some(Modifiers::SUPER), code));
    // The one that comes with the system closes the app without asking.
    let quit = MenuItem::new(format!("Quit {name}"), true, key(Code::KeyQ));
    let app = Submenu::with_items(
        name,
        true,
        &[
            &PredefinedMenuItem::hide(None),
            &PredefinedMenuItem::separator(),
            &quit,
        ],
    )?;
    let edit = Submenu::with_items(
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(None),
            &PredefinedMenuItem::redo(None),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::cut(None),
            &PredefinedMenuItem::copy(None),
            &PredefinedMenuItem::paste(None),
            &PredefinedMenuItem::select_all(None),
        ],
    )?;
    let print_page = MenuItem::new("Print…", true, key(Code::KeyP));
    let file = Submenu::with_items("File", true, &[&print_page])?;
    let (print_id, quit_id) = (print_page.id().clone(), quit.id().clone());
    let asks = events.create_proxy();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        if event.id == print_id {
            let _ = asks.send_event(Asked::PrintPage);
        } else if event.id == quit_id {
            let _ = asks.send_event(Asked::Leave);
        }
    }));
    let menu = Menu::with_items(&[&app, &file, &edit])?;
    #[cfg(target_os = "macos")]
    menu.init_for_nsapp();
    let asks = events.create_proxy();
    let view = wry::WebViewBuilder::new()
        .with_initialization_script(ASKS)
        .with_ipc_handler(move |message| {
            if let Some(asked) = Asked::read(message.body()) {
                let _ = asks.send_event(asked);
            }
        });
    let view = match page {
        Page::Ready(app) => {
            let own = app.address.clone();
            view.with_url(app.link())
                // Nothing else belongs in this window.
                .with_navigation_handler(move |url| url.starts_with(&own))
                .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
        }
        Page::Stopped(error, file) => view.with_html(stopped(name, error, file)),
    };
    let view = view.build(&window)?;
    if let Page::Ready(app) = page
        && let Some(notices) = app.notices()
    {
        let asks = events.create_proxy();
        std::thread::spawn(move || {
            for text in notices {
                let _ = asks.send_event(Asked::Notify(text));
            }
        });
    }
    let (name, opened) = (name.to_owned(), Instant::now());
    let mut closing = Closing::default();
    events.run(move |event, _, flow| {
        let _ = (&view, &menu);
        let now = Instant::now();
        // Without a printer or a dialog the page is still there to read.
        match event {
            Event::UserEvent(Asked::Print) => _ = print(&view),
            #[cfg(target_os = "macos")]
            Event::UserEvent(Asked::Copy(text)) => _ = copy(&text),
            // They have it in front of them, or are about to.
            Event::UserEvent(Asked::Notify(text))
                if !window.is_focused() && opened.elapsed() > OPENING =>
            {
                notify(&window, &name, &text);
            }
            Event::UserEvent(Asked::Open(to)) => _ = open(&to),
            // What was printed before can still be in front of the page.
            Event::UserEvent(Asked::PrintPage) => {
                _ = view.evaluate_script("document.getElementById('paper')?.remove(); print()");
            }
            Event::UserEvent(Asked::Leave)
            | Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                closing.begin(now);
                _ = view.evaluate_script(LEAVE);
            }
            // They can have put it away, and quit it from the menu.
            Event::UserEvent(Asked::Wait) if closing.answered() => {
                window.set_minimized(false);
                window.set_focus();
            }
            Event::UserEvent(Asked::Close) => {
                *flow = ControlFlow::Exit;
                return;
            }
            _ => {}
        }
        *flow = match closing.0 {
            _ if closing.hung(now) => ControlFlow::Exit,
            Some(until) => ControlFlow::WaitUntil(until),
            None => ControlFlow::Wait,
        };
    })
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn show(name: &str, page: &Page) -> Result<()> {
    let Page::Ready(app) = page else {
        return Ok(());
    };
    println!("{name} is open in your browser.");
    let _ = std::process::Command::new("xdg-open")
        .arg(app.link())
        .spawn();
    loop {
        std::thread::park();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_waits_for_its_page_but_not_for_one_that_hangs() {
        let start = Instant::now();
        let after = |seconds| start + Duration::from_secs(seconds);
        let mut closing = Closing::default();
        assert!(!closing.hung(after(60)));

        // Closing it a second time doesn't make it wait longer.
        closing.begin(start);
        closing.begin(after(2));
        assert!(!closing.hung(after(2)));
        assert!(closing.hung(after(3)));

        // The page is asking somebody, and they can take their time.
        assert!(closing.answered());
        assert!(!closing.hung(after(600)));
        assert!(!closing.answered());
        // After that it can still hang.
        closing.begin(after(600));
        assert!(closing.hung(after(603)));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_notification_says_exactly_what_the_page_does() {
        // The same script, without anything on somebody's screen.
        let script =
            notification("return").map(|line| line.replace(" with title ", " & linefeed & "));
        let text = "Water \"it\" & 'é' $(date) \\ 水\n-e quit";
        let ran = std::process::Command::new("/usr/bin/osascript")
            .args(script)
            .args(["My plants", text])
            .output()
            .unwrap();
        assert!(ran.status.success());
        let said = String::from_utf8(ran.stdout).unwrap();
        assert_eq!(said.trim_end(), format!("{text}\nMy plants"));
    }

    #[test]
    fn a_window_only_listens_to_what_it_knows() {
        assert_eq!(Asked::read("print"), Some(Asked::Print));
        assert_eq!(Asked::read("wait"), Some(Asked::Wait));
        assert_eq!(Asked::read("close"), Some(Asked::Close));
        let list = "Milk\n  2 × €\t";
        let copy = Some(Asked::Copy(list.into()));
        assert_eq!(Asked::read(&format!("copy {list}")), copy);
        for to in [
            "https://example.com/orders/5?a=b#c",
            "mailto:a@b.nl?subject=Hi%20there",
            "tel:+31612345678",
        ] {
            let open = Some(Asked::Open(to.into()));
            assert_eq!(Asked::read(&format!("open {to}")), open);
        }
        for to in [
            "",
            "http://127.0.0.1:80/",
            "file:///etc/hosts",
            "javascript:alert(1)",
            "/Applications/Calculator.app",
            "-a Calculator",
            "https://example.com/ -a Calculator",
            "https://example.com/\"&calc",
            " https://example.com/",
            "x-apple.systempreferences:",
            "ms-settings:",
        ] {
            assert_eq!(Asked::read(&format!("open {to}")), None, "{to}");
        }
        for other in [
            "", "open", "Print", "print ", "print()", "copy", "close ", "leave", "{}",
        ] {
            assert_eq!(Asked::read(other), None, "{other}");
        }
    }
}
