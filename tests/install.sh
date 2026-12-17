#!/bin/sh
# Run against a complete local kit on each native target. Uses no credentials or network.
set -eu
kit=$(cd "${1:?Pass the staged kit directory}" && pwd)
sandbox=$(mktemp -d "${TMPDIR:-/tmp}/shrapnel-install.XXXXXXXX")
trap 'rm -rf "$sandbox"' EXIT
unset ZDOTDIR FRAG_NO_MODIFY_PATH
export HOME="$sandbox/home" SHELL=/bin/sh
mkdir -p "$HOME"
cd "$sandbox"
prefix="$HOME/with spaces"
bin="$prefix/bin/shrapnel"
frag="$prefix/bin/frag"
install_cli() { sh "$kit/install.sh" --prefix "$prefix" "$@" > output; }
reject_install() {
    if "$@" > output 2>error; then echo "Unexpected success: $*" >&2; exit 1; fi
    test -s error
}
digest_file() {
    if command -v sha256sum >/dev/null 2>&1; then sha256sum < "$1"; else shasum -a 256 < "$1"; fi
}
case "$(uname -s)-$(uname -m)" in
    Darwin-arm64) platform=macos-arm64 ;;
    Linux-aarch64|Linux-arm64) platform=linux-arm64 ;;
    Linux-x86_64) platform=linux-x86_64 ;;
    *) exit 2 ;;
esac
set -- "$kit"/shrapnel-v*-"$platform".tar.gz
test "$#" -eq 1 && test -f "$1"
archive=$1
name=${archive##*/}
version=${name#shrapnel-v}
version=${version%-"$platform".tar.gz}
sh -n "$kit/install.sh"
sh -n "$kit/get.sh"
reject_install install_cli --version 0.0.0-alpha.0
reject_install install_cli --prefix relative
reject_install install_cli --use ../../something
reject_install install_cli --from "$kit" --download
test ! -e "$prefix"

# Preserve an existing executable and a dangling symlink.
mkdir -p "$prefix/bin"
printf 'keep frag\n' > "$frag"
reject_install install_cli
test "$(cat "$frag")" = "keep frag"
rm "$frag"
ln -s shrapnel "$frag"
reject_install install_cli
test "$(readlink "$frag")" = shrapnel
rm "$frag"
printf 'keep me\n' > "$bin"
reject_install install_cli
test "$(cat "$bin")" = "keep me"
rm "$bin"
ln -s ../missing "$bin"
reject_install install_cli
test "$(readlink "$bin")" = ../missing
rm "$bin"
mkdir damaged
printf 'invalid gzip' > "damaged/$name"
reject_install install_cli --from damaged
grep -q 'SHA-256 mismatch' error
test ! -e "$bin" && test ! -L "$bin"

# Simulate the previous release and a broken successor. Only these fixtures are fake.
fixture() {
    v=$1
    folder="shrapnel-v$v-$platform"
    mkdir -p "$v/$folder"
    # $1 is evaluated by the fixture when the installer invokes it.
    # shellcheck disable=SC2016
    printf '#!/bin/sh\ncase "$1" in --version) echo "shrapnel %s (fixture)" ;; doctor) exit %s ;; *) exit 1 ;; esac\n' \
        "$v" "$2" > "$v/$folder/shrapnel"
    chmod +x "$v/$folder/shrapnel"
    for file in LICENSE TRY.md build.json THIRD-PARTY.txt RUST-LICENSES.html; do
        printf 'fixture\n' > "$v/$folder/$file"
    done
    (cd "$v" && COPYFILE_DISABLE=1 tar -czf "$folder.tar.gz" "$folder")
    original=$(digest_file "$archive")
    changed=$(digest_file "$v/$folder.tar.gz")
    sed -e "s/$version/$v/g" -e "s/${original%% *}/${changed%% *}/g" "$kit/install.sh" > "$v/install.sh"
    sh "$v/install.sh" --prefix "$prefix" > output
}
fixture 0.0.0-alpha.0 0
# An installation predating Frag has only the v1 shrapnel link.
rm "$frag" "$prefix/lib/shrapnel/.frag-link"
reject_install install_cli --rollback
# Installation ignores unrelated pins in the caller's directory.
printf '99.9.9\n' > .shrapnel-version
install_cli --from "$kit" --version "$version"
if "$bin" doctor --json > pin.json; then echo "Accepted mismatched pin" >&2; exit 1; fi
grep -q '"ok":false' pin.json
rm .shrapnel-version
install_cli
"$bin" --version | grep -F "shrapnel $version ("
"$frag" --version | grep -F "frag $version ("
"$frag" boom --json | grep -q '"repaired_block": 3'
"$frag" test --flak --json | grep -q '"passed":78'
"$bin" doctor --json | grep -q '"ok":true'
"$bin" demo --json --save example.shrun | grep -q '"status":"awaiting_review"'
"$bin" recover example.shrun | grep -q '"verified": true'
"$bin" new investigation --template agent >/dev/null
(cd investigation && "$bin" test && "$bin" doctor >/dev/null)
reject_install install_cli --from damaged
reject_install fixture 0.0.0-alpha.2 1
grep -q "Offline self-test failed" error
"$bin" --version | grep -F "shrapnel $version ("
install_cli --rollback
"$bin" --version | grep -F '0.0.0-alpha.0 (fixture)'
"$frag" --version | grep -F '0.0.0-alpha.0 (fixture)'
install_cli --rollback
"$bin" --version | grep -F "shrapnel $version ("
install_cli --use 0.0.0-alpha.0
install_cli --use "$version"
reject_install install_cli --use 9.9.9
store="$prefix/lib/shrapnel"
mkdir "$store/.lock"
reject_install install_cli
rmdir "$store/.lock"
rm "$frag"
ln -s ../missing "$frag"
reject_install install_cli --uninstall
test "$(readlink "$frag")" = ../missing
rm "$frag"
install_cli
test -x "$frag"
cp "$store/v$version/TRY.md" original
printf 'changed\n' >> "$store/v$version/TRY.md"
reject_install install_cli --uninstall
test -x "$bin"
cp original "$store/v$version/TRY.md"
touch "$store/keep" "$prefix/bin/other"
install_cli --uninstall
test ! -e "$bin" && test ! -L "$bin"
test ! -e "$frag" && test ! -L "$frag"
test ! -d "$store/v$version" && test ! -d "$store/v0.0.0-alpha.0"
test -e "$store/keep" && test -e "$prefix/bin/other"
test -f example.shrun && test -f investigation/app.shr
test ! -e "$HOME/.profile"
# Also cover a fresh default prefix, including complete cleanup.
FRAG_NO_MODIFY_PATH=1 sh "$kit/install.sh" >/dev/null
test ! -e "$HOME/.profile"
sh "$kit/install.sh" >/dev/null
sh "$kit/install.sh" >/dev/null
test -x "$HOME/.local/bin/shrapnel"
test -x "$HOME/.local/bin/frag"
test "$(grep -c '# Shrapnel$' "$HOME/.profile")" = 1
(. "$HOME/.profile"; test "$(command -v frag)" = "$HOME/.local/bin/frag"; frag doctor --json | grep -q '"ok":true')
sh "$kit/install.sh" --uninstall >/dev/null
test ! -e "$HOME/.local/lib/shrapnel"
test ! -L "$HOME/.local/bin/frag"
before=$PATH
. "$HOME/.profile"
test "$PATH" = "$before"

# Rehearse the private release without credentials or network. Check both
# asset names and the exact tag, including the command copied from the README.
export FRAG_TEST_KIT="$kit" FRAG_TEST_TAG="v$version" FRAG_TEST_ARCHIVE="$name"
mkdir tools
cat > tools/gh <<'GH'
#!/bin/sh
set -eu
test "$#" = 9 && test "$1 $2 $3 $4 $5 $6 $8" = "release download $FRAG_TEST_TAG -R joshcirre/shrapnel -p -O" || exit 2
if [ "$7" = get.sh ] && [ "$9" = - ]; then cat "$FRAG_TEST_KIT/get.sh"; exit; fi
test "$7" = "$FRAG_TEST_ARCHIVE" && test "$9" != - || exit 2
case "${DOWNLOAD_FAULT:-}" in
    denied) exit 1 ;;
    corrupt) printf 'invalid' > "$9" ;;
    *) cp "$FRAG_TEST_KIT/$FRAG_TEST_ARCHIVE" "$9" ;;
