"""Build a private, offline alpha kit. Nothing here tags, signs or publishes."""

import argparse
import gzip
import hashlib
import io
import json
import os
import re
import subprocess
import tarfile
import tempfile
from pathlib import Path

from notices import notices

HERE = Path(__file__).resolve().parent
TARGETS = {
    "aarch64-apple-darwin": "macos-arm64",
    "aarch64-unknown-linux-gnu": "linux-arm64",
    "x86_64-unknown-linux-gnu": "linux-x86_64",
}
FILES = {"frag", "LICENSE", "TRY.md", "build.json", "THIRD-PARTY.txt", "RUST-LICENSES.html"}
FORMAT = "shrapnel.release/1"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def encode(obj):
    return (json.dumps(obj, sort_keys=True, indent=2) + "\n").encode()


def validate(info, revision):
    require(re.fullmatch("[0-9a-f]{40}", revision or ""), "Set SHRAPNEL_REVISION to the full Git SHA")
    require(info["revision"] == revision, "Wrong build commit. Rebuild with SHRAPNEL_REVISION set")
    require(re.fullmatch(r"\d+\.\d+\.\d+-alpha\.\d+", info["version"]), "Expected an alpha version")
    require(info["embedded_web"] is True, "Use ./frag dist to include the three web runtimes")
    require(info.get("cloud") is False and info.get("embedded_project") == "fire-drill",
            "Use the standard, offline Fire Drill distribution without custom code or cloud dependencies")
    require(info["target"] in TARGETS, f"Unsupported release target {info['target']}")
    return f"shrapnel-v{info['version']}-{TARGETS[info['target']]}"


def smoke(executable):
    """Exercise the copied binary outside the checkout, without any CLI helpers."""
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        binary = root / "frag"
        binary.write_bytes(executable)
        binary.chmod(0o755)
        env = {"PATH": "", "HOME": temp, "TMPDIR": temp}
        if "QEMU_LD_PREFIX" in os.environ:
            env["QEMU_LD_PREFIX"] = os.environ["QEMU_LD_PREFIX"]

        def run(*args, cwd=root):
            return subprocess.check_output([binary, *args], env=env, cwd=cwd, timeout=60)

        info = json.loads(run("version", "--json"))
        require(run("--version").startswith(b"frag "), "Missing Frag CLI")
        require(json.loads(run("boom", "--json"))["repaired_block"] == 3, "Missing shard was not repaired")
        flak = json.loads(run("test", "--flak", "--json"))
        require(flak["passed"] == 78 and flak["committed"] is False, "Flak recovery checks failed")
        doctor = json.loads(run("doctor", "--json"))
        require(doctor["ok"] and doctor["offline_replay"] and doctor["build"] == info, "doctor failed")
        demo = json.loads(run("demo", "--json", "--save", "plan.shrun"))
        require(demo["status"] == "awaiting_review" and demo["reused_reads"] == 2
                and demo["model_calls"] == demo["github_requests"] == 0, "Unexpected agent activity")
        saved = json.loads(run("recover", "plan.shrun", "--expect-digest", demo["digest"]))
        require(saved["verified"] and saved["format"] == info["writes"] and not saved["committed"],
                "Saved plan no longer opens at review")
        old = json.loads(run("recover", "--demo", "--out", "recovered.sqlite"))
        require(old["reused"] == 2 and old["wait"]["effect"] == "Review.approve", "Lost the repair review")
        require(json.loads(run("--app", "recovered.sqlite", "replay", "1"))["verified"], "Replay failed")
        run("--app", "@embedded", "test")
        run("new", "my-agent", "--template", "agent")
        run("test", cwd=root / "my-agent")
        run("new", "inbox")
        run("pack", "--out", "index.html", cwd=root / "inbox")
        require((root / "inbox/index.html").is_file(), "Offline web export missing")
        return info


