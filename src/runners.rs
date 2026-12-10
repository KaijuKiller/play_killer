//! Discovery of Wine and Proton installations, and building launch commands.

use crate::config::Paths;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum RunnerKind {
    #[default]
    Wine,
    Proton,
    /// A Linux program: run directly (a binary, script or AppImage) or as a Flatpak app.
    Native,
}

impl RunnerKind {
    pub fn label(self) -> &'static str {
        match self {
            RunnerKind::Wine => "Wine",
            RunnerKind::Proton => "Proton",
            RunnerKind::Native => "Linux",
        }
    }
}

/// CPU architecture a Wine/Proton build (or download) is made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Arch {
    X86_64,
    X86,
    Aarch64,
    Arm,
    Other(u16),
}

impl Arch {
    pub fn label(self) -> &'static str {
        match self {
            Arch::X86_64 => "x86-64",
            Arch::X86 => "x86 (32-bit)",
            Arch::Aarch64 => "ARM64",
            Arch::Arm => "ARM (32-bit)",
            Arch::Other(_) => "other CPU",
        }
    }

    pub fn long_label(self) -> &'static str {
        match self {
            Arch::X86_64 => "x86-64 (Intel/AMD 64-bit)",
            Arch::X86 => "x86 (32-bit Intel/AMD)",
            Arch::Aarch64 => "ARM64 / aarch64",
            Arch::Arm => "32-bit ARM",
            Arch::Other(_) => "another CPU type",
        }
    }

    /// The architecture of this computer.
    pub fn host() -> Arch {
        match std::env::consts::ARCH {
            "x86_64" => Arch::X86_64,
            "x86" => Arch::X86,
            "aarch64" => Arch::Aarch64,
            "arm" => Arch::Arm,
            _ => Arch::Other(0),
        }
    }

    /// Can a build for `self` run on this computer (natively or through an x86 emulator)?
    pub fn runs_here(self) -> bool {
        Arch::runs_on(self, Arch::host()) || self.emulated()
    }

    /// Runs here only through an x86 emulator (FEX-Emu / Box64 on ARM64).
    pub fn emulated(self) -> bool {
        !Arch::runs_on(self, Arch::host())
            && match self {
                Arch::X86_64 => crate::emu::x86().is_some(),
                Arch::X86 => crate::emu::x86().map(|e| e.i386).unwrap_or(false),
                _ => false,
            }
    }

    /// What this computer runs, for headings: "ARM64 / aarch64 + x86-64 through FEX-Emu".
    pub fn host_label() -> String {
        match crate::emu::x86() {
            Some(e) => format!(
                "{} + x86-64 through {}",
                Arch::host().long_label(),
                e.kind.label()
            ),
            None => Arch::host().long_label().to_string(),
        }
    }

    pub fn runs_on(self, host: Arch) -> bool {
        matches!(
            (host, self),
            (Arch::X86_64, Arch::X86_64)
                | (Arch::X86_64, Arch::X86)
                | (Arch::Aarch64, Arch::Aarch64)
                | (Arch::Aarch64, Arch::Arm)
        ) || host == self
    }

    fn from_elf_machine(m: u16) -> Arch {
        match m {
            0x3e => Arch::X86_64,
            0x03 => Arch::X86,
            0xb7 => Arch::Aarch64,
            0x28 => Arch::Arm,
            o => Arch::Other(o),
        }
    }

    /// Guess from a download / folder name ("…-arm64.tar.xz", "…-aarch64", "…-amd64").
    pub fn from_name(name: &str) -> Option<Arch> {
        let n = name.to_lowercase();
        if n.contains("aarch64") || n.contains("arm64") {
            Some(Arch::Aarch64)
        } else if n.contains("armhf") || n.contains("armv7") {
            Some(Arch::Arm)
        } else if n.contains("x86_64") || n.contains("amd64") || n.contains("x86-64") {
            Some(Arch::X86_64)
        } else {
            None
        }
    }
}

