#!/bin/sh
set -eu
caller=$PWD
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
if [ "${1-}" = dist ]; then
  case "$#:${2-}" in
    1:) native_features=embed; native_target=target ;;
    2:--cloud) native_features=cloud; native_target=target/cloud ;;
    2:--help|2:-h) echo 'Usage: ./frag dist [--cloud]   Build the portable CLI with all three web runtimes.'; exit 0 ;;
    *) echo 'Usage: ./frag dist [--cloud]' >&2; exit 2 ;;
  esac
fi

# Only packaging commands with their default runtime need Wasm.
# A file, branch or action named "pack" is an ordinary argument.
subcommand=
skip_value=no
custom_wasm=no
projects=no
custom_player=no
practice=no
custom_session=no
for argument in "$@"; do
  if [ "$skip_value" = yes ]; then
    skip_value=no
    continue
  fi
  case "$argument" in
    --help|-h) subcommand=skip; break ;;
    --wasm) custom_wasm=yes; skip_value=yes ;;
    --wasm=*) custom_wasm=yes ;;
    --project|--project=*) projects=yes ;;
    --practice|--practice=*) practice=yes ;;
    --session-wasm|--session-wasm=*) custom_session=yes ;;
    --player-wasm|--player-wasm=*) custom_player=yes ;;
    --app|--db|--allow) skip_value=yes ;;
    -*) ;;
    *) if [ -z "$subcommand" ]; then subcommand=$argument; fi ;;
  esac
done
if [ "$custom_wasm" = yes ]; then
  if [ "$subcommand" != site ] || {
    { [ "$projects" != yes ] || [ "$custom_player" = yes ]; } &&
    { [ "$practice" != yes ] || [ "$custom_session" = yes ]; }
  }; then
    subcommand=skip
  fi
fi
if [ "${1-}" = host-runtime ] || [ "$subcommand" = pack ] || [ "$subcommand" = worker ] || [ "$subcommand" = site ] || [ "${1-}" = dist ]; then
  if ! rustup target list --installed | grep -qx 'wasm32-unknown-unknown'; then
    rustup target add wasm32-unknown-unknown
  fi
  # Keep machine paths out of the downloadable runtime, including on hosts
  # where the repository or Cargo home lives under a path containing spaces.
  separator=$(printf '\037')
  flags=${CARGO_ENCODED_RUSTFLAGS:-$(printf '%s' "${RUSTFLAGS:-}" | tr ' ' '\037')}
  flags="${flags:+$flags$separator}--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"
  flags="$flags$separator--remap-path-prefix=$PWD=/shrapnel"
  build_shrapnel_web() {
    CARGO_ENCODED_RUSTFLAGS="$flags" cargo build --quiet --locked --profile web --lib \
      --no-default-features --features "$1" --target wasm32-unknown-unknown --target-dir "$2"
  }
  if [ "${1-}" = host-runtime ]; then
    test "$#" = 1 || { echo 'Usage: ./frag host-runtime' >&2; exit 2; }
    build_shrapnel_web host target/junior-host
    echo "$PWD/target/junior-host/wasm32-unknown-unknown/web/shrapnel.wasm"
    exit 0
  elif [ "${1-}" = dist ]; then
    build_shrapnel_web '' target
    build_shrapnel_web sessions target/room-runtime
    build_shrapnel_web playback target/site-runtime
    SHRAPNEL_WEB_TARGET="$PWD/target" CARGO_ENCODED_RUSTFLAGS="$flags" \
      cargo build --locked --profile dist --target-dir "$native_target" --features "$native_features"
    # An explicit Cargo target adds its triple between target-dir and the profile.
    native_bin="$native_target${CARGO_BUILD_TARGET:+/$CARGO_BUILD_TARGET}/dist/frag"
    "$native_bin" --app @embedded test
    echo "Built $PWD/$native_bin"
    exit 0
  elif [ "$subcommand" = worker ]; then
    build_shrapnel_web sessions target/room-runtime
  elif [ "$subcommand" = site ]; then
    if [ "$custom_wasm" = no ]; then
      build_shrapnel_web playback target/site-runtime
    fi
    if [ "$projects" = yes ] && [ "$custom_player" = no ]; then
      build_shrapnel_web '' target
    fi
    if [ "$practice" = yes ] && [ "$custom_session" = no ]; then
      build_shrapnel_web sessions target/room-runtime
    fi
  else
    build_shrapnel_web '' target
  fi
fi
# Build in the trusted checkout, including when launched from another project.
if [ "$caller" = "$PWD" ]; then
  exec cargo run --locked --quiet --bin frag -- "$@"
fi
cargo build --locked --quiet --bin frag
target_dir=${CARGO_TARGET_DIR:-target}
case "$target_dir" in /*) ;; *) target_dir="$PWD/$target_dir" ;; esac
export SHRAPNEL_DEV_WEB_ROOT="$PWD"
cd "$caller"
exec "$target_dir${CARGO_BUILD_TARGET:+/$CARGO_BUILD_TARGET}/debug/frag" "$@"
