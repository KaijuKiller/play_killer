//! Virtual devices (Linux uinput): an Xbox 360-style gamepad, a keyboard and a mouse.
//!
//! `encode_*` turn the difference between two `Frame`s into raw input events; they are pure
//! and unit-tested. The `Virtual*` types write those events to /dev/uinput.

use crate::mapper::{key_code, Frame, MouseBtn, PadBtn, KEYS};

pub const EV_KEY: u16 = 0x01;
pub const EV_REL: u16 = 0x02;
pub const EV_ABS: u16 = 0x03;
pub const REL_X: u16 = 0x00;
pub const REL_Y: u16 = 0x01;
pub const REL_WHEEL: u16 = 0x08;
pub const ABS_X: u16 = 0x00;
pub const ABS_Y: u16 = 0x01;
pub const ABS_Z: u16 = 0x02;
pub const ABS_RX: u16 = 0x03;
pub const ABS_RY: u16 = 0x04;
pub const ABS_RZ: u16 = 0x05;
pub const ABS_HAT0X: u16 = 0x10;
pub const ABS_HAT0Y: u16 = 0x11;

/// (type, code, value)
pub type Ev = (u16, u16, i32);

/// xpad button codes (BTN_A=SOUTH, BTN_B=EAST, BTN_X=NORTH, BTN_Y=WEST like the kernel driver).
pub fn pad_code(b: PadBtn) -> Option<u16> {
    Some(match b {
        PadBtn::A => 0x130,
        PadBtn::B => 0x131,
        PadBtn::X => 0x133,
        PadBtn::Y => 0x134,
        PadBtn::LB => 0x136,
        PadBtn::RB => 0x137,
        PadBtn::Back => 0x13a,
        PadBtn::Start => 0x13b,
        PadBtn::Guide => 0x13c,
        PadBtn::LS => 0x13d,
        PadBtn::RS => 0x13e,
        PadBtn::DUp | PadBtn::DDown | PadBtn::DLeft | PadBtn::DRight => return None,
    })
}

fn hat(f: &Frame) -> (i32, i32) {
    let x = f.pad.contains(&PadBtn::DRight) as i32 - f.pad.contains(&PadBtn::DLeft) as i32;
    let y = f.pad.contains(&PadBtn::DDown) as i32 - f.pad.contains(&PadBtn::DUp) as i32;
    (x, y)
}

/// Gamepad events for prev → next. `force` re-sends every value (first frame).
pub fn encode_pad(prev: &Frame, next: &Frame, force: bool) -> Vec<Ev> {
    let mut v = Vec::new();
    for b in PadBtn::ALL {
        if let Some(code) = pad_code(b) {
            let (was, is) = (prev.pad.contains(&b), next.pad.contains(&b));
            if was != is || force {
                v.push((EV_KEY, code, is as i32));
            }
        }
    }
    let axes = [
        (ABS_X, prev.sticks[0].0 as i32, next.sticks[0].0 as i32),
        (ABS_Y, prev.sticks[0].1 as i32, next.sticks[0].1 as i32),
        (ABS_RX, prev.sticks[1].0 as i32, next.sticks[1].0 as i32),
        (ABS_RY, prev.sticks[1].1 as i32, next.sticks[1].1 as i32),
        (ABS_Z, prev.triggers[0] as i32, next.triggers[0] as i32),
        (ABS_RZ, prev.triggers[1] as i32, next.triggers[1] as i32),
        (ABS_HAT0X, hat(prev).0, hat(next).0),
        (ABS_HAT0Y, hat(prev).1, hat(next).1),
    ];
    for (code, a, b) in axes {
        if a != b || force {
            v.push((EV_ABS, code, b));
        }
    }
    v
}

pub fn encode_keyboard(prev: &Frame, next: &Frame) -> Vec<Ev> {
    let mut v = Vec::new();
    for k in prev.keys.difference(&next.keys) {
        if let Some(c) = key_code(k) {
            v.push((EV_KEY, c, 0));
        }
    }
    for k in next.keys.difference(&prev.keys) {
        if let Some(c) = key_code(k) {
            v.push((EV_KEY, c, 1));
        }
    }
    v
}

pub fn encode_mouse(prev: &Frame, next: &Frame) -> Vec<Ev> {
    let mut v = Vec::new();
    for m in MouseBtn::ALL {
        let (was, is) = (prev.mouse.contains(&m), next.mouse.contains(&m));
        if was != is {
            v.push((EV_KEY, m.code(), is as i32));
        }
    }
    if next.rel.0 != 0 {
        v.push((EV_REL, REL_X, next.rel.0));
    }
    if next.rel.1 != 0 {
        v.push((EV_REL, REL_Y, next.rel.1));
    }
    if next.wheel != 0 {
        v.push((EV_REL, REL_WHEEL, next.wheel));
    }
    v
}

