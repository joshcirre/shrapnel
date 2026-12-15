#!/bin/sh
# Requires the shrapnel:local Docker image and the host Rust toolchain.
set -eu
cd "$(dirname "$0")/.."
mkdir -p target
work=$(mktemp -d "$PWD/target/portable-XXXXXX")
trap 'rm -f "$work/host.sqlite" "$work/linux.sqlite"; rmdir "$work"' EXIT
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
