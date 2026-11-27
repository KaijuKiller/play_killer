//! Image display: iTerm2 inline images via `imgcat` when the terminal supports them,
//! otherwise coloured ASCII art.

use crate::config::ImageMode;
use base64::Engine;
use image::{DynamicImage, GenericImageView, ImageFormat, ImageReader};
use ratatui::crossterm::{cursor::MoveTo, queue};
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct Placement {
    pub rect: Rect,
    pub path: PathBuf,
}

#[derive(Debug, Clone)]
pub enum Backend {
    /// iTerm2 inline-image protocol. `imgcat` is the binary used to encode, if installed.
    Inline {
        imgcat: Option<PathBuf>,
        tmux: bool,
    },
    Ascii,
}

type Key = (PathBuf, u16, u16);

pub struct Images {
    pub backend: Backend,
    cache_dir: PathBuf,
    decoded: HashMap<PathBuf, Option<Arc<DynamicImage>>>,
    inline: HashMap<Key, Option<Vec<u8>>>,
    ascii: HashMap<Key, Option<Vec<Line<'static>>>>,
}

/// Does the current terminal understand the imgcat (iTerm2) image protocol?
pub fn terminal_supports_imgcat() -> bool {
    if let Ok(v) = std::env::var("PLAY_KILLER_IMGCAT") {
        return v == "1" || v.eq_ignore_ascii_case("true");
    }
    let tp = std::env::var("TERM_PROGRAM").unwrap_or_default();
    let lc = std::env::var("LC_TERMINAL").unwrap_or_default();
    matches!(
        tp.as_str(),
        "iTerm.app" | "WezTerm" | "mintty" | "rio" | "Tabby" | "Hyper"
    ) || lc == "iTerm2"
        || std::env::var_os("KONSOLE_VERSION").is_some()
        || std::env::var_os("WEZTERM_EXECUTABLE").is_some()
}

impl Images {
    pub fn new(mode: ImageMode, cache_dir: PathBuf) -> Images {
        let inline = match mode {
            ImageMode::Ascii => false,
            ImageMode::Imgcat => true,
            ImageMode::Auto => terminal_supports_imgcat(),
        };
        let backend = if inline {
            Backend::Inline {
                imgcat: crate::runners::which("imgcat"),
                tmux: std::env::var_os("TMUX").is_some(),
            }
        } else {
            Backend::Ascii
        };
        Images {
            backend,
            cache_dir,
            decoded: HashMap::new(),
            inline: HashMap::new(),
            ascii: HashMap::new(),
        }
    }

    pub fn is_inline(&self) -> bool {
        matches!(self.backend, Backend::Inline { .. })
    }

    pub fn describe(&self) -> String {
        match &self.backend {
            Backend::Inline {
                imgcat: Some(_), ..
            } => "imgcat".into(),
            Backend::Inline { imgcat: None, .. } => "imgcat protocol (built-in)".into(),
            Backend::Ascii => "ASCII art".into(),
        }
    }

    pub fn invalidate(&mut self, path: &Path) {
        self.decoded.remove(path);
        self.inline.retain(|k, _| k.0 != path);
        self.ascii.retain(|k, _| k.0 != path);
    }

    fn decode(&mut self, path: &Path) -> Option<Arc<DynamicImage>> {
        if let Some(d) = self.decoded.get(path) {
            return d.clone();
        }
        let img = ImageReader::open(path)
            .ok()
            .and_then(|r| r.with_guessed_format().ok())
            .and_then(|r| r.decode().ok())
            .map(Arc::new);
        self.decoded.insert(path.to_path_buf(), img.clone());
        img
    }

    /// Prepare (and cache) the escape sequence that draws `path` in a w×h cell box.
    /// Returns false when the image can't be loaded.
    pub fn prepare_inline(&mut self, path: &Path, w: u16, h: u16) -> bool {
        let key = (path.to_path_buf(), w, h);
        if let Some(v) = self.inline.get(&key) {
            return v.is_some();
        }
        let seq = self.encode_inline(path, w, h);
        let ok = seq.is_some();
        self.inline.insert(key, seq);
        ok
    }

    fn encode_inline(&mut self, path: &Path, w: u16, h: u16) -> Option<Vec<u8>> {
        let (imgcat, tmux) = match &self.backend {
            Backend::Inline { imgcat, tmux } => (imgcat.clone(), *tmux),
            Backend::Ascii => return None,
        };
        let img = self.decode(path)?;
        // Shrink to roughly the on-screen pixel size so redraws stay cheap.
        let small = img.thumbnail((w as u32 * 12).max(16), (h as u32 * 24).max(16));
        let mut png = Vec::new();
        small
            .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .ok()?;
        let params = format!("width={};height={};preserveAspectRatio=1;", w, h);

        // Prefer the real `imgcat` tool to produce the escape sequence.
        if let Some(bin) = imgcat {
            let mut hasher = DefaultHasher::new();
            (path, w, h).hash(&mut hasher);
            let tmp = self
                .cache_dir
                .join(format!("imgcat-{:x}.png", hasher.finish()));
            if std::fs::write(&tmp, &png).is_ok() {
                let out = Command::new(bin)
                    .arg(&tmp)
                    .stdin(Stdio::null())
                    .stderr(Stdio::null())
                    .output();
                let _ = std::fs::remove_file(&tmp);
                if let Ok(out) = out {
                    let s = String::from_utf8_lossy(&out.stdout);
                    let s = s.trim_matches(|c| c == '\n' || c == '\r');
                    if let Some(i) = s.find("1337;File=") {
                        let at = i + "1337;File=".len();
                        let mut seq = String::with_capacity(s.len() + params.len());
                        seq.push_str(&s[..at]);
                        seq.push_str(&params);
                        seq.push_str(&s[at..]);
                        if seq.len() > 64 {
                            return Some(seq.into_bytes());
                        }
                    }
                }
            }
        }

        // Built-in encoder for the same protocol.
        let b64 = base64::engine::general_purpose::STANDARD.encode(&png);
        let mut seq = format!(
            "\x1b]1337;File=inline=1;size={};{}:{}\x07",
            png.len(),
            params.trim_end_matches(';'),
            b64
        );
        if tmux {
            seq = format!("\x1bPtmux;{}\x1b\\", seq.replace('\x1b', "\x1b\x1b"));
        }
        Some(seq.into_bytes())
    }

