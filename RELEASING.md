# Releasing play_killer

These steps publish a release by hand. The optional **Release** workflow
(`.github/workflows/release.yml`) can do steps 4–7 for you instead: open
*Actions → Release → Run workflow* and enter the tag.

1. **Version and changelog.** Set `version` in `Cargo.toml` and `pkgver` in
   `packaging/arch/PKGBUILD`, and add a section to `CHANGELOG.md`.
   If [winetricks](https://github.com/Winetricks/winetricks/releases) has a newer release than
   the one built in (`WINETRICKS_VERSION` in `vendor/winetricks/winetricks`), update it, which
   also regenerates `THIRD_PARTY_LICENSES.md`:
   ```bash
   scripts/update-winetricks.sh 20260125   # the new release's tag
   ```
2. **Checks.**
   ```bash
   cargo fmt --check
   cargo clippy --all-targets --features static-sdl -- -D warnings
   cargo test --features static-sdl
   cargo deny check
   scripts/third-party-licenses.sh   # then commit THIRD_PARTY_LICENSES.md if it changed
   ```
3. **Tag and push.**
   ```bash
   git tag -a v0.5.0 -m "play_killer 0.5.0"
   git push origin main v0.5.0
   ```
4. **Linux builds** (portable tarball, `.deb`, `.rpm` for x86-64 and aarch64). The binary is
   built on Ubuntu 20.04 (glibc 2.31) so it runs on older distributions too. With Docker:
   ```bash
   docker run --rm -v "$PWD":/src -w /src ubuntu:20.04 sh -c \
     'apt-get update && apt-get install -y curl && curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --target aarch64-unknown-linux-gnu &&
      . ~/.cargo/env && cargo install --locked cargo-deb cargo-generate-rpm &&
      scripts/build-portable.sh && scripts/package-linux.sh &&
      scripts/build-portable.sh aarch64 && scripts/package-linux.sh aarch64'
   ```
   → `dist/play_killer-<version>-{x86_64,aarch64}-portable.tar.gz`, `dist/play-killer_<version>-1_{amd64,arm64}.deb`,
   `dist/play_killer-<version>-1.{x86_64,aarch64}.rpm`
   Then the **offline version** (the x86-64 portable build with GE-Proton inside), naming the
   GE-Proton release to include:
   ```bash
   scripts/package-offline.sh GE-Proton11-17
   ```
   → `dist/play_killer-<version>-x86_64-offline.tar.gz`
5. **PKGBUILDs with checksums, and the Arch package** (on Arch):
   ```bash
   scripts/release-pkgbuild.sh        # → dist/PKGBUILD
   cd dist && makepkg -f              # → play_killer-<version>-1-x86_64.pkg.tar.zst
   ```
6. **Checksums.**
   ```bash
   cd dist && sha256sum *.pkg.tar.zst *-portable.tar.gz *-offline.tar.gz *.deb *.rpm PKGBUILD > SHA256SUMS
   ```
7. **GitHub release.** Create a release for the tag, paste the changelog
   section as the notes, and upload: the `.pkg.tar.zst`, both portable
   `.tar.gz` files, the offline `.tar.gz`, the `.deb` and `.rpm` files, `PKGBUILD`, `SHA256SUMS` and
   `THIRD_PARTY_LICENSES.md`.

The first time only, set the repository name everywhere first:
`scripts/set-repo.sh <owner>/<repo>`, and commit.
