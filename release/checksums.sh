#!/bin/sh
# Sign the exact release file list or verify it using an independently trusted key.
set -eu
usage_checksums() {
    cat <<'HELP'
release/checksums.sh sign KIT PRIVATE_KEY
release/checksums.sh verify KIT ALLOWED_SIGNERS IDENTITY
Use an OpenSSH key and a separately provisioned allowed_signers file.
Normal staging never invokes this script.
HELP
}
check_files() (
    cd "$1"
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum -c SHA256SUMS
    else
        shasum -a 256 -c SHA256SUMS
    fi
)
case "${1-}:$#" in
    --help:*|-h:*) usage_checksums; exit 0 ;;
    sign:3|verify:4) ;;
    *) usage_checksums >&2; exit 2 ;;
esac
list="$2/SHA256SUMS"
test -f "$list" && test ! -L "$list" || { echo 'Expected a staged checksum list.' >&2; exit 1; }
case "$1" in
    sign)
        if [ -e "$list.sig" ] || [ -L "$list.sig" ]; then
            echo 'A signature already exists.' >&2
            exit 1
        fi
        check_files "$2"
        ssh-keygen -Y sign -n shrapnel-release -f "$3" "$list" ;;
    verify)
        ssh-keygen -Y verify -n shrapnel-release -f "$3" -I "$4" -s "$list.sig" < "$list"
        check_files "$2" ;;
esac
