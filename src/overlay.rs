//! The in-game menu's drawing side: a helper that runs inside Gamescope, between Gamescope and
//! the game (`gamescope … -- play_killer --overlay <socket> -- <game command>`).
//!
//! It starts the game, opens a transparent window that Gamescope shows above it (the
//! `GAMESCOPE_EXTERNAL_OVERLAY` window property, which Steam's overlay and MangoHud's mangoapp
//! also use), and draws whatever play_killer sends over the socket: the menu, or a short
//! message such as the new volume. It exits with the game's exit code. Drawing problems never
//! affect the game: the helper then only waits for it.

use serde::{Deserialize, Serialize};

/// What the overlay shows. Sent by play_killer as one JSON object per line.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub menu: Option<MenuView>,
    /// A short message at the top of the screen, shown for a couple of seconds.
    pub osd: Option<String>,
    pub colors: Colors,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MenuView {
    pub title: String,
    pub rows: Vec<MenuRow>,
    pub hint: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MenuRow {
    pub label: String,
    pub value: String,
    pub selected: bool,
    /// Drawn in the warning colour (closing the game).
    pub danger: bool,
}

/// 0xRRGGBB colours from the theme.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Colors {
    pub bg: u32,
    pub fg: u32,
    pub dim: u32,
    pub accent: u32,
    pub select: u32,
    pub danger: u32,
}

impl Default for Colors {
    fn default() -> Self {
        Colors {
            bg: 0x101014,
            fg: 0xe8e8e8,
            dim: 0x8a8a8a,
            accent: 0xe0313a,
            select: 0x3a1418,
            danger: 0xff5b5b,
        }
    }
}

impl Colors {
    pub fn from_theme(t: &crate::theme::Theme) -> Colors {
        use ratatui::style::Color;
        let d = Colors::default();
        let rgb = |c: Color, fallback: u32| match c {
            Color::Rgb(r, g, b) => (r as u32) << 16 | (g as u32) << 8 | b as u32,
            _ => fallback,
        };
        Colors {
            bg: rgb(t.surface, d.bg),
            fg: rgb(t.fg, d.fg),
            dim: rgb(t.dim, d.dim),
            accent: rgb(t.accent, d.accent),
            select: rgb(t.select_bg, d.select),
            danger: rgb(t.danger, d.danger),
        }
    }
}

/// Where a game's overlay helper connects to play_killer.
pub fn socket_path(game_id: &str) -> std::path::PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|d| !d.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let id: String = game_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(40)
        .collect();
    dir.join(format!(
        "play_killer-overlay-{}-{}.sock",
        std::process::id(),
        id
    ))
}

