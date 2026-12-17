#!/usr/bin/env bash
# Exercise the public release in a temporary directory. Never patch the caller's clone.
set -euo pipefail
umask 077
root=$(cd "$(dirname "$0")/../.." && pwd -P)
junior=${1:?Pass a Git clone of getsentry/junior containing release 0.351.0}
group=${2:-focused}
release=6043b19bd9fe46f3ab63079470a0b214ecc270b8
case "$group" in
  focused|broad|incident) ;;
  *) echo "Choose focused, broad or incident." >&2; exit 2 ;;
esac
test "$(node -p 'process.versions.node.split(".")[0]')" = 24 || { echo "Use Node 24." >&2; exit 2; }
git -C "$junior" cat-file -e "$release^{commit}"
work=$(mktemp -d "${TMPDIR:-/tmp}/shrapnel-junior.XXXXXXXX")
work=$(cd "$work" && pwd -P)
trap 'rm -rf -- "$work"' EXIT
mkdir "$work"/{junior,home,compare}
git -C "$junior" archive "$release" | tar -x -C "$work/junior"
wasm=$("$root/shr" host-runtime)
(cd "$root" && cargo build --locked --quiet --target-dir target)
kit=$root/integrations/junior
cd "$work/junior"
pnpm install --filter '@sentry/junior...' --ignore-scripts --frozen-lockfile
pnpm --filter '@sentry/junior^...' run build
pkg=$work/junior/packages/junior
core=$pkg/src/core/turn
cases=$pkg/tests/integration/parity
mkdir "$cases/shrapnel"
cp "$kit"/{check-plugin.mjs,check-plugin.d.mts,github-check.mjs,host.mjs,host.d.mts} "$cases/shrapnel/"
cp "$kit/core/check.test.ts" "$cases/shrapnel-check.test.ts"
function test_junior() (
  cd "$pkg"
  env -i HOME="$work/home" PATH="$PATH" TMPDIR="$work" CI=1 NO_COLOR=1 \
    SHRAPNEL_BIN="$root/target/debug/shrapnel" SHRAPNEL_WASM="$wasm" SHRAPNEL_SOURCE="$root/apps/junior-check.shr" \
    SHRAPNEL_INCIDENT="$work/incident" SHRAPNEL_CASE_DIGEST="${pin:-}" \
    node_modules/.bin/vitest run --maxWorkers=1 --reporter=verbose "$@"
)

# Run the checkout tool on the unmodified core. Only the isolated test
# directory gets the plugin, the SDK adapter and the simulated event.
if [ "$group" = incident ]; then
  mkdir "$cases/shrapnel/sentry"
  cp "$kit"/incident.{mjs,d.mts} "$cases/shrapnel/"
  cp "$root"/integrations/sentry/index.{mjs,d.mts} "$cases/shrapnel/sentry/"
  ln -s "$root/integrations/sentry/node_modules" "$cases/shrapnel/sentry/node_modules"
  cp "$kit/core/incident.test.ts" "$cases/shrapnel-incident.test.ts"
  SHRAPNEL_BIN="$root/target/debug/shrapnel" SHRAPNEL_WASM="$wasm" \
    "$root/junior" incident --out "$work/incident" --json > "$work/result.json"
  pin=$(node -p 'require(process.argv[1]).caseDigest' "$work/result.json")
  (cd "$pkg" && node_modules/.bin/tsc --noEmit)
  test_junior tests/integration/parity/shrapnel-incident.test.ts
  exit 0
fi

# First exercise the plugin on the unmodified core. Then replace two decisions.
test_junior tests/integration/parity/shrapnel-check.test.ts
cp "$kit/core/turn-policy.ts" "$kit"/host.{mjs,d.mts} "$root/apps/junior-turn.shr" "$core/"
cp "$wasm" "$core/shrapnel.wasm"
sed -n '/^function collectPendingToolCalls(/,/^}/p' "$core/step.ts" |
  sed '1s/^function/export function/' > "$work/compare/reference.ts"
cp "$kit/core/compare.mjs" "$core"/{turn-policy.ts,host.mjs,junior-turn.shr,shrapnel.wasm} "$work/compare/"
ln -s "$pkg/node_modules" "$work/compare/node_modules"
node "$work/compare/compare.mjs"
git apply --check "$kit/core/step.patch"
git apply "$kit/core/step.patch"
(cd "$pkg" && node_modules/.bin/tsc --noEmit)

selected=(tests/component/core/turn/step{,-refusal}.test.ts)
if [ "$group" = broad ]; then
  selected+=(tests/integration/parity/)
else
  selected+=(tests/integration/parity/{turn-recovery,tool-replay,tool-replays,worker-lost,guardian-decisions,action-confirmation,stop-resume,tool-execution-started,delivery-mid-turn,shrapnel-check}.test.ts)
fi
test_junior "${selected[@]}" -t '^(?:(?!(?:on|from) main\b|a main install\b).)*(?:\bcore\b|runStep)'
