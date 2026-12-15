#!/bin/sh
# Stage only the public screens and the explicit asset list. This directory
# is separate from the Fire Drill player and its Workers configuration.
set -eu
cd "$(dirname "$0")/.."
mkdir -p target
stage=$(mktemp -d target/landing.XXXXXXXX)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/example" "$stage/assets"
page() {
  "${SHR_BIN:-./shr}" --app "website/$1.shr" page --out "$stage/$2" \
    --icon /assets/mark.svg --stylesheet /assets/site.css --description "$3"
}
page home index.html 'Shrapnel is a programming language for agents and apps. Replay a run, branch from a checkpoint, and see what changes.'
page example example/index.html 'Try two decisions at the same checkout checkpoint and compare the results.'
page missing 404.html 'Page not found.'
cp website/home.shr "$stage/home.shr.txt"
cp website/example.shr "$stage/example.shr.txt"
cp website/example.seed.json "$stage/example.seed.json"
for asset in site.css mark.svg arrow.svg code.svg shrapnel.svg geist.woff2 geist-license.txt; do
  cp "website/assets/$asset" "$stage/assets/$asset"
done

# Only the compiler's shared, constant base styles may be inline.
base=$(sed -n 's/.*<style>\(.*\)<\/style>.*/\1/p' "$stage/index.html")
test -n "$base"
digest=$(printf '%s' "$base" | openssl dgst -sha256 -binary | openssl base64 -A)
cat > "$stage/_headers" <<HEADERS
/*
  Content-Security-Policy: default-src 'none'; img-src 'self'; font-src 'self'; style-src 'self' 'sha256-$digest'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'
  X-Content-Type-Options: nosniff
  Referrer-Policy: no-referrer
  Permissions-Policy: camera=(), microphone=(), geolocation=()
  X-Frame-Options: DENY
  Cache-Control: public, max-age=0, must-revalidate
HEADERS
rm -rf target/landing
mv "$stage" target/landing
printf '%s\n' 'Built target/landing/'
