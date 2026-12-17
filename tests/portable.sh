#!/bin/sh
# Requires a Shrapnel Docker image and the host Rust toolchain.
set -eu
image=${SHRAPNEL_IMAGE:-shrapnel:local}
cd "$(dirname "$0")/.."
mkdir -p target
work=$(mktemp -d "$PWD/target/portable-XXXXXX")
trap 'rm -rf "$work"' EXIT
./frag --db "$work/host.sqlite" fork night
./frag --app "$work/host.sqlite" agent night handoff '{"id":42,"next":"Maya"}' >/dev/null
cp "$work/host.sqlite" "$work/linux.sqlite"
# Hide bundled examples and disable the network. The file carries the program.
docker run --rm --network=none --read-only --user "$(id -u):$(id -g)" \
  --tmpfs /desk/apps:ro -v "$work:/work" "$image" \
  --app /work/linux.sqlite apply night 3
./frag --app "$work/linux.sqlite" checkpoint | grep '"checkpoint": 4'
./frag --app "$work/host.sqlite" checkpoint | grep '"checkpoint": 1'
echo "Linux applied the proposal in its own copy. The original is unchanged."

# Move a paused journal to the Linux process with both source files hidden.
./frag --app apps/dispatch.shr --db "$work/paused.sqlite" call route '{"id":42}' >/dev/null
./frag --app "$work/paused.sqlite" resume 1 --step 1 \
    '{"team":"Payments","evidence":["Authorization retry"]}' >/dev/null
docker run --rm --network=none --read-only --user "$(id -u):$(id -g)" \
  --tmpfs /desk/apps:ro -v "$work:/work" "$image" \
  --app /work/paused.sqlite resume 1 --step 2 true | grep '"status": "completed"'
./frag --app "$work/paused.sqlite" replay 1 | grep '"verified": true'
echo "Resumed in Linux and verified the completed journal on the original host."

# The model protocol is portable too. Stop after one lookup, answer the
# other two steps in a network-disabled container and review back on host.
./frag --app apps/junior.shr --db "$work/junior.sqlite" call investigate \
  '{"id":42,"question":"Which step was slow?"}' >/dev/null
./frag --app "$work/junior.sqlite" drive 1 --limit 1 <<'FIRST' > /dev/null
{"id":1,"step":1,"value":{"intent":"Question","source":"Trace"}}
FIRST
docker run --rm -i --network=none --read-only --user "$(id -u):$(id -g)" \
  --tmpfs /desk/apps:ro -v "$work:/work" "$image" --app /work/junior.sqlite drive 1 <<'REST' > "$work/requests.jsonl"
{"id":1,"step":2,"value":{"needs_deployment":false,"needs_ownership":false,"needs_timing":false}}
{"id":1,"step":3,"value":{"answerable":true,"metric":"refresh latency","baseline":"SuccessfulRequests"}}
REST
grep '"reason":"approval"' "$work/requests.jsonl"
./frag --app "$work/junior.sqlite" resume 1 --step 4 true | grep '"preview": true'
./frag --app "$work/junior.sqlite" replay 1 | grep '"reused": 4'
echo "The host verified all four recorded answers without inference."

# Compile a finite decision tree with the same sources on both hosts.
./frag --app tests/fixtures/fire-drill/handoff.shr page --out "$work/native.html"
docker run --rm --network=none --read-only --user "$(id -u):$(id -g)" \
  -v "$PWD/tests/fixtures/fire-drill:/source:ro" -v "$work:/work" "$image" \
  --app /source/handoff.shr page --out /work/linux.html
cmp "$work/native.html" "$work/linux.html"
echo "Native and Linux decision trees are byte-identical."

# Replay both a matching answer and a different one without a writable disk.
for color in Mint Cobalt; do
  answer=$(printf '{"color":"%s"}' "$color")
  ./frag --app examples/browser/picker.shr playback examples/browser/picker.run.json \
    --through 0 --answer "$answer" > "$work/native.json"
  docker run --rm --network=none --read-only -v "$PWD/examples/browser:/source:ro" "$image" \
    --app /source/picker.shr playback /source/picker.run.json \
    --through 0 --answer "$answer" > "$work/linux.json"
  cmp "$work/native.json" "$work/linux.json"
