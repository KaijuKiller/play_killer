//! Launch diagnostics: checks run before starting Wine/Proton, and plain-English explanations
//! when a game or installer exits with an error.

use crate::runners::RunnerKind;
use std::fs;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// Launching will fail; don't try.
    Error,
    /// Launching may fail; mentioned if it does.
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub severity: Severity,
    pub what: String,
    pub fix: String,
}

impl Problem {
    pub(crate) fn err(what: impl Into<String>, fix: impl Into<String>) -> Self {
        Problem {
            severity: Severity::Error,
            what: what.into(),
            fix: fix.into(),
        }
    }
    pub(crate) fn warn(what: impl Into<String>, fix: impl Into<String>) -> Self {
        Problem {
            severity: Severity::Warning,
            what: what.into(),
            fix: fix.into(),
        }
    }
}

/// Format problems for a message box.
pub fn describe(problems: &[Problem]) -> String {
    let mut s = String::new();
    for p in problems {
        let tag = if p.severity == Severity::Error {
            "✖"
        } else {
            "!"
        };
        s.push_str(&format!("{} {}\n   → {}\n\n", tag, p.what, p.fix));
    }
    s.trim_end().to_string()
}

// ------------------------------------------------------------------ filesystem helpers

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
    pub point: String,
    pub fstype: String,
    pub options: Vec<String>,
}

impl Mount {
    pub fn noexec(&self) -> bool {
        self.options.iter().any(|o| o == "noexec")
    }
    /// Filesystems that can't hold the symlinks / permissions a Wine prefix needs.
    pub fn foreign(&self) -> bool {
        matches!(
            self.fstype.as_str(),
            "vfat" | "msdos" | "exfat" | "ntfs" | "ntfs3" | "fuseblk"
        )
    }
}

/// Unescape octal sequences used in /proc/mounts (e.g. "\040" for a space).
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\'
            && i + 3 < b.len()
            && b[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c))
        {
            out.push(
                u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 4]).unwrap_or("0"), 8)
                    .unwrap_or(b'?'),
            );
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Which mount (from /proc/mounts-formatted text) holds `path`.
pub fn mount_for(mounts: &str, path: &Path) -> Option<Mount> {
    let p = path.to_string_lossy();
    mounts
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.len() >= 4).then(|| Mount {
                point: unescape(f[1]),
                fstype: f[2].to_string(),
                options: f[3].split(',').map(String::from).collect(),
            })
        })
        .filter(|m| m.point == "/" || p == m.point || p.starts_with(&format!("{}/", m.point)))
        .max_by_key(|m| m.point.len())
}

pub(crate) fn system_mount_for(path: &Path) -> Option<Mount> {
    let mounts = fs::read_to_string("/proc/self/mounts").ok()?;
    mount_for(&mounts, &existing_ancestor(path))
}

/// The path itself if it exists, otherwise its nearest existing parent (canonicalised).
pub fn existing_ancestor(path: &Path) -> PathBuf {
    let mut p = path.to_path_buf();
    loop {
        if p.exists() {
            return fs::canonicalize(&p).unwrap_or(p);
        }
        if !p.pop() {
            return PathBuf::from("/");
        }
    }
}

pub(crate) fn access(path: &Path, mode: libc::c_int) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    unsafe { libc::access(c.as_ptr(), mode) == 0 }
}

fn uid() -> u32 {
    unsafe { libc::getuid() }
}

fn user_name() -> String {
    std::env::var("USER")
        .ok()
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| "$(id -un)".into())
}

pub(crate) fn q(p: &Path) -> String {
    format!("'{}'", p.display().to_string().replace('\'', r"'\''"))
}

// ------------------------------------------------------------------ 32-bit support

/// A complete 93-byte static i386 Linux program that just calls exit(0).
/// Running it tells us whether the kernel can execute 32-bit programs at all.
const I386_EXIT0: [u8; 93] = [
    0x7f, 0x45, 0x4c, 0x46, 0x01, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x02, 0x00, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, 0x54, 0x80, 0x04, 0x08, 0x34, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x34, 0x00, 0x20, 0x00, 0x01, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x04, 0x08,
    0x00, 0x80, 0x04, 0x08, 0x5d, 0x00, 0x00, 0x00, 0x5d, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00,
    0x00, 0x10, 0x00, 0x00, 0xb8, 0x01, 0x00, 0x00, 0x00, 0x31, 0xdb, 0xcd, 0x80,
];

/// Some(true) if 32-bit programs run, Some(false) if the kernel refuses them
/// (IA32 emulation disabled), None if it couldn't be tested.
pub fn probe_32bit(scratch: &Path) -> Option<bool> {
    use std::os::unix::fs::PermissionsExt;
    if std::env::consts::ARCH != "x86_64" {
        return None;
    }
    fs::create_dir_all(scratch).ok()?;
    let f = scratch.join("ia32-probe");
    fs::write(&f, I386_EXIT0).ok()?;
    fs::set_permissions(&f, fs::Permissions::from_mode(0o755)).ok()?;
    let r = Command::new(&f)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = fs::remove_file(&f);
    match r {
        Ok(st) => Some(st.success()),
        Err(e) if e.raw_os_error() == Some(libc::ENOEXEC) => Some(false),
        Err(_) => None,
    }
}

