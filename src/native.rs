//! Linux programs in the library: binaries, scripts and AppImages started directly, and
//! Flatpak apps started with `flatpak run <app id>`. Also finds the emulators and other apps
//! installed on this computer, for adding them quickly.
//!
//! A Flatpak entry is stored as the program `flatpak` with the arguments `run <app id> …`, so
//! it launches exactly like any other command and the arguments stay editable.

use crate::diagnose::{self, Problem};
use crate::library;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// An emulator play_killer knows: how to find it, and what it emulates.
#[derive(Debug)]
pub struct Emulator {
    /// Short stable key (`dolphin`, `duckstation`…).
    pub key: &'static str,
    pub name: &'static str,
    pub systems: &'static str,
    pub flatpak: &'static str,
    /// Program names it installs into PATH (distribution packages).
    pub bins: &'static [&'static str],
    /// Lower-case text an AppImage of it has in its file name.
    pub appimage: &'static str,
    /// Arguments put before a game file to start it (`{rom}` in a game's arguments places the
    /// file somewhere else instead).
    pub rom_args: &'static [&'static str],
    /// Game file extensions it opens, lower case.
    pub exts: &'static [&'static str],
    /// Category its games are filed under when a folder of them is added.
    pub category: &'static str,
    /// An argument a game needs before it can start, and what to tell the user without it.
    pub needs_arg: Option<(&'static str, &'static str)>,
}

