#!/bin/sh
# With --build, stage exactly HEAD. Never include untracked files or local Cargo overrides.
set -eu
cd "$(dirname "$0")/.."
if [ "${1-}" != --build ]; then
    exec python3 -B release/kit.py package "$@"
fi
case "${2-}" in
    macos-arm64) [ "$(uname -s)-$(uname -m)" = Darwin-arm64 ] || { echo 'Use an Apple Silicon Mac.' >&2; exit 1; } ;;
    linux-arm64) platform=linux/arm64 ;;
    linux-x86_64) platform=linux/amd64 ;;
    *) echo 'Usage: release/package.sh --build macos-arm64|linux-arm64|linux-x86_64' >&2; exit 2 ;;
esac
[ "$#" -eq 2 ] || { echo 'Pass exactly one build target.' >&2; exit 2; }
commit=$(git rev-parse --verify HEAD)
[ "${SHRAPNEL_REVISION:-$commit}" = "$commit" ] || { echo 'HEAD does not match SHRAPNEL_REVISION.' >&2; exit 1; }
export SHRAPNEL_REVISION="$commit"
out="$PWD/target/packages"
mkdir -p "$out"
stage=$(mktemp -d "$PWD/target/build.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
git archive --format=tar --output="$stage/source.tar" "$commit"
printf 'Building %s from %s (committed files only)\n' "$2" "$commit"
if [ "$2" = macos-arm64 ]; then
    mkdir "$stage/src"
    tar -xf "$stage/source.tar" -C "$stage/src"
    (
        cd "$stage/src"
        unset SHRAPNEL_EMBED SHRAPNEL_DIST_BIN RUSTFLAGS CARGO_ENCODED_RUSTFLAGS CARGO_TARGET_DIR CARGO_BUILD_TARGET
        cargo test --locked
        ./shr dist
        ./release/package.sh --out "$out"
    )
else
    # The Bookworm toolchain sets a consistent glibc baseline across hosted runners.
    # Do not emulate the compiler/linker on Apple Silicon. Build with native tools
    # and run the resulting x86-64 tests using Docker's platform emulation.
    builder=$platform
    case "$platform/$(docker info --format '{{.Architecture}}')" in
        linux/amd64/aarch64|linux/amd64/arm64) builder=linux/arm64 ;;
    esac
    docker run --rm -i --platform "$builder" -e SHRAPNEL_REVISION -e OUTPUT_PLATFORM="$platform" -v "$out:/out" -w /src \
        rust:1.100.0-bookworm@sha256:75d26c23c24cc6ea1cdabf0714a6bff8fd7bf3248716043fd7ae86dac7f41b94 \
        sh -ec '
            tar -xf -
            if [ "$OUTPUT_PLATFORM" = linux/amd64 ] && [ "$(uname -m)" = aarch64 ]; then
                # Tests spawn the CLI with an empty environment. Install the guest
                # loader at its standard path in this disposable container.
                dpkg --add-architecture amd64
                apt-get update -qq
                DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
                    gcc-x86-64-linux-gnu libc6-dev-amd64-cross libc6:amd64 libgcc-s1:amd64
                export CARGO_BUILD_TARGET=x86_64-unknown-linux-gnu
                export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc
                rustup target add "$CARGO_BUILD_TARGET"
                printf "int main(void) { return 0; }\n" | x86_64-linux-gnu-gcc -x c - -o /tmp/probe
                /tmp/probe || { echo "Enable x86-64 emulation in Docker, or build on an x86-64 runner." >&2; exit 1; }
            fi
            cargo test --locked
            ./shr dist
            ./release/package.sh --binary "target${CARGO_BUILD_TARGET:+/$CARGO_BUILD_TARGET}/dist/shrapnel" --out /out
        ' < "$stage/source.tar"
fi
