//! Settings and on-disk locations.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiMode {
    Desktop,
    TenFoot,
}

impl UiMode {
    pub fn label(self) -> &'static str {
        match self {
            UiMode::Desktop => "Desktop",
            UiMode::TenFoot => "10-foot (TV)",
        }
    }
    pub fn toggle(self) -> Self {
        match self {
            UiMode::Desktop => UiMode::TenFoot,
            UiMode::TenFoot => UiMode::Desktop,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DisplayStyle {
    Icons,
    Boxes,
}

impl DisplayStyle {
    pub fn label(self) -> &'static str {
        match self {
            DisplayStyle::Icons => "Icons + names",
            DisplayStyle::Boxes => "Game boxes",
        }
    }
    pub fn toggle(self) -> Self {
        match self {
            DisplayStyle::Icons => DisplayStyle::Boxes,
            DisplayStyle::Boxes => DisplayStyle::Icons,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageMode {
    /// Use imgcat / inline images when the terminal supports them, else ASCII.
    Auto,
    /// Always emit inline images (imgcat protocol).
    Imgcat,
    /// Always ASCII art.
    Ascii,
}

impl ImageMode {
    pub fn label(self) -> &'static str {
        match self {
            ImageMode::Auto => "Auto",
            ImageMode::Imgcat => "Force imgcat",
            ImageMode::Ascii => "ASCII art",
        }
    }
    pub fn next(self) -> Self {
        match self {
            ImageMode::Auto => ImageMode::Imgcat,
            ImageMode::Imgcat => ImageMode::Ascii,
            ImageMode::Ascii => ImageMode::Auto,
        }
    }
    pub fn prev(self) -> Self {
        self.next().next()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub default_ui_mode: UiMode,
    pub display_style: DisplayStyle,
    pub theme: String,
    pub image_mode: ImageMode,
    pub proton_downloads: bool,
    pub steamgriddb: bool,
    pub steamgriddb_key: String,
    /// Fetch a cover from SteamGridDB for games added without one (needs the key).
    pub auto_covers: bool,
    pub controller: bool,
    /// Remap controllers in games using per-game profiles (virtual devices via uinput).
    pub ingame_remap: bool,
    /// Runner pre-selected when adding a game (path of the runner).
    pub default_runner: Option<PathBuf>,
    /// Desktop UI: show the side menu (game list by category).
    pub sidebar: bool,
    /// Side-menu sections the user collapsed (category labels; everything is open by default).
    pub collapsed: Vec<String>,
    /// Where save backups go (None: `<data>/saves`).
    pub saves_dir: Option<PathBuf>,
    /// Automatic backups kept per game.
    pub saves_keep: usize,
    /// The folder game files were last picked from.
    pub rom_dir: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            default_ui_mode: UiMode::Desktop,
            display_style: DisplayStyle::Icons,
            theme: "entropy".into(),
            image_mode: ImageMode::Auto,
            proton_downloads: false,
            steamgriddb: false,
            steamgriddb_key: String::new(),
            auto_covers: true,
            controller: true,
            ingame_remap: true,
            default_runner: None,
            sidebar: true,
            collapsed: Vec::new(),
            saves_dir: None,
            saves_keep: 10,
            rom_dir: None,
        }
    }
}

impl Settings {
    /// Reads the settings; a file that can't be read is kept as `settings.json.broken-<time>`
    /// (so saving the defaults doesn't lose it) and the defaults are used.
    pub fn load(paths: &Paths) -> Settings {
        let file = paths.settings_file();
        let Ok(text) = fs::read_to_string(&file) else {
            return Settings::default();
        };
        serde_json::from_str(&text).unwrap_or_else(|_| {
            let _ = fs::rename(
                &file,
                file.with_extension(format!("json.broken-{}", crate::library::now())),
            );
            Settings::default()
        })
    }

    pub fn save(&self, paths: &Paths) -> Result<()> {
        fs::write(paths.settings_file(), serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
}

/// All directories play_killer reads from / writes to.
#[derive(Debug, Clone)]
pub struct Paths {
    pub config: PathBuf,
    pub data: PathBuf,
    pub cache: PathBuf,
}

impl Paths {
    pub fn new() -> Result<Paths> {
        // Portable mode: a `play_killer_data` folder next to the executable keeps everything there.
        let portable = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|d| d.join("play_killer_data")))
            .filter(|d| d.is_dir());
        let p = if let Some(root) = std::env::var_os("PLAY_KILLER_HOME")
            .map(PathBuf::from)
            .or(portable)
        {
            Paths {
                config: root.join("config"),
                data: root.join("data"),
                cache: root.join("cache"),
            }
        } else {
            let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
            Paths {
                config: dirs::config_dir()
                    .unwrap_or_else(|| home.join(".config"))
                    .join("play_killer"),
                data: dirs::data_dir()
                    .unwrap_or_else(|| home.join(".local/share"))
                    .join("play_killer"),
                cache: dirs::cache_dir()
                    .unwrap_or_else(|| home.join(".cache"))
                    .join("play_killer"),
            }
        };
        for d in [
            p.config.clone(),
            p.runners_proton(),
            p.runners_wine(),
            p.prefixes(),
            p.covers(),
            p.icons(),
            p.logs(),
            p.downloads(),
            p.thumbs(),
        ] {
            fs::create_dir_all(d)?;
        }
        Ok(p)
    }

    pub fn settings_file(&self) -> PathBuf {
        self.config.join("settings.json")
    }
    pub fn library_file(&self) -> PathBuf {
        self.config.join("library.json")
    }
    pub fn runners(&self) -> PathBuf {
        self.data.join("runners")
    }
    pub fn runners_proton(&self) -> PathBuf {
        self.runners().join("proton")
    }
    pub fn runners_wine(&self) -> PathBuf {
        self.runners().join("wine")
    }
    pub fn prefixes(&self) -> PathBuf {
        self.data.join("prefixes")
    }
    pub fn covers(&self) -> PathBuf {
        self.data.join("covers")
    }
    pub fn icons(&self) -> PathBuf {
        self.data.join("icons")
    }
    pub fn logs(&self) -> PathBuf {
        self.data.join("logs")
    }
    /// Installed mods, one folder per game (see `mods.rs`).
    pub fn mods(&self) -> PathBuf {
        self.data.join("mods")
    }
    pub fn downloads(&self) -> PathBuf {
        self.cache.join("downloads")
    }
    pub fn thumbs(&self) -> PathBuf {
        self.cache.join("thumbs")
    }
}
