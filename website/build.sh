#!/bin/sh
# Stage only the public website. The root Worker belongs to Fire Drill.
set -eu
cd "$(dirname "$0")/.."
mkdir -p target
stage=$(mktemp -d target/landing.XXXXXXXX)
trap 'rm -rf "$stage"' EXIT
set -- --app website/home.shr site --out "$stage"
if [ -n "${SHR_PLAYBACK_WASM:-}" ]; then
  set -- "$@" --wasm "$SHR_PLAYBACK_WASM"
fi
"${SHR_BIN:-./shr}" "$@"
rm -rf target/landing
mv "$stage" target/landing
printf '%s\n' 'Built target/landing/'
