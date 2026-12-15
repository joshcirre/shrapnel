#!/bin/sh
# Requires the shrapnel:local Docker image and the host Rust toolchain.
set -eu
cd "$(dirname "$0")/.."
mkdir -p target
work=$(mktemp -d "$PWD/target/portable-XXXXXX")
trap 'rm -f "$work/host.sqlite" "$work/linux.sqlite" "$work/paused.sqlite" "$work/turn.json" "$work/agent.json" "$work/index.html" "$work/record.sqlite"; rmdir "$work"' EXIT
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

# The distribution also carries an app and both runtimes. No checkout,
# target tree, writable filesystem or network is needed for a language test.
docker run --rm --read-only --network=none --tmpfs /desk/apps:ro --tmpfs /desk/target:ro \
  shrapnel:local --app @embedded test | grep '5 passed, 0 failed'
docker run --rm --read-only --network=none --tmpfs /desk/apps:ro --tmpfs /desk/target:ro \
  --user "$(id -u):$(id -g)" -v "$work:/work" shrapnel:local --app @embedded \
  record "A late batch invalidates the original draft" --out /work/record.sqlite
./shr --app apps/fire-drill/live.shr compare --from "$work/record.sqlite" | grep '"matched_events": 4'
echo "The native candidate matched all four decisions recorded in Linux."

# A browser-compatible checkpoint needs no database. Give an isolated native
# agent only the original choice and compare the resulting run on the host.
checkout=apps/fire-drill/checkout.shr
./shr --app "$checkout" play 2 --save "$work/turn.json" >/dev/null
docker_player() {
  docker run --rm --network=none --read-only --user "$(id -u):$(id -g)" \
    -v "$work:/work" shrapnel:local --app "$checkout" "$@"
}
docker_player play --agent --from /work/turn.json 2 2 --save /work/agent.json >/dev/null
./shr --app "$checkout" play --from "$work/agent.json" | grep '"Payment requests": 1'
./shr --app "$checkout" play --from "$work/agent.json" | grep '"Duplicate charges": 0'
echo "Linux finished the payment review. The original host reconstructed its ledger."

# The image carries the portable interpreter too. No compiler or network is needed.
docker_player pack --title "Fire Drill" --with apps/fire-drill/handoff.shr \
  --with apps/fire-drill/impact.shr --out /work/index.html
PLAYER="$work/index.html" node --test tests/player.mjs

# A second copy is served by the networked, keyed room adapter on loopback.
node --test tests/container.mjs