/// True if this Wine/Proton build ships 32-bit *Linux* parts (classic WoW64), which need a
/// kernel that can run 32-bit programs. New-style WoW64 builds only have x86_64-unix.
pub fn needs_32bit_host(kind: RunnerKind, runner: &Path) -> bool {
    let roots: Vec<PathBuf> = match kind {
        RunnerKind::Native => return false,
        RunnerKind::Proton => vec![runner.join("files"), runner.join("dist")],
        RunnerKind::Wine => {
            let root = runner
                .parent()
                .and_then(|b| b.parent())
                .map(Path::to_path_buf)
                .unwrap_or_default();
            if root == Path::new("/usr") || root == Path::new("/") {
                vec![PathBuf::from("/usr")]
            } else {
                vec![root]
            }
        }
    };
    roots.iter().any(|r| {
        [
            "lib/wine/i386-unix",
            "lib32/wine/i386-unix",
            "lib/wine/i386-unix/ntdll.so",
        ]
        .iter()
        .any(|d| r.join(d).exists())
    })
}

/// 32-bit Linux programs can start: the 32-bit C library loader is installed.
/// (`PLAY_KILLER_LD32` points the check elsewhere, for testing.)
pub fn host_has_lib32() -> bool {
    if crate::runners::Arch::host() == crate::runners::Arch::Aarch64
        && std::env::var_os("PLAY_KILLER_LD32").is_none()
    {
        // 32-bit x86 programs run only through the emulator (FEX's rootfs or Box86)
        return crate::emu::x86().map(|e| e.i386).unwrap_or(false);
    }
    let p = std::env::var_os("PLAY_KILLER_LD32")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/lib/ld-linux.so.2"));
    p.exists()
}

pub fn lib32_problem(severity: Severity) -> Problem {
    Problem {
        severity,
        what: "This is a 32-bit Windows program, and this Wine/Proton build needs your system's 32-bit libraries to run it, but they aren't installed (/lib/ld-linux.so.2 is missing)".into(),
        fix: format!(
            "Easiest: switch the game to GE-Proton 10 or newer (from play_killer's Proton downloads), which play_killer runs in WoW64 mode, so no 32-bit libraries are needed. A WoW64 Wine build works too (e.g. a Kron4ek …-wow64 download). Or install the 32-bit libraries: {}. Heroic avoids this by running Proton inside Valve's Steam Runtime.",
            crate::distro::install(&[crate::distro::Pkg::Lib32])
        ),
    }
}

pub fn ia32_problem(severity: Severity) -> Problem {
    Problem {
        severity,
        what: "Your Linux kernel can't run 32-bit programs (IA32 emulation is turned off), but this Wine/Proton build contains 32-bit Linux parts".into(),
        fix: "Either re-enable it — remove 'ia32_emulation=0' from your kernel command line, or add 'ia32_emulation=1' if you use linux-hardened or a custom kernel built with IA32_EMULATION_DEFAULT_DISABLED, then reboot — or use a WoW64 build that doesn't need it: Arch's own wine package (pick 'System wine') or a Kron4ek '…-wow64' build from the ↓ Proton menu.".into(),
    }
}

/// Describe a file the kernel refused to execute.
pub fn inspect_exec_target(path: &Path) -> String {
    let Ok(md) = fs::symlink_metadata(path) else {
        return format!("{} doesn't exist (a broken symlink?)", path.display());
    };
    if md.file_type().is_symlink() && !path.exists() {
        return format!("{} is a broken symlink", path.display());
    }
    let mut head = [0u8; 20];
    let n = fs::File::open(path)
        .and_then(|mut f| f.read(&mut head))
        .unwrap_or(0);
    if md.len() == 0 || n == 0 {
        return format!(
            "{} is an empty file — the runner download/extraction is incomplete",
            path.display()
        );
    }
    if n >= 20 && &head[..4] == b"\x7fELF" {
        let bits = if head[4] == 1 { "32-bit" } else { "64-bit" };
        let arch = match crate::runners::elf_arch(path) {
            Some(crate::runners::Arch::X86) => "x86 (i386)",
            Some(a) => a.long_label(),
            None => "another CPU",
        };
        return format!(
            "{} is a {} Linux program for {}",
            path.display(),
            bits,
            arch
        );
    }
    if n >= 2 && &head[..2] == b"MZ" {
        return format!(
            "{} is a Windows program that something tried to run directly instead of through Wine",
            path.display()
        );
    }
    if n >= 2 && &head[..2] == b"#!" {
        return format!(
            "{} is a script whose #! line the kernel rejected (too long or malformed)",
            path.display()
        );
    }
    format!(
        "{} isn't a program the kernel recognises (no ELF header or #! line)",
        path.display()
    )
}

// ------------------------------------------------------------------ pre-launch checks

pub struct Check<'a> {
    pub kind: RunnerKind,
    pub runner: &'a Path,
    pub exe: &'a Path,
    pub prefix: &'a Path,
    /// Result of `probe_32bit` (None = unknown).
    pub ia32: Option<bool>,
    /// CPU architecture the runner was built for (None = unknown).
    pub arch: Option<crate::runners::Arch>,
}

/// The clear "wrong CPU" problem for a runner built for another architecture.
pub fn arch_problem(kind: RunnerKind, arch: crate::runners::Arch) -> Problem {
    use crate::runners::Arch;
    let host = Arch::host();
    if host == Arch::Aarch64 && matches!(arch, Arch::X86_64 | Arch::X86) {
        return Problem::err(
            format!(
                "This {} build is made for {} computers, and this ARM computer has no x86 emulator to run it",
                kind.label(),
                arch.long_label()
            ),
            crate::emu::install_hint(),
        );
    }
    Problem::err(
        format!(
            "This {} build is made for {} computers, but this PC is {} — it can't run here",
            kind.label(),
            arch.long_label(),
            host.long_label()
        ),
        format!(
            "Press E on the game and pick a {} build (they're listed first), then remove this one in ⚙ Options › Installed Wine/Proton…. In the ↓ Proton menu, download from the \"{} · this PC\" section.",
            host.label(),
            host.label()
        ),
    )
}

