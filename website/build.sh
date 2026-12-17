#!/bin/sh
# Stage only the public website. The root Worker belongs to Fire Drill.
set -eu
cd "$(dirname "$0")/.."
mkdir -p target
stage=$(mktemp -d target/landing.XXXXXXXX)
trap 'rm -rf "$stage"' EXIT
set -- --app website/home.shr site --out "$stage" \
  --checkpoint examples/on-call/review.shrun \
  --checks examples/on-call \
  --lab website/lab.shr \
  --practice /compare/try/=website/shipping.shr \
  --practice-recordings /compare/try/=website/shipping.recordings.json \
  --project /demos/fire-drill/=apps/fire-drill/checkout.shr \
  --project /demos/fire-drill/=apps/fire-drill/handoff.shr \
  --project /demos/fire-drill/=apps/fire-drill/impact.shr \
  --project /demos/box-office/=apps/box-office.shr \
  --project /demos/triage/=apps/triage.shr \
  --project /demos/rollout/=apps/rollout.shr
if [ -n "${SHR_PLAYBACK_WASM:-}" ]; then
  set -- "$@" --wasm "$SHR_PLAYBACK_WASM"
fi
if [ -n "${SHR_PLAYER_WASM:-}" ]; then
  set -- "$@" --player-wasm "$SHR_PLAYER_WASM"
fi
if [ -n "${SHR_SESSION_WASM:-}" ]; then
  set -- "$@" --session-wasm "$SHR_SESSION_WASM"
fi
"${SHR_BIN:-./frag}" "$@"
rm -rf target/landing
mv "$stage" target/landing
printf '%s\n' 'Built target/landing/'