/// A rumble request coming back from the game through the virtual pad.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Rumble {
    Play { strong: u16, weak: u16, ms: u32 },
    Stop,
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use evdev::uinput::VirtualDevice;
    use evdev::{
        AbsInfo, AbsoluteAxisCode, AttributeSet, BusType, EventSummary, FFEffectCode, FFEffectKind,
        InputEvent, InputId, KeyCode, RelativeAxisCode, UInputCode, UinputAbsSetup,
    };
    use std::collections::HashMap;
    use std::io;
    use std::os::fd::AsRawFd;

    fn emit(dev: &mut VirtualDevice, evs: &[Ev]) -> io::Result<()> {
        if evs.is_empty() {
            return Ok(());
        }
        let events: Vec<InputEvent> = evs
            .iter()
            .map(|(t, c, v)| InputEvent::new(*t, *c, *v))
            .collect();
        dev.emit(&events)
    }

    fn nonblocking(dev: &VirtualDevice) {
        let fd = dev.as_raw_fd();
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFL);
            libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
    }

    pub struct VirtualPad {
        dev: VirtualDevice,
        effects: HashMap<i16, (u16, u16, u32)>,
        last: Frame,
        fresh: bool,
    }

    impl VirtualPad {
        /// Creates a virtual Xbox 360 controller with the given USB ids.
        pub fn new(vendor: u16, product: u16) -> io::Result<Self> {
            let mut keys = AttributeSet::<KeyCode>::new();
            for b in PadBtn::ALL {
                if let Some(c) = pad_code(b) {
                    keys.insert(KeyCode::new(c));
                }
            }
            let stick = AbsInfo::new(0, -32768, 32767, 16, 128, 0);
            let trig = AbsInfo::new(0, 0, 255, 0, 0, 0);
            let hat = AbsInfo::new(0, -1, 1, 0, 0, 0);
            let mut ff = AttributeSet::<FFEffectCode>::new();
            ff.insert(FFEffectCode::FF_RUMBLE);
            let mut b = VirtualDevice::builder()?
                .name("Microsoft X-Box 360 pad (play_killer)")
                .input_id(InputId::new(BusType::BUS_USB, vendor, product, 0x0114))
                .with_keys(&keys)?;
            for (code, info) in [
                (ABS_X, stick),
                (ABS_Y, stick),
                (ABS_RX, stick),
                (ABS_RY, stick),
                (ABS_Z, trig),
                (ABS_RZ, trig),
                (ABS_HAT0X, hat),
                (ABS_HAT0Y, hat),
            ] {
                b = b.with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode(code), info))?;
            }
            let dev = b.with_ff(&ff)?.with_ff_effects_max(16).build()?;
            nonblocking(&dev);
            Ok(VirtualPad {
                dev,
                effects: HashMap::new(),
                last: Frame::default(),
                fresh: true,
            })
        }

        pub fn apply(&mut self, f: &Frame) -> io::Result<()> {
            let evs = encode_pad(&self.last, f, self.fresh);
            self.fresh = false;
            emit(&mut self.dev, &evs)?;
            self.last = f.clone();
            Ok(())
        }

        /// Handle force-feedback traffic from the game; returns rumble commands for the real pad.
        pub fn poll_rumble(&mut self) -> Vec<Rumble> {
            let mut out = Vec::new();
            let events: Vec<InputEvent> = match self.dev.fetch_events() {
                Ok(it) => it.collect(),
                Err(_) => return out,
            };
            for ev in events {
                match ev.destructure() {
                    EventSummary::UInput(ev, UInputCode::UI_FF_UPLOAD, ..) => {
                        if let Ok(mut up) = self.dev.process_ff_upload(ev) {
                            let e = up.effect();
                            if let FFEffectKind::Rumble {
                                strong_magnitude,
                                weak_magnitude,
                            } = e.kind
                            {
                                let ms = if e.replay.length == 0 {
                                    5000
                                } else {
                                    e.replay.length as u32
                                };
                                self.effects
                                    .insert(up.effect_id(), (strong_magnitude, weak_magnitude, ms));
                            }
                            up.set_retval(0);
                        }
                    }
                    EventSummary::UInput(ev, UInputCode::UI_FF_ERASE, ..) => {
                        if let Ok(mut er) = self.dev.process_ff_erase(ev) {
                            self.effects.remove(&(er.effect_id() as i16));
                            er.set_retval(0);
                        }
                    }
                    EventSummary::ForceFeedback(_, code, value) => {
                        let id = code.0 as i16;
                        match (value, self.effects.get(&id)) {
                            (v, Some((s, w, ms))) if v > 0 => out.push(Rumble::Play {
                                strong: *s,
                                weak: *w,
                                ms: *ms,
                            }),
                            _ => out.push(Rumble::Stop),
                        }
                    }
                    _ => {}
                }
            }
            out
        }
    }

    pub struct VirtualKeyboard {
        dev: VirtualDevice,
        last: Frame,
    }

    impl VirtualKeyboard {
        pub fn new() -> io::Result<Self> {
            let mut keys = AttributeSet::<KeyCode>::new();
            for (_, c) in KEYS {
                keys.insert(KeyCode::new(*c));
            }
            let dev = VirtualDevice::builder()?
                .name("play_killer virtual keyboard")
                .input_id(InputId::new(BusType::BUS_VIRTUAL, 0x1209, 0x504b, 1))
                .with_keys(&keys)?
                .build()?;
            Ok(VirtualKeyboard {
                dev,
                last: Frame::default(),
            })
        }

        pub fn apply(&mut self, f: &Frame) -> io::Result<()> {
            let evs = encode_keyboard(&self.last, f);
            emit(&mut self.dev, &evs)?;
            self.last.keys = f.keys.clone();
            Ok(())
        }
    }

    pub struct VirtualMouse {
        dev: VirtualDevice,
        last: Frame,
    }

    impl VirtualMouse {
        pub fn new() -> io::Result<Self> {
            let mut keys = AttributeSet::<KeyCode>::new();
            for m in MouseBtn::ALL {
                keys.insert(KeyCode::new(m.code()));
            }
            let mut rel = AttributeSet::<RelativeAxisCode>::new();
            for c in [REL_X, REL_Y, REL_WHEEL] {
                rel.insert(RelativeAxisCode(c));
            }
            let dev = VirtualDevice::builder()?
                .name("play_killer virtual mouse")
                .input_id(InputId::new(BusType::BUS_VIRTUAL, 0x1209, 0x504c, 1))
                .with_keys(&keys)?
                .with_relative_axes(&rel)?
                .build()?;
            Ok(VirtualMouse {
                dev,
                last: Frame::default(),
            })
        }

        pub fn apply(&mut self, f: &Frame) -> io::Result<()> {
            let evs = encode_mouse(&self.last, f);
            emit(&mut self.dev, &evs)?;
            self.last.mouse = f.mouse.clone();
            Ok(())
        }
    }

    /// Clear any keys/buttons still held (used when shutting down).
    pub fn release_all(
        pad: Option<&mut VirtualPad>,
        kb: &mut VirtualKeyboard,
        mouse: &mut VirtualMouse,
    ) {
        let idle = Frame::default();
        if let Some(p) = pad {
            let _ = p.apply(&idle);
        }
        let _ = kb.apply(&idle);
        let _ = mouse.apply(&idle);
    }
}

