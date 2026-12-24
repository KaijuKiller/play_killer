# Changelog

All notable changes to play_killer. Versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

- **Memory limit per game.** Proton options › Performance & overlay › *Memory limit* caps the
  RAM a game may use, in GB. Past it the game's memory goes to swap, and with no swap left only
  the game is stopped, so a runaway game can't freeze the desktop. Uses a systemd user scope
  (`MemoryMax`); the game's log says when a limit applies.

## [1.1.0]

- **winetricks is built in.** Installing runtimes (Visual C++, DirectX, .NET…) no longer needs
  a winetricks package: play_killer includes winetricks 20260125 and uses it unless your
  package manager's winetricks is newer. If `cabextract` (or a downloader) is missing, it says
  how to install it before starting, instead of winetricks failing in the log. The packages now
  recommend `cabextract`.
- Installing runtimes into a Proton game's prefix works on systems without 32-bit libraries:
  winetricks now uses Proton's WoW64 mode there, as games already did. Before, every Wine call
  failed with "/lib/ld-linux.so.2: could not open".
- The offline version's `OFFLINE.txt` offers the exact source code of the included GE-Proton on
  request, for three years, next to the link to its upstream source.

## [1.0.1]

- Updated ratatui, the library that draws the screens, to 0.30. This also updates `lru`, a
  library it uses, past a low-severity advisory (GHSA-rhfx-m35p-ff5j) that play_killer wasn't
  affected by. The screens look the same.
- Updated the other libraries play_killer is built with (anyhow, base64, sdl3, sdl2). Builds
  with the legacy SDL2 controller backend and SDL bundled (`static-sdl2`) now include SDL
  2.32.10 instead of 2.26.4, which knows more controllers.

## [1.0.0]

- **On-screen keyboard** for every text box when you use a controller (A types, B deletes,
  X space, Y shift, Start done).
- **Update check**, off unless switched on in Options: once a day it asks GitHub whether a
  newer play_killer exists and tells you. It never downloads anything.
- **Sorting, Recently played and hidden games.** Sort by name, last played, most played or
  recently added (Options); a *Recently played* list; *Hide from library* on a game's
  options page, with a *Hidden* list to find those games again.
- **Safer library.** The library file records its format version, the last 10 versions of
  it are kept in `~/.config/play_killer/backups`, a damaged file is set aside and the newest
  backup loaded (instead of starting empty), and a library from a newer play_killer is never
  overwritten. A damaged settings file is also kept aside. Changes made by another
  play_killer (such as `play_killer run`) show up in an open one.
- **Start games from outside.** `play_killer run <game>` starts a game without the menus
  (playtime, backups and remapping included) and `play_killer --list` lists the library.
  Each game's options page can add it to your applications menu or to Steam as a
  non-Steam game, with its cover.
- **GameMode, MangoHud and Gamescope** switches on each game's options page, with Gamescope's
  own options (`-f` by default). Missing tools stop the launch with the install command for
  your distribution.
- While a game runs, the controller no longer moves play_killer's menus behind it.
- **More emulators.** RetroArch, RPCS3, Cemu, Ryujinx (Ryubing), xemu, Azahar, melonDS,
  mGBA and DOSBox Staging are found when installed (Flatpak, package or AppImage), start
  their games full screen, and the ones with a fixed save folder have it as a save
  location. A RetroArch game without `-L <core>` explains what's missing instead of opening
  the menu.
- **Automatic covers.** With a SteamGridDB key entered, games you add (one at a time or a
  whole folder of emulator games) get their cover automatically when the name clearly
  matches. Options › *Fetch missing covers* does the same for the whole library, and
  *Covers for new games* turns the automatic part off. Without a key nothing changes.
- **Your own themes.** Options › *Edit themes…* lists every theme, makes editable copies,
  edits colours (type one, or ←/→ for lighter/darker) with a live preview, and warns about
  hard-to-read colour pairs. Custom themes are `.theme` files in
  `~/.config/play_killer/themes`, easy to write by hand and share.
