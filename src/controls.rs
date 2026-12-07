//! Remappable controls (keyboard + controller), tuning values and named presets.
//!
//! Every launcher command has two keyboard
//! slots and three controller slots. The current mapping is saved to `controls.json`;
//! presets are named snapshots in `controls/` (plus a few built-in ones).

use crate::app::Action;
use crate::config::Paths;
use anyhow::{bail, Result};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

pub const KEY_SLOTS: usize = 2;
pub const PAD_SLOTS: usize = 3;

/// Launcher commands that can be bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Bind {
    Up,
    Down,
    Left,
    Right,
    Select,
    Back,
    Play,
    Options,
    Proton,
    Add,
    Search,
    Edit,
    Delete,
    Cover,
    Refresh,
    PrevTab,
    NextTab,
    PageUp,
    PageDown,
    Home,
    End,
    ToggleUi,
    Sidebar,
    Quit,
}

impl Bind {
    pub const ALL: [Bind; 24] = [
        Bind::Up,
        Bind::Down,
        Bind::Left,
        Bind::Right,
        Bind::Select,
        Bind::Back,
        Bind::Play,
        Bind::Options,
        Bind::Proton,
        Bind::Add,
        Bind::Search,
        Bind::Edit,
        Bind::Delete,
        Bind::Cover,
        Bind::Refresh,
        Bind::PrevTab,
        Bind::NextTab,
        Bind::PageUp,
        Bind::PageDown,
        Bind::Home,
        Bind::End,
        Bind::ToggleUi,
        Bind::Sidebar,
        Bind::Quit,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Bind::Up => "Up",
            Bind::Down => "Down",
            Bind::Left => "Left",
            Bind::Right => "Right",
            Bind::Select => "Select / OK",
            Bind::Back => "Back",
            Bind::Play => "Quick play",
            Bind::Options => "Options",
            Bind::Proton => "Proton menu",
            Bind::Add => "Add game",
            Bind::Search => "Search",
            Bind::Edit => "Edit game",
            Bind::Delete => "Uninstall/Del",
            Bind::Cover => "Custom cover",
            Bind::Refresh => "Refresh",
            Bind::PrevTab => "Prev tab",
            Bind::NextTab => "Next tab",
            Bind::PageUp => "Page up",
            Bind::PageDown => "Page down",
            Bind::Home => "First item",
            Bind::End => "Last item",
            Bind::ToggleUi => "Desktop/10-ft",
            Bind::Sidebar => "Side menu",
            Bind::Quit => "Quit",
        }
    }

    pub fn group(self) -> &'static str {
        match self {
            Bind::Up | Bind::Down | Bind::Left | Bind::Right => "Navigate",
            Bind::Select | Bind::Back | Bind::Play => "Core",
            Bind::PrevTab
            | Bind::NextTab
            | Bind::PageUp
            | Bind::PageDown
            | Bind::Home
            | Bind::End => "Scroll",
            Bind::ToggleUi | Bind::Sidebar | Bind::Quit => "System",
            _ => "Menus",
        }
    }

    pub fn action(self) -> Action {
        match self {
            Bind::Up => Action::Up,
            Bind::Down => Action::Down,
            Bind::Left => Action::Left,
            Bind::Right => Action::Right,
            Bind::Select => Action::Select,
            Bind::Back => Action::Back,
            Bind::Play => Action::Play,
            Bind::Options => Action::Options,
            Bind::Proton => Action::Proton,
            Bind::Add => Action::Add,
            Bind::Search => Action::Search,
            Bind::Edit => Action::Edit,
            Bind::Delete => Action::Delete,
            Bind::Cover => Action::Cover,
            Bind::Refresh => Action::Refresh,
            Bind::PrevTab => Action::PrevTab,
            Bind::NextTab => Action::NextTab,
            Bind::PageUp => Action::PageUp,
            Bind::PageDown => Action::PageDown,
            Bind::Home => Action::Home,
            Bind::End => Action::End,
            Bind::ToggleUi => Action::ToggleUi,
            Bind::Sidebar => Action::Sidebar,
            Bind::Quit => Action::Quit,
        }
    }

    /// Commands that auto-repeat while a controller input is held.
    pub fn repeats(self) -> bool {
        matches!(
            self,
            Bind::Up | Bind::Down | Bind::Left | Bind::Right | Bind::PageUp | Bind::PageDown
        )
    }
}

