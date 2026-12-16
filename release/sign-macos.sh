#!/bin/sh
# Each action is explicit. Normal builds and the alpha workflow never sign or submit.
set -eu
umask 077

signing_usage() {
    cat <<'HELP'
release/sign-macos.sh verify BINARY
release/sign-macos.sh sign BINARY NEW_DIRECTORY 'Developer ID Application: Name (TEAMID)'
release/sign-macos.sh submit-to-apple SIGNED_BINARY KEYCHAIN_PROFILE

Sign copies a binary to NEW_DIRECTORY/shrapnel. It contacts Apple's timestamp service.
Only submit-to-apple uploads a zip to Apple. Use a preconfigured notarytool profile.
HELP
}
signing_fail() { echo "shrapnel: $*" >&2; exit 1; }
verify_developer_id() {
    codesign --verify --strict --verbose=2 \
        -R='anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists' "$1" ||
        signing_fail 'Expected an Apple Developer ID Application signature.'
    details=$(codesign --display --verbose=4 "$1" 2>&1)
    printf '%s\n' "$details" | grep -q '^Authority=Developer ID Application: ' ||
        signing_fail 'Missing Developer ID Application authority.'
    printf '%s\n' "$details" | grep -q '^Timestamp=' || signing_fail 'Missing secure timestamp.'
    printf '%s\n' "$details" | grep -q 'flags=.*runtime' || signing_fail 'Missing hardened runtime.'
}

case "${1-}" in
    -h|--help) signing_usage; exit 0 ;;
    verify) [ "$#" -eq 2 ] || signing_fail 'Expected verify BINARY.' ;;
    sign) [ "$#" -eq 4 ] || signing_fail 'Expected sign BINARY NEW_DIRECTORY IDENTITY.' ;;
    submit-to-apple) [ "$#" -eq 3 ] && [ -n "$3" ] || signing_fail 'Expected submit-to-apple SIGNED_BINARY KEYCHAIN_PROFILE.' ;;
    *) signing_usage >&2; exit 2 ;;
esac
[ "$(uname -s)" = Darwin ] || signing_fail 'macOS is required.'
[ -f "$2" ] && [ ! -L "$2" ] && [ -x "$2" ] || signing_fail 'Expected a regular executable.'
binary=$(cd "$(dirname "$2")" && pwd)/$(basename "$2")
case "$1" in
    verify) verify_developer_id "$binary" ;;
    sign)
        case "$4" in "Developer ID Application: "?*) ;; *) signing_fail 'Specify a Developer ID Application identity.' ;; esac
        mkdir "$3"
        dest=$(cd "$3" && pwd)/shrapnel
        cp "$binary" "$dest"
        codesign --force --timestamp --options runtime --identifier com.joshcirre.shrapnel --sign "$4" "$dest"
        verify_developer_id "$dest"
        printf 'Signed copy at %s\n' "$dest" ;;
    submit-to-apple)
        verify_developer_id "$binary"
        tmp=$(mktemp -d)
        trap 'rm -rf "$tmp"' EXIT
        ditto -c -k --keepParent "$binary" "$tmp/shrapnel.zip"
        xcrun notarytool submit "$tmp/shrapnel.zip" --keychain-profile "$3" --wait \
            --output-format json > "$tmp/result.json"
        cat "$tmp/result.json"
        [ "$(plutil -extract status raw "$tmp/result.json")" = Accepted ] ||
            signing_fail 'Apple did not accept this binary.' ;;
esac
