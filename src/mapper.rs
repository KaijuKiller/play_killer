//! In-game controller remapping: per-game profiles and the mapping engine.
//!
//! The engine is pure logic: it turns a snapshot of the physical controller (`PadState`)
//! into what the virtual devices should report (`Frame`): an Xbox-style gamepad, keyboard
//! keys, mouse buttons, mouse motion and wheel. `vdev` turns frames into uinput events.

use crate::config::Paths;
use crate::controls::PadInput;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

// ------------------------------------------------------------------ physical side

/// Snapshot of one physical controller.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PadState {
    /// Physical buttons currently down (face, shoulders, sticks, d-pad, paddles, misc, pad clicks).
    pub buttons: BTreeSet<PadInput>,
    /// LeftX, LeftY, RightX, RightY, LeftTrigger, RightTrigger (SDL ranges; Y is down-positive).
    pub axes: [i16; 6],
    /// First finger on touchpad 0 (left / only) and 1 (right), normalised 0..1.
    pub touch: [Option<(f32, f32)>; 2],
    /// Gyro in rad/s: pitch (x), yaw (y), roll (z).
    pub gyro: [f32; 3],
    pub has_gyro: bool,
}

/// Physical buttons that can be remapped in a game profile.
pub const PHYS_BUTTONS: &[PadInput] = &[
    PadInput::A,
    PadInput::B,
    PadInput::X,
    PadInput::Y,
    PadInput::LeftShoulder,
    PadInput::RightShoulder,
    PadInput::Back,
    PadInput::Start,
    PadInput::Guide,
    PadInput::LeftStickClick,
    PadInput::RightStickClick,
    PadInput::DPadUp,
    PadInput::DPadDown,
    PadInput::DPadLeft,
    PadInput::DPadRight,
    PadInput::Misc1,
    PadInput::Paddle1,
    PadInput::Paddle2,
    PadInput::Paddle3,
    PadInput::Paddle4,
    PadInput::TouchClick,
    PadInput::Touch2Click,
    PadInput::Misc3,
    PadInput::Misc4,
    PadInput::Misc5,
    PadInput::Misc6,
];

/// Inputs usable as a shift-layer or gyro activation button (buttons + trigger pulls).
pub fn activator_choices() -> Vec<Option<PadInput>> {
    let mut v = vec![
        None,
        Some(PadInput::LeftTrigger),
        Some(PadInput::RightTrigger),
    ];
    v.extend(PHYS_BUTTONS.iter().map(|b| Some(*b)));
    v
}

pub fn activator_label(p: Option<PadInput>) -> String {
    match p {
        None => "none".into(),
        Some(PadInput::TouchClick) => "L/only pad click".into(),
        Some(p) => p.label().to_string(),
    }
}

// ------------------------------------------------------------------ outputs

/// Buttons of the virtual Xbox 360 controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PadBtn {
    A,
    B,
    X,
    Y,
    LB,
    RB,
    Back,
    Start,
    Guide,
    LS,
    RS,
    DUp,
    DDown,
    DLeft,
    DRight,
}