/// Every controller input play_killer can bind, including touchpad gestures,
/// rear paddles and analog directions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PadInput {
    A,
    B,
    X,
    Y,
    Back,
    Guide,
    Start,
    LeftStickClick,
    RightStickClick,
    LeftShoulder,
    RightShoulder,
    LeftTrigger,
    RightTrigger,
    DPadUp,
    DPadDown,
    DPadLeft,
    DPadRight,
    Misc1,
    Misc2,
    Misc3,
    Misc4,
    Misc5,
    Misc6,
    Paddle1,
    Paddle2,
    Paddle3,
    Paddle4,
    LeftStickUp,
    LeftStickDown,
    LeftStickLeft,
    LeftStickRight,
    RightStickUp,
    RightStickDown,
    RightStickLeft,
    RightStickRight,
    TouchClick,
    TouchClickLeft,
    TouchClickRight,
    TouchTap,
    TouchTwoFingerTap,
    TouchSwipeUp,
    TouchSwipeDown,
    TouchSwipeLeft,
    TouchSwipeRight,
    Touch2Click,
    Touch2Tap,
    Touch2SwipeUp,
    Touch2SwipeDown,
    Touch2SwipeLeft,
    Touch2SwipeRight,
}

impl PadInput {
    /// Short label used in the mapping table.
    pub fn label(self) -> &'static str {
        use PadInput::*;
        match self {
            A => "A / Cross",
            B => "B / Circle",
            X => "X / Square",
            Y => "Y / Triangle",
            Back => "Back/Create/View",
            Guide => "Guide / PS",
            Start => "Start/Options",
            LeftStickClick => "L3 (stick click)",
            RightStickClick => "R3 (stick click)",
            LeftShoulder => "LB / L1",
            RightShoulder => "RB / R1",
            LeftTrigger => "LT / L2",
            RightTrigger => "RT / R2",
            DPadUp => "D-pad Up",
            DPadDown => "D-pad Down",
            DPadLeft => "D-pad Left",
            DPadRight => "D-pad Right",
            Misc1 => "Misc/QAM/Mic",
            Misc2 => "Misc 2",
            Misc3 => "L-stick touch",
            Misc4 => "R-stick touch",
            Misc5 => "L-grip touch",
            Misc6 => "R-grip touch",
            Paddle1 => "Rear R4 (P1)",
            Paddle2 => "Rear L4 (P2)",
            Paddle3 => "Rear R5 (P3)",
            Paddle4 => "Rear L5 (P4)",
            LeftStickUp => "L-stick Up",
            LeftStickDown => "L-stick Down",
            LeftStickLeft => "L-stick Left",
            LeftStickRight => "L-stick Right",
            RightStickUp => "R-stick Up",
            RightStickDown => "R-stick Down",
            RightStickLeft => "R-stick Left",
            RightStickRight => "R-stick Right",
            TouchClick => "Touchpad click",
            TouchClickLeft => "Touch click L½",
            TouchClickRight => "Touch click R½",
            TouchTap => "Touch tap",
            TouchTwoFingerTap => "Touch 2-finger",
            TouchSwipeUp => "Swipe Up",
            TouchSwipeDown => "Swipe Down",
            TouchSwipeLeft => "Swipe Left",
            TouchSwipeRight => "Swipe Right",
            Touch2Click => "R-pad click",
            Touch2Tap => "R-pad tap",
            Touch2SwipeUp => "R-pad Up",
            Touch2SwipeDown => "R-pad Down",
            Touch2SwipeLeft => "R-pad Left",
            Touch2SwipeRight => "R-pad Right",
        }
    }

    pub fn is_touch(self) -> bool {
        use PadInput::*;
        matches!(
            self,
            TouchClick
                | TouchClickLeft
                | TouchClickRight
                | TouchTap
                | TouchTwoFingerTap
                | TouchSwipeUp
                | TouchSwipeDown
                | TouchSwipeLeft
                | TouchSwipeRight
                | Touch2Click
                | Touch2Tap
                | Touch2SwipeUp
                | Touch2SwipeDown
                | Touch2SwipeLeft
                | Touch2SwipeRight
        )
    }

    /// The same gesture on the second (right) touchpad of dual-trackpad controllers
    /// (new Steam Controller, Steam Deck).
    pub fn on_second_pad(self) -> PadInput {
        use PadInput::*;
        match self {
            TouchClick | TouchClickLeft | TouchClickRight => Touch2Click,
            TouchTap | TouchTwoFingerTap => Touch2Tap,
            TouchSwipeUp => Touch2SwipeUp,
            TouchSwipeDown => Touch2SwipeDown,
            TouchSwipeLeft => Touch2SwipeLeft,
            TouchSwipeRight => Touch2SwipeRight,
            other => other,
        }
    }
}

