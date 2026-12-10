#!/bin/sh
# Builds the portable release binary on an old glibc so it runs on as many distributions as
# possible. Meant to run as root in an `ubuntu:20.04` container (glibc 2.31):
#   scripts/build-portable.sh            # native build for this machine's CPU
#   scripts/build-portable.sh aarch64    # cross-build for 64-bit ARM (e.g. Raspberry Pi 4/5) on x86-64
# Needs cargo on PATH. Leaves the binary in target/release/play_killer.
set -eu
cd "$(dirname "$0")/.."
host=$(uname -m)
arch=${1:-$host}
export DEBIAN_FRONTEND=noninteractive
# SDL3's build needs these headers; everything else in SDL is loaded at runtime if present.
libs="libudev-dev libxtst-dev libdbus-1-dev libxss-dev libxkbcommon-dev libdrm-dev libgbm-dev
libwayland-dev wayland-protocols libusb-1.0-0-dev libx11-dev libxext-dev libxrandr-dev
libxcursor-dev libxfixes-dev libxi-dev libasound2-dev libpulse-dev"
if [ "$arch" = "$host" ]; then
    apt-get update -qq
    apt-get install -y -qq build-essential pkg-config cmake curl ca-certificates $libs >/dev/null
    target=
else
    [ "$host" = x86_64 ] && [ "$arch" = aarch64 ] || { echo "can only cross-build aarch64 on x86_64" >&2; exit 1; }
    # Ubuntu serves arm64 packages from ports.ubuntu.com
    sed -i 's/^deb \(http[^ ]*ubuntu\.com\)/deb [arch=amd64] \1/' /etc/apt/sources.list
    . /etc/os-release
    for s in "$VERSION_CODENAME" "$VERSION_CODENAME-updates" "$VERSION_CODENAME-security"; do
        echo "deb [arch=arm64] http://ports.ubuntu.com/ubuntu-ports $s main universe"
    done > /etc/apt/sources.list.d/arm64.list
    [ -n "${APT_HTTPS:-}" ] && sed -i 's|http://|https://|' /etc/apt/sources.list.d/arm64.list
    dpkg --add-architecture arm64
    apt-get update -qq
    apt-get install -y -qq build-essential pkg-config cmake curl ca-certificates gcc-aarch64-linux-gnu \
        g++-aarch64-linux-gnu $(for l in $libs; do case $l in wayland-protocols) echo $l;; *) echo $l:arm64;; esac; done) >/dev/null
    target=aarch64-unknown-linux-gnu
    export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc
    export CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc CXX_aarch64_unknown_linux_gnu=aarch64-linux-gnu-g++
    export PKG_CONFIG_ALLOW_CROSS=1 PKG_CONFIG_PATH= PKG_CONFIG_LIBDIR=/usr/lib/aarch64-linux-gnu/pkgconfig:/usr/share/pkgconfig
fi
cargo build --release --locked --features static-sdl ${target:+--target $target}
if [ -n "$target" ]; then
    mkdir -p target/release
    cp "target/$target/release/play_killer" target/release/play_killer
fi
# Only glibc may be linked dynamically, and nothing newer than the build system's glibc.
readelf -d target/release/play_killer | grep NEEDED
! readelf -d target/release/play_killer | grep NEEDED | grep -vE 'libc\.so|libm\.so|libdl\.so|libpthread\.so|librt\.so|libgcc_s\.so|ld-linux'
echo "newest glibc symbol: $(objdump -T target/release/play_killer | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -n 1)"