pub(crate) fn noexec_problem(m: &Mount, what: &str) -> Problem {
    Problem::err(
        format!("{} is on {} ({}), which is mounted with 'noexec'", what, m.point, m.fstype),
        format!(
            "Wine must map these files as executable. Remount it with exec: sudo mount -o remount,exec {} — and remove 'noexec' from its line in /etc/fstab (or the udisks mount options) so it stays that way.",
            m.point
        ),
    )
}

pub fn proton_wine(runner: &Path) -> Option<PathBuf> {
    [
        "files/bin/wine",
        "files/bin/wine64",
        "dist/bin/wine",
        "dist/bin/wine64",
    ]
    .iter()
    .map(|b| runner.join(b))
    .find(|p| p.exists())
}

/// Problems that would stop (or likely stop) the launch.
pub fn preflight(c: &Check) -> Vec<Problem> {
    if c.kind == RunnerKind::Native {
        return crate::native::preflight(c.exe, "");
    }
    let mut v = Vec::new();
    if let Some(a) = c.arch.filter(|a| !a.runs_here()) {
        // Nothing else matters if the runner can't execute on this CPU at all.
        v.push(arch_problem(c.kind, a));
        return v;
    }
    if let Some(e) = crate::emu::x86().filter(|e| !e.binfmt) {
        if c.kind == RunnerKind::Proton && c.arch.is_some_and(|a| a.emulated()) {
            v.push(Problem::err(
                format!(
                    "Proton starts its x86-64 programs itself, so {} has to be registered with the kernel (binfmt_misc) — it isn't",
                    e.kind.label()
                ),
                match e.kind {
                    crate::emu::Kind::Fex => "Install FEX's binfmt support (Ubuntu's fex-emu packages include it; or run: sudo systemctl restart systemd-binfmt), then try again. A Wine runner works without it.",
                    crate::emu::Kind::Box64 => "Rebuild/install Box64 with its binfmt file (make install puts it in /etc/binfmt.d) and run: sudo systemctl restart systemd-binfmt. A Wine runner works without it.",
                },
            ));
            return v;
        }
    }

    // --- the program to run (a bare name like `winecfg` is one of Wine's own programs)
    let builtin = c.exe.parent() == Some(Path::new(""));
    if builtin {
        // nothing to check: Wine provides it
    } else if !c.exe.exists() {
        v.push(Problem::err(
            format!("The program file doesn't exist: {}", c.exe.display()),
            "Was it moved, renamed or on a drive that isn't mounted? Press E on the game and pick the file again.",
        ));
    } else if c.exe.is_dir() {
        v.push(Problem::err(
            format!("{} is a folder, not a program", c.exe.display()),
            "Press E on the game and pick the .exe inside it.",
        ));
    } else {
        match fs::File::open(c.exe) {
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => v.push(Problem::err(
                format!("You don't have permission to read {}", c.exe.display()),
                format!("Fix the permissions: chmod u+r {0}  (or if another user owns it: sudo chown {1}: {0})", q(c.exe), user_name()),
            )),
            Err(e) => v.push(Problem::err(format!("Can't open {}: {}", c.exe.display(), e), "Check that the drive is mounted and readable.")),
            Ok(mut f) => {
                let ext = c.exe.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                let mut magic = [0u8; 2];
                if ext == "exe" && (f.read_exact(&mut magic).is_err() || &magic != b"MZ") {
                    v.push(Problem::err(
                        format!("{} isn't a Windows program (no 'MZ' header)", c.exe.display()),
                        "The file may be damaged, incomplete, or a renamed archive. Re-download it or pick the real .exe.",
                    ));
                }
            }
        }
        if let Some(m) = c.exe.parent().and_then(system_mount_for) {
            if m.noexec() {
                v.push(noexec_problem(&m, "The game folder"));
            }
        }
    }

    // --- the runner
    match c.kind {
        RunnerKind::Native => {}
        RunnerKind::Wine => {
            if !c.runner.is_file() {
                v.push(Problem::err(
                    format!("The Wine runner is missing: {}", c.runner.display()),
                    format!(
                        "Press E on the game and choose another Wine/Proton, or reinstall it ({}).",
                        crate::distro::install(&[crate::distro::Pkg::Wine])
                    ),
                ));
            } else if !access(c.runner, libc::X_OK) {
                v.push(Problem::err(
                    format!("{} is not executable for your user", c.runner.display()),
                    format!("chmod +x {}  — if it sits on a USB/NTFS/exFAT drive, move the runner to your home drive.", q(c.runner)),
                ));
            }
        }
        RunnerKind::Proton => {
            let script = c.runner.join("proton");
            if !script.is_file() {
                v.push(Problem::err(
                    format!(
                        "This Proton install has no 'proton' script: {}",
                        c.runner.display()
                    ),
                    "Re-download it from the ↓ Proton menu, or pick another runner (press E).",
                ));
            } else {
                if !access(&script, libc::X_OK) {
                    v.push(Problem::err(
                        format!("{} is not executable", script.display()),
                        format!("chmod +x {}  (an extraction that lost permissions — re-downloading also fixes it)", q(&script)),
                    ));
                }
                if crate::runners::which("python3").is_none() {
                    v.push(Problem::err(
                        "Proton is a Python program, but python3 isn't installed",
                        format!(
                            "Install it: {}",
                            crate::distro::install(&[crate::distro::Pkg::Python])
                        ),
                    ));
                }
                match proton_wine(c.runner) {
                    None => v.push(Problem::err(
                        format!("This Proton install is incomplete (no files/bin/wine in {})", c.runner.display()),
                        "Delete it in the ↓ Proton menu and download it again.",
                    )),
                    Some(w) if !access(&w, libc::X_OK) => v.push(Problem::err(
                        format!("Proton's Wine binary isn't executable: {}", w.display()),
                        "The runner was extracted without permissions (e.g. onto a USB/NTFS drive). Delete and re-download it, keeping it on a Linux filesystem.",
                    )),
                    _ => {}
                }
                let official = c.runner.to_string_lossy().contains("steamapps/common")
                    && fs::read_to_string(c.runner.join("toolmanifest.vdf"))
                        .map(|s| s.contains("require_tool_appid"))
                        .unwrap_or(false);
                if official {
                    v.push(Problem::warn(
                        "Valve's own Proton builds are made to run inside Steam's Linux Runtime container",
                        "Outside Steam they often fail to start. Use GE-Proton instead (↓ Proton menu → GE-Proton).",
                    ));
                }
            }
        }
    }
    if let Some(m) = system_mount_for(c.runner) {
        if m.noexec() {
            v.push(noexec_problem(&m, "The Wine/Proton runner"));
        }
    }
    if c.ia32 == Some(false) && needs_32bit_host(c.kind, c.runner) {
        v.push(ia32_problem(Severity::Error));
    } else if needs_32bit_host(c.kind, c.runner)
        && !host_has_lib32()
        && !(c.kind == RunnerKind::Proton && crate::runners::proton_supports_wow64(c.runner))
        && crate::runners::pe_is_32bit(c.exe) == Some(true)
    {
        v.push(lib32_problem(Severity::Error));
    }

    // --- the prefix
    if c.prefix.exists() {
        if let Ok(md) = fs::metadata(c.prefix) {
            if md.uid() != uid() {
                v.push(Problem::err(
                    format!(
                        "The prefix {} belongs to another user (uid {}; you are uid {}). Wine refuses to use it — this usually happens after running play_killer or wine with sudo.",
                        c.prefix.display(),
                        md.uid(),
                        uid()
                    ),
                    format!("Give it back to yourself: sudo chown -R {}: {}", user_name(), q(c.prefix)),
                ));
            } else if !access(c.prefix, libc::W_OK) {
                v.push(Problem::err(
                    format!("You can't write to the prefix {}", c.prefix.display()),
                    format!("chmod -R u+rwX {}", q(c.prefix)),
                ));
            }
        }
        let wine_layout = c.prefix.join("system.reg").exists();
        let proton_layout = c.prefix.join("pfx").is_dir();
        if c.kind == RunnerKind::Wine && proton_layout && !wine_layout {
            v.push(Problem::err(
                "This prefix was created by Proton, but the game is set to plain Wine",
                "Press E and switch the runner back to a Proton build, or set a new, empty prefix for Wine.",
            ));
        } else if c.kind == RunnerKind::Proton && wine_layout && !proton_layout {
            v.push(Problem::warn(
                "This prefix was created by plain Wine; Proton will build a fresh one inside it (pfx/), so programs installed with Wine won't be visible",
                "Press E and switch the runner back to Wine if the game was installed with it.",
            ));
        }
    } else {
        let parent = existing_ancestor(c.prefix);
        if !access(&parent, libc::W_OK) {
            v.push(Problem::err(
                format!("Can't create the prefix {}: no write permission in {}", c.prefix.display(), parent.display()),
                format!("Pick a prefix inside your home folder (press E), or fix ownership: sudo chown {}: {}", user_name(), q(&parent)),
            ));
        }
    }
    if let Some(m) = system_mount_for(c.prefix) {
        if m.foreign() {
            v.push(Problem::err(
                format!(
                    "The prefix {} is on a {} filesystem ({}), which can't store the symlinks and Unix permissions a Wine prefix needs",
                    c.prefix.display(),
                    m.fstype,
                    m.point
                ),
                "Leave 'Prefix' empty (press E) so it goes to your home drive. In portable mode on a USB stick: format the stick as ext4, or delete play_killer_data next to the binary to keep data in ~/.local/share.",
            ));
        } else if m.noexec() {
            v.push(noexec_problem(&m, "The prefix"));
        }
    }

    // --- session
    let has_display = ["DISPLAY", "WAYLAND_DISPLAY"]
        .iter()
        .any(|k| std::env::var(k).map(|v| !v.is_empty()).unwrap_or(false));
    if !has_display {
        v.push(Problem::warn(
            "No graphical session found (DISPLAY and WAYLAND_DISPLAY are unset), so games can't open a window",
            "Run play_killer from a terminal inside your desktop session (not a TTY or plain SSH).",
        ));
    }
    v
}

