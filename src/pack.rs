//! Build a single offline page. Only trusted source, synthetic seeds and
//! optional scripted runs belong here. No workspace database is exported.
use crate::{assets::digest, web};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use clap::Args;
use serde_json::{Value, json};
use shrapnel::language::compile_file;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

#[derive(Args)]
pub struct Options {
    /// Add another screen to the same player
    #[arg(long = "with")]
    others: Vec<PathBuf>,
    /// Name of the collection in the navigation bar
    #[arg(long, default_value = "Shrapnel")]
    title: String,
    /// File to generate or replace
    #[arg(long, default_value = "target/site/index.html")]
    out: PathBuf,
    /// Path to the matching WebAssembly interpreter
    #[arg(long)]
    wasm: Option<PathBuf>,
    /// Serve the result on loopback after building
    #[arg(long)]
    serve: bool,
    #[arg(long, requires = "serve", default_value_t = 7313)]
    port: u16,
}

fn load(path: &Path) -> Result<Value> {
    ensure!(
        path.extension().is_some_and(|e| e == "shr") || path == Path::new("@embedded"),
        "Pack a .shr file"
    );
    let program = compile_file(path)?;
    let source = program.source.clone();
    let seed = shrapnel::language::read_seed(path)?;
    ensure!(
        serde_json::to_vec(&json!({"source":source,"seed":seed}))?.len() <= 4 * 1024 * 1024,
        "Bundled program and seed are too large"
    );
    let own = shrapnel::language::read_drill_seed(path)?;
    let grants = program.grants();
    let (app, _) = shrapnel::room::App::checked(program, grants, &seed, own.as_deref(), None)?;
    let player = app.into_player()?;
    let frame = player.play(Default::default(), "web")?;
    // Examples were written for the app's rows, not for a customer's own.
    let runs = match own {
        Some(_) => Default::default(),
        None => player.examples()?,
    };
    Ok(
        json!({"workspace":frame.run.workspace,"title":frame.title,"source":source,"seed":seed,"runs":runs}),
    )
}

// Keep the executable text independent of the app, seed and run data so the
// same CSP hashes authorize the player on every route and in downloaded copies.
const ICON: &str = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 36 40'%3E%3Cpath fill='%23ee5128' d='M19 0C20 10 4 13 4 25a14 14 0 0 0 28 0c0-6-3-11-7-14 1 4-1 7-3 8 2-8 0-15-3-19Z'/%3E%3C/svg%3E";
pub(crate) static STYLE: &str = concat!(
    include_str!("player/style.css"),
    "\n",
    include_str!("player/table.css")
);
// A shared room and a practice room draw with the same code. It is in the
// executable once, and each page adds its own when somebody asks for it.
static RENDERER: &str = concat!(
    include_str!("player/fields.js"),
    "\n",
    include_str!("player/files.js"),
    "\n",
    include_str!("player/blocks.js"),
    "\n",
    include_str!("player/table.js"),
    "\n",
    include_str!("player/outside.js"),
    "\n",
    include_str!("player/render.js")
);

pub(crate) fn script(before: &str, after: &str) -> String {
    format!("'use strict';\n(() => {{\n{before}{RENDERER}\n{after}\n}})();")
}

pub(crate) static SCRIPT: LazyLock<String> =
    LazyLock::new(|| script("", include_str!("player/player.js")));

pub(crate) struct Bundle {
    pub html: String,
    pub workspaces: BTreeSet<String>,
}

pub(crate) fn render(
    files: impl IntoIterator<Item = PathBuf>,
    title: &str,
    wasm: &[u8],
    gallery: Option<&str>,
    icon: Option<&str>,
) -> Result<Bundle> {
    let mut workspaces = BTreeSet::new();
    let mut apps = vec![];
    for file in files {
        let data = load(&file).with_context(|| file.display().to_string())?;
        ensure!(
            workspaces.insert(data["workspace"].as_str().unwrap().to_owned()),
            "Use a unique workspace name for each app"
        );
        apps.push(data);
    }
    let mut manifest = json!({"title":title, "apps":apps});
    if let Some(parent) = gallery {
        manifest["gallery"] = parent.into();
    }
    // Insert untrusted strings last, as inert JSON. Never let them close a tag.
    let html = include_str!("player/index.html")
        .replace("PLAYER_ICON", icon.unwrap_or(ICON))
        .replace("SCRIPT_HASH", &digest(&SCRIPT))
        .replace("STYLE_HASH", &digest(STYLE))
        .replace("/* STYLE */", STYLE)
        .replace("/* SCRIPT */", &SCRIPT)
        .replace("RUNTIME_BASE64", &STANDARD.encode(wasm))
        .replace(
            "PACK_MANIFEST",
            &manifest.to_string().replace('<', "\\u003c"),
        );
    Ok(Bundle { html, workspaces })
}

pub fn build(app: PathBuf, options: Options) -> Result<Value> {
    ensure!(
        options.out.extension().is_some_and(|e| e == "html"),
        "Output must be an .html file"
    );
    let wasm = crate::assets::player(options.wasm.as_deref())?;
    let Bundle { html, workspaces } = render(
        std::iter::once(app).chain(options.others),
        &options.title,
        &wasm,
        None,
        None,
    )?;
    if let Some(dir) = options.out.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(&options.out, &html)?;
    if options.serve {
        eprintln!("Saved a standalone player at {}", options.out.display());
        return web::serve_player(html, options.port);
    }
    Ok(json!({"page":options.out,"bytes":html.len(),"workspaces":workspaces}))
}