/// Analog / touchpad tuning, saved with each preset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tuning {
    /// Stick deflection (percent) needed to count as a direction.
    pub stick_deadzone: u8,
    /// Trigger travel (percent) needed to count as a press.
    pub trigger_threshold: u8,
    pub repeat_delay_ms: u16,
    pub repeat_rate_ms: u16,
    /// Split the touchpad click into left / right halves (DualSense / DualShock 4).
    pub touch_split: bool,
    /// true: swipes fire continuously while dragging (scrolling). false: one swipe per flick.
    pub touch_scroll: bool,
    /// Distance (percent of the pad) a finger must travel to count as a swipe.
    pub swipe_distance: u8,
    /// Short touches count as taps.
    pub touch_taps: bool,
    /// Let SDL drive Valve's Steam Controllers (2015 & 2026) / Steam Deck directly (HIDAPI).
    pub steam_hidapi: bool,
}

impl Default for Tuning {
    fn default() -> Self {
        Tuning {
            stick_deadzone: 50,
            trigger_threshold: 50,
            repeat_delay_ms: 380,
            repeat_rate_ms: 110,
            touch_split: false,
            touch_scroll: true,
            swipe_distance: 25,
            touch_taps: true,
            steam_hidapi: true,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Slots {
    pub keys: [Option<String>; KEY_SLOTS],
    pub pad: [Option<PadInput>; PAD_SLOTS],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Controls {
    /// Name of the preset this mapping came from.
    pub preset: String,
    /// True once the mapping differs from that preset.
    pub modified: bool,
    pub map: BTreeMap<Bind, Slots>,
    pub tuning: Tuning,
}

impl Default for Controls {
    fn default() -> Self {
        builtin("Default").expect("default preset")
    }
}

fn slots(keys: &[&str], pad: &[PadInput]) -> Slots {
    let mut s = Slots::default();
    for (i, k) in keys.iter().take(KEY_SLOTS).enumerate() {
        s.keys[i] = Some(k.to_string());
    }
    for (i, p) in pad.iter().take(PAD_SLOTS).enumerate() {
        s.pad[i] = Some(*p);
    }
    s
}

pub const BUILTIN: &[&str] = &["Default", "Nintendo layout", "Rear buttons", "Southpaw"];

/// Built-in presets (read-only).
pub fn builtin(name: &str) -> Option<Controls> {
    use PadInput as P;
    let mut m = BTreeMap::new();
    m.insert(
        Bind::Up,
        slots(&["Up", "k"], &[P::DPadUp, P::LeftStickUp, P::TouchSwipeUp]),
    );
    m.insert(
        Bind::Down,
        slots(
            &["Down", "j"],
            &[P::DPadDown, P::LeftStickDown, P::TouchSwipeDown],
        ),
    );
    m.insert(
        Bind::Left,
        slots(
            &["Left", "h"],
            &[P::DPadLeft, P::LeftStickLeft, P::TouchSwipeLeft],
        ),
    );
    m.insert(
        Bind::Right,
        slots(
            &["Right", "l"],
            &[P::DPadRight, P::LeftStickRight, P::TouchSwipeRight],
        ),
    );
    m.insert(
        Bind::Select,
        slots(&["Enter", "Space"], &[P::A, P::TouchClick, P::Touch2Click]),
    );
    m.insert(
        Bind::Back,
        slots(&["Esc", "Backspace"], &[P::B, P::TouchTwoFingerTap]),
    );
    m.insert(Bind::Play, slots(&["F9"], &[]));
    m.insert(Bind::Options, slots(&["o"], &[P::Start]));
    m.insert(Bind::Proton, slots(&["p"], &[P::Y]));
    m.insert(Bind::Add, slots(&["a", "+"], &[]));
    m.insert(Bind::Search, slots(&["/", "s"], &[]));
    m.insert(Bind::Edit, slots(&["e"], &[P::X]));
    m.insert(Bind::Delete, slots(&["x", "Del"], &[]));
    m.insert(Bind::Cover, slots(&["c"], &[]));
    m.insert(Bind::Refresh, slots(&["r", "F5"], &[]));
    m.insert(
        Bind::PrevTab,
        slots(&["["], &[P::LeftShoulder, P::Touch2SwipeLeft]),
    );
    m.insert(
        Bind::NextTab,
        slots(&["]"], &[P::RightShoulder, P::Touch2SwipeRight]),
    );
    m.insert(
        Bind::PageUp,
        slots(&["PageUp"], &[P::LeftTrigger, P::Touch2SwipeUp]),
    );
    m.insert(
        Bind::PageDown,
        slots(&["PageDown"], &[P::RightTrigger, P::Touch2SwipeDown]),
    );
    m.insert(Bind::Home, slots(&["Home"], &[]));
    m.insert(Bind::End, slots(&["End"], &[]));
    m.insert(Bind::ToggleUi, slots(&["F2", "Ctrl+t"], &[P::Back]));
    m.insert(Bind::Sidebar, slots(&["F3", "Ctrl+b"], &[]));
    m.insert(Bind::Quit, slots(&["q"], &[]));
    let mut c = Controls {
        preset: name.to_string(),
        modified: false,
        map: m,
        tuning: Tuning::default(),
    };
    let set = |c: &mut Controls, b: Bind, slot: usize, p: Option<PadInput>| {
        if let Some(s) = c.map.get_mut(&b) {
            s.pad[slot] = p;
        }
    };
    match name {
        "Default" => {}
        "Nintendo layout" => {
            set(&mut c, Bind::Select, 0, Some(P::B));
            set(&mut c, Bind::Back, 0, Some(P::A));
            set(&mut c, Bind::Edit, 0, Some(P::Y));
            set(&mut c, Bind::Proton, 0, Some(P::X));
        }
        "Rear buttons" => {
            // Uses the back paddles found on Steam Deck, DualSense Edge, Xbox Elite & Steam Controller.
            set(&mut c, Bind::Play, 0, Some(P::Paddle1));
            set(&mut c, Bind::Search, 0, Some(P::Paddle2));
            set(&mut c, Bind::PageDown, 2, Some(P::Paddle3));
            set(&mut c, Bind::PageUp, 2, Some(P::Paddle4));
            set(&mut c, Bind::Cover, 0, Some(P::Misc1));
            c.tuning.touch_split = true;
            set(&mut c, Bind::Select, 1, Some(P::TouchClickRight));
            set(&mut c, Bind::Back, 1, Some(P::TouchClickLeft));
            set(&mut c, Bind::Options, 1, Some(P::Misc1));
            set(&mut c, Bind::Cover, 0, None);
        }
        "Southpaw" => {
            for (b, p) in [
                (Bind::Up, P::RightStickUp),
                (Bind::Down, P::RightStickDown),
                (Bind::Left, P::RightStickLeft),
                (Bind::Right, P::RightStickRight),
            ] {
                set(&mut c, b, 1, Some(p));
            }
            set(&mut c, Bind::PrevTab, 0, Some(P::RightShoulder));
            set(&mut c, Bind::NextTab, 0, Some(P::LeftShoulder));
        }
        _ => return None,
    }
    Some(c)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresetEntry {
    pub name: String,
    pub builtin: bool,
}

fn presets_dir(paths: &Paths) -> PathBuf {
    paths.config.join("controls")
}

fn current_file(paths: &Paths) -> PathBuf {
    paths.config.join("controls.json")
}

fn preset_file(paths: &Paths, name: &str) -> PathBuf {
    presets_dir(paths).join(format!("{}.json", crate::library::slug(name)))
}

impl Controls {
    /// Fill in commands that are missing (e.g. added in a newer version) from the defaults.
    fn normalize(mut self) -> Self {
        let def = builtin("Default").unwrap();
        for b in Bind::ALL {
            if let std::collections::btree_map::Entry::Vacant(e) = self.map.entry(b) {
                e.insert(def.map[&b].clone());
            }
        }
        self
    }

    pub fn load(paths: &Paths) -> Controls {
        fs::read_to_string(current_file(paths))
            .ok()
            .and_then(|s| serde_json::from_str::<Controls>(&s).ok())
            .map(|c| c.normalize())
            .unwrap_or_default()
    }

    pub fn save(&self, paths: &Paths) -> Result<()> {
        fs::write(current_file(paths), serde_json::to_string_pretty(self)?)?;
        Ok(())
    }

    pub fn slots(&self, b: Bind) -> Slots {
        self.map.get(&b).cloned().unwrap_or_default()
    }

    pub fn lookup_key(&self, name: &str) -> Option<Bind> {
        Bind::ALL.into_iter().find(|b| {
            self.map
                .get(b)
                .map(|s| s.keys.iter().flatten().any(|k| k == name))
                .unwrap_or(false)
        })
    }

    pub fn lookup_pad(&self, p: PadInput) -> Option<Bind> {
        Bind::ALL.into_iter().find(|b| {
            self.map
                .get(b)
                .map(|s| s.pad.contains(&Some(p)))
                .unwrap_or(false)
        })
    }

    /// Bind a key to a command slot. Removes it from any other slot first.
    /// Returns the command it was taken from, if any.
    pub fn set_key(&mut self, b: Bind, slot: usize, key: Option<String>) -> Option<Bind> {
        let mut moved = None;
        if let Some(k) = &key {
            for (ob, s) in self.map.iter_mut() {
                for (i, v) in s.keys.iter_mut().enumerate() {
                    if v.as_deref() == Some(k.as_str()) && !(*ob == b && i == slot) {
                        *v = None;
                        if *ob != b {
                            moved = Some(*ob);
                        }
                    }
                }
            }
        }
        self.map.entry(b).or_default().keys[slot] = key;
        self.modified = true;
        moved
    }

    pub fn set_pad(&mut self, b: Bind, slot: usize, p: Option<PadInput>) -> Option<Bind> {
        let mut moved = None;
        if let Some(p) = p {
            for (ob, s) in self.map.iter_mut() {
                for (i, v) in s.pad.iter_mut().enumerate() {
                    if *v == Some(p) && !(*ob == b && i == slot) {
                        *v = None;
                        if *ob != b {
                            moved = Some(*ob);
                        }
                    }
                }
            }
        }
        self.map.entry(b).or_default().pad[slot] = p;
        self.modified = true;
        moved
    }
}

pub fn list_presets(paths: &Paths) -> Vec<PresetEntry> {
    let mut v: Vec<PresetEntry> = BUILTIN
        .iter()
        .map(|n| PresetEntry {
            name: n.to_string(),
            builtin: true,
        })
        .collect();
    let mut user: Vec<PresetEntry> = fs::read_dir(presets_dir(paths))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().map(|x| x == "json").unwrap_or(false))
        .filter_map(|e| fs::read_to_string(e.path()).ok())
        .filter_map(|s| serde_json::from_str::<Controls>(&s).ok())
        .map(|c| PresetEntry {
            name: c.preset,
            builtin: false,
        })
        .filter(|p| !BUILTIN.contains(&p.name.as_str()))
        .collect();
    user.sort_by_key(|p| p.name.to_lowercase());
    v.extend(user);
    v
}

pub fn load_preset(paths: &Paths, name: &str) -> Result<Controls> {
    if let Some(c) = builtin(name) {
        return Ok(c);
    }
    let s = fs::read_to_string(preset_file(paths, name))?;
    let mut c: Controls = serde_json::from_str(&s)?;
    c.preset = name.to_string();
    c.modified = false;
    Ok(c.normalize())
}

pub fn save_preset(paths: &Paths, name: &str, controls: &Controls) -> Result<()> {
    let name = name.trim();
    if name.is_empty() {
        bail!("preset name is empty");
    }
    if BUILTIN.iter().any(|b| b.eq_ignore_ascii_case(name)) {
        bail!("\"{}\" is a built-in preset — pick another name", name);
    }
    fs::create_dir_all(presets_dir(paths))?;
    let mut c = controls.clone();
    c.preset = name.to_string();
    c.modified = false;
    fs::write(preset_file(paths, name), serde_json::to_string_pretty(&c)?)?;
    Ok(())
}

pub fn delete_preset(paths: &Paths, name: &str) -> Result<()> {
    if BUILTIN.contains(&name) {
        bail!("built-in presets can't be deleted");
    }
    fs::remove_file(preset_file(paths, name))?;
    Ok(())
}

// ------------------------------------------------------------------ keyboard names

/// Canonical name of a key press, e.g. "Enter", "a", "Ctrl+t", "F2".
pub fn key_name(k: &KeyEvent) -> Option<String> {
    let mut prefix = String::new();
    if k.modifiers.contains(KeyModifiers::CONTROL) {
        prefix.push_str("Ctrl+");
    }
    if k.modifiers.contains(KeyModifiers::ALT) {
        prefix.push_str("Alt+");
    }
    let base = match k.code {
        KeyCode::Char(' ') => "Space".to_string(),
        KeyCode::Char(c) => {
            if prefix.is_empty() {
                c.to_string()
            } else {
                c.to_lowercase().to_string()
            }
        }
        KeyCode::Enter => "Enter".into(),
        KeyCode::Esc => "Esc".into(),
        KeyCode::Backspace => "Backspace".into(),
        KeyCode::Tab => "Tab".into(),
        KeyCode::BackTab => "Shift+Tab".into(),
        KeyCode::Up => "Up".into(),
        KeyCode::Down => "Down".into(),
        KeyCode::Left => "Left".into(),
        KeyCode::Right => "Right".into(),
        KeyCode::PageUp => "PageUp".into(),
        KeyCode::PageDown => "PageDown".into(),
        KeyCode::Home => "Home".into(),
        KeyCode::End => "End".into(),
        KeyCode::Insert => "Ins".into(),
        KeyCode::Delete => "Del".into(),
        KeyCode::F(n) => format!("F{}", n),
        _ => return None,
    };
    Some(format!("{}{}", prefix, base))
}

/// Pretty version of a key name for display.
pub fn key_label(name: &str) -> String {
    match name {
        "Up" => "↑".into(),
        "Down" => "↓".into(),
        "Left" => "←".into(),
        "Right" => "→".into(),
        _ => name.to_string(),
    }
}

/// Which controller buttons go where on common pads (SDL2 mapping).
pub const REAR_GUIDE: &[(&str, &str, &str, &str, &str)] = &[
    ("Steam Ctrl '26", "R4", "L4", "R5", "L5"),
    ("Steam Deck", "R4", "L4", "R5", "L5"),
    ("DualSense Edge", "R back", "L back", "R Fn", "L Fn"),
    ("Xbox Elite", "P1", "P3", "P2", "P4"),
    ("Steam Ctrl '15", "R grip", "L grip", "—", "—"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_complete_and_lookup_works() {
        for name in BUILTIN {
            let c = builtin(name).unwrap();
            assert_eq!(c.map.len(), Bind::ALL.len(), "{}", name);
        }
        let c = Controls::default();
        assert_eq!(c.lookup_key("Enter"), Some(Bind::Select));
        assert_eq!(c.lookup_pad(PadInput::A), Some(Bind::Select));
        let n = builtin("Nintendo layout").unwrap();
        assert_eq!(n.lookup_pad(PadInput::A), Some(Bind::Back));
        assert_eq!(
            c.lookup_pad(PadInput::Touch2SwipeDown),
            Some(Bind::PageDown)
        );
        assert_eq!(
            PadInput::TouchSwipeUp.on_second_pad(),
            PadInput::Touch2SwipeUp
        );
    }

    #[test]
    fn rebinding_moves_input() {
        let mut c = Controls::default();
        let moved = c.set_pad(Bind::Play, 0, Some(PadInput::A));
        assert_eq!(moved, Some(Bind::Select));
        assert_eq!(c.lookup_pad(PadInput::A), Some(Bind::Play));
        assert!(c.modified);
        let moved = c.set_key(Bind::Play, 1, Some("Enter".into()));
        assert_eq!(moved, Some(Bind::Select));
        assert_eq!(c.lookup_key("Enter"), Some(Bind::Play));
    }

    #[test]
    fn presets_roundtrip() {
        let root = std::env::temp_dir().join(format!("pk-ctl-{}", std::process::id()));
        std::env::set_var("PLAY_KILLER_HOME", &root);
        let paths = Paths::new().unwrap();
        let mut c = Controls::default();
        c.set_pad(Bind::Play, 0, Some(PadInput::Paddle1));
        c.tuning.touch_split = true;
        save_preset(&paths, "My Deck", &c).unwrap();
        assert!(save_preset(&paths, "Default", &c).is_err());
        assert!(list_presets(&paths)
            .iter()
            .any(|p| p.name == "My Deck" && !p.builtin));
        let l = load_preset(&paths, "My Deck").unwrap();
        assert_eq!(l.lookup_pad(PadInput::Paddle1), Some(Bind::Play));
        assert!(l.tuning.touch_split && !l.modified);
        delete_preset(&paths, "My Deck").unwrap();
        assert!(!list_presets(&paths).iter().any(|p| p.name == "My Deck"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn key_names() {
        let k = KeyEvent::new(KeyCode::Char('t'), KeyModifiers::CONTROL);
        assert_eq!(key_name(&k).unwrap(), "Ctrl+t");
        let k = KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE);
        assert_eq!(key_name(&k).unwrap(), "Space");
    }
}
