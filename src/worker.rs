//! Build a private Worker bundle. Never put this directory under the public
//! static site. It contains the trusted program, seed and any imported events.
use crate::live;
use anyhow::{Context, Result, ensure};
use clap::Args;
use serde_json::{Value, json};
use shrapnel::room::{MAX_REQUEST, storage::Database};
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
    #[arg(
        long,
        default_value = "target/room-runtime/wasm32-unknown-unknown/web/shrapnel.wasm"
    )]
    wasm: PathBuf,
}

pub fn build(file: PathBuf, allow: Option<Vec<String>>, options: Options) -> Result<Value> {
    let Options { name, wasm, out } = options;
    ensure!(
        (1..=63).contains(&name.len())
            && !name.starts_with('-')
            && !name.ends_with('-')
            && name
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'),
        "Choose a Worker name with lowercase letters, digits and interior dashes."
    );
    let wasm =
        fs::read(wasm).context("Missing session runtime. Use ./shr to build it automatically.")?;
    let marker = b"shrapnel_room_v1";
    ensure!(
        wasm.starts_with(b"\0asm\x01\0\0\0") && wasm.windows(marker.len()).any(|w| w == marker),
        "Expected the sessions WebAssembly runtime."
    );
    let (image, events) = if file.extension().is_some_and(|s| s == "sqlite") {
        ensure!(
            allow.is_none(),
            "A session database already pins its grants."
        );
        Database::export(&file)?
    } else {
        (live::image(&file, allow)?, vec![])
    };
    let app = image.compile()?;
    let records = events
        .iter()
        .map(serde_json::to_string)
        .collect::<Result<Vec<_>, _>>()?;
    let origin = events.last().map_or(&app.fingerprint, |e| &e.digest);
    let data =
        json!({"image":image,"origin":origin,"fingerprint":app.fingerprint,"records":records});
    let web = json!({"html":live::HTML,"style":live::STYLE,"script":live::SCRIPT,
        "policy":live::POLICY,"maxRequest":MAX_REQUEST});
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
        out.join("wrangler.jsonc"),
        serde_json::to_string_pretty(&config)?,
    )?;
    Ok(
        json!({"config":out.join("wrangler.jsonc"),"name":name,"events":events.len(),
      "fingerprint":app.fingerprint,"base_digest":origin,"runtime_bytes":wasm.len(),
      "required_secret":"SHRAPNEL_MEMBERS","private_bundle":true}),
    )
}
