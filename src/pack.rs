//! Build a single offline page. Only trusted source, synthetic seeds and
//! optional scripted runs belong here. No workspace database is exported.
use crate::web;
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use clap::Args;
use serde_json::{Value, json};
use shrapnel::{language::compile_file, play::Player};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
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
    #[arg(
        long,
        default_value = "target/wasm32-unknown-unknown/web/shrapnel.wasm"
    )]
    wasm: PathBuf,
    /// Serve the result on loopback after building
    #[arg(long)]
    serve: bool,
    #[arg(long, requires = "serve", default_value_t = 7313)]
    port: u16,
}

fn load(path: &Path) -> Result<Value> {
    ensure!(
        path.extension().is_some_and(|e| e == "shr"),
        "Pack a .shr file"
    );
    let program = compile_file(path)?;
    let source = program.source.clone();
    let seed_file = path.with_extension("seed.json");
    let seed = if seed_file.try_exists()? {
        fs::read_to_string(seed_file)?
    } else {
        "{}".into()
    };
    ensure!(
        serde_json::to_vec(&json!({"source":source,"seed":seed}))?.len() <= 4 * 1024 * 1024,
        "Bundled program and seed are too large"
    );
    let state = program.seed(&seed)?;
    let grants = program.grants();
    let player = Player::new(program, state, grants)?;
    let frame = player.play(Default::default(), "web")?;
    let runs = player.examples()?;
    Ok(
        json!({"workspace":frame.run.workspace,"title":frame.title,"source":source,"seed":seed,"runs":runs}),
    )
}

pub fn build(app: PathBuf, options: Options) -> Result<Value> {
    ensure!(
        options.out.extension().is_some_and(|e| e == "html"),
        "Output must be an .html file"
    );
    let wasm = fs::read(&options.wasm)
        .context("Missing player runtime. Use ./shr to build it automatically.")?;
    ensure!(
        wasm.starts_with(b"\0asm\x01\0\0\0"),
        "Invalid WebAssembly runtime"
    );
    let mut workspaces = BTreeSet::new();
    let mut apps = vec![];
    for file in std::iter::once(app).chain(options.others) {
        let data = load(&file).with_context(|| file.display().to_string())?;
        ensure!(
            workspaces.insert(data["workspace"].as_str().unwrap().to_owned()),
            "Use a unique workspace name for each app"
        );
        apps.push(data);
    }
    // Never interpolate user strings as HTML, CSS, script, or a closing tag.
    let manifest = json!({"title":options.title, "apps":apps})
        .to_string()
        .replace('<', "\\u003c");
    let html = include_str!("player/index.html")
        .replace("/* STYLE */", include_str!("player/style.css"))
        .replace("/* RENDERER */", include_str!("player/render.js"))
        .replace("/* PLAYER */", include_str!("player/player.js"))
        .replace("RUNTIME_BASE64", &STANDARD.encode(wasm))
        .replace("PACK_MANIFEST", &manifest);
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
