#!/bin/bash
# Assemble and verify an arm64 app, then replace the previous local build.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
export PATH="$HOME/.cargo/bin:$PATH"
export MACOSX_DEPLOYMENT_TARGET=14.0
test "$(uname -m)" = arm64 || { echo 'Build on an Apple Silicon Mac.' >&2; exit 1; }
mkdir -p dist
work=$(mktemp -d "$root/dist/.app.XXXXXX")
trap 'rm -rf "$work"' EXIT
app="$work/Furin.app"
resources="$app/Contents/Resources"
mkdir -p "$app/Contents/Frameworks" "$app/Contents/MacOS" "$resources/bin" "$resources/chrome-extension"
# Rust panic locations and Swift source references can otherwise include the build user's home.
export CARGO_ENCODED_RUSTFLAGS="${CARGO_ENCODED_RUSTFLAGS:+$CARGO_ENCODED_RUSTFLAGS$'\x1f'}--remap-path-prefix=$root=/src/furin"$'\x1f'"--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"
cargo build --release --locked --workspace --target aarch64-apple-darwin --target-dir target >&2
swift_args=(--package-path macos/FurinSense -c release --arch arm64 -debug-info-format none -Xswiftc -file-prefix-map -Xswiftc "$root=/src/furin")
swift build "${swift_args[@]}" >&2
swift_bin=$(swift build "${swift_args[@]}" --show-bin-path)
install -m 755 "$swift_bin/libFurinSettings.dylib" "$app/Contents/Frameworks/"
install -m 755 "$swift_bin/FurinSense" "$app/Contents/MacOS/"
install -m 755 target/aarch64-apple-darwin/release/{furin,furind} "$resources/bin/"
install -m 644 packaging/Info.plist "$app/Contents/"
install -m 644 mac/{Furin.icns,menubar-template.svg} "$resources/"
cp -R macos/FurinSense/Sources/FurinSettings/AgentIcons "$resources/"
install -m 644 extension/chrome/{manifest.json,reader.js,background.js} "$resources/chrome-extension/"
cp -R macos/FurinSense/Sources/FurinSettings/Resources/*.lproj "$resources/"
install -m 644 macos/FurinSense/Sources/FurinSettings/Resources/replace-app.sh "$resources/"
install -m 644 LICENSE "$resources/"
expected=$(/usr/libexec/PlistBuddy -c 'Print CFBundleShortVersionString' "$app/Contents/Info.plist")
test "$("$resources/bin/furin" --version)" = "furin $expected"
identity=${CODESIGN_IDENTITY:--}
sign=(--force --sign "$identity")
if [[ $identity != - ]]; then sign+=(--options runtime --timestamp); fi
for bin in "$resources/bin/furin" "$resources/bin/furind" "$app/Contents/MacOS/FurinSense" "$app/Contents/Frameworks/libFurinSettings.dylib"; do
  test "$(lipo -archs "$bin")" = arm64
  strip -S -x "$bin"
  codesign "${sign[@]}" "$bin"
done
if [[ $identity == - ]]; then sign+=(--deep); fi
codesign "${sign[@]}" "$app"
codesign --verify --deep --strict "$app"
"$resources/bin/furind" --version >&2
"$app/Contents/MacOS/FurinSense" --help >&2
if [[ -e dist/Furin.app ]]; then mv dist/Furin.app "$work/old.app"; fi
if ! mv "$app" dist/Furin.app; then
  if [[ -d $work/old.app ]]; then mv "$work/old.app" dist/Furin.app; fi
  exit 1
fi
printf '%s\n' "$root/dist/Furin.app"
