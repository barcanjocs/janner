#!/bin/sh
# Installs (or updates) Janner from the latest GitHub release:
#
#   curl -fsSL https://raw.githubusercontent.com/barcanjocs/janner/main/install.sh | sh
#
# Picks the build for this OS and CPU, checks it against its published
# SHA-256, and puts the `janner` binary in ~/.local/bin, no sudo needed.
# Environment:
#   JANNER_INSTALL_DIR   where to put the binary (default: ~/.local/bin)
#   JANNER_DOWNLOAD_URL  where the archives are (default: the latest release)
set -eu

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

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

echo "Downloading $name..."
curl -fsSL "$base/$name.tar.gz" -o "$tmp/$name.tar.gz" ||
    fail "download failed: $base/$name.tar.gz"
curl -fsSL "$base/$name.tar.gz.sha256" -o "$tmp/$name.tar.gz.sha256" ||
    fail "download failed: $base/$name.tar.gz.sha256"

# The checksum file names the archive, so check it from its directory.
if command -v sha256sum >/dev/null 2>&1; then
    (cd "$tmp" && sha256sum -c "$name.tar.gz.sha256" >/dev/null 2>&1)
else
    (cd "$tmp" && shasum -a 256 -c "$name.tar.gz.sha256" >/dev/null 2>&1)
fi || fail "checksum mismatch for $name.tar.gz; not installing"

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