// ------------------------------------------------------------------ Proton's Python dependency

/// Drop-in replacement for the `filelock` package, which GE-Proton imports but many
/// distributions don't install by default. Proton only uses `FileLock(path, timeout=-1)` as a
/// context manager.
pub const FILELOCK_SHIM: &str = r#"# Minimal stand-in for the `filelock` package, provided by play_killer because
# Python's filelock module isn't installed. Install it to use the real one.
import fcntl
import os

__version__ = "0-play_killer"


class Timeout(TimeoutError):
    pass


class BaseFileLock:
    def __init__(self, lock_file, timeout=-1, *args, **kwargs):
        self.lock_file = os.fspath(lock_file)
        self.timeout = timeout
        self._fd = None
        self._depth = 0

    @property
    def is_locked(self):
        return self._depth > 0

    def acquire(self, timeout=None, poll_interval=0.05, *args, **kwargs):
        if self._depth == 0:
            fd = os.open(self.lock_file, os.O_RDWR | os.O_CREAT, 0o644)
            fcntl.flock(fd, fcntl.LOCK_EX)
            self._fd = fd
        self._depth += 1
        return self

    def release(self, force=False):
        if self._depth == 0:
            return
        self._depth = 0 if force else self._depth - 1
        if self._depth == 0:
            fcntl.flock(self._fd, fcntl.LOCK_UN)
            os.close(self._fd)
            self._fd = None

    def __enter__(self):
        return self.acquire()

    def __exit__(self, *exc):
        self.release()
        return None


