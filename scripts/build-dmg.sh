#!/bin/bash
# Stage, compress and read back the image without launching Finder.
set -euo pipefail
cd "$(dirname "$0")/.."
app=dist/Furin.app
if [[ ! -d $app ]]; then scripts/build-app.sh >&2; fi
codesign --verify --deep --strict "$app"
version=$(/usr/libexec/PlistBuddy -c 'Print CFBundleShortVersionString' "$app/Contents/Info.plist")
name="Furin-$version-arm64.dmg"
work=$(mktemp -d "$PWD/dist/.dmg.XXXXXX")
mounted=false
cleanup() {
  if [[ $mounted == true ]]; then
    hdiutil detach "$work/mount" || { echo "Unable to detach $work/mount" >&2; return 1; }
  fi
  rm -rf "$work"
}
trap cleanup EXIT
mkdir -p "$work/stage/.background" "$work/mount"
ditto "$app" "$work/stage/Furin.app"
ln -s /Applications "$work/stage/Applications"
cp packaging/dmg-background.png "$work/stage/.background/"
hdiutil create -volname Furin -fs HFS+ -srcfolder "$work/stage" -format UDZO "$work/$name"
hdiutil verify "$work/$name"
hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$work/mount" "$work/$name"
mounted=true
test "$(readlink "$work/mount/Applications")" = /Applications
cmp packaging/dmg-background.png "$work/mount/.background/dmg-background.png"
image_app="$work/mount/Furin.app"
test -s "$image_app/Contents/Frameworks/libFurinSettings.dylib"
codesign --verify --deep --strict "$image_app"
test "$("$image_app/Contents/Resources/bin/furin" --version)" = "furin $version"
test "$("$image_app/Contents/Resources/bin/furind" --version)" = "furind $version"
"$image_app/Contents/MacOS/FurinSense" --help >/dev/null
hdiutil detach "$work/mount"
mounted=false
(cd "$work" && shasum -a 256 "$name" >"$name.sha256")
mv "$work/$name" "$work/$name.sha256" dist/
(cd dist && shasum -a 256 -c "$name.sha256")
