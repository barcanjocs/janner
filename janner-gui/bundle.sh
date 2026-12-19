#!/bin/sh
# Builds Janner.app, the desktop app as macOS wants it: janner-gui, its
# icon (icon/Janner.icns) and an Info.plist, signed ad hoc (Apple Silicon
# runs nothing unsigned; it isn't notarized).
#
#   janner-gui/bundle.sh                 builds target/bundle/Janner.app
#   janner-gui/bundle.sh --install       and puts it in /Applications
#                                        (~/Applications if that's not writable)
#   janner-gui/bundle.sh --target T      for another target (the release's)
set -eu

cd "$(dirname "$0")/.."
target=""
install=false
while [ $# -gt 0 ]; do
    case "$1" in
        --install) install=true ;;
        --target)
            target="$2"
            shift
            ;;
        *)
            echo "usage: janner-gui/bundle.sh [--install] [--target TRIPLE]" >&2
            exit 2
            ;;
    esac
    shift
done
[ "$(uname -s)" = Darwin ] || {
    echo "Janner.app is macOS only" >&2
    exit 1
}

# The workspace's version, as `janner --version` says it.
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)

if [ -n "$target" ]; then
    cargo build --release --locked -p janner-gui --target "$target"
    binary="target/$target/release/janner-gui"
else
    cargo build --release --locked -p janner-gui
    binary="target/release/janner-gui"
fi

app="target/bundle/Janner.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$binary" "$app/Contents/MacOS/janner-gui"
cp janner-gui/icon/Janner.icns "$app/Contents/Resources/Janner.icns"
cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>Janner</string>
    <key>CFBundleDisplayName</key>
    <string>Janner</string>
    <key>CFBundleIdentifier</key>
    <string>io.github.barcanjocs.janner</string>
    <key>CFBundleExecutable</key>
    <string>janner-gui</string>
    <key>CFBundleIconFile</key>
    <string>Janner</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>$version</string>
    <key>CFBundleVersion</key>
    <string>$version</string>
    <key>LSMinimumSystemVersion</key>
    <string>11.0</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.productivity</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
EOF
codesign --force --deep --sign - "$app" 2>/dev/null
echo "Built $app ($version)"

if $install; then
    apps=/Applications
    [ -w "$apps" ] || apps="$HOME/Applications"
    mkdir -p "$apps"
    # Replaced whole; an open Janner keeps running the old one.
    rm -rf "$apps/Janner.app"
    ditto "$app" "$apps/Janner.app"
    echo "Installed $apps/Janner.app"
fi