def archive(folder, files):
    """Use stable metadata. Exclude the checkout, timestamps, xattrs and local paths."""
    buf = io.BytesIO()
    with gzip.GzipFile(fileobj=buf, mode="wb", filename="", mtime=0) as stream:
        with tarfile.open(fileobj=stream, mode="w", format=tarfile.USTAR_FORMAT) as tar:
            for name, data in sorted(files.items()):
                entry = tarfile.TarInfo(f"{folder}/{name}")
                entry.size = len(data)
                entry.mode = 0o755 if name == "frag" else 0o644
                tar.addfile(entry, io.BytesIO(data))
    return buf.getvalue()


def unpack(data, filename, revision):
    """Parse only known files in memory. Assembly never runs a downloaded binary."""
    folder = filename.removesuffix(".tar.gz")
    files = {}
    with tarfile.open(fileobj=io.BytesIO(data), mode="r|gz") as tar:
        for member in tar:
            name = member.name.removeprefix(folder + "/")
            require(name in FILES and name not in files and member.name == f"{folder}/{name}"
                    and member.isreg() and 0 < member.size <= 64 * 1024 * 1024
                    and member.mode == (0o755 if name == "frag" else 0o644),
                    f"Unexpected member {member.name!r} in {filename}")
            files[name] = tar.extractfile(member).read()
    require(files.keys() == FILES, f"Missing files in {filename}")
    info = json.loads(files["build.json"])
    require(validate(info, revision) == folder, f"Wrong package name {filename}")
    require(info["binary_sha256"] == sha(files["frag"]), f"Wrong binary in {filename}")
    require(info["signing"] == "none" or
            (info["target"] == "aarch64-apple-darwin" and info["signing"] == "developer-id"),
            f"Invalid signing metadata in {filename}")
    return info, files


def package(args):
    binary = args.binary.read_bytes()
    info = smoke(binary)
    folder = validate(info, args.revision)
    info["binary_sha256"] = sha(binary)
    info["signing"] = "none"
    if args.developer_id:
        require(info["target"] == "aarch64-apple-darwin", "Developer ID requires a Mac build")
        subprocess.run([HERE / "sign-macos.sh", "verify", args.binary], check=True)
        require(args.binary.read_bytes() == binary, "Binary changed during validation")
        info["signing"] = "developer-id"
    files = {
        "frag": binary,
        "build.json": encode(info),
        "TRY.md": (HERE / "TRY.md").read_bytes(),
        "LICENSE": (HERE.parent / "LICENSE").read_bytes(),
        **notices(info["target"]),
    }
    data = archive(folder, files)
    dest = args.out / f"{folder}.tar.gz"
    require(unpack(data, dest.name, args.revision) == (info, files), "Archive round trip failed")
    dest.parent.mkdir(parents=True, exist_ok=True)
    with dest.open("xb") as output:
        output.write(data)
    print(f"{sha(data)}  {dest}")


def kit_files(inputs, revision):
    manifest = {"format": FORMAT, "revision": revision, "packages": {}}
    assets = {}
    common = None
    tokens = {}
    for path in sorted(inputs.glob("*.tar.gz")):
        require(path.is_file() and not path.is_symlink(), f"Expected regular file {path}")
        data = path.read_bytes()
        info, files = unpack(data, path.name, revision)
        platform = TARGETS[info["target"]]
        require(platform not in manifest["packages"], f"Duplicate platform {platform}")
        shared = {key: info[key] for key in ("version", "reads", "writes", "features", "interpreter_abi",
                                            "cloud", "embedded_project", "embedded_web")}
        if common is None:
            common = shared
            manifest.update(shared)
        require(shared == common, "Versions or checkpoint capabilities disagree")
        for document in (HERE / "TRY.md", HERE.parent / "LICENSE"):
            require(files[document.name] == document.read_bytes(), f"Wrong {document.name} in {path}")
            assets[document.name] = files[document.name]
        digest = sha(data)
        tokens[platform] = digest
        manifest["packages"][platform] = {
            "file": path.name, "bytes": len(data), "sha256": digest, "target": info["target"],
            "binary_sha256": info["binary_sha256"], "signing": info["signing"],
        }
        assets[path.name] = data
    missing = set(TARGETS.values()) - set(manifest["packages"])
    require(not missing, f"Missing native packages: {', '.join(sorted(missing))}")
    tokens.update(version=manifest["version"], revision=revision)
    # GitHub release assets occupy a single directory. Keep the download
    # identical to the verified local kit, including the checksum paths.
    for dest in ("install.sh", "shrapnel.rb", "get.sh"):
        text = (HERE / f"{dest}.in").read_text()
        if dest == "get.sh":
            text = text.replace("@installer@", assets["install.sh"].decode().rstrip())
        for token, value in tokens.items():
            text = text.replace(f"@{token}@", value)
        require(not re.search(r"@[\w-]+@", text), f"Unresolved placeholder in {dest}")
        assets[dest] = text.encode()
    assets["manifest.json"] = encode(manifest)
    assets["SHA256SUMS"] = "".join(f"{sha(d)}  {n}\n" for n, d in sorted(assets.items())).encode()
    return assets


