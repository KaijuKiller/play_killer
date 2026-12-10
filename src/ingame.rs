//! The in-game menu: opened with the controller's Guide button while a game runs through
//! Gamescope (Options › In-game menu, off unless switched on). It can resume, change the
//! volume, mute, switch the sound output and microphone, and close the game. play_killer
//! keeps the menu's state and sends what to draw to the overlay helper (`overlay.rs`).

use crate::app::{App, AppEvent};
use crate::audio::{self, Audio};
use crate::controls::PadInput;
use crate::overlay::{Colors, MenuRow, MenuView, View};
use std::io::Write;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Resume,
    Volume,
    Mute,
    Output,
    Input,
    Close,
}

impl Item {
    pub const ALL: [Item; 6] = [
        Item::Resume,
        Item::Volume,
        Item::Mute,
        Item::Output,
        Item::Input,
        Item::Close,
    ];
}

/// The open menu.
#[derive(Debug, Clone)]
pub struct Menu {
    pub game_id: String,
    pub sel: usize,
    /// "Close game" was pressed once; pressing it again closes.
    pub confirm: bool,
    pub audio: Option<Audio>,
    /// Why sound can't be changed (no pactl…).
    pub audio_error: Option<String>,
}

impl App {
    /// The game being played (not a tool such as winecfg), if exactly one runs.
    pub fn playing(&self) -> Option<String> {
        let mut games = self
            .running
            .keys()
            .filter(|id| !self.tool_runs.contains_key(*id));
        let first = games.next()?.clone();
        games.next().is_none().then_some(first)
    }

    /// A controller input while a game runs. Returns true when it was the menu's (Guide, or
    /// anything while the menu is open); the launcher's own menus ignore controller input
    /// while a game runs either way.
    pub fn guide_pad(&mut self, input: PadInput, repeat: bool) -> bool {
        if !self.settings.ingame_menu {
            return false;
        }
        let Some(game) = self.playing() else {
            return false;
        };
        if self.guide_menu.is_none() {
            if input == PadInput::Guide && !repeat {
                self.open_guide_menu(&game);
                return true;
            }
            return false;
        }
        let moves = matches!(
            input,
            PadInput::DPadUp
                | PadInput::DPadDown
                | PadInput::DPadLeft
                | PadInput::DPadRight
                | PadInput::LeftStickUp
                | PadInput::LeftStickDown
                | PadInput::LeftStickLeft
                | PadInput::LeftStickRight
        );
        if repeat && !moves {
            return true;
        }
        let Some(m) = self.guide_menu.as_mut() else {
            return true;
        };
        let n = Item::ALL.len();
        match input {
            PadInput::Guide | PadInput::B | PadInput::Start => return self.close_guide_menu(),
            PadInput::DPadUp | PadInput::LeftStickUp => {
                m.sel = (m.sel + n - 1) % n;
                m.confirm = false;
            }
            PadInput::DPadDown | PadInput::LeftStickDown => {
                m.sel = (m.sel + 1) % n;
                m.confirm = false;
            }
            PadInput::DPadLeft | PadInput::LeftStickLeft => self.guide_adjust(false),
            PadInput::DPadRight | PadInput::LeftStickRight => self.guide_adjust(true),
            PadInput::A => self.guide_select(),
            _ => {}
        }
        self.send_overlay();
        true
    }

    fn open_guide_menu(&mut self, game: &str) {
        if !self.overlays.contains_key(game) {
            // Without Gamescope there's nothing to draw the menu with.
            self.toast(
                "The in-game menu needs the game to run through Gamescope (switch it on in the game's options)",
                false,
            );
            return;
        }
        let (audio, audio_error) = read_audio();
        self.guide_menu = Some(Menu {
            game_id: game.to_string(),
            sel: 0,
            confirm: false,
            audio,
            audio_error,
        });
        self.mapper_menu(true);
        self.send_overlay();
    }

    /// Closes the menu; the game carries on.
    fn close_guide_menu(&mut self) -> bool {
        self.guide_menu = None;
        self.mapper_menu(false);
        self.send_overlay();
        true
    }

    fn guide_adjust(&mut self, fwd: bool) {
        let Some(m) = self.guide_menu.as_mut() else {
            return;
        };
        let item = Item::ALL[m.sel];
        let Some(a) = m.audio.as_ref() else {
            return;
        };
        let r = match item {
            Item::Volume => audio::change_volume(if fwd { 5 } else { -5 }).map(|_| ()),
            Item::Mute => audio::toggle_mute().map(|_| ()),
            Item::Output => match audio::cycle(&a.outputs, a.output.as_deref(), fwd) {
                Some(d) => audio::set_output(&d.name),
                None => Ok(()),
            },
            Item::Input => match audio::cycle(&a.inputs, a.input.as_deref(), fwd) {
                Some(d) => audio::set_input(&d.name),
                None => Ok(()),
            },
            _ => return,
        };
        let (audio, err) = read_audio();
        m.audio = audio;
        m.audio_error = r.err().map(|e| e.to_string()).or(err);
    }

