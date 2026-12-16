//! Only explicit CLI inputs can add a playable app. A public .shr page cannot
//! reach outside its site root to bundle a sibling project or its seed.
use super::{Output, check_seed, document, public_runtime};
use crate::{assets, pack};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use shrapnel::language::site_path;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub(super) fn publish(
    output: &mut Output,
    entries: &[String],
    player_wasm: Option<&Path>,
    icon: Option<&str>,
) -> Result<Value> {
    let mut groups = BTreeMap::<&str, Vec<PathBuf>>::new();
    for entry in entries {
        let (route, path) = entry
            .split_once('=')
            .context("Use --project /path/=app.shr")?;
        site_path(route)?;
        let path = PathBuf::from(path);
        ensure!(
            route.ends_with('/')
                && route != "/"
                && !route.contains("//")
                && !route.to_ascii_lowercase().starts_with("/portable/")
                && !route.to_ascii_lowercase().starts_with("/assets/"),
            "Use a project directory such as /demos/checkout/"
        );
        ensure!(
            path.extension().is_some_and(|ext| ext == "shr") && !path.is_symlink(),
            "Publish a regular .shr project"
        );
        check_seed(&path)?;
        groups.entry(route).or_default().push(path);
    }
    let mut projects = BTreeMap::new();
    if !groups.is_empty() {
        let wasm = assets::player(player_wasm)?;
        public_runtime(&wasm)?;
        // An inline icon also works in a saved copy opened from disk.
        let icon = icon.map(|name| document::uri(name, output)).transpose()?;
        for (route, files) in groups {
            // Link to an existing parent screen, falling back to the site root.
            let (parent, _) = route.trim_end_matches('/').rsplit_once('/').unwrap();
            let gallery = if !parent.is_empty()
                && output
                    .0
                    .contains_key(&format!("{}/index.html", &parent[1..]))
            {
                format!("{parent}/")
            } else {
                "/".to_owned()
            };
            let bundle = pack::render(files, "Shrapnel", &wasm, Some(&gallery), icon.as_deref())
                .with_context(|| format!("Building project {route}"))?;
            projects.insert(route, bundle.workspaces);
            output.add(&format!("{}index.html", &route[1..]), bundle.html)?;
        }
    }
    Ok(json!(projects))
}
