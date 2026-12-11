//! Which Linux distribution this is, so advice names the right package manager and packages.
//!
//! The family comes from `/etc/os-release` (`ID`, then `ID_LIKE`), so derivatives such as
//! Mint, Pop!_OS, Raspberry Pi OS, Manjaro, EndeavourOS, CachyOS, Nobara or openSUSE Leap get
//! their parent's commands. Image-based systems (Fedora Atomic / Bazzite, SteamOS) get advice
//! that works there. `PLAY_KILLER_DISTRO` (arch, debian, fedora, atomic, suse, steamos, other)
//! overrides the detection.

use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Arch,
    /// Debian, Ubuntu and everything based on them.
    Debian,
    Fedora,
    /// Fedora Atomic desktops (Silverblue, Kinoite, Bazzite…): packages are layered with
    /// rpm-ostree.
    FedoraAtomic,
    Suse,
    /// SteamOS: Arch-based, but its system is read-only.
    SteamOs,
    Other,
}

/// Something play_killer may tell the user to install.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pkg {
    Wine,
    /// Unpacks .cab files; winetricks needs it for most runtimes.
    Cabextract,
    /// A downloader for winetricks (it also takes wget or aria2c).
    Curl,
    Python,
    PythonFilelock,
    Flatpak,
    Fuse2,
    /// The Vulkan loader and Mesa's Vulkan drivers, 64- and 32-bit.
    Vulkan,
    /// The 32-bit libraries non-WoW64 Wine builds need.
    Lib32,
    Gamescope,
    MangoHud,
    GameMode,
}

impl Family {
    fn parse(name: &str) -> Option<Family> {
        Some(match name {
            "arch" => Family::Arch,
            "steamos" => Family::SteamOs,
            "debian" | "ubuntu" | "raspbian" => Family::Debian,
            "fedora" | "rhel" | "centos" => Family::Fedora,
            "atomic" => Family::FedoraAtomic,
            "suse" | "opensuse" | "sles" => Family::Suse,
            "other" => Family::Other,
            _ if name.starts_with("opensuse") => Family::Suse,
            _ => return None,
        })
    }

    /// The family `/etc/os-release` describes. `ostree` says whether the system is an
    /// rpm-ostree (atomic) one.
    pub fn from_os_release(text: &str, ostree: bool) -> Family {
        let field = |key: &str| {
            text.lines()
                .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
                .map(|v| v.trim().trim_matches('"').to_lowercase())
                .unwrap_or_default()
        };
        let id = field("ID");
        let like = field("ID_LIKE");
        let family = std::iter::once(id.as_str())
            .chain(like.split_whitespace())
            .find_map(Family::parse)
            .unwrap_or(Family::Other);
        if family == Family::Fedora && ostree {
            Family::FedoraAtomic
        } else {
            family
        }
    }

