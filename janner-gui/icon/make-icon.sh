#!/bin/sh
# Draws Janner's icon (make-icon.swift) as icon.png, which the app shows
# in the Dock, and Janner.icns, its sizes for an app bundle; and the menu
# bar's (make-menubar.swift) as menubar.png. macOS only: AppKit draws
# them, iconutil packs the icns.
set -eu
cd "$(dirname "$0")"
swift make-icon.swift icon.png
swift make-menubar.swift menubar.png
set_dir=$(mktemp -d)/Janner.iconset
mkdir -p "$set_dir"
for size in 16 32 128 256 512; do
    sips -z $size $size icon.png --out "$set_dir/icon_${size}x${size}.png" >/dev/null
    double=$((size * 2))
    sips -z $double $double icon.png --out "$set_dir/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$set_dir" -o Janner.icns
rm -r "$(dirname "$set_dir")"
echo "icon.png, Janner.icns and menubar.png drawn"