/// Architecture of an ELF program (None if it isn't one, e.g. a shell script).
pub fn elf_arch(path: &Path) -> Option<Arch> {
    use std::io::Read;
    let mut h = [0u8; 20];
    fs::File::open(path).ok()?.read_exact(&mut h).ok()?;
    (&h[..4] == b"\x7fELF").then(|| Arch::from_elf_machine(u16::from_le_bytes([h[18], h[19]])))
}

/// Which CPU a Wine/Proton build is for. `wineserver` always runs natively, so it decides;
/// then the wine binaries, then the lib/wine/<arch>-unix folders, then the folder name.
pub fn detect_arch(kind: RunnerKind, path: &Path, root: &Path) -> Option<Arch> {
    let bases: Vec<PathBuf> = match kind {
        RunnerKind::Native => return None,
        RunnerKind::Proton => vec![root.join("files"), root.join("dist")],
        RunnerKind::Wine => vec![path
            .parent()
            .and_then(|b| b.parent())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| root.to_path_buf())],
    };
    for b in &bases {
        for bin in ["bin/wineserver", "bin/wine64", "bin/wine"] {
            if let Some(a) = elf_arch(&b.join(bin)) {
                return Some(a);
            }
        }
    }
    if kind == RunnerKind::Wine {
        if let Some(a) = elf_arch(path) {
            return Some(a);
        }
    }
    for b in &bases {
        for (dir, a) in [
            ("lib/wine/x86_64-unix", Arch::X86_64),
            ("lib/wine/aarch64-unix", Arch::Aarch64),
            ("lib64/wine/x86_64-unix", Arch::X86_64),
        ] {
            if b.join(dir).is_dir() {
                return Some(a);
            }
        }
    }
    root.file_name()
        .and_then(|n| Arch::from_name(&n.to_string_lossy()))
}

#[derive(Debug, Clone)]
pub struct Runner {
    pub name: String,
    pub kind: RunnerKind,
    /// Wine: path to the `wine` binary. Proton: the directory containing the `proton` script.
    pub path: PathBuf,
    pub source: &'static str,
    /// The runner's own folder (what removing it deletes).
    pub root: PathBuf,
    /// The folder it was found in (e.g. compatibilitytools.d); None for system Wine.
    pub base: Option<PathBuf>,
    /// CPU architecture it was built for (None if it couldn't be determined).
    pub arch: Option<Arch>,
}

impl Runner {
    /// False only when we know it's built for a different CPU.
    pub fn compatible(&self) -> bool {
        self.arch.map(|a| a.runs_here()).unwrap_or(true)
    }
}

impl Runner {
    pub fn label(&self) -> String {
        format!("{} ({}, {})", self.name, self.kind.label(), self.source)
    }
}

pub fn which(cmd: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(cmd))
        .find(|p| p.is_file())
}

pub fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    v.sort();
    v.reverse(); // newest versions usually sort last
    v
}

fn wine_binary(dir: &Path) -> Option<PathBuf> {
    ["bin/wine", "bin/wine64", "files/bin/wine"]
        .iter()
        .map(|b| dir.join(b))
        .find(|p| p.is_file())
}

pub fn proton_dirs(paths: &Paths) -> Vec<(PathBuf, &'static str)> {
    let h = home();
    vec![
        (paths.runners_proton(), "play_killer"),
        (h.join(".steam/root/compatibilitytools.d"), "Steam"),
        (h.join(".steam/steam/compatibilitytools.d"), "Steam"),
        (h.join(".local/share/Steam/compatibilitytools.d"), "Steam"),
        (h.join(".steam/steam/steamapps/common"), "Steam"),
        (h.join(".local/share/Steam/steamapps/common"), "Steam"),
        // Debian's and Ubuntu's steam-installer package
        (
            h.join(".steam/debian-installation/compatibilitytools.d"),
            "Steam",
        ),
        (
            h.join(".steam/debian-installation/steamapps/common"),
            "Steam",
        ),
        (
            h.join(".var/app/com.valvesoftware.Steam/data/Steam/compatibilitytools.d"),
            "Steam Flatpak",
        ),
        (
            h.join(".var/app/com.valvesoftware.Steam/data/Steam/steamapps/common"),
            "Steam Flatpak",
        ),
        (
            h.join(".var/app/com.valvesoftware.Steam/.local/share/Steam/steamapps/common"),
            "Steam Flatpak",
        ),
        (h.join(".config/heroic/tools/proton"), "Heroic"),
    ]
}