    /// Package names for `p`, or None where it can't be installed this way.
    fn packages(self, p: Pkg) -> Option<&'static str> {
        use Family::*;
        use Pkg::*;
        Some(match (self, p) {
            (Other, _) => return None,
            (_, Flatpak) => "flatpak",
            (_, Cabextract) => "cabextract",
            (_, Curl) => "curl",
            (_, Wine) => "wine",
            (_, Gamescope) => "gamescope",
            (Arch | SteamOs, MangoHud) => "mangohud lib32-mangohud",
            (_, MangoHud) => "mangohud",
            (Arch | SteamOs, GameMode) => "gamemode lib32-gamemode",
            (_, GameMode) => "gamemode",
            (Arch | SteamOs, Python) => "python",
            (_, Python) => "python3",
            (Arch | SteamOs, PythonFilelock) => "python-filelock",
            (_, PythonFilelock) => "python3-filelock",
            (Arch | SteamOs, Fuse2) => "fuse2",
            (Debian, Fuse2) => "libfuse2t64",
            (Fedora | FedoraAtomic, Fuse2) => "fuse-libs",
            (Suse, Fuse2) => "libfuse2",
            (Arch | SteamOs, Vulkan) => {
                "vulkan-icd-loader lib32-vulkan-icd-loader vulkan-radeon lib32-vulkan-radeon vulkan-intel lib32-vulkan-intel"
            }
            (Debian, Vulkan) => "libvulkan1 libvulkan1:i386 mesa-vulkan-drivers mesa-vulkan-drivers:i386",
            (Fedora | FedoraAtomic, Vulkan) => {
                "vulkan-loader vulkan-loader.i686 mesa-vulkan-drivers mesa-vulkan-drivers.i686"
            }
            (Suse, Vulkan) => "libvulkan1 libvulkan1-32bit libvulkan_radeon libvulkan_intel",
            (Arch | SteamOs, Lib32) => "lib32-glibc lib32-gcc-libs lib32-freetype2 lib32-mesa",
            (Debian, Lib32) => "libc6:i386 libfreetype6:i386 libgl1:i386",
            (Fedora | FedoraAtomic, Lib32) => "glibc.i686 freetype.i686 mesa-libGL.i686",
            (Suse, Lib32) => "glibc-32bit libfreetype6-32bit Mesa-libGL1-32bit",
        })
    }

    /// The command that installs `pkgs`, with any step it needs first.
    pub fn install_cmd(self, pkgs: &[Pkg]) -> Option<String> {
        let names: Vec<&str> = pkgs
            .iter()
            .map(|p| self.packages(*p))
            .collect::<Option<_>>()?;
        let names = names.join(" ");
        let i386 = pkgs.iter().any(|p| matches!(p, Pkg::Lib32 | Pkg::Vulkan));
        Some(match self {
            Family::Arch if i386 => format!(
                "enable [multilib] in /etc/pacman.conf, then: sudo pacman -Syu {}",
                names
            ),
            Family::Arch => format!("sudo pacman -S {}", names),
            Family::SteamOs => format!(
                "SteamOS's system is read-only, so prefer a Flatpak or play_killer's Proton downloads; otherwise: sudo steamos-readonly disable && sudo pacman -S {} (SteamOS updates undo this)",
                names
            ),
            Family::Debian if i386 => format!(
                "sudo dpkg --add-architecture i386 && sudo apt update && sudo apt install {}",
                names
            ),
            Family::Debian if pkgs.contains(&Pkg::Fuse2) => format!(
                "sudo apt install {} (libfuse2 on releases before Ubuntu 24.04 / Debian 13)",
                names
            ),
            Family::Debian => format!("sudo apt install {}", names),
            Family::Fedora => format!("sudo dnf install {}", names),
            Family::FedoraAtomic => {
                format!("rpm-ostree install {} and restart the computer", names)
            }
            Family::Suse => format!("sudo zypper install {}", names),
            Family::Other => unreachable!(),
        })
    }

    /// How to find the package that has a file.
    pub fn find_file_cmd(self, file: &str) -> String {
        match self {
            Family::Arch | Family::SteamOs => format!("pacman -F {}", file),
            Family::Debian => format!("apt-file search {}", file),
            Family::Fedora | Family::FedoraAtomic => format!("dnf provides '*/{}'", file),
            Family::Suse => format!("zypper search --provides {}", file),
            Family::Other => format!("search your distribution's packages for {}", file),
        }
    }
}

/// This system's family (read once).
pub fn family() -> Family {
    static F: OnceLock<Family> = OnceLock::new();
    *F.get_or_init(|| {
        if let Some(f) = std::env::var("PLAY_KILLER_DISTRO")
            .ok()
            .and_then(|v| Family::parse(&v.to_lowercase()))
        {
            return f;
        }
        let text = std::fs::read_to_string("/etc/os-release")
            .or_else(|_| std::fs::read_to_string("/usr/lib/os-release"))
            .unwrap_or_default();
        Family::from_os_release(&text, std::path::Path::new("/run/ostree-booted").exists())
    })
}

/// "Install it: <command>", or general advice where the distribution isn't known.
pub fn install(pkgs: &[Pkg]) -> String {
    install_for(family(), pkgs)
}

