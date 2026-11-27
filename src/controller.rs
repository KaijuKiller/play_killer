//! Game controller input through SDL.
//!
//! Default backend: **SDL3** (`controller` feature). It drives the 2nd-generation (2026)
//! Steam Controller, the Steam Deck (both trackpads), DualSense/Edge, Xbox Elite paddles and
//! everything SDL2 could. A legacy **SDL2** backend is kept behind `controller-sdl2`.
//! SDL2 and SDL3 export the same C symbol names, so only one can be linked into a binary.
//!
//! Both backends feed raw events into `Core`, which produces `PadInput`s (buttons, rear
//! paddles, stick/trigger directions and touchpad gestures for up to two touchpads).

#![cfg_attr(
    not(any(feature = "controller", feature = "controller-sdl2")),
    allow(dead_code)
)]
use crate::controls::{PadInput, Tuning};
use crate::mapper::PadState;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[cfg(all(feature = "controller", feature = "controller-sdl2"))]
compile_error!("enable only one of the `controller` (SDL3) and `controller-sdl2` features");

/// One controller input event. `repeat` is set for auto-repeat while held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PadSignal {
    pub input: PadInput,
    pub repeat: bool,
}

/// Snapshot shown in the controls screen's live-input panel.
#[derive(Debug, Clone, Default)]
pub struct PadStatus {
    pub backend: &'static str,
    pub name: Option<String>,
    pub count: usize,
    /// Number of touchpads the controller reports (2 on the new Steam Controller / Deck).
    pub touchpads: u16,
    pub has_paddles: bool,
    /// (touchpad index, x, y) of fingers currently down.
    pub fingers: Vec<(usize, f32, f32)>,
    pub held: Vec<PadInput>,
    /// USB vendor / product ids of connected controllers.
    pub ids: Vec<(u16, u16)>,
    pub has_gyro: bool,
}

pub fn backend_name() -> &'static str {
    if cfg!(feature = "controller") {
        "SDL3"
    } else if cfg!(feature = "controller-sdl2") {
        "SDL2"
    } else {
        "none"
    }
}

/// Touchpad gesture recogniser (pure logic, so it can be unit-tested without hardware).
#[derive(Debug, Default)]
pub struct Gestures {
    fingers: std::collections::HashMap<u32, Finger>,
    max_fingers: usize,
    last_x: f32,
    clicked: bool,
}

#[derive(Debug, Clone, Copy)]
struct Finger {
    start: (f32, f32),
    anchor: (f32, f32),
    pos: (f32, f32),
    at: std::time::Instant,
    swiped: bool,
}

fn swipe_dir(dx: f32, dy: f32) -> PadInput {
    if dx.abs() > dy.abs() {
        if dx < 0.0 {
            PadInput::TouchSwipeLeft
        } else {
            PadInput::TouchSwipeRight
        }
    } else if dy < 0.0 {
        PadInput::TouchSwipeUp
    } else {
        PadInput::TouchSwipeDown
    }
}

impl Gestures {
    pub fn positions(&self) -> Vec<(f32, f32)> {
        self.fingers.values().map(|f| f.pos).collect()
    }

    pub fn clear(&mut self) {
        *self = Gestures::default();
    }

    pub fn down(&mut self, finger: u32, x: f32, y: f32, now: std::time::Instant) {
        if self.fingers.is_empty() {
            self.max_fingers = 0;
            self.clicked = false;
        }
        self.fingers.insert(
            finger,
            Finger {
                start: (x, y),
                anchor: (x, y),
                pos: (x, y),
                at: now,
                swiped: false,
            },
        );
        self.max_fingers = self.max_fingers.max(self.fingers.len());
        self.last_x = x;
    }

