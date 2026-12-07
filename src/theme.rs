//! Colour themes, shared with chat_killer and the Entropy desktop. The default, `entropy`, is
//! red on a warm near-black. Every theme shares the same near-black neutrals and swaps the
//! accent colours.
//!
//! Colours are 24-bit RGB. On terminals that don't announce 24-bit colour
//! (`COLORTERM=truecolor` or `24bit`), each theme uses hand-picked 256-colour values and the
//! neutrals their nearest 256-colour match. `PLAY_KILLER_COLORS=256` or `=truecolor` overrides
//! the detection.

use ratatui::style::Color;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub name: &'static str,
    /// Window background.
    pub bg: Color,
    /// Faintly raised areas: tiles, popups.
    pub surface: Color,
    /// Main text.
    pub fg: Color,
    /// Hints, labels, less important text.
    pub dim: Color,
    /// Emphasised text.
    pub white: Color,
    /// Faint lines and disabled text.
    pub line: Color,
    /// Main accent: markers, selections, the program badge.
    pub accent: Color,
    /// Bright accent: highlighted names, errors.
    pub bright: Color,
    /// Text on an `accent` fill.
    pub accent_fg: Color,
    /// Dark tint: top and status bars, section headers, the selected row.
    pub dark: Color,
    /// Medium tint: borders and separators.
    pub mid: Color,
    /// Background of the focused row / tile (the dark tint).
    pub select_bg: Color,
    /// Borders and dividers (the medium tint).
    pub border: Color,
    pub danger: Color,
    pub ok: Color,
}

/// Index of the nearest colour in the xterm 256-colour palette (16–255; the first 16 are left
/// out because terminals redefine them).
const fn nearest(hex: u32) -> u8 {
    let (r, g, b) = (
        (hex >> 16) as i32 & 255,
        (hex >> 8) as i32 & 255,
        hex as i32 & 255,
    );
    let mut best = 16u8;
    let mut best_d = i32::MAX;
    let mut i = 16;
    while i < 256 {
        let (cr, cg, cb) = xterm(i as u8);
        let d = (r - cr) * (r - cr) + (g - cg) * (g - cg) + (b - cb) * (b - cb);
        if d < best_d {
            best_d = d;
            best = i as u8;
        }
        i += 1;
    }
    best
}

/// RGB of an xterm palette entry from 16 to 255.
pub const fn xterm(i: u8) -> (i32, i32, i32) {
    if i >= 232 {
        let v = 8 + (i as i32 - 232) * 10;
        return (v, v, v);
    }
    let n = i as i32 - 16;
    const fn c(v: i32) -> i32 {
        if v == 0 {
            0
        } else {
            55 + v * 40
        }
    }
    (c(n / 36), c((n / 6) % 6), c(n % 6))
}