pub fn wine_dirs(paths: &Paths) -> Vec<(PathBuf, &'static str)> {
    let h = home();
    vec![
        (paths.runners_wine(), "play_killer"),
        (h.join(".local/share/lutris/runners/wine"), "Lutris"),
        (h.join(".config/heroic/tools/wine"), "Heroic"),
    ]
}

/// Find every usable Wine / Proton build on the system.
pub fn detect(paths: &Paths) -> Vec<Runner> {
    let mut out: Vec<Runner> = Vec::new();
    for name in ["wine", "wine64"] {
        if let Some(p) = which(name) {
            out.push(Runner {
                name: format!("System {}", name),
                kind: RunnerKind::Wine,
                root: p.clone(),
                path: p,
                source: "system",
                base: None,
                arch: None,
            });
            break;
        }
    }
    for (dir, source) in proton_dirs(paths) {
        for d in subdirs(&dir) {
            if d.join("proton").is_file() {
                out.push(Runner {
                    name: d.file_name().unwrap_or_default().to_string_lossy().into(),
                    kind: RunnerKind::Proton,
                    root: d.clone(),
                    path: d,
                    source,
                    base: Some(dir.clone()),
                    arch: None,
                });
            }
        }
    }
    for (dir, source) in wine_dirs(paths) {
        for d in subdirs(&dir) {
            if let Some(bin) = wine_binary(&d) {
                out.push(Runner {
                    name: d.file_name().unwrap_or_default().to_string_lossy().into(),
                    kind: RunnerKind::Wine,
                    path: bin,
                    source,
                    root: d.clone(),
                    base: Some(dir.clone()),
                    arch: None,
                });
            }
        }
    }
    // de-duplicate (e.g. ~/.steam/root and ~/.steam/steam are usually the same dir)
    let mut seen = std::collections::HashSet::new();
    out.retain(|r| seen.insert(fs::canonicalize(&r.path).unwrap_or_else(|_| r.path.clone())));
    for r in out.iter_mut() {
        r.arch = detect_arch(r.kind, &r.path, &r.root);
    }
    // Builds for this computer first; ones for another CPU (e.g. ARM64 on a PC) last.
    out.sort_by_key(|r| !r.compatible());
    out
}

/// What removing a runner would delete, or why it can't be removed from play_killer.
pub fn removable_root(r: &Runner) -> Result<PathBuf, String> {
    let Some(base) = &r.base else {
        return Err(format!(
            "Installed by your package manager — remove it with: {}",
            crate::distro::remove("wine")
        ));
    };
    if base.ends_with("steamapps/common") {
        return Err("Managed by Steam — uninstall it from Steam (Library → Tools)".into());
    }
    let is_link = fs::symlink_metadata(&r.root)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false);
    let parent_ok = match (
        fs::canonicalize(base),
        r.root.parent().and_then(|p| fs::canonicalize(p).ok()),
    ) {
        (Ok(b), Some(p)) => b == p,
        _ => false,
    };
    if !parent_ok || r.root.file_name().is_none() || (!is_link && !r.root.is_dir()) {
        return Err(format!(
            "Not inside a known runner folder; remove it by hand: {}",
            r.root.display()
        ));
    }
    Ok(r.root.clone())
}

/// Delete a runner folder (or just the symlink, if it is one).
pub fn remove_runner(root: &Path) -> std::io::Result<()> {
    if fs::symlink_metadata(root)?.file_type().is_symlink() {
        fs::remove_file(root)
    } else {
        fs::remove_dir_all(root)
    }
}

