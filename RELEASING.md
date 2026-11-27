# Releasing play_killer

These steps publish a release by hand. The optional **Release** workflow
(`.github/workflows/release.yml`) can do steps 4–6 for you instead: open
*Actions → Release → Run workflow* and enter the tag.

1. **Version and changelog.** Set `version` in `Cargo.toml` and `pkgver` in
   `packaging/arch/PKGBUILD`, and add a section to `CHANGELOG.md`.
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
4. **Portable build** (x86-64, glibc 2.39+):
   ```bash
   cargo build --release --locked --features static-sdl
   scripts/package-portable.sh        # → dist/play_killer-<version>-x86_64-portable.tar.gz
   ```
5. **PKGBUILD with checksum, and the Arch package** (on Arch):
   ```bash
   scripts/release-pkgbuild.sh        # → dist/PKGBUILD
   cd dist && makepkg -f              # → play_killer-<version>-1-x86_64.pkg.tar.zst
   ```
6. **Checksums.**
   ```bash
   cd dist && sha256sum *.pkg.tar.zst *-portable.tar.gz PKGBUILD > SHA256SUMS
   ```
7. **GitHub release.** Create a release for the tag, paste the changelog
   section as the notes, and upload: the `.pkg.tar.zst`, the portable
   `.tar.gz`, `PKGBUILD`, `SHA256SUMS` and `THIRD_PARTY_LICENSES.md`.

The first time only, set the repository name everywhere first:
`scripts/set-repo.sh <owner>/<repo>`, and commit.
