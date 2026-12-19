#!/bin/sh
# Installs (or updates) Janner from the latest GitHub release:
#
#   curl -fsSL https://raw.githubusercontent.com/barcanjocs/janner/main/install.sh | sh
#
# Picks the build for this OS and CPU, checks it against its published
# SHA-256, and puts the `janner` binary in ~/.local/bin, no sudo needed.
#
# On a Mac, `--app` installs the desktop app, Janner.app, too:
#
#   curl -fsSL https://raw.githubusercontent.com/barcanjocs/janner/main/install.sh | sh -s -- --app
#
# in /Applications (~/Applications if that's not writable).
# Environment:
#   JANNER_INSTALL_DIR   where to put the binary (default: ~/.local/bin)
#   JANNER_APP_DIR       where to put Janner.app (default: as above)
#   JANNER_DOWNLOAD_URL  where the archives are (default: the latest release)
set -eu

app=false
for arg in "$@"; do
    case "$arg" in
        --app) app=true ;;
        *)
            echo "janner: unknown option $arg (only --app)" >&2
            exit 2
            ;;
    esac
done

repo="barcanjocs/janner"
base="${JANNER_DOWNLOAD_URL:-https://github.com/$repo/releases/latest/download}"
dir="${JANNER_INSTALL_DIR:-$HOME/.local/bin}"

fail() {
    echo "janner: $*" >&2
    exit 1
}

case "$(uname -s)" in
    Darwin) os=apple-darwin ;;
    Linux) os=unknown-linux-gnu ;;
    *) fail "no prebuilt binary for $(uname -s); build from source instead (see the README)" ;;
esac
case "$(uname -m)" in
    x86_64 | amd64) arch=x86_64 ;;
    arm64 | aarch64) arch=aarch64 ;;
    *) fail "no prebuilt binary for $(uname -m); build from source instead (see the README)" ;;
esac
name="janner-$arch-$os"

if $app && [ "$os" != apple-darwin ]; then
    fail "the desktop app is macOS only for now; leave out --app"
fi

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

# Downloads $1 and its .sha256, and checks one against the other.
fetch() {
    echo "Downloading $1..."
    curl -fsSL "$base/$1" -o "$tmp/$1" || fail "download failed: $base/$1"
    curl -fsSL "$base/$1.sha256" -o "$tmp/$1.sha256" ||
        fail "download failed: $base/$1.sha256"
    # The checksum file names the archive, so check it from its directory.
    if command -v sha256sum >/dev/null 2>&1; then
        (cd "$tmp" && sha256sum -c "$1.sha256" >/dev/null 2>&1)
    else
        (cd "$tmp" && shasum -a 256 -c "$1.sha256" >/dev/null 2>&1)
    fi || fail "checksum mismatch for $1; not installing"
}

fetch "$name.tar.gz"

tar xzf "$tmp/$name.tar.gz" -C "$tmp"
mkdir -p "$dir"
cp "$tmp/$name/janner" "$dir/janner.new"
chmod 755 "$dir/janner.new"
# Replaced in one step, so a running janner keeps its old binary.
mv "$dir/janner.new" "$dir/janner"

echo "Installed janner to $dir/janner"
case ":$PATH:" in
    *":$dir:"*) echo "Run it with: janner" ;;
    *)
        echo "$dir isn't on your PATH yet. Add it, e.g.:"
        echo "  echo 'export PATH=\"$dir:\$PATH\"' >> ~/.profile"
        ;;
esac

if $app; then
    fetch "Janner-$arch-$os.zip"
    ditto -x -k "$tmp/Janner-$arch-$os.zip" "$tmp/app"
    apps="${JANNER_APP_DIR:-/Applications}"
    if [ -z "${JANNER_APP_DIR:-}" ] && [ ! -w "$apps" ]; then
        apps="$HOME/Applications"
    fi
    mkdir -p "$apps"
    # Replaced whole; an open Janner keeps running the old one.
    rm -rf "$apps/Janner.app"
    ditto "$tmp/app/Janner.app" "$apps/Janner.app"
    echo "Installed Janner.app to $apps: open it from Spotlight or Launchpad"
fi