    pub fn motion(&mut self, finger: u32, x: f32, y: f32, t: &Tuning) -> Option<PadInput> {
        self.last_x = x;
        let two = self.max_fingers > 1;
        let swipe = t.swipe_distance.clamp(3, 95) as f32 / 100.0;
        let f = self.fingers.get_mut(&finger)?;
        f.pos = (x, y);
        let (dx, dy) = (x - f.anchor.0, y - f.anchor.1);
        if t.touch_scroll && !two && (dx * dx + dy * dy).sqrt() >= swipe {
            f.anchor = (x, y);
            f.swiped = true;
            return Some(swipe_dir(dx, dy));
        }
        None
    }

    pub fn up(
        &mut self,
        finger: u32,
        x: f32,
        y: f32,
        t: &Tuning,
        now: std::time::Instant,
    ) -> Option<PadInput> {
        let f = self.fingers.remove(&finger)?;
        let swipe = t.swipe_distance.clamp(3, 95) as f32 / 100.0;
        let (dx, dy) = (x - f.start.0, y - f.start.1);
        let dist = (dx * dx + dy * dy).sqrt();
        let quick = now.duration_since(f.at) < std::time::Duration::from_millis(300);
        if !self.fingers.is_empty() || self.clicked {
            return None;
        }
        if self.max_fingers >= 2 {
            (t.touch_taps && quick).then_some(PadInput::TouchTwoFingerTap)
        } else if !t.touch_scroll && dist >= swipe {
            Some(swipe_dir(dx, dy))
        } else if t.touch_taps && quick && !f.swiped && dist < 0.05 {
            Some(PadInput::TouchTap)
        } else {
            None
        }
    }

    /// The physical touchpad button was pressed.
    pub fn click(&mut self, t: &Tuning) -> PadInput {
        self.clicked = true;
        if !t.touch_split {
            PadInput::TouchClick
        } else if self.last_x < 0.5 {
            PadInput::TouchClickLeft
        } else {
            PadInput::TouchClickRight
        }
    }
}

/// Backend-neutral input state machine.
#[derive(Default)]
pub struct Core {
    held: BTreeMap<PadInput, (Instant, Instant)>,
    /// LeftX, LeftY, RightX, RightY, LeftTrigger, RightTrigger
    axes: [i16; 6],
    touch: [Gestures; 2],
    pub seen_paddles: bool,
    /// Raw physical state for the in-game mapper.
    pub raw: PadState,
}

#[derive(Debug, Clone, Copy)]
pub enum TouchPhase {
    Down,
    Motion,
    Up,
}

impl Core {
    pub fn reset(&mut self) {
        self.held.clear();
        self.axes = [0; 6];
        self.touch[0].clear();
        self.touch[1].clear();
        let gyro = self.raw.has_gyro;
        self.raw = PadState {
            has_gyro: gyro,
            ..PadState::default()
        };
    }

    /// A physical button changed (also records raw state for the mapper).
    pub fn physical(&mut self, out: &mut Vec<PadSignal>, p: PadInput, down: bool, now: Instant) {
        if down {
            self.raw.buttons.insert(p);
        } else {
            self.raw.buttons.remove(&p);
        }
        self.button(out, p, down, now);
    }

    pub fn held(&self) -> Vec<PadInput> {
        self.held.keys().copied().collect()
    }

    pub fn fingers(&self) -> Vec<(usize, f32, f32)> {
        let mut v = Vec::new();
        for (i, g) in self.touch.iter().enumerate() {
            v.extend(g.positions().into_iter().map(|(x, y)| (i, x, y)));
        }
        v
    }

    fn press(&mut self, out: &mut Vec<PadSignal>, p: PadInput, now: Instant) {
        if matches!(
            p,
            PadInput::Paddle1 | PadInput::Paddle2 | PadInput::Paddle3 | PadInput::Paddle4
        ) {
            self.seen_paddles = true;
        }
        if let std::collections::btree_map::Entry::Vacant(e) = self.held.entry(p) {
            e.insert((now, now));
            out.push(PadSignal {
                input: p,
                repeat: false,
            });
        }
    }

    pub fn button(&mut self, out: &mut Vec<PadSignal>, p: PadInput, down: bool, now: Instant) {
        if down {
            self.press(out, p, now);
        } else {
            self.held.remove(&p);
        }
    }