#[cfg(target_os = "linux")]
pub use linux::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pad_diff_encoding() {
        let a = Frame::default();
        let mut b = Frame::default();
        b.pad.insert(PadBtn::A);
        b.pad.insert(PadBtn::DUp);
        b.sticks[1] = (100, -200);
        b.triggers[0] = 255;
        let ev = encode_pad(&a, &b, false);
        assert!(ev.contains(&(EV_KEY, 0x130, 1)));
        assert!(ev.contains(&(EV_ABS, ABS_HAT0Y, -1)));
        assert!(ev.contains(&(EV_ABS, ABS_RX, 100)) && ev.contains(&(EV_ABS, ABS_RY, -200)));
        assert!(ev.contains(&(EV_ABS, ABS_Z, 255)));
        assert_eq!(ev.len(), 5);
        assert!(encode_pad(&b, &b, false).is_empty());
        assert_eq!(encode_pad(&b, &b, true).len(), 11 + 8);
        let back = encode_pad(&b, &a, false);
        assert!(back.contains(&(EV_KEY, 0x130, 0)) && back.contains(&(EV_ABS, ABS_HAT0Y, 0)));
    }

    #[test]
    fn keyboard_and_mouse_encoding() {
        let a = Frame::default();
        let mut b = Frame::default();
        b.keys.insert("W".into());
        b.keys.insert("LeftShift".into());
        b.mouse.insert(MouseBtn::Right);
        b.rel = (5, -3);
        b.wheel = 1;
        let k = encode_keyboard(&a, &b);
        assert!(k.contains(&(EV_KEY, 17, 1)) && k.contains(&(EV_KEY, 42, 1)));
        let m = encode_mouse(&a, &b);
        assert_eq!(
            m,
            vec![
                (EV_KEY, 0x111, 1),
                (EV_REL, REL_X, 5),
                (EV_REL, REL_Y, -3),
                (EV_REL, REL_WHEEL, 1)
            ]
        );
        assert_eq!(
            encode_keyboard(&b, &a),
            vec![(EV_KEY, 42, 0), (EV_KEY, 17, 0)]
        );
    }
}