/// Disk space used by a folder (symlinks not followed).
pub fn dir_size(root: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).into_iter().flatten().flatten() {
            let Ok(md) = e.path().symlink_metadata() else {
                continue;
            };
            if md.is_dir() {
                stack.push(e.path());
            } else {
                total += md.len();
            }
        }
    }
    total
}

/// The `drive_c` of a prefix (Proton nests the real prefix inside `pfx/`).
pub fn drive_c(kind: RunnerKind, prefix: &Path) -> PathBuf {
    match kind {
        RunnerKind::Wine => prefix.join("drive_c"),
        RunnerKind::Proton => prefix.join("pfx/drive_c"),
        RunnerKind::Native => prefix.to_path_buf(),
    }
}

fn steam_client_dir(paths: &Paths) -> PathBuf {
    let h = home();
    [h.join(".steam/steam"), h.join(".local/share/Steam")]
        .into_iter()
        .find(|p| p.is_dir())
        .unwrap_or_else(|| paths.data.clone())
}

/// Build the command that runs `exe` (an .exe or .msi) with the given runner.
///
/// For Proton, `direct` uses the `runinprefix` verb: the program is started directly by Proton's
/// Wine instead of through Proton's built-in steam.exe helper, whose CreateProcess call can't
/// start programs that ask for administrator rights (most installers).
pub fn build_command(
    kind: RunnerKind,
    runner: &Path,
    exe: &Path,
    args: &[String],
    prefix: &Path,
    paths: &Paths,
    direct: bool,
) -> Command {
    let is_msi = exe
        .extension()
        .map(|e| e.eq_ignore_ascii_case("msi"))
        .unwrap_or(false);
    let ext = exe
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mut target: Vec<std::ffi::OsString> = Vec::new();
    if is_msi {
        target.push("msiexec".into());
        target.push("/i".into());
    } else if ext == "lnk" || ext == "bat" || ext == "cmd" {
        // Shortcuts and batch files go through Windows' `start`, waiting for them to finish.
        target.extend(["start".into(), "/wait".into(), "/unix".into()]);
    }
    target.push(exe.as_os_str().to_owned());
    target.extend(args.iter().map(|a| a.into()));

    if kind == RunnerKind::Native {
        return crate::native::command(exe, args);
    }
    let mut cmd = match kind {
        RunnerKind::Native => unreachable!(),
        RunnerKind::Wine => {
            let mut c = wine_command(runner);
            c.env("WINEPREFIX", prefix);
            c
        }
        RunnerKind::Proton => {
            let mut c = Command::new(runner.join("proton"));
            c.arg(if direct { "runinprefix" } else { "run" });
            c.env("STEAM_COMPAT_DATA_PATH", prefix);
            if let Some(dir) = exe.parent().filter(|d| !d.as_os_str().is_empty()) {
                c.env("STEAM_COMPAT_INSTALL_PATH", dir);
            }
            c.env("STEAM_COMPAT_CLIENT_INSTALL_PATH", steam_client_dir(paths));
            c.env("SteamAppId", "0");
            c.env("SteamGameId", "0");
            c
        }
    };
    cmd.args(target);
    if let Some(dir) = exe.parent() {
        if dir.is_dir() {
            cmd.current_dir(dir);
        }
    }
    cmd
}

/// True once Proton has created its Wine prefix inside `prefix` (needed before `runinprefix`,
/// which doesn't set the prefix up itself).
pub fn proton_prefix_ready(prefix: &Path) -> bool {
    prefix.join("pfx/system.reg").is_file()
}