- New built-in themes: **terminal** (follows your terminal's colour scheme), **contrast**
  (high contrast) and **no-color** (reverse video and bold only), which `NO_COLOR` selects.

- **Install advice matches your distribution.** Fix suggestions (Wine, winetricks, Python,
  filelock, Flatpak, FUSE 2, Vulkan, 32-bit libraries) now give the command for Arch,
  SteamOS, Debian/Ubuntu/Mint/Raspberry Pi OS, Fedora, Fedora Atomic (rpm-ostree) and
  openSUSE, and a plain description elsewhere. `PLAY_KILLER_DISTRO` overrides the detection.
- **Runs on many more distributions.** The portable build now needs glibc 2.31 (Debian 11,
  Ubuntu 20.04 and newer) instead of 2.39.
- **64-bit ARM builds** (aarch64) for the Raspberry Pi 4/5 with 64-bit Raspberry Pi OS and
  other ARM boards and handhelds.
- **x86 emulation on ARM:** with FEX-Emu or Box64 installed, x86-64 Wine and Proton builds
  run Windows games on ARM64 computers (GE-Proton 10+ in WoW64 mode, so no 32-bit libraries
  are needed). Without one, play_killer explains what to install.
- **Offline version**: a separate x86-64 download with GE-Proton included, so Windows games run
  without installing Wine or downloading Proton. `install.sh` copies the included Proton along.
- **.deb and .rpm packages** for Debian, Ubuntu, Mint, Raspberry Pi OS, Fedora (including
  Atomic) and openSUSE. They install
  the controller udev rule and load `uinput` like the Arch package.
- Proton builds and Steam games are also found in Debian/Ubuntu's Steam location
  (`~/.steam/debian-installation`) and in the Flatpak Steam library.

## [0.9.0]

- **Linux programs, AppImages and Flatpak apps** can be added and launched: choose *Linux* as
  the runner. Enter on *Program* lists installed emulators (Dolphin, DuckStation, PPSSPP,
  Flycast, PCSX2), other Flatpak apps and AppImages.
- Linux entries get checks before launch (missing or non-executable program, Flatpak app not
  installed, a Windows program, FUSE for AppImages) and explanations when they stop right away.
- **Emulator games**: a game file (disc image or ROM) on an emulator entry makes it start that
  game, named after the file. *Many games* adds every game in a folder at once, one entry each,
  with track files and extra discs left out and an optional category for the system.
  Flatpak emulators are given read access to the game's folder.
- An emulator's entries share one set of save backups (its memory cards and save states), listed
  once on the Saves screen.
- **Saves**: a new screen (top bar, and on each game's page) lists every game's save locations
  and backs them up as `.zip` files, by hand, for all games at once, or after each session
  (keeping the newest 10 by default). Restoring a backup first backs up what's there.
- Emulators' memory cards and save states are known (Dolphin, DuckStation, PPSSPP, Flycast,
  PCSX2, Flatpak or not); Wine/Proton games' save folders are found after you play; any other
  folder can be added.
- New icon: the controller inside a screen.

## [0.8.0]

- **Install mods** from `.zip`, `.7z`, `.tar.gz`/`.tar.xz`/`.tar` archives or unpacked folders on
  a game's Mods page. A popup shows what the mod adds and skips a single wrapping folder.
- Replaced game files are backed up; mods can be switched off and on, reordered (later mods win
  when files clash), renamed and removed, and the game's own files come back.
- Paths are matched ignoring case, archives can't write outside the game folder, FOMOD
  installers get a warning, and new mod-loader DLLs a mod brings are pointed out.

## [0.7.0]

- **Proton options** (Wine options for Wine games) on every game page: winecfg, runtimes through
  winetricks, the prefix folder, per-game environment variables and DLL overrides.
- **Mods** on every game page: open the game folder, run any program in the game's prefix, extra
  launch options shown as Play buttons, and one-click switches for the mod-loader DLLs found
  next to the game (dinput8, winhttp, version, dxgi…), which Wine otherwise ignores.
- The game page's buttons sit in two columns when there's room.
- Tools run in a prefix log to `<game>-tools.log`, don't count as playtime, and Ctrl+K stops them.

## [0.6.0]

- New look: a top bar with the program badge, square borders, uppercase section headers, and a
  status bar with a key-hint line.
- Themes are now entropy (default), emerald, cobalt, amber, amethyst and mono, with
  hand-picked 256-colour fallbacks (`PLAY_KILLER_COLORS` overrides the detection). Crimson and
  Ocean settings carry over as entropy and cobalt.
- **Categories:** custom labels, several per game, set in the game form and managed in
  Options › Categories… (create, rename, reorder, delete).
- **Desktop side menu:** games listed by category beside the grid; every group can be folded
  (all unfolded by default, folds are remembered). F3 / Ctrl+B or the top-bar button hides it.
- **10-foot category tabs:** a tab row above the grid, switched with LB / RB.
- New application icon, installed by the Arch package and `install.sh`.

## [0.5.1]

- Fixed 32-bit Windows programs (most installers) failing on systems without 32-bit libraries
  (`lib/ld-linux.so.2: could not open`, exit code 1). With GE-Proton 10 and newer, play_killer
  now turns on Proton's WoW64 mode automatically. With older builds it stops before launching
  and explains the options. The same error in a log is explained too.
- Fixed GE-Proton installers failing with exit code 1 and
  `err:steam:run_process Failed to create process`. Installers, and programs that ask for
  administrator rights, now start directly in the prefix (Proton's `runinprefix`) instead of
  through Proton's Steam helper. New Proton prefixes are created first, in a time-limited step.
- Games that hit that error are retried directly at once, and that is remembered per game.
- The error explanation now translates the helper's Windows error code (740, 2/3, 5, 193…).
- `STEAM_COMPAT_INSTALL_PATH` is set for Proton launches, as Steam and umu do.

## [0.5.0] — first public release

- Release packaging: Arch PKGBUILD that builds from the tagged source, portable tarball script,
  GitHub workflows for checks and releases.
- License compliance: `THIRD_PARTY_LICENSES.md` (all Rust crates plus the C libraries compiled
  into the binary), shipped in every package; `cargo deny` license/advisory checks.
- Code formatted with rustfmt and lint-clean (clippy) in all build variants.

## [0.4.4]

- Detects the CPU architecture of every Wine/Proton build (x86-64, ARM64…). Builds for another
  CPU are listed in their own "won't run on this PC" section, downloads are split the same way,
  and launching or saving a game with an incompatible build gives a clear error.

## [0.4.3]

- **Installed Wine/Proton** view: every detected build with source, size and the games using it,
  with safe removal (system Wine and Steam-managed Proton are locked).

## [0.4.2]

- Explains "Exec format error" (wrong CPU, 32-bit binaries on kernels without IA32 emulation,
  damaged files) and checks 32-bit support before launching.
- New Wine prefixes are created in a separate, time-limited step (no more endless
  "updating configuration"); Mono/Gecko prompts are skipped there.
- Stop for running games (■ STOP) and installers (Ctrl+K).

## [0.4.1]

- Fixes GE-Proton exiting immediately with code 1 when `python-filelock` isn't installed
  (built-in fallback).
- Pre-launch checks (permissions, ownership, noexec/FAT/NTFS mounts, prefix type, display) and
  plain-English explanations of failed launches; "View last log" on the game page; detailed
  log headers.

## [0.4.0]

- Per-game in-game controller remapping: virtual Xbox 360 pad, keyboard and mouse via uinput;
  buttons, combos, turbo/toggle, shift layer, sticks, triggers, trackpads, gyro; templates;
  live output preview. Separate **Launcher menu** and **In-game** controls tabs.

## [0.3.0]

- SDL3 controller backend with support for the 2026 Steam Controller (both trackpads, rear
  buttons, QAM, stick/grip touch); legacy SDL2 backend kept as a build option; udev rules.

## [0.2.0]

- Remappable launcher controls (keyboard and controller) with presets, touchpad gestures, rear
  paddles and analog tuning.

## [0.1.0]

- Initial version: library grid with imgcat/ASCII art, desktop and 10-foot UIs, mouse, keyboard
  and controller input, Wine/Proton detection, installers, GE-Proton/Wine-GE/Kron4ek downloads,
  SteamGridDB covers, themes, portable mode.