pub const EMULATORS: &[Emulator] = &[
    Emulator {
        key: "dolphin",
        name: "Dolphin",
        systems: "GameCube, Wii",
        flatpak: "org.DolphinEmu.dolphin-emu",
        bins: &["dolphin-emu"],
        appimage: "dolphin",
        rom_args: &["-b", "-e"],
        exts: &[
            "iso", "gcm", "gcz", "rvz", "wbfs", "wia", "ciso", "tgc", "dol", "elf", "wad",
        ],
        category: "GameCube & Wii",
        needs_arg: None,
    },
    Emulator {
        key: "duckstation",
        name: "DuckStation",
        systems: "PlayStation",
        flatpak: "org.duckstation.DuckStation",
        bins: &["duckstation-qt", "duckstation"],
        appimage: "duckstation",
        rom_args: &["-batch", "-fullscreen", "--"],
        exts: &[
            "cue", "chd", "m3u", "pbp", "iso", "img", "ecm", "mds", "bin", "exe", "psexe",
        ],
        category: "PlayStation",
        needs_arg: None,
    },
    Emulator {
        key: "ppsspp",
        name: "PPSSPP",
        systems: "PSP",
        flatpak: "org.ppsspp.PPSSPP",
        bins: &["PPSSPPSDL", "ppsspp", "PPSSPPQt"],
        appimage: "ppsspp",
        rom_args: &["--fullscreen"],
        exts: &["iso", "cso", "chd", "pbp", "elf", "prx"],
        category: "PSP",
        needs_arg: None,
    },
    Emulator {
        key: "flycast",
        name: "Flycast",
        systems: "Dreamcast, NAOMI, Atomiswave",
        flatpak: "org.flycast.Flycast",
        bins: &["flycast"],
        appimage: "flycast",
        rom_args: &[],
        exts: &["cdi", "gdi", "chd", "cue", "m3u", "zip", "7z", "lst"],
        category: "Dreamcast",
        needs_arg: None,
    },
    Emulator {
        key: "pcsx2",
        name: "PCSX2",
        systems: "PlayStation 2",
        flatpak: "net.pcsx2.PCSX2",
        bins: &["pcsx2-qt", "pcsx2"],
        appimage: "pcsx2",
        rom_args: &["-batch", "-fullscreen", "--"],
        exts: &[
            "iso", "chd", "cso", "zso", "gz", "cue", "m3u", "elf", "mdf", "bin",
        ],
        category: "PlayStation 2",
        needs_arg: None,
    },
    Emulator {
        key: "rpcs3",
        name: "RPCS3",
        systems: "PlayStation 3",
        flatpak: "net.rpcs3.RPCS3",
        bins: &["rpcs3"],
        appimage: "rpcs3",
        rom_args: &["--no-gui"],
        exts: &["iso", "bin", "self", "elf"],
        category: "PlayStation 3",
        needs_arg: None,
    },
    Emulator {
        key: "cemu",
        name: "Cemu",
        systems: "Wii U",
        flatpak: "info.cemu.Cemu",
        bins: &["cemu", "Cemu"],
        appimage: "cemu",
        rom_args: &["-f", "-g"],
        exts: &["wua", "wud", "wux", "rpx", "elf"],
        category: "Wii U",
        needs_arg: None,
    },
    Emulator {
        key: "ryujinx",
        name: "Ryujinx",
        systems: "Switch",
        flatpak: "io.github.ryubing.Ryujinx",
        bins: &["ryujinx", "Ryujinx"],
        appimage: "ryujinx",
        rom_args: &["--fullscreen"],
        exts: &["nsp", "xci", "nca", "nro", "nso"],
        category: "Switch",
        needs_arg: None,
    },
    Emulator {
        key: "xemu",
        name: "xemu",
        systems: "Xbox",
        flatpak: "app.xemu.xemu",
        bins: &["xemu"],
        appimage: "xemu",
        rom_args: &["-full-screen", "-dvd_path"],
        exts: &["iso", "xiso"],
        category: "Xbox",
        needs_arg: None,
    },
    Emulator {
        key: "azahar",
        name: "Azahar",
        systems: "Nintendo 3DS",
        flatpak: "org.azahar_emu.Azahar",
        bins: &["azahar", "azahar-qt"],
        appimage: "azahar",
        rom_args: &[],
        exts: &["3ds", "3dsx", "cci", "cxi", "app", "elf", "axf"],
        category: "Nintendo 3DS",
        needs_arg: None,
    },
    Emulator {
        key: "melonds",
        name: "melonDS",
        systems: "Nintendo DS",
        flatpak: "net.kuribo64.melonDS",
        bins: &["melonDS", "melonds"],
        appimage: "melonds",
        rom_args: &["-f"],
        exts: &["nds", "dsi", "srl", "zip", "7z"],
        category: "Nintendo DS",
        needs_arg: None,
    },
    Emulator {
        key: "mgba",
        name: "mGBA",
        systems: "Game Boy, Game Boy Color, Game Boy Advance",
        flatpak: "io.mgba.mGBA",
        bins: &["mgba-qt", "mgba"],
        appimage: "mgba",
        rom_args: &["-f"],
        exts: &["gba", "gbc", "gb", "sgb", "zip", "7z"],
        category: "Game Boy",
        needs_arg: None,
    },
    Emulator {
        key: "dosbox-staging",
        name: "DOSBox Staging",
        systems: "DOS",
        flatpak: "io.github.dosbox-staging",
        bins: &["dosbox"],
        appimage: "dosbox",
        rom_args: &["-fullscreen"],
        exts: &["exe", "com", "bat"],
        category: "DOS",
        needs_arg: None,
    },
    Emulator {
        key: "retroarch",
        name: "RetroArch",
        systems: "Many systems, through cores",
        flatpak: "org.libretro.RetroArch",
        bins: &["retroarch"],
        appimage: "retroarch",
        rom_args: &["-f"],
        exts: &[
            "nes", "fds", "sfc", "smc", "gb", "gbc", "gba", "md", "gen", "smd", "sms", "gg",
            "32x", "pce", "n64", "z64", "v64", "nds", "a26", "a78", "lnx", "ws", "wsc", "ngp",
            "ngc", "vb", "zip", "7z", "chd", "cue", "iso", "m3u",
        ],
        category: "Retro",
        needs_arg: Some((
            "-L",
            "RetroArch needs to know which core runs this game. Press E on the game and add -L and the core's name to its arguments, for example -L snes9x or -L mupen64plus_next.",
        )),
    },
];

