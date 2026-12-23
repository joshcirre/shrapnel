//! Opt in to a native binary containing a trusted program, its imports and
//! the matching seed. Never read a session database or credentials here.
#[cfg(feature = "embed")]
#[path = "src/language/bundle.rs"]
mod bundle;

fn main() -> anyhow::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=SHRAPNEL_REVISION");
    let version = std::env::var("CARGO_PKG_VERSION")?;
    if let Ok(commit) = std::env::var("SHRAPNEL_REVISION") {
        anyhow::ensure!(
            commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()),
            "SHRAPNEL_REVISION must be a full Git commit ID"
        );
        println!(
            "cargo:rustc-env=SHRAPNEL_BUILD_LABEL={version} ({})",
            &commit[..12]
        );
    } else {
        println!("cargo:rustc-env=SHRAPNEL_BUILD_LABEL={version} (local)");
    }
    println!(
        "cargo:rustc-env=SHRAPNEL_TARGET={}",
        std::env::var("TARGET")?
    );
    // Match macOS/Linux 8 MiB default thread stack on Windows MSVC debug/test binaries.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        println!("cargo:rustc-link-arg-bins=/STACK:8388608");
        println!("cargo:rustc-link-arg-tests=/STACK:8388608");
    }
    #[cfg(feature = "native")]
    {
        runtimes()?;
        test_runner_id()?;
    }
    #[cfg(feature = "embed")]
    embed()?;
    Ok(())
}

// Development builds load assets from disk. The distribution build carries
// all three modules, so a copied executable can build every web target.
#[cfg(feature = "native")]
fn runtimes() -> anyhow::Result<()> {
    use std::{env, fs, path::PathBuf};
    println!("cargo:rerun-if-env-changed=SHRAPNEL_WEB_TARGET");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let target = env::var_os("SHRAPNEL_WEB_TARGET").map(PathBuf::from);
    for (name, folder) in [
        ("player.wasm", ""),
        ("sessions.wasm", "room-runtime"),
        ("playback.wasm", "site-runtime"),
    ] {
        let bytes = if let Some(target) = &target {
            let file = target
                .join(folder)
                .join("wasm32-unknown-unknown/web/shrapnel.wasm");
            println!("cargo:rerun-if-changed={}", file.display());
            let bytes = fs::read(&file)?;
            anyhow::ensure!(
                bytes.starts_with(b"\0asm\x01\0\0\0"),
                "Expected a Wasm runtime for {name}"
            );
            bytes
        } else {
            Vec::new()
        };
        fs::write(out.join(name), bytes)?;
    }
    Ok(())
}

#[cfg(feature = "embed")]
fn embed() -> anyhow::Result<()> {
    use std::{collections::BTreeSet, env, fs, path::PathBuf};
    println!("cargo:rerun-if-env-changed=SHRAPNEL_EMBED");
    let file = PathBuf::from(
        env::var_os("SHRAPNEL_EMBED")
            .unwrap_or_else(|| "tests/fixtures/fire-drill/live.shr".into()),
    );
    let kind = if file == std::path::Path::new("tests/fixtures/fire-drill/live.shr") {
        "fire-drill"
    } else {
        "custom"
    };
    println!("cargo:rustc-env=SHRAPNEL_EMBEDDED_PROJECT={kind}");
    anyhow::ensure!(
        file.extension().is_some_and(|ext| ext == "shr"),
        "SHRAPNEL_EMBED must point at a trusted .shr file"
    );
    let app = bundle::read(&file)?;
    // Compiling a customer's file needs the language itself.
    anyhow::ensure!(
        !app.source.lines().any(|line| line.starts_with("tenant ")),
        "SHRAPNEL_EMBED takes an app, not a customer's version of one"
    );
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

// Hash the test runner once when building it. Reading a multi-megabyte binary
// on every affected run costs more than testing many small workspaces.
#[cfg(feature = "native")]
fn test_runner_id() -> anyhow::Result<()> {
    use sha2::{Digest, Sha256};
    use std::{env, fs, path::Path, process::Command};

    fn add(hash: &mut Sha256, path: &Path) -> anyhow::Result<()> {
        if path.is_dir() {
            let mut entries = fs::read_dir(path)?.collect::<Result<Vec<_>, _>>()?;
            entries.sort_by_key(|entry| entry.file_name());
            for entry in entries {
                if entry.file_type()?.is_dir()
                    || entry.path().extension().is_some_and(|ext| ext == "rs")
                {
                    add(hash, &entry.path())?;
                }
            }
        } else {
            hash.update(path.as_os_str().as_encoded_bytes());
            hash.update([0]);
            hash.update(Sha256::digest(fs::read(path)?));
        }
        Ok(())
    }

    let mut hash = Sha256::new();
    for path in ["src", "build.rs", "Cargo.lock", "Cargo.toml"] {
        println!("cargo:rerun-if-changed={path}");
        add(&mut hash, Path::new(path))?;
    }
    let rustc = Command::new(env::var_os("RUSTC").unwrap())
        .arg("-vV")
        .output()?;
    anyhow::ensure!(rustc.status.success(), "Failed to identify rustc");
    hash.update(rustc.stdout);
    for key in [
        "TARGET",
        "PROFILE",
        "CARGO_ENCODED_RUSTFLAGS",
        "CARGO_FEATURE_EMBED",
        "CARGO_FEATURE_CLOUD",
    ] {
        hash.update(env::var_os(key).unwrap_or_default().as_encoded_bytes());
        hash.update([0]);
    }
    fs::write(
        Path::new(&env::var_os("OUT_DIR").unwrap()).join("test-runner"),
        hash.finalize(),
    )?;
    Ok(())
}
