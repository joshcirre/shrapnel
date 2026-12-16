#!/bin/sh
# Stage an unsigned preview locally. No registry, hosting or release API.
set -eu
cd "$(dirname "$0")/.."
umask 077
bin=${SHRAPNEL_DIST_BIN:-target/dist/shrapnel}
if [ ! -x "$bin" ]; then
  echo 'Build ./shr dist before packaging.' >&2
  exit 1
fi
case $(uname -s) in
  Darwin) os=macos ;;
  Linux) os=linux ;;
  *) echo 'Package this preview on macOS or Linux.' >&2; exit 1 ;;
esac
case $(uname -m) in
  arm64|aarch64) arch=arm64 ;;
  x86_64) arch=x86_64 ;;
  *) echo 'Unrecognized architecture.' >&2; exit 1 ;;
esac
version=$("$bin" --version | awk '$1=="shrapnel"{print $2}')
test -n "$version"
name="shrapnel-$version-preview-$os-$arch"
mkdir -p target/release-preview
stage=$(mktemp -d target/release-preview/build.XXXXXXXX)
trap 'rm -rf "$stage"' EXIT
mkdir "$stage/$name"
cp "$bin" "$stage/$name/shrapnel"
chmod 755 "$stage/$name/shrapnel"
cp release/TRY.md "$stage/$name/"
(
  cd "$stage/$name"
  PATH="" ./shrapnel recover --demo --out offline.sqlite >recovery.json
  grep -q '"reused": 2' recovery.json
  grep -q '"effect": "Review.approve"' recovery.json
  PATH="" ./shrapnel --app offline.sqlite replay 1 >replay.json
  grep -q '"verified": true' replay.json
  rm offline.sqlite recovery.json replay.json
)
(
  cd "$stage"
  COPYFILE_DISABLE=1 tar -czf "$name.tar.gz" "$name/shrapnel" "$name/TRY.md"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$name.tar.gz" > "$name.tar.gz.sha256"
    sha256sum -c "$name.tar.gz.sha256"
  else
    shasum -a 256 "$name.tar.gz" > "$name.tar.gz.sha256"
    shasum -a 256 -c "$name.tar.gz.sha256"
  fi
  mv "$name.tar.gz" "$name.tar.gz.sha256" ..
)
printf '%s\n' "Staged target/release-preview/$name.tar.gz"
