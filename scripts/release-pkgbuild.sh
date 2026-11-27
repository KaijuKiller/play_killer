#!/bin/sh
# Writes dist/PKGBUILD with the real checksum of GitHub's source tarball for the tag.
# Run it after the tag (e.g. v0.5.0) has been pushed to GitHub.
#   scripts/release-pkgbuild.sh            # uses the version from Cargo.toml
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
url=$(sed -n 's|^url="\(.*\)"|\1|p' packaging/arch/PKGBUILD)
case "$url" in *OWNER/REPO*) echo "run scripts/set-repo.sh <owner>/<repo> first" >&2; exit 1 ;; esac
tarball="$url/archive/refs/tags/v$version.tar.gz"
echo "fetching $tarball"
tmp=$(mktemp)
trap 'rm -f "$tmp"' EXIT
curl -fsSL -o "$tmp" "$tarball" || { echo "couldn't download it — has tag v$version been pushed?" >&2; exit 1; }
[ -s "$tmp" ] || { echo "downloaded an empty file" >&2; exit 1; }
sum=$(sha256sum "$tmp" | cut -d' ' -f1)
mkdir -p dist
sed "s|^sha256sums=.*|sha256sums=('$sum')|" packaging/arch/PKGBUILD > dist/PKGBUILD
echo "wrote dist/PKGBUILD (sha256 $sum)"
