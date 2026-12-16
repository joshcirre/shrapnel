#!/bin/sh
# Stage the published screens in isolation from the Fire Drill Worker.
set -eu
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
mkdir -p target
stage=$(mktemp -d target/landing.XXXXXXXX)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/example" "$stage/assets" "$stage/portable"

if [ -z "${SHR_BIN:-}" ]; then
  cargo build --locked --quiet
  SHR_BIN="$PWD/target/debug/shrapnel"
fi
if [ -z "${SHR_PLAYBACK_WASM:-}" ]; then
  if ! rustup target list --installed | grep -qx wasm32-unknown-unknown; then
    rustup target add wasm32-unknown-unknown
  fi
  # Avoid local path names in the public Wasm, even under directories with spaces.
  sep=$(printf '\037')
  flags=${CARGO_ENCODED_RUSTFLAGS:-$(printf '%s' "${RUSTFLAGS:-}" | tr ' ' '\037')}
  flags="${flags:+$flags$sep}--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo${sep}--remap-path-prefix=$PWD=/shrapnel"
  CARGO_ENCODED_RUSTFLAGS="$flags" cargo build --quiet --locked --profile web --lib \
    --no-default-features --features playback --target wasm32-unknown-unknown --target-dir target/site-runtime
  SHR_PLAYBACK_WASM=target/site-runtime/wasm32-unknown-unknown/web/shrapnel.wasm
fi
cp "$SHR_PLAYBACK_WASM" "$stage/assets/playback.wasm"

page() {
  screen="$1"
  out="$2"
  summary="$3"
  shift 3
  "$SHR_BIN" --app "website/$screen.shr" page --out "$stage/$out" \
    --icon /assets/mark.svg --stylesheet /assets/site.css --description "$summary" "$@"
}
page home index.html 'A programming language for AI agents. Rewind an incident, fork a saved answer and time a hundred replays on your device.' --module /assets/lab.js
page example example/index.html 'Try two decisions at the same checkout checkpoint and compare the results.'
page missing 404.html 'Page not found.'
"$SHR_BIN" --app website/incident.shr playback website/incident.run.json > /dev/null
"$SHR_BIN" --app website/notify.shr check > /dev/null
for app in home example incident notify; do
  cp "website/$app.shr" "$stage/$app.shr.txt"
done
for fixture in example.seed.json incident.seed.json incident.run.json method.txt; do
  cp "website/$fixture" "$stage/$fixture"
done
for asset in mark.svg arrow.svg code.svg shrapnel.svg preview.png geist.woff2 geist-license.txt; do
  cp "website/assets/$asset" "$stage/assets/$asset"
done
node website/assemble.mjs "$stage"
rm -rf target/landing
mv "$stage" target/landing
printf '%s\n' 'Built target/landing/'