pub fn emulator(key: &str) -> Option<&'static Emulator> {
    EMULATORS.iter().find(|e| e.key == key)
}

/// The Flatpak app id of a `flatpak run <id> …` command.
pub fn flatpak_id(exe: &Path, args: &str) -> Option<String> {
    if exe.file_name()? != "flatpak" {
        return None;
    }
    let a = library::split_args(args);
    let mut it = a.iter();
    if it.next()? != "run" {
        return None;
    }
    it.find(|s| !s.starts_with('-')).cloned()
}

/// The emulator a program is, if it's one play_killer knows.
pub fn which_emulator(exe: &Path, args: &str) -> Option<&'static Emulator> {
    if let Some(id) = flatpak_id(exe, args) {
        return EMULATORS
            .iter()
            .find(|e| e.flatpak.eq_ignore_ascii_case(&id));
    }
    let file = exe.file_name()?.to_string_lossy().to_lowercase();
    EMULATORS.iter().find(|e| {
        e.bins.iter().any(|b| b.eq_ignore_ascii_case(&file))
            || (file.ends_with(".appimage") && file.contains(e.appimage))
    })
}

/// Folders holding installed Flatpak apps (user install first, then system).
/// `PLAY_KILLER_FLATPAK_DIRS` (colon-separated) replaces them, for tests.
pub fn flatpak_dirs() -> Vec<PathBuf> {
    if let Some(v) = std::env::var_os("PLAY_KILLER_FLATPAK_DIRS") {
        return std::env::split_paths(&v).collect();
    }
    let mut v = Vec::new();
    if let Some(h) = dirs::home_dir() {
        v.push(h.join(".local/share/flatpak"));
    }
    v.push(PathBuf::from("/var/lib/flatpak"));
    v
}

pub fn flatpak_installed(id: &str) -> bool {
    flatpak_dirs()
        .iter()
        .any(|d| d.join("app").join(id).join("current").exists())
}

/// The app's name from its exported .desktop file, if it has one.
fn flatpak_name(base: &Path, id: &str) -> Option<String> {
    let desktop = base
        .join("exports/share/applications")
        .join(format!("{}.desktop", id));
    let text = fs::read_to_string(desktop).ok()?;
    text.lines()
        .skip_while(|l| l.trim() != "[Desktop Entry]")
        .find_map(|l| l.strip_prefix("Name="))
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
}

/// A program found on this computer that can be added to the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub exe: PathBuf,
    pub args: String,
    /// Where it came from: "Flatpak", "installed" or "AppImage".
    pub how: &'static str,
    /// Key of the emulator it is, if known.
    pub emulator: Option<&'static str>,
}

/// Folders searched for AppImages.
fn appimage_dirs() -> Vec<PathBuf> {
    let Some(h) = dirs::home_dir() else {
        return vec![];
    };
    [
        "Applications",
        "AppImages",
        "Apps",
        ".local/bin",
        "bin",
        "Downloads",
    ]
    .iter()
    .map(|d| h.join(d))
    .collect()
}

/// Installed Flatpak apps, known emulators in PATH, and AppImages in the usual folders.
/// Emulators come first.
pub fn find_installed() -> Vec<Found> {
    find_in(&flatpak_dirs(), &appimage_dirs(), |b| {
        crate::runners::which(b)
    })
}