/// Does this Windows program's manifest ask for administrator rights
/// (`requireAdministrator` or `highestAvailable`)? Most installers do.
/// The Windows program is 32-bit x86 (PE machine i386). None = not a readable PE file.
pub fn pe_is_32bit(exe: &Path) -> Option<bool> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = fs::File::open(exe).ok()?;
    let mut head = [0u8; 0x40];
    f.read_exact(&mut head).ok()?;
    if &head[..2] != b"MZ" {
        return None;
    }
    let pe = u32::from_le_bytes([head[0x3c], head[0x3d], head[0x3e], head[0x3f]]) as u64;
    let mut hdr = [0u8; 6];
    f.seek(SeekFrom::Start(pe)).ok()?;
    f.read_exact(&mut hdr).ok()?;
    if &hdr[..4] != b"PE\0\0" {
        return None;
    }
    Some(u16::from_le_bytes([hdr[4], hdr[5]]) == 0x14c)
}

/// The Proton build can run 32-bit programs without the host's 32-bit libraries
/// (`PROTON_USE_WOW64=1`, GE-Proton 10 / Proton 10 and later).
pub fn proton_supports_wow64(runner: &Path) -> bool {
    (Arch::host() == Arch::X86_64 || crate::emu::x86().is_some())
        && fs::read(runner.join("proton"))
            .map(|b| b.windows(16).any(|w| w == b"PROTON_USE_WOW64"))
            .unwrap_or(false)
}

/// A command that starts a Wine binary: directly, or through the x86 emulator on an ARM
/// computer where the emulator isn't registered with binfmt (`box64 /path/to/wine`).
pub fn wine_command(wine: &Path) -> Command {
    if let Some(bin) = crate::emu::x86()
        .filter(|e| !e.binfmt)
        .and_then(|e| e.bin.as_ref())
        .filter(|_| elf_arch(wine).is_some_and(Arch::emulated))
    {
        let mut c = Command::new(bin);
        c.arg(wine);
        return c;
    }
    Command::new(wine)
}

pub fn requests_admin(exe: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = fs::File::open(exe) else {
        return false;
    };
    let mut head = vec![0u8; 4096];
    let n = f.read(&mut head).unwrap_or(0);
    head.truncate(n);
    if n < 0x40 || &head[..2] != b"MZ" {
        return false;
    }
    let u16_at = |b: &[u8], o: usize| {
        b.get(o..o + 2)
            .map(|x| u16::from_le_bytes([x[0], x[1]]) as usize)
    };
    let u32_at = |b: &[u8], o: usize| {
        b.get(o..o + 4)
            .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize)
    };
    let Some(pe) = u32_at(&head, 0x3c) else {
        return false;
    };
    // PE header + section table may lie beyond the first 4 KiB.
    let mut hdr = vec![0u8; 24 + 0xF0 + 96 * 40];
    if f.seek(SeekFrom::Start(pe as u64)).is_err() {
        return false;
    }
    let got = f.read(&mut hdr).unwrap_or(0);
    hdr.truncate(got);
    if hdr.get(..4) != Some(&b"PE\0\0"[..]) {
        return false;
    }
    let (Some(nsec), Some(opt)) = (u16_at(&hdr, 6), u16_at(&hdr, 20)) else {
        return false;
    };
    let table = 24 + opt;
    for i in 0..nsec.min(96) {
        let o = table + i * 40;
        let Some(name) = hdr.get(o..o + 8) else { break };
        if !name.starts_with(b".rsrc") {
            continue;
        }
        let (Some(size), Some(ptr)) = (u32_at(&hdr, o + 16), u32_at(&hdr, o + 20)) else {
            break;
        };
        let size = size.min(32 << 20);
        let mut rsrc = vec![0u8; size];
        if f.seek(SeekFrom::Start(ptr as u64)).is_err() || f.read_exact(&mut rsrc).is_err() {
            return false;
        }
        let needle = b"requestedExecutionLevel";
        return rsrc.windows(needle.len()).enumerate().any(|(at, w)| {
            w == needle && {
                let tail = &rsrc[at..(at + 200).min(rsrc.len())];
                let t = String::from_utf8_lossy(tail);
                t.contains("requireAdministrator") || t.contains("highestAvailable")
            }
        });
    }
    false
}

