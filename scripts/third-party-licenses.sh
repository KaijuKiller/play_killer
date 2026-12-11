#!/bin/sh
# Regenerates THIRD_PARTY_LICENSES.md: every Rust crate in the build (via cargo-about) plus the
# C libraries that are compiled into the portable binary (SDL3 and the code it bundles, liblzma).
# Requires: cargo install cargo-about --features cli
set -eu
cd "$(dirname "$0")/.."
out=THIRD_PARTY_LICENSES.md
cargo about generate --all-features scripts/about.hbs > "$out"

reg="${CARGO_HOME:-$HOME/.cargo}/registry/src"
find_src() { ls -d "$reg"/*/$1 2>/dev/null | sort | tail -n 1; }
sdl=$(find_src 'sdl3-src-*')/SDL
lzma=$(find_src 'lzma-sys-*')

section() {
    printf '\n---\n\n### %s\n\n%s\n\n```\n' "$1" "$2" >> "$out"
    cat "$3" >> "$out"
    printf '\n```\n' >> "$out"
}

printf '\n## C libraries compiled into the binary\n' >> "$out"
section "SDL 3 (zlib license)" "Simple DirectMedia Layer, statically linked for controller input (feature static-sdl)." "$sdl/LICENSE.txt"
section "HIDAPI, bundled in SDL (BSD-style license option)" "HIDAPI is offered under GPLv3, a BSD-style license or its original license; play_killer uses it under the BSD-style license." "$sdl/src/hidapi/LICENSE-bsd.txt"
section "yuv2rgb, bundled in SDL (BSD-3-Clause)" "Part of SDL's video code." "$sdl/src/video/yuv2rgb/LICENSE"
tmp=$(mktemp)
sed -n '/Copyright (C) 1993 by Sun Microsystems/,/====/p' "$sdl/src/libm/e_pow.c" | sed 's/^ \* \{0,1\}//' > "$tmp"
section "FreeBSD/SunPro libm, bundled in SDL" "SDL's math functions (src/libm) carry this notice." "$tmp"
rm -f "$tmp"
sed -n '1,/lawyers\./p' "$lzma/xz-5.2/COPYING" > "${tmp}.x"
section "liblzma from XZ Utils (public domain)" "Statically linked to unpack .tar.xz Wine/Proton downloads. Only liblzma (public domain) is built; none of XZ Utils' GPL/LGPL files are used." "${tmp}.x"
rm -f "${tmp}.x"

wt=vendor/winetricks
wtver=$(sed -n 's/^WINETRICKS_VERSION=//p' "$wt/winetricks" | head -n 1)
printf '\n## Programs built into the binary\n' >> "$out"
section "winetricks $wtver (LGPL 2.1 or later)" "The winetricks script from https://github.com/Winetricks/winetricks (release $wtver), included unmodified. play_killer writes it to its data folder and runs it to install runtimes into game prefixes. The script is its own source code; this copy is also in the play_killer repository at vendor/winetricks/." "$wt/COPYING"
echo "wrote $out ($(wc -l < "$out") lines)"
