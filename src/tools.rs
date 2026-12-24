//! Gamescope, MangoHud and GameMode: programs a game can be started through, switched on per
//! game on its options page. They wrap the launch command the way Steam's launch options
//! (`gamemoderun gamescope -f -- mangohud %command%`) do. A memory limit runs the game in a
//! systemd scope with a RAM ceiling, outside the rest.

use crate::diagnose::Problem;
use crate::distro::{self, Pkg};
use crate::runners::which;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;

/// Which tools a game starts through.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tools {
    pub gamemode: bool,
    pub mangohud: bool,
    pub gamescope: bool,
    /// Gamescope's options (empty: `-f`, full screen at the display's size).
    pub gamescope_args: String,
    /// RAM the game may use, in GB (0: no limit). Past it the system moves the game's memory
    /// to swap; with no swap left, only the game is stopped, never the desktop.
    #[serde(skip_serializing_if = "is_zero")]
    pub memory_limit_gb: u32,
}

fn is_zero(v: &u32) -> bool {
    *v == 0
}

/// Whether the user's systemd instance is there to start scopes (systemd-run --user).
pub fn user_systemd() -> bool {
    which("systemd-run").is_some()
        && std::env::var_os("XDG_RUNTIME_DIR")
            .is_some_and(|d| PathBuf::from(d).join("systemd/private").exists())
}

/// One of the tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    GameMode,
    MangoHud,
    Gamescope,
}

pub const DEFAULT_GAMESCOPE_ARGS: &str = "-f";

/// The Flatpak extension that brings MangoHud into Flatpak apps.
pub const MANGOHUD_FLATPAK: &str = "org.freedesktop.Platform.VulkanLayer.MangoHud";

impl Tool {
    pub const ALL: [Tool; 3] = [Tool::GameMode, Tool::MangoHud, Tool::Gamescope];

    pub fn name(self) -> &'static str {
        match self {
            Tool::GameMode => "GameMode",
            Tool::MangoHud => "MangoHud",
            Tool::Gamescope => "Gamescope",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Tool::GameMode => "asks the system for full CPU and GPU performance while playing",
            Tool::MangoHud => "overlay with frame rate, frame times, CPU/GPU load",
            Tool::Gamescope => "runs the game in its own compositor: scaling, frame limits, HDR",
        }
    }

    /// The program it's started with.
    pub fn program(self) -> &'static str {
        match self {
            Tool::GameMode => "gamemoderun",
            Tool::MangoHud => "mangohud",
            Tool::Gamescope => "gamescope",
        }
    }

    fn pkg(self) -> Pkg {
        match self {
            Tool::GameMode => Pkg::GameMode,
            Tool::MangoHud => Pkg::MangoHud,
            Tool::Gamescope => Pkg::Gamescope,
        }
    }
}

impl Tools {
    pub fn on(&self, t: Tool) -> bool {
        match t {
            Tool::GameMode => self.gamemode,
            Tool::MangoHud => self.mangohud,
            Tool::Gamescope => self.gamescope,
        }
    }

    pub fn toggle(&mut self, t: Tool) {
        let v = match t {
            Tool::GameMode => &mut self.gamemode,
            Tool::MangoHud => &mut self.mangohud,
            Tool::Gamescope => &mut self.gamescope,
        };
        *v = !*v;
    }

    pub fn any(&self) -> bool {
        Tool::ALL.iter().any(|t| self.on(*t)) || self.memory_limit_gb > 0
    }

    /// The memory limit in words, for the options page and the log.
    pub fn memory_limit(&self) -> String {
        match self.memory_limit_gb {
            0 => "no limit".to_string(),
            n => format!("{n} GB"),
        }
    }

    /// Gamescope's options as typed, or the default.
    pub fn gamescope_args(&self) -> String {
        match self.gamescope_args.trim() {
            "" => DEFAULT_GAMESCOPE_ARGS.to_string(),
            a => a.to_string(),
        }
    }