esac
GH
chmod +x tools/gh
export PATH="$sandbox/tools:$PATH" HOME="$sandbox/bash home" SHELL=/bin/bash
mkdir "$HOME"
printf '%s\n' 'export BEFORE_FRAG=kept' > "$HOME/.bash_profile"
reject_install env DOWNLOAD_FAULT=denied sh "$kit/get.sh"
grep -q 'Could not download' error
reject_install env DOWNLOAD_FAULT=corrupt sh "$kit/get.sh"
grep -q 'SHA-256 mismatch' error
test ! -e "$HOME/.local/bin/frag" && test ! -e "$HOME/.bashrc"
# macOS ships Bash 3.2, which can return early on a process substitution.
# Feed the complete download to source in both supported shells.
/bin/bash --noprofile --norc -ec '
    before=$PWD
    flags=$-
    mask=$(umask)
    source /dev/stdin <<<"$(gh release download "$FRAG_TEST_TAG" -R joshcirre/shrapnel -p get.sh -O -)"
    test "$before" = "$PWD"
    test "$flags" = "$-"
    test "$mask" = "$(umask)"
    test "$(command -v frag)" = "$HOME/.local/bin/frag"
    cd "$HOME"
    frag boom --json | grep -q "\"repaired_block\": 3"
    frag new my-agent --template agent >/dev/null
    cd my-agent
    frag test --json | grep -q "\"passed\": 1"
'
test ! -e "$HOME/.profile"
/bin/bash --noprofile --norc -ec '. "$HOME/.bash_profile"; test "$BEFORE_FRAG" = kept; test "$(command -v frag)" = "$HOME/.local/bin/frag"'
/bin/bash --noprofile --norc -ec '. "$HOME/.bashrc"; test "$(command -v frag)" = "$HOME/.local/bin/frag"'
sh "$kit/get.sh" >/dev/null
test "$(grep -c '# Shrapnel$' "$HOME/.bash_profile")" = 1
test "$(grep -c '# Shrapnel$' "$HOME/.bashrc")" = 1
if command -v zsh >/dev/null 2>&1; then
    export SHELL=/bin/zsh HOME="$sandbox/zsh home"
    mkdir "$HOME"
    zsh -fec '
        source /dev/stdin <<<"$(gh release download "$FRAG_TEST_TAG" -R joshcirre/shrapnel -p get.sh -O -)"
        test "$(command -v frag)" = "$HOME/.local/bin/frag"
        frag boom --json | grep -q "\"verified\": true"
    '
    zsh -ec 'test "$(command -v frag)" = "$HOME/.local/bin/frag"; frag doctor --json | grep -q "\"ok\":true"'
fi
echo "Verified $platform installation, replay, failed upgrades, rollback and uninstall"
