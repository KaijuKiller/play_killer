#!/bin/sh
# Replaces the winetricks built into play_killer (vendor/winetricks/) with a release from
# https://github.com/Winetricks/winetricks, unmodified. Run it before a release when a newer
# winetricks is out, then commit vendor/winetricks/ and THIRD_PARTY_LICENSES.md.
#   scripts/update-winetricks.sh 20260125
set -eu
cd "$(dirname "$0")/.."
tag=${1:?usage: scripts/update-winetricks.sh <winetricks release, e.g. 20260125>}
case "$tag" in [0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]) ;; *) echo "not a winetricks release: $tag" >&2; exit 1 ;; esac
raw="https://raw.githubusercontent.com/Winetricks/winetricks/$tag"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
curl -fsSL -o "$tmp/winetricks" "$raw/src/winetricks"
curl -fsSL -o "$tmp/COPYING" "$raw/COPYING"
grep -qx "WINETRICKS_VERSION=$tag" "$tmp/winetricks" || { echo "downloaded script isn't winetricks $tag" >&2; exit 1; }
sh -n "$tmp/winetricks"
cp "$tmp/winetricks" "$tmp/COPYING" vendor/winetricks/
chmod 755 vendor/winetricks/winetricks
echo "vendor/winetricks: winetricks $tag ($(wc -c < vendor/winetricks/winetricks) bytes)"
scripts/third-party-licenses.sh
