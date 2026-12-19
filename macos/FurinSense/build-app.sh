#!/bin/sh
# Build a local app bundle for the independently supervised notification and capture helper.
set -eu
cd "$(dirname "$0")"
swift build -c release >&2
bin=$(swift build -c release --show-bin-path)
app="$bin/Furin.app"
mkdir -p "$app/Contents/MacOS"
cp "$bin/FurinSense" "$app/Contents/MacOS/FurinSense"
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>sh.furin.app</string>
<key>CFBundleName</key><string>Furin</string>
<key>CFBundleExecutable</key><string>FurinSense</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>1</string>
<key>CFBundleShortVersionString</key><string>0.1.0</string>
<key>LSMinimumSystemVersion</key><string>14.0</string>
<key>LSUIElement</key><true/>
</dict></plist>
PLIST
codesign --force --sign "${FURIN_SIGN_IDENTITY:--}" "$app"
printf '%s\n' "$app"