fn find_in(
    flatpak: &[PathBuf],
    appimage: &[PathBuf],
    which: impl Fn(&str) -> Option<PathBuf>,
) -> Vec<Found> {
    let mut out: Vec<Found> = Vec::new();
    for base in flatpak {
        for e in fs::read_dir(base.join("app"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let id = e.file_name().to_string_lossy().into_owned();
            if !e.path().join("current").exists() || out.iter().any(|f| f.args == run_args(&id)) {
                continue;
            }
            let emu = EMULATORS
                .iter()
                .find(|x| x.flatpak.eq_ignore_ascii_case(&id));
            out.push(Found {
                name: emu
                    .map(|x| x.name.to_string())
                    .or_else(|| flatpak_name(base, &id))
                    .unwrap_or_else(|| id.rsplit('.').next().unwrap_or(&id).to_string()),
                exe: PathBuf::from("flatpak"),
                args: run_args(&id),
                how: "Flatpak",
                emulator: emu.map(|x| x.key),
            });
        }
    }
    for emu in EMULATORS {
        if let Some(p) = emu.bins.iter().find_map(|b| which(b)) {
            out.push(Found {
                name: emu.name.to_string(),
                exe: p,
                args: String::new(),
                how: "installed",
                emulator: Some(emu.key),
            });
        }
    }
    for dir in appimage {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            let file = e.file_name().to_string_lossy().into_owned();
            if !p.is_file() || !file.to_lowercase().ends_with(".appimage") {
                continue;
            }
            let emu = which_emulator(&p, "");
            out.push(Found {
                name: emu
                    .map(|x| x.name.to_string())
                    .unwrap_or_else(|| appimage_name(&file)),
                exe: p,
                args: String::new(),
                how: "AppImage",
                emulator: emu.map(|x| x.key),
            });
        }
    }
    // Emulators first, in the table's order; then the rest by name.
    out.sort_by_key(|f| {
        (
            f.emulator
                .and_then(|k| EMULATORS.iter().position(|e| e.key == k))
                .unwrap_or(usize::MAX),
            f.name.to_lowercase(),
        )
    });
    out
}

fn run_args(id: &str) -> String {
    format!("run {}", id)
}

/// "Some_App-1.2.3-x86_64.AppImage" → "Some App".
pub fn appimage_name(file: &str) -> String {
    let stem = &file[..file.len() - ".appimage".len()];
    let mut words = Vec::new();
    for w in stem.split(['-', '_', ' ', '.']) {
        if w.is_empty() {
            continue;
        }
        if w.chars().next().is_some_and(|c| c.is_ascii_digit())
            || ["x86", "x86_64", "x64", "amd64", "aarch64", "arm64", "linux"]
                .contains(&w.to_lowercase().as_str())
        {
            break;
        }
        words.push(w);
    }
    if words.is_empty() {
        stem.to_string()
    } else {
        words.join(" ")
    }
}

/// How a Linux program is started, for display: "DuckStation (Flatpak)", "Flatpak (org.x.Y)",
/// "AppImage", "Linux program".
pub fn describe(exe: &Path, args: &str) -> String {
    if let Some(e) = which_emulator(exe, args) {
        let how = if flatpak_id(exe, args).is_some() {
            " (Flatpak)"
        } else if exe
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("appimage"))
        {
            " (AppImage)"
        } else {
            ""
        };
        return format!("{}{}", e.name, how);
    }
    if let Some(id) = flatpak_id(exe, args) {
        format!("Flatpak ({})", id)
    } else if exe
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("appimage"))
    {
        "AppImage".into()
    } else {
        "Linux program".into()
    }
}

/// The arguments that start a game: `args` with the game file added. Emulators get their own
/// arguments before the file (or the file goes where `{rom}` is), and a Flatpak app is allowed
/// to read the file's folder, which its sandbox may otherwise hide.
pub fn game_args(exe: &Path, args: &str, rom: Option<&Path>) -> Vec<String> {
    let mut a = library::split_args(args);
    let Some(rom) = rom.filter(|r| !r.as_os_str().is_empty()) else {
        return a;
    };
    let file = rom.display().to_string();
    if a.iter().any(|x| x == "{rom}") {
        for x in a.iter_mut().filter(|x| *x == "{rom}") {
            x.clone_from(&file);
        }
    } else {
        if let Some(e) = which_emulator(exe, args) {
            a.extend(e.rom_args.iter().map(|s| s.to_string()));
        }
        a.push(file);
    }
    if flatpak_id(exe, args).is_some() {
        if let Some(dir) = rom.parent().filter(|d| !d.as_os_str().is_empty()) {
            a.insert(1, format!("--filesystem={}:ro", dir.display()));
        }
    }
    a
}

