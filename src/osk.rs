//! The on-screen keyboard for typing with a controller. It appears under a text box as soon
//! as a controller button is pressed while the box is open, and goes away on a keyboard key.
//!
//! D-pad / left stick move, A types the key, B deletes (or cancels when the box is empty),
//! X types a space, Y switches case, Start accepts.

use crate::app::{Action, App, Modal};
use crate::controls::PadInput;

/// The character keys, normal and shifted (four rows of twelve).
pub const ROWS: [&str; 4] = [
    "1234567890-=",
    "qwertyuiop[]",
    "asdfghjkl;'/",
    "zxcvbnm,._:~",
];
pub const SHIFTED: [&str; 4] = [
    "!@#$%^&*()_+",
    "QWERTYUIOP{}",
    "ASDFGHJKL:\"\\",
    "ZXCVBNM<>?|`",
];
pub const COLS: usize = 12;

/// The bottom row's wide keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Special {
    Shift,
    Space,
    Delete,
    Clear,
    Done,
}

impl Special {
    pub const ALL: [Special; 5] = [
        Special::Shift,
        Special::Space,
        Special::Delete,
        Special::Clear,
        Special::Done,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Special::Shift => "⇧ Shift (Y)",
            Special::Space => "Space (X)",
            Special::Delete => "⌫ (B)",
            Special::Clear => "Clear",
            Special::Done => "Done (Start)",
        }
    }
}

/// Where the highlight is, and whether shift is on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Osk {
    /// 0–3: character rows; 4: the wide keys.
    pub row: usize,
    pub col: usize,
    pub shift: bool,
}

impl Osk {
    /// The character key at a position.
    pub fn key(&self, row: usize, col: usize) -> Option<char> {
        let rows = if self.shift { SHIFTED } else { ROWS };
        rows.get(row)?.chars().nth(col)
    }

    fn mov(&mut self, dr: i32, dc: i32) {
        let width = |r: usize| if r == 4 { Special::ALL.len() } else { COLS };
        if dr != 0 {
            let to = (self.row as i32 + dr).rem_euclid(5) as usize;
            // Keep roughly the same place across the narrower bottom row.
            self.col = match (self.row == 4, to == 4) {
                (false, true) => self.col * Special::ALL.len() / COLS,
                (true, false) => self.col * COLS / Special::ALL.len() + 1,
                _ => self.col,
            }
            .min(width(to) - 1);
            self.row = to;
        }
        if dc != 0 {
            let w = width(self.row) as i32;
            self.col = (self.col as i32 + dc).rem_euclid(w) as usize;
        }
    }
}

enum Press {
    Type(char),
    Delete,
    Clear,
    Done,
    Cancel,
}

impl App {
    /// Handles a controller input while a text box is open. Returns false when the input
    /// isn't the keyboard's (it then works as usual).
    pub fn osk_pad(&mut self, input: PadInput, repeat: bool) -> bool {
        let Some(Modal::TextEdit { value, .. }) = &self.modal else {
            return false;
        };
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
                | PadInput::B
        );
        if repeat && !moves {
            // Held buttons don't type the same key again (moving and deleting do repeat).
            return self.osk.is_some();
        }
        let empty = value.is_empty();
        let osk = self.osk.get_or_insert_with(|| Osk {
            row: 1,
            ..Default::default()
        });
        let press = match input {
            PadInput::DPadUp | PadInput::LeftStickUp => {
                osk.mov(-1, 0);
                None
            }
            PadInput::DPadDown | PadInput::LeftStickDown => {
                osk.mov(1, 0);
                None
            }
            PadInput::DPadLeft | PadInput::LeftStickLeft => {
                osk.mov(0, -1);
                None
            }
            PadInput::DPadRight | PadInput::LeftStickRight => {
                osk.mov(0, 1);
                None
            }
            PadInput::A => match osk.row {
                4 => match Special::ALL[osk.col] {
                    Special::Shift => {
                        osk.shift = !osk.shift;
                        None
                    }
                    Special::Space => Some(Press::Type(' ')),
                    Special::Delete => Some(Press::Delete),
                    Special::Clear => Some(Press::Clear),
                    Special::Done => Some(Press::Done),
                },
                r => osk.key(r, osk.col).map(Press::Type),
            },
            PadInput::B if empty => Some(Press::Cancel),
            PadInput::B => Some(Press::Delete),
            PadInput::X => Some(Press::Type(' ')),
            PadInput::Y => {
                osk.shift = !osk.shift;
                None
            }
            PadInput::Start => Some(Press::Done),
            _ => return false,
        };
        match press {
            Some(Press::Type(c)) => self.osk_edit(|v| v.push(c)),
            Some(Press::Delete) => self.osk_edit(|v| {
                v.pop();
            }),
            Some(Press::Clear) => self.osk_edit(String::clear),
            Some(Press::Done) => {
                self.osk = None;
                self.dispatch(Action::Select);
            }
            Some(Press::Cancel) => {
                self.osk = None;
                self.dispatch(Action::Back);
            }
            None => {}
        }
        true
    }

    fn osk_edit(&mut self, f: impl FnOnce(&mut String)) {
        if let Some(Modal::TextEdit { value, .. }) = &mut self.modal {
            f(value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_and_moves() {
        for (a, b) in ROWS.iter().zip(SHIFTED) {
            assert_eq!(a.chars().count(), COLS);
            assert_eq!(b.chars().count(), COLS);
        }
        let mut o = Osk::default();
        assert_eq!(o.key(0, 0), Some('1'));
        o.mov(0, -1);
        assert_eq!(o.col, COLS - 1, "wraps around");
        o.mov(-1, 0);
        assert_eq!(
            (o.row, o.col),
            (4, 4),
            "up from the top goes to the bottom row"
        );
        o.mov(1, 0);
        assert_eq!(o.row, 0);
        o.shift = true;
        assert_eq!(o.key(1, 0), Some('Q'));
    }
}