    /// The programs put in front of the game's command, in order. With Gamescope, MangoHud
    /// runs as Gamescope's own overlay (`--mangoapp`), which is the way that works inside it;
    /// a Flatpak app gets MangoHud through `MANGOHUD=1` and the Flatpak extension instead.
    pub fn prefix(&self, flatpak: bool) -> Vec<String> {
        let mut v = Vec::new();
        if self.memory_limit_gb > 0 {
            // A scope runs the command as the same process (play_killer still waits on it),
            // in its own cgroup with the ceiling.
            v.extend(
                [
                    "systemd-run",
                    "--user",
                    "--scope",
                    "--quiet",
                    "--collect",
                    "-p",
                ]
                .map(String::from),
            );
            v.push(format!("MemoryMax={}G", self.memory_limit_gb));
            v.push("--".to_string());
        }
        if self.gamemode {
            v.push("gamemoderun".to_string());
        }
        if self.gamescope {
            v.push("gamescope".to_string());
            v.extend(crate::library::split_args(&self.gamescope_args()));
            if self.mangohud && !v.iter().any(|a| a == "--mangoapp") {
                v.push("--mangoapp".to_string());
            }
            v.push("--".to_string());
        } else if self.mangohud && !flatpak {
            v.push("mangohud".to_string());
        }
        v
    }

    /// What's missing to start the game this way: errors for tools that aren't installed.
    pub fn problems(&self, flatpak: bool) -> Vec<Problem> {
        let mut v = Vec::new();
        for t in Tool::ALL.into_iter().filter(|t| self.on(*t)) {
            // MangoHud inside Gamescope or a Flatpak doesn't use the `mangohud` program.
            if t == Tool::MangoHud && (self.gamescope || flatpak) {
                continue;
            }
            if which(t.program()).is_none() {
                v.push(Problem::err(
                    format!(
                        "{} is switched on for this game but isn't installed",
                        t.name()
                    ),
                    format!(
                        "Install it ({}), or switch it off on the game's options page.",
                        distro::install(&[t.pkg()])
                    ),
                ));
            }
        }
        if self.memory_limit_gb > 0 && !user_systemd() {
            v.push(Problem::err(
                "A memory limit is set for this game, but this system can't apply one",
                "Memory limits need systemd's user session (systemd-run --user). Set the limit \
                 to 0 on the game's Proton options page to start it without one.",
            ));
        }
        if self.mangohud && self.gamescope && which("mangoapp").is_none() {
            v.push(Problem::err(
                "MangoHud inside Gamescope needs MangoHud's mangoapp, which isn't installed",
                format!(
                    "Install MangoHud ({}), or switch MangoHud off.",
                    distro::install(&[Pkg::MangoHud])
                ),
            ));
        }
        if self.mangohud && flatpak && !self.gamescope && !flatpak_extension(MANGOHUD_FLATPAK) {
            v.push(Problem::warn(
                "MangoHud for Flatpak apps comes as a Flatpak extension, which isn't installed",
                format!(
                    "flatpak install flathub {}//24.08 (use the version of the app's runtime); without it the game starts without the overlay.",
                    MANGOHUD_FLATPAK
                ),
            ));
        }
        v
    }

    /// `cmd` started through the tools that are on. A Flatpak app (`flatpak run …`) gets
    /// `--env=MANGOHUD=1` for MangoHud.
    pub fn wrap(&self, cmd: Command) -> Command {
        let flatpak = is_flatpak_run(&cmd);
        let mut args: Vec<OsString> = cmd.get_args().map(|a| a.to_owned()).collect();
        if self.mangohud && flatpak && !self.gamescope {
            args.insert(1, "--env=MANGOHUD=1".into());
        }
        let pre = self.prefix(flatpak);
        if pre.is_empty() && args.len() == cmd.get_args().count() {
            return cmd;
        }
        let mut all: Vec<OsString> = pre.into_iter().map(OsString::from).collect();
        all.push(cmd.get_program().to_owned());
        all.extend(args);
        let mut c = Command::new(&all[0]);
        c.args(&all[1..]);
        for (k, v) in cmd.get_envs() {
            match v {
                Some(v) => c.env(k, v),
                None => c.env_remove(k),
            };
        }
        if let Some(d) = cmd.get_current_dir() {
            c.current_dir(d);
        }
        c
    }
}

