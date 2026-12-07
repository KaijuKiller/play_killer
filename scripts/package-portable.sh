#!/bin/sh
# Builds the portable release tarball from an existing release binary:
#   cargo build --release --locked --features static-sdl
#   scripts/package-portable.sh            # -> dist/play_killer-<version>-<arch>-portable.tar.gz
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
arch=$(uname -m)
bin=target/release/play_killer
[ -x "$bin" ] || { echo "build first: cargo build --release --locked --features static-sdl" >&2; exit 1; }
name="play_killer-$version-$arch"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
dir="$stage/$name"
mkdir -p "$dir/play_killer_data" dist
touch "$dir/play_killer_data/.keep"
install -m755 "$bin" packaging/install.sh "$dir/"
cp README.md CHANGELOG.md LICENSE THIRD_PARTY_LICENSES.md \
   packaging/play_killer.desktop packaging/play_killer.svg packaging/70-play-killer-controllers.rules "$dir/"
sed "s/@VERSION@/$version/; s/@ARCH@/$arch/" packaging/PORTABLE.txt > "$dir/PORTABLE.txt"
tar --owner=0 --group=0 -czf "dist/$name-portable.tar.gz" -C "$stage" "$name"
echo "dist/$name-portable.tar.gz"