def assemble(args):
    files = kit_files(args.input, args.revision)
    require(not args.out.exists(), f"{args.out} already exists. Use a new output directory")
    args.out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=args.out.parent) as tmp:
        stage = Path(tmp) / "kit"
        for name, data in files.items():
            path = stage / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
            path.chmod(0o755 if name.endswith(".sh") else 0o644)
        stage.rename(args.out)
    print(f"Staged {args.out} at {args.revision}")


def verify(args):
    files = kit_files(args.input, args.revision)
    for name, data in files.items():
        path = args.input / name
        require(not path.is_symlink() and path.read_bytes() == data, f"Wrong contents for {name}")
    print(f"Verified {len(files)} files at {args.revision}")
    return files


def image(args):
    assets = verify(args)
    manifest = json.loads(assets["manifest.json"])
    entry = manifest["packages"][args.platform]
    target = {"linux-arm64": "linux/arm64", "linux-x86_64": "linux/amd64"}[args.platform]
    name = entry["file"]
    _, files = unpack(assets[name], name, args.revision)
    tag = f"shrapnel:{manifest['version']}-{args.platform}"
    # No Docker context from the user's checkout or home. Never publish or replace a tag.
    probe = subprocess.check_output(["docker", "image", "ls", "--quiet", tag])
    require(not probe.strip(), f"{tag} exists. Test it or choose a new release version")
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        (root / "package").mkdir()
        for filename, data in files.items():
            dest = root / "package" / filename
            dest.write_bytes(data)
            dest.chmod(0o755 if filename == "frag" else 0o644)
        (root / "Dockerfile").write_bytes((HERE / "Containerfile").read_bytes())
        subprocess.run(["docker", "buildx", "build", "--load", "--platform", target, "--network=none", "--tag", tag,
                        "--build-arg", f"REVISION={args.revision}",
                        "--build-arg", f"VERSION={manifest['version']}", tmp], check=True)
    run = ["docker", "run", "--platform", target, "--rm", "--read-only", "--pull=never",
           "--network=none", "--cap-drop=ALL", tag]
    info = json.loads(subprocess.check_output([*run, "version", "--json"]))
    require(info["revision"] == args.revision and info["target"] == entry["target"], "Wrong CLI in image")
    subprocess.run(run, check=True)
    print(f"Staged local image {tag}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(required=True)
    for action in (package, assemble, verify, image):
        sub = commands.add_parser(action.__name__)
        sub.set_defaults(run=action)
        sub.add_argument("--revision", default=os.environ.get("SHRAPNEL_REVISION"))
        if action == package:
            sub.add_argument("--binary", type=Path, default=os.environ.get("SHRAPNEL_DIST_BIN", "target/dist/frag"))
            sub.add_argument("--developer-id", action="store_true", help="Require an existing verified Developer ID signature")
            sub.add_argument("--out", type=Path, default="target/packages")
        else:
            sub.add_argument("input", type=Path)
            if action == assemble:
                sub.add_argument("--out", type=Path, required=True)
            if action == image:
                sub.add_argument("--platform", choices=["linux-arm64", "linux-x86_64"], required=True)
    args = parser.parse_args()
    args.run(args)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, OSError, subprocess.SubprocessError, tarfile.TarError) as exc:
        raise SystemExit(f"shrapnel release: {exc}") from exc
