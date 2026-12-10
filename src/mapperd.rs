//! The in-game mapper process (`play_killer --mapper <profile.json> <vid> <pid>`).
//!
//! Started by the launcher right before a game and killed when the game exits. It reads the
//! real controller through SDL3, runs the mapping engine and drives the virtual devices.
//! The first line on stdout is a JSON status the launcher waits for.
//!
//! With PLAY_KILLER_INGAME_MENU=1 it also passes the Guide button to the launcher (one JSON
//! `PadSignal` per line) for the in-game menu. While the launcher says the menu is open
//! ("menu 1" on stdin) every input goes to the launcher and the game sees a neutral pad.

use crate::mapper::GameProfile;

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone)]
pub struct Status {
    pub ok: bool,
    pub message: String,
}

fn report(ok: bool, message: impl Into<String>) {
    use std::io::Write;
    let line = serde_json::to_string(&Status {
        ok,
        message: message.into(),
    })
    .unwrap_or_default();
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{}", line);
    let _ = out.flush();
}

/// A controller input passed to the launcher's in-game menu.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy)]
pub struct MenuInput {
    pub input: crate::controls::PadInput,
    pub repeat: bool,
}

#[cfg(all(target_os = "linux", feature = "controller"))]
fn send_signal(sig: crate::controller::PadSignal) {
    use std::io::Write;
    let line = serde_json::to_string(&MenuInput {
        input: sig.input,
        repeat: sig.repeat,
    })
    .unwrap_or_default();
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{}", line);
    let _ = out.flush();
}

pub fn run(args: &[String]) -> i32 {
    let (Some(path), Some(vid), Some(pid)) = (args.first(), args.get(1), args.get(2)) else {
        report(
            false,
            "usage: play_killer --mapper <profile.json> <vendor-hex> <product-hex>",
        );
        return 2;
    };
    let parse = |s: &str| u16::from_str_radix(s.trim_start_matches("0x"), 16).unwrap_or(0);
    let (vid, pid) = (parse(vid), parse(pid));
    let profile: GameProfile = match std::fs::read_to_string(path)
        .map_err(|e| e.to_string())
        .and_then(|s| serde_json::from_str(&s).map_err(|e| e.to_string()))
    {
        Ok(p) => p,
        Err(e) => {
            report(false, format!("bad profile: {}", e));
            return 2;
        }
    };
    imp::run(profile, vid, pid)
}

#[cfg(all(target_os = "linux", feature = "controller"))]
mod imp {
    use super::*;
    use crate::controller::Controller;
    use crate::controls::PadInput;
    use crate::controls::Tuning;
    use crate::mapper::{Frame, GyroAct, Mapper, PadBtn};
    use crate::vdev::{self, Rumble, VirtualKeyboard, VirtualMouse, VirtualPad};
    use std::time::{Duration, Instant};

    pub fn run(profile: GameProfile, vid: u16, pid: u16) -> i32 {
        // Never read our own virtual controller back in.
        sdl3::hint::set(
            "SDL_GAMECONTROLLER_IGNORE_DEVICES",
            &format!("0x{:04x}/0x{:04x}", vid, pid),
        );
        let tuning = Tuning::default();
        let mut pad_in = match Controller::new(&tuning) {
            Ok(c) => c,
            Err(e) => {
                report(false, format!("SDL3 could not start: {}", e));
                return 1;
            }
        };
        pad_in.set_gyro(profile.gyro.act != GyroAct::Off);

        let uinput_hint = |e: &std::io::Error| {
            match e.raw_os_error() {
            Some(libc::EACCES) | Some(libc::EPERM) => {
                "no permission for /dev/uinput — install the play_killer udev rule (the Arch package does; portable: ./install.sh --udev) and log in again"
            }
            Some(libc::ENOENT) | Some(libc::ENODEV) => "the uinput kernel module isn't loaded — run: sudo modprobe uinput",
            _ => "could not create virtual input devices",
        }
        };
        let mut vpad = if profile.virtual_pad {
            match VirtualPad::new(vid, pid) {
                Ok(p) => Some(p),
                Err(e) => {
                    report(
                        false,
                        format!("virtual controller: {} ({})", e, uinput_hint(&e)),
                    );
                    return 1;
                }
            }
        } else {
            None
        };
        let (mut kb, mut mouse) = match (VirtualKeyboard::new(), VirtualMouse::new()) {
            (Ok(k), Ok(m)) => (k, m),
            (Err(e), _) | (_, Err(e)) => {
                report(
                    false,
                    format!("virtual keyboard/mouse: {} ({})", e, uinput_hint(&e)),
                );
                return 1;
            }
        };
        let name = pad_in
            .status()
            .name
            .unwrap_or_else(|| "waiting for a controller".into());
        report(
            true,
            format!(
                "remapping {} → {}",
                name,
                if vpad.is_some() {
                    "virtual Xbox 360 pad + keyboard/mouse"
                } else {
                    "keyboard/mouse"
                }
            ),
        );

        let menu = std::env::var("PLAY_KILLER_INGAME_MENU").as_deref() == Ok("1");
        let menu_open = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        if menu {
            let open = menu_open.clone();
            std::thread::spawn(move || {
                use std::io::BufRead;
                for line in std::io::stdin().lock().lines() {
                    let Ok(line) = line else { break };
                    match line.trim() {
                        "menu 1" => open.store(true, std::sync::atomic::Ordering::Relaxed),
                        "menu 0" => open.store(false, std::sync::atomic::Ordering::Relaxed),
                        _ => {}
                    }
                }
            });
        }
        let parent = std::os::unix::process::parent_id();
        let mut engine = Mapper::new(profile);
        let tick = Duration::from_millis(2);
        let mut last = Instant::now();
        loop {
            if std::os::unix::process::parent_id() != parent {
                break; // the launcher is gone
            }
            let signals = pad_in.poll(&tuning);
            let open = menu && menu_open.load(std::sync::atomic::Ordering::Relaxed);
            if menu {
                for sig in signals {
                    if open || (sig.input == PadInput::Guide && !sig.repeat) {
                        send_signal(sig);
                    }
                }
            }
            let now = Instant::now();
            let dt = now.duration_since(last).as_secs_f32().min(0.05);
            last = now;
            let mut frame = engine.update(&pad_in.state(), dt);
            if open {
                frame = Frame::default();
            } else if menu {
                // Guide belongs to the menu.
                frame.pad.remove(&PadBtn::Guide);
            }
            if let Some(p) = vpad.as_mut() {
                let _ = p.apply(&frame);
                for r in p.poll_rumble() {
                    match r {
                        Rumble::Play { strong, weak, ms } => pad_in.rumble(strong, weak, ms),
                        Rumble::Stop => pad_in.rumble(0, 0, 0),
                    }
                }
            }
            let _ = kb.apply(&frame);
            let _ = mouse.apply(&frame);
            let spent = now.elapsed();
            if spent < tick {
                std::thread::sleep(tick - spent);
            }
        }
        vdev::release_all(vpad.as_mut(), &mut kb, &mut mouse);
        0
    }
}

#[cfg(not(all(target_os = "linux", feature = "controller")))]
mod imp {
    use super::*;

    pub fn run(_profile: GameProfile, _vid: u16, _pid: u16) -> i32 {
        report(
            false,
            "in-game remapping needs Linux and the SDL3 controller backend",
        );
        1
    }
}
