"""Collect license texts from the locked sources used to build the distribution."""

import json
import subprocess
from pathlib import Path


def output(*args):
    return subprocess.check_output(args, text=True).strip()


def notices(target):
    packages = {}
    for platform, features in (
        (target, ["--features", "embed"]),
        ("wasm32-unknown-unknown", ["--no-default-features", "--features", "sessions,playback"]),
    ):
        data = output("cargo", "metadata", "--locked", "--offline", "--format-version=1",
                      "--filter-platform", platform, *features)
        for pkg in json.loads(data)["packages"]:
            if pkg["source"]:
                packages[(pkg["name"], pkg["version"])] = pkg
    texts = [
        "Shrapnel includes SQLite (public domain, https://sqlite.org/copyright.html).",
        "See RUST-LICENSES.html for the Rust standard library and its dependencies.",
        "The following notices cover the locked native and WebAssembly build, including build tools.",
    ]
    for (name, version), pkg in sorted(packages.items()):
        root = Path(pkg["manifest_path"]).parent
        files = sorted(f for f in root.iterdir() if f.is_file() and f.name.upper().startswith(
            ("LICENSE", "LICENCE", "NOTICE", "COPYING", "COPYRIGHT", "UNLICENSE")))
        if (name, version) == ("wasmparser", "0.245.1") and not files:
            # The crate omits the workspace license. MIT from bytecodealliance/wasm-tools
            # at 76927bf4bdbddf4b15f835c5eddfffbdfe3bdbd5 (the crate's .cargo_vcs_info.json).
            files = [Path(__file__).parent / "licenses/wasmparser-0.245.1-MIT.txt"]
        if (name, version) in {
            ("block2", "0.6.2"),
            ("dispatch2", "0.3.1"),
            ("objc2", "0.6.5"),
            ("objc2-app-kit", "0.3.2"),
            ("objc2-core-foundation", "0.3.2"),
            ("objc2-encode", "4.1.0"),
            ("objc2-exception-helper", "0.1.1"),
            ("objc2-foundation", "0.3.2"),
            ("objc2-web-kit", "0.3.2"),
        } and not files:
            # Workspace crates from github.com/madsmtm/objc2 omit the workspace license file.
            files = [Path(__file__).parent / "licenses/objc2-MIT.txt"]
        if not files or not pkg["license"]:
            raise ValueError(f"Review third-party notices for {name} {version}")
        texts.append(f"\n{'=' * 72}\n{name} {version}  ({pkg['license']})")
        for path in files:
            texts.append(f"\n{path.name}\n{path.read_text(encoding='utf-8').strip()}")
    rust = Path(output("rustc", "--print", "sysroot")) / "share/doc/rust/COPYRIGHT-library.html"
    return {"THIRD-PARTY.txt": ("\n".join(texts) + "\n").encode(), "RUST-LICENSES.html": rust.read_bytes()}
