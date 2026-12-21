//! A practice room is a public program and seed with a disposable, in-memory
//! host. A private Worker bundle or session database is never an input.
use super::{Output, Root, projects, public_runtime};
use crate::{assets, live};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use shrapnel::{
    language,
    room::{App, Image, Journal},
};
use std::{collections::BTreeMap, fs, path::Path, sync::LazyLock};

pub(super) static STYLE: LazyLock<String> =
    LazyLock::new(|| format!("{}\n{}", *live::STYLE, include_str!("../live/practice.css")));

// Only the CLI can opt into publishing a set of recordings. Verify the
// entire input history of each one against the bundled app before writing.
// Keep the validated JSON as text, so JS cannot round 64-bit input values.
fn recordings(app: &App, file: Option<&Path>) -> Result<BTreeMap<String, String>> {
    let Some(file) = file else {
        return Ok(BTreeMap::new());
    };
    let name = file
        .file_name()
        .and_then(|n| n.to_str())
        .context("Expected a recordings file")?;
    ensure!(
        name.ends_with(".json"),
        "Use a JSON map of public recordings"
    );
    let source = Root::new(file)?.text(name)?;
    let entries: BTreeMap<String, Value> = serde_json::from_str(&source)?;
    ensure!(!entries.is_empty(), "Expected at least one recording");
    entries
        .into_iter()
        .map(|(key, value)| {
            language::section_id(&key)?;
            let text = serde_json::to_string(&value)?;
            Journal::from_recording(app, text.as_bytes(), None)
                .with_context(|| format!("Cannot replay sample {key}"))?;
            Ok((key, text))
        })
        .collect()
}

fn page(file: &Path, samples: Option<&Path>, wasm: &str, parent: &str) -> Result<(String, String)> {
    // A single explicit source. No module traversal into the parent project.
    let source = fs::read_to_string(file).with_context(|| file.display().to_string())?;
    let program = language::compile(&source)?;
    let image = Image {
        source,
        grants: program.grants(),
        seed: language::read_seed(file)?,
        tenant: None,
        drill_seed: None,
    };
    image.checked()?;
    let recordings = recordings(&image.compile()?, samples)?;
    let checks = program.scenarios.keys().collect::<Vec<_>>();
    let data = json!({"image":image, "scenarios":checks, "recordings":recordings});
    let policy = format!(
        "default-src 'none'; script-src 'wasm-unsafe-eval' {}; style-src {}; img-src data:; base-uri 'none'; form-action 'none'",
        assets::digest(&live::PRACTICE),
        assets::digest(&STYLE),
    );
    let controls = format!(
        r#"<div class="practice">
        <a id="back" href="{parent}">Back to site</a>
        <span id="practice-note">Refresh to start over.</span>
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
        .replace(r#"<link rel="stylesheet" href="/style.css">"#, &format!("<style>{}</style>", *STYLE))
        .replace(r#"<script type="module" src="/app.js"></script>"#, "")
        .replace(r#"<div id="intro"></div>"#, &format!(r#"{controls}<div id="intro"></div>"#))
        .replace(
            "</body>",
            &format!(
                r#"<script type="application/json" id="room-data">{}</script>
  <script type="application/octet-stream" id="room-wasm">{wasm}</script>
  <script>{}</script>
</body>"#,
                data.to_string().replace('<', "\\u003c"),
                *live::PRACTICE
            ),
        );
    Ok((program.workspace, html))
}

pub(super) fn publish(
    output: &mut Output,
    entries: &[String],
    samples: &[String],
    session_wasm: Option<&Path>,
) -> Result<Value> {
    let groups = projects::groups(entries, "--practice")?;
    let mut files_by_room = BTreeMap::new();
    for mapping in samples {
        let (route, path) = mapping
            .split_once('=')
            .context("Use --practice-recordings /path/=samples.json")?;
        ensure!(groups.contains_key(route), "No practice room at {route}");
        ensure!(
            files_by_room.insert(route, Path::new(path)).is_none(),
            "Use one recordings file per room"
        );
    }
    let mut rooms = BTreeMap::new();
    if !groups.is_empty() {
        let wasm = assets::sessions(session_wasm)?;
        public_runtime(&wasm)?;
        let wasm = STANDARD.encode(&wasm);
        for (route, files) in groups {
            ensure!(files.len() == 1, "Use a single app per practice room");
            let parent = projects::parent(output, route);
            let (name, html) = page(&files[0], files_by_room.remove(route), &wasm, &parent)
                .with_context(|| format!("Building practice room {route}"))?;
            output.add(&format!("{}index.html", &route[1..]), html)?;
            rooms.insert(route, name);
        }
    }
    Ok(json!(rooms))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_for_a_practice_room_is_found_and_stays_within_the_limits() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("heavy.shr");
        let why = || format!("{:#}", page(&file, None, "", "../").err().unwrap());
        assert!(why().starts_with(&file.display().to_string()));
        let doubled = r#"app Heavy
page "Heavy":
    var text = "0123456789abcdef"
    for i in 1 to 16:
        text += text
    var list = [text]
    for i in 1 to 5:
        list += list
    metric "Texts" len(list)
"#;
        fs::write(&file, doubled).unwrap();
        assert!(why().ends_with("or do less at once."), "{}", why());
    }
}