/// `play_killer --overlay <socket> -- <program> [args…]`
pub fn run(args: &[String]) -> i32 {
    let Some(sock) = args.first() else {
        eprintln!("usage: play_killer --overlay <socket> -- <program> [args…]");
        return 2;
    };
    let cmd: Vec<&String> = args[1..]
        .iter()
        .skip_while(|a| *a != "--")
        .skip(1)
        .collect();
    let Some((prog, rest)) = cmd.split_first() else {
        eprintln!("play_killer overlay: no program to start");
        return 2;
    };
    let mut child = match std::process::Command::new(prog).args(rest).spawn() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("play_killer overlay: couldn't start {prog}: {e}");
            return 127;
        }
    };
    imp::serve(sock, &mut child)
}

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use anyhow::{anyhow, Context, Result};
    use std::io::BufRead;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};
    use x11rb::connection::{Connection, RequestConnection};
    use x11rb::protocol::xproto::*;
    use x11rb::rust_connection::RustConnection;
    use x11rb::wrapper::ConnectionExt as _;

    pub fn serve(sock: &str, child: &mut std::process::Child) -> i32 {
        let (tx, rx) = mpsc::channel::<View>();
        let path = sock.to_string();
        std::thread::spawn(move || {
            // play_killer is listening already; retry briefly in case it isn't yet.
            let mut stream = None;
            for _ in 0..50 {
                if let Ok(s) = std::os::unix::net::UnixStream::connect(&path) {
                    stream = Some(s);
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            let Some(s) = stream else { return };
            for line in std::io::BufReader::new(s).lines() {
                let Ok(line) = line else { break };
                if let Ok(v) = serde_json::from_str::<View>(&line) {
                    if tx.send(v).is_err() {
                        break;
                    }
                }
            }
        });
        let mut screen = match Screen::open() {
            Ok(s) => Some(s),
            Err(e) => {
                eprintln!("play_killer overlay: no in-game menu: {e:#}");
                None
            }
        };
        let mut view = View::default();
        let mut osd_until: Option<Instant> = None;
        loop {
            match child.try_wait() {
                Ok(Some(st)) => return st.code().unwrap_or(1),
                Ok(None) => {}
                Err(_) => return 1,
            }
            let mut changed = false;
            while let Ok(v) = rx.try_recv() {
                if v.osd.is_some() {
                    osd_until = Some(Instant::now() + Duration::from_millis(1800));
                }
                view = v;
                changed = true;
            }
            if osd_until.is_some_and(|t| Instant::now() > t) {
                osd_until = None;
                view.osd = None;
                changed = true;
            }
            if changed {
                if let Some(s) = screen.as_mut() {
                    if let Err(e) = s.show(&view) {
                        eprintln!("play_killer overlay: drawing stopped: {e:#}");
                        screen = None;
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    /// A font file: fontconfig's sans-serif, else a few usual places.
    fn find_font() -> Option<Vec<u8>> {
        let mut paths: Vec<String> = Vec::new();
        for pattern in ["sans-serif:style=Bold", "sans-serif"] {
            if let Ok(o) = std::process::Command::new("fc-match")
                .args(["-f", "%{file}", pattern])
                .output()
            {
                paths.push(String::from_utf8_lossy(&o.stdout).into_owned());
            }
        }
        paths.extend(
            [
                "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
                "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans-Bold.ttf",
                "/usr/share/fonts/noto/NotoSans-Bold.ttf",
                "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
                "/usr/share/fonts/google-noto/NotoSans-Bold.ttf",
            ]
            .map(String::from),
        );
        paths
            .into_iter()
            .filter(|p| p.ends_with(".ttf") || p.ends_with(".otf"))
            .find_map(|p| std::fs::read(p).ok())
    }

    struct Screen {
        conn: RustConnection,
        win: Window,
        gc: Gcontext,
        w: u16,
        h: u16,
        mapped: bool,
        font: fontdue::Font,
        /// Areas drawn last time, cleared before the next drawing.
        drawn: Vec<(i16, i16, u16, u16)>,
        max_bytes: usize,
    }

    impl Screen {
        fn open() -> Result<Screen> {
            let font = fontdue::Font::from_bytes(
                find_font()
                    .ok_or_else(|| anyhow!("no font found (install fonts-dejavu or noto)"))?,
                fontdue::FontSettings::default(),
            )
            .map_err(|e| anyhow!("font: {e}"))?;
            let (conn, n) = x11rb::connect(None).context("connecting to Gamescope's display")?;
            let root = conn.setup().roots[n].clone();
            let visual = root
                .allowed_depths
                .iter()
                .filter(|d| d.depth == 32)
                .flat_map(|d| d.visuals.iter())
                .find(|v| v.class == VisualClass::TRUE_COLOR)
                .map(|v| v.visual_id)
                .ok_or_else(|| anyhow!("the display has no transparent (32-bit) windows"))?;
            let (w, h) = (root.width_in_pixels, root.height_in_pixels);
            let cmap = conn.generate_id()?;
            conn.create_colormap(ColormapAlloc::NONE, cmap, root.root, visual)?;
            let win = conn.generate_id()?;
            conn.create_window(
                32,
                win,
                root.root,
                0,
                0,
                w,
                h,
                0,
                WindowClass::INPUT_OUTPUT,
                visual,
                &CreateWindowAux::new()
                    .background_pixel(0)
                    .border_pixel(0)
                    .colormap(cmap),
            )?;
            let atom = |name: &str| -> Result<Atom> {
                Ok(conn.intern_atom(false, name.as_bytes())?.reply()?.atom)
            };
            conn.change_property32(
                PropMode::REPLACE,
                win,
                atom("GAMESCOPE_EXTERNAL_OVERLAY")?,
                AtomEnum::CARDINAL,
                &[1],
            )?;
            conn.change_property8(
                PropMode::REPLACE,
                win,
                AtomEnum::WM_NAME,
                AtomEnum::STRING,
                b"play_killer menu",
            )?;
            let gc = conn.generate_id()?;
            conn.create_gc(gc, win, &CreateGCAux::new())?;
            conn.flush()?;
            let max_bytes = conn.maximum_request_bytes();
            Ok(Screen {
                conn,
                win,
                gc,
                w,
                h,
                mapped: false,
                font,
                drawn: Vec::new(),
                max_bytes,
            })
        }

        fn show(&mut self, v: &View) -> Result<()> {
            for (x, y, w, h) in self.drawn.drain(..) {
                self.conn.clear_area(false, self.win, x, y, w, h)?;
            }
            if v.menu.is_none() && v.osd.is_none() {
                if self.mapped {
                    self.conn.unmap_window(self.win)?;
                    self.mapped = false;
                }
                self.conn.flush()?;
                return Ok(());
            }
            if !self.mapped {
                self.conn.map_window(self.win)?;
                self.mapped = true;
            }
            let scale = (self.h as f32 / 1080.0).max(0.5);
            if let Some(m) = &v.menu {
                let img = render_menu(&self.font, m, &v.colors, scale);
                let x = (self.w as i32 - img.w as i32) / 2;
                let y = (self.h as i32 - img.h as i32) / 2;
                self.put(&img, x.max(0) as i16, y.max(0) as i16)?;
            }
            if let Some(t) = &v.osd {
                let img = render_osd(&self.font, t, &v.colors, scale);
                let x = (self.w as i32 - img.w as i32) / 2;
                self.put(&img, x.max(0) as i16, (40.0 * scale) as i16)?;
            }
            self.conn.flush()?;
            Ok(())
        }

        fn put(&mut self, img: &Image, x: i16, y: i16) -> Result<()> {
            let w = img.w.min(self.w as usize);
            let row_bytes = img.w * 4;
            let rows_per = ((self.max_bytes.saturating_sub(64)) / row_bytes).clamp(1, img.h.max(1));
            let mut y0 = 0;
            while y0 < img.h {
                let n = rows_per.min(img.h - y0);
                let mut data = Vec::with_capacity(n * row_bytes);
                for p in &img.px[y0 * img.w..(y0 + n) * img.w] {
                    data.extend(p.to_le_bytes());
                }
                self.conn.put_image(
                    ImageFormat::Z_PIXMAP,
                    self.win,
                    self.gc,
                    img.w as u16,
                    n as u16,
                    x,
                    y + y0 as i16,
                    0,
                    32,
                    &data,
                )?;
                y0 += n;
            }
            self.drawn.push((x, y, w as u16, img.h as u16));
            Ok(())
        }
    }

    /// Premultiplied ARGB pixels.
    pub(super) struct Image {
        pub w: usize,
        pub h: usize,
        pub px: Vec<u32>,
    }

    impl Image {
        fn new(w: usize, h: usize) -> Image {
            Image {
                w,
                h,
                px: vec![0; w * h],
            }
        }
        fn fill(&mut self, x: usize, y: usize, w: usize, h: usize, rgb: u32, alpha: u8) {
            let a = alpha as u32;
            let pm = |c: u32| c * a / 255;
            let p =
                a << 24 | pm(rgb >> 16 & 0xff) << 16 | pm(rgb >> 8 & 0xff) << 8 | pm(rgb & 0xff);
            for yy in y..(y + h).min(self.h) {
                for xx in x..(x + w).min(self.w) {
                    self.px[yy * self.w + xx] = p;
                }
            }
        }
        /// Draws `text` with its baseline at `y`; returns the x after it.
        fn text(
            &mut self,
            font: &fontdue::Font,
            text: &str,
            x: f32,
            y: f32,
            size: f32,
            rgb: u32,
        ) -> f32 {
            let mut pen = x;
            for ch in text.chars() {
                let (m, bmp) = font.rasterize(ch, size);
                let gx = pen as i32 + m.xmin;
                let gy = y as i32 - m.height as i32 - m.ymin;
                for by in 0..m.height {
                    for bx in 0..m.width {
                        let cov = bmp[by * m.width + bx] as u32;
                        if cov == 0 {
                            continue;
                        }
                        let (px, py) = (gx + bx as i32, gy + by as i32);
                        if px < 0 || py < 0 || px as usize >= self.w || py as usize >= self.h {
                            continue;
                        }
                        let i = py as usize * self.w + px as usize;
                        let dst = self.px[i];
                        let blend = |shift: u32, src: u32| {
                            let d = dst >> shift & 0xff;
                            (src * cov + d * (255 - cov)) / 255
                        };
                        let a = (255 * cov + (dst >> 24) * (255 - cov)) / 255;
                        self.px[i] = a << 24
                            | blend(16, rgb >> 16 & 0xff) << 16
                            | blend(8, rgb >> 8 & 0xff) << 8
                            | blend(0, rgb & 0xff);
                    }
                }
                pen += m.advance_width;
            }
            pen
        }
    }

    fn text_width(font: &fontdue::Font, text: &str, size: f32) -> f32 {
        text.chars()
            .map(|c| font.metrics(c, size).advance_width)
            .sum()
    }

    pub(super) fn render_menu(font: &fontdue::Font, m: &MenuView, c: &Colors, scale: f32) -> Image {
        let size = 30.0 * scale;
        let row_h = (size * 1.7) as usize;
        let pad = (28.0 * scale) as usize;
        let label_w = m
            .rows
            .iter()
            .map(|r| text_width(font, &r.label, size))
            .fold(0.0, f32::max);
        let value_w = m
            .rows
            .iter()
            .map(|r| text_width(font, &r.value, size))
            .fold(0.0, f32::max);
        let hint_size = size * 0.7;
        let w = ((label_w + value_w + 80.0 * scale) as usize + 2 * pad)
            .max(text_width(font, &m.hint, hint_size) as usize + 2 * pad)
            .max((620.0 * scale) as usize);
        let h = pad * 2 + row_h * (m.rows.len() + 2);
        let mut img = Image::new(w, h);
        img.fill(0, 0, w, h, c.bg, 235);
        img.fill(0, 0, w, (4.0 * scale) as usize, c.accent, 255);
        let mut y = pad + row_h;
        img.text(
            font,
            &m.title,
            pad as f32,
            y as f32 - row_h as f32 * 0.3,
            size * 1.1,
            c.accent,
        );
        for r in &m.rows {
            if r.selected {
                img.fill(pad / 2, y, w - pad, row_h, c.select, 255);
                img.fill(pad / 2, y, (6.0 * scale) as usize, row_h, c.accent, 255);
            }
            let base = y as f32 + row_h as f32 * 0.68;
            let fg = if r.danger { c.danger } else { c.fg };
            img.text(font, &r.label, pad as f32 + 12.0 * scale, base, size, fg);
            let vw = text_width(font, &r.value, size);
            img.text(
                font,
                &r.value,
                w as f32 - pad as f32 - vw,
                base,
                size,
                if r.selected { c.fg } else { c.dim },
            );
            y += row_h;
        }
        img.text(
            font,
            &m.hint,
            pad as f32,
            (h - pad / 2) as f32 - hint_size * 0.4,
            hint_size,
            c.dim,
        );
        img
    }

    pub(super) fn render_osd(font: &fontdue::Font, t: &str, c: &Colors, scale: f32) -> Image {
        let size = 30.0 * scale;
        let pad = (22.0 * scale) as usize;
        let w = text_width(font, t, size) as usize + 2 * pad;
        let h = (size * 1.2) as usize + 2 * pad;
        let mut img = Image::new(w, h);
        img.fill(0, 0, w, h, c.bg, 225);
        img.fill(
            0,
            h - (3.0 * scale) as usize,
            w,
            (3.0 * scale) as usize,
            c.accent,
            255,
        );
        img.text(font, t, pad as f32, (pad as f32) + size * 0.95, size, c.fg);
        img
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn renders_text_when_a_font_exists() {
            let Some(data) = find_font() else { return };
            let font = fontdue::Font::from_bytes(data, fontdue::FontSettings::default()).unwrap();
            let m = MenuView {
                title: "Game".into(),
                rows: vec![MenuRow {
                    label: "Volume".into(),
                    value: "50%".into(),
                    selected: true,
                    danger: false,
                }],
                hint: "B back".into(),
            };
            let img = render_menu(&font, &m, &Colors::default(), 1.0);
            assert!(img.w >= 620 && img.h > 0);
            // Text pixels differ from the panel's colour.
            let bg = img.px[img.w * (img.h - 1) / 2 + 2];
            assert!(img.px.iter().filter(|p| **p != bg).count() > 100);
        }

        /// Draws the menu on $DISPLAY (run it under `xvfb-run`) and reads it back from the
        /// window; with PK_SCREEN_DIR set it saves `ingame-menu.png` there.
        #[test]
        #[ignore]
        fn draws_on_x() {
            let mut screen = Screen::open().expect("an X display with 32-bit visuals");
            let row = |label: &str, value: &str, selected: bool, danger: bool| MenuRow {
                label: label.into(),
                value: value.into(),
                selected,
                danger,
            };
            let view = View {
                menu: Some(MenuView {
                    title: "Hollow Lantern".into(),
                    rows: vec![
                        row("Resume", "42m", false, false),
                        row("Volume", "‹ 65% ›", true, false),
                        row("Mute", "Off", false, false),
                        row(
                            "Sound output",
                            "‹ Built-in Audio Analog Stereo ›",
                            false,
                            false,
                        ),
                        row("Microphone", "‹ USB Microphone ›", false, false),
                        row("Close game", "", false, true),
                    ],
                    hint: "Ⓐ Select   ◀▶ Change   Ⓑ / Guide Back".into(),
                }),
                osd: None,
                colors: Colors::default(),
            };
            screen.show(&view).unwrap();
            let (x, y, w, h) = screen.drawn[0];
            let img = screen
                .conn
                .get_image(ImageFormat::Z_PIXMAP, screen.win, x, y, w, h, !0)
                .unwrap()
                .reply()
                .unwrap();
            let px: Vec<u32> = img
                .data
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| u32::from_le_bytes(*c))
                .collect();
            assert!(
                px.iter().filter(|p| **p & 0xffffff != 0).count() > (w as usize * h as usize) / 2
            );
            if let Some(dir) = std::env::var_os("PK_SCREEN_DIR") {
                let mut rgba = Vec::with_capacity(px.len() * 4);
                for p in px {
                    rgba.extend([(p >> 16) as u8, (p >> 8) as u8, p as u8, 255]);
                }
                image::RgbaImage::from_raw(w as u32, h as u32, rgba)
                    .unwrap()
                    .save(std::path::Path::new(&dir).join("ingame-menu.png"))
                    .unwrap();
            }
            // Closing it unmaps the window.
            screen.show(&View::default()).unwrap();
            assert!(!screen.mapped && screen.drawn.is_empty());
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    pub fn serve(_sock: &str, child: &mut std::process::Child) -> i32 {
        child.wait().ok().and_then(|s| s.code()).unwrap_or(1)
    }
}
