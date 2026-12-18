//! An installation is inspectable offline. Project pins never trigger a download.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use shrapnel::recovery;
use std::path::Path;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const LABEL: &str = env!("SHRAPNEL_BUILD_LABEL");
const TARGET: &str = env!("SHRAPNEL_TARGET");

fn info() -> Value {
    json!({
        "version": VERSION,
        "revision": option_env!("SHRAPNEL_REVISION"),
        "target": TARGET,
        "embedded_web": crate::assets::bundled(),
        "embedded_project": option_env!("SHRAPNEL_EMBEDDED_PROJECT"),
        "cloud": cfg!(feature = "cloud"),
        "interpreter_abi": recovery::ABI,
        "features": recovery::FEATURES,
        "reads": [recovery::LEGACY, recovery::FORMAT],
        "writes": recovery::FORMAT,
    })
}

pub fn version(as_json: bool) -> Result<bool> {
    if as_json {
        crate::terminal::Output::JsonLine.print(&info())?;
    } else {
        println!(
            "{}Frag · Shrapnel {LABEL} · {TARGET}",
            crate::terminal::mark("🧨")
        );
        println!(
            "Opens {} and {}. Writes {}.",
            recovery::LEGACY,
            recovery::FORMAT,
            recovery::FORMAT
        );
    }
    Ok(true)
}

pub fn doctor(as_json: bool) -> Result<bool> {
    let file = Path::new(".shrapnel-version");
    let pin = if file.try_exists()? {
        let bytes = crate::transfer::read(file, 128).context("Reading .shrapnel-version")?;
        let version = std::str::from_utf8(&bytes)?.trim();
        ensure!(
            version.as_bytes().first().is_some_and(u8::is_ascii_digit)
                && version
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".+-".contains(&b)),
            "Expected a single version in .shrapnel-version"
        );
        Some(version.to_owned())
    } else {
        None
    };
    let pin_ok = pin.as_deref().is_none_or(|v| v == VERSION);
    let bundled = crate::assets::bundled();
    if bundled {
        crate::assets::player(None)?;
        crate::assets::sessions(None)?;
        crate::assets::playback(None)?;
    }
    let demo = crate::demo::example()?.recover(Some(crate::demo::PIN), None)?;
    ensure!(demo.report["verified"] == true, "Offline replay failed");
    if as_json {
        crate::terminal::Output::JsonLine.print(&json!({
            "ok":pin_ok, "build":info(), "project_version":pin,
            "project":crate::project::local_app(), "offline_replay":true
        }))?;
    } else {
        println!(
            "{}Frag · Shrapnel {LABEL} · {TARGET}",
            crate::terminal::mark("🧨")
        );
        println!("{}Offline recovery verified.", crate::terminal::mark("🧩"));
        if bundled {
            println!("All three embedded web runtimes verified.");
        } else {
            println!("Development build. Use ./frag dist to embed web runtimes.");
        }
        if let Some(pin) = pin {
            if pin_ok {
                println!("Project version {pin} matches.");
            } else {
                println!(
                    "{}This project requests Shrapnel {pin}. Install that version or review the pin before updating it.",
                    crate::terminal::mark("💣")
                );
            }
        } else {
            println!("No project pin in this directory.");
        }
    }
    Ok(pin_ok)
}
