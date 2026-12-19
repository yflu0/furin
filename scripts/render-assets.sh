#!/bin/bash
# Local artwork only. All screenshot geometry is expressed in CSS points at 2x.
set -euo pipefail
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/Furin.iconset" packaging
node scripts/render-pages.mjs "$work"
for size in 16 32 128 256 512; do
  for scale in 1 2; do
    pixels=$((size * scale))
    stem="icon_${size}x${size}"
    if [[ $scale == 2 ]]; then stem+="@2x"; fi
    sips -z "$pixels" "$pixels" "$work/icon-1024.png" --out "$work/Furin.iconset/$stem.png" >/dev/null
  done
done
iconutil -c icns "$work/Furin.iconset" -o "$work/Furin.icns"
iconutil -c iconset "$work/Furin.icns" -o "$work/check.iconset"
for file in "$work/Furin.iconset/"*.png; do test -s "$work/check.iconset/${file##*/}"; done
cp "$work/icon-1024.png" "$work/Furin.icns" mac/
cp "$work"/banner*.png "$work/social-preview.png" "$work/architecture.png" docs/assets/
cp "$work/dmg-background.png" packaging/
mkdir -p mac/agent-icons-png
for file in "$work"/agent-*.png; do
  name=${file##*/agent-}
  cp "$file" "mac/agent-icons-png/$name"
done