    fn guide_select(&mut self) {
        let Some(m) = self.guide_menu.as_mut() else {
            return;
        };
        match Item::ALL[m.sel] {
            Item::Resume => {
                self.close_guide_menu();
            }
            Item::Volume | Item::Output | Item::Input => self.guide_adjust(true),
            Item::Mute => self.guide_adjust(true),
            Item::Close if !m.confirm => m.confirm = true,
            Item::Close => {
                let id = m.game_id.clone();
                self.close_guide_menu();
                self.stop_run(&id);
            }
        }
    }

    /// What the overlay should show now.
    pub fn overlay_view(&self) -> View {
        let colors = Colors::from_theme(&self.theme);
        let Some(m) = &self.guide_menu else {
            return View {
                colors,
                ..Default::default()
            };
        };
        let name = self
            .library
            .get(&m.game_id)
            .map(|g| g.name.clone())
            .unwrap_or_default();
        let (vol, mute, out, inp) = match (&m.audio, &m.audio_error) {
            (Some(a), _) => {
                let desc = |list: &[audio::Device], cur: &Option<String>| {
                    cur.as_ref()
                        .and_then(|c| list.iter().find(|d| &d.name == c))
                        .map(|d| format!("‹ {} ›", d.desc))
                        .unwrap_or_else(|| "—".into())
                };
                (
                    format!("‹ {}% ›", a.volume),
                    if a.muted { "On" } else { "Off" }.to_string(),
                    desc(&a.outputs, &a.output),
                    desc(&a.inputs, &a.input),
                )
            }
            (None, e) => {
                let e = e.clone().unwrap_or_else(|| "unavailable".into());
                (e, String::new(), String::new(), String::new())
            }
        };
        let row = |i: usize, label: &str, value: String| MenuRow {
            label: label.into(),
            value,
            selected: m.sel == i,
            danger: Item::ALL[i] == Item::Close,
        };
        let playtime = self
            .running
            .get(&m.game_id)
            .map(|t| {
                format!(
                    "{} this session",
                    crate::library::format_duration(t.elapsed().as_secs().max(1))
                )
            })
            .unwrap_or_default();
        View {
            menu: Some(MenuView {
                title: name,
                rows: vec![
                    row(0, "Resume", playtime),
                    row(1, "Volume", vol),
                    row(2, "Mute", mute),
                    row(3, "Sound output", out),
                    row(4, "Microphone", inp),
                    row(
                        5,
                        if m.confirm {
                            "Close game? Press A again"
                        } else {
                            "Close game"
                        },
                        String::new(),
                    ),
                ],
                hint: "Ⓐ Select   ◀▶ Change   Ⓑ / Guide Back".into(),
            }),
            osd: None,
            colors,
        }
    }

    /// Sends the current view to the playing game's overlay.
    pub fn send_overlay(&mut self) {
        let Some(id) = self
            .guide_menu
            .as_ref()
            .map(|m| m.game_id.clone())
            .or_else(|| self.playing())
        else {
            return;
        };
        let view = self.overlay_view();
        let Ok(line) = serde_json::to_string(&view) else {
            return;
        };
        let gone = match self.overlays.get_mut(&id) {
            Some(s) => writeln!(s, "{line}").is_err(),
            None => false,
        };
        if gone {
            self.overlays.remove(&id);
            self.guide_menu = None;
        }
    }

    /// A game stopped: forget its overlay and close the menu if it was for that game.
    pub(crate) fn game_ended(&mut self, id: &str) {
        self.overlays.remove(id);
        if self
            .guide_menu
            .as_ref()
            .map(|m| m.game_id == id)
            .unwrap_or(false)
        {
            self.guide_menu = None;
        }
        if self.mapper_game.as_deref() == Some(id) || self.mapper_game.is_none() {
            self.mapper_stdin = None;
        }
    }

    /// Tells the remapping helper (if it runs) to pass the controller to the menu while it's
    /// open, so the game doesn't also get the button presses.
    fn mapper_menu(&mut self, open: bool) {
        if let Some(stdin) = self.mapper_stdin.as_mut() {
            let _ = writeln!(stdin, "menu {}", u8::from(open));
        }
    }

    /// Listens for a game's overlay helper; it connects once Gamescope has started it.
    pub(crate) fn listen_overlay(&self, id: &str, path: &std::path::Path) {
        let _ = std::fs::remove_file(path);
        let Ok(listener) = std::os::unix::net::UnixListener::bind(path) else {
            return;
        };
        let _ = listener.set_nonblocking(true);
        let tx = self.tx.clone();
        let id = id.to_string();
        let path = path.to_path_buf();
        std::thread::spawn(move || {
            let until = Instant::now() + Duration::from_secs(120);
            while Instant::now() < until {
                match listener.accept() {
                    Ok((s, _)) => {
                        let _ = s.set_nonblocking(false);
                        let _ = tx.send(AppEvent::OverlayConnected(id, s));
                        break;
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(100)),
                }
            }
            let _ = std::fs::remove_file(&path);
        });
    }
}

fn read_audio() -> (Option<Audio>, Option<String>) {
    if !audio::available() {
        return (
            None,
            Some("pactl isn't installed (pulseaudio-utils / libpulse)".into()),
        );
    }
    match audio::read() {
        Ok(a) => (Some(a), None),
        Err(e) => (None, Some(e.to_string())),
    }
}