    /// Coloured ASCII-art rendition of the image, fitted into w×h cells.
    pub fn ascii(&mut self, path: &Path, w: u16, h: u16) -> Option<Vec<Line<'static>>> {
        let key = (path.to_path_buf(), w, h);
        if let Some(v) = self.ascii.get(&key) {
            return v.clone();
        }
        let lines = self.decode(path).map(|img| ascii_from_image(&img, w, h));
        self.ascii.insert(key, lines.clone());
        lines
    }

    /// Write the prepared images to the terminal at their cell positions.
    pub fn emit(&self, out: &mut impl Write, placements: &[Placement]) -> std::io::Result<()> {
        for p in placements {
            let key = (p.path.clone(), p.rect.width, p.rect.height);
            if let Some(Some(seq)) = self.inline.get(&key) {
                queue!(out, MoveTo(p.rect.x, p.rect.y))?;
                out.write_all(seq)?;
            }
        }
        out.flush()
    }
}

pub fn signature(placements: &[Placement], extra: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    extra.hash(&mut h);
    for p in placements {
        p.path.hash(&mut h);
        (p.rect.x, p.rect.y, p.rect.width, p.rect.height).hash(&mut h);
    }
    h.finish()
}

const RAMP: &[u8] = b" .:-=+*#%@";

pub fn ascii_from_image(img: &DynamicImage, w: u16, h: u16) -> Vec<Line<'static>> {
    let (iw, ih) = img.dimensions();
    let (w, h) = (w.max(1) as u32, h.max(1) as u32);
    if iw == 0 || ih == 0 {
        return vec![];
    }
    // Terminal cells are about twice as tall as they are wide.
    let mut cw = w;
    let mut ch = ((w as f64 * ih as f64 / iw as f64) / 2.0).round().max(1.0) as u32;
    if ch > h {
        ch = h;
        cw = ((h as f64 * 2.0 * iw as f64 / ih as f64).round() as u32).clamp(1, w);
    }
    let small = img
        .resize_exact(cw, ch, image::imageops::FilterType::Triangle)
        .to_rgba8();
    let pad_x = ((w - cw) / 2) as usize;
    let pad_y = (h - ch) / 2;
    let mut lines = Vec::with_capacity(h as usize);
    for _ in 0..pad_y {
        lines.push(Line::from(""));
    }
    for y in 0..ch {
        let mut spans = vec![Span::raw(" ".repeat(pad_x))];
        for x in 0..cw {
            let p = small.get_pixel(x, y).0;
            let a = p[3] as f64 / 255.0;
            let (r, g, b) = (
                (p[0] as f64 * a) as u8,
                (p[1] as f64 * a) as u8,
                (p[2] as f64 * a) as u8,
            );
            let lum = (0.2126 * r as f64 + 0.7152 * g as f64 + 0.0722 * b as f64) / 255.0;
            let idx = if a < 0.1 {
                0
            } else {
                ((lum * (RAMP.len() - 1) as f64).round() as usize).clamp(1, RAMP.len() - 1)
            };
            let c = RAMP[idx] as char;
            // Brighten dark colours a little so the art stays readable on black.
            let boost = |v: u8| v.saturating_add(40);
            spans.push(Span::styled(
                c.to_string(),
                Style::new().fg(Color::Rgb(boost(r), boost(g), boost(b))),
            ));
        }
        lines.push(Line::from(spans));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_imgcat_sequence() {
        let dir = std::env::temp_dir().join(format!("pk-img-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("a.png");
        DynamicImage::new_rgb8(40, 40).save(&png).unwrap();
        let mut im = Images::new(ImageMode::Ascii, dir.clone());
        im.backend = Backend::Inline {
            imgcat: None,
            tmux: false,
        };
        assert!(im.prepare_inline(&png, 8, 4));
        let mut out = Vec::new();
        im.emit(
            &mut out,
            &[Placement {
                rect: Rect::new(3, 2, 8, 4),
                path: png.clone(),
            }],
        )
        .unwrap();
        let s = String::from_utf8(out).unwrap();
        assert!(s.starts_with("\x1b[3;4H"), "{:?}", &s[..10]);
        assert!(s.contains("\x1b]1337;File=inline=1;size="));
        assert!(s.contains("width=8;height=4;preserveAspectRatio=1:"));
        assert!(s.ends_with('\x07'));
        assert!(!im.prepare_inline(&dir.join("missing.png"), 8, 4));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn ascii_fits_box() {
        let img = DynamicImage::new_rgba8(64, 64);
        let lines = ascii_from_image(&img, 10, 4);
        assert!(lines.len() <= 4);
        for l in &lines {
            assert!(l.width() <= 10);
        }
    }
}
