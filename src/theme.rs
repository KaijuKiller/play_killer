//! Simple colour themes. "Crimson" (red & black) is the default.

use ratatui::style::Color;

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub name: &'static str,
    /// Main background.
    pub bg: Color,
    /// Slightly raised panels / tiles.
    pub surface: Color,
    pub fg: Color,
    pub dim: Color,
    pub accent: Color,
    pub accent_fg: Color,
    /// Background of the focused tile / row.
    pub select_bg: Color,
    pub border: Color,
    pub danger: Color,
    pub ok: Color,
}

/// The options button is always red, whatever theme is active.
pub const OPTIONS_RED: Color = Color::Rgb(206, 17, 38);

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb(r, g, b)
}

pub const THEMES: &[Theme] = &[
    Theme {
        name: "Crimson",
        bg: rgb(8, 8, 8),
        surface: rgb(22, 10, 12),
        fg: rgb(236, 236, 236),
        dim: rgb(135, 125, 125),
        accent: rgb(220, 20, 60),
        accent_fg: rgb(255, 255, 255),
        select_bg: rgb(70, 6, 18),
        border: rgb(105, 28, 40),
        danger: rgb(255, 90, 90),
        ok: rgb(110, 210, 120),
    },
    Theme {
        name: "Ocean",
        bg: rgb(6, 12, 20),
        surface: rgb(12, 24, 38),
        fg: rgb(225, 236, 245),
        dim: rgb(110, 135, 160),
        accent: rgb(30, 150, 240),
        accent_fg: rgb(255, 255, 255),
        select_bg: rgb(12, 52, 90),
        border: rgb(35, 70, 105),
        danger: rgb(255, 100, 100),
        ok: rgb(110, 210, 160),
    },
    Theme {
        name: "Emerald",
        bg: rgb(6, 14, 9),
        surface: rgb(12, 28, 18),
        fg: rgb(225, 242, 230),
        dim: rgb(115, 150, 125),
        accent: rgb(40, 200, 110),
        accent_fg: rgb(0, 20, 8),
        select_bg: rgb(14, 66, 36),
        border: rgb(35, 90, 55),
        danger: rgb(255, 100, 100),
        ok: rgb(140, 230, 160),
    },
    Theme {
        name: "Amethyst",
        bg: rgb(12, 8, 18),
        surface: rgb(26, 16, 38),
        fg: rgb(238, 230, 248),
        dim: rgb(145, 125, 170),
        accent: rgb(170, 90, 240),
        accent_fg: rgb(255, 255, 255),
        select_bg: rgb(55, 25, 90),
        border: rgb(80, 50, 115),
        danger: rgb(255, 100, 120),
        ok: rgb(120, 220, 160),
    },
    Theme {
        name: "Amber",
        bg: rgb(14, 10, 4),
        surface: rgb(30, 22, 8),
        fg: rgb(250, 238, 215),
        dim: rgb(165, 140, 100),
        accent: rgb(255, 170, 30),
        accent_fg: rgb(20, 12, 0),
        select_bg: rgb(80, 52, 8),
        border: rgb(115, 82, 25),
        danger: rgb(255, 95, 80),
        ok: rgb(150, 220, 110),
    },
    Theme {
        name: "Mono",
        bg: rgb(0, 0, 0),
        surface: rgb(20, 20, 20),
        fg: rgb(230, 230, 230),
        dim: rgb(130, 130, 130),
        accent: rgb(255, 255, 255),
        accent_fg: rgb(0, 0, 0),
        select_bg: rgb(60, 60, 60),
        border: rgb(90, 90, 90),
        danger: rgb(255, 110, 110),
        ok: rgb(170, 230, 170),
    },
];

pub fn by_name(name: &str) -> Theme {
    THEMES
        .iter()
        .find(|t| t.name.eq_ignore_ascii_case(name))
        .copied()
        .unwrap_or(THEMES[0])
}

pub fn index_of(name: &str) -> usize {
    THEMES
        .iter()
        .position(|t| t.name.eq_ignore_ascii_case(name))
        .unwrap_or(0)
}
