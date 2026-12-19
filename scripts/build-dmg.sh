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
mkdir -p "$work/mount"
for scale in 1 2; do
  stem=background
  if [[ $scale == 2 ]]; then stem=background@2x; fi
  sips -z "$((400 * scale))" "$((660 * scale))" -s dpiWidth "$((72 * scale))" -s dpiHeight "$((72 * scale))" \
    packaging/dmg-background.png --out "$work/$stem.png" >/dev/null
done
tiffutil -cathidpicheck "$work/background.png" "$work/background@2x.png" -out "$work/dmg-background.tiff"
# tiffutil derives the representation scale from the @2x filename.
tiffutil -info "$work/dmg-background.tiff" >"$work/tiff-info" 2>&1
grep -q 'Resolution: 144, 144' "$work/tiff-info"
uvx_bin=$(command -v uvx || echo "$HOME/.local/bin/uvx")
"$uvx_bin" --from dmgbuild dmgbuild --no-hidpi -s packaging/dmg-settings.py \
  -D "app=$PWD/$app" -D "background=$work/dmg-background.tiff" Furin "$work/$name"
hdiutil verify "$work/$name"
hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$work/mount" "$work/$name"
mounted=true
test "$(readlink "$work/mount/Applications")" = /Applications
test -s "$work/mount/.DS_Store"
cmp "$work/dmg-background.tiff" "$work/mount/.background/dmg-background.tiff"
"$uvx_bin" --from dmgbuild python - "$work/mount/.DS_Store" <<'PYTHON'
from ds_store import DSStore
from mac_alias import Alias
import sys

with DSStore.open(sys.argv[1], "r") as store:
    window = store["."]["bwsp"]
    assert window["WindowBounds"] == "{{160, 140}, {660, 400}}"
    assert not any(window[k] for k in ("ShowToolbar", "ShowSidebar", "ShowStatusBar"))
    icons = store["."]["icvp"]
    assert icons["backgroundType"] == 2 and icons["iconSize"] == 100
    assert Alias.from_bytes(icons["backgroundImageAlias"]).target.filename == ".background.tiff"
    assert store["."]["icvl"] == (b"type", b"icnv")
    assert store["Furin.app"]["Iloc"] == (170, 214)
    assert store["Applications"]["Iloc"] == (490, 214)
PYTHON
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
