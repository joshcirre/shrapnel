#!/bin/sh
# Optional local experiment. No Apple developer identity or external services.
set -eu
cd "$(dirname "$0")/../.."
bin=${SHRAPNEL_DIST_BIN:-target/dist/shrapnel}
out=${1:-target/desktop}
[ "$(uname -s)" = Darwin ] || { echo 'This example requires macOS and Swift.' >&2; exit 1; }
[ -x "$bin" ] || { echo 'Run ./shr dist first, or set SHRAPNEL_DIST_BIN.' >&2; exit 1; }
mkdir -p "$out"
dest="$out/Fire Drill.app"
[ ! -e "$dest" ] && [ ! -L "$dest" ] || { echo "Choose a new folder. $dest already exists." >&2; exit 1; }
tmp=$(mktemp -d "$out/build.XXXXXXXX")
trap 'rm -rf "$tmp"' EXIT
app="$tmp/Fire Drill.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
"$bin" --app apps/fire-drill/checkout.shr pack --title "Fire Drill" \
    --with apps/fire-drill/handoff.shr --with apps/fire-drill/impact.shr \
    --out "$app/Contents/Resources/index.html"
cp LICENSE "$app/Contents/Resources/"
icons="$tmp/FireDrill.iconset"
mkdir "$icons"
for size in 16 32 128 256 512; do
    for scale in 1 2; do
        suffix=
        if [ "$scale" = 2 ]; then suffix=@2x; fi
        pixels=$((size * scale))
        sips -s format png -z "$pixels" "$pixels" website/assets/drill.svg \
            --out "$icons/icon_${size}x${size}$suffix.png" >/dev/null
    done
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/FireDrill.icns"
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Fire Drill</string>
  <key>CFBundleExecutable</key><string>FireDrill</string>
  <key>CFBundleIconFile</key><string>FireDrill.icns</string>
  <key>CFBundleIdentifier</key><string>com.joshcirre.shrapnel.firedrill</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>CFBundleShortVersionString</key><string>0.1</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
xcrun swiftc -parse-as-library -O -target "$(uname -m)-apple-macosx13.0" examples/desktop/FireDrill.swift \
    -o "$app/Contents/MacOS/FireDrill"
"$app/Contents/MacOS/FireDrill" --check
mv "$app" "$dest"
printf 'Built %s\n' "$dest"