pub fn install_for(f: Family, pkgs: &[Pkg]) -> String {
    match f.install_cmd(pkgs) {
        Some(c) => c,
        None => format!(
            "install {} with your distribution's package manager",
            pkgs.iter()
                .map(|p| match p {
                    Pkg::Wine => "Wine",
                    Pkg::Cabextract => "cabextract",
                    Pkg::Curl => "curl",
                    Pkg::Python => "Python 3",
                    Pkg::PythonFilelock => "Python's filelock module",
                    Pkg::Flatpak => "Flatpak",
                    Pkg::Fuse2 => "FUSE 2 (libfuse.so.2)",
                    Pkg::Vulkan =>
                        "the Vulkan loader and your GPU's Vulkan driver (64- and 32-bit)",
                    Pkg::Lib32 => "the 32-bit (i386/i686) glibc, freetype and OpenGL libraries",
                    Pkg::Gamescope => "Gamescope",
                    Pkg::MangoHud => "MangoHud",
                    Pkg::GameMode => "GameMode",
                })
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// How to remove a package-manager-installed program.
pub fn remove(pkg: &str) -> String {
    match family() {
        Family::Arch => format!("sudo pacman -R {}", pkg),
        Family::SteamOs => format!(
            "sudo pacman -R {} (after sudo steamos-readonly disable)",
            pkg
        ),
        Family::Debian => format!("sudo apt remove {}", pkg),
        Family::Fedora => format!("sudo dnf remove {}", pkg),
        Family::FedoraAtomic => format!("rpm-ostree uninstall {}", pkg),
        Family::Suse => format!("sudo zypper remove {}", pkg),
        Family::Other => format!("remove the {} package with your package manager", pkg),
    }
}

pub fn find_file(file: &str) -> String {
    family().find_file_cmd(file)
}

/// The library named in a "error while loading shared libraries: libX.so.1: cannot open…"
/// message, or a placeholder.
pub fn missing_library(line: &str) -> &str {
    line.split_once("shared libraries:")
        .and_then(|(_, rest)| rest.split(':').next())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("<library name>")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn families() {
        let f = |t: &str| Family::from_os_release(t, false);
        assert_eq!(f("ID=arch\n"), Family::Arch);
        assert_eq!(f("ID=cachyos\nID_LIKE=arch\n"), Family::Arch);
        assert_eq!(f("ID=steamos\nID_LIKE=arch\n"), Family::SteamOs);
        assert_eq!(
            f("ID=linuxmint\nID_LIKE=\"ubuntu debian\"\n"),
            Family::Debian
        );
        assert_eq!(f("ID=debian\nNAME=\"Raspberry Pi OS\""), Family::Debian);
        assert_eq!(
            f("ID=nobara\nID_LIKE=\"rhel centos fedora\"\n"),
            Family::Fedora
        );
        assert_eq!(
            f("ID=opensuse-tumbleweed\nID_LIKE=\"opensuse suse\"\n"),
            Family::Suse
        );
        assert_eq!(f("ID=nixos\n"), Family::Other);
        assert_eq!(f(""), Family::Other);
        assert_eq!(
            Family::from_os_release("ID=bazzite\nID_LIKE=\"fedora\"\n", true),
            Family::FedoraAtomic
        );
    }

    #[test]
    fn library_name() {
        assert_eq!(
            missing_library("./game: error while loading shared libraries: libSDL2-2.0.so.0: cannot open shared object file"),
            "libSDL2-2.0.so.0"
        );
        assert_eq!(missing_library("something else"), "<library name>");
    }

    #[test]
    fn commands() {
        assert_eq!(
            install_for(Family::Arch, &[Pkg::Fuse2]),
            "sudo pacman -S fuse2"
        );
        assert!(install_for(Family::Debian, &[Pkg::Lib32])
            .starts_with("sudo dpkg --add-architecture i386"));
        assert!(install_for(Family::Arch, &[Pkg::Lib32]).starts_with("enable [multilib]"));
        assert_eq!(
            install_for(Family::Fedora, &[Pkg::Python, Pkg::PythonFilelock]),
            "sudo dnf install python3 python3-filelock"
        );
        assert_eq!(
            install_for(Family::FedoraAtomic, &[Pkg::Wine]),
            "rpm-ostree install wine and restart the computer"
        );
        assert_eq!(
            install_for(Family::Suse, &[Pkg::Flatpak]),
            "sudo zypper install flatpak"
        );
        assert!(install_for(Family::Other, &[Pkg::Fuse2]).contains("libfuse.so.2"));
        assert!(install_for(Family::SteamOs, &[Pkg::Wine]).contains("read-only"));
    }
}