/// What would stop a game file from opening with the program `exe` and arguments `args`.
pub fn rom_problems(exe: &Path, args: &str, rom: &Path) -> Vec<Problem> {
    if rom.is_file() {
        let needs = which_emulator(exe, args).and_then(|e| Some((e.name, e.needs_arg?)));
        return match needs {
            Some((name, (arg, help)))
                if !library::split_args(args)
                    .iter()
                    .any(|a| a == arg || a.starts_with(&format!("{arg}="))) =>
            {
                vec![Problem::err(
                    format!("{name} isn't told how to run this game"),
                    help,
                )]
            }
            _ => vec![],
        };
    }
    vec![Problem::err(
        format!("The game file doesn't exist: {}", rom.display()),
        "Was it moved, renamed or on a drive that isn't mounted? Press E on the game and pick the file again.",
    )]
}

/// The command that runs a Linux program.
pub fn command(exe: &Path, args: &[String]) -> Command {
    let mut c = Command::new(exe);
    c.args(args);
    if let Some(dir) = exe.parent().filter(|d| d.is_dir()) {
        c.current_dir(dir);
    }
    c
}

fn has_libfuse2() -> bool {
    [
        "/usr/lib/libfuse.so.2",
        "/usr/lib64/libfuse.so.2",
        "/usr/lib/x86_64-linux-gnu/libfuse.so.2",
        "/usr/lib/aarch64-linux-gnu/libfuse.so.2",
        "/lib/x86_64-linux-gnu/libfuse.so.2",
    ]
    .iter()
    .any(|p| Path::new(p).exists())
}

/// What would stop a Linux program from starting.
pub fn preflight(exe: &Path, args: &str) -> Vec<Problem> {
    let mut v = Vec::new();
    // A bare name is looked up in PATH, like a shell would.
    if exe.parent() == Some(Path::new("")) {
        let name = exe.to_string_lossy();
        if crate::runners::which(&name).is_none() {
            v.push(if name == "flatpak" {
                Problem::err(
                    "Flatpak isn't installed",
                    format!(
                        "Install it ({}), then install the app from Flathub.",
                        crate::distro::install(&[crate::distro::Pkg::Flatpak])
                    ),
                )
            } else {
                Problem::err(
                    format!("The program `{}` isn't installed (it isn't in PATH)", name),
                    "Install it with your package manager, or press E and pick the program's file.",
                )
            });
            return v;
        }
        if let Some(id) = flatpak_id(exe, args) {
            if !flatpak_installed(&id) {
                v.push(Problem::err(
                    format!("The Flatpak app {} isn't installed", id),
                    format!("Install it: flatpak install flathub {}", id),
                ));
            }
        } else if name == "flatpak" {
            v.push(Problem::err(
                "No Flatpak app is set",
                "Press E and set the arguments to: run <app id>, e.g. run org.DolphinEmu.dolphin-emu",
            ));
        }
        return v;
    }
    if !exe.exists() {
        v.push(Problem::err(
            format!("The program file doesn't exist: {}", exe.display()),
            "Was it moved, renamed or on a drive that isn't mounted? Press E on the game and pick the file again.",
        ));
        return v;
    }
    if exe.is_dir() {
        v.push(Problem::err(
            format!("{} is a folder, not a program", exe.display()),
            "Press E on the game and pick the program inside it.",
        ));
        return v;
    }
    let mut head = [0u8; 4];
    let read = fs::File::open(exe).and_then(|mut f| {
        use std::io::Read;
        f.read(&mut head)
    });
    if read.is_ok() && head.starts_with(b"MZ") {
        v.push(Problem::err(
            format!("{} is a Windows program", exe.display()),
            "Press E on the game and choose a Wine or Proton build instead of Linux.",
        ));
        return v;
    }
    if !diagnose::access(exe, libc::X_OK) {
        v.push(Problem::err(
            format!("{} isn't marked as a program you can run", exe.display()),
            format!(
                "Make it executable: chmod +x {}  (AppImages usually need this once after downloading)",
                diagnose::q(exe)
            ),
        ));
    }
    if let Some(m) = exe.parent().and_then(diagnose::system_mount_for) {
        if m.noexec() {
            v.push(diagnose::noexec_problem(&m, "The program's folder"));
        }
    }
    let is_appimage = exe
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("appimage"));
    if is_appimage && !has_libfuse2() {
        v.push(Problem::warn(
            "Most AppImages need FUSE 2 (libfuse.so.2), which doesn't seem to be installed",
            format!(
                "Install it: {}. If the app still won't start, run it once from a terminal with --appimage-extract-and-run.",
                crate::distro::install(&[crate::distro::Pkg::Fuse2])
            ),
        ));
    }
    v
}

