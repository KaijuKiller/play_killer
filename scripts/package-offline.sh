#!/bin/sh
# Builds the offline version: the x86-64 portable build with a GE-Proton build inside, so
# Windows games run without downloading anything. Run it after scripts/package-linux.sh:
#   scripts/package-offline.sh GE-Proton11-17
# -> dist/play_killer-<version>-x86_64-offline.tar.gz
# The GE-Proton download is checked against its published SHA-512 and kept in dist/proton/.
set -eu
cd "$(dirname "$0")/.."
tag=${1:?usage: scripts/package-offline.sh <GE-Proton release, e.g. GE-Proton11-17>}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
home=$(sed -n 's/^repository = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
arch=x86_64
portable="dist/play_killer-$version-$arch-portable.tar.gz"
[ -f "$portable" ] || { echo "build $portable first (scripts/package-linux.sh)" >&2; exit 1; }
repo=https://github.com/GloriousEggroll/proton-ge-custom
cache=dist/proton
mkdir -p "$cache"

# GE-Proton 11 names its files <tag>-x86_64.tar.gz; earlier releases <tag>.tar.gz.
name=
for n in "$tag-x86_64" "$tag"; do
    if [ -f "$cache/$n.sha512sum" ] || curl -fsSL -o "$cache/$n.sha512sum" "$repo/releases/download/$tag/$n.sha512sum"; then
        name=$n
        break
    fi
    rm -f "$cache/$n.sha512sum"
done
[ -n "$name" ] || { echo "no release files found for $tag" >&2; exit 1; }
if ! (cd "$cache" && sha512sum -c --status "$name.sha512sum" 2>/dev/null); then
    echo "downloading $name.tar.gz"
    curl -fL -o "$cache/$name.tar.gz" "$repo/releases/download/$tag/$name.tar.gz"
    (cd "$cache" && sha512sum -c "$name.sha512sum")
fi

out="play_killer-$version-$arch-offline"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
tar xzf "$portable" -C "$stage"
mv "$stage/play_killer-$version-$arch" "$stage/$out"
# Where portable play_killer keeps downloaded Proton builds, so it's found like one.
runners="$stage/$out/play_killer_data/data/runners/proton"
mkdir -p "$runners"
tar xzf "$cache/$name.tar.gz" -C "$runners"
ls "$runners"/*/proton >/dev/null 2>&1 || { echo "unexpected layout in $name.tar.gz (no <folder>/proton)" >&2; exit 1; }
sed "s/@VERSION@/$version/g; s/@PROTON@/$tag/g; s|@REPO@|$repo|g; s|@HOME@|$home|g" packaging/OFFLINE.txt > "$stage/$out/OFFLINE.txt"
tar --owner=0 --group=0 -czf "dist/$out.tar.gz" -C "$stage" "$out"
echo "dist/$out.tar.gz"
