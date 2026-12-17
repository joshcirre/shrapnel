#!/bin/sh
# Build the normal Dockerfile first, or supply a native Linux CLI and a
# Debian base. The isolated comparison gets three files and trusted digests.
set -eu
umask 077
cd "$(dirname "$0")/.."
engine=${WORKERD_BIN:-workerd}
"$engine" --version
mkdir -p target
work=$(mktemp -d "$PWD/target/incident-portable.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
export SHRAPNEL_WASM=${SHRAPNEL_WASM:-$(./frag host-runtime)}
cli=${SHRAPNEL_BIN:-./frag}
./junior incident --json --out "$work/case" >"$work/result.json"
node --input-type=module - "$work/result.json" <<'NODE' >"$work/pins.json"
import {readFileSync} from 'node:fs';
const {digest,agentDigest,candidateDigest} = JSON.parse(readFileSync(process.argv[2]));
console.log(JSON.stringify({digest,agentDigest,candidateDigest}));
NODE
pin() { node -p 'require(process.argv[1])[process.argv[2]]' "$work/pins.json" "$1"; }
checkout=$(pin digest)
agent=$(pin agentDigest)
mkdir "$work/copy"
for file in checkout.shrun junior.shrun candidate.shr; do
  cp "$work/case/$file" "$work/copy/$file"
done
# Only this explicitly selected directory is mounted, read-only.
run_linux() {
  if [ -n "${SHRAPNEL_LINUX_BIN:-}" ]; then
    set -- -v "$SHRAPNEL_LINUX_BIN:/usr/local/bin/shrapnel:ro" \
      debian:bookworm-slim /usr/local/bin/shrapnel "$@"
  else
    set -- --tmpfs /desk/apps:ro "${SHRAPNEL_IMAGE:-shrapnel:local}" "$@"
  fi
  docker run --rm --pull=never --network=none --read-only --cap-drop=ALL \
    --user "$(id -u):$(id -g)" -v "$work/copy:/copy:ro" "$@"
}
"$cli" recover "$work/copy/checkout.shrun" --expect-digest "$checkout" \
  --compare "$work/copy/candidate.shr" >"$work/native.json"
run_linux recover /copy/checkout.shrun --expect-digest "$checkout" \
  --compare /copy/candidate.shr >"$work/linux.json"
cmp "$work/native.json" "$work/linux.json"
"$cli" recover "$work/copy/junior.shrun" --expect-digest "$agent" --preview >"$work/review.json"
run_linux recover /copy/junior.shrun --expect-digest "$agent" --preview >"$work/isolated.json"
cmp "$work/review.json" "$work/isolated.json"
echo 'Offline Linux reproduced the native projections and the pending Junior review.'

cp "$SHRAPNEL_WASM" "$work/shrapnel.wasm"
cp integrations/junior/host.mjs tests/incident.worker.mjs "$work/"
cat >"$work/incident.capnp" <<'CONFIG'
using Workerd = import "/workerd/workerd.capnp";
const config :Workerd.Config = (
  services = [(name = "incident", worker = (
    compatibilityDate = "2026-01-01",
    modules = [
      (name = "incident.worker.mjs", esModule = embed "incident.worker.mjs"),
      (name = "host.mjs", esModule = embed "host.mjs"),
      (name = "shrapnel.wasm", wasm = embed "shrapnel.wasm"),
      (name = "checkout.shrun", text = embed "copy/checkout.shrun"),
      (name = "junior.shrun", text = embed "copy/junior.shrun"),
      (name = "candidate.shr", text = embed "copy/candidate.shr"),
      (name = "pins.json", text = embed "pins.json"),
      (name = "native.json", text = embed "native.json")
    ]
  ))]
);
CONFIG
"$engine" test "$work/incident.capnp"
