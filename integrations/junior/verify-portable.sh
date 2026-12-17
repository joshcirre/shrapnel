#!/bin/sh
# Reuse a public check in three runtimes. Only the native host has a checkout.
set -eu
umask 077
cd "$(dirname "$0")/../.."
image=${SHRAPNEL_IMAGE:-shrapnel:local}
engine=${WORKERD_BIN:-workerd}
"$engine" --version
docker image inspect "$image" >/dev/null
mkdir -p target
work=$(mktemp -d "$PWD/target/check-portable.XXXXXXXX")
trap 'rm -rf "$work"' EXIT

# The CLI pins the original digest and the version of the investigation.
./junior check --demo --try CompareParent --save "$work/native.shrun" >/dev/null
mkdir "$work/copy"
cp examples/junior-check/review.shrun "$work/copy/original.shrun"
run_isolated_check() {
  docker run --rm --pull=never --network=none --read-only --user "$(id -u):$(id -g)" \
    --tmpfs /desk/apps:ro -v "$work/copy:/copy" "$image" "$@"
}
run_isolated_check recover /copy/original.shrun --through 2 --out /copy/check.sqlite \
  --expect-digest 2c545a36d027ca8dea5f531c514742ef7c80025a782d800ace5da315e1e792c9 >/dev/null
run_isolated_check --app /copy/check.sqlite save-run 1 --out /copy/reads.shrun >/dev/null
run_isolated_check --app /copy/check.sqlite resume 1 --step 3 '{"experiment":"CompareParent"}' >/dev/null
run_isolated_check --app /copy/check.sqlite save-run 1 --out /copy/linux.shrun >/dev/null
cmp examples/junior-check/review.shrun "$work/copy/original.shrun"
cmp "$work/native.shrun" "$work/copy/linux.shrun"
echo "Native and offline Linux saved identical CompareParent reviews. The original is unchanged."

# Start the Worker at the decision point saved by Linux. No host imports.
cp "$(./frag host-runtime)" "$work/shrapnel.wasm"
cp integrations/junior/host.mjs integrations/junior/portable.worker.mjs "$work/"
cat >"$work/proof.capnp" <<'CONFIG'
using Workerd = import "/workerd/workerd.capnp";
const config :Workerd.Config = (
  services = [(name = "junior", worker = (
    compatibilityDate = "2026-01-01",
    modules = [
      (name = "portable.worker.mjs", esModule = embed "portable.worker.mjs"),
      (name = "host.mjs", esModule = embed "host.mjs"),
      (name = "shrapnel.wasm", wasm = embed "shrapnel.wasm"),
      (name = "reads.shrun", text = embed "copy/reads.shrun"),
      (name = "expected.shrun", text = embed "native.shrun")
    ]
  ))]
);
CONFIG
"$engine" test "$work/proof.capnp"
