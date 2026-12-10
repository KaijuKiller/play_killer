# play_killer

A terminal game & application launcher for running Windows programs on Linux through **Wine** or **Proton**, and Linux programs, AppImages and Flatpak apps such as emulators. It's written in Rust with [ratatui](https://ratatui.rs) + crossterm, and it has two UIs: a desktop UI and a 10-foot (TV) UI. You can drive it with the keyboard, the mouse, or a game controller (SDL3, including the 2026 Steam Controller).

It never connects to a game store: you add your own installers and executables.

![play_killer's desktop UI: the side menu lists games by category, the grid of the selected category beside it](docs/screenshots/desktop.png)

*The desktop UI in the entropy theme. More screenshots below.*

## Features

- **Library grid.** Each game shows its name next to an icon. You can switch to **game boxes** (cover art) in Options.
- **Categories.** Give games your own labels (Favorites, RPG, Co-op…); a game can have several. Pick them with **Categories** when adding or editing a game, and create, rename, reorder or delete them in Options › Categories….
- **Sorting, recently played and hidden games.** Options › *Sort games by* lists games by name, last played, most played or recently added. **Recently played** (in the side menu and the 10-foot tabs) shows the last 12 games you played. **Hide from library** on a game's options page keeps a game but takes it out of every list; **Hidden** shows those games, and **Show in library** brings one back.
- **Update check (off by default).** Options › *Check for updates* asks GitHub once a day whether a newer play_killer has been released and says so (with the release's link). It doesn't download or install anything; update the way you installed.
- **Side menu (desktop UI).** Every game is listed on the left, grouped under All games, each category and Uncategorized. Click a heading or press Enter on it to fold or unfold that group (all are unfolded at first); **[ ]** step through categories, **F3** or **Ctrl+B** hides the menu. The grid beside it shows the chosen group.
- **Category tabs (10-foot UI).** A tab row above the grid; **LB / RB** switch tabs.
- **Images through `imgcat`** (the iTerm2 inline-image protocol) when the terminal supports it: iTerm2, WezTerm, Konsole, mintty, Rio, Tabby, Hyper…
  If the `imgcat` program is installed, play_killer uses it to encode the images. Otherwise a built-in encoder writes the same protocol.
  Terminals that can't show images get **coloured ASCII art** instead. Games without art get a generated ASCII placeholder.
- **Add games or installers.** Pick an `.exe`/`.msi` with the built-in file browser and choose any detected Wine or Proton build.
  An installer runs in its own prefix. When it finishes, play_killer scans the prefix and asks which installed `.exe` the Play button should launch.
- **Linux programs & emulators.** Choose **Linux** as the runner to add a Linux program, an AppImage or a Flatpak app. Installed emulators (RetroArch, Dolphin, DuckStation, PCSX2, RPCS3, Cemu, Ryujinx, xemu and more) and other Flatpak apps and AppImages are listed to pick from. Each emulator game can be its own library entry, and a whole folder of games can be added at once (see below).
- **Saves.** The **▣ Saves** button (top right, and on each game's page) lists every game's save folders and backs them up as `.zip` files: by hand, for all games at once, or automatically after each session. Restoring a backup first backs up what's there. Emulators' memory cards and save states are known; Wine/Proton games' save folders are found after you play (see below).
- **Game page.** It shows a short description, playtime and last played date, with a large rectangular **PLAY** button, any extra launch options, and buttons for **Proton options** (Wine options for Wine games), **Mods**, **Saves**, the controller profile, the last log and **Uninstall**.
- **In-game menu (off by default).** With Options › *In-game menu (Guide button)* on, the controller's Guide button opens a menu over a game running through Gamescope: resume, volume, mute, sound output, microphone and close the game (see [In-game menu](#in-game-menu-guide-button)).
- **Proton options & Mods** per game: environment variables, DLL overrides, winecfg, runtimes through winetricks, extra launch options, running other programs in the game's prefix, and one-click switches for mod loaders (see below).
  Uninstall can also delete the prefix, but only for prefixes play_killer created. With SteamGridDB enabled there's also a **Customize Cover** button.
- **⚙ Options** (the red gear button, top right):
  - Default UI: Desktop / 10-foot. **F2** (or the controller's Back/Select button) switches between them any time.
  - Library display: Icons + names / Game boxes
  - Color theme: **entropy** (red on near-black, the default), emerald, cobalt, amber, amethyst, mono, **terminal** (your terminal's own colours), **contrast** (high contrast) and **no-color**, plus your own themes (see [Themes](#themes)). On terminals that don't announce 24-bit colour (`COLORTERM`), hand-picked 256-colour values are used; `PLAY_KILLER_COLORS=256` or `truecolor` overrides the detection.
  - Side menu (desktop): Shown / Hidden
  - **Categories…**: create, rename, reorder and delete categories
  - Images: Auto / Force imgcat / ASCII art
  - **Proton downloads**: turning it on adds a **↓ Proton** button next to Options. From there you can download GE-Proton, Wine-GE or Kron4ek Wine builds straight from GitHub releases. Progress bars appear in the library grid panel.
  - **SteamGridDB covers**: turning it on adds **Customize Cover** to each game page (needs a free API key from steamgriddb.com → Preferences → API). You can browse covers and icons for a game and apply one. With the key set, games you add get a cover automatically: play_killer looks up the game's name and uses the top-rated cover, only when the name clearly matches (otherwise the game keeps the default art). **Covers for new games** turns this off, and **Fetch missing covers** looks up every game without one, for example a library added before you entered the key. Without a key nothing is looked up or downloaded.
  - Controller on/off, default runner, rescan runners
  - **In-game menu (Guide button)**: off by default (see [In-game menu](#in-game-menu-guide-button))
  - **Gamescope (10-foot UI)**: on by default; games started from the 10-foot UI run through Gamescope when it's installed
  - **Installed Wine/Proton…**: see and remove installed versions (see below)
  - **Controls & presets…**: an input mapping screen (see below)

## Installing

Download the files from the project's [GitHub Releases](https://github.com/KaijuKiller/play_killer/releases) page.

Every build is for 64-bit PCs (x86-64) and 64-bit ARM (aarch64, e.g. a Raspberry Pi 4 or 5 with the 64-bit Raspberry Pi OS). The packages also install a udev rule and the `uinput` module setting used for controller access and in-game remapping; log out and back in once after the first install.

**Debian, Ubuntu, Linux Mint, Pop!_OS, Raspberry Pi OS** (Debian 11+ / Ubuntu 20.04+):

```bash
sudo apt install ./play-killer_<version>-1_amd64.deb
```

(`…_arm64.deb` on ARM.)

**Fedora, openSUSE** (and other RPM distributions):

```bash
sudo dnf install ./play_killer-<version>-1.x86_64.rpm
```

openSUSE: `sudo zypper install --allow-unsigned-rpm ./play_killer-<version>-1.x86_64.rpm`. Fedora Atomic (Silverblue, Kinoite, Bazzite): `rpm-ostree install ./play_killer-<version>-1.x86_64.rpm`, then restart. On ARM use the `.aarch64.rpm`.

**Arch Linux, Manjaro, EndeavourOS, CachyOS:**

```bash
sudo pacman -U play_killer-<version>-1-x86_64.pkg.tar.zst
```

To build it yourself (x86-64 or aarch64), download `PKGBUILD` from the release and run `makepkg -si` in its folder; that build links Arch's `sdl3` package.

**Portable build** (any distribution with glibc 2.31 or newer, including SteamOS, NixOS with nix-ld, and immutable systems):

```bash
tar xzf play_killer-<version>-x86_64-portable.tar.gz
```

```bash
cd play_killer-<version>-x86_64 && ./play_killer
```

(`…-aarch64-portable.tar.gz` on ARM.) SDL3 is built in. Run `./install.sh` to install it for your user, and `./install.sh --udev` once for controller access and remapping.

To actually run Windows games you also need Wine (from your distribution's packages) or a Proton build. You can download those from inside play_killer: turn on Options › Proton downloads.

### 64-bit ARM (Raspberry Pi 4/5 and other ARM computers)

play_killer itself, Linux programs, Flatpak apps and emulators run natively. Windows games need an x86-64 Wine or Proton build (GE-Proton from the ↓ Proton menu works), started through an x86 emulator:

- **[FEX-Emu](https://fex-emu.com)** (recommended): on Ubuntu, `sudo add-apt-repository ppa:fex-emu/fex`, install `fex-emu-armv8.2` (Raspberry Pi 5) or `fex-emu-armv8.0` (Pi 4), then run `FEXRootFSFetcher` once.
- **[Box64](https://github.com/ptitSeb/box64)**: add Box86 for 32-bit Windows programs that don't use WoW64.

play_killer finds the emulator when it is registered with the kernel (binfmt_misc), which both set up when installed from packages, and then lists x86-64 builds under "this PC". Proton needs that registration; a Wine runner also works through a `box64` or `FEXInterpreter` found on `PATH`. GE-Proton 10 and newer runs in WoW64 mode, so 32-bit programs need no extra libraries. Expect lower performance than on an x86 PC, and pick light games: a Raspberry Pi's GPU is the limit for most Windows games.

## Building

Controller input uses **SDL3**. SDL3 is required for the 2nd-generation (2026) Steam Controller, and it also covers everything SDL2 handled.

Link against the system SDL3:

```bash
sudo pacman -S sdl3        # Debian 13+/Ubuntu 25.04+: libsdl3-dev · Fedora/openSUSE: SDL3-devel
cargo build --release
```

Or build SDL3 from source and link it statically. This is a portable binary, and the build needs cmake plus the X11/udev headers:

```bash
cargo build --release --features static-sdl
```

Legacy SDL2 backend:

```bash
cargo build --release --no-default-features --features controller-sdl2
```

No controller support:

```bash
cargo build --release --no-default-features
```

SDL2 and SDL3 export the same C symbols, so a single binary contains one or the other. SDL3 is the default. On Arch, the `sdl2` package is itself `sdl2-compat` running on SDL3.

### Controller permissions

SDL reads Valve and Sony controllers directly through hidraw. That's how touchpads, rear paddles and the new Steam Controller's wireless dongle work. The .deb, .rpm and Arch packages install `/usr/lib/udev/rules.d/70-play-killer-controllers.rules`, which grants this (and `/dev/uinput` access for in-game remapping) to the logged-in user. The portable build ships the same rule; install it with `./install.sh --udev`.

## Controls

| Action | Keyboard | Mouse | Controller |
|---|---|---|---|
| Move | arrows / hjkl, Tab | hover + scroll wheel | D-pad / left stick |
| Open / press | Enter, Space | click (desktop UI: click to select, click again to open) | A, touchpad click |
| Back | Esc | right click, ◀ Back | B |
| Options | O | ⚙ Options | Start |
| Proton downloads | P | ↓ Proton | Y |
| Add game | A | + Add Game | — |
| Edit game | E | — | X |
| Search | / | / Search | — |
| Customize cover | C | Customize Cover | — |
| Switch tabs / categories | ← → / [ ] | click tab or side menu heading | LB / RB |
| Show / hide side menu (desktop) | F3, Ctrl+B | ◂ / ☰ in the top bar | — |
| Game page: Proton options / Mods | [ ] | the buttons | LB / RB |
| Stop an installer or tool | Ctrl+K | Stop on the game page | — |
| Toggle 10-foot / desktop | F2, Ctrl+T | — | Back / Select |
| Quick play (launch selected game) | F9 | — | (bind one, e.g. a rear paddle) |
| Quit | Q, Ctrl+C | — | — |

These are the defaults. Everything except Ctrl+C can be remapped in **Options › Controls & presets**.

In the desktop UI, ← from the leftmost grid column moves into the side menu and → returns to the grid.

Text boxes (search, names, paths, arguments…) get an **on-screen keyboard** as soon as you press a controller button while one is open: D-pad or left stick to move, A types the key, B deletes (or cancels an empty box), X types a space, Y switches case and Start accepts. Typing on a keyboard hides it again. These buttons are fixed and not remappable.

![The 10-foot UI with category tabs above the game boxes](docs/screenshots/tenfoot.png)

![Choosing a game's categories](docs/screenshots/categories.png)

![The built-in themes: entropy, emerald, cobalt, amber, amethyst, mono, terminal, contrast and no-color](docs/screenshots/themes.png)

## Themes

Options › *Color theme* switches themes with ←/→. Options › *Edit themes…* opens the Themes screen:

- **Enter** on a theme uses it; **New theme** makes an editable copy of the current one.
- A custom theme's colours are listed below it. Enter types a colour; ←/→ makes it lighter or darker. A preview of the launcher in the theme sits beside the list, and *Readability* warns about colour pairs that are hard to read (WCAG contrast below 4.5:1 for text, 3:1 for bold labels, hints and markers).
- **Del** deletes a custom theme.

Custom themes are plain files, `~/.config/play_killer/themes/<name>.theme`, so they can be written by hand and shared:

```
base = cobalt          # missing colours come from this built-in theme (default: entropy)
accent = #e0603a       # #rrggbb or #rgb
selection = black      # or a terminal colour: default, red, bright-blue, dark-gray…
line = 240             # or a 256-colour index
```

The colour names are `background`, `surface`, `text`, `dim`, `highlight`, `line`, `accent`, `bright`, `on_accent`, `dark`, `mid`, `selection`, `border`, `danger` and `ok`; a file written by play_killer lists all of them with what they colour. *Read theme files again* picks up changes made by hand.

The **terminal** theme uses the 16 colours your terminal defines, so it follows the terminal's own colour scheme (light or dark). The **no-color** theme draws without colours, marking selections and bars in reverse video and accents in bold; it is used automatically when the [`NO_COLOR`](https://no-color.org) environment variable is set.

![The Themes screen: the theme list, a custom theme's colours and a live preview](docs/screenshots/themes-editor.png)

## In-game controller remapping (Options › Controls › *In-game*)

play_killer can remap your controller **inside games**. You can give each game its own profile, and games without one use the **global default**. Open the editor from the **In-game** tab of the Controls screen, or with **Controller profile** on a game's page.

**How it works:**
- When you press Play, play_killer starts a small helper (`play_killer --mapper`). It reads your real controller through SDL3 and creates virtual devices with Linux **uinput**: a virtual **Xbox 360 controller**, a **keyboard** and a **mouse**.
- The game only sees the virtual pad:
  - `SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT` hides the real pad from SDL, Wine's winebus and Proton.
  - Proton's direct HID access is turned off.
  - Plain-Wine prefixes get `DisableHidraw` set once.
- Rumble from the game is forwarded to your controller.
- The helper and its devices disappear when the game exits.

**What a profile can do:**
- **Buttons:** every physical button can output gamepad buttons, keyboard keys, mouse buttons or the wheel. That includes the rear paddles, QAM/Misc, both trackpad clicks, and stick/grip touch.
  - Outputs can be **combos** (e.g. Ctrl + S).
  - Bindings can be **turbo** or **toggle**.
  - A **shift-layer button** (e.g. a rear paddle) switches every button to an alternate set while held.
- **Sticks:** each stick can drive the left or right virtual stick, the **mouse**, **4 keys** (WASD) or the scroll wheel. Deadzone, sensitivity, response curve and invert are adjustable.
- **Triggers:** analog, or a soft-pull binding at an adjustable point plus a separate full-pull binding.
- **Trackpads** (left and right): mouse, scroll wheel, right stick, or 4 directional regions.
- **Gyro:** mouse or right-stick output.
  - On always, while a button or trigger is held, toggled, or off while held (ratchet).
  - Horizontal from yaw or roll, with separate horizontal and vertical speed, invert and deadzone.
- **Templates:** Gamepad, Gamepad + gyro aim, Keyboard & mouse (WASD + mouse look + gyro aim on LT), Southpaw.

**Toggles in the editor:**
- **Remapping (all games)** turns the whole feature off.
- **This profile: Disabled** lets one game use the raw controller.
- **Virtual pad: Off** is for keyboard & mouse–only games, so the game sees no gamepad at all.

The **Output preview** panel runs the profile live against your controller, so you can test it without starting a game.

**Requirements:**
- `/dev/uinput` access. The packages' udev rule grants it, and also loads the `uinput` module. For the portable build, run `./install.sh --udev`.
- If the helper can't start, the game still launches with the real controller and play_killer tells you why.
- Profiles are stored in `~/.config/play_killer/game_profiles/` (`default.json` plus one file per game).

## In-game menu (Guide button)

![The in-game menu over a game: resume, volume, mute, sound output, microphone and close game](docs/screenshots/ingame-menu.png)

Switch on Options › **In-game menu (Guide button)** (it's off by default) and press the controller's **Guide** button (the Xbox / PS / home button) while a game runs. A menu opens over the game, even in full screen:
- **Resume**: closes the menu (so do **B** and **Guide**).
- **Volume** (←→ in steps of 5, up to 150%) and **Mute**.
- **Sound output** and **Microphone**: ←→ switches the device; playing sound and recording move to it too.
- **Close game**: press **A** twice. The game is stopped the same way as **Stop** on its page.

Only the Guide button opens it; there are no other shortcuts and no button combinations.

**It needs Gamescope.** The menu is drawn by a small helper started inside Gamescope (`play_killer --overlay`), as Gamescope's external overlay, which is what lets it sit above a full-screen game. So:
- Games started from the **10-foot UI** run through Gamescope by default when it's installed (Options › **Gamescope (10-foot UI)**).
- Games started from the **desktop UI** use Gamescope only if you switch it on for that game (Proton options › *Gamescope*).
- Without Gamescope, pressing Guide shows a note saying so instead.

Sound is changed with `pactl`, which works with PipeWire (through `pipewire-pulse`) and PulseAudio. It comes in `pulseaudio-utils` on Debian, Ubuntu and Fedora and in `libpulse` on Arch.

Things to know:
- While a game is running, the controller no longer moves play_killer's own menus behind it.
- With [in-game remapping](#in-game-controller-remapping-options--controls--in-game) on, the game doesn't see the Guide button or anything pressed while the menu is open. Without remapping, the game also sees those presses, as it would with any overlay.
- **Steam also uses Guide.** If you start play_killer games from Steam (or Steam runs in the background with Steam Input on for your controller), Steam's own overlay opens too. Turn one of them off, or start the game from play_killer.

## Controls & presets (Options › Controls › *Launcher menu*)

These are the controls for navigating play_killer itself; they're kept separate from in-game controls. Every launcher command (Up/Down/Left/Right, Select, Back, Quick play, Options, Proton menu, Add, Search, Edit, Uninstall, Custom cover, tab/page navigation, UI toggle, Quit) has **2 keyboard slots and 3 controller slots**.

- **Rebind:** select a cell and press Enter / A, or click it. Then press the key or controller input you want within 5 seconds. Esc or a click cancels.
- **Clear:** Del / X on the cell, or right-click it.
- If an input is already used by another command, it moves to the new command, and the toast tells you where it came from.
- Cells flash green when their input is pressed, and the **live input** panel shows the controller name, the last input, the buttons being held, and finger positions on the touchpad.

**Bindable controller inputs:**
- face buttons, shoulders, triggers, both sticks (each direction) and stick clicks
- D-pad, Back/Create, Start/Options, Guide/PS, and Misc (DualSense mic, Xbox Share)
- **rear buttons / paddles P1–P4**: Steam Controller (2026) and Steam Deck R4/L4/R5/L5, DualSense Edge back buttons and Fn keys, Xbox Elite paddles, original Steam Controller grips
- **touchpad** (DualSense / DualShock 4, or the left trackpad on the Steam Controller (2026) and Steam Deck): click (whole pad or split into left/right halves), tap, two-finger tap, and swipe up/down/left/right
- **right trackpad** (Steam Controller (2026) and Steam Deck): click, tap, and swipe up/down/left/right. In the default preset, right-pad swipes page up/down and switch tabs.
- QAM / Misc, plus capacitive stick touch and grip touch on Steam hardware (Misc 3–6)

**Tuning, saved with each preset:**
- stick deadzone, trigger threshold, and repeat delay/rate
- touchpad click mode, swipe style (continuous *scroll* or one-shot *flick*), swipe distance, and taps on/off
- whether SDL drives Steam Controller / Steam Deck directly (HIDAPI) or leaves them free for other programs

**Presets:**
- Built-in: *Default*, *Nintendo layout* (A/B and X/Y swapped), *Rear buttons* (paddles bound to Quick play / Search / paging, split touchpad), and *Southpaw* (right stick navigates).
- **Save as…** stores your current mapping as a named preset in `~/.config/play_killer/controls/`. **Presets ▾** loads one, **Delete preset** removes a custom one, and **Reset** reverts unsaved edits.
- The mapping you're using is always kept in `~/.config/play_killer/controls.json`.

On this screen the arrow keys, Enter, Esc, Tab and Del always work, even if you've remapped them, so a bad mapping can always be undone. Ctrl+C always quits.

> In-game remapping and Steam Controllers / the Steam Deck need udev access to their HID devices (see *Controller permissions* above). If another program already holds the controller, close it, or set *Steam Ctrl / Deck* to "Other apps".

## Managing installed Wine & Proton

The **Installed** tab lists every Wine and Proton build play_killer can use: system Wine, its own downloads, Steam's `compatibilitytools.d`, `steamapps/common`, Lutris and Heroic. Open it from **⚙ Options › Installed Wine/Proton…**, which works even with Proton downloads off, or as the last tab of the ↓ Proton screen. Each entry shows its type, where it came from, its size on disk, and how many games use it, with the full path and those games' names underneath.

**CPU architecture:**
- play_killer detects which CPU each build is made for, by reading its `wineserver`/`wine` binaries. Builds for this PC are listed first; builds for another CPU (e.g. an ARM64 Proton on an x86-64 PC) get their own red *"won't run on this PC"* section.
- Downloads in the ↓ Proton menu are split the same way, and downloading a build for another CPU asks first.
- Trying to launch or save a game with an incompatible build stops with a clear message instead of an "Exec format error". New games default to a compatible build.

**Removing a build:** select it and press **Enter / X / Del**, or click it twice.
- The confirmation defaults to *Cancel*, and lists any games that use the build. Those games will ask you to pick another runner.
- Only builds directly inside a known runner folder can be removed: play_killer's own, Steam's `compatibilitytools.d`, Lutris or Heroic. A symlinked build only loses its link.
- System Wine (remove it with pacman) and Valve's Steam-managed Proton (uninstall it in Steam) are shown but locked.
- A build that a running game or installer is using can't be removed until it stops.

## Linux programs & emulators

Besides Wine and Proton builds, the **Runner** row of the add/edit form has **Linux (native)** as its last choice (press ← from the first build to get there). It runs:
- a Linux **program or script**, started directly;
- an **AppImage** (it must be executable: `chmod +x`; most AppImages also need FUSE 2 from your package manager);
- a **Flatpak app**: the program is `flatpak` and the arguments start with `run <app id>`, e.g. `run org.DolphinEmu.dolphin-emu`.

With Linux chosen, **Enter on Program** lists what's installed:
- **Emulators** play_killer knows, marked ◆, whether they're Flatpaks, installed with your package manager or AppImages: RetroArch (many systems, through its cores), Dolphin (GameCube, Wii), DuckStation (PlayStation), PCSX2 (PlayStation 2), RPCS3 (PlayStation 3), PPSSPP (PSP), Flycast (Dreamcast, NAOMI, Atomiswave), Cemu (Wii U), Ryujinx (Switch, the Ryubing release), xemu (Xbox), Azahar (3DS), melonDS (DS), mGBA (Game Boy, Game Boy Color, Game Boy Advance) and DOSBox Staging (DOS). play_killer finds the ones you've installed; it doesn't install emulators.
- **Other Flatpak apps**, and **AppImages** in `~/Applications`, `~/AppImages`, `~/Apps`, `~/bin`, `~/.local/bin` and `~/Downloads`.
- **Browse for a program or AppImage…** for anything else.

![Picking an installed emulator or app](docs/screenshots/app-pick.png)

Picking one fills in the program, the arguments and the name. Add more arguments after them, for example a game to start (`-batch -- '/roms/My Game.chd'` for DuckStation). Linux entries get the library, categories, covers, playtime, extra launch options, environment variables (on their **Linux options** page), in-game controller remapping and the logs like any game. Prefixes, DLL overrides, winecfg and winetricks don't apply to them.

Before starting, play_killer checks that the program exists and is executable, that a Flatpak app is installed, and that it isn't a Windows program. If one stops right away, it explains common causes such as a missing library or FUSE.

### Emulator games

With a known emulator chosen, the form gets two more rows:
- **Game file**: Enter picks a disc image or ROM (only the kinds that emulator opens are listed). The entry then starts that game, and its name follows the file: `Legend of Zelda, The - Twilight Princess (USA) [!].rvz` becomes *The Legend of Zelda - Twilight Princess*. Left empty, the entry opens the emulator itself.
- **Many games**: Enter picks a folder, and every game in it (and up to three folders deep) is listed with a tick box, to add as one entry each, optionally filed under a category for the system. Games already in the library aren't listed again.

![A game file for DuckStation](docs/screenshots/form-emulator.png)

![Adding a folder of games](docs/screenshots/rom-scan.png)

The folder scan:
- lists a `.cue`, `.gdi` or `.m3u` once, not the track or disc files it refers to;
- makes the discs of a multi-disc game (`(Disc 1)`, `(Disc 2)`…) one entry that starts disc 1; change discs from the emulator's menu, or make an `.m3u` playlist of them and add that instead;
- keeps the region in the name when two releases of one game would otherwise look the same, e.g. *Ridge Racer (USA)* and *Ridge Racer (Europe)*.

The game starts with the emulator's own options for that:

| Emulator | Started as | Game files |
|---|---|---|
| Dolphin | `-b -e <file>` | .iso .gcm .gcz .rvz .wbfs .wia .ciso .tgc .dol .elf .wad |
| DuckStation | `-batch -fullscreen -- <file>` | .cue .chd .m3u .pbp .iso .img .ecm .mds .bin .exe .psexe |
| PPSSPP | `--fullscreen <file>` | .iso .cso .chd .pbp .elf .prx |
| Flycast | `<file>` | .cdi .gdi .chd .cue .m3u .zip .7z .lst |
| PCSX2 | `-batch -fullscreen -- <file>` | .iso .chd .cso .zso .gz .cue .m3u .elf .mdf .bin |
| RPCS3 | `--no-gui <file>` | .iso .bin (a game's `EBOOT.BIN`) .self .elf |
| Cemu | `-f -g <file>` | .wua .wud .wux .rpx .elf |
| Ryujinx | `--fullscreen <file>` | .nsp .xci .nca .nro .nso |
| xemu | `-full-screen -dvd_path <file>` | .iso .xiso |
| Azahar | `<file>` | .3ds .3dsx .cci .cxi .app .elf .axf |
| melonDS | `-f <file>` | .nds .dsi .srl .zip .7z |
| mGBA | `-f <file>` | .gba .gbc .gb .sgb .zip .7z |
| DOSBox Staging | `-fullscreen <file>` | .exe .com .bat |
| RetroArch | `-f <file>` | .nes .fds .sfc .smc .gb .gbc .gba .md .gen .smd .sms .gg .32x .pce .n64 .z64 .v64 .nds .a26 .a78 .lnx .ws .wsc .ngp .ngc .vb .zip .7z .chd .cue .iso .m3u |

RetroArch also needs to know which core runs a game: put `-L` and the core's name in the **Arguments** before adding the game file (or before **Many games**, so every game in the folder gets it), e.g. `-L snes9x` or `-L mupen64plus_next`. play_killer stops with an explanation if it's missing. For several systems, add the folder once per core, choosing a different category each time.

To start a game differently, put `{rom}` in the **Arguments** where the file should go; the arguments are then used as they are (e.g. `run org.DolphinEmu.dolphin-emu -e {rom}` without batch mode). A Flatpak emulator is also given read access to the game file's folder (`--filesystem=<folder>:ro`), which its sandbox may otherwise hide. Launch options that use the same emulator start the same game file.

Every entry for an emulator shares that emulator's memory cards and save states, and one set of backups (see [Saves & backups](#saves--backups)).

## Saves & backups

**▣ Saves** in the top bar opens every game's saves. It shows where backups go (change it with Enter), how many automatic backups to keep per game (←→, 10 by default; ones made by hand are never removed), **Back up all games now**, and each game with its save locations, their size and the last backup. Enter on a game, or **Saves** on its page, opens that game's saves.

![Every game's saves](docs/screenshots/saves.png)

A game's saves page lists:
- **Save locations.** Each is marked by where it came from:
  - *emulator*: known folders for emulators added as Linux programs, inside the Flatpak sandbox (`~/.var/app/<id>/…`) or in `~/.config` / `~/.local/share`:

    | Emulator | Saved |
    |---|---|
    | Dolphin | `dolphin-emu/GC` (memory cards & saves), `dolphin-emu/Wii` (NAND saves), `dolphin-emu/StateSaves` |
    | DuckStation | `duckstation/memcards`, `duckstation/savestates` |
    | PPSSPP | `ppsspp/PSP/SAVEDATA`, `ppsspp/PSP/PPSSPP_STATE` |
    | Flycast | `flycast` (VMU saves & save states) |
    | PCSX2 | `PCSX2/memcards`, `PCSX2/sstates` |
    | RPCS3 | `rpcs3/dev_hdd0/home/00000001/savedata` |
    | Cemu | `Cemu/mlc01/usr/save` |
    | Ryujinx | `Ryujinx/bis/user/save` |
    | xemu | `xemu/xemu` (the hard drive image holds the saves) |
    | Azahar | `azahar-emu/sdmc` (SD card), `azahar-emu/states` |
    | RetroArch | `retroarch/saves`, `retroarch/states` |

    melonDS, mGBA and DOSBox Staging keep saves next to the game file or inside the game's folder by default: add that folder with **+ Add save folder…**.

  - *found*: for Wine and Proton games, play_killer looks at the prefix's `Documents`, `Saved Games` and `AppData` folders before and after each session, and adds the game folders that changed (skipping caches, shader caches, logs and crash dumps).
  - *added*: **+ Add save folder…** picks one yourself, for example a save folder inside the game's own folder.

  Enter opens a location in your file manager. Del (or E › Remove) stops backing it up; its files aren't touched.
- **Backups.** **Back up now**, **Back up after playing** (on by default; it runs when a game closes after at least a few seconds) and every backup, newest first. Enter on one restores it, after asking. Restoring replaces each save location with the backup's copy, after saving what was there in a *before a restore* backup. Del (or E › Delete) deletes a backup.

![A game's saves and backups](docs/screenshots/game-saves.png)

Backups can't be made or restored while the game runs. Each backup is a zip with one numbered folder per location and a `manifest.json` that records where each came from, so you can also unpack one by hand.

An emulator's memory cards and save states hold all its games' saves, so all the library entries for one emulator share one set of backups (in `saves/emulator-<name>`, with `-flatpak` for a Flatpak, whose folders differ). The Saves screen lists the emulator once, e.g. *DuckStation (Flatpak) · 12 games*; playing any of its games adds to the same backups, and none can be backed up or restored while one of them runs. A folder you add to one of its entries is included in that entry's backups, and only restored through that entry.

## Proton options & Mods (on each game's page)

Two buttons on a game's page open its settings. **[ ]** (LB / RB on a controller) switch between them. Everything here applies to that game only.

![A game's Proton options: performance & overlay, shortcuts, tools, environment variables and DLL overrides](docs/screenshots/gameopts.png)

**Proton options** (called **Wine options** for games that use plain Wine, and **Linux options** for Linux programs) start with **Performance & overlay**, three switches for programs the game is started through (each must be installed; play_killer says how if it isn't):
- **GameMode** (`gamemoderun`): asks the system for full CPU/GPU performance while you play.
- **MangoHud**: an overlay with the frame rate, frame times and CPU/GPU load. A Flatpak app gets it through the `org.freedesktop.Platform.VulkanLayer.MangoHud` Flatpak extension instead of the `mangohud` program.
- **Gamescope**: runs the game in its own compositor, for scaling, frame limits or HDR. **Gamescope options** are `-f` (full screen) unless you change them, e.g. `-f -W 2560 -H 1440 -r 60`. With MangoHud also on, the overlay runs inside Gamescope (`--mangoapp`).

They apply to the game and its launch options, not to installers, winecfg or other tools. The game's log shows the full command.

The rest of the page (Wine and Proton games):
- **Run winecfg**: Wine's own settings for the game's prefix (Windows version, per-DLL overrides, drives, audio).
- **Install runtimes…**: tick Visual C++ runtimes, `d3dcompiler_47`, `d3dx9`, XACT, .NET, XNA, PhysX or the core fonts and play_killer installs them into the prefix with [winetricks](https://github.com/Winetricks/winetricks) (it must be installed with your package manager). A Proton prefix has to exist first, so start the game or winecfg once.
- **Open prefix folder**: the prefix's `drive_c` in your file manager.
- **Environment variables**: `NAME=value` pairs added to every launch, e.g. `DXVK_ASYNC=1`, `PROTON_ENABLE_WAYLAND=1`, `PROTON_USE_WOW64=0`.
- **DLL overrides**: which copy of a DLL Wine loads: the game's, Wine's, either first, or none (`WINEDLLOVERRIDES`). ←→ changes the mode.

![A game's Mods page: installed mods, launch options and the mod-loader DLLs found next to the game](docs/screenshots/mods.png)

**Mods**:
- **Open game folder**, where most mods are copied to.
- **Run a program in this prefix…**: a mod manager, patcher or a mod's installer, with the game's Wine/Proton build, prefix and settings.
- **Installed mods**: **+ Install mod from archive…** takes a `.zip`, `.7z`, `.tar.gz`/`.tgz`, `.tar.xz` or `.tar` (e.g. a manual download from a mod site); **+ Install mod from a folder…** takes an unpacked mod (unpack `.rar` files yourself, they aren't supported). Before installing, a popup shows what the mod adds and where:
  - If everything in the archive sits in one folder (`Better Lighting/Data/…`), that folder is skipped so its contents land in the game folder. **Keep top folder** copies it as is; play_killer keeps it by default when it's a folder the game already has, such as `Data` or `BepInEx`.
  - Files are matched to the game's regardless of upper/lower case (`data/TEX.dds` replaces `Data/tex.dds`).
  - Every game file a mod replaces is backed up first. **Enter** switches a mod off and on; **E** (X on a controller) moves it up or down the load order, renames or removes it. When two mods have the same file, the one further down wins; the list shows how many of a mod's files are replaced by mods below it. Removing or switching off a mod brings back the file it replaced, from another mod or the game's backup.
  - Mods with a FOMOD installer (a mod manager's options screen) are copied as is, with a warning; pick the folders you want into a folder and install that instead.
  - Mods go into the game's folder. **Install into** picks another folder (for example a `Data` folder or a game whose program sits in a subfolder) while no mods are installed.
  - The game must not be running while mods change. Mod copies and backups live in `~/.local/share/play_killer/mods/<game>/`.

![Installing a mod: what it adds and where](docs/screenshots/mod-install.png)

- **Launch options**: other programs that start the game, such as a script extender's loader. Each one becomes an extra ▶ button under PLAY and counts towards playtime. E (X on a controller) renames one, changes its arguments or removes it.
- **Mod loaders**: many mods (ASI Loader, BepInEx, ReShade, ENB, script extenders…) work by putting a DLL such as `dinput8.dll`, `winhttp.dll`, `version.dll` or `dxgi.dll` next to the game. Wine loads its own copy of those instead, so the mod silently does nothing. play_killer lists the ones it finds next to the game: tick one to load the game's copy.

Tools started here (winecfg, winetricks, other programs) log to `<game>-tools.log`, don't count as playtime, and can be stopped with **Stop** on the game page or **Ctrl+K**. Every game log lists the variables and overrides that were used.

## Starting games from outside play_killer

Every game can be started without opening the menus:

```bash
play_killer run "Half-Life"
```

`run` takes the game's name, a part of it only one game has, or its id. It starts the game exactly like **Play** (same checks, settings, controller remapping and log), waits for it to close, adds the playtime and makes the backup after playing. If the game doesn't start, the explanation is printed and the exit code is 1. `play_killer --list` prints the library, one game per line: id, name, runner and when it was last played, separated by tabs.

The **Shortcuts** section of a game's options page uses this:
- **Add to applications menu** writes a desktop entry (`~/.local/share/applications/play_killer-<id>.desktop`) with the game's icon or cover, so it shows up in your desktop's menu and launcher. Selecting it again removes it, as does removing the game.
- **Add to Steam** adds the game to Steam as a non-Steam game, for every Steam account on the computer, with its cover as the library artwork. Steam has to be closed (it rewrites the list when it exits); the game appears when Steam starts again. Its previous list is kept as `shortcuts.vdf.play_killer-backup` next to it. In Steam's Game Mode (Steam Deck) the game then starts straight from the library. Steam's Flatpak isn't supported, as it can't start programs outside its sandbox.

Both point at the play_killer program you're running (the AppImage file itself for an AppImage), so add them again if you move it.

## Troubleshooting launches

Before starting a game or installer, play_killer checks the setup. If something will certainly fail, it stops and explains what's wrong and the exact fix. It checks for:
- **Program file:** a missing or unreadable file, or one that isn't a Windows program (no `MZ` header).
- **Runner:** a Wine binary or `proton` script that isn't executable, `python3` missing for Proton, an incomplete Proton download, or Valve's Steam-only Proton builds.
- **Prefix ownership:** a prefix owned by another user, usually after using `sudo`. The fix is `sudo chown -R $USER: <prefix>`.
- **Prefix permissions:** a prefix or parent folder you can't write to.
- **Filesystem:** a prefix on FAT/exFAT/NTFS (Wine needs a Linux filesystem), or a game, runner or prefix on a `noexec` mount.
- **Prefix type:** a prefix created by Proton but launched with plain Wine, or the reverse.
- **Session:** no graphical session (`DISPLAY` / `WAYLAND_DISPLAY` unset).

**"Exec format error" from Proton or Wine:** the kernel refused to run one of the runner's files. play_killer reads the file name from the log and checks what the file is:
- If it's a **32-bit Linux program**, your kernel has 32-bit support (IA32 emulation) turned off. play_killer also tests for this before launching, using a tiny built-in 32-bit program. You can re-enable it with the `ia32_emulation=1` boot option, or remove `ia32_emulation=0`. Or use a WoW64 build that doesn't need it: Arch's `wine` package, or a Kron4ek `…-wow64` build.
- If it's an **empty or damaged file**, delete the runner and download it again.

**Wine stuck on "updating the configuration" / creating the prefix:**
- For a new plain-Wine prefix, play_killer first runs `wineboot --init` as its own step with a 4-minute limit, shown in the library's progress area. It skips the Wine Mono/Gecko download prompts, which can hide behind that window and look like a hang. Wine offers them again if a program actually needs them.
- If setup doesn't finish in time, play_killer stops it and runs `wineserver -k`, then explains what to try.
- **Ctrl+K** stops a running installer or prefix setup. A running game's **PLAY** button becomes **■ STOP**.

**GE-Proton exiting immediately with code 1:** GE-Proton's launcher needs the Python module `filelock`, which Arch doesn't install by default (`python-filelock`). If it's missing, play_killer now supplies a small built-in replacement through `PYTHONPATH` automatically. Installing `python-filelock` works too.

**"ld-linux.so.2: could not open" / 32-bit programs won't start:** most installers, and many older games, are 32-bit Windows programs. Wine and Proton normally run those through your system's 32-bit Linux libraries. Many systems don't install those libraries (on Arch they live in the optional [multilib] repository). Heroic doesn't hit this because it runs Proton inside Valve's Steam Runtime, which brings its own. play_killer handles it like this:
- **GE-Proton 10 and newer:** play_killer detects the missing libraries and turns on Proton's WoW64 mode (`PROTON_USE_WOW64=1`), which runs 32-bit programs without them. The log header shows a `# note:` line when it does. To force the mode on or off, set `PROTON_USE_WOW64` yourself.
- **Older Proton builds and non-WoW64 Wine builds:** play_killer stops before launching a 32-bit program and explains the options. Use GE-Proton 10 or newer, or a WoW64 Wine build (Arch's `wine`, or a Kron4ek `…-wow64` download). Or install the 32-bit libraries: on Arch, enable [multilib], then install `lib32-glibc` and your lib32 graphics driver.

**GE-Proton: "err:steam:run_process Failed to create process" (exit code 1):** Proton normally starts programs through a small stand-in for `steam.exe`. That helper can't start programs whose manifest asks for administrator rights (Win32 error 740), which most installers do. The `protonfixes … skipping` and `unable to load native steamclient library` lines next to it are harmless. play_killer avoids the helper where it gets in the way:
- **Installers** always start directly in the prefix, using Proton's `runinprefix` verb, which is what Steam itself uses for tools. A new Proton prefix is created first, in its own time-limited step.
- **Games** whose manifest asks for administrator rights start directly too.
- If any other game hits this error, play_killer retries it directly at once and remembers that for the game.
- The log header shows a `# note:` line whenever a program was started directly, and the error explanation translates the helper's error code.

**When it fails anyway:**
- If a game or installer exits with an error within 30 seconds, play_killer reads its log and explains the likely cause. It recognises a missing Python module, missing 32-bit libraries, Proton's Steam helper failing to start the program, an ownership problem, a wineserver version mismatch, a broken prefix, a wrong EXE architecture, missing (32-bit) libraries, no display, Vulkan problems and permission errors. The last log lines are shown too.
- **View last log** on a game's page shows the end of its log any time.
- Every log starts with a header listing the exact command, working directory, environment and runner. That makes problems easy to reproduce in a terminal or to report.

## Where things are stored

| What | Where |
|---|---|
| Settings, library, controls | `~/.config/play_killer/{settings,library,controls}.json` |
| Library backups (the last 10, one before the first change of each session) | `~/.config/play_killer/backups/library-<time>.json` |
| Control presets | `~/.config/play_killer/controls/*.json` |
| In-game profiles | `~/.config/play_killer/game_profiles/*.json` |
| Mapper log | `~/.local/share/play_killer/logs/mapper.log` |
| Downloaded runners | `~/.local/share/play_killer/runners/{proton,wine}/` |
| Prefixes | `~/.local/share/play_killer/prefixes/<game>/` |
| Covers & icons | `~/.local/share/play_killer/{covers,icons}/` |
| Game logs (stdout/stderr) | `~/.local/share/play_killer/logs/<game>.log` |
| Save backups | `~/.local/share/play_killer/saves/<game>/*.zip`, and `saves/emulator-<name>/` for an emulator's games (changeable on the Saves screen) |

**Portable mode:** if a folder named `play_killer_data` sits next to the `play_killer` executable, everything is stored inside it (the portable download ships with one).

Other environment variables:
- `PLAY_KILLER_PREFIX_TIMEOUT=<seconds>` changes the 4-minute limit for creating a Wine prefix.
- `PROTON_USE_WOW64=0|1` overrides play_killer's automatic choice of Proton's WoW64 mode.
- `PLAY_KILLER_MAPPER_EXE=<path>` uses another binary as the in-game remapping helper (for testing).

- `PLAY_KILLER_COLORS=256|truecolor` forces the colour depth.
- `NO_COLOR=1` uses the no-color theme.
- `PLAY_KILLER_X86_EMU=fex|box64|none` overrides the x86 emulator detection on ARM.
- `PLAY_KILLER_DISTRO=arch|steamos|debian|fedora|atomic|suse|other` picks which distribution's install commands fix suggestions show.

Set `PLAY_KILLER_HOME=/some/dir` to keep all of this in one folder instead. `PLAY_KILLER_IMGCAT=1` or `0` forces image support detection on or off.

Runners are also picked up from system `wine`, Steam (`compatibilitytools.d`, `steamapps/common/Proton*`), Lutris, and Heroic's tool folders.


If `library.json` is ever damaged, play_killer keeps it as `library.json.broken-<time>`, loads the newest backup and tells you. A library saved by a newer play_killer is shown but not saved, so going back a version can't undo the newer one's changes. Changes made while another play_killer runs (for example `play_killer run` adding playtime) are picked up within a couple of seconds.

## How launching works

- **Wine:** `WINEPREFIX=<prefix> <wine> game.exe [args]`
- **Proton:** `STEAM_COMPAT_DATA_PATH=<prefix> STEAM_COMPAT_CLIENT_INSTALL_PATH=<steam dir> <proton>/proton run game.exe [args]`
- `.msi` files are run through `msiexec /i`.
- **Linux:** `<program> [args]`, or `flatpak run <app id> [args]` for a Flatpak app, started in the program's folder.

## Development

```bash
cargo test --features static-sdl
```

```bash
cargo clippy --all-targets --features static-sdl -- -D warnings
```

```bash
cargo deny check
```

`cargo deny check` verifies that every dependency's license is on the allow-list in `deny.toml`, and that none has a known security advisory.

`scripts/build-portable.sh` builds the release binary on an old glibc (run it in an `ubuntu:20.04` container; `scripts/build-portable.sh aarch64` cross-builds for ARM), and `scripts/package-linux.sh` turns it into the portable tarball, `.deb` and `.rpm`. The GitHub workflows in `.github/workflows/` run the checks on every push; the Release workflow (started by hand) builds, install-tests and publishes the release files.

## License

play_killer is released under the [MIT License](LICENSE).

Release binaries include third-party code under permissive licenses: Rust crates, plus SDL3 and liblzma, which are compiled into the portable build. The full texts are in [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md); regenerate it with `scripts/third-party-licenses.sh`.

play_killer is an independent project. It isn't affiliated with or endorsed by Valve, Steam, the Wine project, GloriousEggroll, SteamGridDB, Lutris or Heroic. Their names are used only to describe compatibility. play_killer doesn't include or redistribute Wine, Proton or any game; it downloads runners from their official release pages when you ask it to, covers from SteamGridDB only once you've entered your own SteamGridDB key, and asks GitHub for its newest version only if you switch on the update check.

