#!/bin/sh
# Builds the portable release tarball from an existing release binary:
#   cargo build --release --locked --features static-sdl
#   scripts/package-portable.sh            # -> dist/play_killer-<version>-<arch>-portable.tar.gz
#   scripts/package-portable.sh aarch64    # a cross-built binary (target/aarch64-unknown-linux-gnu/release)
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
arch=${1:-$(uname -m)}
if [ "$arch" = "$(uname -m)" ]; then bin=target/release/play_killer; else bin=target/$arch-unknown-linux-gnu/release/play_killer; fi
[ -x "$bin" ] || { echo "build first: cargo build --release --locked --features static-sdl" >&2; exit 1; }
name="play_killer-$version-$arch"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
dir="$stage/$name"
mkdir -p "$dir/play_killer_data" dist
touch "$dir/play_killer_data/.keep"
install -m755 "$bin" packaging/install.sh "$dir/"
cp README.md CHANGELOG.md LICENSE THIRD_PARTY_LICENSES.md \
   packaging/play_killer.desktop packaging/play_killer.svg packaging/70-play-killer-controllers.rules packaging/play-killer-uinput.conf "$dir/"
sed "s/@VERSION@/$version/; s/@ARCH@/$arch/" packaging/PORTABLE.txt > "$dir/PORTABLE.txt"
tar --owner=0 --group=0 -czf "dist/$name-portable.tar.gz" -C "$stage" "$name"
echo "dist/$name-portable.tar.gz"
