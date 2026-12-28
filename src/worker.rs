//! Build a private Worker bundle. Never put this directory under the public
//! static site. It contains the trusted program, seed and any imported events.
use crate::live;
use anyhow::{Result, ensure};
use clap::Args;
use serde_json::{Value, json};
use shrapnel::room::{storage::Database, too_long};
use std::{fs, path::PathBuf};

#[derive(Args)]
pub struct Options {
    /// Private output directory
    #[arg(long, default_value = "target/live-worker")]
    out: PathBuf,
    /// Worker name, also selecting the deployment's Durable Object namespace
    #[arg(long, default_value = "shrapnel-room")]
    name: String,
    /// Path to the sessions build of the Rust interpreter
    #[arg(long)]
    wasm: Option<PathBuf>,
    /// The time zone of today() and now() for everybody, such as
    /// Europe/Amsterdam. Without it, each person gets the time of their device
    #[arg(long)]
    zone: Option<String>,
    /// Show rooms, forks, step numbers and Verify replay to everybody
    #[arg(long)]
    rooms: bool,
}

pub fn build(file: PathBuf, allow: Option<Vec<String>>, options: Options) -> Result<Value> {
    let Options {
        name,
        wasm,
        out,
        zone,
        rooms,
    } = options;
    if let Some(zone) = &zone {
        ensure!(
            zone.contains('/'),
            "Write a zone by its place, such as --zone Europe/Amsterdam."
        );
        live::known_zone(zone)?;
    }
    ensure!(
        (1..=63).contains(&name.len())
            && !name.starts_with('-')
            && !name.ends_with('-')
            && name
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'),
        "Choose a Worker name with lowercase letters, digits and interior dashes."
    );
    let wasm = crate::assets::sessions(wasm.as_deref())?;
    let (image, events) = if file.extension().is_some_and(|s| s == "sqlite") {
        ensure!(
            allow.is_none(),
            "A session database already pins its grants."
        );
        Database::export(&file)?
    } else {
        let image = live::image(&file, allow)?;
        image.checked()?;
        (image, vec![])
    };
    let app = image.compile()?;
    let records = events
        .iter()
        .map(serde_json::to_string)
        .collect::<Result<Vec<_>, _>>()?;
    let origin = events.last().map_or(&app.fingerprint, |e| &e.digest);
    let data =
        json!({"image":image,"origin":origin,"fingerprint":app.fingerprint,"records":records});
    let most = app.max_request();
    let mut shown = json!({"demo":false});
    if rooms {
        shown["rooms"] = json!(true);
    }
    let web = json!({"config":shown,"zone":zone,"html":live::wire::PAGE.as_str(),"style":live::STYLE.as_str(),"script":live::SCRIPT.as_str(),
        "styleId":live::wire::STYLE_ID.as_str(),"scriptId":live::wire::SCRIPT_ID.as_str(),"keep":live::wire::KEEP,
        "policy":live::POLICY,"maxRequest":most,"tooLong":too_long(most).body});
    let config = json!({
        "name":name, "main":"worker.mjs", "compatibility_date":"2026-12-01",
        "durable_objects":{"bindings":[{"name":"ROOM","class_name":"SharedRoom"}]},
        "migrations":[{"tag":"v1","new_sqlite_classes":["SharedRoom"]}]
    });
    fs::create_dir_all(&out)?;
    // Refuse unrelated directories and symlink destinations. A generated
    // bundle can be rebuilt without replacing .dev.vars or local DO storage.
    let files = [
        "worker.mjs",
        "watch.mjs",
        "wrangler.jsonc",
        "shrapnel.wasm",
        "program.json",
        "web.json",
    ];
    let marked = out.join(".shrapnel-worker");
    let existing = marked.is_file() && fs::read_to_string(&marked)? == "shrapnel.worker/1\n";
    for entry in files {
        match out.join(entry).symlink_metadata() {
            Ok(data) => ensure!(
                existing && data.is_file(),
                "Refusing to replace {entry}. Choose a new output directory."
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    if !existing {
        use std::io::Write;
        fs::File::create_new(marked)?.write_all(b"shrapnel.worker/1\n")?;
    }
    fs::write(out.join("shrapnel.wasm"), &wasm)?;
    fs::write(out.join("program.json"), serde_json::to_vec(&data)?)?;
    fs::write(out.join("web.json"), serde_json::to_vec(&web)?)?;
    fs::write(out.join("worker.mjs"), include_str!("worker/worker.mjs"))?;
    fs::write(
        out.join("watch.mjs"),
        include_str!("../integrations/realtime/session-cloudflare.mjs"),
    )?;
    fs::write(
        out.join("wrangler.jsonc"),
        serde_json::to_string_pretty(&config)?,
    )?;
    Ok(
        json!({"config":out.join("wrangler.jsonc"),"name":name,"events":events.len(),
      "fingerprint":app.fingerprint,"base_digest":origin,"runtime_bytes":wasm.len(),
      "required_secret":"SHRAPNEL_MEMBERS","private_bundle":true}),
    )
}