fn is_flatpak_run(cmd: &Command) -> bool {
    PathBuf::from(cmd.get_program()).file_name() == Some("flatpak".as_ref())
        && cmd.get_args().next() == Some("run".as_ref())
}

/// Whether a Flatpak runtime extension (any branch) is installed.
fn flatpak_extension(id: &str) -> bool {
    crate::native::flatpak_dirs()
        .iter()
        .any(|d| d.join("runtime").join(id).is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(c: &Command) -> Vec<String> {
        std::iter::once(c.get_program())
            .chain(c.get_args())
            .map(|s| s.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn wraps_commands() {
        let mut base = Command::new("/opt/proton/proton");
        base.args(["run", "game.exe"])
            .env("WINEPREFIX", "/p")
            .current_dir("/tmp");
        let none = Tools::default();
        assert_eq!(argv(&none.wrap(Command::new("x"))), ["x"]);

        let mut t = Tools {
            gamemode: true,
            mangohud: true,
            ..Default::default()
        };
        let c = t.wrap(base);
        assert_eq!(
            argv(&c),
            [
                "gamemoderun",
                "mangohud",
                "/opt/proton/proton",
                "run",
                "game.exe"
            ]
        );
        assert!(c
            .get_envs()
            .any(|(k, v)| k == "WINEPREFIX" && v == Some("/p".as_ref())));
        assert_eq!(c.get_current_dir(), Some(std::path::Path::new("/tmp")));

        t.gamescope = true;
        t.gamescope_args = "-W 1920 -H 1080 -r 60".into();
        let mut g = Command::new("/usr/bin/game");
        g.arg("--x");
        assert_eq!(
            argv(&t.wrap(g)),
            [
                "gamemoderun",
                "gamescope",
                "-W",
                "1920",
                "-H",
                "1080",
                "-r",
                "60",
                "--mangoapp",
                "--",
                "/usr/bin/game",
                "--x"
            ]
        );

        let fp = Tools {
            mangohud: true,
            ..Default::default()
        };
        let mut f = Command::new("flatpak");
        f.args(["run", "org.x.Y", "rom.iso"]);
        assert_eq!(
            argv(&fp.wrap(f)),
            ["flatpak", "run", "--env=MANGOHUD=1", "org.x.Y", "rom.iso"]
        );
        let gs = Tools {
            gamescope: true,
            ..Default::default()
        };
        assert_eq!(gs.prefix(false), ["gamescope", "-f", "--"]);
    }

    #[test]
    fn memory_limit_wraps_outside_the_rest() {
        let t = Tools {
            gamemode: true,
            memory_limit_gb: 12,
            ..Default::default()
        };
        assert!(t.any());
        let mut c = Command::new("wine");
        c.arg("game.exe");
        assert_eq!(
            argv(&t.wrap(c)),
            [
                "systemd-run",
                "--user",
                "--scope",
                "--quiet",
                "--collect",
                "-p",
                "MemoryMax=12G",
                "--",
                "gamemoderun",
                "wine",
                "game.exe"
            ]
        );
        assert_eq!(t.memory_limit(), "12 GB");
        assert_eq!(Tools::default().memory_limit(), "no limit");
        // Left out of the saved library when there's none.
        let json = serde_json::to_string(&Tools::default()).unwrap();
        assert!(!json.contains("memory_limit_gb"));
    }

    #[test]
    fn missing_tools_are_errors() {
        let t = Tools {
            gamescope: true,
            gamescope_args: "-f".into(),
            ..Default::default()
        };
        let p = t.problems(false);
        if which("gamescope").is_none() {
            assert_eq!(p.len(), 1);
            assert!(p[0].what.contains("Gamescope"));
            assert!(p[0].fix.contains("switch it off"));
        }
        assert!(Tools::default().problems(true).is_empty());
    }
}