/// Why a Linux program stopped right after starting, from its exit code and output.
pub fn explain(code: Option<i32>, log: &str) -> Vec<Problem> {
    let l = log.to_lowercase();
    let mut v = Vec::new();
    if let Some(line) = log
        .lines()
        .find(|x| x.contains("error while loading shared libraries"))
    {
        v.push(Problem::err(
            format!("A library the program needs is missing: {}", line.trim()),
            format!(
                "Install the package that provides it ({} finds it), or use the app's Flatpak or AppImage instead.",
                crate::distro::find_file(crate::distro::missing_library(line))
            ),
        ));
    }
    if l.contains("libfuse.so.2") || l.contains("fuse: device not found") {
        v.push(Problem::err(
            "The AppImage couldn't start because FUSE 2 is missing",
            format!(
                "Install it: {}",
                crate::distro::install(&[crate::distro::Pkg::Fuse2])
            ),
        ));
    }
    if l.contains("not installed") && l.contains("flatpak") || l.contains("error: app/") {
        v.push(Problem::err(
            "Flatpak couldn't find the app",
            "Check the app id in the game's arguments (press E), or install it: flatpak install flathub <app id>",
        ));
    }
    if l.contains("cannot open display") || l.contains("could not connect to display") {
        v.push(Problem::err(
            "The program couldn't open a window (no display)",
            "Start play_killer from your desktop session (not over SSH or a plain TTY).",
        ));
    }
    if v.is_empty() {
        v.push(match code {
            Some(126) => Problem::err(
                "Exit code 126: the program was found but couldn't be executed",
                "Missing execute permission or a 'noexec' mount: chmod +x the program, or move it to your home drive.",
            ),
            Some(127) => Problem::err(
                "Exit code 127: a program it needs wasn't found",
                "Reinstall the program, or check its arguments (press E).",
            ),
            Some(134) | Some(139) | None => Problem::err(
                "The program crashed",
                "Read the log lines below. Try its Flatpak or AppImage version, or update it.",
            ),
            Some(c) => Problem::err(
                format!("The program exited with code {} without a recognisable error", c),
                "Read the log lines below, and check the game's arguments (press E).",
            ),
        });
    }
    v
}

