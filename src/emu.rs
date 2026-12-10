//! Running x86-64 Wine/Proton builds on 64-bit ARM through an x86 emulator (FEX-Emu or Box64).
//!
//! Both can register themselves with the kernel (binfmt_misc), so x86 programs, including the
//! ones Wine and Proton start themselves, run transparently. Without that registration, a Wine
//! runner can still be started through the emulator's own binary (`box64 wine …`), but Proton
//! (a Python script that starts Wine itself) can't.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Fex,
    Box64,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Fex => "FEX-Emu",
            Kind::Box64 => "Box64",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Emulator {
    pub kind: Kind,
    /// x86-64 programs start through the kernel's binfmt_misc registration.
    pub binfmt: bool,
    /// 32-bit x86 programs work too (FEX's x86 handler with its rootfs, or Box86).
    pub i386: bool,
    /// The emulator program, for starting a runner through it when `binfmt` is false.
    pub bin: Option<PathBuf>,
}

/// One binfmt_misc entry: (enabled, interpreter, ELF machine it matches).
fn parse_binfmt(text: &str) -> Option<(bool, String, u16)> {
    let mut enabled = false;
    let mut interp = None;
    let mut magic = None;
    for line in text.lines() {
        let line = line.trim();
        if line == "enabled" {
            enabled = true;
        } else if let Some(i) = line.strip_prefix("interpreter ") {
            interp = Some(i.trim().to_string());
        } else if let Some(m) = line.strip_prefix("magic ") {
            magic = Some(m.trim().to_string());
        }
    }
    // ELF magic + class/data/version …, e_type, then e_machine at byte 18 (little-endian)
    let m = magic?;
    if !m.starts_with("7f454c46") || m.len() < 40 {
        return None;
    }
    let machine = u16::from_str_radix(&m[36..40], 16).ok()?.swap_bytes();
    Some((enabled, interp?, machine))
}

fn kind_of(path: &str) -> Option<Kind> {
    let name = Path::new(path)
        .file_name()?
        .to_string_lossy()
        .to_lowercase();
    if name.starts_with("fex") {
        Some(Kind::Fex)
    } else if name.starts_with("box64") || name.starts_with("box86") {
        Some(Kind::Box64)
    } else {
        None
    }
}

/// Reads the binfmt_misc folder: the emulator registered for x86-64, and whether one is
/// registered for 32-bit x86.
fn from_binfmt(dir: &Path) -> Option<(Kind, bool)> {
    let mut x64 = None;
    let mut x86 = false;
    for e in fs::read_dir(dir).ok()?.flatten() {
        let name = e.file_name();
        if name == "register" || name == "status" {
            continue;
        }
        let Some((enabled, interp, machine)) = fs::read_to_string(e.path())
            .ok()
            .and_then(|t| parse_binfmt(&t))
        else {
            continue;
        };
        if !enabled {
            continue;
        }
        match machine {
            0x3e => x64 = x64.or(kind_of(&interp)).or(Some(Kind::Box64)),
            0x03 => x86 = true,
            _ => {}
        }
    }
    x64.map(|k| (k, x86))
}

fn detect(binfmt_dir: &Path) -> Option<Emulator> {
    if let Some((kind, i386)) = from_binfmt(binfmt_dir) {
        let bin = match kind {
            Kind::Fex => crate::runners::which("FEXInterpreter"),
            Kind::Box64 => crate::runners::which("box64"),
        };
        return Some(Emulator {
            kind,
            binfmt: true,
            // FEX's rootfs images carry the 32-bit x86 libraries too
            i386: i386 || kind == Kind::Fex,
            bin,
        });
    }
    if let Some(bin) = crate::runners::which("FEXInterpreter") {
        return Some(Emulator {
            kind: Kind::Fex,
            binfmt: false,
            i386: true,
            bin: Some(bin),
        });
    }
    crate::runners::which("box64").map(|bin| Emulator {
        kind: Kind::Box64,
        binfmt: false,
        i386: crate::runners::which("box86").is_some(),
        bin: Some(bin),
    })
}

/// The x86 emulator on an ARM64 computer (None on x86 computers or when none is installed).
/// `PLAY_KILLER_X86_EMU=fex|box64|none` overrides the detection (for testing).
pub fn x86() -> Option<&'static Emulator> {
    static E: OnceLock<Option<Emulator>> = OnceLock::new();
    E.get_or_init(|| {
        if let Ok(v) = std::env::var("PLAY_KILLER_X86_EMU") {
            let kind = match v.as_str() {
                "fex" => Kind::Fex,
                "box64" => Kind::Box64,
                _ => return None,
            };
            return Some(Emulator {
                kind,
                binfmt: true,
                i386: kind == Kind::Fex,
                bin: None,
            });
        }
        if crate::runners::Arch::host() != crate::runners::Arch::Aarch64 {
            return None;
        }
        detect(Path::new("/proc/sys/fs/binfmt_misc"))
    })
    .as_ref()
}

/// The fix text when there's no emulator (or it isn't registered).
pub fn install_hint() -> &'static str {
    "Install an x86-64 emulator and enable its binfmt support so x86 programs start automatically: FEX-Emu (fex-emu.com; Ubuntu: sudo add-apt-repository ppa:fex-emu/fex, then install fex-emu-armv8.2 on a Raspberry Pi 5 or fex-emu-armv8.0 on a Pi 4, and run FEXRootFSFetcher) or Box64 (github.com/ptitSeb/box64; packaged by several distributions, and add Box86 for 32-bit programs)."
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEX: &str = "enabled\ninterpreter /usr/bin/FEXInterpreter\nflags: POCF\noffset 0\nmagic 7f454c4602010100000000000000000002003e00\nmask fffffffffffefe00fffffffffffffffffeffffff\n";
    const FEX32: &str = "enabled\ninterpreter /usr/bin/FEXInterpreter\nflags: POCF\noffset 0\nmagic 7f454c4601010100000000000000000002000300\nmask fffffffffffefe00fffffffffffffffffeffffff\n";
    const BOX: &str = "disabled\ninterpreter /usr/local/bin/box64\nflags: \noffset 0\nmagic 7f454c4602010100000000000000000002003e00\nmask fffffffffffefe00fffffffffffffffffeffffff\n";

    #[test]
    fn reads_binfmt_entries() {
        assert_eq!(
            parse_binfmt(FEX),
            Some((true, "/usr/bin/FEXInterpreter".into(), 0x3e))
        );
        assert_eq!(parse_binfmt(FEX32).map(|e| e.2), Some(0x03));
        assert_eq!(parse_binfmt(BOX).map(|e| e.0), Some(false));
        assert_eq!(parse_binfmt("enabled\ninterpreter /x\n"), None);

        let dir = std::env::temp_dir().join(format!("pk-binfmt-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("status"), "enabled\n").unwrap();
        fs::write(dir.join("box64"), BOX).unwrap();
        assert_eq!(from_binfmt(&dir), None, "disabled entries don't count");
        fs::write(dir.join("FEX-x86_64"), FEX).unwrap();
        assert_eq!(from_binfmt(&dir), Some((Kind::Fex, false)));
        fs::write(dir.join("FEX-x86"), FEX32).unwrap();
        assert_eq!(from_binfmt(&dir), Some((Kind::Fex, true)));
        let e = detect(&dir).unwrap();
        assert!(e.binfmt && e.i386 && e.kind == Kind::Fex);
        let _ = fs::remove_dir_all(dir);
    }
}
