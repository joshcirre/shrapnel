//! A practice room is a public program and seed with a disposable, in-memory
//! host. A private Worker bundle or session database is never an input.
use super::{Output, projects, public_runtime};
use crate::{assets, live};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use shrapnel::{language, room::Image};
use std::{collections::BTreeMap, fs, path::Path};

pub(super) const STYLE: &str = concat!(
    include_str!("../player/style.css"),
    "\n",
    include_str!("../live/style.css"),
    "\n",
    include_str!("../live/practice.css")
);

fn page(file: &Path, wasm: &str, parent: &str) -> Result<(String, String)> {
    // A single explicit source. No module traversal into the parent project.
    let source = fs::read_to_string(file)?;
    let program = language::compile(&source)?;
    let image = Image {
        source,
        grants: program.grants(),
        seed: language::read_seed(file)?,
    };
    image.compile()?;
    let checks = program.scenarios.keys().collect::<Vec<_>>();
    let data = json!({"image":image, "scenarios":checks});
    let policy = format!(
        "default-src 'none'; script-src 'wasm-unsafe-eval' {}; style-src {}; img-src data:; base-uri 'none'; form-action 'none'",
        assets::digest(live::PRACTICE),
        assets::digest(STYLE),
    );
    let controls = format!(
        r#"<div class="practice">
        <a id="back" href="{parent}">Back to site</a>
        <span>Refresh to start over.</span>
        <span id="checks" role="status"></span>
        <button type="button" id="open-run" class="line">Open recording</button>
        <input type="file" id="recording-file" accept=".json,application/json" aria-label="Choose a recording" hidden>
      </div>"#
    );
    // Keep all program strings inert, including closing tags and ampersands.
    let html = live::HTML
        .replace(
            r#"<meta charset="utf-8">"#,
            &format!(r#"<meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="{policy}">"#),
        )
        .replace("Shrapnel · Shared room", "Shrapnel · Practice room")
        .replace(r#"<link rel="stylesheet" href="/style.css">"#, &format!("<style>{STYLE}</style>"))
        .replace(r#"<script src="/app.js" defer></script>"#, "")
        .replace(r#"<div id="intro"></div>"#, &format!(r#"{controls}<div id="intro"></div>"#))
        .replace(
            "</body>",
            &format!(
                r#"<script type="application/json" id="room-data">{}</script>
  <script type="application/octet-stream" id="room-wasm">{wasm}</script>
  <script>{}</script>
</body>"#,
                data.to_string().replace('<', "\\u003c"),
                live::PRACTICE
            ),
        );
    Ok((program.workspace, html))
}

pub(super) fn publish(
    output: &mut Output,
    entries: &[String],
    session_wasm: Option<&Path>,
) -> Result<Value> {
    let groups = projects::groups(entries, "--practice")?;
    let mut rooms = BTreeMap::new();
    if !groups.is_empty() {
        let wasm = assets::sessions(session_wasm)?;
        public_runtime(&wasm)?;
        let wasm = STANDARD.encode(&wasm);
        for (route, files) in groups {
            ensure!(files.len() == 1, "Use a single app per practice room");
            let parent = projects::parent(output, route);
            let (name, html) = page(&files[0], &wasm, &parent)
                .with_context(|| format!("Building practice room {route}"))?;
            output.add(&format!("{}index.html", &route[1..]), html)?;
            rooms.insert(route, name);
        }
    }
    Ok(json!(rooms))
}