done
echo "Both swatches replayed identically in network-disabled Linux."

# Exercise all three browser runtimes with local fixtures. Mount only the
# required inputs and reuse the same Wasm to isolate packaging differences.
set -- --app tests/fixtures/recovery.shr site \
  --checkpoint examples/on-call/review.shrun --checks examples/on-call \
  --lab examples/browser/palette.shr \
  --practice /try/=examples/frag/outbox.shr \
  --practice-recordings /try/=tests/fixtures/outbox.recordings.json \
  --project /cases/=tests/fixtures/fire-drill/checkout.shr \
  --project /cases/=tests/fixtures/fire-drill/handoff.shr \
  --project /cases/=tests/fixtures/fire-drill/impact.shr \
  --project /inbox/=src/templates/inbox.shr
./frag "$@" --out "$work/host-site" >/dev/null
cp target/wasm32-unknown-unknown/web/shrapnel.wasm "$work/player.wasm"
cp target/room-runtime/wasm32-unknown-unknown/web/shrapnel.wasm "$work/session.wasm"
docker run --rm --network=none --read-only --user "$(id -u):$(id -g)" \
  -v "$PWD/tests/fixtures:/desk/tests/fixtures:ro" -v "$PWD/src/templates:/desk/src/templates:ro" \
  -v "$PWD/examples/browser:/desk/examples/browser:ro" -v "$PWD/examples/frag:/desk/examples/frag:ro" \
  -v "$PWD/examples/on-call:/desk/examples/on-call:ro" -v "$work:/work" "$image" \
  "$@" --out /work/container-site --session-wasm /work/session.wasm \
  --wasm /work/host-site/assets/playback.wasm --player-wasm /work/player.wasm >/dev/null
diff -qr "$work/host-site" "$work/container-site"
echo "Linux and the native CLI emitted identical browser bundles."

# This directory starts with just the damaged, public checkpoint. No source
# checkout, original journal, model or network is mounted in the new machine.
mkdir "$work/recovery"
cp "$work/host-site/example.shrun" "$work/recovery/lost.shrun"
recover_in_linux() {
  docker run --rm --network=none --read-only --user "$(id -u):$(id -g)" \
    --tmpfs /desk/apps:ro -v "$work/recovery:/copy" "$image" "$@"
}
recover_in_linux recover /copy/lost.shrun --out /copy/repair.sqlite \
  --expect-digest b41a222e39f35241f4f0341d7668a60d23ff129e705a39f05783b9cb62082ca2 \
  | grep '"reused": 2'
recover_in_linux --app /copy/repair.sqlite export-files --out /copy/before
recover_in_linux --app /copy/repair.sqlite resume 1 --step 3 true | grep '"status": "completed"'
recover_in_linux --app /copy/repair.sqlite export-files --out /copy/after
recover_in_linux --app /copy/repair.sqlite save-run 1 --through 2 --out /copy/rebuilt.shrun
./frag recover examples/on-call/review.shrun --out "$work/legacy.sqlite" >/dev/null
./frag --app "$work/legacy.sqlite" save-run 1 --out "$work/upgraded.shrun" >/dev/null
cmp "$work/upgraded.shrun" "$work/recovery/rebuilt.shrun"
cmp examples/on-call/alerts.mjs "$work/recovery/before/alerts.mjs"
cmp examples/on-call/expected/alerts.mjs "$work/recovery/after/alerts.mjs"
for name in before after; do
  cmp examples/on-call/check.mjs "$work/recovery/$name/check.mjs"
done
./frag --app "$work/recovery/repair.sqlite" replay 1 | grep '"verified": true'
echo "Linux recovered Junior before approval. The saved review and both exports match byte for byte."