FileLock = BaseFileLock
UnixFileLock = BaseFileLock
SoftFileLock = BaseFileLock
"#;

/// If this Proton needs `filelock` and the system doesn't have it, write the shim and return
/// the directory to put on PYTHONPATH.
pub fn proton_python_path(runner: &Path, shim_root: &Path) -> Option<PathBuf> {
    let script = fs::read_to_string(runner.join("proton")).ok()?;
    if !script.contains("filelock") {
        return None;
    }
    let ok = Command::new("python3")
        .args(["-c", "import filelock"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(true);
    if ok {
        return None;
    }
    let dir = shim_root.join("python");
    fs::create_dir_all(&dir).ok()?;
    fs::write(dir.join("filelock.py"), FILELOCK_SHIM).ok()?;
    Some(dir)
}

// ------------------------------------------------------------------ after a failure

/// Last `n` meaningful lines of a log (skips Wine's noisy fixme lines).
pub fn log_tail(path: &Path, n: usize) -> Vec<String> {
    let text = fs::read(path)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    let lines: Vec<String> = text
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.contains("fixme:") && !l.starts_with('#'))
        .map(|l| {
            if l.chars().count() > 110 {
                format!("{}…", l.chars().take(109).collect::<String>())
            } else {
                l.to_string()
            }
        })
        .collect();
    lines[lines.len().saturating_sub(n)..].to_vec()
}

/// Explain why a run failed, from its exit code and log text.
pub fn explain(
    code: Option<i32>,
    log: &str,
    kind: RunnerKind,
    prefix: &Path,
    ia32: Option<bool>,
) -> Vec<Problem> {
    if kind == RunnerKind::Native {
        return crate::native::explain(code, log);
    }
    let l = log.to_lowercase();
    let mut v = Vec::new();
    // "OSError: [Errno 8] Exec format error: '/path'" (Python) or "...: Exec format error" (shell)
    if l.contains("exec format error") {
        // Prefer the final "OSError: [Errno 8] ...: '/path'" line over traceback source lines.
        let line = log
            .lines()
            .rev()
            .find(|x| x.to_lowercase().contains("errno 8"))
            .or_else(|| {
                log.lines()
                    .rev()
                    .find(|x| x.to_lowercase().contains("exec format error"))
            })
            .unwrap_or("")
            .trim()
            .to_string();
        let target = line
            .split("rror: '")
            .nth(1)
            .and_then(|r| r.split('\'').next())
            .map(PathBuf::from)
            .filter(|p| p.is_absolute());
        let detail = target.as_deref().map(inspect_exec_target);
        let target_arch = target.as_deref().and_then(crate::runners::elf_arch);
        let is32 = target_arch == Some(crate::runners::Arch::X86)
            || detail
                .as_deref()
                .map(|d| d.contains("32-bit"))
                .unwrap_or(false);
        if let Some(a) = target_arch.filter(|a| !a.runs_here() && *a != crate::runners::Arch::X86) {
            let mut p = arch_problem(kind, a);
            if let Some(d) = &detail {
                p.what = format!("{} — the wrong CPU type for this PC ({}). This Wine/Proton build can't run here.", d, crate::runners::Arch::host().long_label());
            }
            v.push(p);
        } else if is32 || ia32 == Some(false) {
            let mut p = ia32_problem(Severity::Error);
            if let Some(d) = &detail {
                p.what = format!("{} — and your kernel refused to run it: 32-bit support (IA32 emulation) is turned off", d);
            }
            v.push(p);
        } else {
            v.push(Problem::err(
                format!(
                    "The kernel refused to run a file (Exec format error){}",
                    detail.map(|d| format!(": {}", d)).unwrap_or_else(|| format!(": {}", line))
                ),
                "Delete this runner in the ↓ Proton menu and download it again (or choose another one with E). If it's an empty file or a script, the download/extraction was damaged.",
            ));
        }
    }
    let line_with = |needle: &str| {
        log.lines()
            .find(|x| x.to_lowercase().contains(needle))
            .map(|x| x.trim().to_string())
            .unwrap_or_default()
    };
    if l.contains("no module named 'filelock'") {
        v.push(Problem::err(
            "Proton couldn't start: the Python module 'filelock' is missing",
            format!(
                "Install it: {}",
                crate::distro::install(&[crate::distro::Pkg::PythonFilelock])
            ),
        ));
    } else if l.contains("no module named") {
        v.push(Problem::err(
            format!("Proton couldn't start: {}", line_with("no module named")),
            "Install the missing Python module with your package manager (often named python-<module> or python3-<module>), or re-download this Proton.",
        ));
    } else if l.contains("traceback (most recent call last)") && !l.contains("exec format error") {
        v.push(Problem::err(
            format!("Proton's launch script crashed: {}", log.lines().rev().find(|x| !x.trim().is_empty() && !x.starts_with(' ')).unwrap_or("").trim()),
            "Try another Proton version (↓ Proton menu), or delete the prefix if this keeps happening.",
        ));
    }
    // Proton's steam.exe helper: "Failed to create process L"...": <win32 error>"
    if l.contains("ld-linux.so.2") {
        v.push(lib32_problem(Severity::Error));
    } else if l.contains("failed to create process") {
        let line = log
            .lines()
            .rev()
            .find(|x| x.to_lowercase().contains("failed to create process"))
            .unwrap_or("")
            .trim()
            .to_string();
        let code: Option<u32> = line
            .rsplit(':')
            .next()
            .and_then(|t| t.split_whitespace().next())
            .and_then(|t| t.parse().ok());
        let (why, fix) = match code {
            Some(740) => (
                "the program asks for administrator rights (error 740), which Proton's Steam helper can't grant",
                "play_killer starts such programs directly; if you still see this, press E on the game and make sure the runner is Proton, then launch again.",
            ),
            Some(2) | Some(3) => (
                "Windows couldn't find the program (error 2/3)",
                "Check the path (press E) — the file may have been moved or the drive unmounted.",
            ),
            Some(5) => (
                "access was denied (error 5)",
                "Check the file's permissions and that its drive isn't mounted noexec or read-only.",
            ),
            Some(193) | Some(216) => (
                "the file isn't a valid program for this prefix (error 193/216)",
                "Make sure you picked the real .exe, not a damaged or 32/64-bit mismatched file.",
            ),
            _ => (
                "Windows refused to start it",
                "play_killer will retry it directly, without the Steam helper. If it still fails, try another Proton version (press E).",
            ),
        };
        v.push(Problem::err(
            format!(
                "Proton's built-in Steam helper couldn't start the program: {}",
                why
            ),
            fix,
        ));
    }
    if l.contains("is not owned by you") {
        v.push(Problem::err(
            "Wine refused the prefix because another user owns it (often after using sudo)",
            format!("sudo chown -R {}: {}", user_name(), q(prefix)),
        ));
    }
    if l.contains("version mismatch") {
        v.push(Problem::err(
            "A wineserver from a different Wine/Proton version is still running for this prefix",
            format!(
                "Close other games using it, or stop it: WINEPREFIX={} wineserver -k  — then launch again. Using one runner per prefix avoids this.",
                q(&if kind == RunnerKind::Proton { prefix.join("pfx") } else { prefix.to_path_buf() })
            ),
        ));
    }
    if l.contains("could not load kernel32.dll") || l.contains("c0000135") {
        v.push(Problem::err(
            "Wine couldn't load its core libraries — the prefix is damaged or was made by an incompatible Wine version",
            "Set a new, empty prefix for the game (press E → Prefix), or delete the current one and reinstall the game.",
        ));
    }
    if l.contains("bad exe format") || l.contains("not a valid win32") || l.contains("c000007b") {
        v.push(Problem::err(
            "Windows couldn't load the program (wrong architecture or not a Windows executable)",
            "Check you picked the right .exe; 64-bit programs need a 64-bit prefix (the default).",
        ));
    }
    if l.contains("error while loading shared libraries") {
        let line = line_with("error while loading shared libraries");
        v.push(Problem::err(
            format!("A system library is missing: {}", line),
            format!(
                "Install the package that provides it ({} finds it). Non-WoW64 Wine builds also need 32-bit libraries: {} (or use a 'wow64' build).",
                crate::distro::find_file(crate::distro::missing_library(&line)),
                crate::distro::install(&[crate::distro::Pkg::Lib32])
            ),
        ));
    }
    if l.contains("cannot open display")
        || l.contains("no driver could be loaded")
        || l.contains("nodrv_createwindow")
    {
        v.push(Problem::err(
            "The program couldn't open a window: no display is available",
            "Start play_killer from a terminal inside your desktop session (DISPLAY / WAYLAND_DISPLAY must be set).",
        ));
    }
    if l.contains("vkcreateinstance") || l.contains("required vulkan") || l.contains("no vulkan") {
        v.push(Problem::err(
            "DXVK/VKD3D couldn't use Vulkan",
            format!(
                "Install Vulkan drivers: {} (NVIDIA cards use the NVIDIA driver's Vulkan support instead of Mesa's radeon/intel drivers).",
                crate::distro::install(&[crate::distro::Pkg::Vulkan])
            ),
        ));
    }
    if l.contains("permission denied") && v.is_empty() {
        v.push(Problem::err(
            format!("Permission denied: {}", line_with("permission denied")),
            "Check ownership and permissions of the file it names (ls -l), and that its drive isn't mounted read-only or noexec.",
        ));
    }
    if l.contains("need a verb") || l.contains("no compat data path") {
        v.push(Problem::err(
            "Proton was called incorrectly",
            "This is a play_killer bug — please report it with the log.",
        ));
    }
    match code {
        Some(126) => v.push(Problem::err(
            "Exit code 126: a program was found but couldn't be executed",
            "Missing execute permission or a 'noexec' mount — see the checks above, or chmod +x the runner.",
        )),
        Some(127) => v.push(Problem::err(
            "Exit code 127: a required program wasn't found",
            if kind == RunnerKind::Proton { format!("Proton needs python3 ({}).", crate::distro::install(&[crate::distro::Pkg::Python])) } else { "The Wine runner or one of its helper programs is missing — reinstall it.".into() },
        )),
        Some(134) | Some(139) | None => v.push(Problem::err(
            "The runner crashed",
            "Try another Wine/Proton version (press E to change the runner), or a fresh prefix.",
        )),
        _ => {}
    }
    if v.is_empty() {
        v.push(Problem::err(
            format!(
                "The program exited with code {} without a recognisable error",
                code.map(|c| c.to_string()).unwrap_or_else(|| "?".into())
            ),
            "Read the log lines below. Common fixes: try GE-Proton instead of Wine (or the other way round), use a fresh prefix, or install the game's prerequisites (vcredist / .NET) into the prefix.",
        ));
    }
    v
}

/// Explain an error from starting the runner process itself.
pub fn explain_spawn(err: &std::io::Error, program: &Path, kind: RunnerKind) -> Problem {
    if kind == RunnerKind::Native {
        return crate::native::explain_spawn(err, program);
    }
    match err.kind() {
        std::io::ErrorKind::PermissionDenied => Problem::err(
            format!("Permission denied when starting {}", program.display()),
            format!(
                "It isn't executable or sits on a 'noexec' mount. Try: chmod +x {}  — or move the runner to your home drive.",
                q(program)
            ),
        ),
        std::io::ErrorKind::NotFound if program.exists() => Problem::err(
            format!("{} exists but its interpreter is missing", program.display()),
            if kind == RunnerKind::Proton { format!("Proton needs python3: {}", crate::distro::install(&[crate::distro::Pkg::Python])) } else { "Reinstall this Wine build.".to_string() },
        ),
        std::io::ErrorKind::NotFound => Problem::err(format!("{} wasn't found", program.display()), "Press E and choose an installed Wine/Proton."),
        _ => Problem::err(format!("Couldn't start {}: {}", program.display(), err), "See the log, or try another runner."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOUNTS: &str = "/dev/nvme0n1p2 / ext4 rw,relatime 0 0
/dev/sda1 /run/media/me/USB\\040STICK exfat rw,nosuid,nodev,noexec,relatime 0 0
/dev/sdb1 /mnt/games fuseblk rw,nosuid,nodev,relatime,user_id=0 0 0
tmpfs /tmp tmpfs rw,nosuid,nodev,noexec 0 0
/dev/nvme0n1p3 /home ext4 rw,relatime 0 0
";

    #[test]
    fn mounts_are_matched_by_longest_prefix() {
        let m = mount_for(
            MOUNTS,
            Path::new("/home/me/.local/share/play_killer/prefixes/x"),
        )
        .unwrap();
        assert_eq!((m.point.as_str(), m.fstype.as_str()), ("/home", "ext4"));
        let usb = mount_for(
            MOUNTS,
            Path::new("/run/media/me/USB STICK/play_killer_data"),
        )
        .unwrap();
        assert!(usb.noexec() && usb.foreign());
        assert!(mount_for(MOUNTS, Path::new("/mnt/games/Doom"))
            .unwrap()
            .foreign());
        assert!(mount_for(MOUNTS, Path::new("/tmp/x")).unwrap().noexec());
        assert_eq!(
            mount_for(MOUNTS, Path::new("/homework")).unwrap().point,
            "/"
        );
    }

    fn explain_t(code: Option<i32>, log: &str, kind: RunnerKind, prefix: &Path) -> Vec<Problem> {
        explain(code, log, kind, prefix, Some(true))
    }

    #[test]
    fn i386_probe_runs() {
        let dir = std::env::temp_dir().join(format!("pk-ia32-{}", std::process::id()));
        // This machine supports 32-bit programs; a kernel without IA32 emulation returns Some(false).
        assert_ne!(probe_32bit(&dir), Some(false));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn exec_format_error_is_explained() {
        let dir = std::env::temp_dir().join(format!("pk-enoexec-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let elf32 = dir.join("wine-preloader");
        fs::write(&elf32, I386_EXIT0).unwrap();
        let log = format!("Traceback (most recent call last):\n  File \"proton\", line 1\n    raise child_exception_type(errno_num, err_msg, err_filename)  # Exec format error\nOSError: [Errno 8] Exec format error: '{}'\n", elf32.display());
        let e = explain(Some(1), &log, RunnerKind::Proton, &dir, Some(false));
        assert!(
            e[0].what.contains("32-bit Linux program for x86 (i386)"),
            "{:?}",
            e[0]
        );
        assert!(e[0].fix.contains("ia32_emulation"));
        let empty = dir.join("wine");
        fs::write(&empty, b"").unwrap();
        let log = format!(
            "OSError: [Errno 8] Exec format error: '{}'\n",
            empty.display()
        );
        let e = explain(Some(1), &log, RunnerKind::Proton, &dir, Some(true));
        assert!(e[0].what.contains("empty file"), "{:?}", e[0]);
        // classic WoW64 layout detection
        fs::create_dir_all(dir.join("proton/files/lib/wine/i386-unix")).unwrap();
        assert!(needs_32bit_host(RunnerKind::Proton, &dir.join("proton")));
        assert!(!needs_32bit_host(
            RunnerKind::Wine,
            &dir.join("nowine/bin/wine")
        ));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn wrong_cpu_is_blocked_and_explained() {
        if crate::emu::x86().is_some() {
            return; // x86 builds run here through the emulator
        }
        let dir = std::env::temp_dir().join(format!("pk-cpu-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let other = if crate::runners::Arch::host() == crate::runners::Arch::Aarch64 {
            crate::runners::Arch::X86_64
        } else {
            crate::runners::Arch::Aarch64
        };
        let exe = dir.join("g.exe");
        fs::write(&exe, b"MZ").unwrap();
        let probs = preflight(&Check {
            kind: RunnerKind::Proton,
            runner: &dir,
            exe: &exe,
            prefix: &dir.join("p"),
            ia32: Some(true),
            arch: Some(other),
        });
        assert_eq!(probs.len(), 1);
        assert!(
            (probs[0].what.contains("can't run here")
                && probs[0].fix.contains("Installed Wine/Proton"))
                || (probs[0].what.contains("no x86 emulator") && probs[0].fix.contains("FEX-Emu")),
            "{:?}",
            probs
        );
        // Exec format error on an aarch64 ELF names the CPU mismatch
        let mut elf = vec![
            0x7f, b'E', b'L', b'F', 2, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0,
        ];
        elf.extend_from_slice(
            &(if other == crate::runners::Arch::Aarch64 {
                0xb7u16
            } else {
                0x3eu16
            })
            .to_le_bytes(),
        );
        elf.extend_from_slice(&[0u8; 44]);
        let bin = dir.join("wineserver");
        fs::write(&bin, &elf).unwrap();
        let log = format!(
            "OSError: [Errno 8] Exec format error: '{}'\n",
            bin.display()
        );
        let e = explain(Some(1), &log, RunnerKind::Proton, &dir, Some(true));
        assert!(e[0].what.contains("wrong CPU type"), "{:?}", e[0]);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn explains_steam_helper_failure() {
        let p = Path::new("/home/me/pfx");
        let log = r#"protonfixes[16756] WARN: Skipping fix execution...
init: unable to load native steamclient library
0024:err:steam:run_process Failed to create process L""Z:\home\me\setup.exe"": 740"#;
        let e = explain_t(Some(1), log, RunnerKind::Proton, p);
        assert!(e[0].what.contains("administrator rights"), "{:?}", e);
        let e = explain_t(
            Some(1),
            "0024:err:steam:run_process failed to create process\n",
            RunnerKind::Proton,
            p,
        );
        assert!(e[0].what.contains("Steam helper"), "{:?}", e);
    }

    #[test]
    fn explains_common_failures() {
        let p = Path::new("/home/me/pfx");
        let e = explain_t(Some(1), "Traceback (most recent call last):\n  File \"proton\", line 12\nModuleNotFoundError: No module named 'filelock'\n", RunnerKind::Proton, p);
        assert!(e[0].fix.contains("filelock"));
        let e = explain_t(
            Some(1),
            "wine: '/home/me/pfx' is not owned by you\n",
            RunnerKind::Wine,
            p,
        );
        assert!(e[0].fix.contains("chown -R"));
        let e = explain_t(
            Some(1),
            "wine client error:0: version mismatch 800/761.\n",
            RunnerKind::Wine,
            p,
        );
        assert!(e[0].fix.contains("wineserver -k"));
        let e = explain_t(Some(127), "", RunnerKind::Proton, p);
        assert!(e[0].fix.contains("python"));
        let e = explain_t(Some(1), "something odd\n", RunnerKind::Wine, p);
        assert!(e[0].what.contains("code 1"));
    }

    #[test]
    fn preflight_catches_bad_files() {
        let root = std::env::temp_dir().join(format!("pk-diag-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let fake = root.join("game.exe");
        fs::write(&fake, b"PK\x03\x04 not a program").unwrap();
        let wine = root.join("wine");
        fs::write(&wine, "#!/bin/sh\n").unwrap(); // not executable
        let probs = preflight(&Check {
            kind: RunnerKind::Wine,
            runner: &wine,
            exe: &fake,
            prefix: &root.join("pfx"),
            ia32: Some(true),
            arch: None,
        });
        let errs: Vec<_> = probs
            .iter()
            .filter(|p| p.severity == Severity::Error)
            .map(|p| p.what.clone())
            .collect();
        assert!(
            errs.iter().any(|w| w.contains("isn't a Windows program")),
            "{:?}",
            errs
        );
        assert!(
            errs.iter().any(|w| w.contains("not executable")),
            "{:?}",
            errs
        );
        // a Proton prefix used with Wine
        fs::create_dir_all(root.join("pfx/pfx")).unwrap();
        fs::write(&fake, b"MZ\x90\x00").unwrap();
        let probs = preflight(&Check {
            kind: RunnerKind::Wine,
            runner: &wine,
            exe: &fake,
            prefix: &root.join("pfx"),
            ia32: Some(true),
            arch: None,
        });
        assert!(probs.iter().any(|p| p.what.contains("created by Proton")));
        assert!(!probs
            .iter()
            .any(|p| p.what.contains("isn't a Windows program")));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn filelock_shim_works_like_proton_uses_it() {
        let root = std::env::temp_dir().join(format!("pk-shim-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("filelock.py"), FILELOCK_SHIM).unwrap();
        let script = format!(
            "from filelock import FileLock\nl = FileLock({:?}, timeout=-1)\nwith l:\n    with l:\n        assert l.is_locked\n    assert l.is_locked\nassert not l.is_locked\nprint('ok')\n",
            root.join("dist.lock").to_string_lossy()
        );
        let out = Command::new("python3")
            .arg("-I")
            .arg("-c")
            .arg(format!(
                "import sys; sys.path.insert(0, {:?})\n{}",
                root.to_string_lossy(),
                script
            ))
            .output();
        if let Ok(out) = out {
            assert_eq!(
                String::from_utf8_lossy(&out.stdout).trim(),
                "ok",
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        let _ = fs::remove_dir_all(root);
    }
}