/// Explain an error from starting the program itself.
pub fn explain_spawn(err: &std::io::Error, program: &Path) -> Problem {
    if err.raw_os_error() == Some(libc::ENOEXEC) {
        return Problem::err(
            format!("{} isn't a Linux program this PC can run", program.display()),
            "If it's a Windows program, press E and choose Wine or Proton. A script needs a #! line at the top.",
        );
    }
    match err.kind() {
        std::io::ErrorKind::PermissionDenied => Problem::err(
            format!("Permission denied when starting {}", program.display()),
            format!(
                "Make it executable: chmod +x {}  — or move it off a 'noexec' drive.",
                diagnose::q(program)
            ),
        ),
        std::io::ErrorKind::NotFound => Problem::err(
            format!("{} wasn't found", program.display()),
            "Install it, or press E and pick the program again.",
        ),
        _ => Problem::err(
            format!("Couldn't start {}: {}", program.display(), err),
            "See the log.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pk-native-{}-{}", tag, std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn flatpak_commands_and_emulators() {
        let fp = Path::new("flatpak");
        assert_eq!(
            flatpak_id(
                fp,
                "run --branch=stable org.DolphinEmu.dolphin-emu -b -e '/x y.iso'"
            ),
            Some("org.DolphinEmu.dolphin-emu".into())
        );
        assert_eq!(flatpak_id(fp, "list"), None);
        assert_eq!(flatpak_id(Path::new("/usr/bin/dolphin-emu"), "run x"), None);
        assert_eq!(
            which_emulator(fp, "run net.pcsx2.PCSX2").map(|e| e.key),
            Some("pcsx2")
        );
        assert_eq!(
            which_emulator(Path::new("/usr/bin/duckstation-qt"), "").map(|e| e.key),
            Some("duckstation")
        );
        assert_eq!(
            which_emulator(Path::new("/a/Flycast-x86_64.AppImage"), "").map(|e| e.key),
            Some("flycast")
        );
        assert!(which_emulator(Path::new("/usr/bin/vim"), "").is_none());
        for (exe, args, key) in [
            ("flatpak", "run org.libretro.RetroArch", "retroarch"),
            ("/usr/bin/rpcs3", "", "rpcs3"),
            ("/a/Cemu-2.6-x86_64.AppImage", "", "cemu"),
            ("flatpak", "run io.github.ryubing.Ryujinx", "ryujinx"),
            ("/usr/bin/xemu", "", "xemu"),
            ("flatpak", "run org.azahar_emu.Azahar", "azahar"),
            ("/usr/bin/melonDS", "", "melonds"),
            ("/usr/bin/mgba-qt", "", "mgba"),
            ("flatpak", "run io.github.dosbox-staging", "dosbox-staging"),
        ] {
            assert_eq!(
                which_emulator(Path::new(exe), args).map(|e| e.key),
                Some(key),
                "{exe} {args}"
            );
        }
        // Keys, Flatpak ids and AppImage names don't collide.
        for (i, a) in EMULATORS.iter().enumerate() {
            for b in &EMULATORS[i + 1..] {
                assert_ne!(a.key, b.key);
                assert_ne!(a.flatpak, b.flatpak);
                assert!(!a.appimage.contains(b.appimage) && !b.appimage.contains(a.appimage));
            }
        }
        assert_eq!(appimage_name("Some_App-1.2.3-x86_64.AppImage"), "Some App");
        assert_eq!(appimage_name("tool.AppImage"), "tool");
    }

    #[test]
    fn retroarch_needs_a_core() {
        let rom = std::env::temp_dir().join(format!("pk-ra-{}.sfc", std::process::id()));
        fs::write(&rom, "x").unwrap();
        let fp = Path::new("flatpak");
        let p = rom_problems(fp, "run org.libretro.RetroArch", &rom);
        assert_eq!(p.len(), 1);
        assert!(p[0].fix.contains("-L"));
        assert!(rom_problems(fp, "run org.libretro.RetroArch -L snes9x", &rom).is_empty());
        assert!(rom_problems(fp, "run org.libretro.RetroArch --libretro=snes9x", &rom).len() == 1);
        assert!(rom_problems(fp, "run org.DolphinEmu.dolphin-emu", &rom).is_empty());
        assert_eq!(
            game_args(Path::new("/usr/bin/retroarch"), "-L snes9x", Some(&rom))[..3],
            ["-L", "snes9x", "-f"]
        );
        fs::remove_file(&rom).unwrap();
    }

    #[test]
    fn game_file_arguments() {
        let fp = Path::new("flatpak");
        let rom = Path::new("/games/ps1/Spyro (USA).cue");
        assert_eq!(
            game_args(fp, "run org.duckstation.DuckStation", Some(rom)),
            [
                "run",
                "--filesystem=/games/ps1:ro",
                "org.duckstation.DuckStation",
                "-batch",
                "-fullscreen",
                "--",
                "/games/ps1/Spyro (USA).cue"
            ]
        );
        assert_eq!(
            game_args(
                Path::new("/usr/bin/dolphin-emu"),
                "-u '/my dir' -e {rom}",
                Some(rom)
            ),
            ["-u", "/my dir", "-e", "/games/ps1/Spyro (USA).cue"]
        );
        assert_eq!(
            game_args(Path::new("/usr/bin/flycast"), "", Some(rom)),
            ["/games/ps1/Spyro (USA).cue"]
        );
        assert_eq!(game_args(Path::new("/usr/bin/vim"), "-R", None), ["-R"]);
        assert!(!rom_problems(Path::new("/bin/true"), "", rom).is_empty());
    }

    #[test]
    fn finds_flatpaks_bins_and_appimages() {
        let d = tmp("find");
        let fp = d.join("flatpak");
        for id in [
            "org.ppsspp.PPSSPP",
            "org.example.Notes",
            "org.half.Installed",
        ] {
            fs::create_dir_all(fp.join("app").join(id)).unwrap();
        }
        for id in ["org.ppsspp.PPSSPP", "org.example.Notes"] {
            fs::create_dir_all(fp.join("app").join(id).join("current")).unwrap();
        }
        fs::create_dir_all(fp.join("exports/share/applications")).unwrap();
        fs::write(
            fp.join("exports/share/applications/org.example.Notes.desktop"),
            "[Desktop Entry]\nType=Application\nName=Notes\n",
        )
        .unwrap();
        let apps = d.join("Applications");
        fs::create_dir_all(&apps).unwrap();
        fs::write(apps.join("DuckStation-x64.AppImage"), "").unwrap();
        fs::write(apps.join("Other_Tool-2.0-x86_64.AppImage"), "").unwrap();
        fs::write(apps.join("readme.txt"), "").unwrap();
        let found = find_in(&[fp], std::slice::from_ref(&apps), |b| {
            (b == "dolphin-emu").then(|| PathBuf::from("/usr/bin/dolphin-emu"))
        });
        let names: Vec<(&str, &str)> = found.iter().map(|f| (f.name.as_str(), f.how)).collect();
        assert_eq!(
            names,
            vec![
                ("Dolphin", "installed"),
                ("DuckStation", "AppImage"),
                ("PPSSPP", "Flatpak"),
                ("Notes", "Flatpak"),
                ("Other Tool", "AppImage"),
            ]
        );
        assert_eq!(found[2].args, "run org.ppsspp.PPSSPP");
        assert_eq!(found[2].exe, PathBuf::from("flatpak"));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn preflight_checks_linux_programs() {
        let d = tmp("pre");
        let prog = d.join("emu.AppImage");
        fs::write(&prog, "#!/bin/sh\n").unwrap();
        let p = preflight(&prog, "");
        assert!(p.iter().any(|x| x.what.contains("isn't marked")), "{p:?}");
        fs::set_permissions(&prog, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(preflight(&prog, "")
            .iter()
            .all(|x| x.severity != diagnose::Severity::Error));
        let win = d.join("game.exe");
        fs::write(&win, "MZ....").unwrap();
        assert!(preflight(&win, "")[0].what.contains("Windows program"));
        assert!(preflight(&d.join("gone"), "")[0]
            .what
            .contains("doesn't exist"));
        assert!(preflight(Path::new("surely-not-a-command-pk"), "")[0]
            .what
            .contains("isn't installed"));
        let p = explain(
            Some(127),
            "./emu: error while loading shared libraries: libQt6Core.so.6: cannot open shared object file\n",
        );
        assert!(p[0].what.contains("libQt6Core"));
        assert!(explain(Some(3), "")[0].what.contains("code 3"));
        let _ = fs::remove_dir_all(d);
    }
}
