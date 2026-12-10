#!/bin/sh
# Builds every Linux package from an existing portable release binary (scripts/build-portable.sh):
#   scripts/package-linux.sh            # this machine's CPU
#   scripts/package-linux.sh aarch64    # a cross-built aarch64 binary
# -> dist/play_killer-<version>-<arch>-portable.tar.gz, dist/play-killer_<version>-1_<deb arch>.deb,
#    dist/play_killer-<version>-1.<arch>.rpm
# Needs cargo-deb and cargo-generate-rpm (cargo install --locked cargo-deb cargo-generate-rpm).
set -eu
cd "$(dirname "$0")/.."
arch=${1:-$(uname -m)}
scripts/package-portable.sh "$arch"
mkdir -p dist
if [ "$arch" = "$(uname -m)" ]; then
    cargo deb --no-build --no-strip -o dist/
    cargo generate-rpm -o dist/
else
    cargo deb --no-build --no-strip --target "$arch-unknown-linux-gnu" -o dist/
    cargo generate-rpm --target "$arch-unknown-linux-gnu" -o dist/
fi
