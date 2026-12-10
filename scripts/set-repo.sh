#!/bin/sh
# Fills in the GitHub repository everywhere the docs/packaging refer to it.
#   scripts/set-repo.sh <owner>/<repo>
set -eu
cd "$(dirname "$0")/.."
repo=${1:?usage: scripts/set-repo.sh <owner>/<repo>}
case "$repo" in */*) ;; *) echo "expected <owner>/<repo>, got: $repo" >&2; exit 1 ;; esac
old=$(sed -n 's|^url="https://github.com/\(.*\)"|\1|p' packaging/arch/PKGBUILD)
for f in Cargo.toml README.md packaging/arch/PKGBUILD packaging/aur/PKGBUILD-bin THIRD_PARTY_LICENSES.md; do
    sed -i "s|github.com/$old|github.com/$repo|g" "$f"
done
echo "repository set to https://github.com/$repo (was $old)"
grep -n "github.com/$repo" Cargo.toml README.md packaging/arch/PKGBUILD packaging/aur/PKGBUILD-bin THIRD_PARTY_LICENSES.md