    /// Physical click of touchpad `pad` (0 = main / left, 1 = right).
    pub fn touch_click(
        &mut self,
        out: &mut Vec<PadSignal>,
        pad: usize,
        down: bool,
        t: &Tuning,
        now: Instant,
    ) {
        let phys = if pad == 0 {
            PadInput::TouchClick
        } else {
            PadInput::Touch2Click
        };
        if down {
            self.raw.buttons.insert(phys);
        } else {
            self.raw.buttons.remove(&phys);
        }
        if down {
            let p = if pad == 0 {
                self.touch[0].click(t)
            } else {
                self.touch[1].click(t);
                PadInput::Touch2Click
            };
            self.press(out, p, now);
        } else if pad == 0 {
            for p in [
                PadInput::TouchClick,
                PadInput::TouchClickLeft,
                PadInput::TouchClickRight,
            ] {
                self.held.remove(&p);
            }
        } else {
            self.held.remove(&PadInput::Touch2Click);
        }
    }

    /// Axis 0..6 = LeftX, LeftY, RightX, RightY, LeftTrigger, RightTrigger.
    pub fn axis(
        &mut self,
        out: &mut Vec<PadSignal>,
        axis: usize,
        value: i16,
        t: &Tuning,
        now: Instant,
    ) {
        use PadInput as P;
        if axis >= 6 {
            return;
        }
        self.axes[axis] = value;
        self.raw.axes[axis] = value;
        let dz = t.stick_deadzone.clamp(5, 95) as i32 * 32767 / 100;
        let tt = t.trigger_threshold.clamp(5, 95) as i32 * 32767 / 100;
        let a = self.axes.map(|v| v as i32);
        let mut want: Vec<(PadInput, bool)> = Vec::new();
        for (x, y, up, down, left, right) in [
            (
                a[0],
                a[1],
                P::LeftStickUp,
                P::LeftStickDown,
                P::LeftStickLeft,
                P::LeftStickRight,
            ),
            (
                a[2],
                a[3],
                P::RightStickUp,
                P::RightStickDown,
                P::RightStickLeft,
                P::RightStickRight,
            ),
        ] {
            // Only the dominant direction counts, so diagonals don't fire twice.
            let vert = y.abs() >= x.abs();
            want.push((up, vert && y < -dz));
            want.push((down, vert && y > dz));
            want.push((left, !vert && x < -dz));
            want.push((right, !vert && x > dz));
        }
        want.push((P::LeftTrigger, a[4] > tt));
        want.push((P::RightTrigger, a[5] > tt));
        for (p, on) in want {
            self.button(out, p, on, now);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn touch(
        &mut self,
        out: &mut Vec<PadSignal>,
        pad: usize,
        finger: u32,
        x: f32,
        y: f32,
        phase: TouchPhase,
        t: &Tuning,
        now: Instant,
    ) {
        let pad = pad.min(1);
        let g = &mut self.touch[pad];
        let r = match phase {
            TouchPhase::Down => {
                g.down(finger, x, y, now);
                None
            }
            TouchPhase::Motion => g.motion(finger, x, y, t),
            TouchPhase::Up => g.up(finger, x, y, t, now),
        };
        self.raw.touch[pad] = g.positions().first().copied();
        if let Some(p) = r {
            let p = if pad == 1 { p.on_second_pad() } else { p };
            out.push(PadSignal {
                input: p,
                repeat: false,
            });
        }
    }

    /// Auto-repeat for everything held; the app decides which commands use it.
    pub fn repeats(&mut self, out: &mut Vec<PadSignal>, t: &Tuning, now: Instant) {
        let delay = Duration::from_millis(t.repeat_delay_ms as u64);
        let rate = Duration::from_millis(t.repeat_rate_ms.max(20) as u64);
        for (p, (since, last)) in self.held.iter_mut() {
            if now.duration_since(*since) >= delay && now.duration_since(*last) >= rate {
                *last = now;
                out.push(PadSignal {
                    input: *p,
                    repeat: true,
                });
            }
        }
    }
}

fn set_hints(set: impl Fn(&str, &str) -> bool, t: &Tuning) {
    set("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", "1");
    set("SDL_NO_SIGNAL_HANDLERS", "1");
    let steam = if t.steam_hidapi { "1" } else { "0" };
    // SDL_JOYSTICK_HIDAPI_STEAM also covers the 2026 Steam Controller ("Triton") in SDL3.
    set("SDL_JOYSTICK_HIDAPI_STEAM", steam);
    set("SDL_JOYSTICK_HIDAPI_STEAMDECK", steam);
}

// ------------------------------------------------------------------ SDL3 backend (default)

#[cfg(feature = "controller")]
mod imp {
    use super::*;
    use sdl3::event::Event;
    use sdl3::gamepad::{Axis, Button, Gamepad};
    use sdl3::joystick::JoystickId;
    use sdl3::sensor::SensorType;

    pub struct Controller {
        _sdl: sdl3::Sdl,
        subsystem: sdl3::GamepadSubsystem,
        pump: sdl3::EventPump,
        pads: Vec<(JoystickId, Gamepad)>,
        core: Core,
        gyro: bool,
    }

    fn map_button(b: Button) -> Option<PadInput> {
        use PadInput as P;
        Some(match b {
            Button::South => P::A,
            Button::East => P::B,
            Button::West => P::X,
            Button::North => P::Y,
            Button::Back => P::Back,
            Button::Guide => P::Guide,
            Button::Start => P::Start,
            Button::LeftStick => P::LeftStickClick,
            Button::RightStick => P::RightStickClick,
            Button::LeftShoulder => P::LeftShoulder,
            Button::RightShoulder => P::RightShoulder,
            Button::DPadUp => P::DPadUp,
            Button::DPadDown => P::DPadDown,
            Button::DPadLeft => P::DPadLeft,
            Button::DPadRight => P::DPadRight,
            Button::Misc1 => P::Misc1,
            Button::Misc2 => P::Misc2,
            Button::Misc3 => P::Misc3,
            Button::Misc4 => P::Misc4,
            Button::Misc5 => P::Misc5,
            Button::Misc6 => P::Misc6,
            Button::RightPaddle1 => P::Paddle1,
            Button::LeftPaddle1 => P::Paddle2,
            Button::RightPaddle2 => P::Paddle3,
            Button::LeftPaddle2 => P::Paddle4,
            Button::Touchpad => return None,
        })
    }

    fn axis_index(a: Axis) -> usize {
        match a {
            Axis::LeftX => 0,
            Axis::LeftY => 1,
            Axis::RightX => 2,
            Axis::RightY => 3,
            Axis::TriggerLeft => 4,
            Axis::TriggerRight => 5,
        }
    }

    impl Controller {
        pub fn new(t: &Tuning) -> Result<Self, String> {
            set_hints(sdl3::hint::set, t);
            let sdl = sdl3::init().map_err(|e| e.to_string())?;
            let subsystem = sdl.gamepad().map_err(|e| e.to_string())?;
            let pump = sdl.event_pump().map_err(|e| e.to_string())?;
            let mut c = Controller {
                _sdl: sdl,
                subsystem,
                pump,
                pads: Vec::new(),
                core: Core::default(),
                gyro: false,
            };
            for id in c.subsystem.gamepads().unwrap_or_default() {
                c.add(id);
            }
            Ok(c)
        }

        fn add(&mut self, id: JoystickId) {
            if self.pads.iter().any(|(i, _)| *i == id) {
                return;
            }
            if let Ok(p) = self.subsystem.open(id) {
                if self.gyro {
                    let _ = p.sensor_set_enabled(SensorType::Gyroscope, true);
                }
                self.pads.push((id, p));
            }
        }

        /// Turn gyro reporting on/off (costs a little bandwidth, so only while needed).
        pub fn set_gyro(&mut self, on: bool) {
            if on == self.gyro {
                return;
            }
            self.gyro = on;
            for (_, p) in &self.pads {
                let _ = p.sensor_set_enabled(SensorType::Gyroscope, on);
            }
        }

        /// Current physical state (for the in-game mapper and its preview).
        pub fn state(&self) -> PadState {
            self.core.raw.clone()
        }

        /// Rumble every connected controller.
        pub fn rumble(&mut self, strong: u16, weak: u16, ms: u32) {
            for (_, p) in self.pads.iter_mut() {
                let _ = p.set_rumble(strong, weak, ms);
            }
        }

        /// Dual-trackpad pads (Steam Deck, 2026 Steam Controller) report the right-pad click as MISC2.
        fn dual_pads(&self, id: JoystickId) -> bool {
            self.pads
                .iter()
                .any(|(i, p)| *i == id && p.touchpads_count() >= 2)
        }

        pub fn status(&self) -> PadStatus {
            let first = self.pads.first().map(|(_, p)| p);
            PadStatus {
                backend: "SDL3",
                name: first.and_then(|p| p.name()),
                count: self.pads.len(),
                touchpads: first.map(|p| p.touchpads_count()).unwrap_or(0),
                has_paddles: first
                    .map(|p| p.has_button(Button::RightPaddle1))
                    .unwrap_or(false)
                    || self.core.seen_paddles,
                fingers: self.core.fingers(),
                held: self.core.held(),
                ids: self
                    .pads
                    .iter()
                    .map(|(_, p)| (p.vendor_id().unwrap_or(0), p.product_id().unwrap_or(0)))
                    .collect(),
                has_gyro: self.core.raw.has_gyro,
            }
        }

        pub fn poll(&mut self, t: &Tuning) -> Vec<PadSignal> {
            let mut out = Vec::new();
            let now = Instant::now();
            let events: Vec<Event> = self.pump.poll_iter().collect();
            if self.gyro {
                let mut g = [0f32; 3];
                let ok = self
                    .pads
                    .first()
                    .map(|(_, p)| {
                        p.sensor_enabled(SensorType::Gyroscope)
                            && p.sensor_get_data(SensorType::Gyroscope, &mut g).is_ok()
                    })
                    .unwrap_or(false);
                self.core.raw.has_gyro = ok;
                self.core.raw.gyro = if ok { g } else { [0.0; 3] };
            }
            for ev in events {
                match ev {
                    Event::GamepadAdded { which, .. } => self.add(which),
                    Event::GamepadRemoved { which, .. } => {
                        self.pads.retain(|(i, _)| *i != which);
                        self.core.reset();
                    }
                    Event::GamepadButtonDown { which, button, .. }
                    | Event::GamepadButtonUp { which, button, .. } => {
                        let down = matches!(ev, Event::GamepadButtonDown { .. });
                        if button == Button::Touchpad {
                            self.core.touch_click(&mut out, 0, down, t, now);
                        } else if button == Button::Misc2 && self.dual_pads(which) {
                            self.core.touch_click(&mut out, 1, down, t, now);
                        } else if let Some(p) = map_button(button) {
                            self.core.physical(&mut out, p, down, now);
                        }
                    }
                    Event::GamepadAxisMotion { axis, value, .. } => {
                        self.core.axis(&mut out, axis_index(axis), value, t, now)
                    }
                    Event::GamepadTouchpadDown {
                        touchpad,
                        finger,
                        x,
                        y,
                        ..
                    } => self.core.touch(
                        &mut out,
                        touchpad.max(0) as usize,
                        finger as u32,
                        x,
                        y,
                        TouchPhase::Down,
                        t,
                        now,
                    ),
                    Event::GamepadTouchpadMotion {
                        touchpad,
                        finger,
                        x,
                        y,
                        ..
                    } => self.core.touch(
                        &mut out,
                        touchpad.max(0) as usize,
                        finger as u32,
                        x,
                        y,
                        TouchPhase::Motion,
                        t,
                        now,
                    ),
                    Event::GamepadTouchpadUp {
                        touchpad,
                        finger,
                        x,
                        y,
                        ..
                    } => self.core.touch(
                        &mut out,
                        touchpad.max(0) as usize,
                        finger as u32,
                        x,
                        y,
                        TouchPhase::Up,
                        t,
                        now,
                    ),
                    _ => {}
                }
            }
            self.core.repeats(&mut out, t, now);
            out
        }
    }
}

// ------------------------------------------------------------------ SDL2 backend (legacy)

#[cfg(all(feature = "controller-sdl2", not(feature = "controller")))]
mod imp {
    use super::*;
    use sdl2::controller::{Axis, Button, GameController};
    use sdl2::event::Event;

    pub struct Controller {
        _sdl: sdl2::Sdl,
        subsystem: sdl2::GameControllerSubsystem,
        pump: sdl2::EventPump,
        pads: Vec<GameController>,
        core: Core,
    }

    fn map_button(b: Button) -> Option<PadInput> {
        use PadInput as P;
        Some(match b {
            Button::A => P::A,
            Button::B => P::B,
            Button::X => P::X,
            Button::Y => P::Y,
            Button::Back => P::Back,
            Button::Guide => P::Guide,
            Button::Start => P::Start,
            Button::LeftStick => P::LeftStickClick,
            Button::RightStick => P::RightStickClick,
            Button::LeftShoulder => P::LeftShoulder,
            Button::RightShoulder => P::RightShoulder,
            Button::DPadUp => P::DPadUp,
            Button::DPadDown => P::DPadDown,
            Button::DPadLeft => P::DPadLeft,
            Button::DPadRight => P::DPadRight,
            Button::Misc1 => P::Misc1,
            Button::Paddle1 => P::Paddle1,
            Button::Paddle2 => P::Paddle2,
            Button::Paddle3 => P::Paddle3,
            Button::Paddle4 => P::Paddle4,
            Button::Touchpad => return None,
        })
    }

    fn axis_index(a: Axis) -> usize {
        match a {
            Axis::LeftX => 0,
            Axis::LeftY => 1,
            Axis::RightX => 2,
            Axis::RightY => 3,
            Axis::TriggerLeft => 4,
            Axis::TriggerRight => 5,
        }
    }

    impl Controller {
        pub fn new(t: &Tuning) -> Result<Self, String> {
            set_hints(sdl2::hint::set, t);
            let sdl = sdl2::init()?;
            let subsystem = sdl.game_controller()?;
            let pump = sdl.event_pump()?;
            let mut pads = Vec::new();
            for i in 0..subsystem.num_joysticks()? {
                if subsystem.is_game_controller(i) {
                    if let Ok(p) = subsystem.open(i) {
                        pads.push(p);
                    }
                }
            }
            Ok(Controller {
                _sdl: sdl,
                subsystem,
                pump,
                pads,
                core: Core::default(),
            })
        }

        pub fn status(&self) -> PadStatus {
            let fingers = self.core.fingers();
            PadStatus {
                backend: "SDL2",
                name: self.pads.first().map(|p| p.name()),
                count: self.pads.len(),
                touchpads: if fingers.iter().any(|f| f.0 == 1) {
                    2
                } else if fingers.is_empty() {
                    0
                } else {
                    1
                },
                has_paddles: self.core.seen_paddles,
                fingers,
                held: self.core.held(),
                ids: Vec::new(),
                has_gyro: false,
            }
        }

        pub fn set_gyro(&mut self, _on: bool) {}

        pub fn state(&self) -> PadState {
            self.core.raw.clone()
        }

        pub fn rumble(&mut self, _strong: u16, _weak: u16, _ms: u32) {}

        pub fn poll(&mut self, t: &Tuning) -> Vec<PadSignal> {
            let mut out = Vec::new();
            let now = Instant::now();
            let events: Vec<Event> = self.pump.poll_iter().collect();
            for ev in events {
                match ev {
                    Event::ControllerDeviceAdded { which, .. } => {
                        if let Ok(p) = self.subsystem.open(which) {
                            if !self.pads.iter().any(|q| q.instance_id() == p.instance_id()) {
                                self.pads.push(p);
                            }
                        }
                    }
                    Event::ControllerDeviceRemoved { which, .. } => {
                        self.pads.retain(|p| p.instance_id() != which);
                        self.core.reset();
                    }
                    Event::ControllerButtonDown { button, .. }
                    | Event::ControllerButtonUp { button, .. } => {
                        let down = matches!(ev, Event::ControllerButtonDown { .. });
                        if button == Button::Touchpad {
                            self.core.touch_click(&mut out, 0, down, t, now);
                        } else if let Some(p) = map_button(button) {
                            self.core.physical(&mut out, p, down, now);
                        }
                    }
                    Event::ControllerAxisMotion { axis, value, .. } => {
                        self.core.axis(&mut out, axis_index(axis), value, t, now)
                    }
                    Event::ControllerTouchpadDown {
                        touchpad,
                        finger,
                        x,
                        y,
                        ..
                    } => self.core.touch(
                        &mut out,
                        touchpad as usize,
                        finger,
                        x,
                        y,
                        TouchPhase::Down,
                        t,
                        now,
                    ),
                    Event::ControllerTouchpadMotion {
                        touchpad,
                        finger,
                        x,
                        y,
                        ..
                    } => self.core.touch(
                        &mut out,
                        touchpad as usize,
                        finger,
                        x,
                        y,
                        TouchPhase::Motion,
                        t,
                        now,
                    ),
                    Event::ControllerTouchpadUp {
                        touchpad,
                        finger,
                        x,
                        y,
                        ..
                    } => self.core.touch(
                        &mut out,
                        touchpad as usize,
                        finger,
                        x,
                        y,
                        TouchPhase::Up,
                        t,
                        now,
                    ),
                    _ => {}
                }
            }
            self.core.repeats(&mut out, t, now);
            out
        }
    }
}

// ------------------------------------------------------------------ no controller support

#[cfg(not(any(feature = "controller", feature = "controller-sdl2")))]
mod imp {
    use super::*;

    pub struct Controller;

    impl Controller {
        pub fn new(_t: &Tuning) -> Result<Self, String> {
            Err("play_killer was built without controller support".into())
        }
        pub fn status(&self) -> PadStatus {
            PadStatus::default()
        }
        pub fn set_gyro(&mut self, _on: bool) {}
        pub fn state(&self) -> PadState {
            PadState::default()
        }
        pub fn rumble(&mut self, _strong: u16, _weak: u16, _ms: u32) {}
        pub fn poll(&mut self, _t: &Tuning) -> Vec<PadSignal> {
            Vec::new()
        }
    }
}

pub use imp::Controller;

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn scroll_swipes_fire_while_dragging() {
        let t = Tuning::default(); // scroll mode, 25% distance
        let mut g = Gestures::default();
        let now = Instant::now();
        g.down(0, 0.5, 0.8, now);
        assert_eq!(g.motion(0, 0.5, 0.7, &t), None);
        assert_eq!(g.motion(0, 0.5, 0.5, &t), Some(PadInput::TouchSwipeUp));
        assert_eq!(g.motion(0, 0.5, 0.2, &t), Some(PadInput::TouchSwipeUp));
        assert_eq!(g.up(0, 0.5, 0.2, &t, now), None); // no tap after a swipe
    }

    #[test]
    fn flick_swipe_on_release() {
        let t = Tuning {
            touch_scroll: false,
            ..Tuning::default()
        };
        let mut g = Gestures::default();
        let now = Instant::now();
        g.down(0, 0.2, 0.5, now);
        assert_eq!(g.motion(0, 0.6, 0.5, &t), None);
        assert_eq!(g.up(0, 0.7, 0.5, &t, now), Some(PadInput::TouchSwipeRight));
    }

    #[test]
    fn taps_and_two_finger_taps() {
        let t = Tuning::default();
        let mut g = Gestures::default();
        let now = Instant::now();
        g.down(0, 0.3, 0.3, now);
        assert_eq!(g.up(0, 0.31, 0.3, &t, now), Some(PadInput::TouchTap));
        g.down(0, 0.3, 0.3, now);
        g.down(1, 0.6, 0.3, now);
        assert_eq!(g.up(1, 0.6, 0.3, &t, now), None);
        assert_eq!(
            g.up(0, 0.3, 0.3, &t, now),
            Some(PadInput::TouchTwoFingerTap)
        );
        // slow touch is not a tap
        g.down(0, 0.3, 0.3, now);
        assert_eq!(
            g.up(0, 0.3, 0.3, &t, now + Duration::from_millis(600)),
            None
        );
        // taps off
        let off = Tuning {
            touch_taps: false,
            ..Tuning::default()
        };
        g.down(0, 0.3, 0.3, now);
        assert_eq!(g.up(0, 0.3, 0.3, &off, now), None);
    }

    #[test]
    fn core_second_touchpad_and_axes() {
        let t = Tuning::default();
        let mut c = Core::default();
        let mut out = Vec::new();
        let now = Instant::now();
        // right trackpad (index 1) swipe → R-pad gesture
        c.touch(&mut out, 1, 0, 0.5, 0.9, TouchPhase::Down, &t, now);
        c.touch(&mut out, 1, 0, 0.5, 0.5, TouchPhase::Motion, &t, now);
        assert_eq!(out.pop().map(|s| s.input), Some(PadInput::Touch2SwipeUp));
        c.touch(&mut out, 1, 0, 0.5, 0.5, TouchPhase::Up, &t, now);
        // right trackpad click
        c.touch_click(&mut out, 1, true, &t, now);
        assert_eq!(out.pop().map(|s| s.input), Some(PadInput::Touch2Click));
        c.touch_click(&mut out, 1, false, &t, now);
        // left pad tap stays on pad 0
        c.touch(&mut out, 0, 0, 0.3, 0.3, TouchPhase::Down, &t, now);
        c.touch(&mut out, 0, 0, 0.3, 0.3, TouchPhase::Up, &t, now);
        assert_eq!(out.pop().map(|s| s.input), Some(PadInput::TouchTap));
        // stick past the deadzone presses once, then repeats after the delay
        c.axis(&mut out, 1, -30000, &t, now);
        assert_eq!(out.pop().map(|s| s.input), Some(PadInput::LeftStickUp));
        c.axis(&mut out, 1, -31000, &t, now);
        assert!(out.is_empty());
        c.repeats(&mut out, &t, now + Duration::from_millis(500));
        assert_eq!(
            out.pop(),
            Some(PadSignal {
                input: PadInput::LeftStickUp,
                repeat: true
            })
        );
        c.axis(&mut out, 1, 0, &t, now);
        assert!(c.held().is_empty());
        // trigger threshold
        c.axis(&mut out, 5, 20000, &t, now);
        assert_eq!(out.pop().map(|s| s.input), Some(PadInput::RightTrigger));
        // rear paddle marks paddles as present
        c.button(&mut out, PadInput::Paddle3, true, now);
        assert!(c.seen_paddles);
    }

    #[test]
    fn split_click_uses_finger_side() {
        let split = Tuning {
            touch_split: true,
            ..Tuning::default()
        };
        let mut g = Gestures::default();
        let now = Instant::now();
        g.down(0, 0.8, 0.5, now);
        assert_eq!(g.click(&split), PadInput::TouchClickRight);
        assert_eq!(g.up(0, 0.8, 0.5, &split, now), None); // a click is not also a tap
        g.down(0, 0.1, 0.5, now);
        assert_eq!(g.click(&split), PadInput::TouchClickLeft);
        assert_eq!(g.click(&Tuning::default()), PadInput::TouchClick);
    }
}