impl PadBtn {
    pub const ALL: [PadBtn; 15] = [
        PadBtn::A,
        PadBtn::B,
        PadBtn::X,
        PadBtn::Y,
        PadBtn::LB,
        PadBtn::RB,
        PadBtn::Back,
        PadBtn::Start,
        PadBtn::Guide,
        PadBtn::LS,
        PadBtn::RS,
        PadBtn::DUp,
        PadBtn::DDown,
        PadBtn::DLeft,
        PadBtn::DRight,
    ];
    pub fn label(self) -> &'static str {
        match self {
            PadBtn::A => "A",
            PadBtn::B => "B",
            PadBtn::X => "X",
            PadBtn::Y => "Y",
            PadBtn::LB => "LB",
            PadBtn::RB => "RB",
            PadBtn::Back => "Back",
            PadBtn::Start => "Start",
            PadBtn::Guide => "Guide",
            PadBtn::LS => "L3",
            PadBtn::RS => "R3",
            PadBtn::DUp => "D-pad Up",
            PadBtn::DDown => "D-pad Down",
            PadBtn::DLeft => "D-pad Left",
            PadBtn::DRight => "D-pad Right",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum MouseBtn {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

impl MouseBtn {
    pub const ALL: [MouseBtn; 5] = [
        MouseBtn::Left,
        MouseBtn::Right,
        MouseBtn::Middle,
        MouseBtn::Back,
        MouseBtn::Forward,
    ];
    pub fn label(self) -> &'static str {
        match self {
            MouseBtn::Left => "Left click",
            MouseBtn::Right => "Right click",
            MouseBtn::Middle => "Middle click",
            MouseBtn::Back => "Back (side)",
            MouseBtn::Forward => "Forward (side)",
        }
    }
    pub fn code(self) -> u16 {
        match self {
            MouseBtn::Left => 0x110,
            MouseBtn::Right => 0x111,
            MouseBtn::Middle => 0x112,
            MouseBtn::Back => 0x113,
            MouseBtn::Forward => 0x114,
        }
    }
}

/// One thing a binding produces.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Out {
    Pad(PadBtn),
    /// Fully pulled virtual trigger.
    LT,
    RT,
    Key(String),
    Mouse(MouseBtn),
    WheelUp,
    WheelDown,
}

impl Out {
    pub fn label(&self) -> String {
        match self {
            Out::Pad(b) => format!("Pad {}", b.label()),
            Out::LT => "Pad LT".into(),
            Out::RT => "Pad RT".into(),
            Out::Key(k) => k.clone(),
            Out::Mouse(m) => format!("Mouse {}", m.label().to_lowercase()),
            Out::WheelUp => "Wheel up".into(),
            Out::WheelDown => "Wheel down".into(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BindMode {
    #[default]
    Normal,
    /// Rapid-fire while held.
    Turbo,
    /// Press once to hold, again to release.
    Toggle,
}

impl BindMode {
    pub fn label(self) -> &'static str {
        match self {
            BindMode::Normal => "normal",
            BindMode::Turbo => "turbo",
            BindMode::Toggle => "toggle",
        }
    }
    pub fn next(self) -> Self {
        match self {
            BindMode::Normal => BindMode::Turbo,
            BindMode::Turbo => BindMode::Toggle,
            BindMode::Toggle => BindMode::Normal,
        }
    }
}

/// A binding: one or more outputs pressed together (e.g. Ctrl + S).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Binding {
    pub outs: Vec<Out>,
    pub mode: BindMode,
}

impl Binding {
    pub fn one(o: Out) -> Binding {
        Binding {
            outs: vec![o],
            mode: BindMode::Normal,
        }
    }
    pub fn key(k: &str) -> Binding {
        Binding::one(Out::Key(k.into()))
    }
    pub fn is_empty(&self) -> bool {
        self.outs.is_empty()
    }
    pub fn label(&self) -> String {
        if self.outs.is_empty() {
            return "—".into();
        }
        let s = self
            .outs
            .iter()
            .map(|o| o.label())
            .collect::<Vec<_>>()
            .join(" + ");
        match self.mode {
            BindMode::Normal => s,
            BindMode::Turbo => format!("{} (turbo)", s),
            BindMode::Toggle => format!("{} (toggle)", s),
        }
    }
}

// ------------------------------------------------------------------ profile

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StickMode {
    /// Drives the virtual left stick.
    LeftStick,
    /// Drives the virtual right stick.
    RightStick,
    Mouse,
    /// Four direction bindings (e.g. WASD).
    Buttons,
    Scroll,
    Off,
}

impl StickMode {
    pub const ALL: [StickMode; 6] = [
        StickMode::LeftStick,
        StickMode::RightStick,
        StickMode::Mouse,
        StickMode::Buttons,
        StickMode::Scroll,
        StickMode::Off,
    ];
    pub fn label(self) -> &'static str {
        match self {
            StickMode::LeftStick => "Left stick",
            StickMode::RightStick => "Right stick",
            StickMode::Mouse => "Mouse",
            StickMode::Buttons => "Buttons / keys",
            StickMode::Scroll => "Scroll wheel",
            StickMode::Off => "Off",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Curve {
    Linear,
    Smooth,
    Precise,
    Aggressive,
}

impl Curve {
    pub const ALL: [Curve; 4] = [
        Curve::Linear,
        Curve::Smooth,
        Curve::Precise,
        Curve::Aggressive,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Curve::Linear => "Linear",
            Curve::Smooth => "Smooth",
            Curve::Precise => "Precise",
            Curve::Aggressive => "Aggressive",
        }
    }
    fn exponent(self) -> f32 {
        match self {
            Curve::Linear => 1.0,
            Curve::Smooth => 1.5,
            Curve::Precise => 2.2,
            Curve::Aggressive => 0.6,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StickCfg {
    pub mode: StickMode,
    /// Percent of travel ignored around the centre.
    pub deadzone: u8,
    /// Percent; scales stick output and mouse speed.
    pub sensitivity: u16,
    pub curve: Curve,
    pub invert_y: bool,
    /// Up, Down, Left, Right (Buttons mode).
    pub dirs: [Binding; 4],
}

impl StickCfg {
    fn new(mode: StickMode) -> Self {
        StickCfg {
            mode,
            deadzone: 10,
            sensitivity: 100,
            curve: Curve::Linear,
            invert_y: false,
            dirs: Default::default(),
        }
    }
}

impl Default for StickCfg {
    fn default() -> Self {
        StickCfg::new(StickMode::Off)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TriggerMode {
    /// Drives the matching virtual trigger.
    Analog,
    /// Soft pull (past the threshold) and full pull bindings.
    Buttons,
    Off,
}

impl TriggerMode {
    pub const ALL: [TriggerMode; 3] = [TriggerMode::Analog, TriggerMode::Buttons, TriggerMode::Off];
    pub fn label(self) -> &'static str {
        match self {
            TriggerMode::Analog => "Analog trigger",
            TriggerMode::Buttons => "Buttons / keys",
            TriggerMode::Off => "Off",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TriggerCfg {
    pub mode: TriggerMode,
    /// Percent of travel for the soft pull.
    pub threshold: u8,
    pub soft: Binding,
    /// Fires at a full pull (≥ 95%).
    pub full: Binding,
}

impl Default for TriggerCfg {
    fn default() -> Self {
        TriggerCfg {
            mode: TriggerMode::Analog,
            threshold: 30,
            soft: Binding::default(),
            full: Binding::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TouchMode {
    Off,
    Mouse,
    Scroll,
    /// Absolute position drives the virtual right stick.
    RightStick,
    /// Four regions (up/down/left/right) while touched.
    Buttons,
}

impl TouchMode {
    pub const ALL: [TouchMode; 5] = [
        TouchMode::Off,
        TouchMode::Mouse,
        TouchMode::Scroll,
        TouchMode::RightStick,
        TouchMode::Buttons,
    ];
    pub fn label(self) -> &'static str {
        match self {
            TouchMode::Off => "Off",
            TouchMode::Mouse => "Mouse (trackpad)",
            TouchMode::Scroll => "Scroll wheel",
            TouchMode::RightStick => "Right stick",
            TouchMode::Buttons => "Directional buttons",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TouchCfg {
    pub mode: TouchMode,
    pub sensitivity: u16,
    pub dirs: [Binding; 4],
}

impl Default for TouchCfg {
    fn default() -> Self {
        TouchCfg {
            mode: TouchMode::Off,
            sensitivity: 100,
            dirs: Default::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GyroAct {
    Off,
    Always,
    WhileHeld,
    Toggle,
    OffWhileHeld,
}

impl GyroAct {
    pub const ALL: [GyroAct; 5] = [
        GyroAct::Off,
        GyroAct::Always,
        GyroAct::WhileHeld,
        GyroAct::Toggle,
        GyroAct::OffWhileHeld,
    ];
    pub fn label(self) -> &'static str {
        match self {
            GyroAct::Off => "Off",
            GyroAct::Always => "Always on",
            GyroAct::WhileHeld => "On while held",
            GyroAct::Toggle => "Toggle with button",
            GyroAct::OffWhileHeld => "Off while held (ratchet)",
        }
    }
    pub fn needs_button(self) -> bool {
        matches!(
            self,
            GyroAct::WhileHeld | GyroAct::Toggle | GyroAct::OffWhileHeld
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GyroOut {
    Mouse,
    RightStick,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GyroAxis {
    /// Turn the controller left/right like a steering wheel lying flat.
    Yaw,
    /// Tilt the controller left/right.
    Roll,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GyroCfg {
    pub act: GyroAct,
    pub button: Option<PadInput>,
    pub out: GyroOut,
    pub sens_x: u16,
    pub sens_y: u16,
    pub axis: GyroAxis,
    pub invert_x: bool,
    pub invert_y: bool,
    /// Degrees per second ignored (removes drift / hand tremor).
    pub deadzone: u8,
}

impl Default for GyroCfg {
    fn default() -> Self {
        GyroCfg {
            act: GyroAct::Off,
            button: Some(PadInput::LeftTrigger),
            out: GyroOut::Mouse,
            sens_x: 100,
            sens_y: 100,
            axis: GyroAxis::Yaw,
            invert_x: false,
            invert_y: false,
            deadzone: 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameProfile {
    /// Template this profile started from (informational).
    pub template: String,
    /// When false the game sees the real controller untouched.
    pub enabled: bool,
    /// Create a virtual Xbox 360 controller (turn off for keyboard & mouse-only games).
    pub virtual_pad: bool,
    pub buttons: BTreeMap<PadInput, Binding>,
    /// Holding this input switches to the shift layer.
    pub shift_button: Option<PadInput>,
    pub shift: BTreeMap<PadInput, Binding>,
    pub sticks: [StickCfg; 2],
    pub triggers: [TriggerCfg; 2],
    pub touch: [TouchCfg; 2],
    pub gyro: GyroCfg,
}

impl Default for GameProfile {
    fn default() -> Self {
        template("Gamepad").unwrap()
    }
}

pub const TEMPLATES: &[&str] = &[
    "Gamepad",
    "Gamepad + gyro aim",
    "Keyboard & mouse",
    "Southpaw gamepad",
];

fn gamepad_buttons() -> BTreeMap<PadInput, Binding> {
    use PadInput as P;
    let mut m = BTreeMap::new();
    for (p, b) in [
        (P::A, PadBtn::A),
        (P::B, PadBtn::B),
        (P::X, PadBtn::X),
        (P::Y, PadBtn::Y),
        (P::LeftShoulder, PadBtn::LB),
        (P::RightShoulder, PadBtn::RB),
        (P::Back, PadBtn::Back),
        (P::Start, PadBtn::Start),
        (P::Guide, PadBtn::Guide),
        (P::LeftStickClick, PadBtn::LS),
        (P::RightStickClick, PadBtn::RS),
        (P::DPadUp, PadBtn::DUp),
        (P::DPadDown, PadBtn::DDown),
        (P::DPadLeft, PadBtn::DLeft),
        (P::DPadRight, PadBtn::DRight),
    ] {
        m.insert(p, Binding::one(Out::Pad(b)));
    }
    m.insert(P::Touch2Click, Binding::one(Out::Mouse(MouseBtn::Left)));
    m
}

pub fn template(name: &str) -> Option<GameProfile> {
    use PadInput as P;
    let mut p = GameProfile {
        template: name.to_string(),
        enabled: true,
        virtual_pad: true,
        buttons: gamepad_buttons(),
        shift_button: None,
        shift: BTreeMap::new(),
        sticks: [
            StickCfg::new(StickMode::LeftStick),
            StickCfg::new(StickMode::RightStick),
        ],
        triggers: [TriggerCfg::default(), TriggerCfg::default()],
        touch: [
            TouchCfg::default(),
            TouchCfg {
                mode: TouchMode::Mouse,
                ..TouchCfg::default()
            },
        ],
        gyro: GyroCfg::default(),
    };
    match name {
        "Gamepad" => {}
        "Gamepad + gyro aim" => {
            p.gyro.act = GyroAct::WhileHeld;
            p.gyro.button = Some(P::LeftTrigger);
            p.gyro.out = GyroOut::RightStick;
        }
        "Southpaw gamepad" => {
            p.sticks = [
                StickCfg::new(StickMode::RightStick),
                StickCfg::new(StickMode::LeftStick),
            ];
        }
        "Keyboard & mouse" => {
            p.virtual_pad = false;
            let mut m = BTreeMap::new();
            for (b, k) in [
                (P::A, "Space"),
                (P::B, "C"),
                (P::X, "R"),
                (P::Y, "E"),
                (P::LeftShoulder, "Q"),
                (P::RightShoulder, "F"),
                (P::Back, "Tab"),
                (P::Start, "Esc"),
                (P::LeftStickClick, "LeftShift"),
                (P::RightStickClick, "V"),
                (P::DPadUp, "1"),
                (P::DPadRight, "2"),
                (P::DPadDown, "3"),
                (P::DPadLeft, "4"),
                (P::Misc1, "M"),
                (P::Paddle1, "G"),
                (P::Paddle2, "LeftCtrl"),
                (P::Paddle3, "H"),
                (P::Paddle4, "Z"),
            ] {
                m.insert(b, Binding::key(k));
            }
            m.insert(P::Touch2Click, Binding::one(Out::Mouse(MouseBtn::Left)));
            m.insert(P::TouchClick, Binding::one(Out::Mouse(MouseBtn::Right)));
            p.buttons = m;
            p.sticks[0] = StickCfg {
                mode: StickMode::Buttons,
                deadzone: 25,
                dirs: [
                    Binding::key("W"),
                    Binding::key("S"),
                    Binding::key("A"),
                    Binding::key("D"),
                ],
                ..StickCfg::new(StickMode::Buttons)
            };
            p.sticks[1] = StickCfg {
                curve: Curve::Smooth,
                ..StickCfg::new(StickMode::Mouse)
            };
            p.triggers = [
                TriggerCfg {
                    mode: TriggerMode::Buttons,
                    soft: Binding::one(Out::Mouse(MouseBtn::Right)),
                    ..Default::default()
                },
                TriggerCfg {
                    mode: TriggerMode::Buttons,
                    soft: Binding::one(Out::Mouse(MouseBtn::Left)),
                    ..Default::default()
                },
            ];
            p.touch[0] = TouchCfg {
                mode: TouchMode::Scroll,
                ..TouchCfg::default()
            };
            p.gyro.act = GyroAct::WhileHeld;
            p.gyro.button = Some(P::LeftTrigger);
            p.gyro.out = GyroOut::Mouse;
        }
        _ => return None,
    }
    Some(p)
}

// ------------------------------------------------------------------ storage

fn dir(paths: &Paths) -> PathBuf {
    paths.config.join("game_profiles")
}

fn file(paths: &Paths, game: Option<&str>) -> PathBuf {
    dir(paths).join(format!("{}.json", game.unwrap_or("default")))
}

/// The profile used by games without their own profile.
pub fn load_default(paths: &Paths) -> GameProfile {
    fs::read_to_string(file(paths, None))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn has_custom(paths: &Paths, game: &str) -> bool {
    file(paths, Some(game)).is_file()
}

/// The profile a game actually runs with.
pub fn effective(paths: &Paths, game: &str) -> GameProfile {
    fs::read_to_string(file(paths, Some(game)))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| load_default(paths))
}

pub fn save(paths: &Paths, game: Option<&str>, p: &GameProfile) -> Result<()> {
    fs::create_dir_all(dir(paths))?;
    fs::write(file(paths, game), serde_json::to_string_pretty(p)?)?;
    Ok(())
}

pub fn delete(paths: &Paths, game: &str) -> Result<()> {
    let f = file(paths, Some(game));
    if f.exists() {
        fs::remove_file(f)?;
    }
    Ok(())
}

// ------------------------------------------------------------------ keyboard key table

/// Keyboard keys that bindings can press: (name, Linux input event code).
pub const KEYS: &[(&str, u16)] = &[
    ("Esc", 1),
    ("1", 2),
    ("2", 3),
    ("3", 4),
    ("4", 5),
    ("5", 6),
    ("6", 7),
    ("7", 8),
    ("8", 9),
    ("9", 10),
    ("0", 11),
    ("Minus", 12),
    ("Equal", 13),
    ("Backspace", 14),
    ("Tab", 15),
    ("Q", 16),
    ("W", 17),
    ("E", 18),
    ("R", 19),
    ("T", 20),
    ("Y", 21),
    ("U", 22),
    ("I", 23),
    ("O", 24),
    ("P", 25),
    ("LeftBracket", 26),
    ("RightBracket", 27),
    ("Enter", 28),
    ("LeftCtrl", 29),
    ("A", 30),
    ("S", 31),
    ("D", 32),
    ("F", 33),
    ("G", 34),
    ("H", 35),
    ("J", 36),
    ("K", 37),
    ("L", 38),
    ("Semicolon", 39),
    ("Apostrophe", 40),
    ("Grave", 41),
    ("LeftShift", 42),
    ("Backslash", 43),
    ("Z", 44),
    ("X", 45),
    ("C", 46),
    ("V", 47),
    ("B", 48),
    ("N", 49),
    ("M", 50),
    ("Comma", 51),
    ("Period", 52),
    ("Slash", 53),
    ("RightShift", 54),
    ("KeypadAsterisk", 55),
    ("LeftAlt", 56),
    ("Space", 57),
    ("CapsLock", 58),
    ("F1", 59),
    ("F2", 60),
    ("F3", 61),
    ("F4", 62),
    ("F5", 63),
    ("F6", 64),
    ("F7", 65),
    ("F8", 66),
    ("F9", 67),
    ("F10", 68),
    ("NumLock", 69),
    ("ScrollLock", 70),
    ("Keypad7", 71),
    ("Keypad8", 72),
    ("Keypad9", 73),
    ("KeypadMinus", 74),
    ("Keypad4", 75),
    ("Keypad5", 76),
    ("Keypad6", 77),
    ("KeypadPlus", 78),
    ("Keypad1", 79),
    ("Keypad2", 80),
    ("Keypad3", 81),
    ("Keypad0", 82),
    ("KeypadPeriod", 83),
    ("F11", 87),
    ("F12", 88),
    ("KeypadEnter", 96),
    ("RightCtrl", 97),
    ("KeypadSlash", 98),
    ("PrintScreen", 99),
    ("RightAlt", 100),
    ("Home", 102),
    ("Up", 103),
    ("PageUp", 104),
    ("Left", 105),
    ("Right", 106),
    ("End", 107),
    ("Down", 108),
    ("PageDown", 109),
    ("Insert", 110),
    ("Delete", 111),
    ("Pause", 119),
    ("LeftMeta", 125),
    ("RightMeta", 126),
];

pub fn key_code(name: &str) -> Option<u16> {
    KEYS.iter().find(|(n, _)| *n == name).map(|(_, c)| *c)
}

/// Every output, in picker order.
pub fn all_outputs() -> Vec<Out> {
    let mut v: Vec<Out> = PadBtn::ALL.iter().map(|b| Out::Pad(*b)).collect();
    v.extend([Out::LT, Out::RT]);
    v.extend(MouseBtn::ALL.iter().map(|m| Out::Mouse(*m)));
    v.extend([Out::WheelUp, Out::WheelDown]);
    v.extend(KEYS.iter().map(|(n, _)| Out::Key(n.to_string())));
    v
}

// ------------------------------------------------------------------ engine

/// What the virtual devices should report for one tick.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Frame {
    pub pad: BTreeSet<PadBtn>,
    /// Left and right stick, -32767..32767, Y down-positive.
    pub sticks: [(i16, i16); 2],
    /// Left and right trigger, 0..255.
    pub triggers: [u8; 2],
    pub keys: BTreeSet<String>,
    pub mouse: BTreeSet<MouseBtn>,
    /// Relative mouse motion this tick.
    pub rel: (i32, i32),
    /// Wheel notches this tick (positive = up).
    pub wheel: i32,
}

/// Identifies where a binding lives, for per-source toggle/turbo state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Src {
    Btn(PadInput),
    StickDir(usize, usize),
    TrigSoft(usize),
    TrigFull(usize),
    TouchDir(usize, usize),
}

#[derive(Debug, Default, Clone, Copy)]
struct SrcState {
    held: bool,
    toggled: bool,
    since: f32,
}

const TURBO_HALF_PERIOD: f32 = 0.06;
const MOUSE_STICK_PX_PER_SEC: f32 = 1400.0;
const TOUCH_PX_PER_PAD: f32 = 1800.0;
const GYRO_PX_PER_DEG: f32 = 12.0;
const GYRO_STICK_FULL_DEG_PER_SEC: f32 = 180.0;

pub struct Mapper {
    pub profile: GameProfile,
    clock: f32,
    src: BTreeMap<Src, SrcState>,
    prev_outs: BTreeSet<Out>,
    prev_touch: [Option<(f32, f32)>; 2],
    gyro_toggle: bool,
    gyro_btn_prev: bool,
    mouse_acc: (f32, f32),
    wheel_acc: f32,
}

fn pressed(s: &PadState, p: PadInput) -> bool {
    match p {
        PadInput::LeftTrigger => s.axes[4] as i32 > 32767 * 30 / 100,
        PadInput::RightTrigger => s.axes[5] as i32 > 32767 * 30 / 100,
        _ => s.buttons.contains(&p),
    }
}

/// Radial deadzone + response curve; returns a vector of length ≤ 1 (before sensitivity).
fn shape(x: f32, y: f32, deadzone: u8, curve: Curve) -> (f32, f32) {
    let mag = (x * x + y * y).sqrt();
    let dz = (deadzone.min(90) as f32) / 100.0;
    if mag <= dz || mag == 0.0 {
        return (0.0, 0.0);
    }
    let m = ((mag - dz) / (1.0 - dz))
        .clamp(0.0, 1.0)
        .powf(curve.exponent());
    (x / mag * m, y / mag * m)
}

impl Mapper {
    pub fn new(profile: GameProfile) -> Mapper {
        Mapper {
            profile,
            clock: 0.0,
            src: BTreeMap::new(),
            prev_outs: BTreeSet::new(),
            prev_touch: [None, None],
            gyro_toggle: false,
            gyro_btn_prev: false,
            mouse_acc: (0.0, 0.0),
            wheel_acc: 0.0,
        }
    }

    pub fn gyro_active(&self) -> bool {
        self.gyro_toggle
    }

    /// Evaluate one binding source; pushes its outputs if it is active.
    fn eval(&mut self, src: Src, held: bool, b: &Binding, active: &mut Vec<Out>) {
        let clock = self.clock;
        let st = self.src.entry(src).or_default();
        let rising = held && !st.held;
        if rising {
            st.since = clock;
            if b.mode == BindMode::Toggle {
                st.toggled = !st.toggled;
            }
        }
        st.held = held;
        if b.outs.is_empty() {
            return;
        }
        let on = match b.mode {
            BindMode::Normal => held,
            BindMode::Toggle => st.toggled,
            BindMode::Turbo => {
                held && (((clock - st.since) / TURBO_HALF_PERIOD) as u64).is_multiple_of(2)
            }
        };
        if on {
            active.extend(b.outs.iter().cloned());
        }
    }

    /// Advance the engine by `dt` seconds with the current controller state.
    #[allow(clippy::needless_range_loop)]
    pub fn update(&mut self, s: &PadState, dt: f32) -> Frame {
        self.clock += dt;
        let p = self.profile.clone();
        let mut active: Vec<Out> = Vec::new();
        let mut sticks = [(0.0f32, 0.0f32); 2];
        let mut triggers = [0.0f32; 2];

        // --- buttons (with shift layer)
        let shift_held = p.shift_button.map(|b| pressed(s, b)).unwrap_or(false);
        for &btn in PHYS_BUTTONS {
            if Some(btn) == p.shift_button {
                continue;
            }
            let held = s.buttons.contains(&btn);
            let layer = if shift_held {
                p.shift.get(&btn).filter(|b| !b.is_empty())
            } else {
                None
            };
            let b = layer
                .or_else(|| p.buttons.get(&btn))
                .cloned()
                .unwrap_or_default();
            self.eval(Src::Btn(btn), held, &b, &mut active);
        }

        // --- sticks
        for side in 0..2 {
            let cfg = &p.sticks[side];
            let x = s.axes[side * 2] as f32 / 32767.0;
            let mut y = s.axes[side * 2 + 1] as f32 / 32767.0;
            if cfg.invert_y {
                y = -y;
            }
            let (vx, vy) = shape(x, y, cfg.deadzone, cfg.curve);
            let sens = cfg.sensitivity as f32 / 100.0;
            match cfg.mode {
                StickMode::LeftStick | StickMode::RightStick => {
                    let o = if cfg.mode == StickMode::LeftStick {
                        0
                    } else {
                        1
                    };
                    sticks[o].0 += vx * sens;
                    sticks[o].1 += vy * sens;
                }
                StickMode::Mouse => {
                    self.mouse_acc.0 += vx * sens * MOUSE_STICK_PX_PER_SEC * dt;
                    self.mouse_acc.1 += vy * sens * MOUSE_STICK_PX_PER_SEC * dt;
                }
                StickMode::Scroll => self.wheel_acc += -vy * sens * 12.0 * dt,
                StickMode::Buttons | StickMode::Off => {}
            }
            let on = cfg.mode == StickMode::Buttons;
            let dirs = [vy < -0.3, vy > 0.3, vx < -0.3, vx > 0.3];
            for (d, held) in dirs.into_iter().enumerate() {
                self.eval(
                    Src::StickDir(side, d),
                    on && held,
                    &cfg.dirs[d],
                    &mut active,
                );
            }
        }

        // --- triggers
        for side in 0..2 {
            let cfg = &p.triggers[side];
            let v = (s.axes[4 + side] as f32 / 32767.0).clamp(0.0, 1.0);
            match cfg.mode {
                TriggerMode::Analog => triggers[side] = triggers[side].max(v),
                TriggerMode::Buttons | TriggerMode::Off => {}
            }
            let on = cfg.mode == TriggerMode::Buttons;
            let thr = cfg.threshold.clamp(1, 99) as f32 / 100.0;
            self.eval(Src::TrigSoft(side), on && v >= thr, &cfg.soft, &mut active);
            self.eval(Src::TrigFull(side), on && v >= 0.95, &cfg.full, &mut active);
        }

        // --- touchpads
        for pad in 0..2 {
            let cfg = &p.touch[pad];
            let cur = s.touch[pad];
            let sens = cfg.sensitivity as f32 / 100.0;
            if let (Some(c), Some(pv)) = (cur, self.prev_touch[pad]) {
                let (dx, dy) = (c.0 - pv.0, c.1 - pv.1);
                match cfg.mode {
                    TouchMode::Mouse => {
                        self.mouse_acc.0 += dx * TOUCH_PX_PER_PAD * sens;
                        self.mouse_acc.1 += dy * TOUCH_PX_PER_PAD * sens;
                    }
                    TouchMode::Scroll => self.wheel_acc += -dy * 25.0 * sens,
                    _ => {}
                }
            }
            let mut dirs = [false; 4];
            if let Some((x, y)) = cur {
                let (cx, cy) = ((x - 0.5) * 2.0, (y - 0.5) * 2.0);
                match cfg.mode {
                    TouchMode::RightStick => {
                        let (vx, vy) = shape(cx, cy, 10, Curve::Linear);
                        sticks[1].0 += vx * sens;
                        sticks[1].1 += vy * sens;
                    }
                    TouchMode::Buttons if (cx * cx + cy * cy).sqrt() > 0.3 => {
                        if cx.abs() > cy.abs() {
                            dirs[if cx < 0.0 { 2 } else { 3 }] = true;
                        } else {
                            dirs[if cy < 0.0 { 0 } else { 1 }] = true;
                        }
                    }
                    _ => {}
                }
            }
            for (d, held) in dirs.into_iter().enumerate() {
                self.eval(Src::TouchDir(pad, d), held, &cfg.dirs[d], &mut active);
            }
            self.prev_touch[pad] = cur;
        }

        // --- gyro
        let g = &p.gyro;
        let btn = g.button.map(|b| pressed(s, b)).unwrap_or(false);
        let on = match g.act {
            GyroAct::Off => false,
            GyroAct::Always => true,
            GyroAct::WhileHeld => btn,
            GyroAct::OffWhileHeld => !btn,
            GyroAct::Toggle => {
                if btn && !self.gyro_btn_prev {
                    self.gyro_toggle = !self.gyro_toggle;
                }
                self.gyro_toggle
            }
        };
        self.gyro_btn_prev = btn;
        if g.act != GyroAct::Toggle {
            self.gyro_toggle = on;
        }
        if on && s.has_gyro {
            let deg = 57.295_78f32;
            let dz = g.deadzone as f32;
            let cut = |v: f32| {
                if v.abs() < dz {
                    0.0
                } else {
                    v - dz * v.signum()
                }
            };
            let pitch = cut(s.gyro[0] * deg);
            let h = cut(match g.axis {
                GyroAxis::Yaw => s.gyro[1] * deg,
                GyroAxis::Roll => s.gyro[2] * deg,
            });
            let mut dx = -h * g.sens_x as f32 / 100.0;
            let mut dy = -pitch * g.sens_y as f32 / 100.0;
            if g.invert_x {
                dx = -dx;
            }
            if g.invert_y {
                dy = -dy;
            }
            match g.out {
                GyroOut::Mouse => {
                    self.mouse_acc.0 += dx * GYRO_PX_PER_DEG * dt;
                    self.mouse_acc.1 += dy * GYRO_PX_PER_DEG * dt;
                }
                GyroOut::RightStick => {
                    sticks[1].0 += dx / GYRO_STICK_FULL_DEG_PER_SEC;
                    sticks[1].1 += dy / GYRO_STICK_FULL_DEG_PER_SEC;
                }
            }
        }

        // --- assemble the frame
        let mut f = Frame::default();
        let active: BTreeSet<Out> = active.into_iter().collect();
        for o in &active {
            match o {
                Out::Pad(b) => {
                    f.pad.insert(*b);
                }
                Out::LT => triggers[0] = 1.0,
                Out::RT => triggers[1] = 1.0,
                Out::Key(k) => {
                    f.keys.insert(k.clone());
                }
                Out::Mouse(m) => {
                    f.mouse.insert(*m);
                }
                Out::WheelUp if !self.prev_outs.contains(o) => f.wheel += 1,
                Out::WheelDown if !self.prev_outs.contains(o) => f.wheel -= 1,
                _ => {}
            }
        }
        self.prev_outs = active;
        for i in 0..2 {
            let (x, y) = sticks[i];
            f.sticks[i] = (
                (x.clamp(-1.0, 1.0) * 32767.0) as i16,
                (y.clamp(-1.0, 1.0) * 32767.0) as i16,
            );
            f.triggers[i] = (triggers[i].clamp(0.0, 1.0) * 255.0).round() as u8;
        }
        f.rel = (
            self.mouse_acc.0.trunc() as i32,
            self.mouse_acc.1.trunc() as i32,
        );
        self.mouse_acc.0 -= f.rel.0 as f32;
        self.mouse_acc.1 -= f.rel.1 as f32;
        let w = self.wheel_acc.trunc() as i32;
        self.wheel_acc -= w as f32;
        f.wheel += w;
        f
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PadInput as P;

    fn state(buttons: &[PadInput]) -> PadState {
        PadState {
            buttons: buttons.iter().copied().collect(),
            ..Default::default()
        }
    }

    #[test]
    fn templates_and_keys_are_valid() {
        for t in TEMPLATES {
            let p = template(t).unwrap();
            for b in p
                .buttons
                .values()
                .chain(p.sticks.iter().flat_map(|s| s.dirs.iter()))
            {
                for o in &b.outs {
                    if let Out::Key(k) = o {
                        assert!(key_code(k).is_some(), "{} in {}", k, t);
                    }
                }
            }
            let json = serde_json::to_string(&p).unwrap();
            let back: GameProfile = serde_json::from_str(&json).unwrap();
            assert_eq!(back, p);
        }
        let mut names: Vec<_> = KEYS.iter().map(|k| k.0).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), KEYS.len());
    }

    #[test]
    fn gamepad_passthrough() {
        let mut m = Mapper::new(template("Gamepad").unwrap());
        let mut s = state(&[P::A, P::DPadLeft]);
        s.axes = [32767, 0, 0, -32767, 32767, 0];
        let f = m.update(&s, 0.01);
        assert!(f.pad.contains(&PadBtn::A) && f.pad.contains(&PadBtn::DLeft));
        assert_eq!(f.sticks[0], (32767, 0));
        assert_eq!(f.sticks[1], (0, -32767));
        assert_eq!(f.triggers, [255, 0]);
        assert!(f.keys.is_empty() && f.rel == (0, 0));
        // deadzone
        s.axes = [2000, 1000, 0, 0, 0, 0];
        assert_eq!(m.update(&s, 0.01).sticks[0], (0, 0));
    }

    #[test]
    fn keyboard_mouse_template() {
        let mut m = Mapper::new(template("Keyboard & mouse").unwrap());
        let mut s = state(&[P::A]);
        s.axes = [0, -32767, 32767, 0, 0, 32767];
        let f = m.update(&s, 0.1);
        assert!(f.keys.contains("Space") && f.keys.contains("W"));
        assert!(f.mouse.contains(&MouseBtn::Left), "RT soft pull clicks");
        assert!(
            f.rel.0 > 100 && f.rel.1 == 0,
            "right stick moves the mouse right: {:?}",
            f.rel
        );
        assert!(f.pad.is_empty() && f.sticks == [(0, 0); 2]);
    }

    #[test]
    fn shift_layer_turbo_and_toggle() {
        let mut p = template("Gamepad").unwrap();
        p.shift_button = Some(P::Paddle2);
        p.shift.insert(P::A, Binding::key("F5"));
        p.buttons.insert(
            P::B,
            Binding {
                outs: vec![Out::Key("LeftCtrl".into()), Out::Key("S".into())],
                mode: BindMode::Toggle,
            },
        );
        p.buttons.insert(
            P::X,
            Binding {
                outs: vec![Out::Pad(PadBtn::X)],
                mode: BindMode::Turbo,
            },
        );
        let mut m = Mapper::new(p);
        let f = m.update(&state(&[P::A, P::Paddle2]), 0.01);
        assert!(f.keys.contains("F5") && !f.pad.contains(&PadBtn::A));
        // toggle: press, release → still held; press, release → released
        assert!(m.update(&state(&[P::B]), 0.01).keys.contains("S"));
        assert!(m.update(&state(&[]), 0.01).keys.contains("LeftCtrl"));
        m.update(&state(&[P::B]), 0.01);
        assert!(m.update(&state(&[]), 0.01).keys.is_empty());
        // turbo alternates while held
        let mut seen = (false, false);
        for _ in 0..20 {
            let on = m.update(&state(&[P::X]), 0.02).pad.contains(&PadBtn::X);
            if on {
                seen.0 = true
            } else {
                seen.1 = true
            }
        }
        assert!(seen.0 && seen.1);
    }

    #[test]
    fn gyro_and_touch_mouse() {
        let mut p = template("Gamepad").unwrap();
        p.gyro.act = GyroAct::WhileHeld;
        p.gyro.button = Some(P::LeftTrigger);
        p.gyro.out = GyroOut::Mouse;
        let mut m = Mapper::new(p);
        let mut s = state(&[]);
        s.has_gyro = true;
        s.gyro = [0.0, 1.0, 0.0]; // turning left ~57°/s
        assert_eq!(m.update(&s, 0.1).rel, (0, 0), "gyro off until LT is pulled");
        s.axes[4] = 30000;
        let f = m.update(&s, 0.1);
        assert!(f.rel.0 < -50, "yaw left moves the mouse left: {:?}", f.rel);
        // right trackpad = mouse in the Gamepad template
        let mut s = state(&[]);
        s.touch[1] = Some((0.5, 0.5));
        m.update(&s, 0.01);
        s.touch[1] = Some((0.6, 0.5));
        assert!(m.update(&s, 0.01).rel.0 > 100);
    }

    #[test]
    fn wheel_fires_once_per_press() {
        let mut p = template("Gamepad").unwrap();
        p.buttons.insert(P::Y, Binding::one(Out::WheelDown));
        let mut m = Mapper::new(p);
        assert_eq!(m.update(&state(&[P::Y]), 0.01).wheel, -1);
        assert_eq!(m.update(&state(&[P::Y]), 0.01).wheel, 0);
        m.update(&state(&[]), 0.01);
        assert_eq!(m.update(&state(&[P::Y]), 0.01).wheel, -1);
    }
}