/// Look through a freshly installed prefix for executables that are probably the game.
pub fn scan_executables(root: &Path) -> Vec<PathBuf> {
    const SKIP_DIRS: &[&str] = &[
        "windows",
        "internet explorer",
        "windows nt",
        "windows media player",
        "windows photo viewer",
        "windowspowershell",
        "common files",
        "temp",
        "microsoft.net",
        "installshield installation information",
    ];
    const SKIP_FILES: &[&str] = &[
        "unins",
        "setup",
        "redist",
        "dxsetup",
        "crashhandler",
        "crashpad",
        "uninstall",
        "installer",
        "vcredist",
        "dotnet",
        "updater",
        "crashreport",
        "ue4prereq",
        "physx",
    ];
    let mut found: Vec<(u64, PathBuf)> = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if depth > 8 || found.len() > 400 {
            continue;
        }
        for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_lowercase();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                if !SKIP_DIRS.contains(&name.as_str()) {
                    stack.push((p, depth + 1));
                }
            } else if ft.is_file()
                && name.ends_with(".exe")
                && !SKIP_FILES.iter().any(|s| name.contains(s))
            {
                let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                found.push((size, p));
            }
        }
    }
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    found.into_iter().map(|(_, p)| p).take(200).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds tiny Windows exes with mingw (skipped when it isn't installed)
    /// and checks the admin-manifest detection on each.
    #[test]
    fn detects_admin_manifest() {
        use std::process::Command;
        let ok = |c: &mut Command| c.status().map(|s| s.success()).unwrap_or(false);
        if !ok(Command::new("x86_64-w64-mingw32-gcc")
            .arg("--version")
            .stdout(std::process::Stdio::null()))
        {
            eprintln!("mingw not installed; skipping");
            return;
        }
        let d = std::env::temp_dir().join(format!("pk-pe-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("m.c"), "int main(void){return 0;}").unwrap();
        let build = |name: &str, level: Option<&str>| -> PathBuf {
            let exe = d.join(format!("{name}.exe"));
            let mut gcc = Command::new("x86_64-w64-mingw32-gcc");
            gcc.arg(d.join("m.c")).arg("-o").arg(&exe);
            if let Some(level) = level {
                fs::write(
                    d.join(format!("{name}.manifest")),
                    format!(
                        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
<trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>
<requestedExecutionLevel level="{level}" uiAccess="false"/>
</requestedPrivileges></security></trustInfo></assembly>"#
                    ),
                )
                .unwrap();
                fs::write(
                    d.join(format!("{name}.rc")),
                    format!("1 24 \"{name}.manifest\""),
                )
                .unwrap();
                let res = d.join(format!("{name}.res"));
                assert!(ok(Command::new("x86_64-w64-mingw32-windres")
                    .current_dir(&d)
                    .arg(format!("{name}.rc"))
                    .args(["-O", "coff", "-o"])
                    .arg(&res)));
                gcc.arg(res);
            }
            assert!(ok(&mut gcc));
            exe
        };
        assert!(requests_admin(&build(
            "admin",
            Some("requireAdministrator")
        )));
        assert!(requests_admin(&build("highest", Some("highestAvailable"))));
        assert!(!requests_admin(&build("invoker", Some("asInvoker"))));
        assert!(!requests_admin(&build("bare", None)));
        let _ = fs::remove_dir_all(&d);
    }

    fn runner(root: PathBuf, base: Option<PathBuf>, kind: RunnerKind) -> Runner {
        Runner {
            name: "x".into(),
            kind,
            path: root.clone(),
            source: "test",
            root,
            base,
            arch: None,
        }
    }

    /// Minimal ELF header for a given e_machine (enough for detection).
    fn fake_elf(machine: u16) -> Vec<u8> {
        let mut h = vec![
            0x7f, b'E', b'L', b'F', 2, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0,
        ];
        h.extend_from_slice(&machine.to_le_bytes());
        h.extend_from_slice(&[0u8; 44]);
        h
    }

    #[test]
    fn detects_runner_architecture() {
        let t = std::env::temp_dir().join(format!("pk-arch-{}", std::process::id()));
        // Proton built for ARM64: files/bin/wineserver is an aarch64 ELF
        let arm = t.join("GE-Proton10-20-arm64");
        fs::create_dir_all(arm.join("files/bin")).unwrap();
        fs::write(arm.join("files/bin/wineserver"), fake_elf(0xb7)).unwrap();
        let a = detect_arch(RunnerKind::Proton, &arm, &arm).unwrap();
        assert_eq!(a, Arch::Aarch64);
        assert!(!a.runs_on(Arch::X86_64) && a.runs_on(Arch::Aarch64));
        // Wine x86-64, decided by wineserver even if bin/wine is a script
        let w = t.join("wine-10.0-amd64");
        fs::create_dir_all(w.join("bin")).unwrap();
        fs::write(w.join("bin/wine"), "#!/bin/sh\n").unwrap();
        fs::write(w.join("bin/wineserver"), fake_elf(0x3e)).unwrap();
        assert_eq!(
            detect_arch(RunnerKind::Wine, &w.join("bin/wine"), &w),
            Some(Arch::X86_64)
        );
        // only a lib folder layout, or only a name
        let l = t.join("proton-lib");
        fs::create_dir_all(l.join("files/lib/wine/aarch64-unix")).unwrap();
        assert_eq!(detect_arch(RunnerKind::Proton, &l, &l), Some(Arch::Aarch64));
        assert_eq!(
            Arch::from_name("GE-Proton10-20-aarch64.tar.xz"),
            Some(Arch::Aarch64)
        );
        assert_eq!(Arch::from_name("GE-Proton10-20.tar.gz"), None);
        assert!(Arch::X86.runs_on(Arch::X86_64));
        let _ = fs::remove_dir_all(t);
    }

    #[test]
    fn removal_is_limited_to_runner_folders() {
        let t = std::env::temp_dir().join(format!("pk-rm-{}", std::process::id()));
        let base = t.join("compatibilitytools.d");
        let ge = base.join("GE-Proton9-20");
        fs::create_dir_all(ge.join("files/bin")).unwrap();
        fs::write(ge.join("proton"), "#!/bin/sh").unwrap();
        // ordinary runner folder: allowed, and actually removed
        let r = runner(ge.clone(), Some(base.clone()), RunnerKind::Proton);
        assert_eq!(removable_root(&r).unwrap(), ge);
        assert!(dir_size(&ge) > 0);
        remove_runner(&ge).unwrap();
        assert!(!ge.exists() && base.exists());
        // system wine and Steam-managed Proton are refused
        assert!(removable_root(&runner(
            PathBuf::from("/usr/bin/wine"),
            None,
            RunnerKind::Wine
        ))
        .unwrap_err()
        .contains("package manager"));
        let steam = t.join("steamapps/common");
        fs::create_dir_all(steam.join("Proton 9.0")).unwrap();
        assert!(removable_root(&runner(
            steam.join("Proton 9.0"),
            Some(steam.clone()),
            RunnerKind::Proton
        ))
        .unwrap_err()
        .contains("Steam"));
        // a root that isn't directly inside its base is refused
        let deep = base.join("a/b");
        fs::create_dir_all(&deep).unwrap();
        assert!(removable_root(&runner(deep, Some(base.clone()), RunnerKind::Proton)).is_err());
        // the base folder itself is refused
        assert!(removable_root(&runner(
            base.clone(),
            Some(base.clone()),
            RunnerKind::Proton
        ))
        .is_err());
        // a symlinked runner: only the link is removed, the target survives
        let real = t.join("elsewhere/GE-Linked");
        fs::create_dir_all(&real).unwrap();
        let link = base.join("GE-Linked");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert_eq!(
            removable_root(&runner(
                link.clone(),
                Some(base.clone()),
                RunnerKind::Proton
            ))
            .unwrap(),
            link
        );
        remove_runner(&link).unwrap();
        assert!(!link.exists() && real.exists());
        let _ = fs::remove_dir_all(t);
    }
}
