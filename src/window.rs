//! A window for a packaged app. macOS and Windows have a web view of their
//! own. Elsewhere the app opens in the person's browser.
use crate::desktop::Page;
use anyhow::Result;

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

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub fn show(name: &str, page: &Page) -> Result<()> {
    use muda::{Menu, PredefinedMenuItem, Submenu};
    use tao::{
        dpi::LogicalSize,
        event::{Event, WindowEvent},
        event_loop::{ControlFlow, EventLoop},
        window::WindowBuilder,
    };
    let events = EventLoop::new();
    let window = WindowBuilder::new()
        .with_title(name)
        .with_inner_size(LogicalSize::new(820.0, 760.0))
        .with_min_inner_size(LogicalSize::new(360.0, 420.0))
        .build(&events)?;
    // On macOS the menu is what makes copy, paste and quit work.
    let app = Submenu::with_items(
        name,
        true,
        &[
            &PredefinedMenuItem::hide(None),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::quit(None),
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
    let menu = Menu::with_items(&[&app, &edit])?;
    #[cfg(target_os = "macos")]
    menu.init_for_nsapp();
    let view = wry::WebViewBuilder::new();
    let view = match page {
        Page::Ready(app) => {
            let own = app.address.clone();
            view.with_url(app.link())
                // Nothing else belongs in this window.
                .with_navigation_handler(move |url| url.starts_with(&own))
        }
        Page::Stopped(error, file) => view.with_html(stopped(name, error, file)),
    };
    let view = view.build(&window)?;
    events.run(move |event, _, flow| {
        let _ = (&view, &menu);
        *flow = ControlFlow::Wait;
        if let Event::WindowEvent {
            event: WindowEvent::CloseRequested,
            ..
        } = event
        {
            *flow = ControlFlow::Exit;
        }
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
