//! Opt in to a native binary containing a trusted program, its imports and
//! the matching seed. Never read a session database or credentials here.
#[cfg(feature = "embed")]
#[path = "src/language/bundle.rs"]
mod bundle;

fn main() -> anyhow::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(feature = "embed")]
    embed()?;
    Ok(())
}

#[cfg(feature = "embed")]
fn embed() -> anyhow::Result<()> {
    use std::{collections::BTreeSet, env, fs, path::PathBuf};
    println!("cargo:rerun-if-env-changed=SHRAPNEL_EMBED");
    let file = PathBuf::from(
        env::var_os("SHRAPNEL_EMBED").unwrap_or_else(|| "apps/fire-drill/live.shr".into()),
    );
    anyhow::ensure!(
        file.extension().is_some_and(|ext| ext == "shr"),
        "SHRAPNEL_EMBED must point at a trusted .shr file"
    );
    let app = bundle::read(&file)?;
    for path in app
        .lines
        .iter()
        .map(|(path, _)| path)
        .collect::<BTreeSet<_>>()
    {
        println!("cargo:rerun-if-changed={path}");
    }
    let seed = file.with_extension("seed.json");
    let data = if seed.try_exists()? {
        println!("cargo:rerun-if-changed={}", seed.display());
        fs::read_to_string(seed)?
    } else {
        // Watch for a new seed beside an application that does not have one.
        println!(
            "cargo:rerun-if-changed={}",
            file.canonicalize()?.parent().unwrap().display()
        );
        "{}".into()
    };
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("embedded.shr"), app.source)?;
    fs::write(out.join("embedded.seed.json"), data)?;
    Ok(())
}
