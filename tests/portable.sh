#!/bin/sh
# Requires the shrapnel:local Docker image and the host Rust toolchain.
set -eu
cd "$(dirname "$0")/.."
mkdir -p target
work=$(mktemp -d "$PWD/target/portable-XXXXXX")
trap 'rm -f "$work/host.sqlite" "$work/linux.sqlite" "$work/paused.sqlite"; rmdir "$work"' EXIT
./shr --db "$work/host.sqlite" fork night
./shr --app "$work/host.sqlite" agent night handoff '{"id":42,"next":"Maya"}' >/dev/null
cp "$work/host.sqlite" "$work/linux.sqlite"
# Hide bundled examples and disable the network. The file carries the program.
docker run --rm --network=none --read-only --user "$(id -u):$(id -g)" \
  --tmpfs /desk/apps:ro -v "$work:/work" shrapnel:local \
  --app /work/linux.sqlite apply night 3
./shr --app "$work/linux.sqlite" checkpoint | grep '"checkpoint": 4'
./shr --app "$work/host.sqlite" checkpoint | grep '"checkpoint": 1'
echo "Linux applied the proposal in its own copy. The original is unchanged."

# Move a paused journal to the Linux process with both source files hidden.
./shr --app apps/dispatch.shr --db "$work/paused.sqlite" call route '{"id":42}' >/dev/null
./shr --app "$work/paused.sqlite" resume 1 --step 1 \
    '{"team":"Payments","evidence":["Authorization retry"]}' >/dev/null
docker run --rm --network=none --read-only --user "$(id -u):$(id -g)" \
  --tmpfs /desk/apps:ro -v "$work:/work" shrapnel:local \
  --app /work/paused.sqlite resume 1 --step 2 true | grep '"status": "completed"'
./shr --app "$work/paused.sqlite" replay 1 | grep '"verified": true'
echo "Resumed in Linux and verified the completed journal on the original host."