const fn rgb(hex: u32) -> Color {
    Color::Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const fn idx(hex: u32) -> Color {
    Color::Indexed(nearest(hex))
}

// Neutrals every theme shares (chat_killer's values).
const BG: u32 = 0x0b0a0a;
const SURFACE: u32 = 0x141213;
const FG: u32 = 0xd8d0d0;
const DIM: u32 = 0x7a7072;
const WHITE: u32 = 0xece6e6;
const LINE: u32 = 0x3d3638;
const OK: u32 = 0x7fa36b;

macro_rules! themes {
    ($($name:literal: $a:literal $b:literal $d:literal $m:literal $o:literal
       | $ia:literal $ib:literal $id:literal $im:literal $io:literal;)*) => {
        const TRUE: &[Theme] = &[$(Theme {
            name: $name,
            bg: rgb(BG), surface: rgb(SURFACE), fg: rgb(FG), dim: rgb(DIM), white: rgb(WHITE),
            line: rgb(LINE), accent: rgb($a), bright: rgb($b), accent_fg: rgb($o), dark: rgb($d),
            mid: rgb($m), select_bg: rgb($d), border: rgb($m), danger: rgb($b), ok: rgb(OK),
        }),*];
        const FALLBACK: &[Theme] = &[$(Theme {
            name: $name,
            bg: idx(BG), surface: idx(SURFACE), fg: idx(FG), dim: idx(DIM), white: idx(WHITE),
            line: idx(LINE), accent: Color::Indexed($ia), bright: Color::Indexed($ib),
            accent_fg: Color::Indexed($io), dark: Color::Indexed($id), mid: Color::Indexed($im),
            select_bg: Color::Indexed($id), border: Color::Indexed($im),
            danger: Color::Indexed($ib), ok: idx(OK),
        }),*];
    };
}

// 24-bit colours, then the hand-picked 256-colour ones (nearest-match would turn the dark
// tints grey). Same values as chat_killer.
//          accent   bright   dark     mid      on accent  | 256 colours
themes! {
    "entropy":  0xd41f2f 0xff3d4f 0x3b0a10 0x8a1420 0xffffff | 160 196 52 88 231;
    "emerald":  0x3f9e4a 0x7fd88a 0x0e2a12 0x24642c 0xffffff | 34 46 22 28 231;
    "cobalt":   0x2f6fd4 0x6fa3ff 0x0a1a3b 0x1f468a 0xffffff | 33 39 17 25 231;
    "amber":    0xe0a43a 0xf2c063 0x3b2608 0x8a5a14 0x0b0a0a | 208 214 94 130 232;
    "amethyst": 0x9a4fd4 0xc48aff 0x260a3b 0x5a248a 0xffffff | 135 171 53 91 231;
    "mono":     0xb5abac 0xece6e6 0x1e1b1c 0x3d3638 0x0b0a0a | 250 255 236 240 232;
}

static TRUECOLOR: AtomicBool = AtomicBool::new(true);

/// Decide between 24-bit and 256 colours from the environment. Called once at start.
pub fn detect() {
    let forced = std::env::var("PLAY_KILLER_COLORS").unwrap_or_default();
    let colorterm = std::env::var("COLORTERM").unwrap_or_default();
    TRUECOLOR.store(truecolor(&forced, &colorterm), Ordering::Relaxed);
}

fn truecolor(forced: &str, colorterm: &str) -> bool {
    match forced.trim().to_ascii_lowercase().as_str() {
        "256" => false,
        "truecolor" | "24bit" | "24-bit" => true,
        _ => matches!(colorterm.trim(), "truecolor" | "24bit"),
    }
}

/// Every theme, in the colour depth this terminal supports.
pub fn all() -> &'static [Theme] {
    if TRUECOLOR.load(Ordering::Relaxed) {
        TRUE
    } else {
        FALLBACK
    }
}

/// The Options button is always Entropy red, whatever theme is active.
pub fn options_red() -> Color {
    all()[0].accent
}

/// Old theme names from play_killer 0.5 and earlier.
fn canonical(name: &str) -> &str {
    let name = name.trim();
    match name.to_ascii_lowercase().as_str() {
        "crimson" => "entropy",
        "ocean" => "cobalt",
        _ => name,
    }
}

pub fn index_of(name: &str) -> usize {
    let name = canonical(name);
    all()
        .iter()
        .position(|t| t.name.eq_ignore_ascii_case(name))
        .unwrap_or(0)
}

pub fn by_name(name: &str) -> Theme {
    all()[index_of(name)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_old_names() {
        assert_eq!(TRUE.len(), FALLBACK.len());
        assert_eq!(by_name("Cobalt").name, "cobalt");
        assert_eq!(by_name("Crimson").name, "entropy");
        assert_eq!(by_name("Ocean").name, "cobalt");
        assert_eq!(by_name("nope").name, "entropy");
    }

    #[test]
    fn fallback_picks_the_nearest_256_colour() {
        assert_eq!(nearest(0x000000), 16);
        assert_eq!(nearest(0xffffff), 231);
        let (r, g, b) = xterm(nearest(0xd41f2f));
        assert!(r > 150 && g < 60 && b < 80, "{r},{g},{b}");
    }

    #[test]
    fn truecolor_detection() {
        assert!(truecolor("", "truecolor"));
        assert!(!truecolor("", ""));
        assert!(!truecolor("256", "truecolor"));
        assert!(truecolor("truecolor", ""));
    }
}
