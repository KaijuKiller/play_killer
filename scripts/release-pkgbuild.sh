#!/bin/sh
# Writes the PKGBUILDs with real checksums:
#   dist/PKGBUILD                   source package (checksum of GitHub's tarball for the tag)
#   dist/aur/play_killer/PKGBUILD   the same, and
#   dist/aur/play_killer-bin/PKGBUILD  prebuilt package (checksums of the portable tarballs in dist/),
#                                   for publishing to the AUR (not done yet)
# Run it after the tag (e.g. v0.5.0) has been pushed to GitHub and the portable tarballs are
# built. On Arch, it also writes each AUR folder's .SRCINFO.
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
mkdir -p dist/aur/play_killer dist/aur/play_killer-bin
sed "s|^sha256sums=.*|sha256sums=('$sum')|" packaging/arch/PKGBUILD > dist/PKGBUILD
cp dist/PKGBUILD dist/aur/play_killer/PKGBUILD
echo "wrote dist/PKGBUILD (sha256 $sum)"

bin=dist/aur/play_killer-bin/PKGBUILD
cp packaging/aur/PKGBUILD-bin "$bin"
sed -i "s|^pkgver=.*|pkgver=$version|" "$bin"
for arch in x86_64 aarch64; do
    f="dist/play_killer-$version-$arch-portable.tar.gz"
    if [ -f "$f" ]; then
        s=$(sha256sum "$f" | cut -d' ' -f1)
        sed -i "s|^sha256sums_$arch=.*|sha256sums_$arch=('$s')|" "$bin"
        echo "play_killer-bin: $arch sha256 $s"
    else
        echo "warning: $f not found, its checksum stays SKIP" >&2
    fi
done
if command -v makepkg >/dev/null 2>&1; then
    for d in dist/aur/play_killer dist/aur/play_killer-bin; do
        (cd "$d" && makepkg --printsrcinfo > .SRCINFO)
    done
    echo "wrote .SRCINFO files in dist/aur/"
else
    echo "makepkg not found: run 'makepkg --printsrcinfo > .SRCINFO' in each dist/aur/ folder on Arch"
fi