# Start an indented fuse here, then hand Linux just the damaged checkpoint.
# Pin the original digest before dropping a shard and reordering the rest.
./frag --app examples/frag/dispatch.shr --db "$work/layout.sqlite" call assign '{"id":1}' >/dev/null
./frag --app "$work/layout.sqlite" resume 1 --step 1 '{"name":"Maya"}' >/dev/null
./frag --app "$work/layout.sqlite" save-run 1 --out "$work/layout.shrun" >/dev/null
pin=$(node - "$work/layout.shrun" "$work/recovery/layout.shrun" <<'JS'
const fs = require('node:fs');
const run = JSON.parse(fs.readFileSync(process.argv[2]));
console.log(run.digest);
run.blocks.shift();
run.blocks.reverse();
fs.writeFileSync(process.argv[3], JSON.stringify(run));
JS
)
recover_in_linux recover /copy/layout.shrun --expect-digest "$pin" --json >"$work/layout.json"
node - "$work/layout.shrun" "$work/layout.json" <<'JS'
const fs = require('node:fs');
const assert = require('node:assert/strict');
const original = JSON.parse(fs.readFileSync(process.argv[2]));
const report = JSON.parse(fs.readFileSync(process.argv[3]));
assert.ok(report.runtime.requires.includes('layout/v1'));
assert.equal(report.verified, true);
assert.equal(report.repaired_block, original.blocks[0].index);
assert.equal(report.reused, 1);
assert.equal(report.committed, false);
assert.equal(report.wait.effect, 'Review.approve');
assert.deepEqual(report.wait.args, {name:'Maya'});
JS
echo "Linux repaired the indented Dispatch run and stopped at Maya's approval request."

# A plain container also builds from its embedded Wasm as the default unprivileged user.
docker run --rm --network=none -v "$PWD/examples/browser:/source:ro" "$image" \
  --app /source/editor.shr site | grep '"workspace": "Playground"'

# The distribution also carries an app and all three runtimes. No checkout,
# target tree, writable filesystem or network is needed for a language test.
docker run --rm --read-only --network=none --tmpfs /desk/apps:ro --tmpfs /desk/target:ro \
  "$image" --app @embedded test | grep '5 passed, 0 failed'
docker run --rm --read-only --network=none --tmpfs /desk/apps:ro --tmpfs /desk/target:ro \
  --user "$(id -u):$(id -g)" -v "$work:/work" "$image" --app @embedded \
  record "A late batch invalidates the original draft" --out /work/record.sqlite
./frag --app tests/fixtures/fire-drill/live.shr compare --from "$work/record.sqlite" | grep '"matched_events": 4'
echo "The native candidate matched all four decisions recorded in Linux."

# A browser-compatible checkpoint needs no database. Give an isolated native
# agent only the original choice and compare the resulting run on the host.
checkout=tests/fixtures/fire-drill/checkout.shr
./frag --app "$checkout" play 2 --save "$work/turn.json" >/dev/null
docker_player() {
  docker run --rm --network=none --read-only --user "$(id -u):$(id -g)" \
    -v "$PWD/tests/fixtures:/desk/tests/fixtures:ro" -v "$work:/work" "$image" --app "$checkout" "$@"
}
docker_player play --agent --from /work/turn.json 2 2 --save /work/agent.json >/dev/null
./frag --app "$checkout" play --from "$work/agent.json" | grep '"Payment requests": 1'
./frag --app "$checkout" play --from "$work/agent.json" | grep '"Duplicate charges": 0'
echo "Linux finished the payment review. The original host reconstructed its ledger."

# The image carries the portable interpreter too. No compiler or network is needed.
docker_player pack --title "Fire Drill" --with tests/fixtures/fire-drill/handoff.shr \
  --with tests/fixtures/fire-drill/impact.shr --out /work/index.html
PLAYER="$work/index.html" node --test tests/player.mjs

# A second copy is served by the networked, keyed room adapter on loopback.
node --test tests/container.mjs
